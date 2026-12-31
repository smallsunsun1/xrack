use super::Metadata;
use super::{Fault, Reply, inspect};
use serde_json::Value;
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use tokio::net::{UnixListener, UnixStream};

pub(super) fn regular(meta: &fs::Metadata) -> bool {
    // SAFETY: geteuid takes no arguments.
    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0
}

pub(super) fn create_file(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

pub(super) struct Listener {
    folder: PathBuf,
    socket: UnixListener,
}

// A short path avoids the platform limit on sockaddr_un.sun_path.
fn folder(id: &str) -> PathBuf {
    Path::new("/tmp").join(format!("xrack-dev-{id}"))
}

impl Listener {
    pub(super) fn bind(id: &str) -> io::Result<Self> {
        let folder = folder(id);
        fs::DirBuilder::new().mode(0o700).create(&folder)?;
        let socket = UnixListener::bind(folder.join("s")).inspect_err(|_| {
            let _ = fs::remove_dir(&folder);
        })?;
        Ok(Self { folder, socket })
    }
    pub(super) async fn accept(&mut self) -> io::Result<UnixStream> {
        self.socket.accept().await.map(|(stream, _)| stream)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.folder.join("s"));
        let _ = fs::remove_dir(&self.folder);
    }
}

pub(super) async fn connect(meta: &Metadata) -> io::Result<UnixStream> {
    connect_owned(folder(&meta.id), "s", meta.pid).await
}

async fn connect_owned(dir: PathBuf, name: &str, pid: u32) -> io::Result<UnixStream> {
    let socket = dir.join(name);
    let owner = dir.symlink_metadata()?;
    let socket_meta = socket.symlink_metadata()?;
    if !owner.is_dir()
        || !regular(&owner)
        || !socket_meta.file_type().is_socket()
        || socket_meta.uid() != owner.uid()
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Unexpected socket owner or path",
        ));
    }
    let stream = UnixStream::connect(socket).await?;
    let peer = stream.peer_cred()?;
    if peer.uid() != owner.uid() || peer.pid().is_some_and(|actual| actual as u32 != pid) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Unexpected socket server",
        ));
    }
    Ok(stream)
}

/// Compatibility reader for Live v1. The descriptor never chooses an arbitrary
/// address. Only the snapshot socket and a typed model read are supported.
/// The editor and input protocol are deliberately unreachable here.
pub fn read_legacy(root: &Path, source: &Path, id: &str, op: &str, args: &Value) -> Reply {
    read_legacy_until(root, source, id, op, args, None)
}

/// Use the same absolute deadline as native sessions when polling Live v1.
pub fn read_legacy_until(
    root: &Path,
    source: &Path,
    id: &str,
    op: &str,
    args: &Value,
    deadline: Option<std::time::Instant>,
) -> Reply {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let deny = || {
        Fault::new(
            "DENIED",
            "The legacy session could not be bound to this project",
        )
    };
    let (raw_pid, stamp) = id.split_once('-').ok_or_else(deny)?;
    let pid = raw_pid.parse::<u32>().map_err(|_| deny())?;
    if pid == 0
        || raw_pid != pid.to_string()
        || stamp.is_empty()
        || stamp.len() > 32
        || !stamp.bytes().all(|b| b.is_ascii_hexdigit())
        || !root.is_absolute()
        || !source.starts_with(root)
        || source.canonicalize().map_err(|_| deny())? != source
    {
        return Err(deny());
    }
    let model = op == "ui.model.read@1";
    if !model
        && !inspect::SNAPSHOT_QUERIES.contains(&op)
        && !matches!(
            op,
            "ui.recording@1" | "profile.read@1" | "profile.summary@1"
        )
    {
        return Err(Fault::new(
            "CAPABILITY_MISSING",
            "Only read operations are supported on legacy sessions",
        ));
    }
    let source = source.to_str().ok_or_else(deny)?;
    let path = std::env::temp_dir().join(format!("xra-{id}"));
    let read = async {
        let mut stream = connect_owned(path, if model { "q" } else { "s" }, pid)
            .await
            .map_err(Fault::unavailable)?;
        if model {
            let query = inspect::query(op, args)?;
            let mut bytes = super::encode(&query, 4095).map_err(|_| {
                Fault::new("LIMIT_EXCEEDED", "Model request exceeds the Live v1 limit")
            })?;
            bytes.push(b'\n');
            stream.write_all(&bytes).await.map_err(Fault::unavailable)?;
        }
        let mut line = Vec::new();
        BufReader::new(stream.take((super::REPLY_LIMIT + 1) as u64))
            .read_until(b'\n', &mut line)
            .await
            .map_err(Fault::unavailable)?;
        if line.len() > super::REPLY_LIMIT {
            return Err(Fault::new("LIMIT_EXCEEDED", super::FRAME_TOO_LARGE));
        }
        let bad = || Fault::new("PROTOCOL_MISMATCH", "Invalid legacy Live reply");
        if !line.ends_with(b"\n") {
            return Err(bad());
        }
        let value: Value = serde_json::from_slice(&line).map_err(|_| bad())?;
        if value.get("error").is_some() {
            return Err(
                if value["error"]
                    .as_str()
                    .is_some_and(|s| s.contains("generation"))
                {
                    Fault::new(
                        "REVISION_CONFLICT",
                        "Refresh the Live tree before reading this model",
                    )
                } else {
                    Fault::new("NOT_CAPTURED", "The requested Live data is unavailable")
                },
            );
        }
        if !model && value["version"] != 1 {
            return Err(bad());
        }
        if value["sourceVersions"]
            .get(source)
            .and_then(Value::as_u64)
            .is_none()
        {
            return Err(deny());
        }
        inspect::project(root, op, args, value)
    };
    super::runtime()
        .map_err(Fault::unavailable)?
        .block_on(async {
            tokio::time::timeout(super::time_left(deadline)?, read)
                .await
                .map_err(|_| Fault::new("DEADLINE_EXCEEDED", "Legacy Live did not respond"))?
        })
}

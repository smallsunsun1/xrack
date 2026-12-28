//! Local, opt-in RPC between XRack development hosts and the CLI/MCP adapters.
//! Only the installed host decides which operations to expose. No TCP listener.
#![deny(clippy::unwrap_used, clippy::expect_used)]
pub mod inspect;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as os;
#[cfg(unix)]
pub use unix::{read_legacy, read_legacy_until};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{Semaphore, oneshot},
    time::timeout,
};

const PROTOCOL: u32 = 1;
const REQUEST_LIMIT: usize = 64 * 1024;
const REPLY_LIMIT: usize = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(4);
const DESCRIPTOR_LIMIT: u64 = 8192;
const FRAME_TOO_LARGE: &str =
    "The request or reply exceeds the local frame limit. Request a smaller page.";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Info {
    pub session_id: String,
    pub epoch: String,
    pub workspace_id: String,
    pub pid: u32,
    pub kind: String,
    pub label: String,
    pub capabilities: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Metadata {
    protocol: u32,
    id: String,
    pid: u32,
    epoch: String,
    workspace: String,
    secret: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    protocol: u32,
    secret: String,
    epoch: String,
    workspace: String,
    caller: String,
    op: String,
    arguments: Value,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Fault {
    pub code: String,
    pub message: String,
    pub details: Value,
}

impl Fault {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            details: json!({}),
        }
    }
    pub fn details(mut self, value: Value) -> Self {
        self.details = value;
        self
    }
    fn unavailable(_: io::Error) -> Self {
        Self::new(
            "SESSION_GONE",
            "The local session is unavailable. Refresh the session list.",
        )
    }
}

pub type Reply = Result<Value, Fault>;

pub struct Call {
    pub op: String,
    pub caller: String,
    pub args: Value,
    pub deadline: Instant,
}
impl Call {
    pub fn check_deadline(&self) -> Result<(), Fault> {
        if Instant::now() >= self.deadline {
            return Err(Fault::new(
                "DEADLINE_EXCEEDED",
                "The request expired before execution",
            ));
        }
        Ok(())
    }
}

pub fn random_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| io::Error::other("Could not initialize a local session"))?;
    Ok(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(s, "{byte:02x}");
    }
    s
}

pub fn workspace_id(root: &Path) -> io::Result<String> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::other("Expected a workspace directory"));
    }
    Ok(hex(&Sha256::digest(root.as_os_str().as_encoded_bytes())))
}

fn directory(workspace: &str) -> io::Result<PathBuf> {
    let home = std::env::home_dir()
        .ok_or_else(|| io::Error::other("No home directory for local sessions"))?;
    Ok(home.join(".xrack").join("devtools-v1").join(workspace))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A trusted launcher may opt in to a stable logical client identity. This
/// file is not an authorization grant. The host still checks the session,
/// workspace, supported operations, document revision and Studio approval.
pub fn client_identity(root: &Path, path: &Path) -> io::Result<String> {
    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Identity {
        protocol: u32,
        workspace: String,
        id: String,
    }
    fn bad_file() -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a private client state file outside the workspace",
        )
    }
    if !path.is_absolute() {
        return Err(bad_file());
    }
    let root = root.canonicalize()?;
    let workspace = workspace_id(&root)?;
    let dir = path.parent().ok_or_else(bad_file)?.canonicalize()?;
    let name = path.file_name().ok_or_else(bad_file)?;
    if dir.starts_with(&root) || name.to_string_lossy().contains(':') {
        return Err(bad_file());
    }
    let file = dir.join(name);
    match os::create_file(&file) {
        Ok(mut stream) => {
            let identity = Identity {
                protocol: PROTOCOL,
                workspace,
                id: random_id()?,
            };
            stream.write_all(&serde_json::to_vec(&identity)?)?;
            stream.sync_all()?;
            Ok(identity.id)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let attr = file.symlink_metadata()?;
            if !attr.is_file() || !os::regular(&attr) || attr.len() > DESCRIPTOR_LIMIT {
                return Err(bad_file());
            }
            let mut data = Vec::new();
            fs::File::open(&file)?
                .take(DESCRIPTOR_LIMIT + 1)
                .read_to_end(&mut data)?;
            if data.len() > DESCRIPTOR_LIMIT as usize {
                return Err(bad_file());
            }
            let identity: Identity = serde_json::from_slice(&data).map_err(|_| bad_file())?;
            if identity.protocol != PROTOCOL
                || identity.workspace != workspace
                || !valid_id(&identity.id)
            {
                return Err(bad_file());
            }
            Ok(identity.id)
        }
        Err(e) => Err(e),
    }
}

fn read_meta(folder: &Path, workspace: &str, id: &str) -> io::Result<Metadata> {
    if !valid_id(id) {
        return Err(io::Error::other("Invalid session ID"));
    }
    let path = folder.join(format!("{id}.json"));
    let attrs = path.symlink_metadata()?;
    if !attrs.is_file() || !os::regular(&attrs) || attrs.len() > DESCRIPTOR_LIMIT {
        return Err(io::Error::other("Invalid session descriptor"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(DESCRIPTOR_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    let meta: Metadata = serde_json::from_slice(&bytes)?;
    if meta.protocol != PROTOCOL
        || meta.workspace != workspace
        || meta.id != id
        || !valid_id(&meta.epoch)
        || !valid_id(&meta.secret)
        || meta.pid == 0
        || bytes.len() > DESCRIPTOR_LIMIT as usize
    {
        return Err(io::Error::other("Invalid session descriptor"));
    }
    Ok(meta)
}

async fn read_frame<T: DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
    limit: usize,
) -> io::Result<T> {
    let len = stream.read_u32_le().await? as usize;
    if len == 0 || len > limit {
        return Err(io::Error::other("Invalid message length"));
    }
    let mut buf = vec![0; len];
    stream.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

// Enforce the limit as JSON is written. A large property or many escaped
// characters must not allocate an unbounded second copy before the size check.
struct Frame {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for Frame {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(io::Error::new(io::ErrorKind::FileTooLarge, FRAME_TOO_LARGE));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode<T: Serialize>(message: &T, limit: usize) -> io::Result<Vec<u8>> {
    let mut frame = Frame {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut frame, message)?;
    Ok(frame.bytes)
}

async fn send_frame(stream: &mut (impl AsyncWrite + Unpin), body: &[u8]) -> io::Result<()> {
    stream.write_u32_le(body.len() as u32).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

struct Host<F> {
    meta: Metadata,
    info: Info,
    work: Arc<Semaphore>,
    handle: F,
}
impl<F: Fn(Call) -> Reply + Send + Sync + 'static> Host<F> {
    async fn exchange(
        self: Arc<Self>,
        mut pipe: impl AsyncRead + AsyncWrite + Unpin,
    ) -> io::Result<()> {
        let request: Wire =
            timeout(Duration::from_secs(1), read_frame(&mut pipe, REQUEST_LIMIT)).await??;
        if request.protocol != PROTOCOL
            || request.secret != self.meta.secret
            || request.epoch != self.meta.epoch
            || request.workspace != self.meta.workspace
            || request.caller.len() > 64
            || !request.arguments.is_object()
        {
            return Err(io::Error::other("Rejected session request"));
        }
        let call = Call {
            op: request.op,
            caller: request.caller,
            args: request.arguments,
            deadline: Instant::now() + Duration::from_millis(2500),
        };
        let result = if call.op == "session.describe@1" {
            Ok(json!(self.info))
        } else if !self.info.capabilities.contains(&call.op) {
            Err(Fault::new(
                "CAPABILITY_MISSING",
                "Operation is not enabled by this host",
            ))
        } else if let Ok(slot) = self.work.clone().try_acquire_owned() {
            let task = tokio::task::spawn_blocking(move || {
                let _slot = slot;
                call.check_deadline()?;
                (self.handle)(call)
            });
            task.await
                .map_err(|_| io::Error::other("Host worker failed"))?
        } else {
            Err(Fault::new("BUSY", "The host queue is full"))
        };
        let body = match encode(&result, REPLY_LIMIT) {
            Ok(body) => body,
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => {
                let failure: Reply = Err(Fault::new("LIMIT_EXCEEDED", FRAME_TOO_LARGE));
                encode(&failure, REPLY_LIMIT)?
            }
            Err(e) => return Err(e),
        };
        send_frame(&mut pipe, &body).await?;
        // Windows can discard buffered bytes if the last pipe handle is closed
        // before the client has read the reply.
        let _ = timeout(Duration::from_millis(500), pipe.read_u8()).await;
        Ok(())
    }

    async fn listen(self: Arc<Self>, mut listener: os::Listener) {
        let connections = Arc::new(Semaphore::new(16));
        loop {
            let stream = match listener.accept().await {
                Ok(s) => s,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            };
            let Ok(slot) = connections.clone().try_acquire_owned() else {
                continue;
            };
            let host = self.clone();
            tokio::spawn(async move {
                let _slot = slot;
                let _ = timeout(TIMEOUT, host.exchange(stream)).await;
            });
        }
    }
}

/// A development host owns the lifetime of the registration, never the client.
pub struct Server {
    pub info: Info,
    path: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Server {
    pub fn start(
        root: &Path,
        kind: &str,
        label: &str,
        ops: &[&str],
        handle: impl Fn(Call) -> Reply + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let workspace = workspace_id(root)?;
        let folder = directory(&workspace)?;
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&folder)?;
        let attrs = folder.symlink_metadata()?;
        if !attrs.is_dir() || !os::regular(&attrs) {
            return Err(io::Error::other("Expected a private session directory"));
        }
        let meta = Metadata {
            protocol: PROTOCOL,
            id: random_id()?,
            epoch: random_id()?,
            pid: std::process::id(),
            workspace,
            secret: random_id()?,
        };
        let mut capabilities = vec!["session.describe@1".to_owned()];
        capabilities.extend(ops.iter().map(|s| (*s).to_owned()));
        let info = Info {
            session_id: meta.id.clone(),
            epoch: meta.epoch.clone(),
            workspace_id: meta.workspace.clone(),
            pid: meta.pid,
            kind: kind.into(),
            label: label.chars().take(128).collect(),
            capabilities,
        };
        let host = Arc::new(Host {
            meta: meta.clone(),
            info: info.clone(),
            work: Arc::new(Semaphore::new(8)),
            handle,
        });
        let (ready, started) = mpsc::sync_channel(1);
        let (shutdown, done) = oneshot::channel();
        thread::Builder::new()
            .name("xrack-devtools-host".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .max_blocking_threads(8)
                    .build();
                let rt = match runtime {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                rt.block_on(async {
                    let listener = match os::Listener::bind(&host.meta.id) {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = ready.send(Err(e));
                            return;
                        }
                    };
                    if ready.send(Ok(())).is_err() {
                        return;
                    }
                    tokio::spawn(host.listen(listener));
                    let _ = done.await;
                });
                rt.shutdown_timeout(Duration::from_millis(200));
            })?;
        started.recv_timeout(TIMEOUT).map_err(io::Error::other)??;
        let path = folder.join(format!("{}.json", meta.id));
        let mut file = os::create_file(&path)?;
        let server = Self {
            info,
            path,
            shutdown: Some(shutdown),
        };
        file.write_all(&serde_json::to_vec(&meta)?)?;
        Ok(server)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

async fn exchange(meta: &Metadata, caller: &str, op: &str, args: Value) -> io::Result<Reply> {
    // Send only a session-specific alias, never the persistent client state.
    let mut alias = Sha256::new();
    alias.update(meta.epoch.as_bytes());
    alias.update(caller.as_bytes());
    let wire = Wire {
        protocol: PROTOCOL,
        secret: meta.secret.clone(),
        workspace: meta.workspace.clone(),
        epoch: meta.epoch.clone(),
        caller: hex(&alias.finalize()),
        op: op.to_owned(),
        arguments: args,
    };
    let body = match encode(&wire, REQUEST_LIMIT) {
        Ok(body) => body,
        Err(e) if e.kind() == io::ErrorKind::FileTooLarge => {
            return Ok(Err(Fault::new("LIMIT_EXCEEDED", FRAME_TOO_LARGE)));
        }
        Err(e) => return Err(e),
    };
    let mut pipe = os::connect(meta).await?;
    send_frame(&mut pipe, &body).await?;
    let reply = read_frame(&mut pipe, REPLY_LIMIT).await?;
    let _ = pipe.write_u8(1).await;
    Ok(reply)
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

// One logical wait can include discovery, several polls and UI-thread work.
// Never restart its timeout when a new pipe or socket is opened.
fn time_left(deadline: Option<Instant>) -> Result<Duration, Fault> {
    let remaining = deadline.map_or(TIMEOUT, |until| {
        until.saturating_duration_since(Instant::now()).min(TIMEOUT)
    });
    if remaining.is_zero() {
        return Err(Fault::new(
            "DEADLINE_EXCEEDED",
            "The request deadline elapsed",
        ));
    }
    Ok(remaining)
}

/// Sync API for CLI and stdio worker threads. Never call on the owning UI thread.
pub fn request(
    root: &Path,
    id: &str,
    epoch: Option<&str>,
    caller: &str,
    op: &str,
    args: Value,
) -> Reply {
    request_until(root, id, epoch, caller, op, args, None)
}

/// Apply a caller deadline in addition to the transport's own timeout.
pub fn request_until(
    root: &Path,
    id: &str,
    epoch: Option<&str>,
    caller: &str,
    op: &str,
    args: Value,
    deadline: Option<Instant>,
) -> Reply {
    let workspace = workspace_id(root).map_err(Fault::unavailable)?;
    let dir = directory(&workspace).map_err(Fault::unavailable)?;
    let meta = read_meta(&dir, &workspace, id).map_err(Fault::unavailable)?;
    if epoch.is_some_and(|e| e != meta.epoch) {
        return Err(Fault::new("SESSION_GONE", "Session generation changed"));
    }
    runtime().map_err(Fault::unavailable)?.block_on(async {
        timeout(time_left(deadline)?, exchange(&meta, caller, op, args))
            .await
            .map_err(|_| Fault::new("DEADLINE_EXCEEDED", "Local session did not respond"))?
            .map_err(Fault::unavailable)?
    })
}

/// Probe candidates in the bound workspace. Stale descriptors never imply a live session.
pub fn discover(root: &Path) -> io::Result<Vec<Info>> {
    let workspace = workspace_id(root)?;
    let folder = directory(&workspace)?;
    let entries = match fs::read_dir(&folder) {
        Ok(rows) => rows,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut candidates = Vec::new();
    for entry in entries.take(1024).flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".json")) else {
            continue;
        };
        if let Ok(meta) = read_meta(&folder, &workspace, id) {
            candidates.push(meta);
        }
    }
    runtime()?.block_on(async move {
        let mut tasks = tokio::task::JoinSet::new();
        let mut sessions = Vec::new();
        for meta in candidates {
            tasks.spawn(async move {
                let reply = timeout(
                    Duration::from_millis(800),
                    exchange(&meta, "discovery", "session.describe@1", json!({})),
                )
                .await
                .ok()?
                .ok()?
                .ok()?;
                let info: Info = serde_json::from_value(reply).ok()?;
                (info.session_id == meta.id
                    && info.epoch == meta.epoch
                    && info.pid == meta.pid
                    && info.workspace_id == meta.workspace)
                    .then_some(info)
            });
        }
        while let Some(task) = tasks.join_next().await {
            if let Ok(Some(info)) = task {
                sessions.push(info);
            }
        }
        sessions.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        Ok(sessions)
    })
}

#[cfg(test)]
mod tests;

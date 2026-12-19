//! Per-request staged dependencies. Only manifest-declared inputs and
//! optional debugger marks are read. No editor filesystem roots cross IPC.
use crate::ipc::{Reply, Request, invalid};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use xrack_assets::AssetDatabase;

const PART: usize = 1024 * 1024;
const LIMIT: u64 = 256 * 1024 * 1024;

fn files(raw: &[u8]) -> io::Result<Vec<PathBuf>> {
    if raw.len() > crate::ipc::MAX_SCENE {
        return Err(invalid("Oversized asset manifest"));
    }
    let manifest = AssetDatabase::from_manifest(raw)?;
    let entries: BTreeSet<_> = manifest
        .iter()
        .flat_map(|(_, entry)| entry.inputs.iter().cloned())
        .collect();
    if entries.len() > 4096 || entries.iter().any(|p| !p.starts_with("assets")) {
        return Err(invalid("Workspace inputs must be inside the assets folder"));
    }
    Ok(std::iter::once(PathBuf::from("debug.json"))
        .chain(entries)
        .collect())
}
/// Compare only declared files in two editor-owned immutable snapshots.
/// Debug marks travel separately, even when every mesh and texture can stay.
pub fn same_inputs(left: &Path, right: &Path) -> io::Result<bool> {
    let manifest = fs::read(left.join("assets.json"))?;
    if manifest != fs::read(right.join("assets.json"))? {
        return Ok(false);
    }
    let mut a = vec![0; 64 * 1024];
    let mut b = vec![0; 64 * 1024];
    for name in files(&manifest)?.into_iter().skip(1) {
        let open = |root: &Path| -> io::Result<File> {
            let p = root.join(&name).canonicalize()?;
            if !p.starts_with(root.canonicalize()?) || !p.is_file() {
                return Err(invalid("Invalid workspace input"));
            }
            File::open(p)
        };
        let mut l = open(left)?;
        let mut r = open(right)?;
        let mut remaining = l.metadata()?.len();
        if remaining != r.metadata()?.len() {
            return Ok(false);
        }
        while remaining != 0 {
            let count = remaining.min(a.len() as u64) as usize;
            l.read_exact(&mut a[..count])?;
            r.read_exact(&mut b[..count])?;
            if a[..count] != b[..count] {
                return Ok(false);
            }
            remaining -= count as u64;
        }
    }
    Ok(true)
}

pub fn send(
    base: Option<&Path>,
    mut exchange: impl FnMut(Request, &[u8]) -> io::Result<Reply>,
) -> io::Result<()> {
    stream(base, true, &mut exchange)
}

fn stream(
    base: Option<&Path>,
    include_marks: bool,
    mut exchange: impl FnMut(Request, &[u8]) -> io::Result<Reply>,
) -> io::Result<()> {
    let root = base.map(Path::canonicalize).transpose()?;
    let raw = if let Some(root) = &root {
        let file = root.join("assets.json");
        if !file.symlink_metadata()?.is_file() {
            return Err(invalid("Invalid manifest file"));
        }
        let mut bytes = Vec::new();
        File::open(&file)?
            .take(crate::ipc::MAX_SCENE as u64 + 1)
            .read_to_end(&mut bytes)?;
        bytes
    } else {
        AssetDatabase::default().manifest()?
    };
    let entries = files(&raw)?;
    let mut send = |req, body: &[u8]| match exchange(req, body)? {
        Reply::Stored => Ok(()),
        Reply::Error { message } => Err(invalid(message)),
        _ => Err(invalid("Missing asset acknowledgement")),
    };
    send(Request::PrepareAssets, &raw)?;
    let mut remaining = LIMIT;
    let mut buf = vec![0; PART];
    for (index, name) in entries.iter().enumerate() {
        let file = root
            .as_ref()
            .filter(|_| index != 0 || include_marks)
            .map(|r| r.join(name));
        let mut input = match (&root, file) {
            (Some(root), Some(p)) if index != 0 || p.try_exists()? => {
                let canonical = p.canonicalize()?;
                if !canonical.starts_with(root) || !canonical.is_file() {
                    return Err(invalid("Undeclared workspace resource"));
                }
                Some(File::open(canonical)?)
            }
            _ => None,
        };
        let size = match &input {
            Some(f) => f.metadata()?.len(),
            None => 0,
        };
        if size > remaining || index == 0 && size > 256 * 1024 {
            return Err(invalid("Workspace data budget exceeded"));
        }
        remaining -= size;
        let mut offset = 0;
        loop {
            let n = (size - offset).min(PART as u64) as usize;
            if let Some(f) = &mut input {
                f.read_exact(&mut buf[..n])?;
            }
            send(
                Request::AssetPart {
                    index: index as u32,
                    offset,
                    size,
                },
                &buf[..n],
            )?;
            offset += n as u64;
            if offset == size {
                break;
            }
        }
    }
    Ok(())
}

/// Freeze only declared resources, without editor marks or local paths.
/// The recorder and playback both decode the very same bounded byte stream.
pub fn snapshot(root: &Path) -> io::Result<File> {
    use std::io::Seek;
    let mut output = tempfile::tempfile()?;
    stream(Some(root), false, |part, data| {
        match part {
            Request::PrepareAssets => output.write_all(&(data.len() as u32).to_le_bytes())?,
            Request::AssetPart { index: 0, .. } => return Ok(Reply::Stored),
            Request::AssetPart {
                offset: 0, size, ..
            } => output.write_all(&size.to_le_bytes())?,
            Request::AssetPart { .. } => {}
            _ => return Err(invalid("Unexpected asset record")),
        }
        output.write_all(data)?;
        Ok(Reply::Stored)
    })?;
    output.rewind()?;
    Ok(output)
}

/// Read one snapshot, leaving the input at the next gameplay event. Manifest
/// order defines file names. A recording cannot supply extra destinations.
pub fn read_snapshot(input: &mut impl Read) -> io::Result<crate::assets::Assets> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header) as usize;
    if size > crate::ipc::MAX_SCENE {
        return Err(invalid("Oversized asset manifest"));
    }
    let mut manifest = vec![0; size];
    input.read_exact(&mut manifest)?;
    let mut upload = Upload::begin(&manifest)?;
    upload.part(0, 0, 0, &[])?;
    let mut buffer = vec![0; PART];
    for index in 1..upload.names.len() {
        let mut header = [0; 8];
        input.read_exact(&mut header)?;
        let size = u64::from_le_bytes(header);
        if size > upload.remaining {
            return Err(invalid("Recording asset limit exceeded"));
        }
        let mut offset = 0;
        loop {
            let n = (size - offset).min(PART as u64) as usize;
            input.read_exact(&mut buffer[..n])?;
            upload.part(index as u32, offset, size, &buffer[..n])?;
            offset += n as u64;
            if offset == size {
                break;
            }
        }
    }
    let dir = upload.finish()?;
    crate::assets::Assets::load(dir.path())
}

pub struct Upload {
    root: tempfile::TempDir,
    names: Vec<PathBuf>,
    next: usize,
    file: Option<(File, u64, u64)>,
    remaining: u64,
}
impl Upload {
    pub fn begin(manifest: &[u8]) -> io::Result<Self> {
        let names = files(manifest)?;
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("assets.json"), manifest)?;
        Ok(Self {
            root,
            names,
            next: 0,
            file: None,
            remaining: LIMIT,
        })
    }
    pub fn part(&mut self, index: u32, offset: u64, size: u64, bytes: &[u8]) -> io::Result<()> {
        if index as usize != self.next
            || self.next >= self.names.len()
            || bytes.len() > PART
            || offset > size
            || bytes.len() as u64 > size - offset
            || size > 0 && bytes.is_empty()
            || index == 0 && size > 256 * 1024
        {
            return Err(invalid("Invalid asset fragment"));
        }
        if self.file.is_none() {
            if offset != 0 || size > self.remaining {
                return Err(invalid("Invalid resource size or offset"));
            }
            self.remaining -= size;
            if index == 0 && size == 0 {
                self.next += 1;
                return Ok(());
            }
            let path = self.root.path().join(&self.names[self.next]);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            self.file = Some((File::create_new(path)?, 0, size));
        }
        let Some((file, at, total)) = self.file.as_mut() else {
            return Err(invalid("Missing staged file"));
        };
        if *total != size || *at != offset {
            return Err(invalid("Inconsistent asset fragment"));
        }
        file.write_all(bytes)?;
        *at += bytes.len() as u64;
        if *at == size {
            self.file = None;
            self.next += 1;
        }
        Ok(())
    }
    pub fn finish(self) -> io::Result<tempfile::TempDir> {
        if self.next != self.names.len() || self.file.is_some() {
            return Err(invalid("Incomplete workspace assets"));
        }
        Ok(self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_inputs_are_bounded_detached_and_exclude_debug_marks() -> io::Result<()> {
        use crate::assets::Assets;
        let root = tempfile::tempdir()?;
        let mut db = AssetDatabase::default();
        fs::write(root.path().join("assets.json"), db.manifest()?)?;
        assert_eq!(
            Assets::load(root.path())?.identity,
            Assets::default().identity
        );
        let file = PathBuf::from("assets/triangle.obj");
        fs::create_dir(root.path().join("assets"))?;
        fs::write(
            root.path().join(&file),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )?;
        db.register("triangle.obj", file, BTreeSet::new())?;
        fs::write(root.path().join("assets.json"), db.manifest()?)?;
        let reference = Assets::load(root.path())?.identity;
        fs::write(root.path().join("debug.json"), "local debugger settings")?;
        let mut bytes = Vec::new();
        snapshot(root.path())?.read_to_end(&mut bytes)?;
        drop(root);
        assert!(!bytes.windows(5).any(|w| w == b"local"));
        assert!(read_snapshot(&mut &bytes[..bytes.len() - 1]).is_err());
        assert!(read_snapshot(&mut &u32::MAX.to_le_bytes()[..]).is_err());
        let length = 4 + u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        let mut invalid = bytes.clone();
        invalid[length..length + 8].copy_from_slice(&(LIMIT + 1).to_le_bytes());
        assert!(read_snapshot(&mut invalid.as_slice()).is_err());
        bytes.extend_from_slice(b"event");
        let mut input = bytes.as_slice();
        let decoded = read_snapshot(&mut input)?;
        assert_eq!(input, b"event");
        assert_eq!(decoded.identity, reference);
        assert!(decoded.meshes["triangle.obj"].is_loaded());
        Ok(())
    }
    #[test]
    fn staged_files_follow_the_manifest_and_must_be_complete() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let file = PathBuf::from("assets/nested/object.bin");
        let bytes = vec![42; PART + 7];
        fs::create_dir_all(root.path().join("assets/nested"))?;
        fs::write(root.path().join(&file), &bytes)?;
        let mut db = AssetDatabase::default();
        db.register("object", file.clone(), BTreeSet::new())?;
        let manifest = db.manifest()?;
        fs::write(root.path().join("assets.json"), &manifest)?;
        let mut batch = None;
        send(Some(root.path()), |req, data| {
            match req {
                Request::PrepareAssets => batch = Some(Upload::begin(data)?),
                Request::AssetPart {
                    index,
                    offset,
                    size,
                } => batch.as_mut().unwrap().part(index, offset, size, data)?,
                _ => panic!(),
            }
            Ok(Reply::Stored)
        })?;
        let dir = batch.unwrap().finish()?;
        assert_eq!(fs::read(dir.path().join(file))?, bytes);
        let mut bad = Upload::begin(&manifest)?;
        assert!(bad.part(1, 0, 0, &[]).is_err());
        bad.part(0, 0, 0, &[])?;
        assert!(bad.part(1, 0, LIMIT + 1, b"x").is_err());
        bad.part(1, 0, 9, b"12")?;
        assert!(bad.part(1, 1, 9, b"3").is_err());
        assert!(bad.finish().is_err());
        Ok(())
    }
}

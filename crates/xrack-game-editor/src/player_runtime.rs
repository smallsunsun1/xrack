//! Dependencies of the running desktop executable, supplied by its launcher.
//! An opened project cannot add files from the Studio installation.
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

struct Runtime {
    host: PathBuf,
    libraries: &'static [&'static str],
    metadata: Vec<(&'static str, Vec<u8>)>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Register the linked runtime once, at process startup. The libraries
/// are external files beside this executable. Retain the exact license
/// and optional AOT value table used when the host was initialized.
pub fn register_player_runtime(
    libraries: &'static [&'static str],
    metadata: &[(&'static str, &[u8])],
) -> Result<(), String> {
    let host = std::env::current_exe()
        .and_then(|f| f.canonicalize())
        .map_err(|e| e.to_string())?;
    let data = Runtime::new(host, libraries, metadata).map_err(|e| e.to_string())?;
    RUNTIME
        .set(data)
        .map_err(|_| "Player runtime already registered".to_string())
}

impl Runtime {
    fn new(
        host: PathBuf,
        libraries: &'static [&'static str],
        metadata: &[(&'static str, &[u8])],
    ) -> io::Result<Self> {
        let mut names = BTreeSet::new();
        for name in libraries
            .iter()
            .copied()
            .chain(metadata.iter().map(|item| item.0))
        {
            if name.is_empty()
                || name.starts_with('.')
                || name.ends_with('.')
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_+.".contains(&c))
                || !names.insert(name.to_ascii_lowercase())
            {
                return Err(io::Error::other("Invalid or duplicate player runtime file"));
            }
        }
        if metadata.is_empty() || metadata.iter().any(|v| v.1.is_empty()) {
            return Err(io::Error::other("Incomplete player runtime declaration"));
        }
        Ok(Self {
            host,
            libraries,
            metadata: metadata
                .iter()
                .map(|&(name, bytes)| (name, bytes.to_owned()))
                .collect(),
        })
    }

    fn stage(&self, source: &Path, folder: &Path) -> io::Result<Vec<String>> {
        // Cargo projects can supply a completely separate player. Never
        // transfer the editor's allocator to another executable.
        if source.canonicalize()? != self.host {
            return Ok(vec![]);
        }
        let mut files = Vec::new();
        for &name in self.libraries {
            let path = self.host.with_file_name(name);
            let mut input = File::open(&path).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("Missing player runtime {}: {e}", path.display()),
                )
            })?;
            let info = input.metadata()?;
            if !info.is_file() || info.len() == 0 {
                return Err(io::Error::other(format!(
                    "Invalid player runtime file {name}"
                )));
            }
            let mut output = File::create_new(folder.join(name))?;
            if io::copy(&mut input, &mut output)? != info.len() {
                return Err(io::Error::other(format!(
                    "Incomplete player runtime file {name}"
                )));
            }
            files.push(name.into());
        }
        for (name, data) in &self.metadata {
            File::create_new(folder.join(name))?.write_all(data)?;
            files.push((*name).into());
        }
        Ok(files)
    }
}

/// The caller publishes its temporary directory only after all files pass.
pub(crate) fn stage_support(source: &Path, folder: &Path) -> io::Result<Vec<String>> {
    match RUNTIME.get() {
        Some(runtime) => runtime.stage(source, folder),
        None => Ok(vec![]),
    }
}

pub(crate) fn stage_player(source: &Path, destination: &Path) -> io::Result<()> {
    let folder = destination
        .parent()
        .ok_or_else(|| io::Error::other("Missing player directory"))?;
    fs::copy(source, destination)?;
    xrack_assets::native::stage_player_assets(source, destination)?;
    stage_support(source, folder)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runtime_only_travels_with_its_declaring_host() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let host = dir.join("studio.exe");
        let alternate = dir.join("game.exe");
        let out = dir.join("ready");
        fs::create_dir(&out)?;
        fs::write(&host, b"studio")?;
        fs::write(&alternate, b"game")?;
        fs::write(dir.join("unrelated.dll"), b"nothing")?;
        let note = &[("notice.txt", &b"notice"[..])];
        let files = Runtime::new(
            host.canonicalize()?,
            &["linked.dll", "linked-helper.dll"],
            note,
        )?;
        assert!(files.stage(&alternate, &out)?.is_empty());
        assert!(files.stage(&host, &out).is_err());
        fs::write(dir.join("linked.dll"), b"allocator")?;
        fs::write(dir.join("linked-helper.dll"), b"helper")?;
        assert_eq!(files.stage(&host, &out)?.len(), 3);
        assert_eq!(fs::read(out.join("linked-helper.dll"))?, b"helper");
        assert_eq!(fs::read(out.join("notice.txt"))?, b"notice");
        assert!(!out.join("unrelated.dll").exists());
        assert!(Runtime::new(host.clone(), &["a.dll", "A.dll"], note).is_err());
        assert!(Runtime::new(host, &["../other.dll"], note).is_err());
        let mut table = b"project literals".to_vec();
        let preview = Runtime::new(
            alternate.canonicalize()?,
            &[],
            &[("studio-values.json", &table)],
        )?;
        table.fill(0);
        assert_eq!(preview.stage(&alternate, &out)?, ["studio-values.json"]);
        assert_eq!(
            fs::read(out.join("studio-values.json"))?,
            b"project literals"
        );
        Ok(())
    }
}

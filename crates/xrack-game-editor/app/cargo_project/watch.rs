//! One worker owns Cargo. Watch only code and declared local dependency
//! roots. The editor keeps rendering even if an incremental build fails.
use super::{Build, Project, invalid};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime},
};

type Stamp = BTreeMap<PathBuf, (SystemTime, u64)>;

fn visit(path: &Path, files: &mut Stamp) -> io::Result<()> {
    if files.len() > 100_000 {
        return Err(invalid("Cargo source watch exceeds the file limit"));
    }
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if !matches!(
                entry.file_name().to_str(),
                Some("target" | ".git" | ".tools" | ".xrack" | ".cache")
            ) {
                visit(&entry.path(), files)?;
            }
        }
    } else if metadata.is_file()
        && matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("rs" | "toml" | "lock" | "xr" | "wgsl" | "ftl")
        )
    {
        files.insert(path.to_path_buf(), (metadata.modified()?, metadata.len()));
    }
    Ok(())
}
fn stamp(build: &Build) -> io::Result<Stamp> {
    let mut result = BTreeMap::new();
    for path in &build.sources {
        if path.try_exists()?
            && !build
                .sources
                .iter()
                .any(|p| path != p && path.starts_with(p))
        {
            visit(path, &mut result)?;
        }
    }
    let catalog = build.content.join("assets.json");
    if catalog.try_exists()? {
        let meta = fs::symlink_metadata(&catalog)?;
        result.insert(catalog, (meta.modified()?, meta.len()));
        if let Ok(library) = xrack_game_editor::game_content::Library::open(&build.content)
            && let Ok(files) = library.db.resolve(&build.content)
        {
            for path in files.dependents().keys() {
                let meta = fs::metadata(path)?;
                result.insert(path.to_path_buf(), (meta.modified()?, meta.len()));
            }
        }
    }
    for name in ["Cargo.toml", "Cargo.lock", ".cargo/config.toml"] {
        let path = build.workspace.join(name);
        if path.try_exists()? {
            visit(&path, &mut result)?;
        }
    }
    Ok(result)
}
/// An immutable executable for each outstanding player. Keep at most one
/// unclaimed build and retain the last accepted player for reconnection.
fn freeze(exe: &Path) -> io::Result<tempfile::TempPath> {
    let path = tempfile::Builder::new()
        .prefix("xrack-player-")
        .suffix(std::env::consts::EXE_SUFFIX)
        .tempfile()?
        .into_temp_path();
    fs::copy(exe, &path)?;
    Ok(path)
}
type Latest = std::sync::Arc<std::sync::Mutex<Option<io::Result<tempfile::TempPath>>>>;
pub(crate) struct Watch {
    stop: mpsc::Sender<()>,
    changes: Latest,
    current: tempfile::TempPath,
    candidate: Option<tempfile::TempPath>,
}
impl Watch {
    pub(crate) fn start(project: Project, build: &Build, exe: &Path) -> io::Result<Self> {
        let current = freeze(exe)?;
        let (stop, halt) = mpsc::channel();
        let changes = Latest::default();
        let worker = changes.clone();
        let mut build = build.clone();
        let mut seen = stamp(&build)?;
        thread::Builder::new()
            .name("studio-cargo".into())
            .spawn(move || {
                let publish = |result| {
                    if let Ok(mut latest) = worker.lock() {
                        *latest = Some(result);
                    }
                };
                let mut error = None;
                let mut pending = false;
                while matches!(
                    halt.recv_timeout(Duration::from_millis(450)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    match stamp(&build) {
                        Err(e) => {
                            if error.as_ref() != Some(&e.to_string()) {
                                error = Some(e.to_string());
                                publish(Err(e));
                            }
                            continue;
                        }
                        Ok(next) if next != seen || error.take().is_some() => {
                            seen = next;
                            pending = true;
                            continue;
                        }
                        Ok(_) if !pending => continue,
                        _ => {}
                    }
                    pending = false;
                    let result = (|| {
                        let next = project.resolve()?;
                        if next.content != build.content
                            || next.package != build.package
                            || next.bin != build.bin
                        {
                            return Err(invalid("Cargo game target changed. Reopen the project."));
                        }
                        build = next;
                        let before = stamp(&build)?;
                        let executable = build.compile(true, false, None)?;
                        if stamp(&build)? != before {
                            pending = true;
                            return Ok(None);
                        }
                        seen = before;
                        Ok(Some(freeze(&executable)?))
                    })();
                    match result {
                        Ok(None) => continue,
                        Ok(Some(path)) => publish(Ok(path)),
                        Err(e) => publish(Err(e)),
                    }
                }
            })?;
        Ok(Self {
            stop,
            changes,
            current,
            candidate: None,
        })
    }
    pub(crate) fn initial(&self) -> &Path {
        &self.current
    }
    pub(crate) fn poll(&mut self) -> Option<io::Result<PathBuf>> {
        let result = self.changes.try_lock().ok()?.take()?;
        self.candidate = None;
        Some(result.map(|path| {
            let exe = path.to_path_buf();
            self.candidate = Some(path);
            exe
        }))
    }
    pub(crate) fn finish(&mut self, accepted: bool) -> PathBuf {
        if let Some(path) = self.candidate.take()
            && accepted
        {
            self.current = path;
        }
        self.current.to_path_buf()
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_or_superseded_players_never_replace_the_last_good_binary() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("sample");
        fs::write(&input, "first")?;
        let mut state = Watch {
            stop: mpsc::channel().0,
            changes: Latest::default(),
            current: freeze(&input)?,
            candidate: None,
        };
        let first = state.initial().to_owned();
        fs::write(&input, "broken")?;
        *state.changes.lock().unwrap() = Some(freeze(&input));
        let bad = state.poll().unwrap()?;
        assert_eq!(state.finish(false), first);
        assert!(!bad.exists());
        assert_eq!(fs::read_to_string(&first)?, "first");
        fs::write(&input, "new")?;
        *state.changes.lock().unwrap() = Some(freeze(&input));
        let new = state.poll().unwrap()?;
        assert_eq!(state.finish(true), new);
        assert!(!first.exists());
        assert_eq!(fs::read_to_string(new)?, "new");
        Ok(())
    }
}

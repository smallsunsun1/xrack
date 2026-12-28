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
// Keep the exact imports selected by the compiler. Watching every image
// under a workspace also picks up captures and exported installations.
fn asset_inputs(exe: &Path, manifest: &Path) -> io::Result<Vec<PathBuf>> {
    let path = exe.with_file_name("xrack_ui.rs.inputs.json");
    if !exe.with_file_name("xrack_ui.xra").is_file() || !path.try_exists()? {
        return Ok(Vec::new());
    }
    let base = manifest
        .parent()
        .ok_or_else(|| invalid("Missing Cargo project directory"))?;
    let inputs: Vec<PathBuf> = serde_json::from_slice(&fs::read(path)?)?;
    Ok(inputs.into_iter().map(|p| base.join(p)).collect())
}

fn stamp(build: &Build, assets: &[PathBuf]) -> io::Result<Stamp> {
    let mut result = BTreeMap::new();
    for path in assets {
        match fs::metadata(path) {
            Ok(meta) => {
                result.insert(path.clone(), (meta.modified()?, meta.len()));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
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
pub(super) struct Frozen {
    _root: tempfile::TempDir,
    pub(super) path: PathBuf,
}

pub(super) fn freeze(exe: &Path) -> io::Result<Frozen> {
    let root = tempfile::Builder::new().prefix("xrack-player-").tempdir()?;
    let path = root.path().join(
        exe.file_name()
            .ok_or_else(|| invalid("Missing Cargo game name"))?,
    );
    fs::copy(exe, &path)?;
    xrack_assets::native::stage_player_assets(exe, &path)?;
    Ok(Frozen { _root: root, path })
}
type Latest = std::sync::Arc<std::sync::Mutex<Option<io::Result<Frozen>>>>;
pub(crate) struct Watch {
    stop: mpsc::Sender<()>,
    changes: Latest,
    current: Frozen,
    candidate: Option<Frozen>,
}
impl Watch {
    pub(crate) fn start(project: Project, build: &Build, exe: &Path) -> io::Result<Self> {
        let current = freeze(exe)?;
        let (stop, halt) = mpsc::channel();
        let changes = Latest::default();
        let worker = changes.clone();
        let mut build = build.clone();
        let mut assets = asset_inputs(exe, &build.manifest)?;
        let mut seen = stamp(&build, &assets)?;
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
                    match stamp(&build, &assets) {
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
                            || next.studio_bin != build.studio_bin
                        {
                            return Err(invalid("Cargo game target changed. Reopen the project."));
                        }
                        build = next;
                        let before = stamp(&build, &assets)?;
                        let ui = build.cook_ui()?;
                        let executable = build.compile_prepared(true, false, None, ui.as_ref())?;
                        if stamp(&build, &assets)? != before {
                            pending = true;
                            return Ok(None);
                        }
                        let next = asset_inputs(&executable, &build.manifest)?;
                        let snapshot = freeze(&executable)?;
                        if stamp(&build, &assets)? != before {
                            pending = true;
                            return Ok(None);
                        }
                        seen = if next == assets {
                            before
                        } else {
                            stamp(&build, &next)?
                        };
                        assets = next;
                        Ok(Some(snapshot))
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
        &self.current.path
    }
    pub(crate) fn poll(&mut self) -> Option<io::Result<PathBuf>> {
        let result = self.changes.try_lock().ok()?.take()?;
        self.candidate = None;
        Some(result.map(|path| {
            let exe = path.path.clone();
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
        self.current.path.clone()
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
    fn only_declared_art_changes_a_cargo_players_stamp() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let workspace = dir.path().canonicalize()?;
        let host = workspace.join("host.exe");
        fs::write(workspace.join("xrack_ui.xra"), "archive")?;
        fs::write(
            workspace.join("xrack_ui.rs.inputs.json"),
            br#"["hero.glb"]"#,
        )?;
        let settings = Build {
            external_ui: None,
            studio_bin: None,
            web_fonts: vec![],
            manifest: workspace.join("Cargo.toml"),
            content: workspace.clone(),
            bin: "host".into(),
            package: "demo".into(),
            workspace: workspace.clone(),
            sources: vec![workspace.clone()],
            extensions: Vec::new(),
            offline: true,
            locked: true,
        };
        let paths = asset_inputs(&host, &settings.manifest)?;
        let hero = workspace.join("hero.glb");
        fs::write(&hero, "first")?;
        let prior = stamp(&settings, &paths)?;
        fs::write(workspace.join("private.png"), "shot")?;
        assert_eq!(prior, stamp(&settings, &paths)?);
        fs::write(&hero, "second")?;
        assert_ne!(prior, stamp(&settings, &paths)?);
        fs::remove_file(hero)?;
        assert_ne!(prior, stamp(&settings, &paths)?);
        Ok(())
    }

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

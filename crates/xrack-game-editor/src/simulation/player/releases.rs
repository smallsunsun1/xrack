//! Host-managed, immutable Studio content slots. No networking or trust
//! decisions live here. Install from a verified manifest and byte source.
use super::{GameProfile, PlayerProject, invalid};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use xrack_assets::cook::CookIndex;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slots {
    active: String,
    previous: Option<String>,
    #[serde(default)]
    progress: Option<String>,
    #[serde(default)]
    previous_progress: Option<String>,
}

/// Use one private root and one independent save directory per game. Existing
/// PlayerProject handles remain valid across a successful activation.
pub struct PlayerStore {
    root: PathBuf,
    saves: PathBuf,
    host: GameProfile,
    streaming: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Update {
    Bootstrap,
    Strict,
    Upgrade,
}

impl PlayerStore {
    pub fn new(root: &Path, saves: &Path, host: GameProfile) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let saves = saves.canonicalize()?;
        if !root.is_dir() || !saves.is_dir() || root.starts_with(&saves) || saves.starts_with(&root)
        {
            return Err(invalid(
                "Choose distinct private content and save directories",
            ));
        }
        Ok(Self {
            root,
            saves,
            host,
            streaming: false,
        })
    }
    /// Decode the active level and preload only one adjacent level.
    pub fn streaming(mut self) -> Self {
        self.streaming = true;
        self
    }

    fn lock(&self) -> io::Result<File> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("update.lock"))?;
        file.try_lock().map_err(io::Error::other)?;
        Ok(file)
    }
    fn slots(&self) -> io::Result<Option<Slots>> {
        let file = match File::open(self.root.join("slots.json")) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if !file.metadata()?.is_file() || file.metadata()?.len() > 1024 {
            return Err(invalid("Invalid player slots"));
        }
        let slots: Slots = serde_json::from_reader(file.take(1025))?;
        for name in std::iter::once(&slots.active).chain(slots.previous.iter()) {
            if !name.strip_prefix("release-").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            }) {
                return Err(invalid("Invalid player release name"));
            }
        }
        for name in slots.progress.iter().chain(slots.previous_progress.iter()) {
            if !name
                .strip_prefix("progress-")
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
            {
                return Err(invalid("Invalid save branch"));
            }
        }
        Ok(Some(slots))
    }
    fn publish(&self, slots: &Slots) -> io::Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(&self.root)?;
        temp.write_all(&serde_json::to_vec(slots)?)?;
        temp.as_file().sync_all()?;
        temp.persist(self.root.join("slots.json"))
            .map_err(|e| e.error)?;
        Ok(())
    }
    fn release(&self, name: &str) -> io::Result<(CookIndex, PathBuf)> {
        let dir = self.root.join(name);
        let tree = dir.join("content");
        if tree.canonicalize()? != tree {
            return Err(invalid("Expected a local release directory"));
        }
        let index = CookIndex::read(&dir)?;
        if index.profile() != "portable-1" {
            return Err(invalid("Unsupported player package"));
        }
        Ok((index, tree))
    }
    fn open_slot(&self, name: &str, progress: Option<&String>) -> io::Result<PlayerProject> {
        let (index, tree) = self.release(name)?;
        index.verify(&tree)?;
        let mut project = PlayerProject::load(&tree, self.host.clone(), self.streaming)?;
        project.progress = progress.map(|name| (self.saves.clone(), name.clone()));
        project.save_root(&self.saves)?;
        Ok(project)
    }
    /// Seed private storage once. A restart must not downgrade a downloaded
    /// update merely because an older embedded bundle still ships in the app.
    pub fn bootstrap<R: Read>(
        &self,
        index: &CookIndex,
        budget: u64,
        fetch: impl FnMut(&Path, u64) -> io::Result<R>,
    ) -> io::Result<PlayerProject> {
        self.stage(index, budget, fetch, Update::Bootstrap)
    }
    pub fn current(&self) -> io::Result<PlayerProject> {
        let slots = self.slots()?.ok_or_else(|| invalid("No installed game"))?;
        self.open_slot(&slots.active, slots.progress.as_ref())
    }
    fn check_saves(&self, project: &PlayerProject) -> io::Result<()> {
        for i in 0..project.catalog().names().len() {
            let mut trial = project.start(i, &self.saves)?;
            trial.verify_cells()?;
            trial.advance(1)?;
        }
        Ok(())
    }

    /// Use this on a loading screen with gameplay suspended. All levels,
    /// installed saves and module requirements are tested before activation.
    /// No release directory is ever reused, including after rollback.
    pub fn install<R: Read>(
        &self,
        index: &CookIndex,
        budget: u64,
        fetch: impl FnMut(&Path, u64) -> io::Result<R>,
    ) -> io::Result<PlayerProject> {
        self.stage(index, budget, fetch, Update::Strict)
    }
    /// Explicitly migrate every existing named save into a new branch.
    /// Only the slots manifest switches visibility. Both original files and
    /// live handles stay valid if any level fails or the update is rolled back.
    pub fn install_upgrading<R: Read>(
        &self,
        index: &CookIndex,
        budget: u64,
        fetch: impl FnMut(&Path, u64) -> io::Result<R>,
    ) -> io::Result<PlayerProject> {
        self.stage(index, budget, fetch, Update::Upgrade)
    }

    fn upgrade_progress(
        &self,
        old: &PlayerProject,
        next: &mut PlayerProject,
    ) -> io::Result<tempfile::TempDir> {
        let source = old.save_root(&self.saves)?;
        let staging = tempfile::Builder::new()
            .prefix("progress-")
            .tempdir_in(&self.saves)?;
        let name = staging
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("Missing save branch name"))?
            .to_owned();
        for (from, level) in old.catalog.names().iter().enumerate() {
            let file = format!("{level}.xrsave");
            let path = source.join(&file);
            match path.symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
                Ok(m) if m.is_file() => {}
                _ => return Err(invalid("Expected a regular save file")),
            }
            let to = next
                .catalog
                .names()
                .iter()
                .position(|s| s == level)
                .ok_or_else(|| io::Error::other(format!("Cannot upgrade removed level {level}")))?;
            let before = super::read_map(&old.root, &old.catalog, from)?;
            let after = super::read_map(&next.root, &next.catalog, to)?;
            let saved = xrack_game::save::SceneSave::read(&path)?;
            next.profile
                .upgrade_save(&before, &after, &saved)?
                .write(&staging.path().join(file))?;
        }
        if source.join("last-scene").try_exists()? {
            let level = &old.catalog.names()[old.last_level(&self.saves)?];
            if next.catalog.names().contains(level) {
                let mut marker = File::create_new(staging.path().join("last-scene"))?;
                marker.write_all(level.as_bytes())?;
                marker.sync_all()?;
            }
        }
        next.progress = Some((self.saves.clone(), name));
        Ok(staging)
    }

    fn stage<R: Read>(
        &self,
        index: &CookIndex,
        budget: u64,
        fetch: impl FnMut(&Path, u64) -> io::Result<R>,
        update: Update,
    ) -> io::Result<PlayerProject> {
        if index.profile() != "portable-1" {
            return Err(invalid("Unsupported player package"));
        }
        let _guard = self.lock()?;
        let slots = self.slots()?;
        if update == Update::Bootstrap
            && let Some(slots) = &slots
        {
            return self.open_slot(&slots.active, slots.progress.as_ref());
        }
        let progress = slots.as_ref().and_then(|s| s.progress.clone());
        let active = slots.map(|s| s.active);
        let base = active.as_deref().map(|id| self.release(id)).transpose()?;
        let staging = tempfile::Builder::new()
            .prefix("release-")
            .tempdir_in(&self.root)?;
        let tree = staging.path().join("content");
        index.install_from(
            base.as_ref().map(|(i, p)| (i, p.as_path())),
            &tree,
            budget,
            fetch,
        )?;
        let mut manifest = File::create_new(staging.path().join("bundle.json"))?;
        manifest.write_all(&index.encode()?)?;
        manifest.sync_all()?;
        let mut project = PlayerProject::load(&tree, self.host.clone(), self.streaming)?;
        let staged_progress = if update == Update::Upgrade {
            let name = active
                .as_deref()
                .ok_or_else(|| invalid("Install the original release before migrating saves"))?;
            let old = self.open_slot(name, progress.as_ref())?;
            Some(self.upgrade_progress(&old, &mut project)?)
        } else {
            project.progress = progress.clone().map(|name| (self.saves.clone(), name));
            None
        };
        if update == Update::Bootstrap && self.streaming {
            // Embedded content was preflighted before shipping. Do not decode
            // every inactive level during first launch. Updates and rollback
            // still require a complete compatibility trial before activation.
            let _entry = project.start(project.last_level(&self.saves)?, &self.saves)?;
        } else {
            self.check_saves(&project)?;
        }
        let name = staging
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("Missing release name"))?
            .to_owned();
        self.publish(&Slots {
            active: name,
            previous: active,
            progress: project.progress.as_ref().map(|(_, name)| name.clone()),
            previous_progress: progress,
        })?;
        if let Some(branch) = staged_progress {
            let _published = branch.keep();
        }
        let _published = staging.keep();
        Ok(project)
    }
    pub fn rollback(&self) -> io::Result<PlayerProject> {
        let _guard = self.lock()?;
        let slots = self.slots()?.ok_or_else(|| invalid("No installed game"))?;
        let name = slots
            .previous
            .ok_or_else(|| invalid("No previous release"))?;
        let project = self.open_slot(&name, slots.previous_progress.as_ref())?;
        self.check_saves(&project)?;
        self.publish(&Slots {
            active: name,
            previous: Some(slots.active),
            progress: slots.previous_progress,
            previous_progress: slots.progress,
        })?;
        Ok(project)
    }
}

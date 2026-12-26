//! Portable player for installed Studio content. The host supplies trusted
//! Rust modules, a writable save directory and a monotonic foreground clock.
use super::{Assets, Build, GameProfile, Simulation, invalid};
use std::{
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use xrack_game::{map::MapFile, save::SceneSave, scenes::SceneCatalog};

pub(crate) fn scene_path(root: &Path, catalog: &SceneCatalog, i: usize) -> io::Result<PathBuf> {
    let file = root.join(catalog.file(i)?);
    if file.canonicalize()? != file || !file.is_file() {
        return Err(invalid("Scene files must be inside project"));
    }
    Ok(file)
}

pub(crate) fn read_catalog(root: &Path) -> io::Result<(SceneCatalog, Option<Vec<u8>>)> {
    let manifest = root.join("scenes.json");
    let original = if manifest.try_exists()? {
        if manifest.canonicalize()? != manifest
            || !manifest.is_file()
            || manifest.metadata()?.len() > xrack_game::scenes::MAX_CATALOG_BYTES as u64
        {
            return Err(invalid("Invalid scene directory"));
        }
        Some(fs::read(&manifest)?)
    } else {
        None
    };
    let catalog = original
        .as_deref()
        .map(SceneCatalog::decode)
        .transpose()?
        .unwrap_or_default();
    Ok((catalog, original))
}

/// Immutable installation shared by levels. Open a new project on a release
/// change so active worlds retain their original assets and module versions.
pub struct PlayerProject {
    interface: crate::interface::ProjectInterface,
    root: PathBuf,
    catalog: SceneCatalog,
    profile: GameProfile,
    assets: Rc<Assets>,
    stream: Option<stream::Levels>,
    // A migrated installation owns a private save branch. Old project
    // handles keep the original branch through activation and rollback.
    progress: Option<(PathBuf, String)>,
}
impl PlayerProject {
    pub fn open(root: &Path, host: GameProfile) -> io::Result<Self> {
        Self::load(root, host, false)
    }
    pub fn open_streaming(root: &Path, host: GameProfile) -> io::Result<Self> {
        Self::load(root, host, true)
    }
    fn load(root: &Path, host: GameProfile, streaming: bool) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if root.join("game.json").try_exists()? {
            return Err(invalid("Connected games require their own native player"));
        }
        let (catalog, _) = read_catalog(&root)?;
        let mut profile = host.resolve(&catalog)?;
        let interface = crate::interface::ProjectInterface::load(&root, &catalog, &profile)?;
        profile.configure_play(&catalog, &interface);
        for i in 0..catalog.names().len() {
            scene_path(&root, &catalog, i)?;
        }
        let (assets, stream) = if streaming {
            (
                Rc::new(Assets::default()),
                Some(stream::Levels::open(&root, &catalog)?),
            )
        } else {
            (Rc::new(Assets::load(&root)?), None)
        };
        Ok(Self {
            interface,
            root,
            catalog,
            profile,
            assets,
            stream,
            progress: None,
        })
    }
    pub fn catalog(&self) -> &SceneCatalog {
        &self.catalog
    }
    pub fn interface(&self) -> &crate::interface::ProjectInterface {
        &self.interface
    }
    /// Eager assets only. Streaming projects expose loaded assets on the session.
    pub fn assets(&self) -> &Assets {
        &self.assets
    }

    fn save_root(&self, saves: &Path) -> io::Result<PathBuf> {
        let saves = saves.canonicalize()?;
        if !saves.is_dir() || saves.starts_with(&self.root) {
            return Err(invalid("Choose a separate save directory"));
        }
        if let Some((base, branch)) = &self.progress {
            if base != &saves {
                return Err(invalid("Use the save directory supplied to PlayerStore"));
            }
            let path = saves.join(branch);
            if !path.is_dir() || path.canonicalize()? != path {
                return Err(invalid("Missing or invalid release save directory"));
            }
            return Ok(path);
        }
        Ok(saves)
    }

    /// Resume the last saved scene by name, even after a catalog reorder.
    /// An update may remove a scene. Its save stays intact for rollback.
    pub fn last_level(&self, saves: &Path) -> io::Result<usize> {
        last_scene(&self.catalog, &self.save_root(saves)?)
    }
    fn level_content(&self, index: usize) -> io::Result<(xrack_game::map::WorldMap, Rc<Assets>)> {
        self.catalog.file(index)?;
        let (map, assets) = if let Some(stream) = &self.stream {
            stream.get(&self.root, &self.catalog, index, &self.profile)?
        } else {
            (
                read_map(&self.root, &self.catalog, index)?,
                self.assets.clone(),
            )
        };
        Ok((map, assets))
    }

    /// Start the fixed-step session used by a dedicated state server.
    /// Validate the same installed scene and assets as the foreground player.
    pub fn start_authority(&self, index: usize) -> io::Result<crate::play::Session> {
        let (map, assets) = self.level_content(index)?;
        let mut session = Simulation::construct(
            map,
            assets,
            false,
            Default::default(),
            Build::Initial,
            &self.profile,
        )?
        .session;
        session.enter_level(&self.catalog.names()[index], None)?;
        session.pause(false);
        Ok(session)
    }

    /// The save directory must be private to this game and outside the
    /// installation. Invalid or incompatible saves are never silently replaced.
    pub fn start(&self, index: usize, saves: &Path) -> io::Result<PlayerSession> {
        let (map, assets) = self.level_content(index)?;
        let saves = self.save_root(saves)?;
        let slot = saves.join(format!("{}.xrsave", self.catalog.names()[index]));
        let saved = match slot.symlink_metadata() {
            Ok(m) if m.is_file() => Some(SceneSave::read(&slot)?),
            Ok(_) => return Err(invalid("Expected a regular save file")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if saved
            .as_ref()
            .and_then(SceneSave::progress)
            .is_some_and(|p| p.route.current != self.catalog.names()[index])
        {
            return Err(invalid("Saved player progress belongs to another level"));
        }
        let build = saved.as_ref().map_or(Build::Initial, Build::Restore);
        let mut simulation =
            Simulation::construct(map, assets, false, Default::default(), build, &self.profile)?;
        if simulation.session.campaign().is_none() {
            simulation
                .session
                .enter_level(&self.catalog.names()[index], None)?;
        }
        // A raw editor restore is paused for inspection. A foreground player
        // must accept the first input even before its frame clock has started.
        simulation.session.pause(false);
        let pages = cells::Pages::open(&self.root, &self.catalog.file(index)?)?;
        let mut player = PlayerSession {
            pages,
            simulation,
            slot,
            suspended: false,
            last_frame: None,
            remainder: Duration::ZERO,
            redraw: false,
        };
        let centers = player.local_centers();
        if let Some(pages) = &mut player.pages {
            pages.prime(&centers)?;
        }
        Ok(player)
    }
}

/// No window or renderer is required. Feed monotonic timestamps from the
/// host's frame callback. The first frame after a resume only resets the epoch.
pub struct PlayerSession {
    pub simulation: Simulation,
    pages: Option<cells::Pages>,
    slot: PathBuf,
    suspended: bool,
    last_frame: Option<Duration>,
    remainder: Duration,
    redraw: bool,
}
impl PlayerSession {
    pub fn assets(&self) -> &Assets {
        &self.simulation.assets
    }
    pub fn has_skill(&self) -> bool {
        let session = &self.simulation.session;
        session.hero().is_some_and(|entity| {
            session
                .runtime
                .app
                .world
                .has::<xrack_game::combat::Skill>(entity)
        })
    }
    pub fn move_to(&mut self, target: [f64; 2]) -> io::Result<()> {
        if self.suspended {
            return Err(invalid("Player is suspended"));
        }
        self.simulation
            .session
            .direct_ground(&self.simulation.source, target, None)
    }
    pub fn save(&self) -> io::Result<()> {
        self.simulation
            .session
            .save(&self.simulation.source, &self.slot)?;
        mark_scene(&self.slot)
    }
    pub fn has_save(&self) -> io::Result<bool> {
        self.slot.try_exists()
    }
    pub fn set_suspended(&mut self, paused: bool) {
        self.suspended = paused;
        self.last_frame = None;
        self.simulation.session.pause(paused);
        self.redraw = true;
    }
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }
    /// Discard wall time spent on a loading screen without changing ticks.
    pub fn reset_frame_clock(&mut self) {
        self.last_frame = None;
    }
    pub fn display_fraction(&self) -> f64 {
        if self.suspended {
            1.
        } else {
            self.remainder.as_secs_f64()
                / self
                    .simulation
                    .session
                    .runtime
                    .app
                    .time()
                    .delta
                    .as_secs_f64()
        }
    }
    /// A failed write must still pause the game. The caller may retry save().
    pub fn suspend(&mut self) -> io::Result<()> {
        self.set_suspended(true);
        self.save()
    }
    pub fn resume(&mut self) {
        if self.suspended {
            self.set_suspended(false);
        }
    }
    pub fn frame(&mut self, now: Duration) -> io::Result<u64> {
        if self.suspended {
            return Ok(0);
        }
        let Some(prev) = self.last_frame else {
            self.last_frame = Some(now);
            return Ok(0);
        };
        let elapsed = now
            .checked_sub(prev)
            .ok_or_else(|| invalid("Non-monotonic frame clock"))?;
        let plan = xrack_game::session::FramePlan::player(
            self.simulation.session.runtime.app.time(),
            self.remainder,
            elapsed,
        )
        .map_err(io::Error::other)?;
        let before = self.simulation.tick();
        if plan.steps != 0 {
            for _ in 0..plan.steps {
                xrack_game::play::Realtime::pulse(&mut self.simulation.session)
                    .map_err(io::Error::other)?;
            }
            self.simulation.sample();
        }
        let count = self.simulation.tick() - before;
        self.remainder = plan.remainder;
        let alpha = self.display_fraction();
        self.redraw |= self.simulation.session.present(alpha) || plan.steps > 0;
        self.last_frame = Some(now);
        Ok(count)
    }
    fn advance(&mut self, count: u32) -> io::Result<()> {
        let tick = self
            .simulation
            .tick()
            .checked_add(u64::from(count))
            .ok_or_else(|| invalid("Simulation tick overflow"))?;
        self.simulation.advance_to_tick(u128::from(tick))
    }
}

fn read_map(
    root: &Path,
    catalog: &SceneCatalog,
    index: usize,
) -> io::Result<xrack_game::map::WorldMap> {
    let file = scene_path(root, catalog, index)?;
    let map = MapFile::new(file).load(|_| Ok(()))?;
    // Cook resolves scripts into the scene. Verify the companion file
    // instead of executing a different program after package validation.
    for (name, source) in crate::logic::files::groups(&map)? {
        let path = crate::logic::files::path(root, &name, false)?;
        if crate::logic::files::read(&path)? != source {
            return Err(invalid("Linked source differs from the cooked scene"));
        }
    }

    Ok(map)
}

mod cells;
pub use cells::{CellUsage, StaticVisual};
mod stream;
pub use stream::LoadStatus;
mod releases;
pub use releases::PlayerStore;

#[cfg(test)]
mod tests;

pub(crate) fn last_scene(catalog: &SceneCatalog, saves: &Path) -> io::Result<usize> {
    let slot = saves.join("last-scene");
    match slot.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(catalog.entry()),
        Err(e) => Err(e),
        Ok(meta) if meta.is_file() && meta.len() <= 64 => {
            let name = fs::read_to_string(slot)?;
            Ok(catalog
                .names()
                .iter()
                .position(|n| n == &name)
                .unwrap_or(catalog.entry()))
        }
        _ => Err(invalid("Invalid last scene record")),
    }
}

pub(crate) fn mark_scene(slot: &Path) -> io::Result<()> {
    use std::io::Write;
    let dir = slot
        .parent()
        .ok_or_else(|| invalid("Invalid save directory"))?;
    let name = slot
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("Invalid scene name"))?;
    let mut marker = tempfile::NamedTempFile::new_in(dir)?;
    marker.write_all(name.as_bytes())?;
    marker.as_file().sync_all()?;
    marker
        .persist(dir.join("last-scene"))
        .map_err(|e| e.error)?;
    Ok(())
}

use super::{Manifest, invalid, valid_id};
use crate::{
    Game,
    map::{MAX_MAP_BYTES, MapFile, WorldMap},
};
use std::{
    io,
    path::{Path, PathBuf},
};

/// A name that belongs to a validated catalog. File paths always derive from
/// the catalog entry. A user-provided string is only a lookup key.
#[derive(Clone, Copy, Debug)]
pub struct Level<'a> {
    id: &'a str,
}

impl Manifest {
    pub fn select(&self, requested: Option<&str>) -> io::Result<Level<'_>> {
        let requested = requested.unwrap_or(&self.entry);
        let id = self
            .levels
            .iter()
            .find(|id| id.as_str() == requested)
            .filter(|id| valid_id(id))
            .ok_or_else(|| invalid("Unknown project level"))?;
        Ok(Level { id })
    }

    /// Hosts that can resolve a Studio workspace still require the same
    /// game ID, scene schema and extension contract as native players.
    pub fn check_game(&self, game: &str) -> io::Result<()> {
        self.validate()?;
        if self.game != game
            || self.scene_schema.unwrap_or(1) != 1
            || self.workspace.is_some_and(|v| v != 1)
            || !self.requires.is_empty()
        {
            return Err(invalid("Game or scene schema requires a different host"));
        }
        Ok(())
    }

    /// Only self-contained levels can enter a native server without a script host.
    pub fn native_level(&self, game: &str, requested: Option<&str>) -> io::Result<Level<'_>> {
        self.check_game(game)?;
        if self.workspace.is_some() {
            return Err(invalid("A linked project requires the project host"));
        }
        self.select(requested)
    }
}

impl<'a> Level<'a> {
    pub fn id(self) -> &'a str {
        self.id
    }
    pub fn file_name(self) -> String {
        format!("{}.tmj", self.id)
    }
    pub fn path(self, root: &Path) -> io::Result<PathBuf> {
        let path = root.join(self.file_name());
        if !path.symlink_metadata()?.is_file() {
            return Err(invalid("Expected a regular level file"));
        }
        Ok(path)
    }

    pub fn load(self, root: &Path) -> io::Result<WorldMap> {
        MapFile::new(self.path(root)?).load(|_| Ok(()))
    }

    /// Resolve one selected map. The callback can borrow immutable package
    /// data or return owned bytes from a stream. Enforce the limit again on
    /// decode in case the provider doesn't implement bounded reads.
    pub fn load_with<B: AsRef<[u8]>>(
        self,
        read: impl FnOnce(&str, usize) -> io::Result<B>,
    ) -> io::Result<WorldMap> {
        let bytes = read(&self.file_name(), MAX_MAP_BYTES)?;
        let map = WorldMap::from_tiled(bytes.as_ref())?;
        #[cfg(not(target_arch = "wasm32"))]
        if map.scene.scenery.is_some() {
            return Err(invalid("A streamed scene requires a directory project"));
        }
        if map.scene.foliage.pages().is_some() {
            return Err(invalid("A streamed scene requires a directory project"));
        }
        Ok(map)
    }
}

impl Game {
    /// Resolve data files only. Loading a manifest never selects an executable.
    pub fn load(&self, root: &Path, requested: Option<&str>) -> io::Result<WorldMap> {
        let manifest = Manifest::read(root)?;
        let level = manifest.native_level(self.id(), requested)?;
        self.prepare_level(level.id(), level.load(root)?)
    }

    /// Load from a mounted archive, a cooked snapshot or host-owned storage.
    /// Validate before reading the selected map or reconciling generated actors.
    pub fn load_from<B: AsRef<[u8]>>(
        &self,
        manifest: &Manifest,
        requested: Option<&str>,
        read: impl FnOnce(&str, usize) -> io::Result<B>,
    ) -> io::Result<WorldMap> {
        let level = manifest.native_level(self.id(), requested)?;
        self.prepare_level(level.id(), level.load_with(read)?)
    }

    pub fn load_embedded(
        &self,
        manifest: &[u8],
        files: &[(&str, &[u8])],
        requested: Option<&str>,
    ) -> io::Result<WorldMap> {
        let catalog = Manifest::decode(manifest)?;
        self.load_from(&catalog, requested, |file, _| {
            let mut matches = files.iter().filter(|(name, _)| *name == file);
            let (_, bytes) = matches
                .next()
                .filter(|_| matches.next().is_none())
                .ok_or_else(|| invalid("Missing or ambiguous embedded scene"))?;
            Ok(*bytes)
        })
    }

    fn prepare_level(&self, level: &str, map: WorldMap) -> io::Result<WorldMap> {
        let map = self.reconcile_scene(level, map)?;
        map.validate_components(self.modules().registry())?;
        Ok(map)
    }
}

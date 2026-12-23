//! Game-owned scene catalog shared by an installed player and Studio.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub const FILE: &str = "game.json";
pub const MAX_MANIFEST: usize = 16384;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub game: String,
    pub entry: String,
    pub levels: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_schema: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<u32>,
}

pub fn read_file(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid("Expected a regular project file"));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid("Project file is too large"));
    }
    Ok(bytes)
}
pub(crate) fn valid_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
impl Manifest {
    pub fn validate(&self) -> io::Result<()> {
        if self.version != 1 {
            return Err(invalid("Unsupported game manifest version"));
        }
        if !valid_id(&self.game) {
            return Err(invalid("Invalid game ID"));
        }
        let mut ids = BTreeSet::new();
        for name in &self.levels {
            if !valid_id(name) || !ids.insert(name.to_ascii_lowercase()) {
                return Err(invalid("Invalid or duplicate level ID"));
            }
        }
        if !(1..=64).contains(&ids.len()) || !self.levels.contains(&self.entry) {
            return Err(invalid("Invalid entry or level count in game.json"));
        }
        Ok(())
    }
    pub fn read(root: &Path) -> io::Result<Self> {
        let data = read_file(&root.join(FILE), MAX_MANIFEST)?;
        Self::decode(&data)
    }
    pub fn decode(data: &[u8]) -> io::Result<Self> {
        if data.len() > MAX_MANIFEST {
            return Err(invalid("Game manifest is too large"));
        }
        let manifest: Self = serde_json::from_slice(data)?;
        manifest.validate()?;
        Ok(manifest)
    }
    pub fn level(&self, root: &Path, requested: Option<&str>) -> io::Result<(String, PathBuf)> {
        let id = requested.unwrap_or(&self.entry);
        if !self.levels.iter().any(|name| name == id) {
            return Err(invalid("Unknown project level"));
        }
        let path = root.join(format!("{id}.tmj"));
        if !path.symlink_metadata()?.is_file() {
            return Err(invalid("Expected a regular level file"));
        }
        Ok((id.to_owned(), path))
    }
    pub fn write(&self, root: &Path) -> io::Result<()> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > MAX_MANIFEST {
            return Err(invalid("Game manifest is too large"));
        }
        let mut file = File::create_new(root.join(FILE))?;
        file.write_all(&bytes)?;
        file.sync_all()
    }
}

impl crate::Game {
    /// Resolve data files only. Loading a manifest never selects an executable.
    pub fn load(&self, root: &Path, requested: Option<&str>) -> io::Result<crate::map::WorldMap> {
        let manifest = Manifest::read(root)?;
        self.validate_project(&manifest)?;
        let (level, scene) = manifest.level(root, requested)?;
        let map = crate::map::MapFile::new(scene).load(|_| Ok(()))?;
        self.prepare_level(&level, map)
    }
    /// Mobile and browser hosts use the same catalog, defaults and schema
    /// checks as disk-based players. Only the requested map is decoded.
    pub fn load_embedded(
        &self,
        manifest: &[u8],
        files: &[(&str, &[u8])],
        requested: Option<&str>,
    ) -> io::Result<crate::map::WorldMap> {
        let catalog = Manifest::decode(manifest)?;
        self.validate_project(&catalog)?;
        let level = requested.unwrap_or(&catalog.entry);
        if !catalog.levels.iter().any(|id| id == level) {
            return Err(invalid("Unknown project level"));
        }
        let file = format!("{level}.tmj");
        let mut matches = files.iter().filter(|(name, _)| *name == file);
        let (_, bytes) = matches
            .next()
            .filter(|_| matches.next().is_none())
            .ok_or_else(|| invalid("Missing or ambiguous embedded scene"))?;
        self.prepare_level(level, crate::map::WorldMap::from_tiled(bytes)?)
    }
    fn validate_project(&self, manifest: &Manifest) -> io::Result<()> {
        if manifest.game != self.id()
            || manifest.scene_schema.unwrap_or(1) != 1
            || manifest.workspace.is_some()
            || !manifest.requires.is_empty()
        {
            return Err(invalid("Game or scene schema requires a different host"));
        }
        Ok(())
    }
    fn prepare_level(
        &self,
        level: &str,
        map: crate::map::WorldMap,
    ) -> io::Result<crate::map::WorldMap> {
        let map = self.reconcile_scene(level, map)?;
        map.validate_components(self.modules().registry())?;
        Ok(map)
    }
}

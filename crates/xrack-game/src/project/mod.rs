//! Source-independent level selection and validation. Directory projects use
//! the map loader for sidecars. Archive hosts provide bounded byte reads.
mod level;
pub use level::Level;
#[cfg(test)]
mod tests;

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
        .take((max as u64).saturating_add(1))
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
        Self::read_from(|name, limit| read_file(&root.join(name), limit))
    }

    /// The provider receives the budget before fetching a manifest.
    pub fn read_from<B: AsRef<[u8]>>(
        read: impl FnOnce(&str, usize) -> io::Result<B>,
    ) -> io::Result<Self> {
        Self::decode(read(FILE, MAX_MANIFEST)?.as_ref())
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
        let level = self.select(requested)?;
        Ok((level.id().to_owned(), level.path(root)?))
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

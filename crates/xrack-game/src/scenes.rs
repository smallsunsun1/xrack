//! Ordered scene names used by both the packaged player and authoring hosts.
//! Projects store a flat list of portable file stems, never host paths.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io};
pub const MAX_SCENES: usize = 32;
/// Ordered native system requirements. A catalog is data and cannot launch code.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModuleRequirement {
    pub id: String,
    pub version: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    entry: usize,
    names: Vec<String>,
    #[serde(default)]
    modules: Vec<ModuleRequirement>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SceneCatalog {
    version: u32,
    entry: usize,
    names: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modules: Vec<ModuleRequirement>,
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid scene catalog")
}
impl Default for SceneCatalog {
    fn default() -> Self {
        Self {
            version: 2,
            entry: 0,
            names: vec!["scene".into()],
            modules: vec![],
        }
    }
}
impl SceneCatalog {
    pub fn modules(&self) -> &[ModuleRequirement] {
        &self.modules
    }
    pub fn set_modules(&mut self, modules: &[ModuleRequirement]) -> io::Result<()> {
        let mut next = self.clone();
        next.modules = modules.to_vec();
        next.validate()?;
        *self = next;
        Ok(())
    }
    pub fn entry(&self) -> usize {
        self.entry
    }
    pub fn names(&self) -> &[String] {
        &self.names
    }
    pub fn set_entry(&mut self, index: usize) -> io::Result<()> {
        if index >= self.names.len() {
            return Err(invalid());
        }
        self.entry = index;
        Ok(())
    }
    pub fn add(&mut self, name: &str) -> io::Result<usize> {
        let index = self.names.len();
        self.names.push(name.to_owned());
        if let Err(e) = self.validate() {
            self.names.pop();
            return Err(e);
        }
        Ok(index)
    }
    pub fn next(&self, current: usize, delta: i32) -> usize {
        ((current % self.names.len()) as i64 + i64::from(delta)).rem_euclid(self.names.len() as i64)
            as usize
    }
    pub fn file(&self, index: usize) -> io::Result<String> {
        Ok(format!(
            "{}.xrscene",
            self.names.get(index).ok_or_else(invalid)?
        ))
    }
    fn validate(&self) -> io::Result<()> {
        let mut modules = BTreeSet::new();
        if self.modules.len() > 64
            || self.modules.iter().any(|m| {
                m.version == 0
                    || m.id.is_empty()
                    || m.id.len() > 96
                    || !m
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                    || !modules.insert(&m.id)
            })
        {
            return Err(invalid());
        }
        let mut seen = BTreeSet::new();
        if self.version != 2
            || self.entry >= self.names.len()
            || self.names.len() > MAX_SCENES
            || self.names.iter().any(|name| {
                name.is_empty()
                    || name.len() > 64
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    || !seen.insert(name.to_ascii_lowercase())
            })
        {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        Ok(serde_json::to_vec_pretty(self)?)
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > 16384 {
            return Err(invalid());
        }
        let Document {
            version,
            entry,
            names,
            modules,
        } = serde_json::from_slice(bytes)?;
        let value = Self {
            version,
            entry,
            names,
            modules,
        };
        value.validate()?;
        Ok(value)
    }
}
#[test]
fn portable_and_unique_scene_names() -> io::Result<()> {
    let mut catalog = SceneCatalog::default();
    assert_eq!(catalog.add("grove")?, 1);
    catalog.set_entry(1)?;
    assert!(catalog.add("Grove").is_err());
    assert!(catalog.add("../outside").is_err());
    assert_eq!(catalog.next(0, -1), 1);
    assert_eq!(SceneCatalog::decode(&catalog.encode()?)?, catalog);
    assert!(SceneCatalog::decode(br#"{"version":2,"entry":0,"names":[]}"#).is_err());
    Ok(())
}

//! Ordered scene names used by both the packaged player and authoring hosts.
//! Names are stable gameplay IDs. Order and relative scene files can change independently.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
pub const MAX_SCENES: usize = 1024;
pub const MAX_CATALOG_BYTES: usize = 512 * 1024;

fn identifier(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn portable_scene(file: &str) -> bool {
    let Some(stem) = file.strip_suffix(".xrscene") else {
        return false;
    };
    if file.len() > 240 || stem.split('/').count() > 12 {
        return false;
    }
    stem.split('/').all(|part| {
        let name = part.to_ascii_uppercase();
        identifier(part)
            && !matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(name.len() == 4
                && (name.starts_with("COM") || name.starts_with("LPT"))
                && matches!(name.as_bytes()[3], b'1'..=b'9'))
    })
}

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
    paths: BTreeMap<String, String>,
    #[serde(default)]
    modules: Vec<ModuleRequirement>,
    #[serde(default)]
    groups: BTreeMap<String, String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SceneCatalog {
    version: u32,
    entry: usize,
    names: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    paths: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modules: Vec<ModuleRequirement>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    groups: BTreeMap<String, String>,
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
            paths: BTreeMap::new(),
            modules: vec![],
            groups: BTreeMap::new(),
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
    /// Shared names and descriptions for authoring. Membership belongs to
    /// objects in each scene. Declaring a group never subscribes an actor.
    pub fn groups(&self) -> &BTreeMap<String, String> {
        &self.groups
    }
    /// Check the complete document before publishing new definitions.
    pub fn set_groups(&mut self, groups: &BTreeMap<String, String>) -> io::Result<()> {
        let mut draft = self.clone();
        draft.groups.clone_from(groups);
        draft.encode()?;
        *self = draft;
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
        let id = self.names.get(index).ok_or_else(invalid)?;
        Ok(self
            .paths
            .get(id)
            .cloned()
            .unwrap_or_else(|| format!("{id}.xrscene")))
    }
    pub fn index_of(&self, id: &str) -> io::Result<usize> {
        self.names
            .iter()
            .position(|s| s == id)
            .ok_or_else(|| io::Error::other(format!("Unknown scene ID {id}")))
    }
    pub fn set_file(&mut self, id: &str, file: &str) -> io::Result<()> {
        self.set_files([(id, file)])
    }
    /// Resolve an entire move plan against one catalog. Only the final
    /// mapping must be unique. A bad entry leaves all existing paths intact.
    pub fn set_files<'a>(
        &mut self,
        changes: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> io::Result<()> {
        let mut available = self
            .names
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let mut draft = self.clone();
        for (id, file) in changes {
            if !available.remove(id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Unknown or repeated scene ID {id}"),
                ));
            }
            if file.strip_suffix(".xrscene") == Some(id) {
                draft.paths.remove(id);
            } else {
                draft.paths.insert(id.into(), file.into());
            }
        }
        draft.validate()?;
        *self = draft;
        Ok(())
    }
    /// Update the display order without changing entry, save slots or routes.
    pub fn reorder(&mut self, order: &[String]) -> io::Result<()> {
        let mut draft = self.clone();
        if order.len() != self.names.len()
            || order.iter().collect::<BTreeSet<_>>() != self.names.iter().collect::<BTreeSet<_>>()
        {
            return Err(invalid());
        }
        draft.names = order.to_vec();
        draft.entry = draft.index_of(&self.names[self.entry])?;
        draft.validate()?;
        *self = draft;
        Ok(())
    }
    fn validate(&self) -> io::Result<()> {
        if self.groups.len() > 512 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "scenes.json groups supports up to 512 declarations",
            ));
        }
        for (name, description) in &self.groups {
            if !crate::groups::Groups::valid_name(name) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "scenes.json groups: invalid name {:?}. Use 1 to 96 bytes without surrounding whitespace or control characters",
                        name.chars().take(96).collect::<String>()
                    ),
                ));
            }
            if description.len() > 256 || description.chars().any(char::is_control) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "scenes.json groups[{name:?}]: expected a single-line description of up to 256 bytes"
                    ),
                ));
            }
        }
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
        if self.version != 2
            || self.entry >= self.names.len()
            || self.names.len() > MAX_SCENES
            || self.paths.len() > self.names.len()
        {
            return Err(invalid());
        }
        let mut seen = BTreeSet::new();
        let mut files = BTreeSet::new();
        let mut mapped = 0;
        for id in &self.names {
            let default_file;
            let file = if let Some(file) = self.paths.get(id) {
                mapped += 1;
                file
            } else {
                default_file = format!("{id}.xrscene");
                &default_file
            };
            if !identifier(id) || !seen.insert(id.to_ascii_lowercase()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Duplicate or invalid scene ID {id}"),
                ));
            }
            if !portable_scene(file) || !files.insert(file.to_ascii_lowercase()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Duplicate or unsafe scene file {file}"),
                ));
            }
        }
        if mapped != self.paths.len() {
            return Err(invalid());
        }
        Ok(())
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > MAX_CATALOG_BYTES {
            return Err(invalid());
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_CATALOG_BYTES {
            return Err(invalid());
        }
        let Document {
            version,
            entry,
            names,
            paths,
            modules,
            groups,
        } = serde_json::from_slice(bytes)?;
        let value = Self {
            version,
            entry,
            names,
            paths,
            modules,
            groups,
        };
        value.validate()?;
        Ok(value)
    }
}
#[test]
fn project_groups_survive_scene_reordering_and_reject_invalid_definitions() -> io::Result<()> {
    let mut catalog = SceneCatalog::default();
    catalog.add("arena")?;
    let groups = BTreeMap::from([
        ("crew".to_owned(), "Active actors".to_owned()),
        ("crew.red".to_owned(), String::new()),
    ]);
    catalog.set_groups(&groups)?;
    catalog.reorder(&["arena".into(), "scene".into()])?;
    assert_eq!(SceneCatalog::decode(&catalog.encode()?)?.groups(), &groups);
    for (name, value) in [
        ("bad ", "label".into()),
        (
            "crew",
            "a
b"
            .into(),
        ),
        ("crew", "x".repeat(257)),
    ] {
        assert!(
            catalog
                .set_groups(&BTreeMap::from([(name.into(), value)]))
                .is_err()
        );
        assert_eq!(catalog.groups(), &groups);
    }
    assert!(
        catalog
            .set_groups(&(0..513).map(|i| (format!("g{i}"), String::new())).collect())
            .is_err()
    );
    assert!(
        SceneCatalog::decode(
            br#"{"version":2,"entry":0,"names":["arena"],"groups":{" ":"invalid"}}"#
        )
        .is_err()
    );
    assert_eq!(catalog.groups(), &groups);
    catalog.set_groups(&BTreeMap::new())?;
    assert!(
        SceneCatalog::decode(&catalog.encode()?)?
            .groups()
            .is_empty()
    );
    Ok(())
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

#[test]
fn scene_path_batches_validate_the_final_layout_atomically() -> io::Result<()> {
    let mut catalog = SceneCatalog::default();
    catalog.add("town")?;
    catalog.add("valley")?;
    catalog.set_files([
        ("town", "valley.xrscene"),
        ("valley", "levels/coast.xrscene"),
    ])?;
    assert_eq!(catalog.file(1)?, "valley.xrscene");
    assert_eq!(catalog.file(2)?, "levels/coast.xrscene");
    let original = catalog.clone();
    for change in [
        ("town", "other.xrscene"),
        ("valley", "new.xrscene"),
        ("absent", "absent.xrscene"),
    ] {
        assert!(
            catalog
                .set_files([("town", "new.xrscene"), change])
                .is_err()
        );
        assert_eq!(catalog, original);
    }
    assert!(
        SceneCatalog::decode(
            br#"{"version":2,"entry":0,"names":["scene"],"paths":{"Scene":"a.xrscene"}}"#
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn directory_paths_preserve_identity_and_entry_order() -> io::Result<()> {
    let mut catalog = SceneCatalog::default();
    for n in 1..100 {
        let id = format!("stage{n}");
        catalog.add(&id)?;
        catalog.set_file(&id, &format!("worlds/region_{}/floor_{n}.xrscene", n / 10))?;
    }
    let old = catalog.clone();
    for bad in [
        "../other.xrscene",
        "maps//a.xrscene",
        "a/b/../other.xrscene",
        "assets/s.png",
        "LPT1.xrscene",
        "Scene.xrscene",
        "worlds/region_0/FLOOR_2.xrscene",
    ] {
        assert!(catalog.set_file("stage1", bad).is_err(), "{bad}");
    }
    assert_eq!(catalog, old);
    let order = catalog.names().iter().cloned().rev().collect::<Vec<_>>();
    catalog.reorder(&order)?;
    assert_eq!(catalog.entry(), 99);
    assert_eq!(
        catalog.file(catalog.index_of("stage18")?)?,
        "worlds/region_1/floor_18.xrscene"
    );
    let mut bad = order.clone();
    bad[1] = bad[2].clone();
    assert!(catalog.reorder(&bad).is_err());
    assert_eq!(catalog.names(), order);
    assert_eq!(SceneCatalog::decode(&catalog.encode()?)?, catalog);
    Ok(())
}

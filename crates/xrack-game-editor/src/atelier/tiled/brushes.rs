//! Custom tile brushes live in an authoring sidecar. Exports carry only
//! the cells created by those brushes.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brushes {
    pub entries: Vec<(String, Brush)>,
}

fn sidecar(path: &FsPath) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".brushes");
    PathBuf::from(name)
}
impl Brushes {
    pub fn load(file: &FsPath, map: &WorldMap) -> Result<Self> {
        let path = sidecar(file);
        if !path.try_exists().map_err(|e| e.to_string())? {
            return Ok(Self::default());
        }
        if path.is_symlink() {
            return Err("Choose a local brush library".into());
        }
        let result: Self =
            serde_json::from_slice(&read(&path, 32 << 20)?).map_err(|e| e.to_string())?;
        result.validate(map)?;
        Ok(result)
    }
    fn validate(&self, map: &WorldMap) -> Result<()> {
        let mut names = BTreeSet::new();
        let mut count = 0;
        for (name, brush) in &self.entries {
            if name.trim().is_empty() || name.len() > 128 || !names.insert(name) {
                return Err("Brushes need unique nonempty names".into());
            }
            count += brush.stamps.len();
            if count > 262_144 {
                return Err("Brush library exceeds 262144 cells".into());
            }
            brush.validate(map)?;
        }
        Ok(())
    }
    pub fn capture(
        &mut self,
        map: &WorldMap,
        layer: i32,
        from: Cell,
        to: Cell,
        copy_empty: bool,
    ) -> Result<usize> {
        let brush = Brush::capture(map, layer, from, to, copy_empty)?;
        let names: BTreeSet<_> = self.entries.iter().map(|v| v.0.as_str()).collect();
        let label = (1..)
            .map(|i| format!("Brush {i}"))
            .find(|v| !names.contains(v.as_str()))
            .ok_or("No available brush name")?;
        let index = self.entries.len();
        self.entries.push((label, brush));
        if let Err(e) = self.validate(map) {
            self.entries.pop();
            return Err(e);
        }
        Ok(index)
    }
    pub fn rename(&mut self, index: usize, name: &str) -> Result<()> {
        if name.trim().is_empty()
            || name.len() > 128
            || self
                .entries
                .iter()
                .enumerate()
                .any(|(i, entry)| i != index && entry.0 == name)
        {
            return Err("Choose a unique brush name".into());
        }
        self.entries.get_mut(index).ok_or("Select a brush")?.0 = name.into();
        Ok(())
    }
    pub fn save(&self, file: &FsPath, map: &WorldMap) -> Result<()> {
        let path = sidecar(file);
        if self.entries.is_empty() && !path.try_exists().map_err(|e| e.to_string())? {
            return Ok(());
        }
        self.validate(map)?;
        if path.is_symlink() {
            return Err("Cannot replace a linked brush library".into());
        }
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > 32 << 20 {
            return Err("Brush library exceeds 32 MiB".into());
        }
        publish(&path, &bytes)
    }
}

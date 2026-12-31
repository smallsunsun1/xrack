//! Probe the exact dependency graph, even in a paused preview. Rebuild
//! once per observed change and retain the previous frame on import errors.
use super::*;
use std::time::SystemTime;

#[derive(Default)]
pub(super) struct Assets {
    elapsed: f64,
    stamps: BTreeMap<String, (Option<SystemTime>, u64)>,
}
fn stamp(path: &Path) -> (Option<SystemTime>, u64) {
    std::fs::metadata(path)
        .map(|v| (v.modified().ok(), v.len()))
        .unwrap_or_default()
}
impl Desk {
    pub(super) fn files(&self) -> Assets {
        let mut values = Assets::default();
        let doc = self.doc.get();
        if let Some(file) = &self.file {
            values.stamps.insert(String::new(), stamp(file));
        }
        for key in self.player.plan.users.keys() {
            let data = doc
                .resolve(&self.root, key)
                .ok()
                .map(|p| stamp(&p))
                .unwrap_or_default();
            values.stamps.insert(key.clone(), data);
        }
        values
    }
    pub fn poll(&mut self, dt: f64) -> Result<bool> {
        self.watch.elapsed += dt;
        if self.watch.elapsed < 0.7 || self.drag.is_some() {
            return Ok(false);
        }
        self.watch.elapsed = 0.;
        let next = self.files();
        let changed = next
            .stamps
            .iter()
            .filter(|(path, t)| self.watch.stamps.get(*path) != Some(*t))
            .map(|(p, _)| p.clone())
            .collect::<Vec<_>>();
        if changed.is_empty() {
            return Ok(false);
        }
        self.watch = next;
        if self.dirty()
            && changed.iter().any(|p| {
                p.is_empty()
                    || self.doc.get().skills.contains_key(p)
                    || self.doc.get().generated.contains_key(p)
            })
        {
            return Err(
                "An edited stage or skill also changed on disk. Save to a new directory before reloading."
                    .into(),
            );
        }
        let affected = changed
            .iter()
            .filter_map(|p| self.player.plan.users.get(p))
            .flatten()
            .cloned()
            .collect::<BTreeSet<_>>();
        self.reload().map_err(|e| {
            format!("Kept last playable stage. Affected instances {affected:?}. {e}")
        })?;
        Ok(true)
    }
}

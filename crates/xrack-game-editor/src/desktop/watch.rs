//! Opt-in local reload. A pending model import owns a single scene token.
//! Changed files never replace a user's unsaved open map.
use super::{Editor, project};
use std::{collections::BTreeMap, io, path::Path, time::SystemTime};
use xrack_assets::{AssetDatabase, AssetPool};
use xrack_runtime::{MeshAsset3D, SceneScope};

type Stamp = Option<(SystemTime, u64)>;
type Models = (
    BTreeMap<String, MeshAsset3D>,
    project::Images,
    project::Sounds,
);
type Stamps = BTreeMap<std::path::PathBuf, Stamp>;
fn inputs(db: &AssetDatabase) -> Stamps {
    db.iter()
        .flat_map(|(_, s)| s.inputs.iter())
        .map(|path| (path.clone(), stamp(path)))
        .collect()
}
fn stamp(path: &Path) -> Stamp {
    let meta = path.metadata().ok()?;
    Some((meta.modified().ok()?, meta.len()))
}
/// Keep the source identity and file versions seen by the review, not just
/// the list displayed in the UI. No pixels are decoded on the UI thread.
#[derive(Clone)]
pub(super) struct Impact {
    pub key: String,
    pub models: Vec<String>,
    pub summary: String,
    db: AssetDatabase,
    seen: Stamps,
}
impl Impact {
    pub fn current(&self, db: &AssetDatabase) -> bool {
        self.db == *db && self.seen.iter().all(|(path, was)| stamp(path) == *was)
    }
}
impl Editor {
    pub(super) fn review_import(&mut self, key: &str) -> io::Result<()> {
        self.review_models(key, std::iter::once(key))
    }
    pub(super) fn review_models<'a>(
        &mut self,
        key: &str,
        selected: impl Iterator<Item = &'a str>,
    ) -> io::Result<()> {
        if self.peer.is_some() || self.levels.directory.is_none() || self.pending_import.is_some() {
            return Err(super::invalid("Finish other imports locally"));
        }
        let mut inputs = std::collections::BTreeSet::new();
        let mut selected_keys = std::collections::BTreeSet::new();
        for name in selected {
            let s = self
                .sources
                .source(name)
                .ok_or_else(|| super::invalid("Model input not found"))?;
            inputs.extend(s.inputs.iter().cloned());
            selected_keys.insert(name.to_owned());
        }
        let models: Vec<_> = self
            .sources
            .iter()
            .filter(|(k, s)| {
                project::model_key(k)
                    && (selected_keys.contains(*k) || !s.inputs.is_disjoint(&inputs))
            })
            .map(|(k, _)| k.to_owned())
            .collect();
        let mut seen = Stamps::new();
        let mut actors = 0;
        for name in &models {
            if let Some(s) = self.sources.source(name) {
                for file in &s.inputs {
                    seen.entry(file.clone()).or_insert_with(|| stamp(file));
                }
            }
            if let Some(slot) = self.palette.iter().position(|k| k == name) {
                actors += self
                    .documents()
                    .map(|(_, m)| self.users_of(m, slot).len())
                    .sum::<usize>();
            }
        }
        let missing = seen.values().filter(|v| v.is_none()).count();
        let summary = format!(
            "Reimport impact    {} models  ·  {} files  ·  {} object references  ·  {} missing\n{}",
            models.len(),
            seen.len(),
            actors,
            missing,
            models.join("   /   ")
        );
        self.impact = Some(Impact {
            key: key.into(),
            models,
            summary,
            db: self.sources.clone(),
            seen,
        });
        Ok(())
    }
}
pub struct Watch {
    map: Stamp,
    assets: Stamps,
    attempted: Option<Stamps>,
    pool: AssetPool<u64, Models>,
    scope: SceneScope,
    pending: Option<(u64, Stamps)>,
    epoch: u64,
}
impl Watch {
    pub fn new(path: &Path, assets: &AssetDatabase) -> Self {
        Self {
            map: stamp(path),
            assets: inputs(assets),
            attempted: None,
            pool: AssetPool::new(usize::MAX, 1),
            scope: SceneScope::new(),
            pending: None,
            epoch: 0,
        }
    }
    pub fn refreshed(&mut self, db: &AssetDatabase, keys: &[String]) {
        self.pending = None;
        self.attempted = None;
        for key in keys {
            if let Some(s) = db.source(key) {
                for input in &s.inputs {
                    self.assets.insert(input.clone(), stamp(input));
                }
            }
        }
        self.assets
            .retain(|path, _| db.affected(path).next().is_some());
    }
    pub fn saved(&mut self, path: &Path) {
        self.map = stamp(path);
    }
    fn poll(&mut self, db: &AssetDatabase) -> io::Result<Option<(Models, Stamps)>> {
        let current = inputs(db);
        if let Some((key, seen)) = &self.pending {
            let errors = self.pool.poll();
            if let Some((_, error)) = errors.into_iter().next() {
                let stale = *seen != current;
                self.pending = None;
                if !stale {
                    return Err(io::Error::other(error));
                }
            } else {
                let Some(models) = self.pool.get(key) else {
                    return Ok(None);
                };
                let stale = *seen != current;
                self.pending = None;
                if !stale {
                    return Ok(Some(((*models).clone(), current)));
                }
            }
        }
        if current == self.assets {
            self.attempted = None;
        }
        if current != self.assets && self.attempted.as_ref() != Some(&current) {
            self.pool.trim();
            self.epoch = self.epoch.wrapping_add(1);
            // Keep the declared key for every shared input. Exclude unaffected
            // meshes from the worker request and preserve their GPU identities.
            let mut dirty = AssetDatabase::default();
            for (key, source) in db.iter() {
                if source
                    .inputs
                    .iter()
                    .any(|p| current.get(p) != self.assets.get(p))
                {
                    dirty.register(key, source.file.clone(), source.inputs.clone())?;
                }
            }
            let db = dirty;
            let bytes = current
                .values()
                .flatten()
                .fold(0usize, |n, (_, size)| n.saturating_add(*size as usize))
                .max(1);
            self.pool
                .preload(self.epoch, bytes, self.scope.token(), move |_| {
                    Ok((
                        project::models(&db).map_err(|e| e.to_string())?,
                        project::images(&db).map_err(|e| e.to_string())?,
                        project::sounds(&db).map_err(|e| e.to_string())?,
                    ))
                })
                .map_err(io::Error::other)?;
            // Do not spin on a failed import. Next time an input changes,
            // diff against the last *published* set, not this attempt.
            self.attempted = Some(current.clone());
            self.pending = Some((self.epoch, current));
        }
        Ok(None)
    }
}
impl Editor {
    pub(super) fn changed_files(&mut self) -> io::Result<Option<&'static str>> {
        if self.drag.is_some() || self.session.is_some() || self.pending_import.is_some() {
            return Ok(None);
        }
        if let Some(status) = self.poll_prefabs(false)? {
            return Ok(Some(status));
        }
        let Some(watch) = &mut self.watch else {
            return Ok(None);
        };
        let models = watch.poll(&self.sources)?;
        let current = stamp(self.file.path());
        let map_changed = current != watch.map;
        if map_changed {
            watch.map = current;
        }
        if let Some(((changed, images, audio), seen)) = models {
            let mut models = self.assets.clone();
            models.extend(changed);
            let mut textures = self.images.clone();
            textures.extend(images);
            let mut sounds = self.sounds.clone();
            sounds.extend(audio);
            crate::assets::validate_bank(&sounds)?;
            for (_, map) in self.documents() {
                crate::board::validate(map, &textures)?;
                crate::play::validate_audio(map, &sounds)?;
                super::workbench::motion::validate(map, &models)?;
            }
            if let Some(w) = self.watch.as_mut() {
                w.assets = seen;
                w.attempted = None;
            }
            self.assets = models;
            self.images = textures;
            self.inspector.sounds(&sounds)?;
            self.sounds = sounds;
            self.audition = None;
            self.edited_models = Default::default();
            self.forest = Default::default();
            self.surfaces = Default::default();
            if !map_changed {
                return Ok(Some("Models and materials updated"));
            }
        }
        if !map_changed {
            return Ok(None);
        }
        if self.doc.dirty() {
            return Ok(Some(
                "Map changed on disk. Unsaved edits are kept in the draft. Reload if needed.",
            ));
        }
        self.handle("load", [0.; 2], [0.; 2])?;
        Ok(Some("External map edits loaded"))
    }
}

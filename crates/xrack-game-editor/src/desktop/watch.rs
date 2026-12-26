//! Local asset hot reload. A pending model import owns a single scene token.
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
/// Accepted local inputs await an explicit project save. Changes remain
/// relative to the existing project rather than becoming copied imports.
#[derive(Default)]
pub(super) struct WatchedInputs(BTreeMap<String, Stamps>);
impl WatchedInputs {
    pub fn verify(&self, remapped: &std::collections::BTreeSet<String>) -> io::Result<()> {
        for (key, inputs) in &self.0 {
            if !remapped.contains(key)
                && inputs
                    .iter()
                    .any(|(path, seen)| seen.is_none() || stamp(path) != *seen)
            {
                return Err(super::invalid(
                    "Watched assets changed again. Wait for a successful refresh before saving",
                ));
            }
        }
        Ok(())
    }
    pub fn update(
        &self,
        root: &Path,
        db: &mut AssetDatabase,
        remapped: &std::collections::BTreeSet<String>,
    ) -> io::Result<()> {
        self.verify(remapped)?;
        for (key, inputs) in &self.0 {
            if remapped.contains(key) {
                continue;
            }
            let Some(prior) = db.source(key) else {
                continue;
            };
            let relative = inputs
                .keys()
                .map(|p| {
                    p.strip_prefix(root)
                        .map(Path::to_owned)
                        .map_err(io::Error::other)
                })
                .collect::<io::Result<_>>()?;
            db.register(key, prior.file.clone(), relative)?;
        }
        Ok(())
    }
}

struct Batch {
    observed: Stamps,
    result: io::Result<(Models, AssetDatabase)>,
}

fn reload(
    db: &AssetDatabase,
    keys: &[String],
    root: Option<&Path>,
    observed: &std::cell::RefCell<Stamps>,
) -> io::Result<(Models, AssetDatabase)> {
    let mut next = db.clone();
    let mut dirty = AssetDatabase::default();
    let mut models = BTreeMap::new();
    for key in keys {
        let source = db
            .source(key)
            .ok_or_else(|| super::invalid("Missing source"))?;
        let file = &source.file;
        if let Some(root) = root
            && (!file.starts_with(root) || file.canonicalize()? != *file)
        {
            return Err(super::invalid("Asset path changed outside project"));
        }
        let inputs = if project::model_key(key) {
            let loaded = match root {
                Some(root) => xrack_scene_import::load_project_mesh(file, root, &|path| {
                    observed
                        .borrow_mut()
                        .entry(path.to_owned())
                        .or_insert_with(|| stamp(path));
                }),
                None => {
                    xrack_scene_import::load_declared_mesh(file, Default::default(), &source.inputs)
                }
            }
            .map_err(io::Error::other)?;
            models.insert(key.clone(), loaded.asset);
            loaded.inputs
        } else {
            dirty.register(key, file.clone(), source.inputs.clone())?;
            source.inputs.clone()
        };
        next.register(key, file.clone(), inputs)?;
    }
    Ok((
        (models, project::images(&dirty)?, project::sounds(&dirty)?),
        next,
    ))
}

pub struct Watch {
    map: Stamp,
    assets: Stamps,
    attempted: Option<Stamps>,
    candidate: Option<Stamps>,
    observed: Stamps,
    pool: AssetPool<u64, Batch>,
    scope: SceneScope,
    pending: Option<(u64, Stamps, AssetDatabase)>,
    epoch: u64,
}
impl Watch {
    pub fn new(path: &Path, assets: &AssetDatabase) -> Self {
        Self {
            map: stamp(path),
            assets: inputs(assets),
            attempted: None,
            candidate: None,
            observed: Default::default(),
            pool: AssetPool::new(usize::MAX, 1),
            scope: SceneScope::new(),
            pending: None,
            epoch: 0,
        }
    }
    pub fn refreshed(&mut self, db: &AssetDatabase, keys: &[String]) {
        self.pending = None;
        self.candidate = None;
        self.observed.clear();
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
    fn poll(
        &mut self,
        db: &AssetDatabase,
        root: Option<&Path>,
    ) -> io::Result<Option<(Models, AssetDatabase)>> {
        let current = inputs(db);
        let unchanged = |seen: &Stamps| seen.iter().all(|(p, v)| stamp(p) == *v);
        if let Some((key, seen, sources)) = &self.pending {
            let errors = self.pool.poll();
            let stale = *seen != current || sources != db;
            if let Some((_, error)) = errors.into_iter().next() {
                self.pending = None;
                if !stale {
                    return Err(io::Error::other(error));
                }
            } else {
                let Some(batch) = self.pool.get(key) else {
                    return Ok(None);
                };
                self.pending = None;
                if !stale && unchanged(&batch.observed) {
                    self.observed = batch.observed.clone();
                    return batch
                        .result
                        .as_ref()
                        .cloned()
                        .map(Some)
                        .map_err(|e| io::Error::other(e.to_string()));
                }
            }
            self.attempted = None;
        }
        if current == self.assets {
            self.attempted = None;
            self.candidate = None;
            self.observed.clear();
            return Ok(None);
        }
        if self.attempted.as_ref() == Some(&current) && unchanged(&self.observed) {
            return Ok(None);
        }
        // Coalesce multi-file saves and editor atomic renames.
        if self.candidate.as_ref() != Some(&current) {
            self.candidate = Some(current);
            return Ok(None);
        }
        self.candidate = None;
        let changed = current
            .iter()
            .filter(|(p, v)| self.assets.get(*p) != Some(*v))
            .map(|(p, _)| p.as_path());
        let keys: Vec<_> = db
            .affected_recursive(changed)
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.pool.trim();
        self.epoch = self.epoch.wrapping_add(1);
        let root = root.map(Path::to_owned);
        let sources = db.clone();
        self.pool
            .preload(self.epoch, 1, self.scope.token(), move |_| {
                let observed = std::cell::RefCell::new(Stamps::new());
                let result = reload(&sources, &keys, root.as_deref(), &observed);
                Ok(Batch {
                    observed: observed.into_inner(),
                    result,
                })
            })
            .map_err(io::Error::other)?;
        self.attempted = Some(current.clone());
        self.pending = Some((self.epoch, current, db.clone()));
        Ok(None)
    }
}
impl Editor {
    pub(super) fn changed_files(&mut self) -> io::Result<Option<&'static str>> {
        if self.drag.is_some() || self.peer.is_some() || self.pending_import.is_some() {
            return Ok(None);
        }
        if self.session.is_none()
            && let Some(status) = self.poll_prefabs(false)?
        {
            return Ok(Some(status));
        }
        let Some(watch) = &mut self.watch else {
            return Ok(None);
        };
        let models = watch.poll(&self.sources, self.levels.directory.as_deref())?;
        let current = stamp(self.file.path());
        let map_changed = self.session.is_none() && current != watch.map;
        if let Some(((changed, images, audio), sources)) = models {
            let audio_changed = !audio.is_empty();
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
            if audio_changed {
                if let Some(session) = &mut self.session {
                    session.set_sounds(&sounds)?;
                }
                self.inspector.sounds(&sounds)?;
                self.audition = None;
            }
            if let Some(w) = self.watch.as_mut() {
                // Preserve the exact stamps used for the job, including newly discovered files.
                let mut seen = w.attempted.take().unwrap_or_default();
                seen.append(&mut w.observed);
                let graph = sources.dependents();
                seen.retain(|p, _| graph.contains_key(p.as_path()));
                if self.levels.directory.is_some() {
                    for (key, source) in sources.iter() {
                        if self.sources.source(key) == Some(source) {
                            continue;
                        }
                        let revisions = source
                            .inputs
                            .iter()
                            .map(|p| (p.clone(), seen.get(p).copied().flatten()))
                            .collect();
                        self.levels.watched.0.insert(key.into(), revisions);
                        self.levels.imported = true;
                    }
                }
                w.assets = seen;
            }
            self.sources = sources;
            self.assets = models;
            self.images = textures;
            self.sounds = sounds;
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
        if let Some(watch) = &mut self.watch {
            watch.map = current;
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

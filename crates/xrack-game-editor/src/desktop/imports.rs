//! Decode an entire import candidate on the shared Tokio blocking pool.
//! Only the owning UI thread can publish it into the active workspace.
use super::{Editor, Studio, invalid, project, watch};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use xrack_assets::{AssetDatabase, AssetPool};
use xrack_runtime::{MeshAsset3D, SceneScope, SceneToken};

type Imported = (
    AssetDatabase,
    BTreeMap<String, MeshAsset3D>,
    project::Images,
    project::Sounds,
    Vec<Arc<tempfile::TempDir>>,
);
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Models,
    Directory(Folder),
    Textures,
    Sounds,
    Reimport,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Folder {
    All,
    Models,
    Images,
    Sounds,
}
impl Folder {
    pub fn for_panel(ui: &Studio) -> Self {
        if !ui.get_drawer() {
            return Self::Models;
        }
        match ui.get_content_filter() {
            1 => Self::Models,
            5 => Self::Images,
            6 => Self::Sounds,
            _ => Self::All,
        }
    }
    fn accept(self, ext: &str) -> bool {
        (matches!(self, Self::Models | Self::All)
            && ["gltf", "obj", "glb"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind)))
            || (matches!(self, Self::Images | Self::All) && ext.eq_ignore_ascii_case("png"))
            || (matches!(self, Self::Sounds | Self::All) && ext.eq_ignore_ascii_case("wav"))
    }
}

#[derive(Default)]
struct Progress {
    total: AtomicUsize,
    done: AtomicUsize,
}
pub(super) struct Pending {
    _owner: SceneScope,
    impact: Option<watch::Impact>,
    pool: AssetPool<u8, Imported>,
    progress: Arc<Progress>,
}
fn check(token: &SceneToken) -> io::Result<()> {
    if token.is_alive() {
        Ok(())
    } else {
        Err(io::ErrorKind::Interrupted.into())
    }
}
fn scan(
    root: &Path,
    token: &SceneToken,
    filter: Folder,
    converters: &[super::ModelConverter],
) -> io::Result<Vec<PathBuf>> {
    let mut dirs = vec![root.to_owned()];
    let mut paths = Vec::new();
    while let Some(dir) = dirs.pop() {
        check(token)?;
        for file in fs::read_dir(&dir)? {
            check(token)?;
            let entry = file?;
            let ty = entry.file_type()?;
            if entry.file_name().to_string_lossy().starts_with('.') || ty.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ty.is_dir() {
                dirs.push(path);
            } else if ty.is_file()
                && path
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| {
                        filter.accept(ext)
                            || matches!(filter, Folder::Models | Folder::All)
                                && converters.iter().any(|c| c.accepts(&path))
                    })
            {
                paths.push(path);
            }
        }
    }
    paths.sort();
    Ok(paths)
}

impl Editor {
    pub(super) fn start_import(&mut self, paths: Vec<PathBuf>, kind: Kind) -> io::Result<()> {
        let used = crate::assets::sound_bytes(&self.sounds);
        if self.session.is_some() || self.peer.is_some() || paths.is_empty() {
            return Err(invalid("Import assets in local edit mode"));
        }
        if self.pending_import.is_some() {
            return Err(invalid("Import already running"));
        }
        let paths = if kind != Kind::Models {
            paths
        } else {
            // Host converters can hold non-Send state.
            paths
                .into_iter()
                .map(|p| self.import_source(p))
                .collect::<io::Result<_>>()?
        };
        let impact = if kind == Kind::Reimport {
            let review = self
                .impact
                .clone()
                .filter(|plan| plan.current(&self.sources))
                .ok_or_else(|| invalid("Input file changed, Recheck dependencies"))?;
            Some(review)
        } else {
            None
        };
        let converters = self
            .plugins
            .iter()
            .filter_map(|p| p.model_converter())
            .collect::<Vec<_>>();
        let request = impact.clone();
        let mut pool = AssetPool::new(usize::MAX, 1);
        let scope = SceneScope::new();
        let progress = Arc::new(Progress::default());
        let stats = progress.clone();
        let existing = self.sources.clone();
        pool.preload(0, 1, scope.token(), move |owner| {
            let decode = || -> io::Result<Imported> {
                if let Some(review) = request {
                    let mut models = BTreeMap::new();
                    let mut sources = AssetDatabase::default();
                    stats.total.store(review.models.len(), Ordering::Relaxed);
                    for (i, key) in review.models.iter().enumerate() {
                        check(&owner)?;
                        let path = &existing
                            .source(key)
                            .ok_or_else(|| invalid("Update target expired"))?
                            .file;
                        models.insert(
                            key.clone(),
                            project::load_replacement(&mut sources, key, path)?,
                        );
                        stats.done.store(i + 1, Ordering::Relaxed);
                    }
                    return Ok((
                        sources,
                        models,
                        Default::default(),
                        Default::default(),
                        vec![],
                    ));
                }
                let (mut models, png, wav) = match kind {
                    Kind::Directory(filter) => {
                        let known: BTreeSet<_> = existing.iter().map(|(_, s)| &s.file).collect();
                        let files = scan(&paths[0].canonicalize()?, &owner, filter, &converters)?;
                        let mut lists = (vec![], vec![], vec![]);
                        for path in files {
                            if known.contains(&path) {
                                continue;
                            }
                            let extension = path.extension().unwrap_or_default();
                            if extension.eq_ignore_ascii_case("png") {
                                lists.1.push(path);
                            } else if extension.eq_ignore_ascii_case("wav") {
                                lists.2.push(path);
                            } else {
                                lists.0.push(path);
                            }
                        }
                        lists
                    }
                    Kind::Textures => (vec![], paths, vec![]),
                    Kind::Sounds => (vec![], vec![], paths),
                    _ => (paths, vec![], vec![]),
                };
                let total = models.len() + png.len() + wav.len();
                if total == 0 {
                    return Err(invalid("No new assets to import"));
                }
                stats.total.store(total, Ordering::Relaxed);
                let progress = |done| {
                    check(&owner)?;
                    stats.done.store(done, Ordering::Relaxed);
                    Ok(())
                };
                let mut staging = Vec::new();
                for path in &mut models {
                    let mut available = converters.iter().filter(|c| c.accepts(path));
                    if let Some(tool) = available.next() {
                        if available.next().is_some() {
                            return Err(invalid("Multiple importers claim this model format"));
                        }
                        let tmp = Arc::new(tempfile::tempdir()?);
                        *path = tool.convert(path, tmp.path(), || check(&owner))?;
                        staging.push(tmp);
                    }
                }
                let (mut db, assets) = project::decode(&models, &existing, progress)?;
                let (textures, images) = project::import_single(
                    &png,
                    &existing,
                    |i| progress(i + models.len()),
                    ".xrtex",
                    project::image,
                )?;
                let mut memory = used;
                let (waves, sounds) = project::import_single(
                    &wav,
                    &existing,
                    |i| progress(i + models.len() + png.len()),
                    ".xrsound",
                    |path| {
                        let clip = project::sound(path)?;
                        memory = memory.saturating_add(clip.bytes());
                        crate::assets::check_sound_memory(memory)?;
                        Ok(clip)
                    },
                )?;
                for (key, source) in textures.iter().chain(waves.iter()) {
                    db.register(key, source.file.clone(), source.inputs.clone())?;
                }
                progress(total)?;
                Ok((db, assets, images, sounds, staging))
            };
            decode().map_err(|e| e.to_string())
        })
        .map_err(io::Error::other)?;
        self.pending_import = Some(Pending {
            _owner: scope,
            impact,
            pool,
            progress,
        });
        Ok(())
    }

    pub(super) fn poll_import(&mut self, ui: &mut Studio) -> io::Result<bool> {
        let Some(pending) = self.pending_import.as_mut() else {
            return Ok(false);
        };
        if let Some((_, e)) = pending.pool.poll().into_iter().next() {
            self.pending_import = None;
            return Err(io::Error::other(e));
        }
        let Some(batch) = pending.pool.get(&0) else {
            let n = pending.progress.total.load(Ordering::Relaxed);
            let done = pending.progress.done.load(Ordering::Relaxed);
            ui.set_import_status(if n == 0 {
                "Scan asset folder…".into()
            } else {
                format!("Import {done} / {n}")
            });
            return Ok(false);
        };
        let impact = pending.impact.take();
        self.pending_import = None;
        let (db, assets, images, sounds, staging) = batch.as_ref();
        let mut sources = self.sources.clone();
        if let Some(review) = impact {
            if !review.current(&self.sources) {
                return Err(invalid(
                    "Dependency changed during processing, Original model retained",
                ));
            }
            let mut next = self.assets.clone();
            for (key, s) in db.iter() {
                sources.register(key, s.file.clone(), s.inputs.clone())?;
            }
            next.extend(assets.clone());
            for (_, map) in self.documents() {
                super::workbench::motion::validate(map, &next)?;
            }
            self.levels.remapped.extend(review.models.iter().cloned());
            self.levels.imported = true;
            self.assets = next;
            self.sources = sources;
            if let Some(w) = self.watch.as_mut() {
                w.refreshed(&self.sources, &review.models);
            }
            self.forest = Default::default();
            self.edited_models = Default::default();
            self.surfaces = Default::default();
            self.impact = None;
            self.refresh_asset_panel(ui)?;
            return Ok(true);
        }
        for (key, s) in db.iter() {
            if sources.source(key).is_some() {
                return Err(invalid("Asset changed during import. Retry"));
            }
            sources.register(key, s.file.clone(), s.inputs.clone())?;
        }
        let mut bank = self.sounds.clone();
        bank.extend(sounds.clone());
        crate::assets::validate_bank(&bank)?;
        self.inspector.sounds(&bank)?;
        self.sounds = bank;

        for (name, mesh) in assets {
            if !self.palette.contains(name) {
                self.palette.push(name.clone());
            }
            self.assets.insert(name.clone(), mesh.clone());
        }
        self.images.extend(images.clone());
        if let Some(slot) = images
            .keys()
            .chain(sounds.keys())
            .next()
            .and_then(|k| self.content_slot(k))
            && ui.get_drawer()
        {
            ui.set_batch_mode(false);
            ui.set_content_key(slot as i64);
            ui.set_content_filter(match (images.is_empty(), sounds.is_empty()) {
                (false, false) => 0,
                (false, true) => 5,
                _ => 6,
            });
            ui.set_content_search(String::new());
        }
        if ui.get_atlas_open()
            && let Some(key) = images.keys().next()
        {
            let mut f = ui.get_atlas_form();
            self.atlas_image(&mut f, key)?;
            ui.set_atlas_form(f);
        }
        self.inspector.images(self.images.keys().cloned());
        self.sources = sources;
        self.converted_sources.extend(staging.iter().cloned());
        self.levels.imported = true;
        self.inspector.assets(self.assets.keys().cloned());
        if let Some(key) = assets.keys().next() {
            self.panels.asset = self.assets.keys().position(|k| k == key).unwrap_or(0);
            ui.set_content_key(self.palette.iter().position(|k| k == key).unwrap_or(0) as i64);
            ui.set_content_filter(0);
            ui.set_content_search(String::new());
        }
        if self.watch.is_some() {
            self.watch = Some(watch::Watch::new(self.file.path(), &self.sources));
        }
        Ok(true)
    }
}

impl Editor {
    pub(super) fn request_import(&mut self, ui: &mut Studio, files: Vec<PathBuf>, kind: Kind) {
        if ui.get_player() {
            return;
        }
        let result = self.start_import(files, kind);
        ui.set_import_busy(self.pending_import.is_some());
        ui.set_failed(result.is_err());
        if let Err(e) = result {
            ui.set_notice(e.to_string());
        } else {
            ui.set_import_status("Ready to import…".into());
            ui.set_notice("Checking assets and dependencies".into());
        }
    }
    pub(super) fn finish_import(&mut self, ui: &mut Studio, cancel: bool) {
        if cancel {
            self.pending_import = None;
            ui.set_import_busy(false);
            ui.set_failed(false);
            ui.set_notice("Batch import canceled".into());
            return;
        }
        let result = self.poll_import(ui);
        if matches!(result, Ok(false)) {
            return;
        }
        ui.set_import_busy(false);
        self.draw(ui, false);
        ui.set_failed(result.is_err());
        ui.set_notice(
            result
                .map(|_| "All assets imported. Save project to retain dependencies.".to_owned())
                .unwrap_or_else(|e| e.to_string()),
        );
    }
}

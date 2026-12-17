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
);
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Models,
    Directory,
    Textures,
}
#[derive(Default)]
struct Progress {
    total: AtomicUsize,
    done: AtomicUsize,
}
pub(super) struct Pending {
    _owner: SceneScope,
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
fn scan(root: &Path, token: &SceneToken) -> io::Result<Vec<PathBuf>> {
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
                        ["obj", "glb", "gltf"]
                            .iter()
                            .any(|v| v.eq_ignore_ascii_case(ext))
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
        let folder = kind == Kind::Directory;
        if self.session.is_some() || self.peer.is_some() || paths.is_empty() {
            return Err(invalid("只可在本地编辑时导入资源"));
        }
        if self.pending_import.is_some() {
            return Err(invalid("已有导入任务正在进行"));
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
        let mut pool = AssetPool::new(usize::MAX, 1);
        let scope = SceneScope::new();
        let progress = Arc::new(Progress::default());
        let stats = progress.clone();
        let existing = self.sources.clone();
        pool.preload(0, 1, scope.token(), move |owner| {
            let decode = || -> io::Result<Imported> {
                let mut files = if folder {
                    scan(&paths[0].canonicalize()?, &owner)?
                } else {
                    paths
                };
                if folder {
                    let known: BTreeSet<_> = existing.iter().map(|(_, s)| s.file.clone()).collect();
                    files.retain(|path| !known.contains(path));
                }
                if files.is_empty() {
                    return Err(invalid("目录中没有可导入的新模型"));
                }
                stats.total.store(files.len(), Ordering::Relaxed);
                let progress = |done| {
                    check(&owner)?;
                    stats.done.store(done, Ordering::Relaxed);
                    Ok(())
                };
                if kind == Kind::Textures {
                    let (db, images) = project::import_images(&files, &existing, progress)?;
                    Ok((db, Default::default(), images))
                } else {
                    let (db, models) = project::decode(&files, &existing, progress)?;
                    Ok((db, models, Default::default()))
                }
            };
            decode().map_err(|e| e.to_string())
        })
        .map_err(io::Error::other)?;
        self.pending_import = Some(Pending {
            _owner: scope,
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
                "扫描资源目录…".into()
            } else {
                format!("导入 {done} / {n}")
            });
            return Ok(false);
        };
        self.pending_import = None;
        let (db, assets, images) = batch.as_ref();
        let mut sources = self.sources.clone();
        for (key, s) in db.iter() {
            if sources.source(key).is_some() {
                return Err(invalid("导入期间资源已改变，请重试"));
            }
            sources.register(key, s.file.clone(), s.inputs.clone())?;
        }
        for (name, mesh) in assets {
            if !self.palette.contains(name) {
                self.palette.push(name.clone());
            }
            self.assets.insert(name.clone(), mesh.clone());
        }
        self.images.extend(images.clone());
        self.inspector.images(self.images.keys().cloned());
        self.sources = sources;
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
            ui.set_import_status("准备导入…".into());
            ui.set_notice("正在后台检查资源和依赖".into());
        }
    }
    pub(super) fn finish_import(&mut self, ui: &mut Studio, cancel: bool) {
        if cancel {
            self.pending_import = None;
            ui.set_import_busy(false);
            ui.set_failed(false);
            ui.set_notice("已取消本批导入".into());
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
                .map(|_| "已导入全部资源。保存项目后保留依赖。".to_owned())
                .unwrap_or_else(|e| e.to_string()),
        );
    }
}

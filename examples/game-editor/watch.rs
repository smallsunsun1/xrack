//! Opt-in local reload. A pending model import owns a single scene token.
//! Changed files never replace a user's unsaved open map.
use super::{Editor, project};
use std::{collections::BTreeMap, io, path::Path, time::SystemTime};
use xrack_assets::{AssetDatabase, AssetPool};
use xrack_runtime::{MeshAsset3D, SceneScope};

type Stamp = Option<(SystemTime, u64)>;
type Models = (BTreeMap<String, MeshAsset3D>, project::Images);
fn stamp(path: &Path) -> Stamp {
    let meta = path.metadata().ok()?;
    Some((meta.modified().ok()?, meta.len()))
}
fn inputs(db: &AssetDatabase) -> Vec<Stamp> {
    db.iter()
        .flat_map(|(_, s)| s.inputs.iter().map(|p| stamp(p)))
        .collect()
}
pub struct Watch {
    map: Stamp,
    assets: Vec<Stamp>,
    pool: AssetPool<u64, Models>,
    scope: SceneScope,
    pending: Option<(u64, Vec<Stamp>)>,
    epoch: u64,
}
impl Watch {
    pub fn new(path: &Path, assets: &AssetDatabase) -> Self {
        Self {
            map: stamp(path),
            assets: inputs(assets),
            pool: AssetPool::new(usize::MAX, 1),
            scope: SceneScope::new(),
            pending: None,
            epoch: 0,
        }
    }
    pub fn saved(&mut self, path: &Path) {
        self.map = stamp(path);
    }
    fn poll(&mut self, db: &AssetDatabase) -> io::Result<Option<Models>> {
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
                    return Ok(Some((*models).clone()));
                }
            }
        }
        if current != self.assets {
            self.pool.trim();
            self.epoch = self.epoch.wrapping_add(1);
            let db = db.clone();
            let bytes = current
                .iter()
                .flatten()
                .fold(0usize, |n, (_, size)| n.saturating_add(*size as usize))
                .max(1);
            self.pool
                .preload(self.epoch, bytes, self.scope.token(), move |_| {
                    Ok((
                        project::models(&db).map_err(|e| e.to_string())?,
                        project::images(&db).map_err(|e| e.to_string())?,
                    ))
                })
                .map_err(io::Error::other)?;
            self.assets = current.clone();
            self.pending = Some((self.epoch, current));
        }
        Ok(None)
    }
}
impl Editor {
    pub(super) fn changed_files(&mut self) -> io::Result<Option<&'static str>> {
        if self.drag.is_some() || self.session.is_some() {
            return Ok(None);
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
        if let Some((models, images)) = models {
            for (_, map) in self.documents() {
                super::workbench::motion::validate(map, &models)?;
            }
            self.assets = models;
            self.images = images;
            self.surfaces = Default::default();
            if !map_changed {
                return Ok(Some("模型与材质已更新"));
            }
        }
        if !map_changed {
            return Ok(None);
        }
        if self.doc.dirty() {
            return Ok(Some("磁盘地图已变化，保留未保存的草稿。需要时可重新加载"));
        }
        self.handle("load", [0.; 2], [0.; 2])?;
        Ok(Some("已载入外部地图修改"))
    }
}

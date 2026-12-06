//! Collect scene exports from retained component delegates in model order.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::{ChangeSignal, RowKey, component::dynamic_children::new_component_handle};

use nalgebra::Rotation3;

use super::{SceneMeshCache, SceneModel, SceneMountPlacement, ScenePlacement};
use crate::scene3d::SceneInstancePlacement;

#[derive(Default)]
pub(crate) struct DelegateScenes {
    namespace: Option<u64>,
    placement: Option<Option<ScenePlacement>>,
    rows: BTreeMap<RowKey, MountedScene>,
    order: Vec<RowKey>,
    revision: u64,
    scene: Option<Arc<SceneModel>>,
    publication: ChangeSignal,
    handles: Option<Box<Handles>>,
}

struct MountedScene {
    source: Arc<SceneModel>,
    placed: Arc<SceneModel>,
    placement: Option<SceneInstancePlacement>,
}

#[derive(Default)]
struct Handles {
    by_key: BTreeMap<RowKey, i64>,
    by_id: BTreeMap<i64, (RowKey, usize)>,
}

impl DelegateScenes {
    pub(crate) fn observed_revision(&self) -> u64 {
        self.publication.track();
        self.revision
    }

    pub(crate) fn event_rows(&mut self) -> Vec<(RowKey, i64)> {
        let handles = self.handles.get_or_insert_with(Box::default);
        self.order
            .iter()
            .enumerate()
            .map(|(index, &key)| (key, handles.id(key, index)))
            .collect()
    }

    pub fn handle_at(&mut self, key: RowKey, index: usize, mounted: bool) -> i64 {
        self.publication.track();
        if !mounted || !self.rows.contains_key(&key) {
            return 0;
        }
        let handles = self.handles.get_or_insert_with(Box::default);
        handles.id(key, index)
    }

    pub fn handle_row(&self, id: i64) -> Option<(RowKey, usize)> {
        self.publication.track();
        self.handles.as_ref()?.by_id.get(&id).copied()
    }

    pub fn retain_handles(&mut self, mut live: impl FnMut(RowKey) -> bool) {
        if let Some(handles) = &mut self.handles {
            handles.by_key.retain(|&key, id| {
                if live(key) {
                    true
                } else {
                    handles.by_id.remove(id);
                    false
                }
            });
        }
    }

    pub fn project(
        &mut self,
        exports: impl IntoIterator<Item = (RowKey, Arc<SceneModel>, Option<SceneInstancePlacement>)>,
        placement: Option<SceneMountPlacement>,
    ) -> Arc<SceneModel> {
        static NEXT_NAMESPACE: AtomicU64 = AtomicU64::new(1);
        let namespace = *self
            .namespace
            .get_or_insert_with(|| NEXT_NAMESPACE.fetch_add(1, Ordering::Relaxed));
        let mut updated = BTreeMap::new();
        let mut order = Vec::new();
        let mut changed = false;
        let mut meshes = SceneMeshCache::default();
        let placement = placement.map(SceneMountPlacement::resolve);
        let same_placement = self.placement == placement;
        self.placement = placement;
        let parent = placement.unwrap_or_else(|| Some(ScenePlacement::identity()));
        for (key, source, instance) in exports {
            let row = self
                .rows
                .remove(&key)
                .filter(|row| {
                    same_placement && Arc::ptr_eq(&row.source, &source) && row.placement == instance
                })
                .unwrap_or_else(|| {
                    changed = true;
                    let placed = if placement.is_some()
                        || instance.is_some()
                        || source.fragment.is_some()
                        || source.has_unplaced_motion()
                    {
                        let namespace: Arc<str> = format!(
                            "delegate-{namespace:x}-{:x}-{:x}-{:x}",
                            key.model, key.row, key.scope
                        )
                        .into();
                        parent
                            .and_then(|parent| {
                                let pose = if let Some(SceneInstancePlacement(transform)) = instance
                                {
                                    let rotation = Rotation3::from_matrix_eps(
                                        &transform.linear,
                                        1.0e-5,
                                        24,
                                        Rotation3::identity(),
                                    );
                                    parent.then_child(transform, rotation)?
                                } else {
                                    parent
                                };
                                source.place_loaded_scene(
                                    (&namespace, &namespace, None),
                                    pose,
                                    &mut meshes,
                                    None,
                                )
                            })
                            .unwrap_or_default()
                    } else {
                        source.clone()
                    };
                    MountedScene {
                        source,
                        placed,
                        placement: instance,
                    }
                });
            updated.insert(key, row);
            order.push(key);
        }
        self.rows = updated;
        let order_changed = self.order != order;
        if order_changed {
            let published = &self.rows;
            if let Some(handles) = &mut self.handles {
                handles.by_key.retain(|key, id| {
                    if published.contains_key(key) {
                        true
                    } else {
                        handles.by_id.remove(id);
                        false
                    }
                });
            }
        }
        if changed || order_changed {
            self.scene =
                Some(SceneModel::from_parts(order.iter().filter_map(|key| {
                    self.rows.get(key).map(|row| row.placed.clone())
                })));
            self.order = order;
        }
        if order_changed {
            self.revision += 1;
            self.publication.notify();
        }
        self.scene.clone().unwrap_or_default()
    }
}

impl Handles {
    fn id(&mut self, key: RowKey, index: usize) -> i64 {
        let id = *self.by_key.entry(key).or_insert_with(new_component_handle);
        self.by_id.insert(id, (key, index));
        id
    }
}

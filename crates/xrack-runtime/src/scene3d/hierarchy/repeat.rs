//! Row-driven placement of reusable scene fragments.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    sync::{Arc, Weak},
};

use nalgebra::Rotation3;

use super::{MAX_NODES, SceneMeshCache, SceneModel, ScenePlacement, SceneTransform};
use crate::{RecordValue, RowKey, Value, VecModel, scene3d::InstanceTableRow};

const HISTORY_LIMIT: usize = 6;

/// The fields used to place one copy of a scene fragment.
#[doc(hidden)]
pub struct FragmentPlacementRow<'a> {
    pub key: Option<&'a str>,
    pub active: bool,
    pub pose: InstanceTableRow,
}

impl<'a> FragmentPlacementRow<'a> {
    pub(crate) fn from_record(row: &'a RecordValue) -> Self {
        Self {
            key: match row.field("key") {
                Some(Value::String(key)) => Some(key),
                _ => None,
            },
            active: !matches!(row.field("active"), Some(Value::Bool(false))),
            pose: InstanceTableRow::pose_from_record(row),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
enum PlacementKey {
    Row(RowKey),
    Named(String),
}

struct MountedFragment {
    pose: (SceneTransform, Rotation3<f32>),
    model: Arc<SceneModel>,
}

struct RepeatProjection {
    input: Weak<SceneModel>,
    source: (u64, Option<u64>),
    revision: u64,
    mounts: HashMap<PlacementKey, MountedFragment>,
    scene: Arc<SceneModel>,
}

#[derive(Default)]
pub(in crate::scene3d) struct RepeatProjectionCache(RefCell<VecDeque<RepeatProjection>>);

impl RepeatProjectionCache {
    pub(in crate::scene3d) const fn new() -> Self {
        Self(RefCell::new(VecDeque::new()))
    }

    pub(in crate::scene3d) fn project<T>(
        &self,
        fragment: &Arc<SceneModel>,
        rows: &VecModel<T>,
        mut project: impl for<'a> FnMut(&'a T) -> FragmentPlacementRow<'a>,
    ) -> Arc<SceneModel> {
        let (_, revision) = rows.contents_stamp();
        if fragment.source_rows == 0 || !fragment.has_authored_placement() {
            return Arc::default();
        }
        let source = rows.row_cache_identity();
        let shared = rows.is_shared();
        let mut previous = shared
            .then(|| {
                let mut cache = self.0.borrow_mut();
                let index = cache.iter().position(|entry| {
                    entry.input.as_ptr() == Arc::as_ptr(fragment) && entry.source == source
                })?;
                cache.remove(index)
            })
            .flatten();
        if previous
            .as_ref()
            .is_some_and(|entry| entry.revision == revision)
            && let Some(entry) = previous.take()
        {
            let scene = entry.scene.clone();
            self.0.borrow_mut().push_front(entry);
            crate::update_profile::scene_projection(true);
            return scene;
        }

        let mut placements = Vec::new();
        let mut names = HashMap::new();
        rows.visit_rows_untracked(MAX_NODES, |_, row_key, row| {
            let placement = project(row);
            if !placement.active {
                return;
            }
            let Some(pose) = placement.pose.local_pose() else {
                return;
            };
            let key = match placement.key {
                Some(name) if name.is_empty() || name.len() > 256 => return,
                Some(name) => {
                    *names.entry(name.to_owned()).or_insert(0usize) += 1;
                    PlacementKey::Named(name.to_owned())
                }
                None => PlacementKey::Row(row_key),
            };
            placements.push((key, pose));
        });

        let (previous_scene, mut old_mounts) = previous.map_or_else(
            || (None, HashMap::new()),
            |entry| (Some(entry.scene), entry.mounts),
        );
        let mut mounts = HashMap::new();
        let mut models = Vec::new();
        let mut meshes = SceneMeshCache::default();
        let limit = MAX_NODES / fragment.source_rows as usize;
        for (key, pose) in placements {
            if models.len() == limit {
                break;
            }
            if let PlacementKey::Named(name) = &key
                && names.get(name) != Some(&1)
            {
                continue;
            }
            let mount = old_mounts.remove(&key).filter(|mount| mount.pose == pose);
            let mount = match mount {
                Some(mount) => mount,
                None => {
                    let namespace;
                    let (name, authored) = match &key {
                        PlacementKey::Named(name) => (name.as_str(), true),
                        PlacementKey::Row(key) => {
                            namespace = format!("@row/{:016x}/{:016x}", key.model, key.row);
                            (namespace.as_str(), false)
                        }
                    };
                    let Some(model) = fragment.place_fragment(
                        name,
                        authored,
                        ScenePlacement::new(pose.0, pose.1),
                        &mut meshes,
                    ) else {
                        continue;
                    };
                    MountedFragment { pose, model }
                }
            };
            models.push(mount.model.clone());
            if shared {
                mounts.insert(key, mount);
            }
        }
        let same_scene = previous_scene.filter(|scene| scene.has_parts(&models));
        crate::update_profile::scene_projection(same_scene.is_some());
        let scene = same_scene.unwrap_or_else(|| SceneModel::from_parts(models));
        if shared {
            let mut cache = self.0.borrow_mut();
            cache.truncate(HISTORY_LIMIT - 1);
            cache.push_front(RepeatProjection {
                input: Arc::downgrade(fragment),
                source,
                revision,
                mounts,
                scene: scene.clone(),
            });
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point3D;

    #[test]
    fn unchanged_fragments_survive_edits_without_rebuilding_their_geometry() {
        fn project(x: &f64) -> FragmentPlacementRow<'_> {
            FragmentPlacementRow {
                active: true,
                key: None,
                pose: InstanceTableRow {
                    position: Point3D::new(*x, 0.0, 0.0),
                    ..Default::default()
                },
            }
        }
        let source = VecModel::from(vec![()]);
        let fragment = super::super::prepare_model(
            &source,
            |_| None,
            true,
            (false, super::super::ScenePreparation::Fragment),
        );
        let placements = VecModel::from(vec![0.0, 3.0]);
        let bound = placements.clone();
        let cache = RepeatProjectionCache::new();
        let first = cache.project(&fragment, &bound, project);
        let unchanged = cache.project(&fragment, &bound, |_| {
            panic!("revisited an unchanged model")
        });
        assert!(Arc::ptr_eq(&first, &unchanged));

        let reference = first.node_reference(0);
        let key = PlacementKey::Row(bound.row_key(0).unwrap());
        let mounted = cache.0.borrow()[0].mounts[&key].model.clone();
        assert!(bound.move_row(0, 1));
        let reordered = cache.project(&fragment, &bound, project);
        assert_eq!(reordered.resolve_node(&reference), 1);
        assert!(Arc::ptr_eq(
            &cache.0.borrow()[0].mounts[&key].model,
            &mounted
        ));

        assert!(bound.set_row(0, 5.0));
        let other_changed = cache.project(&fragment, &bound, project);
        assert_eq!(other_changed.resolve_node(&reference), 1);
        assert!(Arc::ptr_eq(
            &cache.0.borrow()[0].mounts[&key].model,
            &mounted
        ));
        assert!(bound.set_row(1, 6.0));
        let moved = cache.project(&fragment, &bound, project);
        assert_eq!(moved.resolve_node(&reference), 1);
        assert!(!Arc::ptr_eq(
            &cache.0.borrow()[0].mounts[&key].model,
            &mounted
        ));
        assert_eq!(first.resolve_node(&reference), 0);
    }

    #[test]
    fn only_valid_active_rows_participate_in_explicit_key_matching() {
        let source = VecModel::from(vec![()]);
        let fragment = super::super::prepare_model(
            &source,
            |_| None,
            true,
            (false, super::super::ScenePreparation::Fragment),
        );
        let too_long = "a".repeat(257);
        let rows = VecModel::from(vec![
            ("active", true, 0.0),
            ("active", false, 0.0),
            ("active", true, f64::INFINITY),
            ("duplicate", true, 0.0),
            ("duplicate", true, 3.0),
            ("", true, 0.0),
            (too_long.as_str(), true, 0.0),
        ]);
        let scene = RepeatProjectionCache::new().project(&fragment, &rows, |&(name, active, x)| {
            FragmentPlacementRow {
                active,
                key: Some(name),
                pose: InstanceTableRow {
                    position: Point3D::new(x, 0.0, 0.0),
                    ..Default::default()
                },
            }
        });
        assert_eq!(scene.source_rows, 1);
        assert!(scene.node_reference(0).ends_with("/active"));
    }
}

//! Compose resolved scene roots without reprojecting their authored rows.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock, Weak},
};

use super::{
    ExternalLodCameras, LodGroup, LodSceneNodes, MAX_NODES, MAX_SCENE_LIGHTS, ModelGeometry,
    NodeFrame, SceneCamera, SceneGeometry, SceneInspectionNode, SceneLodFade, SceneModel,
    SceneObject, SceneVisibility, SelectedCamera,
};
use crate::PhysicsWorld3D;

#[derive(Debug)]
struct ScenePart {
    model: Arc<SceneModel>,
    row_offset: u32,
    scope_offset: u16,
    lod_cameras: OnceLock<Option<Arc<ExternalLodCameras>>>,
}

impl ScenePart {
    fn objects<'a>(
        &'a self,
        geometry: &'a SceneGeometry,
    ) -> impl Iterator<Item = SceneObject> + 'a {
        geometry.iter().map(|source| {
            let mut object = source.clone();
            if let Some(row) = object.scene_row() {
                object = object.with_source_row(row + self.row_offset);
            }
            if let Some(order) = &mut object.instance_order {
                order.group[0] += self.row_offset;
            }
            if object.lighting_index != 0 {
                object.lighting_index += self.scope_offset;
            }
            object
        })
    }
}

#[derive(Debug)]
struct ViewGeometry {
    inputs: Box<[Weak<SceneGeometry>]>,
    combined: Arc<SceneGeometry>,
}

/// Separate namespaces for each authored root, with one row and scope space
/// for the renderer and spatial queries.
#[derive(Debug)]
pub(super) struct SceneComposition {
    parts: Box<[ScenePart]>,
    primary: OnceLock<Arc<SceneGeometry>>,
    lod_group_count: usize,
    has_lods: bool,
    pub(super) has_subtree_lods: bool,
    pub(super) preload_count: usize,
    pub(super) has_colliders: bool,
    views: Mutex<VecDeque<ViewGeometry>>,
    physics: Mutex<Option<Arc<SceneModel>>>,
}

impl PartialEq for SceneComposition {
    fn eq(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(left, right)| {
                Arc::ptr_eq(&left.model, &right.model) || left.model == right.model
            })
    }
}

fn combined_geometry<'a>(
    parts: impl Iterator<Item = (&'a ScenePart, &'a SceneGeometry)> + Clone,
    lod_objects: usize,
) -> Arc<SceneGeometry> {
    let lod_nodes = if parts
        .clone()
        .any(|(_, geometry)| geometry.lod_nodes.is_some())
    {
        let count = parts.clone().last().map_or(0, |(part, _)| {
            usize::from(part.scope_offset) + usize::from(part.model.scope_span)
        }) + 1;
        let excluded = parts
            .clone()
            .filter(|(_, geometry)| geometry.lod_nodes.is_some())
            .flat_map(|(part, geometry)| {
                (1..=part.model.scope_span).filter_map(move |rank| {
                    (!geometry.node_visible(rank)).then_some(usize::from(rank + part.scope_offset))
                })
            });
        Some(LodSceneNodes::new(SceneVisibility::excluding(
            count, excluded,
        )))
    } else {
        None
    };
    let objects = parts
        .flat_map(|(part, geometry)| part.objects(geometry))
        .take(MAX_NODES)
        .collect();
    SceneGeometry::with_lod_nodes(objects, lod_objects, lod_nodes)
}

impl SceneComposition {
    pub(super) fn primary_geometry(&self) -> &Arc<SceneGeometry> {
        self.primary.get_or_init(|| {
            // Combining another root can reuse the parts directly. Flatten
            // object poses and scope offsets only for a geometry consumer.
            combined_geometry(
                self.parts
                    .iter()
                    .map(|part| (part, part.model.primary_geometry().as_ref())),
                0,
            )
        })
    }

    pub(super) fn capture_subtrees(&self, name: &str, offset: u16, ranges: &mut Vec<[u16; 2]>) {
        for part in &self.parts {
            part.model
                .capture_subtrees(name, offset + part.scope_offset, ranges);
        }
    }

    pub(super) fn place_loaded_parts(
        &self,
        key: &str,
        transform: super::SceneTransform,
        rotation: nalgebra::Rotation3<f32>,
        cache: &mut super::SceneMeshCache,
    ) -> Option<Arc<SceneModel>> {
        let parts = self
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| {
                part.model
                    .place_loaded_scene(&format!("{key}/{index}"), transform, rotation, cache)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(SceneModel::from_parts(parts))
    }

    pub(super) fn node_key(&self, row: u32) -> Option<(crate::RowKey, &str)> {
        let part = self
            .parts
            .iter()
            .rev()
            .find(|part| part.row_offset <= row)?;
        part.model.node_key(row - part.row_offset)
    }

    pub(super) fn match_node_key(
        &self,
        key: crate::RowKey,
        namespace: &str,
        offset: u32,
        result: &mut Option<u32>,
    ) -> bool {
        self.parts.iter().all(|part| {
            part.model
                .match_node_key(key, namespace, offset + part.row_offset, result)
        })
    }

    pub(super) fn same_node_sources(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(left, right)| {
                left.row_offset == right.row_offset && left.model.same_node_sources(&right.model)
            })
    }

    pub(super) fn camera(&self, id: &str) -> Option<SelectedCamera<'_>> {
        self.parts.iter().find_map(|part| {
            let mut camera = part.model.named_camera(id)?;
            camera.row += part.row_offset;
            Some(camera)
        })
    }

    pub(super) fn named_row(&self, name: &str) -> Option<i64> {
        self.parts
            .iter()
            .find_map(|part| Some(part.model.named_row(name)? + i64::from(part.row_offset)))
    }

    pub(super) fn append_inspection_nodes(
        &self,
        offset: u32,
        nodes: &mut Vec<SceneInspectionNode>,
    ) {
        for part in &self.parts {
            part.model
                .append_inspection_nodes(offset + part.row_offset, nodes);
        }
    }

    pub(super) fn frame_at_row(&self, row: u32) -> Option<(&SceneModel, &NodeFrame, u16)> {
        let part = self
            .parts
            .iter()
            .rev()
            .find(|part| part.row_offset <= row)?;
        let (scene, frame, offset) = part.model.frame_at_row(row - part.row_offset)?;
        Some((scene, frame, offset + part.scope_offset))
    }

    pub(super) fn frame(&self, id: &str) -> Option<(&SceneModel, &NodeFrame, u16)> {
        self.parts.iter().find_map(|part| {
            let (model, frame, offset) = part.model.find_frame(id)?;
            Some((model, frame, offset + part.scope_offset))
        })
    }

    pub(super) fn preload_object(&self, mut index: usize) -> Option<&SceneObject> {
        if index >= self.preload_count {
            return None;
        }
        for part in &self.parts {
            let count = part.model.preload_count();
            if index < count {
                return part.model.preload_object(index);
            }
            index -= count;
        }
        None
    }

    pub(super) fn lod_group(&self, mut index: usize) -> Option<&LodGroup> {
        for part in &self.parts {
            if let Some(composition) = part.model.composition() {
                if index < composition.lod_group_count {
                    return composition.lod_group(index);
                }
                index -= composition.lod_group_count;
            } else {
                if let Some(group) = part.model.lod_groups.get(index) {
                    return Some(group);
                }
                index -= part.model.lod_groups.len();
            }
        }
        None
    }

    pub(super) fn collisions(&self) -> Arc<SceneGeometry> {
        let objects = self
            .parts
            .iter()
            .flat_map(|part| part.objects(part.model.collision_geometry()))
            .take(MAX_NODES)
            .collect();
        SceneGeometry::new(objects, 0)
    }

    pub(super) fn render_geometry(
        &self,
        camera: &SceneCamera,
        fade: SceneLodFade,
        allow_subtree_fade: bool,
    ) -> Arc<SceneGeometry> {
        if !self.has_lods {
            return self.primary_geometry().clone();
        }

        let geometry_for = |part: &ScenePart, fade, allow_subtree_fade| {
            let references = part.lod_cameras.get_or_init(|| {
                part.model
                    .subtree_lods
                    .as_ref()?
                    .external_cameras(|id| self.camera(id).map(|camera| camera.entry))
            });
            part.model.render_geometry_with_references(
                camera,
                fade,
                references.as_ref(),
                allow_subtree_fade,
            )
        };
        let mut geometries: Vec<_> = self
            .parts
            .iter()
            .map(|part| geometry_for(part, fade, allow_subtree_fade))
            .collect();
        // A fade needs both variants. Use hard choices when concatenation
        // would cut through a coarse/fine pair at the instance limit.
        if geometries.iter().any(|geometry| geometry.lod_fade)
            && geometries
                .iter()
                .map(|geometry| geometry.len())
                .sum::<usize>()
                > MAX_NODES
        {
            for (part, geometry) in self.parts.iter().zip(&mut geometries) {
                *geometry = geometry_for(part, SceneLodFade::default(), false);
            }
        }
        if self
            .parts
            .iter()
            .zip(&geometries)
            .all(|(part, geometry)| Arc::ptr_eq(part.model.primary_geometry(), geometry))
        {
            return self.primary_geometry().clone();
        }

        let mut views = self
            .views
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cached = views.iter().position(|view| {
            view.inputs
                .iter()
                .zip(&geometries)
                .all(|(before, after)| before.as_ptr() == Arc::as_ptr(after))
        });
        let entry = cached
            .and_then(|index| views.remove(index))
            .unwrap_or_else(|| {
                let count = geometries.iter().map(|geometry| geometry.lod_objects).sum();
                ViewGeometry {
                    inputs: geometries.iter().map(Arc::downgrade).collect(),
                    combined: combined_geometry(
                        self.parts.iter().zip(geometries.iter().map(Arc::as_ref)),
                        count,
                    ),
                }
            });
        let combined = entry.combined.clone();
        views.truncate(3);
        views.push_front(entry);
        combined
    }

    pub(super) fn with_physics(&self, world: &PhysicsWorld3D) -> Option<Arc<SceneModel>> {
        let mut changed = false;
        let parts: Vec<_> = self
            .parts
            .iter()
            .map(|part| {
                let next = part.model.with_physics(world);
                changed |= next.is_some();
                next.unwrap_or_else(|| part.model.clone())
            })
            .collect();
        if !changed {
            return None;
        }
        let mut cache = self
            .physics
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(previous) = cache.as_ref()
            && previous.has_parts(&parts)
        {
            return Some(previous.clone());
        }
        let result = SceneModel::from_parts(parts);
        *cache = Some(result.clone());
        Some(result)
    }
}

impl SceneModel {
    pub(super) fn has_parts(self: &Arc<Self>, parts: &[Arc<Self>]) -> bool {
        match parts {
            [] => self.source_rows == 0,
            [part] => Arc::ptr_eq(self, part),
            parts => self.composition().is_some_and(|composition| {
                composition.parts.len() == parts.len()
                    && composition
                        .parts
                        .iter()
                        .zip(parts)
                        .all(|(before, after)| Arc::ptr_eq(&before.model, after))
            }),
        }
    }

    pub(super) fn from_parts(models: impl IntoIterator<Item = Arc<Self>>) -> Arc<Self> {
        let mut parts = Vec::new();
        let mut source_rows = 0u32;
        let mut scope_span = 0u16;
        for model in models {
            if model.source_rows == 0 {
                continue;
            }
            let Some(next_rows) = source_rows.checked_add(model.source_rows) else {
                break;
            };
            let Some(next_scope) = scope_span.checked_add(model.scope_span) else {
                break;
            };
            parts.push(ScenePart {
                model,
                row_offset: source_rows,
                scope_offset: scope_span,
                lod_cameras: OnceLock::new(),
            });
            source_rows = next_rows;
            scope_span = next_scope;
        }
        if let [part] = parts.as_slice() {
            return part.model.clone();
        }
        let has_subtree_lods = parts.iter().any(|part| part.model.has_subtree_lods());
        let imported_lights: Vec<_> = parts
            .iter()
            .flat_map(|part| {
                part.model
                    .imported_lights
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .map(|light| {
                        let mut light = *light;
                        light.scope = light.scope.shifted(part.scope_offset);
                        if light.node_rank != 0 {
                            light.node_rank += part.scope_offset;
                        }
                        light
                    })
            })
            .take(if has_subtree_lods {
                usize::MAX
            } else {
                MAX_SCENE_LIGHTS
            })
            .collect();
        let has_colliders = parts.iter().any(|part| part.model.has_collision_shapes());
        let lod_group_count = parts
            .iter()
            .map(|part| {
                part.model
                    .composition()
                    .map_or(part.model.lod_groups.len(), |nested| nested.lod_group_count)
            })
            .sum();
        let has_lods = parts.iter().any(|part| {
            !part.model.lod_groups.is_empty()
                || part.model.subtree_lods.is_some()
                || part.model.composition().is_some_and(|parts| parts.has_lods)
        });
        let preload_count = parts
            .iter()
            .map(|part| part.model.preload_count())
            .sum::<usize>()
            .min(MAX_NODES);
        let mut first_camera = parts.iter().find_map(|part| {
            let mut camera = part.model.first_camera.clone()?;
            camera.entry.row += part.row_offset;
            Some(camera)
        });
        if let Some(camera) = &mut first_camera
            && let Some(name) = &camera.name
        {
            let row = parts
                .iter()
                .find_map(|part| Some(part.model.named_camera(name)?.row + part.row_offset));
            if row != Some(camera.entry.row) {
                camera.name = None;
            }
        }
        let scene_particle_surfaces =
            crate::scene3d::particles::surface::SceneSurfaceCache::default();
        if let Some(tables) = parts
            .iter()
            .find_map(|part| part.model.scene_particle_surfaces.owner())
        {
            scene_particle_surfaces.share(tables);
        }
        Arc::new(Self {
            geometry: ModelGeometry::Composed(Box::new(SceneComposition {
                parts: parts.into_boxed_slice(),
                primary: OnceLock::new(),
                lod_group_count,
                has_lods,
                has_subtree_lods,
                preload_count,
                has_colliders,
                views: Mutex::default(),
                physics: Mutex::default(),
            })),
            scene_particle_surfaces,
            collision_rows: Vec::new(),
            collision_geometry: OnceLock::new(),
            cameras: Default::default(),
            first_camera,
            imported_lights: (!imported_lights.is_empty()).then(|| Arc::from(imported_lights)),
            frames: Default::default(),
            lod_groups: Vec::new(),
            subtree_lods: None,
            lod_selection: super::SceneLodSelection::Primary,
            physics: None,
            source_rows,
            row_keys: Default::default(),
            node_namespace: Default::default(),
            fragment: None,
            placement_source: None,
            scope_span,
        })
    }

    pub(crate) fn combine(shared: &Arc<Self>, local: &Arc<Self>) -> Arc<Self> {
        if shared.source_rows == 0 {
            return local.clone();
        }
        if local.source_rows == 0 {
            return shared.clone();
        }
        let mut roots = Vec::new();
        for model in [shared, local] {
            if let Some(composition) = model.composition() {
                roots.extend(composition.parts.iter().map(|part| part.model.clone()));
            } else {
                roots.push(model.clone());
            }
        }
        Self::from_parts(roots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::SceneNodeDefinition;

    #[test]
    fn nested_compositions_only_flatten_geometry_for_consumers() {
        let model = |id: &str| {
            let node = SceneNodeDefinition {
                id: id.into(),
                mesh: "primitive:box",
                scale: [1.0; 3],
                visible: true,
                opacity: 1.0,
                layers: crate::scene3d::MAIN_LAYER,
                ..Default::default()
            }
            .prepare(|_| None, true)
            .expect("valid cube node");
            super::super::prepare_spatial_nodes(vec![node])
        };
        let first = model("first");
        let second = model("second");
        let third = model("third");
        let partial = SceneModel::combine(&first, &second);
        let full = SceneModel::combine(&partial, &third);
        let partial = partial.composition().expect("intermediate composition");
        let composition = full.composition().expect("final composition");
        assert!(partial.primary.get().is_none());
        assert!(composition.primary.get().is_none());

        assert_eq!(composition.named_row("third"), Some(2));
        assert!(composition.primary.get().is_none());

        let objects = full.objects();
        assert_eq!(objects.len(), 3);
        for (row, (object, name)) in objects.iter().zip(["first", "second", "third"]).enumerate() {
            assert_eq!(object.id, name);
            assert_eq!(object.scene_row(), Some(row as u32));
        }
        assert!(composition.primary.get().is_some());
        assert!(partial.primary.get().is_none());
        assert!(Arc::ptr_eq(objects, full.objects()));
    }
}

//! Keep the previous DFS order and update only dirty subtrees. Slots own
//! immutable published snapshots until all their external readers are gone.
use super::*;
use crate::RowKey;
use std::collections::HashSet;

#[derive(Debug)]
pub(super) struct Stream {
    pub revision: u64,
    pub previous: Option<u64>,
    pub changed: Box<[u32]>,
    pub refitted: usize,
    pub imported: usize,
}

fn revision() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Default)]
pub(in crate::scene3d) struct RetainedHierarchy {
    structure: Option<(u64, u64)>,
    dirty: HashSet<RowKey>,
    slots: Vec<Slot>,
}

struct Slot {
    scene: Arc<SceneModel>,
    spans: HashMap<RowKey, [u16; 2]>,
    preorder: Vec<usize>,
    object: Vec<Option<usize>>,
    pending: HashSet<RowKey>,
    imported: usize,
}

impl RetainedHierarchy {
    pub(in crate::scene3d) fn invalidate(&mut self, key: RowKey) {
        self.dirty.insert(key);
    }

    pub(super) fn patch(
        &mut self,
        structure: (u64, u64),
        project: impl Fn(usize, RowKey) -> Option<SceneNode>,
    ) -> Option<Arc<SceneModel>> {
        if self.structure != Some(structure) || self.dirty.is_empty() {
            self.structure = Some(structure);
            self.slots.clear();
            self.dirty.clear();
            return None;
        }
        for slot in &mut self.slots {
            slot.pending.extend(self.dirty.iter().copied());
        }
        self.dirty.clear();
        let previous = self
            .slots
            .last()?
            .scene
            .source_geometry()
            .stream_revision()?;
        let index = self.slots.iter().rposition(Slot::available)?;
        let mut slot = self.slots.swap_remove(index);
        // If eligibility changed, discard this unpublished slot and go
        // through the canonical builder. Never expose a partially edited tree.
        if slot.apply(previous, project).is_none() {
            self.slots.clear();
            return None;
        }
        let scene = slot.scene.clone();
        self.slots.push(slot);
        Some(scene)
    }

    pub(in crate::scene3d) fn remember<'a>(
        &mut self,
        scene: &Arc<SceneModel>,
        node: impl Fn(RowKey) -> Option<&'a SceneNode>,
    ) {
        // One render and one previous frame. A retained user snapshot must
        // never force an unbounded queue of historical scenes.
        if self.slots.len() == 2 {
            self.slots.remove(0);
        }
        if let Some(slot) = Slot::new(scene, node) {
            // A second slot may have been built while the last one was
            // pinned. Never bridge a reparent or changed mesh cardinality.
            if self
                .slots
                .iter()
                .any(|s| s.spans != slot.spans || s.object != slot.object)
            {
                self.slots.clear();
            }
            let _ = scene.source_geometry().stream.set(Stream {
                revision: revision(),
                previous: None,
                changed: Box::default(),
                refitted: 0,
                imported: slot.imported,
            });
            self.slots.push(slot);
        } else {
            self.slots.clear();
        }
    }
}

fn eligible(node: &SceneNode) -> bool {
    !node.id.is_empty()
        && node.visible
        && node.opacity > 0.
        && node.parent_node.is_none()
        && !node.world_locked
        && node.physics.is_none()
        && node.camera.is_none()
        && node.aim.is_none()
        && node.path.is_none()
        && node.follow.is_none()
        && node.decal.is_none()
        && node.authored_skin.is_none()
        && node.spatial_motion.is_none()
        && node.inspection_kind.is_none()
        && node.collision_shapes.is_none()
        && node.instance_of.is_empty()
        && node.instance_root.is_empty()
        && !node.instance_template
        && !node.lod_switch
        && node.lod_of.is_empty()
        && node.node_catalog.is_none()
        && node.model_blend.is_none()
        && node.placements.is_none()
        && matches!(node.mesh, None | Some(MeshAsset::Static(_)))
}

impl Slot {
    fn new<'a>(
        scene: &Arc<SceneModel>,
        get: impl Fn(RowKey) -> Option<&'a SceneNode>,
    ) -> Option<Self> {
        let count = scene.row_keys.len();
        if count == 0
            || scene.frames.len() != count
            || scene.source_rows as usize != count
            || scene.physics.is_some()
            || !scene.collision_rows.is_empty()
            || !scene.lod_groups.is_empty()
            || scene.subtree_lods.is_some()
        {
            return None;
        }
        let mut preorder = vec![0; count];
        let mut spans = HashMap::with_capacity(count);
        let mut object = vec![None; count];
        let mut next = 0;
        let mut imported = 0;
        for (index, key) in scene.row_keys.iter().copied().enumerate() {
            let key = key?;
            let node = get(key)?;
            let frame = scene.frames.get(&node.id)?;
            if !eligible(node) || frame.row as usize != index || frame.subtree[0] == 0 {
                return None;
            }
            spans.insert(key, frame.subtree);
            preorder[usize::from(frame.subtree[0]) - 1] = index;
            if node.mesh.is_some() {
                let placed = scene.objects().get(next)?;
                if placed.scene_row() != Some(index as u32) {
                    return None;
                }
                imported += usize::from(matches!(placed.mesh, Mesh3D::Imported(_)));
                object[index] = Some(next);
                next += 1;
            }
        }
        if next != scene.objects().len() {
            return None;
        }
        Some(Self {
            scene: scene.clone(),
            spans,
            preorder,
            object,
            pending: HashSet::new(),
            imported,
        })
    }

    fn available(&self) -> bool {
        let ModelGeometry::Prepared(geometry) = &self.scene.geometry else {
            return false;
        };
        Arc::strong_count(&self.scene) == 1
            && Arc::strong_count(geometry) == 1
            && Arc::strong_count(&geometry.objects) == 1
    }

    fn apply(
        &mut self,
        previous: u64,
        project: impl Fn(usize, RowKey) -> Option<SceneNode>,
    ) -> Option<()> {
        let mut ranges = self
            .pending
            .drain()
            .map(|k| self.spans.get(&k).copied())
            .collect::<Option<Vec<_>>>()?;
        ranges.sort_unstable();
        let scene = Arc::get_mut(&mut self.scene)?;
        let ModelGeometry::Prepared(geometry) = &mut scene.geometry else {
            return None;
        };
        let geometry = Arc::get_mut(geometry)?;
        // A Weak held by the GPU resource cache must expire before it can
        // match a new transform stream. Strong readers were excluded above.
        let objects = Arc::make_mut(&mut geometry.objects);
        let mut meshes = SceneMeshCache::default();
        let mut scratch = Vec::with_capacity(1);
        let mut end = 0;
        let mut changed = Vec::new();
        let mut visited = 0;
        for [first, last] in ranges {
            if first <= end {
                continue;
            }
            end = last;
            for &index in &self.preorder[usize::from(first) - 1..usize::from(last)] {
                let mut node = project(index, scene.row_keys[index]?)?;
                node.row = index as u32;
                if !eligible(&node) {
                    return None;
                }
                let world = if node.parent.is_empty() {
                    WorldPose::root(&node, false, BranchAppearance::default())
                } else {
                    let parent = scene.frames.get(&node.parent)?;
                    WorldPose {
                        transform: parent.transform(),
                        rotation: None,
                        visible: parent.visible,
                        opacity: parent.opacity,
                        aimed: false,
                    }
                    .child(&node, false)?
                };
                let frame = scene.frames.get_mut(&node.id)?;
                if frame.row != node.row
                    || node.parent != frame.rotation_parent
                    || self.object[index].is_some() != node.mesh.is_some()
                {
                    return None;
                }
                if let Some(source) = &mut scene.placement_source {
                    Arc::get_mut(&mut source.nodes)?[index] = node.clone();
                }
                frame.origin = world.transform.origin;
                frame.linear = world.transform.linear;
                frame.inverse = world.transform.inverse;
                frame.rotation = node.rotation;
                frame.pivot = node.pivot;
                frame.quaternion_rotation = node.quaternion_rotation;
                frame.opacity = world.opacity;
                frame.geometry_status = node.geometry_status;
                frame.inspection = node.inspection.clone();
                frame.reflection_clip_bias = node.reflection_clip_bias;
                visited += 1;
                if let Some(row) = self.object[index] {
                    node.lighting_index = frame.subtree[0];
                    node.opacity = world.opacity.level();
                    node.append_scene(
                        (world, Some(MeshMount::at(world.transform))),
                        Some(&mut scratch),
                        None,
                        None,
                        None,
                        (&mut meshes, None),
                    );
                    let fresh = scratch.pop()?;
                    let old = &objects[row];
                    if !scratch.is_empty()
                        || old.layers != fresh.layers
                        || old.mesh.raster_size() != fresh.mesh.raster_size()
                        || old.mesh.has_material_probe() != fresh.mesh.has_material_probe()
                        || old.mesh.model_blend().is_some() != fresh.mesh.model_blend().is_some()
                        || old.has_instancing_lod_range() != fresh.has_instancing_lod_range()
                    {
                        return None;
                    }
                    changed.push(row as u32);
                    self.imported -= usize::from(matches!(old.mesh, Mesh3D::Imported(_)));
                    self.imported += usize::from(matches!(fresh.mesh, Mesh3D::Imported(_)));
                    objects[row] = fresh;
                }
            }
        }
        crate::update_profile::model_work(visited, visited);
        scene.collision_geometry.take();
        scene.scene_particle_surfaces = Default::default();
        let summary = GeometrySummary {
            model_blends: std::mem::take(&mut geometry.model_blends),
            material_probe_rows: std::mem::take(&mut geometry.material_probe_rows),
            shared_layers: geometry.shared_layers,
            raster_size: geometry.raster_size,
            distance_lods: std::mem::take(&mut geometry.distance_lods),
            has_section_caps: geometry.has_section_caps,
            lod_fade: geometry.lod_fade,
        };
        changed.sort_unstable();
        let mut refitted = 0;
        let index = geometry.visibility.take().flatten().and_then(|mut index| {
            refitted = index.refit(&geometry.objects, &changed)?;
            Some(index)
        });
        let next = SceneGeometry::from_summary(
            std::mem::take(&mut geometry.objects),
            0,
            None,
            summary,
            None,
        );
        if let Some(index) = index {
            let _ = next.visibility.set(Some(index));
        }
        let _ = next.stream.set(Stream {
            revision: revision(),
            previous: Some(previous),
            changed: changed.into(),
            refitted,
            imported: self.imported,
        });
        scene.geometry = ModelGeometry::Prepared(next);
        Some(())
    }
}

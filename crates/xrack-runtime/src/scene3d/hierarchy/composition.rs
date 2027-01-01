//! Compose resolved scene roots without reprojecting their authored rows.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, OnceLock, Weak},
};

use super::{
    ExternalLodCameras, LodGroup, LodSceneNodes, MAX_NODES, MAX_SCENE_LIGHTS, ModelGeometry,
    NodeFrame, SceneCamera, SceneGeometry, SceneInspectionNode, SceneLodFade, SceneMeshCache,
    SceneModel, SceneObject, ScenePlacement, SelectedCamera,
};
use crate::PhysicsWorld3D;
use crate::{MountedItemId, Value};

#[derive(Debug)]
struct ScenePart {
    model: Arc<SceneModel>,
    row_offset: u32,
    scope_offset: u16,
    inspection_parent: Option<u32>,
    relocation: OnceLock<Mutex<AttachmentRelocation>>,
    lod_cameras: OnceLock<Option<Arc<ExternalLodCameras>>>,
}

impl ScenePart {
    fn objects<'a>(
        &'a self,
        geometry: &'a SceneGeometry,
    ) -> impl Iterator<Item = SceneObject> + 'a {
        geometry.iter().map(|source| {
            let mut object = source.clone();
            object.relocate(self.row_offset, self.scope_offset);
            object
        })
    }
}

#[derive(Debug, Default)]
struct AttachmentRelocation {
    last: Option<(ScenePlacement, Arc<SceneModel>)>,
    meshes: SceneMeshCache,
}

#[derive(Debug)]
struct ViewGeometry {
    inputs: Box<[(Weak<SceneGeometry>, Option<u8>)]>,
    combined: Arc<SceneGeometry>,
}

struct PartGeometry {
    geometry: Arc<SceneGeometry>,
    inherited: Option<u8>,
}

impl PartGeometry {
    fn coverage(&self, rank: u16) -> Option<u8> {
        self.inherited.and_then(|parent| {
            self.geometry.node_coverage(rank).map(
                |coverage| {
                    if parent == 0 { coverage } else { parent }
                },
            )
        })
    }

    fn len(&self) -> usize {
        if self.inherited.is_some() {
            self.geometry.len()
        } else {
            0
        }
    }
}

/// Separate namespaces for each authored root, with one row and scope space
/// for the renderer and spatial queries.
#[derive(Debug)]
pub(super) struct SceneComposition {
    parts: Box<[ScenePart]>,
    primary: OnceLock<Arc<SceneGeometry>>,
    projected: OnceLock<Option<Arc<super::TableProjection>>>,
    lod_group_count: usize,
    has_lods: bool,
    pub(super) has_subtree_lods: bool,
    preload_count: OnceLock<usize>,
    pub(super) has_colliders: bool,
    pub(super) has_loaded_physics: bool,
    pub(super) has_spatial_particles: bool,
    pub(super) has_spatial_lights: bool,
    pub(super) has_spatial_reflections: bool,
    pub(super) has_spatial_fog: bool,
    pub(super) has_decals: bool,
    pub(super) has_spatial_sections: bool,
    pub(super) has_parent_section: bool,
    section_ranks: OnceLock<Box<[[u16; 2]]>>,
    pub(super) has_spatial_live_reflections: bool,
    views: Mutex<VecDeque<ViewGeometry>>,
    physics: Mutex<Option<Arc<SceneModel>>>,
}

impl PartialEq for SceneComposition {
    fn eq(&self, other: &Self) -> bool {
        self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(left, right)| {
                left.inspection_parent == right.inspection_parent
                    && (Arc::ptr_eq(&left.model, &right.model) || left.model == right.model)
            })
    }
}

impl SceneComposition {
    fn part_geometries<'a>(
        &'a self,
        choose: impl Fn(&'a ScenePart, bool) -> Arc<SceneGeometry>,
    ) -> Vec<PartGeometry> {
        let mut selections: Vec<PartGeometry> = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            let inherited = match part.inspection_parent {
                Some(row) => self
                    .parts
                    .iter()
                    .zip(&selections)
                    .rev()
                    .find(|(parent, _)| parent.row_offset <= row)
                    .and_then(|(parent, selected)| {
                        let (_, frame, offset) =
                            parent.model.frame_at_row(row - parent.row_offset)?;
                        selected.coverage(frame.subtree[0] + offset)
                    }),
                None => Some(0),
            };
            let geometry = if inherited.is_some() {
                choose(part, inherited == Some(0))
            } else {
                part.model.primary_geometry().clone()
            };
            selections.push(PartGeometry {
                geometry,
                inherited,
            });
        }
        selections
    }

    // Insert each mounted part after its owning node. The resulting ranges
    // are contiguous even though the geometry streams remain in part order.
    pub(super) fn section_ranks(&self, scope_span: u16) -> &[[u16; 2]] {
        self.section_ranks.get_or_init(|| {
            let length = usize::from(scope_span) + 1;
            let mut ordered = vec![[0, 0]; length];
            let mut attachments: BTreeMap<u16, Vec<(u16, u16)>> = BTreeMap::new();
            for part in &self.parts {
                if part.model.scope_span == 0 {
                    continue;
                }
                let start = part.scope_offset + 1;
                let end = part.scope_offset + part.model.scope_span;
                let rank = part
                    .inspection_parent
                    .and_then(|row| self.frame_at_row(row))
                    .map(|(_, frame, offset)| frame.subtree[0] + offset)
                    .filter(|rank| *rank < start)
                    .map_or(0, |rank| ordered[usize::from(rank)][0]);
                attachments.entry(rank).or_default().push((start, end));
                for rank in 1..=part.model.scope_span {
                    ordered[usize::from(part.scope_offset + rank)] = part
                        .model
                        .section_rank_range([rank, rank])
                        .map(|ordered_rank| ordered_rank + part.scope_offset);
                }
            }
            let mut ranges = vec![[0, 0]; length];
            let mut stack = Vec::new();
            if let Some(roots) = attachments.remove(&0) {
                stack.extend(roots.into_iter().rev());
            }
            let mut rank = 0;
            while let Some((first, last)) = stack.pop() {
                if last == 0 {
                    ranges[usize::from(first)][1] = rank;
                    continue;
                }
                rank += 1;
                ranges[usize::from(first)][0] = rank;
                if first < last {
                    stack.push((first + 1, last));
                }
                stack.push((first, 0));
                if let Some(children) = attachments.remove(&first) {
                    stack.extend(children.into_iter().rev());
                }
            }
            ordered
                .into_iter()
                .map(|[first, last]| [ranges[usize::from(first)][0], ranges[usize::from(last)][1]])
                .collect()
        })
    }

    fn combined_geometry(
        &self,
        geometries: &[PartGeometry],
        lod_objects: usize,
    ) -> Arc<SceneGeometry> {
        let lod_nodes = geometries
            .iter()
            .any(|part| part.inherited != Some(0) || part.geometry.lod_nodes.is_some())
            .then(|| {
                let mut coverage = vec![Some(0)];
                for (part, selected) in self.parts.iter().zip(geometries) {
                    coverage
                        .extend((1..=part.model.scope_span).map(|rank| selected.coverage(rank)));
                }
                LodSceneNodes::new(coverage)
            });
        let ranks = self.has_parent_section.then(|| {
            let scope_span = self
                .parts
                .last()
                .map_or(0, |part| part.scope_offset + part.model.scope_span);
            self.section_ranks(scope_span)
        });
        // Camera + fleet is a common composition. Allocate the exact final
        // slice once instead of growing an iterator's Vec and then copying
        // every SceneObject into Arc storage. Keep the original stream if
        // no row or lighting index needs relocation.
        if ranks.is_none() && lod_nodes.is_none() {
            let mut visible = self
                .parts
                .iter()
                .zip(geometries)
                .filter(|(_, selected)| !selected.geometry.is_empty());
            if let Some((part, selected)) = visible.next()
                && visible.next().is_none()
                && selected.geometry.len() <= MAX_NODES
            {
                let original = selected.geometry.objects();
                let objects = if part.row_offset == 0 && part.scope_offset == 0 {
                    original.clone()
                } else {
                    let mut copy: Arc<[SceneObject]> = Arc::from(original.as_ref());
                    for object in Arc::make_mut(&mut copy) {
                        object.relocate(part.row_offset, part.scope_offset);
                    }
                    copy
                };
                return SceneGeometry::with_lod_nodes(objects, lod_objects, None);
            }
        }
        let objects = self
            .parts
            .iter()
            .zip(geometries)
            .flat_map(|(part, selected)| {
                selected.inherited.into_iter().flat_map(move |coverage| {
                    part.objects(&selected.geometry).map(move |mut object| {
                        if let Some(ranks) = ranks {
                            object.section_rank = ranks[usize::from(object.lighting_index)][0];
                        }
                        if coverage != 0 {
                            object.lod_coverage = coverage;
                        }
                        object
                    })
                })
            })
            .take(MAX_NODES)
            .collect();
        SceneGeometry::with_lod_nodes(objects, lod_objects, lod_nodes)
    }

    pub(super) fn is_expanded(&self) -> bool {
        self.primary.get().is_some()
    }

    pub(super) fn uses_primary_tables(&self, camera: &SceneCamera, fade: SceneLodFade) -> bool {
        !self.has_lods
            || self
                .parts
                .iter()
                .all(|part| part.model.uses_primary_tables(camera, fade))
    }
    pub(super) fn projection(&self) -> Option<&Arc<super::TableProjection>> {
        self.projected
            .get_or_init(|| {
                if (self.has_lods
                    && self.parts.iter().any(|p| {
                        p.model.has_subtree_lods()
                            || (!p.model.lod_groups.is_empty()
                                && !matches!(p.model.geometry, ModelGeometry::Tables(_)))
                            || p.model.composition().is_some_and(|c| c.has_lods)
                    }))
                    || self.has_parent_section
                    || self.parts.len() > 64
                    || self.parts.iter().any(|p| p.inspection_parent.is_some())
                    || !self
                        .parts
                        .iter()
                        .any(|p| matches!(p.model.geometry, ModelGeometry::Tables(_)))
                {
                    return None;
                }
                self.dense_tables()?.projection()
            })
            .as_ref()
    }

    fn dense_tables(&self) -> Option<super::table_stream::Expansion<'_>> {
        let mut output = super::table_stream::Expansion::default();
        for part in &self.parts {
            match &part.model.geometry {
                ModelGeometry::Tables(t) => output.extend(t, part.row_offset, part.scope_offset)?,
                _ => output.ordinary(
                    part.model.primary_geometry().objects(),
                    part.row_offset,
                    part.scope_offset,
                )?,
            }
        }
        Some(output)
    }

    pub(super) fn primary_geometry(&self) -> &Arc<SceneGeometry> {
        self.primary.get_or_init(|| {
            if !self.has_lods
                && !self.has_parent_section
                && self.parts.iter().all(|p| p.inspection_parent.is_none())
                && self
                    .parts
                    .iter()
                    .any(|p| matches!(p.model.geometry, ModelGeometry::Tables(_)))
            {
                let capacity = self
                    .parts
                    .iter()
                    .map(|p| match &p.model.geometry {
                        ModelGeometry::Tables(t) => t.capacity(),
                        _ => p.model.primary_geometry().len(),
                    })
                    .sum::<usize>();
                if capacity <= MAX_NODES {
                    if let Some(geometry) = self.dense_tables().and_then(|output| output.finish()) {
                        return geometry;
                    }
                    let mut objects = Vec::with_capacity(capacity);
                    for part in &self.parts {
                        match &part.model.geometry {
                            ModelGeometry::Tables(t) => {
                                t.append_to(&mut objects, part.row_offset, part.scope_offset)
                            }
                            _ => objects.extend(part.objects(part.model.primary_geometry())),
                        }
                    }
                    return SceneGeometry::new(objects, 0);
                }
            }
            let geometries = self.part_geometries(|part, _| part.model.primary_geometry().clone());
            self.combined_geometry(&geometries, 0)
        })
    }

    pub(super) fn capture_subtrees(&self, name: &str, offset: u16, ranges: &mut Vec<[u16; 2]>) {
        for part in &self.parts {
            part.model
                .capture_subtrees(name, offset + part.scope_offset, ranges);
        }
    }

    pub(super) fn include_attached_subtrees(&self, offset: u16, ranges: &mut Vec<[u16; 2]>) {
        for part in &self.parts {
            let start = offset + part.scope_offset;
            if part.model.scope_span != 0
                && let Some(parent) = part.inspection_parent
                && let Some((_, frame, parent_offset)) = self.frame_at_row(parent)
            {
                let rank = frame.subtree[0] + parent_offset + offset;
                if ranges
                    .iter()
                    .any(|[first, last]| (*first..=*last).contains(&rank))
                {
                    ranges.push([start + 1, start + part.model.scope_span]);
                }
            }
            part.model.include_attached_subtrees(start, ranges);
        }
    }

    pub(super) fn place_loaded_parts(
        &self,
        (part_path, namespace, authored_key): (&str, &Arc<str>, Option<&Arc<str>>),
        placement: ScenePlacement,
        cache: &mut super::SceneMeshCache,
        mut owners: Option<&mut BTreeMap<super::LoadedPhysicsKey, MountedItemId>>,
    ) -> Option<Arc<SceneModel>> {
        self.place_parts(|index, model| {
            model.place_loaded_scene(
                (&format!("{part_path}/{index}"), namespace, authored_key),
                placement,
                cache,
                owners.as_deref_mut(),
            )
        })
    }

    pub(super) fn place_fragments(
        &self,
        namespace: &Arc<str>,
        authored: bool,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<SceneModel>> {
        self.place_parts(|_, model| model.place_fragment_in(namespace, authored, placement, cache))
    }

    pub(super) fn has_authored_placement(&self) -> bool {
        self.parts
            .iter()
            .all(|part| part.model.has_authored_placement())
    }

    pub(super) fn relocate_attachments(
        &self,
        placement: ScenePlacement,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<SceneModel>> {
        self.place_parts(|_, model| model.relocate_attachment(placement, cache))
    }

    pub(super) fn has_unplaced_motion(&self) -> bool {
        self.parts
            .iter()
            .any(|part| part.model.has_unplaced_motion())
    }

    pub(super) fn has_mounted_motion(&self) -> bool {
        self.parts
            .iter()
            .any(|part| part.model.has_mounted_motion())
    }

    pub(super) fn collect_mounted_motion<'a>(
        &'a self,
        targets: &mut BTreeMap<String, &'a [super::MotionProperty]>,
    ) {
        for part in &self.parts {
            part.model.collect_mounted_motion(targets);
        }
    }

    pub(super) fn sample_mounted_motion(
        &self,
        sample: &impl Fn(&str, &str) -> Option<Value>,
        cache: &mut SceneMeshCache,
    ) -> Option<Arc<SceneModel>> {
        let mut parts: Vec<(Arc<SceneModel>, Option<u32>)> = Vec::with_capacity(self.parts.len());
        let mut changed = false;
        for part in &self.parts {
            let mut posed = part.model.project_mounted_motion(sample, cache);
            if let Some(parent) = part.inspection_parent
                && let index = self
                    .parts
                    .partition_point(|part| part.row_offset <= parent)
                    .saturating_sub(1)
                && let Some((after, _)) = parts.get(index)
                && let before = &self.parts[index]
                && !Arc::ptr_eq(&before.model, after)
                && let row = parent - before.row_offset
                && let Some(old) = before.model.frame_at_row(row)
                && let Some(new) = after.frame_at_row(row)
                && let Some(delta) = ScenePlacement::between(old, new)
            {
                if let Some(relocated) = posed
                    .as_ref()
                    .unwrap_or(&part.model)
                    .relocate_attachment(delta, cache)
                {
                    posed = Some(relocated);
                }
            }
            changed |= posed.is_some();
            parts.push((
                posed.unwrap_or_else(|| part.model.clone()),
                part.inspection_parent,
            ));
        }
        changed.then(|| SceneModel::from_parts_with_parents(parts))
    }

    fn place_parts(
        &self,
        mut place: impl FnMut(usize, &Arc<SceneModel>) -> Option<Arc<SceneModel>>,
    ) -> Option<Arc<SceneModel>> {
        let parts = self
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| Some((place(index, &part.model)?, part.inspection_parent)))
            .collect::<Option<Vec<_>>>()?;
        Some(SceneModel::from_parts_with_parents(parts))
    }

    pub(super) fn visit_particle_systems(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &super::SpatialParticleSystem),
    ) {
        for part in &self.parts {
            part.model
                .visit_particle_systems(offset + part.scope_offset, visit);
        }
    }

    pub(super) fn visit_spatial_lights(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[super::SpatialLight]),
    ) {
        for part in &self.parts {
            part.model
                .visit_spatial_lights(offset + part.scope_offset, visit);
        }
    }

    pub(super) fn visit_spatial_reflections(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[super::ReflectionProbe]),
    ) {
        for part in &self.parts {
            part.model
                .visit_spatial_reflections(offset + part.scope_offset, visit);
        }
    }

    pub(super) fn visit_spatial_sections(
        &self,
        row: u32,
        scope: u16,
        visit: &mut impl FnMut(&SceneModel, u32, u16, &[super::super::section::SpatialSectionPlane]),
    ) {
        for part in &self.parts {
            part.model.visit_spatial_sections(
                row + part.row_offset,
                scope + part.scope_offset,
                visit,
            );
        }
    }

    pub(super) fn collect_decals(
        &self,
        row_offset: u32,
        rank_offset: u16,
        layers: u64,
        jobs: &mut Vec<crate::scene3d::decal::DecalJob>,
    ) {
        for part in self.parts.iter().filter(|part| part.model.has_decals()) {
            part.model.collect_decals(
                row_offset + part.row_offset,
                rank_offset + part.scope_offset,
                layers,
                jobs,
            );
        }
    }

    pub(super) fn visit_spatial_fog(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[super::FogVolume3D]),
    ) {
        for part in &self.parts {
            part.model
                .visit_spatial_fog(offset + part.scope_offset, visit);
        }
    }

    pub(super) fn visit_loaded_physics(&self, visit: &mut impl FnMut(&super::LoadedPhysics)) {
        for part in &self.parts {
            part.model.visit_loaded_physics(visit);
        }
    }

    pub(super) fn node_key(&self, row: u32) -> Option<(crate::RowKey, &Arc<str>)> {
        let index = self
            .parts
            .partition_point(|part| part.row_offset <= row)
            .checked_sub(1)?;
        let part = &self.parts[index];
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
        visibility: Option<(&SceneGeometry, u16)>,
        nodes: &mut Vec<SceneInspectionNode>,
    ) {
        for part in &self.parts {
            let start = nodes.len();
            part.model.append_inspection_nodes(
                offset + part.row_offset,
                visibility.map(|(geometry, offset)| (geometry, offset + part.scope_offset)),
                nodes,
            );
            if let Some(parent) = part.inspection_parent {
                for node in &mut nodes[start..] {
                    if node.parent.is_none() {
                        node.parent = Some(parent + offset);
                    }
                }
            }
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

    pub(super) fn frame_at_named_row(
        &self,
        row: u32,
        name: &str,
    ) -> Option<(&SceneModel, &NodeFrame)> {
        let index = self
            .parts
            .partition_point(|part| part.row_offset <= row)
            .checked_sub(1)?;
        let part = &self.parts[index];
        part.model.frame_at_named_row(row - part.row_offset, name)
    }

    pub(super) fn frame(&self, id: &str) -> Option<(&SceneModel, &NodeFrame, u16)> {
        self.parts.iter().find_map(|part| {
            let (model, frame, offset) = part.model.find_frame(id)?;
            Some((model, frame, offset + part.scope_offset))
        })
    }

    pub(super) fn unique_frame(&self, id: &str) -> Result<Option<super::LocatedFrame<'_>>, ()> {
        let mut result = None;
        for part in &self.parts {
            let frame = match part.model.composition() {
                Some(parts) => parts.unique_frame(id)?,
                None => part.model.find_frame(id),
            };
            if let Some((model, frame, offset)) = frame
                && result
                    .replace((model, frame, offset + part.scope_offset))
                    .is_some()
            {
                return Err(());
            }
        }
        Ok(result)
    }

    pub(super) fn preload_count(&self) -> usize {
        *self.preload_count.get_or_init(|| {
            self.parts
                .iter()
                .map(|part| part.model.preload_count())
                .sum::<usize>()
                .min(MAX_NODES)
        })
    }

    pub(super) fn preload_object(&self, mut index: usize) -> Option<&SceneObject> {
        if index >= self.preload_count() {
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

    pub(super) fn single_collision_source(&self) -> Option<&SceneGeometry> {
        let mut sources = self
            .parts
            .iter()
            .map(|part| part.model.collision_geometry())
            .filter(|geometry| !geometry.is_empty());
        let geometry = sources.next()?;
        sources.next().is_none().then_some(geometry)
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
        let hard = |part| geometry_for(part, SceneLodFade::default(), false);
        let mut geometries = self.part_geometries(|part, may_fade| {
            if may_fade {
                geometry_for(part, fade, allow_subtree_fade)
            } else {
                hard(part)
            }
        });
        // A fade needs both variants. Use hard choices when concatenation
        // would cut through a coarse/fine pair at the instance limit.
        if geometries.iter().any(|part| {
            part.inherited.is_some_and(|coverage| coverage != 0) || part.geometry.lod_fade
        }) && geometries.iter().map(PartGeometry::len).sum::<usize>() > MAX_NODES
        {
            geometries = self.part_geometries(|part, _| hard(part));
        }
        if self
            .parts
            .iter()
            .zip(&geometries)
            .all(|(part, selected)| Arc::ptr_eq(part.model.primary_geometry(), &selected.geometry))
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
                .all(|((before, inherited), after)| {
                    before.as_ptr() == Arc::as_ptr(&after.geometry) && *inherited == after.inherited
                })
        });
        let entry = cached
            .and_then(|index| views.remove(index))
            .unwrap_or_else(|| {
                let count = geometries
                    .iter()
                    .filter(|part| part.inherited.is_some())
                    .map(|part| part.geometry.lod_objects)
                    .sum();
                ViewGeometry {
                    inputs: geometries
                        .iter()
                        .map(|part| (Arc::downgrade(&part.geometry), part.inherited))
                        .collect(),
                    combined: self.combined_geometry(&geometries, count),
                }
            });
        let combined = entry.combined.clone();
        views.truncate(3);
        views.push_front(entry);
        combined
    }

    fn relocate_part(
        &self,
        part: &ScenePart,
        parent: u32,
        resolved: &[Arc<SceneModel>],
    ) -> Option<Arc<SceneModel>> {
        let (parent_part, original) = self
            .parts
            .iter()
            .zip(resolved)
            .rev()
            .find(|(candidate, _)| candidate.row_offset <= parent)?;
        if Arc::ptr_eq(&parent_part.model, original) {
            return None;
        }
        let local = parent - parent_part.row_offset;
        let before = parent_part.model.frame_at_row(local)?;
        let after = original.frame_at_row(local)?;
        let delta = ScenePlacement::between(before, after)?;
        let mut cache = part
            .relocation
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((before, scene)) = &cache.last
            && *before == delta
        {
            return Some(scene.clone());
        }
        let scene = part.model.relocate_attachment(delta, &mut cache.meshes)?;
        cache.last = Some((delta, scene.clone()));
        Some(scene)
    }

    pub(super) fn with_physics(&self, world: &PhysicsWorld3D) -> Option<Arc<SceneModel>> {
        let mut changed = false;
        let mut parts = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            let positioned = part
                .inspection_parent
                .and_then(|parent| self.relocate_part(part, parent, &parts))
                .unwrap_or_else(|| part.model.clone());
            let next = positioned.with_physics(world).unwrap_or(positioned);
            changed |= !Arc::ptr_eq(&part.model, &next);
            parts.push(next);
        }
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
        let result = SceneModel::from_parts_with_parents(
            parts
                .into_iter()
                .zip(self.parts.iter().map(|part| part.inspection_parent)),
        );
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
        Self::from_parts_with_parents(models.into_iter().map(|model| (model, None)))
    }

    pub(super) fn from_parts_with_parents(
        models: impl IntoIterator<Item = (Arc<Self>, Option<u32>)>,
    ) -> Arc<Self> {
        let mut parts = Vec::new();
        let mut source_rows = 0u32;
        let mut scope_span = 0u16;
        for (model, inspection_parent) in models {
            if model.source_rows == 0 && model.model_bounds_targets().is_empty() {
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
                inspection_parent,
                relocation: OnceLock::new(),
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
        let has_loaded_physics = parts.iter().any(|part| part.model.has_loaded_physics());
        let has_spatial_particles = parts.iter().any(|part| part.model.has_spatial_particles());
        let has_spatial_lights = parts.iter().any(|part| part.model.has_spatial_lights());
        let has_spatial_reflections = parts
            .iter()
            .any(|part| part.model.has_spatial_reflections());
        let has_spatial_live_reflections = parts
            .iter()
            .any(|part| part.model.has_spatial_live_reflections());
        let has_spatial_sections = parts.iter().any(|part| part.model.has_spatial_sections());
        let has_parent_section = parts.iter().any(|part| part.model.has_parent_section());
        let has_spatial_fog = parts.iter().any(|part| part.model.has_spatial_fog());
        let has_decals = parts.iter().any(|part| part.model.has_decals());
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
        let spatial_panels = parts
            .iter()
            .flat_map(|part| {
                part.model
                    .mounted_spatial_panels()
                    .iter()
                    .map(|&(row, item)| (part.row_offset + row, item))
            })
            .collect();
        let model_bounds_targets: BTreeMap<_, _> = parts
            .iter()
            .flat_map(|part| part.model.model_bounds_targets().iter().copied())
            .collect();
        Arc::new(Self {
            geometry: ModelGeometry::Composed(Box::new(SceneComposition {
                parts: parts.into_boxed_slice(),
                primary: OnceLock::new(),
                lod_group_count,
                has_lods,
                has_subtree_lods,
                projected: OnceLock::new(),
                preload_count: OnceLock::new(),
                has_colliders,
                has_loaded_physics,
                has_spatial_particles,
                has_spatial_lights,
                has_spatial_reflections,
                has_spatial_fog,
                has_decals,
                has_spatial_sections,
                has_parent_section,
                section_ranks: OnceLock::new(),
                has_spatial_live_reflections,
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
            spatial_panels,
            model_bounds_targets: (!model_bounds_targets.is_empty())
                .then(|| model_bounds_targets.into_iter().collect()),
            lod_groups: Vec::new(),
            subtree_lods: None,
            lod_selection: super::SceneLodSelection::Primary,
            physics: None,
            loaded_physics: None,
            spatial_particles: None,
            spatial_lights: None,
            spatial_reflections: None,
            spatial_fog: None,
            decals: None,
            spatial_sections: None,
            source_rows,
            row_keys: Default::default(),
            node_namespace: Default::default(),
            fragment: None,
            placement_source: None,
            scope_span,
        })
    }

    pub(crate) fn combine(shared: &Arc<Self>, local: &Arc<Self>) -> Arc<Self> {
        if shared.source_rows == 0 && shared.model_bounds_targets().is_empty() {
            return local.clone();
        }
        if local.source_rows == 0 && local.model_bounds_targets().is_empty() {
            return shared.clone();
        }
        let mut roots = Vec::new();
        for model in [shared, local] {
            if let Some(composition) = model.composition()
                && composition
                    .parts
                    .iter()
                    .all(|part| part.inspection_parent.is_none())
            {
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
    fn active_attachments_are_kept_beyond_the_idle_projection_budget() {
        use crate::scene3d::hierarchy::SceneAttachmentCache;
        let scene = |id: &str, mesh| {
            let node = SceneNodeDefinition {
                id: id.into(),
                mesh,
                visible: true,
                scale: [1.0; 3],
                ..Default::default()
            }
            .prepare(|_| None, true)
            .expect("prepared spatial node");
            crate::scene3d::hierarchy::prepare_spatial_nodes(vec![node], None)
        };
        let base = scene("anchor", "");
        let child = scene("payload", "primitive:box");
        let mut attachments = SceneAttachmentCache::default();
        let mounted: Vec<_> = (0..8)
            .map(|key| attachments.attach(&base, "anchor", &child, &key.to_string(), true))
            .collect();
        for (key, previous) in mounted.iter().enumerate() {
            let current = attachments.attach(&base, "anchor", &child, &key.to_string(), true);
            assert!(Arc::ptr_eq(previous, &current));
        }
    }

    #[test]
    fn projection_reuses_only_immutable_local_rows_and_preserves_cpu_queries() {
        let data = || {
            crate::InstanceTable3D::from_rows((0..129).map(|n| {
                [
                    [1., 0., 0., n as f32],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [1.; 4],
                    [0.; 4],
                ]
            }))
            .unwrap()
        };
        let table = data();
        let build = |table, x, first| {
            let node = SceneNodeDefinition {
                id: "fleet".into(),
                mesh: "primitive:sphere",
                instance_table: table,
                instance_count_override: 128,
                instance_start_index: first,
                position: [x, 0., 0.],
                scale: [1.; 3],
                visible: true,
                opacity: 1.,
                layers: crate::scene3d::MAIN_LAYER,
                ..Default::default()
            }
            .prepare(|_| None, true)
            .unwrap();
            super::super::prepare_spatial_nodes(vec![node], None)
        };
        let a = build(table.clone(), 0., 0);
        let b = build(table.clone(), 12., 0);
        let before = a.table_projection().unwrap();
        assert!(before.matches_layout(b.table_projection().unwrap()));
        assert!(b.table_projection().unwrap().fits_within(before));
        let shifted = build(table.clone(), 12., 1);
        assert!(!before.matches_layout(shifted.table_projection().unwrap()));
        assert!(!shifted.table_projection().unwrap().fits_within(before));
        assert!(!before.matches_layout(build(data(), 0., 0).table_projection().unwrap()));
        assert_eq!(b.material_input_objects().count(), 1);
        assert!(!b.geometry_materialized());
        assert_eq!(b.objects()[127].transform_rows()[0][3], 139.);
        assert!(b.geometry_materialized());
        assert!(!a.geometry_materialized());
        assert_eq!(a.objects()[127].transform_rows()[0][3], 127.);
    }

    #[test]
    fn composing_large_tables_expands_only_the_final_geometry() {
        let table = crate::InstanceTable3D::from_rows((0..128).map(|n| {
            [
                [1., 0., 0., n as f32],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [1.; 4],
                [n as f32; 4],
            ]
        }))
        .unwrap();
        let model = |id: &str, y| {
            let node = SceneNodeDefinition {
                id: id.into(),
                mesh: "primitive:box",
                instance_table: table.clone(),
                instance_count_override: -1,
                position: [0., y, 0.],
                scale: [1.; 3],
                visible: true,
                opacity: 1.,
                layers: crate::scene3d::MAIN_LAYER,
                ..Default::default()
            }
            .prepare(|_| None, true)
            .unwrap();
            super::super::prepare_spatial_nodes(vec![node], None)
        };
        let a = model("upper", 1.);
        let b = model("lower", -1.);
        let both = SceneModel::combine(&a, &b);
        let geometry = both.objects();
        assert_eq!(geometry.len(), 256);
        assert_eq!(both.material_input_objects().count(), 2);
        let mut reference = Vec::new();
        for part in &both.composition().unwrap().parts {
            let ModelGeometry::Tables(source) = &part.model.geometry else {
                panic!("expected a deferred table");
            };
            assert!(source.expanded.get().is_none());
            source.append_to(&mut reference, part.row_offset, part.scope_offset);
            let start = part.row_offset as usize * 128;
            let eager = part
                .objects(part.model.primary_geometry())
                .collect::<Vec<_>>();
            assert_eq!(&geometry[start..start + 128], eager);
        }
        assert_eq!(geometry.as_ref(), reference);
        assert!(Arc::ptr_eq(geometry, both.objects()));
    }

    #[test]
    fn translated_instance_origins_out_of_range_use_filtered_expansion() {
        let table = crate::InstanceTable3D::from_rows((0..129).map(|row| {
            [
                [1., 0., 0., if row == 7 { 999_999. } else { row as f32 }],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [1.; 4],
                [0.; 4],
            ]
        }))
        .unwrap();
        let node = SceneNodeDefinition {
            id: "edge".into(),
            mesh: "primitive:box",
            instance_table: table,
            instance_count_override: -1,
            position: [8., 0., 0.],
            scale: [1.; 3],
            visible: true,
            opacity: 1.,
            layers: crate::scene3d::MAIN_LAYER,
            ..Default::default()
        }
        .prepare(|_| None, true)
        .unwrap();
        let model = super::super::prepare_spatial_nodes(vec![node], None);
        let ModelGeometry::Tables(t) = &model.geometry else {
            panic!("deferred table expected")
        };
        assert!(super::super::table_stream::Expansion::tables(t).is_none());
        let mut reference = Vec::new();
        t.append_to(&mut reference, 0, 0);
        assert_eq!(reference.len(), 128);
        assert_eq!(model.objects().as_ref(), reference);
        assert_eq!(model.objects()[7].instance_order().unwrap().ordinal, 8);
    }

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
            super::super::prepare_spatial_nodes(vec![node], None)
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

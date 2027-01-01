//! Resolve per-model effects, lights, section planes, and capture exclusions.

use super::*;

impl SceneModel {
    pub(in crate::scene3d) fn collect_decals(
        &self,
        row_offset: u32,
        rank_offset: u16,
        layers: u64,
        jobs: &mut Vec<crate::scene3d::decal::DecalJob>,
    ) {
        use crate::scene3d::decal::{DecalJob, MAX_DECALS};

        if let Some(decals) = &self.decals {
            let rows = row_offset..row_offset + self.source_rows;
            jobs.extend(
                decals
                    .iter()
                    .filter(|decal| decal.layers & layers != 0)
                    .take(MAX_DECALS.saturating_sub(jobs.len()))
                    .map(|decal| {
                        let mut placement = decal.clone();
                        placement.rank += rank_offset;
                        placement.receiver = placement.receiver.map(|row| row + row_offset);
                        DecalJob {
                            placement,
                            rows: rows.clone(),
                        }
                    }),
            );
        } else if let Some(parts) = self.composition()
            && parts.has_decals
        {
            parts.collect_decals(row_offset, rank_offset, layers, jobs);
        }
    }

    pub(in crate::scene3d) fn set_spatial_particles(
        model: &mut Arc<Self>,
        systems: Vec<SpatialParticleSystem>,
    ) {
        if !systems.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_particles = Some(systems.into());
        }
    }

    pub(in crate::scene3d) fn has_spatial_particles(&self) -> bool {
        self.spatial_particles.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_particles)
    }

    pub(in crate::scene3d) fn visit_particle_systems(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &SpatialParticleSystem),
    ) {
        if let Some(systems) = &self.spatial_particles {
            for system in systems.iter() {
                visit(self, offset, system);
            }
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_particles
        {
            parts.visit_particle_systems(offset, visit);
        }
    }

    pub(in crate::scene3d) fn set_spatial_lights(model: &mut Arc<Self>, lights: Vec<SpatialLight>) {
        if !lights.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_lights = Some(lights.into());
        }
    }

    pub(in crate::scene3d) fn has_spatial_lights(&self) -> bool {
        self.spatial_lights.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_lights)
    }

    pub(in crate::scene3d) fn visit_spatial_lights(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[SpatialLight]),
    ) {
        if let Some(lights) = &self.spatial_lights {
            visit(self, offset, lights);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_lights
        {
            parts.visit_spatial_lights(offset, visit);
        }
    }

    pub(in crate::scene3d) fn set_spatial_reflections(
        model: &mut Arc<Self>,
        probes: Vec<ReflectionProbe>,
    ) {
        if !probes.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_reflections = Some(probes.into());
        }
    }

    #[doc(hidden)]
    pub fn has_spatial_reflections(&self) -> bool {
        self.spatial_reflections.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_reflections)
    }

    #[doc(hidden)]
    pub fn has_spatial_live_reflections(&self) -> bool {
        self.spatial_reflections.as_ref().is_some_and(|probes| {
            probes
                .iter()
                .any(|probe| matches!(probe.source, crate::scene3d::ReflectionSource::Scene(_)))
        }) || self
            .composition()
            .is_some_and(|parts| parts.has_spatial_live_reflections)
    }

    pub(in crate::scene3d) fn visit_spatial_reflections(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[ReflectionProbe]),
    ) {
        if let Some(probes) = &self.spatial_reflections {
            visit(self, offset, probes);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_reflections
        {
            parts.visit_spatial_reflections(offset, visit);
        }
    }

    pub(in crate::scene3d) fn set_spatial_sections(
        model: &mut Arc<Self>,
        mut planes: Vec<crate::scene3d::section::SpatialSectionPlane>,
        model_prefix: u16,
    ) {
        if !planes.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            if model_prefix != 0 {
                for plane in &mut planes {
                    if plane.parent_scope
                        && model
                            .frame_at_row(plane.row)
                            .is_some_and(|(_, frame, _)| frame.inspection_parent.is_none())
                    {
                        // The viewport inserts its authored model before declarative
                        // nodes. A root plane owns both parts of that scene.
                        plane.root_prefix = model_prefix;
                    }
                }
            }
            model.spatial_sections = Some(planes.into());
        }
    }

    pub(in crate::scene3d) fn section_rank_span(&self) -> u16 {
        self.scope_span
    }

    pub(in crate::scene3d) fn has_parent_section(&self) -> bool {
        self.spatial_sections
            .as_ref()
            .is_some_and(|planes| planes.iter().any(|plane| plane.parent_scope))
            || self
                .composition()
                .is_some_and(|parts| parts.has_parent_section)
    }

    pub(in crate::scene3d) fn section_rank_range(&self, [first, last]: [u16; 2]) -> [u16; 2] {
        let Some(parts) = self.composition() else {
            return [first, last];
        };
        let ranks = parts.section_ranks(self.scope_span);
        [ranks[usize::from(first)][0], ranks[usize::from(last)][1]]
    }

    pub(in crate::scene3d) fn section_branch(&self, row: u32) -> [u16; 2] {
        self.frame_at_row(row)
            .and_then(|(_, frame, _)| self.frame_at_row(frame.inspection_parent?))
            .map_or([1, self.scope_span], |(_, frame, _)| frame.subtree)
    }

    pub(in crate::scene3d) fn source_rank_for_node(&self, reference: &str) -> Option<u16> {
        let (_, frame, offset) = self.find_frame(reference)?;
        (frame.subtree[0] != 0).then(|| frame.subtree[0] + offset)
    }

    pub(in crate::scene3d) fn section_rank_for_source_rank(&self, rank: u16) -> u16 {
        if rank != 0 && self.has_parent_section() {
            self.section_rank_range([rank, rank])[0]
        } else {
            0
        }
    }

    pub(in crate::scene3d) fn section_rank_for_node(&self, reference: &str) -> u16 {
        if !self.has_parent_section() {
            return 0;
        }
        self.source_rank_for_node(reference)
            .map_or(0, |rank| self.section_rank_for_source_rank(rank))
    }

    pub(in crate::scene3d) fn has_spatial_sections(&self) -> bool {
        self.spatial_sections.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_sections)
    }

    pub(in crate::scene3d) fn visit_spatial_sections(
        &self,
        row: u32,
        scope: u16,
        visit: &mut impl FnMut(&SceneModel, u32, u16, &[crate::scene3d::section::SpatialSectionPlane]),
    ) {
        if let Some(planes) = &self.spatial_sections {
            visit(self, row, scope, planes);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_sections
        {
            parts.visit_spatial_sections(row, scope, visit);
        }
    }

    pub(in crate::scene3d) fn set_spatial_fog(model: &mut Arc<Self>, volumes: Vec<FogVolume3D>) {
        if !volumes.is_empty()
            && let Some(model) = Arc::get_mut(model)
        {
            model.spatial_fog = Some(volumes.into());
        }
    }

    pub(in crate::scene3d) fn has_spatial_fog(&self) -> bool {
        self.spatial_fog.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_spatial_fog)
    }

    pub(in crate::scene3d) fn visit_spatial_fog(
        &self,
        offset: u16,
        visit: &mut impl FnMut(&SceneModel, u16, &[FogVolume3D]),
    ) {
        if let Some(volumes) = &self.spatial_fog {
            visit(self, offset, volumes);
        } else if let Some(parts) = self.composition()
            && parts.has_spatial_fog
        {
            parts.visit_spatial_fog(offset, visit);
        }
    }

    /// Resolve node references and recursive selection once for a capture's draw list.
    #[doc(hidden)]
    pub fn capture_model_filter<'a>(
        &self,
        models: &'a CaptureModels,
    ) -> impl Fn(&SceneObject) -> bool + use<'a> {
        let (includes, excludes, recursive) = models.roots();
        let includes = self.capture_roots(includes, recursive);
        let excludes = self.capture_roots(excludes, recursive);
        move |object| {
            let id = object.id.as_str();
            let name = (!id.is_empty() && !id.starts_with(NODE_REFERENCE_PREFIX)).then_some(id);
            models.includes(name, includes.contains(object), excludes.contains(object))
        }
    }

    fn capture_roots(&self, names: &[String], recursive: bool) -> CaptureRoots {
        let mut roots = CaptureRoots::default();
        // For exact selection, only references need to be resolved here.
        let first = if recursive {
            0
        } else {
            names.partition_point(|name| name.as_str() < NODE_REFERENCE_PREFIX)
        };
        for name in &names[first..] {
            if name.starts_with(NODE_REFERENCE_PREFIX) {
                let Ok(row) = u32::try_from(self.resolve_node(name)) else {
                    continue;
                };
                roots.rows.push(row);
                if recursive
                    && let Some((_, frame, offset)) = self.frame_at_row(row)
                    && frame.subtree[0] != 0
                {
                    roots.subtrees.push(frame.subtree.map(|rank| rank + offset));
                }
            } else if recursive {
                self.capture_subtrees(name, 0, &mut roots.subtrees);
            } else {
                break;
            }
        }
        if recursive {
            self.include_attached_subtrees(0, &mut roots.subtrees);
        }
        roots.normalize();
        roots
    }

    /// Select Item2D planes using the same resolved subtrees and camera LOD
    /// as a viewport or capture draw.
    #[doc(hidden)]
    pub fn spatial_item_filter<'a>(
        &'a self,
        camera: &SceneCamera,
        models: Option<&'a CaptureModels>,
    ) -> impl Fn(&str, &str) -> bool + use<'a> {
        let geometry = self.has_subtree_lods().then(|| self.base_geometry(camera));
        let models = models.filter(|models| !models.is_default()).map(|models| {
            let (include, exclude, recursive) = models.roots();
            (
                models,
                self.capture_roots(include, recursive),
                self.capture_roots(exclude, recursive),
            )
        });
        move |reference, name| {
            if geometry.is_none() && models.is_none() {
                return true;
            }
            let Some((_, frame, offset)) = self.find_frame(reference) else {
                return false;
            };
            let rank = offset + frame.subtree[0];
            frame.visible
                && geometry
                    .as_ref()
                    .is_none_or(|geometry| geometry.node_visible(rank))
                && models.as_ref().is_none_or(|(models, include, exclude)| {
                    let row = self
                        .named_row(reference)
                        .and_then(|row| u32::try_from(row).ok());
                    models.includes(
                        Some(name),
                        include.contains_node(row, rank),
                        exclude.contains_node(row, rank),
                    )
                })
        }
    }

    pub(super) fn capture_subtrees(&self, name: &str, offset: u16, ranges: &mut Vec<[u16; 2]>) {
        if let Some(parts) = self.composition() {
            parts.capture_subtrees(name, offset, ranges);
        } else if let Some(frame) = self.frames.get(name)
            && frame.subtree[0] != 0
        {
            ranges.push(frame.subtree.map(|rank| rank + offset));
        }
    }

    pub(super) fn include_attached_subtrees(&self, offset: u16, ranges: &mut Vec<[u16; 2]>) {
        if let Some(parts) = self.composition() {
            parts.include_attached_subtrees(offset, ranges);
        }
    }

    /// Resolve current poses into a scene snapshot without changing the authored source.
    pub fn resolve_physics(self: &Arc<Self>, world: &PhysicsWorld3D) -> Arc<Self> {
        self.with_physics(world).unwrap_or_else(|| self.clone())
    }
}

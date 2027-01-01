//! Choose table projections, visible geometry, and render LODs for a view.

use super::*;

impl SceneModel {
    pub(super) fn composition(&self) -> Option<&SceneComposition> {
        match &self.geometry {
            ModelGeometry::Prepared(_) | ModelGeometry::Tables(_) => None,
            ModelGeometry::Composed(composition) => Some(composition),
        }
    }

    pub(super) fn source_geometry(&self) -> &Arc<SceneGeometry> {
        match &self.geometry {
            ModelGeometry::Prepared(geometry) => geometry,
            ModelGeometry::Tables(tables) => tables.geometry(),
            ModelGeometry::Composed(composition) => composition.primary_geometry(),
        }
    }

    pub(in crate::scene3d) fn primary_geometry(&self) -> &Arc<SceneGeometry> {
        let source = self.source_geometry();
        self.subtree_lods
            .as_ref()
            .map_or(source, |lod| lod.primary_geometry(source))
    }

    pub(super) fn preload_count(&self) -> usize {
        self.composition().map_or_else(
            || self.source_geometry().len(),
            |parts| parts.preload_count(),
        )
    }

    pub(super) fn preload_object(&self, index: usize) -> Option<&SceneObject> {
        if let Some(composition) = self.composition() {
            composition.preload_object(index)
        } else {
            self.source_geometry().objects().get(index)
        }
    }

    pub(crate) fn query_geometry(&self) -> &SceneGeometry {
        self.primary_geometry()
    }

    pub(in crate::scene3d) fn source_row_count(&self) -> u32 {
        self.source_rows
    }

    pub fn known_primitive_stream(&self) -> bool {
        matches!(&self.geometry,ModelGeometry::Prepared(g) if g.known_primitive_stream())
    }

    #[doc(hidden)]
    pub fn objects(&self) -> &Arc<[SceneObject]> {
        self.primary_geometry().objects()
    }

    #[doc(hidden)]
    pub fn table_projection(&self) -> Option<&Arc<TableProjection>> {
        if self.has_decals()
            || self.has_spatial_sections()
            || self.has_spatial_particles()
            || self.has_subtree_lods()
            || (!self.lod_groups.is_empty() && !matches!(self.geometry, ModelGeometry::Tables(_)))
        {
            return None;
        }
        match &self.geometry {
            ModelGeometry::Prepared(_) => None,
            ModelGeometry::Tables(table) => table
                .projected
                .get_or_init(|| {
                    let mut expansion = table_stream::Expansion::default();
                    expansion.extend(table, 0, 0)?;
                    expansion.projection()
                })
                .as_ref(),
            ModelGeometry::Composed(parts) => parts.projection(),
        }
    }

    #[doc(hidden)]
    pub fn uses_primary_tables(&self, camera: &SceneCamera, fade: SceneLodFade) -> bool {
        if let Some(composition) = self.composition() {
            return composition.uses_primary_tables(camera, fade);
        }
        if self.lod_groups.is_empty() {
            return true;
        }
        if camera.instance_lod_projection().is_none() || fade.pixels != 0.0 {
            return false;
        }
        let view = LodView {
            projected: Some((camera.lod_projection(), 0.)),
            eye: None,
            distance_fade: 0.,
            allow_subtree_fade: false,
            bias: camera.lod_bias,
            subtree_bias: camera.subtree_lod_bias,
        };
        self.lod_groups
            .iter()
            .all(|g| g.instance_radius.is_some() && matches!(g.select(&view), LodChoice::Single(0)))
    }

    #[doc(hidden)]
    pub fn geometry_materialized(&self) -> bool {
        match &self.geometry {
            ModelGeometry::Prepared(_) => true,
            ModelGeometry::Tables(table) => table.expanded.get().is_some(),
            ModelGeometry::Composed(parts) => parts.is_expanded(),
        }
    }

    /// One representative per immutable mesh run, for texture and capture
    /// dependency queries only. Never use this iterator for instance counts.
    #[doc(hidden)]
    pub fn material_input_objects(&self) -> impl Iterator<Item = &SceneObject> {
        let tables = self.table_projection();
        let fallback = tables.is_none().then(|| self.primary_geometry());
        tables
            .into_iter()
            .flat_map(|p| p.inputs())
            .chain(fallback.into_iter().flat_map(|geometry| {
                let count = geometry
                    .material_inputs
                    .as_ref()
                    .map_or(geometry.objects.len(), |rows| rows.len());
                (0..count).map(move |i| {
                    let row = geometry
                        .material_inputs
                        .as_ref()
                        .map_or(i, |rows| rows[i] as usize);
                    &geometry.objects[row]
                })
            }))
    }
    #[doc(hidden)]
    pub fn inspection_object(&self, row: u32) -> Option<&SceneObject> {
        self.objects()
            .iter()
            .find(|object| object.scene_row() == Some(row))
    }

    #[doc(hidden)]
    pub fn inspection_material_slots(&self, row: u32) -> Vec<String> {
        self.objects()
            .iter()
            .filter(|object| object.scene_row() == Some(row))
            .flat_map(|object| object.mesh.material_slots())
            .filter_map(|slot| {
                slot.name
                    .clone()
                    .or_else(|| slot.source_index.map(|index| format!("Slot {index}")))
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(32)
            .collect()
    }

    /// Bounds of the prepared scene pose, before camera-dependent LOD selection.
    pub fn bounds(&self, layer_mask: Option<i64>) -> crate::Bounds3D {
        self.query_bounds(BoundsQuery {
            layers: layer_mask.map_or(crate::scene3d::MAIN_LAYER, |mask| mask as u64),
            roots: None,
        })
    }

    /// Bounds of the current posed geometry in a named branch or stable node reference.
    pub fn subtree_bounds(&self, target: &str, layer_mask: Option<i64>) -> crate::Bounds3D {
        if target.is_empty() {
            return crate::Bounds3D::default();
        }
        self.named_row(target)
            .and_then(|row| u32::try_from(row).ok())
            .map_or_else(crate::Bounds3D::default, |row| {
                self.subtree_bounds_at(row, layer_mask)
            })
    }

    #[doc(hidden)]
    pub fn subtree_bounds_at(&self, row: u32, layer_mask: Option<i64>) -> crate::Bounds3D {
        let Some(roots) = self.subtree_roots_at(row) else {
            return crate::Bounds3D::default();
        };
        self.query_bounds(BoundsQuery {
            layers: layer_mask.map_or(crate::scene3d::MAIN_LAYER, |mask| mask as u64),
            roots: Some(roots),
        })
    }

    pub(in crate::scene3d) fn subtree_roots_at(&self, row: u32) -> Option<CaptureRoots> {
        let (_, frame, offset) = self.frame_at_row(row)?;
        if !frame.visible {
            return None;
        }
        let mut roots = CaptureRoots {
            rows: vec![row],
            subtrees: Vec::new(),
        };
        if frame.subtree[0] != 0 {
            roots.subtrees.push(frame.subtree.map(|rank| rank + offset));
            self.include_attached_subtrees(0, &mut roots.subtrees);
        }
        roots.normalize();
        Some(roots)
    }

    fn query_bounds(&self, query: BoundsQuery) -> crate::Bounds3D {
        if query.layers == 0 {
            return crate::Bounds3D::default();
        }
        let geometry = self.primary_geometry();
        let mut cached = geometry
            .bounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, bounds)) = cached.iter().find(|(key, _)| *key == query) {
            return *bounds;
        }
        let result = crate::Bounds3D::from_spatial(
            geometry
                .objects()
                .iter()
                .filter(|object| {
                    object.layers & query.layers != 0
                        && query
                            .roots
                            .as_ref()
                            .is_none_or(|roots| roots.contains(object))
                })
                .map(SceneObject::world_bounds)
                .filter(|bounds| bounds.is_finite())
                .reduce(Bounds3D::union),
        );
        cached.truncate(3);
        cached.push_front((query, result));
        result
    }

    pub fn imported_lights(&self) -> Option<Arc<[SceneLight]>> {
        self.imported_lights_for(self.primary_geometry(), u64::MAX)
    }

    pub(in crate::scene3d) fn imported_lights_for(
        &self,
        geometry: &SceneGeometry,
        layers: u64,
    ) -> Option<Arc<[SceneLight]>> {
        let lights = self.imported_lights.as_ref()?;
        if let Some(nodes) = &geometry.lod_nodes {
            Some(nodes.imported_lights(lights, layers))
        } else if lights.len() <= MAX_SCENE_LIGHTS
            && lights.iter().all(|light| light.layers & layers != 0)
        {
            Some(lights.clone())
        } else {
            Some(
                lights
                    .iter()
                    .copied()
                    .filter(|light| light.layers & layers != 0)
                    .take(MAX_SCENE_LIGHTS)
                    .collect(),
            )
        }
    }

    #[doc(hidden)]
    pub fn has_subtree_lods(&self) -> bool {
        self.subtree_lods.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_subtree_lods)
    }

    pub fn camera(&self, id: &str, viewport: [f64; 2]) -> Option<SceneCamera> {
        SceneCamera::from_node(&self.named_camera(id)?.entry.pose, viewport)
    }

    pub(in crate::scene3d) fn named_camera(&self, id: &str) -> Option<SelectedCamera<'_>> {
        if let Some(parts) = self.composition() {
            return parts.camera(id);
        }
        let (name, entry) = self.cameras.get_key_value(id)?;
        Some(SelectedCamera {
            entry,
            name: Some(name),
            row: entry.row,
        })
    }

    pub(in crate::scene3d) fn automatic_camera(&self) -> Option<SelectedCamera<'_>> {
        let camera = self.first_camera.as_ref()?;
        Some(SelectedCamera {
            entry: &camera.entry,
            name: camera.name.as_ref(),
            row: camera.entry.row,
        })
    }

    #[doc(hidden)]
    pub fn automatic_camera_source(&self) -> Option<(u32, Option<usize>)> {
        let camera = self.first_camera.as_ref()?;
        Some((camera.entry.row, camera.entry.imported_node))
    }

    #[doc(hidden)]
    pub fn geometry(&self, camera: &SceneCamera) -> Arc<SceneGeometry> {
        self.base_geometry(camera)
            .with_section_caps(camera, CaptureRenderables::All)
    }

    pub(in crate::scene3d) fn base_geometry(&self, camera: &SceneCamera) -> Arc<SceneGeometry> {
        // Spatial queries use a single level even when the render group has a fade.
        self.render_geometry_with_references(camera, SceneLodFade::default(), None, false)
    }

    /// Pick one authored level per ray receiver without changing raster or picking LOD.
    /// No blended coverage or projected decals belong in an acceleration structure.
    #[doc(hidden)]
    pub fn ray_geometry(&self, camera: &SceneCamera, bias: f64) -> Arc<SceneGeometry> {
        let mut view = *camera;
        if bias.is_finite() && bias > 0.0 {
            let factor = bias.clamp(0.125, 16.0);
            view.lod_bias *= factor;
            view.subtree_lod_bias *= factor;
        }
        self.base_geometry(&view)
    }

    /// Choose the camera's draw geometry and the optional LOD coverage.
    #[doc(hidden)]
    pub fn render_geometry(
        &self,
        camera: &SceneCamera,
        fade: impl Into<SceneLodFade>,
    ) -> Arc<SceneGeometry> {
        self.render_geometry_with_references(camera, fade.into(), None, true)
            .with_decals(self, camera)
    }

    pub(super) fn render_geometry_with_references(
        &self,
        camera: &SceneCamera,
        fade: SceneLodFade,
        references: Option<&Arc<ExternalLodCameras>>,
        allow_subtree_fade: bool,
    ) -> Arc<SceneGeometry> {
        if camera.lod_bias == 0.0 && !self.has_subtree_lods() {
            return self.primary_geometry().clone();
        }
        if let Some(composition) = self.composition() {
            return composition.render_geometry(camera, fade, allow_subtree_fade);
        }
        match &self.lod_selection {
            SceneLodSelection::Primary => self.primary_geometry().clone(),
            SceneLodSelection::Fixed(geometry) => geometry
                .get_or_init(|| {
                    let levels: Vec<_> = self
                        .lod_groups
                        .iter()
                        .map(|group| LodChoice::Single(group.fixed_level.unwrap_or(0)))
                        .collect();
                    self.geometry_with_lods(&levels)
                })
                .clone(),
            SceneLodSelection::Adaptive {
                cache,
                uses_projected,
                mesh_uses_distance,
            } => {
                let width = |value: f64, limit| {
                    if value.is_finite() {
                        value.clamp(0.0, limit)
                    } else {
                        0.0
                    }
                };
                let mesh_bias = if self.lod_groups.is_empty() {
                    0.0
                } else {
                    camera.lod_bias
                };
                let mesh_distance = *mesh_uses_distance && mesh_bias != 0.0;
                let branches = self.subtree_lods.as_deref();
                let view_subtree = branches
                    .is_some_and(|lod| lod.uses_view_eye(references.map(Arc::as_ref)))
                    && camera.subtree_lod_bias != 0.0;
                let distance_fade = width(fade.distance, f64::MAX);
                let allow_subtree_fade =
                    allow_subtree_fade && branches.is_some_and(|lod| lod.can_fade(distance_fade));
                let uses_distance_fade = mesh_distance
                    || allow_subtree_fade && branches.is_some_and(SubtreeLods::uses_view_fade);
                self.adaptive_geometry(
                    LodView {
                        projected: (*uses_projected && camera.lod_bias != 0.0)
                            .then(|| (camera.lod_projection(), width(fade.pixels, 4096.0))),
                        eye: (mesh_distance || view_subtree).then(|| camera.eye_position()),
                        distance_fade: if uses_distance_fade {
                            distance_fade
                        } else {
                            0.0
                        },
                        allow_subtree_fade,
                        bias: mesh_bias,
                        subtree_bias: if view_subtree {
                            camera.subtree_lod_bias
                        } else {
                            0.0
                        },
                    },
                    cache,
                    references,
                )
            }
        }
    }

    fn adaptive_geometry(
        &self,
        view: LodView,
        selections: &Mutex<ViewSelections>,
        references: Option<&Arc<ExternalLodCameras>>,
    ) -> Arc<SceneGeometry> {
        let mut selections = selections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(result) = selections.view(&view, references) {
            crate::update_profile::scene_lod_view_reused();
            return result;
        }

        let branches = self.subtree_lods.as_deref();
        crate::update_profile::scene_lod_groups_evaluated(
            self.lod_groups.len() + branches.map_or(0, SubtreeLods::len),
        );
        let key: Vec<_> = self
            .lod_groups
            .iter()
            .map(|group| {
                if view.bias == 0.0 {
                    LodChoice::Single(0)
                } else {
                    group.select(&view)
                }
            })
            .chain(
                branches
                    .into_iter()
                    .flat_map(|lod| lod.choices(&view, references.map(Arc::as_ref))),
            )
            .collect();
        let result = if key.iter().all(|&level| level == LodChoice::Single(0)) {
            self.primary_geometry().clone()
        } else {
            let variants = &mut selections.variants;
            let cached = variants.iter().position(|(old, _)| *old == key);
            let entry = cached
                .and_then(|index| variants.remove(index))
                .unwrap_or_else(|| {
                    let geometry = self.geometry_with_lods(&key);
                    (key, geometry)
                });
            let result = entry.1.clone();
            variants.truncate(3);
            variants.push_front(entry);
            result
        };
        selections.remember_view(view, references, &result);
        result
    }

    fn geometry_with_lods(&self, choices: &[LodChoice]) -> Arc<SceneGeometry> {
        let source = self.source_geometry();
        let (levels, branch_levels) = choices.split_at(self.lod_groups.len());
        let coverage = self
            .subtree_lods
            .as_ref()
            .map(|lod| lod.coverage(branch_levels));
        let branch_coverage = |object: &SceneObject| {
            coverage
                .as_ref()
                .map_or(Some(0), |mask| mask[usize::from(object.lighting_index)])
        };
        // Replace mesh handles in a single copy. Never expand a second table
        // just to copy the same poses into the selected geometry.
        if coverage.is_none()
            && self.lod_groups.iter().zip(levels).all(|(group, choice)| {
                matches!(choice, LodChoice::Single(0))
                    || group.instance_radius.is_some() && matches!(choice, LodChoice::Single(_))
            })
        {
            // Allocate directly in the retained slice rather than making a
            // temporary full-table Vec and moving it to a second allocation.
            let mut storage: Arc<[SceneObject]> = Arc::from(source.objects().as_ref());
            let rows = Arc::make_mut(&mut storage);
            let mut count = 0;
            for (group, choice) in self.lod_groups.iter().zip(levels) {
                if let Some(index) = choice.dominant().checked_sub(1) {
                    let mesh = &group.levels[index].mesh.geometry_meshes()[0];
                    for row in &mut rows[group.range.clone()] {
                        row.mesh = mesh.clone();
                        row.instance_lods = None;
                    }
                    count += 1;
                }
            }
            return SceneGeometry::with_lod_nodes(storage, count, None);
        }
        let mut objects = Vec::with_capacity(source.len());
        let mut lod_objects = branch_levels
            .iter()
            .filter(|&&level| level != LodChoice::Single(0))
            .count();
        let mut cursor = 0;
        let groups = || self.lod_groups.iter().zip(levels.iter().copied());
        let mut spare = 0;
        if levels
            .iter()
            .any(|level| matches!(level, LodChoice::Blend { .. }))
        {
            let primary_count = coverage.as_ref().map_or_else(
                || source.len(),
                |_| {
                    source
                        .iter()
                        .filter(|object| branch_coverage(object).is_some())
                        .count()
                },
            );
            let baseline = groups().fold(primary_count, |count, (group, level)| {
                if branch_coverage(&source[group.range.start]).is_none() {
                    return count;
                }
                count - group.range.len() + self.lod_slice(group, level.dominant()).len()
            });
            spare = MAX_NODES.saturating_sub(baseline);
        }
        let mut append = |slice: &[SceneObject], mesh_coverage| {
            let remaining = MAX_NODES - objects.len();
            if coverage.is_some() {
                objects.extend(
                    slice
                        .iter()
                        .filter_map(|object| {
                            let branch = branch_coverage(object)?;
                            let mut object = object.clone();
                            object.lod_coverage = if branch == 0 { mesh_coverage } else { branch };
                            Some(object)
                        })
                        .take(remaining),
                );
            } else {
                let start = objects.len();
                objects.extend_from_slice(&slice[..slice.len().min(remaining)]);
                if mesh_coverage != 0 {
                    for object in &mut objects[start..] {
                        object.lod_coverage = mesh_coverage;
                    }
                }
            }
        };
        for (group, level) in groups() {
            append(&source[cursor..group.range.start], 0);
            cursor = group.range.end;
            let Some(branch) = branch_coverage(&source[group.range.start]) else {
                continue;
            };
            let dominant = level.dominant();
            if branch == 0
                && let LodChoice::Blend {
                    fine,
                    coarse,
                    coarse_steps,
                } = level
            {
                let fine_objects = self.lod_slice(group, fine);
                let coarse_objects = self.lod_slice(group, coarse);
                let extra = if dominant == fine {
                    coarse_objects.len()
                } else {
                    fine_objects.len()
                };
                if extra <= spare && !std::ptr::eq(fine_objects, coarse_objects) {
                    append(fine_objects, coarse_steps | 128);
                    append(coarse_objects, coarse_steps);
                    spare -= extra;
                    lod_objects += 1;
                    continue;
                }
            }
            if let Some(replacement) = group.replacement(dominant) {
                lod_objects += 1;
                append(replacement, 0);
            } else {
                append(&source[group.range.clone()], 0);
            }
        }
        append(&source[cursor..], 0);
        let nodes = coverage.map(LodSceneNodes::new);
        SceneGeometry::with_lod_nodes(objects.into(), lod_objects, nodes)
    }

    fn lod_slice<'a>(&'a self, group: &'a LodGroup, level: usize) -> &'a [SceneObject] {
        group
            .replacement(level)
            .unwrap_or_else(|| &self.source_geometry()[group.range.clone()])
    }
}

//! Derive capture, section, and visibility geometry from prepared scene objects.

use super::*;

impl LodSceneNodes {
    pub(super) fn new(coverage: impl Into<Box<[Option<u8>]>>) -> Arc<Self> {
        let coverage = coverage.into();
        let excluded = coverage.iter().enumerate().filter_map(|(rank, value)| {
            let included = value.is_some_and(|value| match value {
                0 => true,
                value if value & 128 != 0 => (value & 127) < 32,
                value => value >= 32,
            });
            (!included).then_some(rank)
        });
        let visible = SceneVisibility::excluding(coverage.len(), excluded);
        Arc::new(Self {
            coverage,
            visible,
            imported: Mutex::default(),
        })
    }

    pub(super) fn imported_lights(&self, sources: &[SceneLight], layers: u64) -> Arc<[SceneLight]> {
        let mut cache = self
            .imported
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, lights)) = cache.iter().find(|(mask, _)| *mask == layers) {
            return lights.clone();
        }
        let lights: Arc<[_]> = sources
            .iter()
            .copied()
            .filter(|light| {
                light.layers & layers != 0 && self.visible.contains(u32::from(light.node_rank))
            })
            .take(MAX_SCENE_LIGHTS)
            .collect();
        cache.truncate(3);
        cache.push_front((layers, lights.clone()));
        lights
    }
}

impl CaptureRoots {
    pub(super) fn normalize(&mut self) {
        self.rows.sort_unstable();
        self.subtrees.sort_unstable();
        // A range ending inside an enclosing range inherits its end, so
        // the last range starting before a rank also covers nested selections.
        let mut end = 0;
        for [_, last] in &mut self.subtrees {
            end = end.max(*last);
            *last = end;
        }
    }

    pub(in crate::scene3d) fn contains(&self, object: &SceneObject) -> bool {
        self.contains_node(object.scene_row(), object.lighting_index)
    }

    pub(in crate::scene3d) fn contains_node(&self, row: Option<u32>, rank: u16) -> bool {
        if row.is_some_and(|row| self.rows.binary_search(&row).is_ok()) {
            return true;
        }
        let end = self.subtrees.partition_point(|range| range[0] <= rank);
        self.subtrees[..end]
            .last()
            .is_some_and(|range| rank <= range[1])
    }
}

impl GeometrySummary {
    pub(super) fn empty() -> Self {
        Self {
            shared_layers: u64::MAX,
            ..Default::default()
        }
    }

    pub(super) fn include(&mut self, object: &SceneObject, indices: Range<usize>) {
        self.shared_layers &= object.layers;
        self.raster_size = self.raster_size.max(object.mesh.raster_size());
        self.lod_fade |= object.lod_coverage != 0;
        self.has_section_caps |= object.section_source.is_some();
        if object.has_instancing_lod_range() {
            self.distance_lods.extend(indices.clone());
        }
        if object.mesh.model_blend().is_some() {
            self.model_blends.extend(indices.clone().map(|i| i as u32));
        }
        if object.mesh.has_material_probe() {
            self.material_probe_rows.extend(indices.map(|i| i as u32));
        }
    }
}

impl SceneGeometry {
    pub(super) fn new(objects: Vec<SceneObject>, lod_objects: usize) -> Arc<Self> {
        Self::with_lod_nodes(objects.into(), lod_objects, None)
    }

    pub(super) fn with_lod_nodes(
        objects: Arc<[SceneObject]>,
        lod_objects: usize,
        lod_nodes: Option<Arc<LodSceneNodes>>,
    ) -> Arc<Self> {
        let mut summary = GeometrySummary::empty();
        for (index, object) in objects.iter().enumerate() {
            summary.include(object, index..index + 1);
        }
        Self::from_summary(objects, lod_objects, lod_nodes, summary, None)
    }

    pub(super) fn from_summary(
        objects: Arc<[SceneObject]>,
        lod_objects: usize,
        lod_nodes: Option<Arc<LodSceneNodes>>,
        summary: GeometrySummary,
        material_inputs: Option<Box<[u32]>>,
    ) -> Arc<Self> {
        let GeometrySummary {
            model_blends,
            material_probe_rows,
            shared_layers,
            raster_size,
            distance_lods,
            has_section_caps,
            lod_fade,
        } = summary;
        Arc::new(Self {
            objects,
            material_inputs,
            model_blends,
            material_probe_rows,
            visibility: OnceLock::new(),
            stream: OnceLock::new(),
            bounds: Mutex::default(),
            instance_addresses: OnceLock::new(),
            shared_layers,
            raster_size,
            trigger_layers: OnceLock::new(),
            collision_debug: Mutex::default(),
            distance_lods,
            distance_selections: Mutex::default(),
            visibility_selections: Mutex::default(),
            reflection_casters: OnceLock::new(),
            capture_geometry: Mutex::default(),
            section_caps: Mutex::default(),
            decal_geometry: Mutex::default(),
            has_section_caps,
            lod_nodes,
            lod_objects,
            lod_fade,
        })
    }

    pub(super) fn with_decals(
        self: Arc<Self>,
        model: &SceneModel,
        camera: &SceneCamera,
    ) -> Arc<Self> {
        if !model.has_decals() {
            return self;
        }
        let layers = camera.layer_mask();
        let mut jobs = Vec::new();
        model.collect_decals(0, 0, layers, &mut jobs);
        if jobs.is_empty() {
            return self;
        }
        let mut cache = self
            .decal_geometry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = cache
            .iter()
            .find(|entry| entry.layers == layers && entry.jobs == jobs)
        {
            return entry.geometry.clone().unwrap_or_else(|| self.clone());
        }
        let mut decals = Vec::new();
        for job in &jobs {
            job.append(&self, camera, &mut decals);
        }
        let geometry = (!decals.is_empty()).then(|| {
            let mut objects = Vec::with_capacity(self.objects.len() + decals.len());
            objects.extend(self.objects.iter().cloned());
            objects.extend(decals);
            Self::with_lod_nodes(objects.into(), self.lod_objects, self.lod_nodes.clone())
        });
        cache.truncate(2);
        cache.push_front(DecalGeometry {
            jobs,
            layers,
            geometry: geometry.clone(),
        });
        geometry.unwrap_or_else(|| self.clone())
    }

    #[doc(hidden)]
    pub fn with_section_caps(
        self: Arc<Self>,
        camera: &SceneCamera,
        renderables: CaptureRenderables,
    ) -> Arc<Self> {
        use crate::scene3d::object::section_cap::SectionCap;

        if !renderables.includes(false) || self.has_section_caps {
            return self;
        }
        let Some(section) = SectionCap::for_camera(camera) else {
            return self;
        };
        let mut cache = self
            .section_caps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, geometry)) = cache.iter().find(|(key, _)| *key == section) {
            return geometry.clone().unwrap_or_else(|| self.clone());
        }
        let mut budget = 192_000;
        let caps: Vec<_> = self
            .objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| object.section_cap(section, index, &mut budget))
            .collect();
        let geometry = (!caps.is_empty()).then(|| {
            let mut objects = Vec::with_capacity(self.objects.len() + caps.len());
            objects.extend(self.objects.iter().cloned());
            objects.extend(caps);
            Self::with_lod_nodes(objects.into(), self.lod_objects, self.lod_nodes.clone())
        });
        cache.truncate(1);
        cache.push_front((section, geometry.clone()));
        geometry.unwrap_or_else(|| self.clone())
    }

    #[doc(hidden)]
    pub fn raster_size(&self) -> f32 {
        self.raster_size
    }

    pub(in crate::scene3d) fn node_visible(&self, rank: u16) -> bool {
        rank == 0
            || self
                .lod_nodes
                .as_ref()
                .is_none_or(|nodes| nodes.visible.contains(u32::from(rank)))
    }

    pub(super) fn node_coverage(&self, rank: u16) -> Option<u8> {
        if rank == 0 {
            return Some(0);
        }
        self.lod_nodes.as_ref().map_or(Some(0), |nodes| {
            nodes.coverage.get(usize::from(rank)).copied().flatten()
        })
    }

    #[doc(hidden)]
    pub fn allows_table_reuse(&self) -> bool {
        self.distance_lods.is_empty()
            && self.model_blends.is_empty()
            && self.material_probe_rows.is_empty()
            && !self.lod_fade
            && !self.has_section_caps
    }

    pub fn material_probe_rows(&self) -> &[u32] {
        &self.material_probe_rows
    }

    pub fn model_blends(&self) -> &[u32] {
        &self.model_blends
    }

    #[doc(hidden)]
    pub fn for_capture(
        self: Arc<Self>,
        model: &SceneModel,
        layers: u64,
        filter: CaptureRenderables,
        material: Option<&Arc<CaptureMaterial>>,
        models: &CaptureModels,
    ) -> Arc<Self> {
        if material.is_none() && models.is_default() {
            return self;
        }
        let mut captures = self
            .capture_geometry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = captures.iter().position(|entry| {
            entry.layers == layers
                && entry.filter == filter
                && entry.material.as_ref() == material
                && entry.models == *models
        }) && let Some(entry) = captures.remove(index)
        {
            let geometry = entry.geometry.clone();
            captures.push_front(entry);
            return geometry;
        }
        let selected = model.capture_model_filter(models);
        let objects = self
            .objects
            .iter()
            .filter(|object| object.layers & layers != 0 && selected(object))
            .filter_map(|object| {
                if object.projected_decal && material.is_some() {
                    return None;
                }
                let mut selected = object.clone().with_capture_scale(models.scale())?;
                if let Some(material) = material {
                    selected = selected.with_capture_mesh(material.project(&object.mesh, filter)?);
                }
                Some(selected)
            })
            .collect::<Arc<[_]>>();
        let geometry = Self::with_lod_nodes(objects, self.lod_objects, self.lod_nodes.clone());
        captures.truncate(3);
        captures.push_front(CaptureGeometry {
            layers,
            filter,
            material: material.cloned(),
            models: models.clone(),
            geometry: geometry.clone(),
        });
        geometry
    }

    pub fn objects(&self) -> &Arc<[SceneObject]> {
        &self.objects
    }

    pub(crate) fn instance_index(&self, address: [i64; 3]) -> Option<usize> {
        self.instance_addresses
            .get_or_init(|| {
                self.objects
                    .iter()
                    .enumerate()
                    .filter(|(_, object)| {
                        object.section_source.is_none() && !object.projected_decal
                    })
                    .filter_map(|(index, object)| Some((object.instance_address()?, index)))
                    .collect()
            })
            .get(&address)
            .copied()
    }

    pub(crate) fn instance(&self, address: [i64; 3]) -> Instance3D {
        self.instance_index(address)
            .map_or_else(Instance3D::default, |index| {
                Instance3D::from_object(&self.objects[index], address)
            })
    }

    /// True only when a retained geometry is known to contain no imported mesh.
    #[doc(hidden)]
    pub fn known_primitive_stream(&self) -> bool {
        self.stream.get().is_some_and(|stream| stream.imported == 0)
    }

    #[doc(hidden)]
    pub fn stream_revision(&self) -> Option<u64> {
        self.stream.get().map(|s| s.revision)
    }

    /// Only the exact predecessor can consume a differential upload.
    #[doc(hidden)]
    pub fn changed_objects_since(&self, previous: u64) -> Option<&[u32]> {
        let stream = self.stream.get()?;
        (stream.previous == Some(previous)).then_some(&stream.changed)
    }

    #[doc(hidden)]
    pub fn refitted_bvh_nodes(&self) -> usize {
        self.stream.get().map_or(0, |stream| stream.refitted)
    }

    /// Returns the shared mask and number of retested rows, or None for
    /// the count when this view required a full visibility query.
    #[doc(hidden)]
    pub fn retained_visibility(
        &self,
        camera: &SceneCamera,
    ) -> (Arc<SceneVisibility>, Option<usize>) {
        self.visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
            .as_ref()
            .map_or_else(
                || (Arc::new(SceneVisibility::all(self.len())), None),
                |index| index.retained_view(camera),
            )
    }

    pub fn visibility(&self, camera: &SceneCamera) -> SceneVisibility {
        if self.stream.get().is_some() {
            return self.retained_visibility(camera).0.as_ref().clone();
        }
        self.visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
            .as_ref()
            .map_or_else(
                || SceneVisibility::all(self.objects.len()),
                |index| index.visibility(camera),
            )
    }

    pub(crate) fn visit_ray(&self, span: BoundsSegment, mut visit: impl FnMut(usize, f64) -> f64) {
        let index = (self.len() >= INDEX_THRESHOLD)
            .then(|| {
                self.visibility
                    .get_or_init(|| VisibilityIndex::new(&self.objects))
            })
            .and_then(Option::as_ref);
        if let Some(index) = index {
            index.visit_sweep(span, visit);
        } else {
            let mut max = span.max;
            for index in 0..self.len() {
                max = visit(index, max);
            }
        }
    }

    pub(crate) fn visit_nearest(
        &self,
        point: Vector3<f64>,
        mut limit: f64,
        mut visit: impl FnMut(usize, f64) -> f64,
    ) {
        if self.is_empty() {
            return;
        }
        if let Some(bounds) = self
            .visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
        {
            bounds.visit_nearest(point, limit, visit);
        } else {
            for index in 0..self.len() {
                limit = visit(index, limit);
            }
        }
    }

    pub(crate) fn visit_selection(&self, frustum: &Frustum, mut visit: impl FnMut(usize, u16)) {
        if let Some(index) = self
            .visibility
            .get_or_init(|| VisibilityIndex::new(&self.objects))
        {
            index.visit_selection(frustum, visit);
        } else {
            for (index, object) in self.objects.iter().enumerate() {
                if let Some(planes) = frustum.bounds_planes(object.world_bounds()) {
                    visit(index, planes);
                }
            }
        }
    }

    /// Restrict eligible instances without reallocating the shared instance set.
    #[doc(hidden)]
    pub fn distance_visibility(&self, eye: [f32; 3]) -> Option<Arc<SceneVisibility>> {
        if self.distance_lods.is_empty() {
            return None;
        }
        let mut entries = self
            .distance_selections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = entries.iter().position(|(previous, _)| *previous == eye);
        let entry = index
            .and_then(|index| entries.remove(index))
            .unwrap_or_else(|| {
                let excluded = self
                    .distance_lods
                    .iter()
                    .copied()
                    .filter(|&index| !self.objects[index].visible_at_distance(eye));
                let selection = SceneVisibility::excluding(self.len(), excluded);
                let selection = entries
                    .iter()
                    .find(|(_, saved)| **saved == selection)
                    .map_or_else(|| Arc::new(selection), |(_, saved)| saved.clone());
                (eye, selection)
            });
        let visible = (entry.1.visible_count() != self.len()).then(|| entry.1.clone());
        entries.truncate(3);
        entries.push_front(entry);
        visible
    }

    /// A viewport layer filter shares the original instance indices and payloads.
    /// `None` is the fast path when every object is on a matching layer.
    pub fn layer_visibility(&self, layers: u64) -> Option<Arc<SceneVisibility>> {
        if self.is_empty() || self.shared_layers & layers != 0 {
            return None;
        }
        self.cached_visibility(VisibilityFilter::Layers(layers), || {
            SceneVisibility::from_layers(&self.objects, layers)
        })
    }

    /// Keep selected models in the original GPU instance order.
    #[doc(hidden)]
    pub fn model_visibility(
        &self,
        model: &SceneModel,
        models: &CaptureModels,
    ) -> Option<Arc<SceneVisibility>> {
        if self.is_empty() || models.is_default() {
            return None;
        }
        self.cached_visibility(VisibilityFilter::Models(models.clone()), || {
            SceneVisibility::matching(&self.objects, model.capture_model_filter(models))
        })
    }

    fn cached_visibility(
        &self,
        filter: VisibilityFilter,
        prepare: impl FnOnce() -> SceneVisibility,
    ) -> Option<Arc<SceneVisibility>> {
        let mut entries = self
            .visibility_selections
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = entries.iter().position(|(key, _)| *key == filter);
        let entry = index
            .and_then(|index| entries.remove(index))
            .unwrap_or_else(|| (filter, Arc::new(prepare())));
        let visible = (entry.1.visible_count() != self.len()).then(|| entry.1.clone());
        entries.truncate(3);
        entries.push_front(entry);
        visible
    }

    #[doc(hidden)]
    pub fn reflection_visibility(&self) -> Option<Arc<SceneVisibility>> {
        self.reflection_casters
            .get_or_init(|| {
                let visibility =
                    SceneVisibility::matching(&self.objects, |object| object.casts_reflections);
                (visibility.visible_count() != self.objects.len()).then(|| Arc::new(visibility))
            })
            .clone()
    }
}

impl Deref for SceneGeometry {
    type Target = [SceneObject];

    fn deref(&self) -> &Self::Target {
        &self.objects
    }
}

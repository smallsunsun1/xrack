//! Trace item, scene, and instance hits through the prepared view.

use super::*;

impl SceneViewQuery {
    pub(crate) fn for_view(node: &Node, viewport: [f64; 2]) -> Self {
        let model = match node.properties.get("model") {
            Some(crate::PropertyRef::SceneObjects(model)) => Some(model.clone()),
            _ => None,
        };
        let (camera, selection) = SceneCamera::resolve_view(node, viewport)
            .map_or((None, None), |(camera, selection)| {
                (Some(camera.with_preview_fit(node)), selection)
            });
        Self {
            camera,
            active_camera: selection.map(|selected| ActiveCamera {
                name: selected.name.cloned(),
                row: selected.row,
                node: selected.entry.imported_node,
            }),
            model,
            panels: Rc::default(),
            input: SceneInputView::resolve(node, viewport, camera),
            draw_models: viewport_models(node).cloned(),
            scissor: SceneScissor::for_view(node),
            viewport,
            raster: None,
        }
    }

    pub(crate) fn with_raster(mut self, raster: Option<[u32; 2]>) -> Self {
        self.raster = raster;
        self
    }

    pub(crate) fn with_panels(mut self, panels: Vec<SceneQueryPanel>) -> Self {
        self.panels = panels.into();
        self
    }

    pub(crate) fn has_controller_panels(&self) -> bool {
        self.panels.iter().any(|panel| panel.source.is_some())
    }

    pub(super) fn raster_scale(&self) -> [f64; 2] {
        self.raster
            .filter(|size| !size.contains(&0))
            .map_or([1.0; 2], |size| {
                std::array::from_fn(|axis| f64::from(size[axis]) / self.viewport[axis])
            })
    }

    pub fn prepared_model(&self) -> Arc<SceneModel> {
        self.model.clone().unwrap_or_default()
    }

    pub fn has_active_camera(&self) -> bool {
        self.camera.is_some()
    }

    pub fn active_camera(&self) -> String {
        self.active_camera
            .as_ref()
            .and_then(|camera| camera.name.as_deref())
            .unwrap_or_default()
            .to_owned()
    }

    pub fn active_camera_row(&self) -> i64 {
        self.active_camera
            .as_ref()
            .map_or(-1, |camera| i64::from(camera.row))
    }

    pub fn active_camera_node(&self) -> i64 {
        self.active_camera
            .as_ref()
            .and_then(|camera| camera.node)
            .and_then(|node| i64::try_from(node).ok())
            .unwrap_or(-1)
    }

    pub fn project(&self, point: Point3D) -> ProjectedPoint3D {
        let mut projected = self
            .camera
            .map_or_else(ProjectedPoint3D::default, |camera| camera.project(point));
        projected.inside &= self.contains(projected.point);
        projected
    }

    pub fn screen_ray(&self, point: Point2D) -> ViewRay3D {
        self.camera
            .as_ref()
            .filter(|_| self.contains(point))
            .and_then(|camera| camera.view_ray(point))
            .unwrap_or_default()
    }

    pub fn input_ray(&self, point: Point2D) -> ViewRay3D {
        self.input
            .as_ref()
            .filter(|input| input.contains(point))
            .and_then(|input| input.camera.view_ray(point))
            .unwrap_or_default()
    }

    pub fn world_units_per_pixel(&self, point: Point3D) -> f64 {
        self.camera
            .as_ref()
            .map_or(0.0, |camera| camera.world_units_per_pixel(point))
    }

    pub fn input_world_units_per_pixel(&self, point: Point3D) -> f64 {
        self.input
            .as_ref()
            .filter(|input| input.has_visible_region())
            .map_or(0.0, |input| input.camera.world_units_per_pixel(point))
    }

    /// Project the portion of a world box inside the viewport and its section planes.
    pub fn project_bounds(&self, bounds: crate::Bounds3D) -> Bounds2D {
        let Some(camera) = self.camera.as_ref().filter(|_| bounds.valid()) else {
            return Bounds2D::default();
        };
        project_clipped_bounds(camera, self.scissor, |frustum, visit| {
            frustum.clipped_box(bounds, visit);
        })
    }

    /// Test visibility against the CPU geometry of the primary scene draw.
    pub fn point_visible(&self, point: Point3D, bias: f64) -> bool {
        let Some(camera) = &self.camera else {
            return false;
        };
        let projected = camera.project(point);
        if !projected.inside || !self.contains(projected.point) || !bias.is_finite() || bias < 0.0 {
            return false;
        }
        let Some(model) = self.model.as_deref() else {
            return true;
        };
        let Some((point, ray)) = point
            .narrow()
            .zip(camera.scene_ray_with_scale(projected.point, self.raster_scale()))
        else {
            return false;
        };
        let distance = (Vector3::from(point) - ray.ray.origin).dot(&ray.ray.direction);
        let geometry = model.geometry(camera);
        let visibility = self
            .draw_models
            .as_ref()
            .and_then(|selection| geometry.model_visibility(model, selection));
        !ray.with_visibility(visibility.as_deref())
            .occluded_before(&geometry, distance - bias as f32)
    }

    pub fn unproject(&self, point: Point2D, depth: f64, fallback: Point3D) -> Point3D {
        self.camera
            .and_then(|camera| camera.unproject(point, depth))
            .unwrap_or(fallback)
    }

    pub fn pick(&self, point: Point2D) -> String {
        self.trace(point, |ray, geometry| ray.id(geometry))
            .unwrap_or_default()
    }

    pub fn pick_node(&self, point: Point2D) -> String {
        self.model.as_ref().map_or_else(String::new, |model| {
            model.node_reference(self.hit(point).row_index)
        })
    }

    pub fn pick_instance_reference(&self, point: Point2D) -> String {
        let Some(model) = self.model.as_deref() else {
            return String::new();
        };
        self.trace_input(point, |ray, geometry| {
            ray.nearest(geometry, &RayRows::All)
                .map_or_else(String::new, |(index, _)| {
                    SceneSurfaceIdentity::from_picked_object(model, geometry, index)
                })
        })
        .unwrap_or_default()
    }

    pub fn ray_pick_instance_reference(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
    ) -> String {
        let Some(model) = self.model.as_deref() else {
            return String::new();
        };
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.nearest(geometry, &RayRows::All)
                .map_or_else(String::new, |(index, _)| {
                    SceneSurfaceIdentity::from_picked_object(model, geometry, index)
                })
        })
        .unwrap_or_default()
    }

    pub fn resolve_instance_reference(&self, reference: &str) -> Instance3D {
        let resolve = || {
            let target = SceneSurfaceIdentity::parse_instance_reference(reference)?;
            let model = self.model.as_deref()?;
            let input = self.input.as_ref()?;
            let geometry = input.base_geometry(model);
            let index = target.locate_instance(model, &geometry)?;
            let object = &geometry[index];
            let layers = input.camera.layer_mask();
            if object.layers & layers == 0
                || !object.visible_at_distance(input.lod_camera().eye_position())
                || input
                    .models
                    .as_ref()
                    .and_then(|models| geometry.model_visibility(model, models))
                    .is_some_and(|selection| !selection.contains(index as u32))
                || input.renderables != CaptureRenderables::All
                    && !object
                        .mesh
                        .materials()
                        .iter()
                        .any(|material| input.renderables.includes(material.is_blended()))
            {
                return None;
            }
            Some(Instance3D::from_object(object, object.instance_address()?))
        };
        resolve().unwrap_or_default()
    }

    pub fn hit_instance_reference(&self, point: Point2D, reference: &str) -> Hit3D {
        let selected = || {
            let model = self.model.as_deref()?;
            let target = SceneSurfaceIdentity::parse_instance_reference(reference)?;
            self.trace_input(point, |ray, geometry| {
                let index = target.locate_instance(model, geometry)?;
                Some(ray.first(
                    geometry,
                    &RayRows::Instance(geometry[index].instance_address()?),
                ))
            })
            .flatten()
        };
        selected().unwrap_or_default()
    }

    pub fn ray_hit_instance_reference(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        reference: &str,
    ) -> Hit3D {
        let selected = || {
            let model = self.model.as_deref()?;
            let target = SceneSurfaceIdentity::parse_instance_reference(reference)?;
            self.trace_world(origin, direction, max, |ray, geometry| {
                let index = target.locate_instance(model, geometry)?;
                Some(ray.first(
                    geometry,
                    &RayRows::Instance(geometry[index].instance_address()?),
                ))
            })
            .flatten()
        };
        selected().unwrap_or_default()
    }

    pub fn hit(&self, point: Point2D) -> Hit3D {
        self.first(point, &RayRows::All)
    }

    /// Attach a point to the triangle seen through this viewport's input camera.
    pub fn surface_anchor(&self, point: Point2D) -> SurfaceAnchor3D {
        self.capture_surface_anchor(point)
            .map_or_else(SurfaceAnchor3D::default, |(anchor, position)| {
                SurfaceAnchor3D::captured(anchor, position)
            })
    }

    pub(super) fn capture_surface_anchor(
        &self,
        point: Point2D,
    ) -> Option<(SceneSurfaceAnchor, Point3D)> {
        let model = self.model.as_deref()?;
        self.trace_input(point, |ray, geometry| {
            let (index, hit) = ray.nearest(geometry, &RayRows::All)?;
            let object = &geometry[index];
            let anchor = SceneSurfaceAnchor::new(model, object, hit)?;
            let position = anchor.position(object)?;
            Some((anchor, position))
        })
        .flatten()
    }

    /// Resolve a previously captured point against the current input scene.
    pub fn resolve_surface_anchor(&self, anchor: SurfaceAnchor3D) -> SurfaceAnchor3D {
        let position = anchor.anchor.as_deref().and_then(|reference| {
            self.resolve_surface_anchors(&[reference])
                .into_iter()
                .next()
                .flatten()
        });
        anchor.resolved(position)
    }

    pub(super) fn resolve_surface_anchors(
        &self,
        anchors: &[&SceneSurfaceAnchor],
    ) -> Vec<Option<Point3D>> {
        if anchors.is_empty() {
            return Vec::new();
        }
        let Some((model, input)) = self.model.as_deref().zip(self.input.as_ref()) else {
            return vec![None; anchors.len()];
        };
        let geometry = input.base_geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let layers = input.camera.layer_mask();
        let eye = input.lod_camera().eye_position();
        resolve_anchors_in_geometry(model, &geometry, anchors, |index, object| {
            object.layers & layers != 0
                && object.visible_at_distance(eye)
                && selection
                    .as_ref()
                    .is_none_or(|mask| mask.contains(index as u32))
        })
    }

    pub(crate) fn hit_item(
        &self,
        point: Point2D,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        self.trace_input(point, |ray, geometry| {
            ray.hit_item(
                self.model.as_deref()?,
                geometry,
                sources,
                &self.panels,
                scope,
            )
        })
        .flatten()
        .unwrap_or_default()
    }

    pub(crate) fn hit_scene(
        &self,
        point: Point2D,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        let Some(model) = self.model.as_deref() else {
            return Hit3D::default();
        };
        self.trace_input(point, |ray, geometry| {
            ray.hit_scene(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    pub(crate) fn hit_scene_all(
        &self,
        point: Point2D,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> VecModel<Hit3D> {
        let Some(model) = self.model.as_deref() else {
            return VecModel::default();
        };
        self.trace_input(point, |ray, geometry| {
            ray.hit_scene_all(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    pub fn hit_all(&self, point: Point2D) -> VecModel<Hit3D> {
        self.all(point, &RayRows::All)
    }

    pub fn hit_row(&self, point: Point2D, row: i64) -> Hit3D {
        self.first(point, &RayRows::Row(row))
    }

    pub fn hit_subset(&self, point: Point2D, rows: &[i64]) -> VecModel<Hit3D> {
        self.all(point, &RayRows::subset(rows))
    }

    pub fn hit_node(&self, point: Point2D, node: &str) -> Hit3D {
        self.target_node_row(node)
            .map_or_else(Hit3D::default, |row| self.hit_row(point, row))
    }

    pub fn hit_node_subset(&self, point: Point2D, nodes: &[String]) -> VecModel<Hit3D> {
        self.target_node_subset(nodes)
            .map_or_else(VecModel::default, |rows| self.all(point, &rows))
    }

    pub fn hit_instance(&self, point: Point2D, row: i64, node: i64, index: i64) -> Hit3D {
        RayRows::instance([row, node, index])
            .map_or_else(Hit3D::default, |rows| self.first(point, &rows))
    }

    pub fn ray_hit(&self, origin: Point3D, direction: Vector3D, max: f64) -> Hit3D {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.first(geometry, &RayRows::All)
        })
        .unwrap_or_default()
    }

    pub(crate) fn ray_hit_item(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        self.trace_world_input(origin, direction, max, |ray, model, geometry| {
            ray.hit_item(model, geometry, sources, &self.panels, scope)
        })
        .flatten()
        .unwrap_or_default()
    }

    pub(crate) fn ray_hit_scene(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> Hit3D {
        self.trace_world_input(origin, direction, max, |ray, model, geometry| {
            ray.hit_scene(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    pub(crate) fn ray_hit_scene_all(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        sources: Option<&SceneTextureSources>,
        scope: u64,
    ) -> VecModel<Hit3D> {
        self.trace_world_input(origin, direction, max, |ray, model, geometry| {
            ray.hit_scene_all(model, geometry, sources, &self.panels, scope)
        })
        .unwrap_or_default()
    }

    fn trace_world_input<T>(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        query: impl FnOnce(SceneRay<'_>, &SceneModel, &SceneGeometry) -> T,
    ) -> Option<T> {
        let input = self.input.as_ref()?;
        let model = self.model.as_deref()?;
        let geometry = input.geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let ray = world_query(
            origin,
            direction,
            max,
            Some(input.camera.layer_mask() as i64),
        )?
        .with_camera(input.camera.eye_position())
        .with_section(&input.camera)
        .with_visibility(selection.as_deref())
        .with_renderables(input.renderables);
        Some(query(ray, model, &geometry))
    }

    pub fn ray_hit_all(&self, origin: Point3D, direction: Vector3D, max: f64) -> VecModel<Hit3D> {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.all(geometry, &RayRows::All)
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_row(&self, origin: Point3D, direction: Vector3D, max: f64, row: i64) -> Hit3D {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.first(geometry, &RayRows::Row(row))
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_subset(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        rows: &[i64],
    ) -> VecModel<Hit3D> {
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.all(geometry, &RayRows::subset(rows))
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_node(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        node: &str,
    ) -> Hit3D {
        self.target_node_row(node)
            .map_or_else(Hit3D::default, |row| {
                self.ray_hit_row(origin, direction, max, row)
            })
    }

    pub fn ray_hit_node_subset(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        nodes: &[String],
    ) -> VecModel<Hit3D> {
        let Some(rows) = self.target_node_subset(nodes) else {
            return VecModel::default();
        };
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.all(geometry, &rows)
        })
        .unwrap_or_default()
    }

    pub fn ray_hit_instance(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        row: i64,
        node: i64,
        instance: i64,
    ) -> Hit3D {
        let Some(rows) = RayRows::instance([row, node, instance]) else {
            return Hit3D::default();
        };
        self.trace_world(origin, direction, max, |ray, geometry| {
            ray.first(geometry, &rows)
        })
        .unwrap_or_default()
    }

    pub fn closest_point(&self, origin: Point3D, radius: f64) -> Hit3D {
        self.nearest(origin, radius, None)
    }

    pub fn closest_point_row(&self, origin: Point3D, radius: f64, row: i64) -> Hit3D {
        u32::try_from(row).ok().map_or_else(Hit3D::default, |row| {
            self.nearest(origin, radius, Some(row))
        })
    }

    pub fn closest_point_node(&self, origin: Point3D, radius: f64, node: &str) -> Hit3D {
        self.target_node_row(node)
            .map_or_else(Hit3D::default, |row| {
                self.closest_point_row(origin, radius, row)
            })
    }

    fn target_node_row(&self, node: &str) -> Option<i64> {
        let row = self.model.as_ref()?.resolve_node(node);
        (row >= 0).then_some(row)
    }

    fn target_node_subset(&self, nodes: &[String]) -> Option<RayRows> {
        let rows = self.model.as_ref()?.resolve_nodes(nodes);
        (!rows.is_empty()).then_some(RayRows::Subset(rows))
    }

    fn trace_world<T>(
        &self,
        origin: Point3D,
        direction: Vector3D,
        max: f64,
        query: impl FnOnce(SceneRay<'_>, &SceneGeometry) -> T,
    ) -> Option<T> {
        let camera = self.camera.filter(|camera| camera.layer_mask() != 0)?;
        let model = self.model.as_ref()?;
        let geometry = model.geometry(&camera);
        let ray = world_query(origin, direction, max, Some(camera.layer_mask() as i64))?
            .with_camera(camera.eye_position())
            .with_section(&camera);
        Some(query(ray, &geometry))
    }

    pub(super) fn nearest(&self, origin: Point3D, radius: f64, row: Option<u32>) -> Hit3D {
        let Some((camera, model)) = self.camera.zip(self.model.as_ref()) else {
            return Hit3D::default();
        };
        let layers = camera.layer_mask();
        if layers == 0 {
            return Hit3D::default();
        }
        let eye = camera.eye_position();
        nearest_point_in(
            &model.geometry(&camera),
            origin,
            radius,
            camera.sections(),
            |object| {
                object.layers & layers != 0
                    && row.is_none_or(|row| object.scene_row() == Some(row))
                    && object.visible_at_distance(eye)
            },
        )
    }

    pub fn pick_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<i64> {
        let Some(model) = &self.model else {
            return VecModel::default();
        };
        let points = match self.scissor {
            Some(scissor) => {
                let Some(points) = scissor.intersect_selection([start, end]) else {
                    return VecModel::default();
                };
                points
            }
            None => [start, end],
        };
        pick_rect_rows(model, self.camera, points, self.raster_scale())
    }

    pub fn pick_nodes_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<String> {
        self.rect_node_references(self.pick_in_rect(start, end))
    }

    /// Select model and Item2D nodes intersecting the displayed input rectangle.
    pub fn pick_scene_nodes_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<String> {
        let Some((input, model)) = self.input.as_ref().zip(self.model.as_deref()) else {
            return VecModel::default();
        };
        let camera = &input.camera;
        let Some(corners) = input.selection_rectangle([start, end]) else {
            return VecModel::default();
        };
        let Some(region) = Frustum::selection(camera, corners).filter(|_| camera.layer_mask() != 0)
        else {
            return VecModel::default();
        };
        let geometry = input.geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let mut rows = rect_geometry_rows(
            &geometry,
            camera,
            &region,
            corners,
            self.input_raster_scale(input),
            input.renderables,
            selection.as_deref(),
        );
        let sections = camera.sections();
        rows.extend(self.panels.iter().filter_map(|panel| {
            let row = u32::try_from(panel.row).ok()?;
            let local = sections
                .has_scoped_planes()
                .then(|| region.with_scoped_planes(sections, panel.bounds.section_rank));
            local
                .as_ref()
                .unwrap_or(&region)
                .clipped_quad(panel.bounds.corners(), |_| {})
                .then_some(row)
        }));
        self.rect_node_references(sorted_rect_rows(rows))
    }

    /// Find rows represented by the frontmost selectable surfaces under the input rectangle.
    pub fn pick_visible_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<i64> {
        self.visible_rect_rows(start, end, &[])
    }

    /// Select the frontmost models and mounted panels at sampled pixels.
    pub fn pick_visible_scene_nodes_in_rect(
        &self,
        start: Point2D,
        end: Point2D,
    ) -> VecModel<String> {
        self.rect_node_references(self.visible_rect_rows(start, end, &self.panels))
    }

    fn visible_rect_rows(
        &self,
        start: Point2D,
        end: Point2D,
        panels: &[SceneQueryPanel],
    ) -> VecModel<i64> {
        let Some((input, model)) = self.input.as_ref().zip(self.model.as_deref()) else {
            return VecModel::default();
        };
        let camera = &input.camera;
        let Some([min, max]) = input.selection_rectangle([start, end]) else {
            return VecModel::default();
        };
        let Some(([left, top], [columns, rows], step)) =
            rectangle_probe_grid([min.x.0, min.y.0], [max.x.0, max.y.0])
        else {
            return VecModel::default();
        };
        let geometry = input.geometry(model);
        if (geometry.is_empty() && panels.is_empty()) || camera.layer_mask() == 0 {
            return VecModel::default();
        }
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let scale = self.input_raster_scale(input);
        let mut selected = BTreeSet::new();
        for y in 0..rows {
            for x in 0..columns {
                let point = Point2D::new(
                    Length(left + x as f64 * step),
                    Length(top + y as f64 * step),
                );
                let Some(ray) = camera.scene_ray_with_scale(point, scale) else {
                    continue;
                };
                let ray = ray
                    .with_visibility(selection.as_deref())
                    .with_renderables(input.renderables);
                let nearest = ray.nearest(&geometry, &RayRows::All);
                let limit = nearest.map_or(ray.max, |(_, surface)| surface.distance);
                let front = match ray.nearest_panel(panels.iter().map(|panel| panel.bounds), limit)
                {
                    Some((index, _, distance)) => u32::try_from(panels[index].row)
                        .ok()
                        .map(|row| (row, distance)),
                    None => nearest.and_then(|(index, surface)| {
                        geometry[index]
                            .scene_row()
                            .map(|row| (row, surface.distance))
                    }),
                };
                if let Some((row, distance)) = front
                    && !selected.contains(&row)
                    && !ray.occluded_before(&geometry, distance)
                {
                    selected.insert(row);
                }
            }
        }
        selected
            .into_iter()
            .map(i64::from)
            .collect::<Vec<_>>()
            .into()
    }

    pub fn pick_visible_nodes_in_rect(&self, start: Point2D, end: Point2D) -> VecModel<String> {
        self.rect_node_references(self.pick_visible_in_rect(start, end))
    }

    fn rect_node_references(&self, rows: VecModel<i64>) -> VecModel<String> {
        let Some(model) = &self.model else {
            return VecModel::default();
        };
        rows.snapshot()
            .into_iter()
            .map(|row| model.node_reference(row))
            .filter(|reference| !reference.is_empty())
            .collect::<Vec<_>>()
            .into()
    }

    pub(super) fn contains(&self, point: Point2D) -> bool {
        self.scissor
            .is_none_or(|scissor| scissor.contains([point.x.0, point.y.0]))
    }

    fn input_raster_scale(&self, input: &SceneInputView) -> [f64; 2] {
        if input.capture.is_some() {
            input.raster_scale(self.raster)
        } else {
            self.raster_scale()
        }
    }

    pub(super) fn trace_input<T>(
        &self,
        point: Point2D,
        query: impl FnOnce(SceneRay<'_>, &SceneGeometry) -> T,
    ) -> Option<T> {
        let input = self.input.as_ref().filter(|input| input.contains(point))?;
        let model = self.model.as_deref()?;
        let geometry = input.geometry(model);
        let selection = input
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let scale = self.input_raster_scale(input);
        let ray = input
            .camera
            .scene_ray_with_scale(point, scale)?
            .with_visibility(selection.as_deref())
            .with_renderables(input.renderables);
        Some(query(ray, &geometry))
    }

    fn trace<T>(
        &self,
        point: Point2D,
        query: impl FnOnce(SceneRay<'_>, &SceneGeometry) -> T,
    ) -> Option<T> {
        let camera = self.camera.as_ref().filter(|_| self.contains(point))?;
        let model = self.model.as_ref()?;
        let geometry = model.geometry(camera);
        let ray = camera.scene_ray_with_scale(point, self.raster_scale())?;
        Some(query(ray, &geometry))
    }

    pub(super) fn first(&self, point: Point2D, rows: &RayRows) -> Hit3D {
        self.trace(point, |ray, geometry| ray.first(geometry, rows))
            .unwrap_or_default()
    }

    pub(super) fn all(&self, point: Point2D, rows: &RayRows) -> VecModel<Hit3D> {
        self.trace(point, |ray, geometry| ray.all(geometry, rows))
            .unwrap_or_default()
    }
}

fn rectangle_probe_grid(min: [f64; 2], max: [f64; 2]) -> Option<([f64; 2], [usize; 2], f64)> {
    const MAX_PROBES: f64 = 16_384.0;
    let size = std::array::from_fn::<_, 2, _>(|axis| max[axis] - min[axis]);
    if !size.iter().all(|side| side.is_finite() && *side > 0.0) {
        return None;
    }
    let mut step = 1.0;
    loop {
        let grid = std::array::from_fn::<_, 2, _>(|axis| {
            let first = ((min[axis] / step - 0.5).ceil() + 0.5) * step;
            if first < max[axis] {
                (first, ((max[axis] - first) / step).ceil())
            } else {
                (min[axis] + size[axis] * 0.5, 1.0)
            }
        });
        if grid[0].1 * grid[1].1 <= MAX_PROBES {
            return Some((
                grid.map(|axis| axis.0),
                grid.map(|axis| axis.1 as usize),
                step,
            ));
        }
        step *= 2.0;
    }
}

//! Resolve captured viewpoints and map selection bounds to the input viewport.

use super::*;

impl SceneInputView {
    pub(super) fn resolve(
        node: &Node,
        viewport: [f64; 2],
        camera: Option<SceneCamera>,
    ) -> Option<Self> {
        let name = node.text("input-capture").unwrap_or_default();
        if name.is_empty() {
            return Some(Self {
                camera: camera?,
                models: viewport_models(node).cloned(),
                renderables: CaptureRenderables::All,
                scissor: SceneScissor::for_view(node),
                capture: None,
            });
        }
        let crate::PropertyRef::SceneCaptures(captures) = node.properties.get("scene-captures")?
        else {
            return None;
        };
        let crate::PropertyRef::SceneObjects(model) = node.properties.get("model")? else {
            return None;
        };
        let feed = captures.get(name)?;
        if !(feed.renderables.includes_3d() || feed.renderables.includes_item_2d())
            || feed.pipeline_state.color_write_mask == 0
        {
            return None;
        }
        let [width, height] = viewport;
        let content = camera.map_or([0.0, 0.0, width, height], |camera| camera.content_rect());
        let capture_camera =
            feed.camera_for_view(Some(model), camera, node, name, [content[2], content[3]])?;
        let rect = feed.raster.clip_rect();
        let scissor = SceneScissor::for_capture(node, content, rect);
        let mut camera = capture_camera;
        camera.content = content;
        if let Some(region) = feed.raster.viewport {
            camera = camera.with_clip_viewport(region.bounds());
        }
        Some(Self {
            camera,
            models: Some(feed.models.clone()),
            renderables: feed.renderables,
            scissor: Some(scissor),
            capture: Some(InputCapture {
                camera: capture_camera,
                material: feed.override_material.clone(),
                scale: feed.scale,
            }),
        })
    }

    pub fn contains(&self, point: Point2D) -> bool {
        self.scissor
            .is_none_or(|scissor| scissor.contains([point.x.0, point.y.0]))
    }

    pub fn has_visible_region(&self) -> bool {
        self.scissor.is_none_or(|clip| {
            let [left, top, right, bottom] = clip.relative_to(self.camera.content_rect());
            right > left && bottom > top
        })
    }

    pub(super) fn selection_rectangle(&self, corners: [Point2D; 2]) -> Option<[Point2D; 2]> {
        let [min, max] = projection_clip_rect(&self.camera, self.scissor)?;
        SceneScissor::from_corners(min, max).intersect_selection(corners)
    }

    #[doc(hidden)]
    pub fn project_polyline(
        &self,
        points: &[Point3D],
        [min, max]: [Point2D; 2],
    ) -> Option<ProjectedPolyline3D> {
        let [lower, upper] = projection_clip_rect(&self.camera, self.scissor)?;
        let min = Point2D::new(
            Length(min.x.0.max(lower.x.0)),
            Length(min.y.0.max(lower.y.0)),
        );
        let max = Point2D::new(
            Length(max.x.0.min(upper.x.0)),
            Length(max.y.0.min(upper.y.0)),
        );
        if min.x.0 >= max.x.0 || min.y.0 >= max.y.0 {
            return None;
        }
        let clip = [min, max];
        let frustum = Frustum::selection(&self.camera, clip)?;
        let project = |point| self.camera.project(point);
        let markers = points
            .iter()
            .copied()
            .map(project)
            .filter_map(|p| {
                (p.inside
                    && (min.x.0..=max.x.0).contains(&p.point.x.0)
                    && (min.y.0..=max.y.0).contains(&p.point.y.0))
                .then_some(p.point)
            })
            .collect();
        let segments = points
            .windows(2)
            .filter_map(|pair| {
                let [a, b] = frustum.clipped_segment([pair[0], pair[1]])?.map(project);
                (a.valid && b.valid).then(|| {
                    [a.point, b.point].map(|point| {
                        Point2D::new(
                            Length(point.x.0.clamp(min.x.0, max.x.0)),
                            Length(point.y.0.clamp(min.y.0, max.y.0)),
                        )
                    })
                })
            })
            .collect();
        Some(ProjectedPolyline3D {
            clip,
            markers,
            segments,
        })
    }

    pub fn lod_camera(&self) -> &SceneCamera {
        self.capture
            .as_ref()
            .map_or(&self.camera, |capture| &capture.camera)
    }

    #[doc(hidden)]
    pub fn panel_camera(&self) -> SceneCamera {
        let mut camera = *self.lod_camera();
        // Resolve the plane in the draw's logical extent. The input ray uses
        // the same projection remapped into the rectangle showing the capture.
        camera.clip_viewport = self.camera.clip_viewport;
        camera
    }

    /// Bounds of the surfaces and mounted panels represented by a preview selection.
    #[doc(hidden)]
    pub fn selection_bounds<'a>(
        &self,
        model: &SceneModel,
        row: u32,
        instance: Option<[i64; 2]>,
        panels: impl IntoIterator<Item = (&'a str, ScenePanelBounds)>,
    ) -> SceneSelectionBounds {
        let Some(branch) = model.subtree_roots_at(row) else {
            return SceneSelectionBounds::default();
        };
        let geometry = self.base_geometry(model);
        let models = self
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        let eye = self.lod_camera().eye_position();
        let layers = self.camera.layer_mask();
        let sections = self.camera.sections();
        let mut world: Option<Bounds3D> = None;
        let mut include = |bounds: Bounds3D| {
            if bounds.is_finite() {
                world = Some(world.map_or(bounds, |outer| outer.union(bounds)));
            }
        };
        let projected = project_clipped_bounds(&self.camera, self.scissor, |frustum, visit| {
            let scoped = |rank| {
                sections
                    .has_scoped_planes()
                    .then(|| frustum.with_scoped_planes(sections, rank))
            };
            for (index, object) in geometry.iter().enumerate() {
                if object.layers & layers == 0
                    || !object.visible_at_distance(eye)
                    || models
                        .as_ref()
                        .is_some_and(|mask| !mask.contains(index as u32))
                {
                    continue;
                }
                let selected = match instance {
                    None => branch.contains(object),
                    Some([mesh, index]) => {
                        object.instance_address() == Some([i64::from(row), mesh, index])
                    }
                };
                if selected {
                    let bounds = object.world_bounds();
                    include(bounds);
                    let local = scoped(object.section_rank());
                    local
                        .as_ref()
                        .unwrap_or(frustum)
                        .clipped_box(crate::Bounds3D::from_spatial(Some(bounds)), &mut *visit);
                }
            }
            if instance.is_none() {
                for (name, panel) in panels {
                    let row = model
                        .named_row(name)
                        .and_then(|row| u32::try_from(row).ok());
                    let rank = model.source_rank_for_node(name).unwrap_or(0);
                    if !branch.contains_node(row, rank) {
                        continue;
                    }
                    let corners = panel.corners();
                    if let Some(bounds) = corners
                        .into_iter()
                        .map(Bounds3D::point)
                        .reduce(Bounds3D::union)
                    {
                        include(bounds);
                    }
                    let local = scoped(panel.section_rank);
                    local
                        .as_ref()
                        .unwrap_or(frustum)
                        .clipped_quad(corners, &mut *visit);
                }
            }
        });
        SceneSelectionBounds {
            projected,
            world: crate::Bounds3D::from_spatial(world),
        }
    }

    pub fn geometry(&self, model: &SceneModel) -> Arc<SceneGeometry> {
        self.base_geometry(model)
            .with_section_caps(&self.camera, self.renderables)
    }

    pub(super) fn base_geometry(&self, model: &SceneModel) -> Arc<SceneGeometry> {
        let geometry = model.base_geometry(self.lod_camera());
        if let Some(capture) = &self.capture
            && let Some(models) = &self.models
        {
            geometry.for_capture(
                model,
                self.camera.layer_mask(),
                self.renderables,
                capture.material.as_ref(),
                models,
            )
        } else {
            geometry
        }
    }

    pub(super) fn raster_scale(&self, raster: Option<[u32; 2]>) -> [f64; 2] {
        let Some(size) = raster.filter(|size| !size.contains(&0)) else {
            return [1.0; 2];
        };
        let [_, _, width, height] = self.camera.content_rect();
        let mut pixels = size.map(f64::from);
        if let Some(capture) = &self.capture {
            let [_, _, w, h] = capture.camera.content_rect();
            pixels[0] = (pixels[0] * capture.scale * w / width).round().max(1.0);
            pixels[1] = (pixels[1] * capture.scale * h / height).round().max(1.0);
        }
        [pixels[0] / width, pixels[1] / height]
    }

    pub fn viewport_ui_at(
        &self,
        model: &SceneModel,
        point: Point2D,
        panels: impl Iterator<Item = ScenePanelBounds>,
        texture_input: bool,
    ) -> Option<SceneUiHit> {
        if !self.contains(point) {
            return None;
        }
        let geometry = self.geometry(model);
        let selection = self
            .models
            .as_ref()
            .and_then(|models| geometry.model_visibility(model, models));
        self.camera
            .scene_ray(point)?
            .with_visibility(selection.as_deref())
            .with_renderables(self.renderables)
            .nearest_ui(model, &geometry, panels, texture_input)
    }
}

fn projection_clip_rect(
    camera: &SceneCamera,
    scissor: Option<SceneScissor>,
) -> Option<[Point2D; 2]> {
    let [x, y, width, height] = camera.content_rect();
    let viewport = [
        Point2D::new(Length(x), Length(y)),
        Point2D::new(Length(x + width), Length(y + height)),
    ];
    scissor.map_or(Some(viewport), |s| s.intersect_selection(viewport))
}

/// Project the clipped vertices of geometry in the current viewport.
pub(super) fn project_clipped_bounds(
    camera: &SceneCamera,
    scissor: Option<SceneScissor>,
    collect: impl FnOnce(&Frustum, &mut dyn FnMut(Vector3<f64>)),
) -> Bounds2D {
    let [x, y, width, height] = camera.content_rect();
    let point = |x, y| Point2D::new(Length(x), Length(y));
    let Some(clip) = projection_clip_rect(camera, scissor) else {
        return Bounds2D::default();
    };
    let Some(frustum) = Frustum::selection(camera, clip) else {
        return Bounds2D::default();
    };
    let [clip_x, clip_y, _, clip_w] = camera.clip_rows().map(|row| row.map(f64::from));
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    collect(&frustum, &mut |p| {
        let eval = |[a, b, c, d]: [f64; 4]| a * p.x + b * p.y + c * p.z + d;
        let w = eval(clip_w);
        if w <= 0.0 || !w.is_finite() {
            return;
        }
        let sx = x + (eval(clip_x) / w * 0.5 + 0.5) * width;
        let sy = y + (0.5 - eval(clip_y) / w * 0.5) * height;
        if !sx.is_finite() || !sy.is_finite() {
            return;
        }
        let sx = sx.clamp(clip[0].x.0, clip[1].x.0);
        let sy = sy.clamp(clip[0].y.0, clip[1].y.0);
        min = [min[0].min(sx), min[1].min(sy)];
        max = [max[0].max(sx), max[1].max(sy)];
    });
    Bounds2D::new(point(min[0], min[1]), point(max[0], max[1]))
}

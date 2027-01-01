//! Resolve rectangular selections and filtered ray hits in a model or camera.

use super::*;

fn pick(geometry: &[SceneObject], camera: Option<SceneCamera>, point: Point2D) -> String {
    camera
        .as_ref()
        .and_then(|camera| camera.scene_ray(point))
        .and_then(|query| trace_id(geometry, query))
        .map_or_else(String::new, str::to_owned)
}

#[doc(hidden)]
pub fn pick_objects(
    geometry: &[SceneObject],
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
) -> String {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]);
    pick(geometry, camera, point)
}

#[doc(hidden)]
pub fn pick_model(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> String {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]).map_or_else(
        String::new,
        |camera| {
            let camera = camera.with_layer_mask(layers);
            camera
                .scene_ray(point)
                .map_or_else(String::new, |ray| ray.id(&model.geometry(&camera)))
        },
    )
}

#[doc(hidden)]
pub fn pick_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> String {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map_or_else(String::new, |camera| {
            let camera = camera.with_layer_mask(layers);
            camera
                .scene_ray(point)
                .map_or_else(String::new, |ray| ray.id(&model.geometry(&camera)))
        })
}

fn hit(geometry: &[SceneObject], camera: Option<SceneCamera>, point: Point2D) -> Hit3D {
    camera
        .as_ref()
        .and_then(|camera| camera.scene_ray(point))
        .and_then(|query| trace_surfaces(geometry, query))
        .map_or_else(Hit3D::default, Hit3D::from)
}

#[doc(hidden)]
pub fn hit_objects(
    geometry: &[SceneObject],
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
) -> Hit3D {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]);
    hit(geometry, camera, point)
}

#[doc(hidden)]
pub fn hit_model(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> Hit3D {
    SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0]).map_or_else(
        Hit3D::default,
        |camera| {
            let camera = camera.with_layer_mask(layers);
            camera.scene_ray(point).map_or_else(Hit3D::default, |ray| {
                ray.first(&model.geometry(&camera), &RayRows::All)
            })
        },
    )
}

#[doc(hidden)]
pub fn hit_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> Hit3D {
    model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map_or_else(Hit3D::default, |camera| {
            let camera = camera.with_layer_mask(layers);
            camera.scene_ray(point).map_or_else(Hit3D::default, |ray| {
                ray.first(&model.geometry(&camera), &RayRows::All)
            })
        })
}

pub(super) fn pick_rect_rows(
    model: &SceneModel,
    camera: Option<SceneCamera>,
    corners: [Point2D; 2],
    scale: [f64; 2],
) -> VecModel<i64> {
    let Some(camera) = camera.filter(|camera| camera.layer_mask() != 0) else {
        return VecModel::default();
    };
    let Some(region) = Frustum::selection(&camera, corners) else {
        return VecModel::default();
    };
    let geometry = model.geometry(&camera);
    sorted_rect_rows(rect_geometry_rows(
        &geometry,
        &camera,
        &region,
        corners,
        scale,
        CaptureRenderables::All,
        None,
    ))
}

pub(super) fn rect_geometry_rows(
    geometry: &SceneGeometry,
    camera: &SceneCamera,
    region: &Frustum,
    corners: [Point2D; 2],
    scale: [f64; 2],
    renderables: CaptureRenderables,
    selection: Option<&SceneVisibility>,
) -> Vec<u32> {
    if !renderables.includes_3d() {
        return Vec::new();
    }
    let eye = camera.eye_position();
    let eligible = |index, object: &SceneObject| {
        object.layers & camera.layer_mask() != 0
            && object.visible_at_distance(eye)
            && selection.is_none_or(|set| set.contains(index as u32))
    };
    let mut rows = Vec::new();
    geometry.visit_selection(region, |index, planes| {
        let object = &geometry[index];
        if !eligible(index, object) {
            return;
        }
        let scoped = camera
            .sections()
            .has_scoped_planes()
            .then(|| region.with_scoped_planes(camera.sections(), object.section_rank()));
        let (region, planes) = if let Some(scoped) = &scoped {
            let Some(planes) = scoped.bounds_planes(object.world_bounds()) else {
                return;
            };
            (scoped, planes)
        } else {
            (region, planes)
        };
        if let Some(row) = object.scene_row()
            && object.intersects_selection(camera, region, planes, renderables)
        {
            rows.push(row);
        }
    });
    if geometry.raster_size() > 0.0 {
        let view = crate::scene3d::screen_pick::RasterView::new(camera, scale);
        if let Some(rectangle) = view.rectangle(corners)
            && let Some(region) = view.candidate_region(rectangle, geometry.raster_size())
        {
            geometry.visit_selection(&region, |index, _| {
                let object = &geometry[index];
                if eligible(index, object)
                    && let Some(row) = object.scene_row()
                    && object.raster_intersects(view, &region, rectangle, renderables)
                {
                    rows.push(row);
                }
            });
        }
    }
    rows
}

pub(super) fn sorted_rect_rows(mut rows: Vec<u32>) -> VecModel<i64> {
    rows.sort_unstable();
    rows.dedup();
    rows.into_iter().map(i64::from).collect::<Vec<_>>().into()
}

/// Geometry intersecting a view rectangle, reported in authored row order.
#[doc(hidden)]
pub fn pick_in_rect(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    corners: [Point2D; 2],
    layers: Option<i64>,
) -> VecModel<i64> {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    pick_rect_rows(model, camera, corners, [1.0; 2])
}

#[doc(hidden)]
pub fn pick_in_rect_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    corners: [Point2D; 2],
    layers: Option<i64>,
) -> VecModel<i64> {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    pick_rect_rows(model, camera, corners, [1.0; 2])
}

impl SceneCamera {
    pub(super) fn scene_ray(&self, point: Point2D) -> Option<SceneRay<'_>> {
        self.scene_ray_with_scale(point, [1.0; 2])
    }

    pub(super) fn scene_ray_with_scale(
        &self,
        point: Point2D,
        scale: [f64; 2],
    ) -> Option<SceneRay<'_>> {
        let (ray, min, max) = self.pointer_ray(point)?;
        Some(
            SceneRay::new(ray, min, max, self.layer_mask())
                .with_viewport(self, point, scale)
                .with_section(self),
        )
    }
}

fn hit_all(
    model: &SceneModel,
    camera: Option<SceneCamera>,
    point: Point2D,
    rows: &RayRows,
) -> VecModel<Hit3D> {
    camera
        .and_then(|camera| {
            let ray = camera.scene_ray(point)?;
            Some(ray.all(&model.geometry(&camera), rows))
        })
        .unwrap_or_default()
}

#[doc(hidden)]
pub fn hit_row(
    model: &SceneModel,
    orbit: [f64; 3],
    viewport: Point2D,
    point: Point2D,
    row: i64,
    layers: Option<i64>,
) -> Hit3D {
    let [yaw, pitch, distance] = orbit;
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &RayRows::Row(row))
}

#[doc(hidden)]
pub fn hit_row_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    row: i64,
    layers: Option<i64>,
) -> Hit3D {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &RayRows::Row(row))
}

#[doc(hidden)]
pub fn hit_instance(
    model: &SceneModel,
    orbit: [f64; 3],
    viewport: Point2D,
    point: Point2D,
    address: [i64; 3],
    layers: Option<i64>,
) -> Hit3D {
    let Some(rows) = RayRows::instance(address) else {
        return Hit3D::default();
    };
    let [yaw, pitch, distance] = orbit;
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &rows)
}

#[doc(hidden)]
pub fn hit_instance_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    address: [i64; 3],
    layers: Option<i64>,
) -> Hit3D {
    let Some(rows) = RayRows::instance(address) else {
        return Hit3D::default();
    };
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_filtered(model, camera, point, &rows)
}

fn hit_filtered(
    model: &SceneModel,
    camera: Option<SceneCamera>,
    point: Point2D,
    rows: &RayRows,
) -> Hit3D {
    camera
        .and_then(|camera| {
            let ray = camera.scene_ray(point)?;
            Some(ray.first(&model.geometry(&camera), rows))
        })
        .unwrap_or_default()
}

#[doc(hidden)]
pub fn hit_subset(
    model: &SceneModel,
    orbit: [f64; 3],
    viewport: Point2D,
    point: Point2D,
    rows: &[i64],
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let [yaw, pitch, distance] = orbit;
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::subset(rows))
}

#[doc(hidden)]
pub fn hit_subset_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    rows: &[i64],
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::subset(rows))
}

#[doc(hidden)]
pub fn hit_all_objects(
    model: &SceneModel,
    yaw: f64,
    pitch: f64,
    distance: f64,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let camera = SceneCamera::new(yaw, pitch, distance, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::All)
}

#[doc(hidden)]
pub fn hit_all_camera(
    model: &SceneModel,
    id: &str,
    viewport: Point2D,
    point: Point2D,
    layers: Option<i64>,
) -> VecModel<Hit3D> {
    let camera = model
        .camera(id, [viewport.x.0, viewport.y.0])
        .map(|camera| camera.with_layer_mask(layers));
    hit_all(model, camera, point, &RayRows::All)
}

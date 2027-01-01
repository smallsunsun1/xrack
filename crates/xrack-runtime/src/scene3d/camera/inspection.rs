//! Resolve surface anchors, measurement paths, and editor gizmos.

use super::*;

/// Pick in a laid-out viewport, including views without geometry observers.
#[doc(hidden)]
pub fn inspect_scene_view(
    node: &Node,
    viewport: [f64; 2],
    point: Point2D,
    select_parent: bool,
) -> (Hit3D, Option<String>, Option<SceneTranslationGizmo>) {
    let query = inspect_view_query(node, viewport);
    let hit = query
        .trace_input(point, |ray, geometry| ray.first(geometry, &RayRows::All))
        .unwrap_or_default();
    let parent = (select_parent && hit.valid && hit.instance_index < 0)
        .then(|| {
            let (name, _) = hit.object_id.rsplit_once('/')?;
            let row = query.model.as_ref()?.named_row(name)?;
            Some((name.to_owned(), row))
        })
        .flatten();
    let row = parent.as_ref().map_or(hit.row_index, |(_, row)| *row);
    let gizmo = (hit.valid && hit.instance_index < 0)
        .then(|| translation_gizmo(&query, row))
        .flatten();
    (hit, parent.map(|(name, _)| name), gizmo)
}

/// Sample the same posed surface used by viewport picking and keep its triangle identity.
#[doc(hidden)]
pub fn inspect_scene_surface_anchor(
    node: &Node,
    viewport: [f64; 2],
    point: Point2D,
) -> Option<(SceneSurfaceAnchor, Point3D)> {
    inspect_view_query(node, viewport).capture_surface_anchor(point)
}

/// Resolve tracked triangles in one pass over the current posed input scene.
#[doc(hidden)]
pub fn resolve_scene_surface_anchors(
    node: &Node,
    viewport: [f64; 2],
    anchors: &[&SceneSurfaceAnchor],
) -> Vec<Option<Point3D>> {
    inspect_view_query(node, viewport).resolve_surface_anchors(anchors)
}

pub(super) fn resolve_anchors_in_geometry(
    model: &SceneModel,
    geometry: &SceneGeometry,
    anchors: &[&SceneSurfaceAnchor],
    includes: impl Fn(usize, &SceneObject) -> bool,
) -> Vec<Option<Point3D>> {
    let mut candidates: HashMap<_, Vec<_>> = anchors
        .iter()
        .map(|anchor| (&anchor.identity, Vec::new()))
        .collect();
    for (index, object) in geometry.iter().enumerate() {
        if !object.projected_decal
            && object.section_source.is_none()
            && includes(index, object)
            && let Some(identity) = SceneSurfaceIdentity::stable(model, object)
            && let Some(matches) = candidates.get_mut(&identity)
        {
            matches.push(object);
        }
    }
    anchors
        .iter()
        .map(|anchor| {
            let mut matches = candidates
                .get(&anchor.identity)?
                .iter()
                .filter_map(|object| anchor.position(object));
            let position = matches.next()?;
            matches.next().is_none().then_some(position)
        })
        .collect()
}

/// Resolve the attachment in the prepared model's primary geometry, without a viewport.
#[doc(hidden)]
pub fn resolve_surface_anchor(model: &SceneModel, anchor: SurfaceAnchor3D) -> SurfaceAnchor3D {
    let position = anchor.anchor.as_deref().and_then(|reference| {
        resolve_anchors_in_geometry(model, model.primary_geometry(), &[reference], |_, _| true)
            .into_iter()
            .next()
            .flatten()
    });
    anchor.resolved(position)
}

/// Update a measurement path against one scene snapshot, keeping gaps in the path.
#[doc(hidden)]
pub fn measure_path<T: Clone + 'static>(
    model: &SceneModel,
    rows: &crate::VecModel<T>,
    point: impl Fn(&T) -> MeasurePoint3D,
    update: impl Fn(T, MeasuredPoint3D) -> T,
) -> crate::VecModel<T> {
    let rows = rows.snapshot();
    let points: Vec<_> = rows.iter().map(point).collect();
    let anchors: Vec<_> = points
        .iter()
        .filter_map(|point| match point {
            MeasurePoint3D::Surface(anchor) => anchor.anchor.as_deref(),
            MeasurePoint3D::Fixed(_) => None,
        })
        .collect();
    let mut resolved = if anchors.is_empty() {
        Vec::new()
    } else {
        resolve_anchors_in_geometry(model, model.primary_geometry(), &anchors, |_, _| true)
    }
    .into_iter();
    let mut previous: Option<Point3D> = None;
    let mut distance = 0.0;
    rows.into_iter()
        .zip(&points)
        .enumerate()
        .map(|(index, (row, point))| {
            let position = match point {
                MeasurePoint3D::Fixed(position) => Some(*position),
                MeasurePoint3D::Surface(anchor) => anchor
                    .anchor
                    .as_ref()
                    .and_then(|_| resolved.next().flatten()),
            }
            .filter(|point| [point.x, point.y, point.z].into_iter().all(f64::is_finite));
            let segment = match (previous, position) {
                (Some(from), Some(to)) => {
                    (to.x - from.x).hypot((to.y - from.y).hypot(to.z - from.z))
                }
                (None, Some(_)) if index == 0 => 0.0,
                _ => -1.0,
            };
            let segment = if segment.is_finite() { segment } else { -1.0 };
            distance = if distance >= 0.0 && segment >= 0.0 && (distance + segment).is_finite() {
                distance + segment
            } else {
                -1.0
            };
            previous = position;
            update(
                row,
                MeasuredPoint3D {
                    position: position.unwrap_or_default(),
                    valid: position.is_some(),
                    segment,
                    distance,
                },
            )
        })
        .collect::<Vec<_>>()
        .into()
}

fn inspect_view_query(node: &Node, viewport: [f64; 2]) -> SceneViewQuery {
    node.geometry_handle()
        .map(|handle| handle.scene_view())
        .filter(|query| query.model.is_some())
        .unwrap_or_else(|| SceneViewQuery::for_view(node, viewport))
}

/// Inspect a drawable instance by address, or pick the first address in a row.
#[doc(hidden)]
pub fn inspect_scene_instances(
    view: &Node,
    viewport: [f64; 2],
    row: u32,
    address: Option<[i64; 2]>,
) -> Option<SceneInstanceInspection> {
    let query = inspect_view_query(view, viewport);
    let input = query.input.as_ref()?;
    let camera = input.lod_camera();
    let model = query.model.as_ref()?;
    let geometry = input.base_geometry(model);
    let models = input
        .models
        .as_ref()
        .and_then(|models| geometry.model_visibility(model, models));
    let frustum = camera
        .frustum_culling(view)
        .then(|| geometry.visibility(camera));
    let eye = camera.eye_position();
    let layers = camera.layer_mask();
    let mut count = 0;
    let mut selected = None;
    for (index, object) in geometry.iter().enumerate() {
        if object.scene_row() != Some(row)
            || object.layers & layers == 0
            || !object.visible_at_distance(eye)
            || input.renderables != CaptureRenderables::All
                && !object
                    .mesh
                    .materials()
                    .iter()
                    .any(|material| input.renderables.includes(material.is_blended()))
            || models
                .as_ref()
                .is_some_and(|mask| !mask.contains(index as u32))
            || frustum
                .as_ref()
                .is_some_and(|mask| !mask.contains(index as u32))
        {
            continue;
        }
        let Some(candidate @ [_, node, instance]) = object.instance_address() else {
            continue;
        };
        if instance < 0 {
            continue;
        }
        count += 1;
        if selected.is_none() && address.is_none_or(|address| address == [node, instance]) {
            selected = Some(Instance3D::from_object(object, candidate));
        }
    }
    let instance = selected?;
    let projected = input.camera.project(instance.origin);
    Some(SceneInstanceInspection {
        instance,
        count,
        anchor: (projected.inside && input.contains(projected.point)).then_some(projected.point),
    })
}

/// Reuse the same projection and local axes for a row selected without a ray hit.
#[doc(hidden)]
pub fn inspect_scene_transform(
    node: &Node,
    viewport: [f64; 2],
    row: u32,
) -> Option<SceneTranslationGizmo> {
    translation_gizmo(&inspect_view_query(node, viewport), i64::from(row))
}

#[doc(hidden)]
pub fn inspect_scene_section(
    node: &Node,
    viewport: [f64; 2],
    hit: &Hit3D,
) -> Option<SceneSectionGizmo> {
    if !hit.valid {
        return None;
    }
    let index = usize::try_from(hit.section_plane_index).ok()?;
    let query = inspect_view_query(node, viewport);
    let input = query.input.as_ref()?;
    let camera = &input.camera;
    let &equation = camera.sections().active().get(index)?;
    let [a, b, c, d] = equation.map(f64::from);
    let normal = Vector3::new(a, b, c);
    let hit = Vector3::new(hit.position.x, hit.position.y, hit.position.z);
    // The generated cap is biased slightly inward. Place the handle on the
    // actual section plane and use its normal in world units.
    let anchor = hit - normal * ((normal.dot(&hit) + d) / normal.norm_squared());
    let point = Point3D::new(anchor.x, anchor.y, anchor.z);
    let (projected, project_axis) = edit_projection(camera, point)?;
    if !input.contains(projected.point) {
        return None;
    }
    Some(SceneSectionGizmo {
        source_row: match camera.sections().source(index) {
            crate::scene3d::section::SectionSource::Record(row) => Some(row),
            _ => None,
        },
        node_row: match camera.sections().source(index) {
            crate::scene3d::section::SectionSource::Node(row) => Some(row),
            _ => None,
        },
        equation,
        origin: projected.point,
        axis: project_axis(normal.normalize().cast()),
    })
}

fn translation_gizmo(query: &SceneViewQuery, row: i64) -> Option<SceneTranslationGizmo> {
    let input = query.input.as_ref()?;
    let edit = query.model.as_ref()?.edit_frame(row)?;
    let [x, y, z] = <[f32; 3]>::from(edit.pivot).map(f64::from);
    let (projected, project_axis) = edit_projection(&input.camera, Point3D::new(x, y, z))?;
    if !projected.inside || !input.contains(projected.point) {
        return None;
    }
    let rotation = edit.rotation.matrix();
    let unscaled = edit.parent * rotation;
    Some(SceneTranslationGizmo {
        origin: projected.point,
        axes: std::array::from_fn(|axis| project_axis(edit.parent.column(axis).into_owned())),
        scale_axes: std::array::from_fn(|axis| project_axis(edit.local.column(axis).into_owned())),
        rotation_axes: std::array::from_fn(|axis| project_axis(unscaled.column(axis).into_owned())),
        yaw_horizontal: [rotation[(0, 0)], rotation[(1, 0)]],
        quaternion_rotation: edit.quaternion_rotation,
        scale_limits: [
            crate::scene3d::hierarchy::MIN_AUTHORED_SCALE,
            crate::scene3d::hierarchy::MAX_AUTHORED_SCALE,
        ]
        .map(f64::from),
        local_limit: f64::from(crate::scene3d::hierarchy::MAX_AUTHORED_POSITION),
    })
}

impl SceneInputView {
    /// Project the world-space axes of a game placement, including perspective
    /// and the active capture's clipping, without needing a render row ID.
    #[doc(hidden)]
    pub fn world_translation(
        &self,
        point: Point3D,
    ) -> Option<(Point2D, [SceneTranslationAxis; 3])> {
        let (projected, axis) = edit_projection(&self.camera, point)?;
        (projected.inside && self.contains(projected.point)).then(|| {
            (
                projected.point,
                [axis(Vector3::x()), axis(Vector3::y()), axis(Vector3::z())],
            )
        })
    }
}

fn edit_projection(
    camera: &SceneCamera,
    point: Point3D,
) -> Option<(
    ProjectedPoint3D,
    impl Fn(Vector3<f32>) -> SceneTranslationAxis + use<>,
)> {
    let projected = camera.project(point);
    if !projected.valid {
        return None;
    }
    let [x, y, _, w] = camera.clip_position(point.narrow()?).map(f64::from);
    if w <= 0.0 {
        return None;
    }
    let [_, _, width, height] = camera.content_rect();
    let [clip_x, clip_y, _, clip_w] = camera.clip_rows().map(|row| row.map(f64::from));
    let project_axis = move |delta: Vector3<f32>| {
        let delta = delta.cast::<f64>();
        let derivative = |[a, b, c, _]: [f64; 4]| a * delta.x + b * delta.y + c * delta.z;
        let perspective = derivative(clip_w) / w;
        SceneTranslationAxis {
            screen_delta: [
                (derivative(clip_x) / w - x / w * perspective) * width * 0.5,
                (derivative(clip_y) / w - y / w * perspective) * -height * 0.5,
            ],
            perspective,
        }
    };
    Some((projected, project_axis))
}

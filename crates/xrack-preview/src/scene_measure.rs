use crate::scene_edit::{
    SceneNodeIdentity, ViewportIdentity, find_surface_rows, find_viewport, identify_surface_node,
    unique_viewport_identity,
};
use serde::Serialize;
use xrack_layout::{LayoutNode, Point, PreparedFrame, Target};
use xrack_runtime::{
    Length, Node, Point2D, Point3D, Vector3D,
    scene3d::{
        SceneInputView, SceneSurfaceAnchor, inspect_scene_surface_anchor, inspect_scene_view,
        resolve_scene_surface_anchors,
    },
};

pub(crate) enum MeasureAction {
    Add(Point),
    Follow(Point),
    Undo,
    Clear,
}

#[derive(Clone, Default)]
pub(crate) struct SceneMeasurement {
    viewport: Option<Target>,
    viewport_identity: Option<ViewportIdentity>,
    points: Vec<MeasurementPoint>,
}

#[derive(Clone)]
enum MeasurementPoint {
    Fixed(Point3D),
    Tracked {
        anchor: SceneSurfaceAnchor,
        node: Option<SceneNodeIdentity>,
        bound: bool,
    },
}

#[derive(Debug, Serialize)]
pub(crate) struct MeasurementReadout {
    point_count: usize,
    tracked_count: usize,
    unavailable_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_distance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    segment_length: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    angle_degrees: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overlay: Option<MeasurementOverlay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct MeasurementOverlay {
    clip: [[f32; 2]; 4],
    markers: Vec<[f32; 2]>,
    segments: Vec<[[f32; 2]; 2]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    angle_arc: Vec<[[f32; 2]; 2]>,
}

struct MeasuredAngle {
    vertex: Point3D,
    left: Vector3D,
    right: Vector3D,
    degrees: f64,
    radius: f64,
}

impl MeasuredAngle {
    fn new([start, vertex, end]: [Point3D; 3]) -> Option<Self> {
        let direction = |point: Point3D| {
            Vector3D::new(point.x - vertex.x, point.y - vertex.y, point.z - vertex.z)
        };
        let left = direction(start);
        let right = direction(end);
        let degrees = left.angle_between(right);
        (degrees >= 0.0).then(|| Self {
            vertex,
            left,
            right,
            degrees,
            radius: 0.24 * distance(vertex, start).min(distance(vertex, end)),
        })
    }

    fn arc(&self) -> Option<[Point3D; 25]> {
        let from = self.left.normalized();
        let normal = from.cross(self.right.normalized()).normalized();
        if normal == Vector3D::default() {
            return None;
        }
        let tangent = normal.cross(from);
        Some(std::array::from_fn(|index| {
            let (sin, cos) = (self.degrees.to_radians() * index as f64 / 24.0).sin_cos();
            Point3D::new(
                self.vertex.x + self.radius * (from.x * cos + tangent.x * sin),
                self.vertex.y + self.radius * (from.y * cos + tangent.y * sin),
                self.vertex.z + self.radius * (from.z * cos + tangent.z * sin),
            )
        }))
    }
}

impl SceneMeasurement {
    pub(crate) fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub(crate) fn edit(
        &mut self,
        action: MeasureAction,
        frame: Option<&PreparedFrame>,
    ) -> MeasurementReadout {
        let message = match action {
            MeasureAction::Add(point) => self.add(frame, point, false).err(),
            MeasureAction::Follow(point) => self.add(frame, point, true).err(),
            MeasureAction::Undo => {
                self.points.pop();
                if self.points.is_empty() {
                    self.viewport = None;
                    self.viewport_identity = None;
                }
                None
            }
            MeasureAction::Clear => {
                *self = Self::default();
                None
            }
        };
        let mut readout = self.readout(frame);
        readout.message = message;
        readout
    }

    fn add(
        &mut self,
        frame: Option<&PreparedFrame>,
        point: Point,
        follow: bool,
    ) -> Result<(), &'static str> {
        let frame = frame.ok_or("Wait for the preview to render before measuring.")?;
        let (scene, layout) = frame.parts();
        let (view, placed, local, path) =
            xrack_layout::inspection_scene_view(scene, layout, point, &mut Vec::new())
                .ok_or("Click a surface inside a 3D viewport.")?;
        if !self.points.is_empty()
            && self
                .viewport
                .as_ref()
                .and_then(|target| frame.resolve_target(target))
                .is_none_or(|item| item.path.as_ref() != path.as_slice())
        {
            return Err("Clear these points to measure in another viewport.");
        }
        let bounds = placed.bounds;
        let pixel = Point2D::new(
            Length(f64::from(local.x - bounds.x)),
            Length(f64::from(local.y - bounds.y)),
        );
        let extent = [bounds.width.into(), bounds.height.into()];
        let (position, measured) = if follow {
            let (anchor, position) = inspect_scene_surface_anchor(view, extent, pixel)
                .ok_or("Choose a mesh triangle with a stable surface to follow.")?;
            let node = match view.properties.get("model") {
                Some(xrack_runtime::PropertyRef::SceneObjects(model)) => anchor
                    .owner_row(model)
                    .and_then(|row| identify_surface_node(view, placed, row)),
                _ => None,
            };
            (
                position,
                MeasurementPoint::Tracked {
                    anchor,
                    node,
                    bound: true,
                },
            )
        } else {
            let hit = inspect_scene_view(view, extent, pixel, false).0;
            if !hit.valid
                || ![hit.position.x, hit.position.y, hit.position.z]
                    .into_iter()
                    .all(f64::is_finite)
            {
                return Err("Click a selectable surface to place a point.");
            }
            (hit.position, MeasurementPoint::Fixed(hit.position))
        };
        let previous = match self.points.last() {
            Some(MeasurementPoint::Fixed(point)) => Some(*point),
            Some(MeasurementPoint::Tracked {
                anchor,
                bound: true,
                ..
            }) => resolve_scene_surface_anchors(view, extent, &[anchor])
                .into_iter()
                .next()
                .flatten(),
            _ => None,
        };
        if previous == Some(position) {
            return Err("Choose a different point to extend the measurement.");
        }
        let row = scene.row_key_at(&path);
        if self.points.is_empty() {
            self.viewport_identity = unique_viewport_identity(scene, layout, &path);
        }
        self.viewport = Some(Target::from_node(path, view, false, row));
        self.points.push(measured);
        Ok(())
    }

    pub(crate) fn reloaded(&self, frame: Option<&PreparedFrame>) -> Self {
        let mut restored = self.clone();
        restored.viewport = None;
        for point in &mut restored.points {
            if let MeasurementPoint::Tracked { bound, .. } = point {
                *bound = false;
            }
        }
        let Some((frame, identity)) = frame.zip(self.viewport_identity.as_ref()) else {
            return restored;
        };
        let (scene, layout) = frame.parts();
        let Some(path) = find_viewport(scene, layout, identity) else {
            return restored;
        };
        let Some((view, viewport_layout)) = scene.at_path(&path).zip(layout.at_path(&path)) else {
            return restored;
        };
        let row = scene.row_key_at(&path);
        restored.viewport = Some(Target::from_node(path, view, false, row));
        if let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = view.properties.get("model")
        {
            let identities = self.points.iter().filter_map(|point| match point {
                MeasurementPoint::Tracked { node, .. } => Some(node.as_ref()),
                MeasurementPoint::Fixed(_) => None,
            });
            let rows = find_surface_rows(view, viewport_layout, identities);
            let targets = restored.points.iter_mut().filter_map(|point| match point {
                MeasurementPoint::Tracked { anchor, bound, .. } => Some((anchor, bound)),
                MeasurementPoint::Fixed(_) => None,
            });
            for ((anchor, bound), row) in targets.zip(rows) {
                *bound = row.is_some_and(|row| anchor.rebind_owner(model, row));
            }
        }
        restored
    }

    pub(crate) fn readout(&self, frame: Option<&PreparedFrame>) -> MeasurementReadout {
        let view = frame
            .and_then(|frame| frame.resolve_target(self.viewport.as_ref()?))
            .filter(|view| view.layout.visible);
        let view = view.as_ref().map(|view| (view.node, view.layout));
        let anchors: Vec<_> = self
            .points
            .iter()
            .filter_map(|point| match point {
                MeasurementPoint::Tracked {
                    anchor,
                    bound: true,
                    ..
                } => Some(anchor),
                _ => None,
            })
            .collect();
        let mut tracked = view
            .map_or_else(
                || vec![None; anchors.len()],
                |(node, layout)| {
                    resolve_scene_surface_anchors(
                        node,
                        [layout.bounds.width.into(), layout.bounds.height.into()],
                        &anchors,
                    )
                },
            )
            .into_iter();
        let positions: Vec<_> = self
            .points
            .iter()
            .map(|point| match point {
                MeasurementPoint::Fixed(position) => Some(*position),
                MeasurementPoint::Tracked { bound: true, .. } => tracked.next().flatten(),
                MeasurementPoint::Tracked { bound: false, .. } => None,
            })
            .collect();
        let unavailable_count = positions.iter().filter(|point| point.is_none()).count();
        let interval = |pair: &[Option<Point3D>]| Some(distance(pair[0]?, pair[1]?));
        let total_distance = positions
            .windows(2)
            .map(interval)
            .sum::<Option<f64>>()
            .filter(|_| unavailable_count == 0);
        let segment_length = positions
            .last_chunk::<2>()
            .map_or(Some(0.0), |pair| interval(pair));
        let angle = match positions.last_chunk::<3>() {
            Some(&[Some(start), Some(vertex), Some(end)]) => {
                MeasuredAngle::new([start, vertex, end])
            }
            _ => None,
        };
        MeasurementReadout {
            point_count: self.points.len(),
            tracked_count: self
                .points
                .iter()
                .filter(|point| matches!(point, MeasurementPoint::Tracked { .. }))
                .count(),
            unavailable_count,
            total_distance,
            segment_length,
            angle_degrees: angle.as_ref().map(|angle| angle.degrees),
            overlay: view
                .and_then(|(node, layout)| Self::overlay(node, layout, &positions, angle.as_ref())),
            message: None,
        }
    }

    fn overlay(
        node: &Node,
        layout: &LayoutNode,
        positions: &[Option<Point3D>],
        angle: Option<&MeasuredAngle>,
    ) -> Option<MeasurementOverlay> {
        let bounds = layout.bounds;
        let clip = layout.clip_rect(bounds);
        let local = |x: f32, y: f32| {
            Point2D::new(
                Length(f64::from(x - bounds.x)),
                Length(f64::from(y - bounds.y)),
            )
        };
        let view = SceneInputView::for_view(node, [bounds.width.into(), bounds.height.into()])?;
        let clipping = [
            local(clip.x, clip.y),
            local(clip.x + clip.width, clip.y + clip.height),
        ];
        let mut paths = positions
            .split(Option::is_none)
            .filter(|run| !run.is_empty())
            .filter_map(|run| {
                let run: Vec<_> = run.iter().flatten().copied().collect();
                view.project_polyline(&run, clipping)
            });
        let mut path = paths.next()?;
        for run in paths {
            path.markers.extend(run.markers);
            path.segments.extend(run.segments);
        }
        let project = |p: Point2D| {
            let point = layout.map_to_window(Point {
                x: bounds.x + p.x.0 as f32,
                y: bounds.y + p.y.0 as f32,
            });
            [point.x, point.y]
        };
        let [min, max] = path.clip;
        let corners = [
            min,
            Point2D::new(max.x, min.y),
            max,
            Point2D::new(min.x, max.y),
        ];
        let angle_arc = angle
            .and_then(MeasuredAngle::arc)
            .and_then(|arc| view.project_polyline(&arc, path.clip))
            .map(|arc| {
                arc.segments
                    .into_iter()
                    .map(|pair| pair.map(project))
                    .collect()
            })
            .unwrap_or_default();
        Some(MeasurementOverlay {
            clip: corners.map(project),
            markers: path.markers.into_iter().map(project).collect(),
            segments: path
                .segments
                .into_iter()
                .map(|pair| pair.map(project))
                .collect(),
            angle_arc,
        })
    }
}

fn distance(a: Point3D, b: Point3D) -> f64 {
    (a.x - b.x).hypot((a.y - b.y).hypot(a.z - b.z))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_layout::{FrameCache, Size, TextMeasurer};

    struct Text;

    impl TextMeasurer for Text {
        fn measure(&mut self, text: &str, size: f32, max_width: f32) -> Size {
            Size::new((text.len() as f32 * size * 0.5).min(max_width), size)
        }
    }

    #[test]
    fn reload_keeps_world_points_and_recovers_matching_triangles()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
export component Probe inherits Window {
    width: 240px; height: 160px;
    view := SceneView3D {
        width: 240px; height: 160px; camera: "eye";
        eye := Camera3D { position: Point3D.new(0, 0, 6); orthographic-height: 4; }
        left := Model3D { mesh: "primitive:box"; position: Point3D.new(-1, 0, 0); }
        right := Model3D { mesh: "primitive:box"; position: Point3D.new(1, 0, 0); }
    }
}
"#;
        let render = |source: &str| -> Result<_, Box<dyn std::error::Error>> {
            let preview = xrack_compiler::prepare_preview(
                source,
                "reload-measure-test.xr",
                Default::default(),
            )?;
            let app = xrack_interpreter::Program::from_module(&preview.module)?.create("Probe")?;
            let size = Size::new(240.0, 160.0);
            let frame = FrameCache::default().prepare(
                app.try_render()?,
                size,
                &Default::default(),
                |scene| {
                    let layout = xrack_layout::layout(&scene, size, &mut Text);
                    (scene, layout)
                },
            );
            Ok((app, frame))
        };
        let (_old_app, original) = render(source)?;
        let mut measure = SceneMeasurement::default();
        let first = measure.edit(
            MeasureAction::Follow(Point { x: 80.0, y: 80.0 }),
            Some(&original),
        );
        assert_eq!(first.tracked_count, 1, "{first:?}");
        let initial = measure.edit(
            MeasureAction::Add(Point { x: 160.0, y: 80.0 }),
            Some(&original),
        );
        assert_eq!(
            (initial.point_count, initial.unavailable_count),
            (2, 0),
            "{initial:?}"
        );
        assert!(
            (initial
                .total_distance
                .ok_or("missing initial measurement")?
                - 2.0)
                .abs()
                < 1e-6
        );

        let updated = source
            .replace("view :=", "new-sibling := Rectangle {}\n    view :=")
            .replace("Point3D.new(-1, 0, 0)", "Point3D.new(-0.5, 0.5, 0.4)")
            .replace("Point3D.new(1, 0, 0)", "Point3D.new(1.7, 0, 0)");
        let (_new_app, next) = render(&updated)?;
        let rematched = measure.reloaded(Some(&next));
        let moved = rematched.readout(Some(&next));
        let expected = 1.5_f64.hypot(0.5_f64.hypot(0.4));
        assert!((moved.total_distance.ok_or("lost tracked measurement")? - expected).abs() < 1e-6);
        assert_eq!(
            moved.overlay.ok_or("missing reloaded overlay")?.markers,
            [[100.0, 60.0], [160.0, 80.0]]
        );
        assert_eq!(
            measure.readout(Some(&original)).total_distance,
            initial.total_distance
        );

        let (_changed_mesh_app, different_mesh) =
            render(&updated.replacen("primitive:box", "primitive:sphere", 1))?;
        let unavailable = rematched.reloaded(Some(&different_mesh));
        let missing = unavailable.readout(Some(&different_mesh));
        assert_eq!(
            (
                missing.point_count,
                missing.tracked_count,
                missing.unavailable_count
            ),
            (2, 1, 1)
        );
        assert!(missing.total_distance.is_none());
        let remaining = missing.overlay.ok_or("lost fixed point")?;
        assert_eq!(remaining.markers, [[160.0, 80.0]]);
        assert!(remaining.segments.is_empty());

        let (_renamed_app, renamed) = render(&updated.replace("view :=", "other-view :="))?;
        let mut without_view = unavailable.reloaded(Some(&renamed));
        let missing = without_view.readout(Some(&renamed));
        assert!(missing.overlay.is_none());
        assert_eq!(missing.point_count, 2);
        let blocked = without_view.edit(
            MeasureAction::Add(Point { x: 100.0, y: 60.0 }),
            Some(&renamed),
        );
        assert!(blocked.message.is_some());
        assert_eq!(blocked.point_count, 2);

        let (_recovered_app, recovered) = render(&updated)?;
        let reading = without_view
            .reloaded(Some(&recovered))
            .readout(Some(&recovered));
        assert_eq!(reading.total_distance, moved.total_distance);
        assert_eq!(reading.unavailable_count, 0);
        Ok(())
    }

    #[test]
    fn tracked_measurement_survives_plain_instance_reorders_and_temporary_removal()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
struct Placement { position: point3d }
export component Probe inherits Window {
    width: 240px; height: 160px;
    in-out property <bool> shown: true;
    in-out property <[Placement]> rows: [
        Placement { position: Point3D.new(-1, 0, 0) },
        Placement { position: Point3D.new(1, 0, 0) },
    ];
    callback reorder() => { Model.move(root.rows, 0, 1); }
    callback move-picked() => { Model.set(root.rows, 1, Placement { position: Point3D.new(-0.5, 0.5, 0.4) }); }
    callback replace-picked() => {
        Model.remove(root.rows, 1);
        Model.append(root.rows, Placement { position: Point3D.new(-0.5, 0.5, 0.4) });
    }
    view := SceneView3D {
        width: 240px; height: 160px; camera: "eye";
        eye := Camera3D { position: Point3D.new(0, 0, 6); orthographic-height: 4; }
        copies := Model3D {
            mesh: "primitive:box"; visible <- root.shown;
            instance-table <- Scene3D.instance-table(root.rows);
        }
    }
}
"#;
        let preview = xrack_compiler::prepare_preview(
            source,
            "tracked-instance-measure.xr",
            Default::default(),
        )?;
        let app = xrack_interpreter::Program::from_module(&preview.module)?.create("Probe")?;
        let size = Size::new(240.0, 160.0);
        let mut cache = FrameCache::default();
        let mut render = || -> Result<_, Box<dyn std::error::Error>> {
            Ok(
                cache.prepare(app.try_render()?, size, &Default::default(), |scene| {
                    let layout = xrack_layout::layout(&scene, size, &mut Text);
                    (scene, layout)
                }),
            )
        };

        let mut measure = SceneMeasurement::default();
        let frame = render()?;
        let start = measure.edit(
            MeasureAction::Follow(Point { x: 80.0, y: 80.0 }),
            Some(&frame),
        );
        assert_eq!(start.tracked_count, 1, "{start:?}");
        let initial = measure.edit(
            MeasureAction::Add(Point { x: 160.0, y: 80.0 }),
            Some(&frame),
        );
        assert!((initial.total_distance.ok_or("missing initial distance")? - 2.0).abs() < 1e-6);
        let initial_overlay = initial.overlay.ok_or("missing initial overlay")?;
        app.invoke("reorder", &[])?;
        let reordered = measure.readout(Some(&render()?));
        assert_eq!(
            reordered.overlay.ok_or("lost reordered point")?.markers,
            initial_overlay.markers
        );

        app.invoke("move-picked", &[])?;
        let moved = measure.readout(Some(&render()?));
        let new_distance = 1.5_f64.hypot(0.5_f64.hypot(0.4));
        assert!((moved.total_distance.ok_or("lost moved point")? - new_distance).abs() < 1e-6);
        let moved_overlay = moved.overlay.ok_or("missing moved overlay")?;
        assert_eq!(moved_overlay.markers, vec![[100.0, 60.0], [160.0, 80.0]]);

        app.set("shown", xrack_runtime::Value::Bool(false))?;
        let hidden = measure.readout(Some(&render()?));
        assert_eq!(hidden.unavailable_count, 1);
        assert!(hidden.total_distance.is_none() && hidden.segment_length.is_none());
        let remaining = hidden.overlay.ok_or("lost fixed point")?;
        assert_eq!(remaining.markers, vec![[160.0, 80.0]]);
        assert!(remaining.segments.is_empty());
        app.set("shown", xrack_runtime::Value::Bool(true))?;
        let returned = measure.readout(Some(&render()?));
        assert_eq!(returned.total_distance, moved.total_distance);
        let recreated =
            xrack_interpreter::Program::from_module(&preview.module)?.create("Probe")?;
        let mut recreated_cache = FrameCache::default();
        let mut render_recreated = || -> Result<_, Box<dyn std::error::Error>> {
            Ok(recreated_cache.prepare(
                recreated.try_render()?,
                size,
                &Default::default(),
                |scene| {
                    let layout = xrack_layout::layout(&scene, size, &mut Text);
                    (scene, layout)
                },
            ))
        };
        let frame = render_recreated()?;
        let fresh = measure.reloaded(Some(&frame)).readout(Some(&frame));
        assert_eq!(
            fresh.unavailable_count, 1,
            "a new table has different instance keys"
        );

        recreated.set("rows", app.get("rows")?)?;
        let frame = render_recreated()?;
        let shared = measure.reloaded(Some(&frame)).readout(Some(&frame));
        assert_eq!(shared.unavailable_count, 0);
        assert_eq!(shared.total_distance, moved.total_distance);

        app.invoke("replace-picked", &[])?;
        let replaced = measure.readout(Some(&render()?));
        assert_eq!(replaced.unavailable_count, 1);
        assert!(replaced.total_distance.is_none());
        Ok(())
    }

    #[test]
    fn scene_measurement_reprojects_one_view_and_rejects_cross_view_points()
    -> Result<(), Box<dyn std::error::Error>> {
        let source = r#"
export component Probe inherits Window {
    width: 410px; height: 180px;
    left := SceneView3D {
        x: 14px; y: 10px; width: 180px; height: 140px; camera: "left-eye";
        left-eye := Camera3D { position: Point3D.new(0, 0, 6); orthographic-height: 4; }
        left-subject := Model3D { mesh: "primitive:box"; scale: Vector3D.new(3, 2, 0.2); }
    }
    right := SceneView3D {
        x: 214px; y: 10px; width: 180px; height: 140px; camera: "right-eye";
        right-eye := Camera3D { position: Point3D.new(0, 0, 6); orthographic-height: 4; }
        right-subject := Model3D { mesh: "primitive:box"; scale: Vector3D.new(3, 2, 0.2); }
    }
}
"#;
        let preview =
            xrack_compiler::prepare_preview(source, "measure-preview-test.xr", Default::default())?;
        let app = xrack_interpreter::Program::from_module(&preview.module)?.create("Probe")?;
        let size = Size::new(410.0, 180.0);
        let mut frame =
            FrameCache::default().prepare(app.try_render()?, size, &Default::default(), |scene| {
                let layout = xrack_layout::layout(&scene, size, &mut Text);
                (scene, layout)
            });
        let mut measure = SceneMeasurement::default();
        let first = Point { x: 84.0, y: 80.0 };
        let second = Point { x: 124.0, y: 80.0 };
        let blank = Point { x: 17.0, y: 16.0 };
        let other = Point { x: 294.0, y: 80.0 };
        assert!(
            measure
                .edit(MeasureAction::Add(blank), Some(&frame))
                .message
                .is_some()
        );
        assert_eq!(
            measure
                .edit(MeasureAction::Add(first), Some(&frame))
                .point_count,
            1
        );
        assert!(
            measure
                .edit(MeasureAction::Add(first), Some(&frame))
                .message
                .is_some()
        );
        let two = measure.edit(MeasureAction::Add(second), Some(&frame));
        assert_eq!(two.point_count, 2);
        assert!(two.angle_degrees.is_none());
        assert!((two.total_distance.ok_or("missing measured distance")? - 8.0 / 7.0).abs() < 1e-6);
        let line = two.overlay.ok_or("missing measurement projection")?;
        assert_eq!(line.markers.len(), 2);
        for (marker, target) in line.markers.iter().zip([first, second]) {
            assert!((marker[0] - target.x).abs() < 0.001 && (marker[1] - target.y).abs() < 0.001);
        }
        assert_eq!(line.segments, vec![[line.markers[0], line.markers[1]]]);
        let blocked = measure.edit(MeasureAction::Add(other), Some(&frame));
        assert_eq!(blocked.point_count, 2);
        assert!(blocked.message.is_some());
        let corner = measure.edit(
            MeasureAction::Add(Point { x: 124.0, y: 110.0 }),
            Some(&frame),
        );
        assert_eq!(corner.point_count, 3);
        assert!((corner.angle_degrees.ok_or("missing angle")? - 90.0).abs() < 1e-5);
        let arc = corner.overlay.ok_or("missing angle overlay")?.angle_arc;
        assert!(!arc.is_empty());

        let target = measure
            .viewport
            .as_ref()
            .ok_or("missing measurement viewport")?;
        let bounds = xrack_runtime::Bounds3D::new(
            Point3D::new(-1.0, -0.7, -0.2),
            Point3D::new(1.0, 0.7, 0.2),
        );
        assert!(frame.apply_preview_camera_fit(target, bounds, Default::default()));
        let moved = measure.readout(Some(&frame));
        assert_eq!(moved.total_distance, corner.total_distance);
        assert_eq!(moved.angle_degrees, corner.angle_degrees);
        let moved_overlay = moved
            .overlay
            .ok_or("missing moved measurement projection")?;
        assert_ne!(moved_overlay.segments, line.segments);
        assert_eq!(moved_overlay.angle_arc.len(), arc.len());
        assert_ne!(moved_overlay.angle_arc, arc);
        let undone = measure.edit(MeasureAction::Undo, Some(&frame));
        assert_eq!(undone.point_count, 2);
        assert!(undone.angle_degrees.is_none());
        let undone = measure.edit(MeasureAction::Undo, Some(&frame));
        assert_eq!(undone.point_count, 1);
        assert_eq!(undone.total_distance, Some(0.0));
        let cleared = measure.edit(MeasureAction::Clear, Some(&frame));
        assert_eq!(cleared.point_count, 0);
        assert!(cleared.overlay.is_none());
        assert_eq!(
            measure
                .edit(MeasureAction::Add(other), Some(&frame))
                .point_count,
            1
        );
        Ok(())
    }
}

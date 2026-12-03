use super::canvas_path_number::{
    may_need_exact_coordinates, path_number_remainder, write_path_number,
};
use super::visual_transform::ScaledLinearInverse;
use crate::{Length, Point2D, Transform2D, Vector2D};
use lyon_tessellation::{
    FillOptions, FillRule, FillTessellator,
    geom::{CubicBezierSegment, Point, QuadraticBezierSegment, Vector, point, vector},
    geometry_builder::{BuffersBuilder, Positions, VertexBuffers},
    path::Path,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::{self, Write},
};
use svgtypes::{PathParser, PathSegment, SimplePathSegment};

/// Build a circular SVG path from angles measured clockwise in degrees.
pub fn canvas_arc(
    center: Point2D,
    radius: Length,
    start: f64,
    end: f64,
    clockwise: bool,
    join: bool,
) -> String {
    let center = point(center.x.0, center.y.0);
    let r = radius.0;
    // An arc is authored in local coordinates. It can have large finite
    // coordinates and still fit in the Canvas after applying its transform.
    if !center.is_finite() || !r.is_finite() || r < 0.0 || !start.is_finite() || !end.is_finite() {
        return String::new();
    }
    let direction = if clockwise { 1.0 } else { -1.0 };
    let difference = (end - start) * direction;
    let sweep = if difference >= 360.0 {
        360.0
    } else {
        ((end.rem_euclid(360.0) - start.rem_euclid(360.0)) * direction).rem_euclid(360.0)
    };
    let angle = start.rem_euclid(360.0).to_radians();
    let (sin, cos) = angle.sin_cos();
    let radial = vector(cos, sin);
    let command = if join { 'L' } else { 'M' };
    let mut result = String::new();
    if write_arc_start(&mut result, command, center, radial * r).is_err() {
        return String::new();
    }
    if r == 0.0 || sweep == 0.0 {
        return result;
    }
    let delta = sweep.to_radians() * direction;
    let end = if sweep == 360.0 {
        vector(0.0, 0.0)
    } else {
        circle_displacement(radial, delta) * r
    };
    if append_circle_curves(&mut result, radial, r, delta, end) {
        result
    } else {
        String::new()
    }
}

/// Continue an existing subpath with the tangent arc through a corner.
pub fn canvas_tangent_arc(
    current: Point2D,
    corner: Point2D,
    next: Point2D,
    radius: Length,
) -> String {
    let point_of = |p: Point2D| point(p.x.0, p.y.0);
    let p = point_of(current);
    let c = point_of(corner);
    let n = point_of(next);
    let r = radius.0;
    if !p.is_finite() || !c.is_finite() || !n.is_finite() || !r.is_finite() || r < 0.0 {
        return String::new();
    }
    let u = p - c;
    let v = n - c;
    let fallback = || format!(" L {} {}", c.x, c.y);
    let u_length = u.x.hypot(u.y);
    let v_length = v.x.hypot(v.y);
    if r == 0.0 || u_length == 0.0 || v_length == 0.0 {
        return fallback();
    }
    if !u_length.is_finite() || !v_length.is_finite() {
        return String::new();
    }
    let u = u / u_length;
    let v = v / v_length;
    let cross = u.cross(v);
    if cross.abs() <= 1e-12 {
        return fallback();
    }
    let distance = r * (1.0 + u.dot(v).clamp(-1.0, 1.0)) / cross.abs();
    let first = u * distance;
    let last = v * distance;
    if !first.is_finite() || !last.is_finite() {
        return String::new();
    }
    let direction = -cross.signum();
    let radial = vector(-u.y * direction, u.x * direction);
    let sweep = cross.abs().atan2(-u.dot(v)) * direction;
    let mut result = String::new();
    if write_arc_start(&mut result, 'L', c, first).is_err() {
        return String::new();
    }
    if append_circle_curves(&mut result, radial, r, sweep, last - first) {
        result
    } else {
        String::new()
    }
}

fn write_arc_start(
    output: &mut String,
    command: char,
    origin: Point<f64>,
    offset: Vector<f64>,
) -> fmt::Result {
    let x = PathCoordinate::absolute(origin.x).shifted(offset.x);
    let y = PathCoordinate::absolute(origin.y).shifted(offset.y);
    if !x.value.is_finite() || !y.value.is_finite() {
        return Err(fmt::Error);
    }
    write!(output, " {command} ")?;
    write_path_number(output, x.value, x.remainder)?;
    output.push(' ');
    write_path_number(output, y.value, y.remainder)
}

fn circle_displacement(radial: Vector<f64>, angle: f64) -> Vector<f64> {
    // Use cos(angle) - 1 without cancellation at shallow sweeps.
    radial * (-2.0 * (angle * 0.5).sin().powi(2)) + vector(-radial.y, radial.x) * angle.sin()
}

fn append_circle_curves(
    output: &mut String,
    radial: Vector<f64>,
    radius: f64,
    sweep: f64,
    last: Vector<f64>,
) -> bool {
    // An angular subdivision keeps the approximation independent of local
    // units. Keep curve coordinates relative to the preceding endpoint.
    let count = (sweep.abs() / (std::f64::consts::PI / 12.0)).ceil() as u32;
    let step = sweep / f64::from(count);
    let handle = ((4.0 / 3.0) * (step * 0.25).tan()) * radius;
    let tangent = |radial: Vector<f64>| vector(-radial.y, radial.x);
    let mut previous = PathPoint::default();
    let mut previous_tangent = tangent(radial);
    for index in 1..=count {
        let angle = step * f64::from(index);
        let (sin, cos) = angle.sin_cos();
        let direction = tangent(radial * cos + tangent(radial) * sin);
        let end = if index == count {
            last
        } else {
            circle_displacement(radial, angle) * radius
        };
        let [dx, dy] = PathPoint::default()
            .position(true, end.x, end.y)
            .difference(previous);
        let advance = vector(dx, dy);
        let a = previous_tangent * handle;
        let b = advance - direction * handle;
        if !a.is_finite()
            || !b.is_finite()
            || !advance.is_finite()
            || write!(output, " c {} {} {} {} {dx} {dy}", a.x, a.y, b.x, b.y).is_err()
        {
            return false;
        }
        previous = previous.position(false, dx, dy);
        previous_tangent = direction;
    }
    true
}

/// Freeze an SVG path in the coordinate space of the supplied transform.
pub fn canvas_transform_path(commands: &str, transform: Transform2D) -> String {
    write_canvas_path(canvas_path_segments(commands, transform))
}

/// Transform absolute segments that continue the caller's current subpath.
#[doc(hidden)]
pub fn canvas_transform_path_continuation(commands: &str, transform: Transform2D) -> String {
    // The SVG parser expects a move. The caller owns the real starting
    // point, so only emit the transformed continuation.
    let path = format!("M 0 0 {commands}");
    write_canvas_path(canvas_path_segments(&path, transform).skip(1))
}

fn write_canvas_path(
    segments: impl Iterator<Item = Result<SimplePathSegment, svgtypes::Error>>,
) -> String {
    let build = || {
        let mut output = String::new();
        for segment in segments {
            let (opcode, points, count) = segment_coordinates(segment.ok()?);
            write!(output, " {opcode}").ok()?;
            for [x, y] in points.into_iter().take(count) {
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                output.push(' ');
                write_path_number(&mut output, x, 0.0).ok()?;
                output.push(' ');
                write_path_number(&mut output, y, 0.0).ok()?;
            }
        }
        Some(output)
    };
    build().unwrap_or_default()
}

// Retain the part of a relative displacement that would be rounded away at
// a distant SVG origin. It can become visible after the affine transform.
#[derive(Clone, Copy, Default)]
struct PathCoordinate {
    value: f64,
    remainder: f64,
}

impl PathCoordinate {
    fn absolute(value: f64) -> Self {
        Self {
            value,
            remainder: 0.0,
        }
    }

    fn shifted(self, delta: f64) -> Self {
        let (value, error) = sum_with_error(self.value, delta);
        let (value, remainder) = sum_with_error(value, self.remainder + error);
        Self { value, remainder }
    }

    fn apply_command(self, absolute: bool, value: f64, remainder: f64) -> Self {
        if absolute {
            Self { value, remainder }
        } else if remainder == 0.0 {
            self.shifted(value)
        } else {
            self.shifted(value).shifted(remainder)
        }
    }

    fn difference(self, other: Self) -> f64 {
        let (difference, error) = sum_with_error(self.value, -other.value);
        difference + (error + (self.remainder - other.remainder))
    }
}

fn sum_with_error(left: f64, right: f64) -> (f64, f64) {
    let sum = left + right;
    if !sum.is_finite() {
        return (sum, 0.0);
    }
    let rounded_right = sum - left;
    (
        sum,
        (left - (sum - rounded_right)) + (right - rounded_right),
    )
}

#[derive(Clone, Copy, Default)]
struct PathPoint {
    x: PathCoordinate,
    y: PathCoordinate,
}

impl PathPoint {
    fn position(self, absolute: bool, x: f64, y: f64) -> Self {
        if absolute {
            Self {
                x: PathCoordinate::absolute(x),
                y: PathCoordinate::absolute(y),
            }
        } else {
            Self {
                x: self.x.shifted(x),
                y: self.y.shifted(y),
            }
        }
    }

    fn difference(self, other: Self) -> [f64; 2] {
        [self.x.difference(other.x), self.y.difference(other.y)]
    }

    fn reflected_control(self, control: Self) -> Self {
        let [x, y] = self.difference(control);
        self.position(false, x, y)
    }

    fn mapped(self, transform: Transform2D) -> [f64; 2] {
        let point = transform.map_point(Point2D::new(Length(self.x.value), Length(self.y.value)));
        if self.x.remainder == 0.0 && self.y.remainder == 0.0 {
            return [point.x.0, point.y.0];
        }
        let remainder = transform.map_vector(Vector2D::new(
            Length(self.x.remainder),
            Length(self.y.remainder),
        ));
        [point.x.0 + remainder.x.0, point.y.0 + remainder.y.0]
    }
}

/// Rectangle edges keep the authored origin and the edge displacement
/// separate until they are mapped to drawing coordinates.
#[derive(Clone, Copy)]
pub(super) struct CanvasRectangle {
    min: PathPoint,
    max: PathPoint,
    size: [f64; 2],
}

impl CanvasRectangle {
    pub(super) fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        let x = PathCoordinate::absolute(x);
        let y = PathCoordinate::absolute(y);
        let [left, right] = if width < 0.0 {
            [x.shifted(width), x]
        } else {
            [x, x.shifted(width)]
        };
        let [top, bottom] = if height < 0.0 {
            [y.shifted(height), y]
        } else {
            [y, y.shifted(height)]
        };
        Self {
            min: PathPoint { x: left, y: top },
            max: PathPoint {
                x: right,
                y: bottom,
            },
            size: [width.abs(), height.abs()],
        }
    }

    pub(super) fn relative_bounds(self, origin: Point2D) -> [f64; 4] {
        let origin = PathPoint::default().position(true, origin.x.0, origin.y.0);
        let [x, y] = self.min.difference(origin);
        [x, y, self.size[0], self.size[1]]
    }

    /// The original brush rectangle before the outline is projected.
    pub(super) fn projected_brush_box(self, transform: Transform2D) -> (Transform2D, [f64; 2]) {
        let [a, b, c, d, _, _] = transform.coefficients();
        let [x, y] = self.min.mapped(transform);
        (
            Transform2D::from_coefficients([a, b, c, d, x, y]),
            self.size,
        )
    }

    pub(super) fn border_inner(self, width: f64, radius: f64) -> Option<(Self, f64)> {
        let limit = self.size[0].min(self.size[1]);
        let width = width.min(limit);
        (limit > 2.0 * width).then(|| {
            let radius = radius.max(0.0).min(limit * 0.5);
            (self.inset(width), (radius - width).max(0.0))
        })
    }

    fn inset(self, border: f64) -> Self {
        Self {
            min: self.min.position(false, border, border),
            max: self.max.position(false, -border, -border),
            size: self.size.map(|extent| extent - 2.0 * border),
        }
    }

    pub(super) fn raster_origin(self, transform: Transform2D) -> Option<Point2D> {
        let [left, top] = [self.min.x, self.min.y];
        let [right, bottom] = [self.max.x, self.max.y];
        let corners = [
            self.min,
            PathPoint { x: right, y: top },
            self.max,
            PathPoint { x: left, y: bottom },
        ]
        .map(|corner| corner.mapped(transform));
        if !corners.iter().flatten().copied().all(f64::is_finite) {
            return None;
        }
        let mut min = corners[0];
        let mut max = corners[0];
        for [x, y] in corners {
            min = [min[0].min(x), min[1].min(y)];
            max = [max[0].max(x), max[1].max(y)];
        }
        visible_canvas_origin(min, max, transform)
    }

    pub(super) fn path(self, origin: Point2D, unit: f64, radius: f64, cubic: bool) -> String {
        let origin = PathPoint::default().position(true, origin.x.0, origin.y.0);
        self.write_outline(radius, cubic, |point| {
            point.difference(origin).map(|value| value * unit)
        })
    }

    pub(super) fn inscribed_ellipse_path(self, origin: Point2D, unit: f64) -> String {
        let [x, y, width, height] = self.relative_bounds(origin).map(|value| value * unit);
        if width <= 0.0 || height <= 0.0 || ![x, y, width, height].into_iter().all(f64::is_finite) {
            return String::new();
        }
        let [rx, ry] = [width * 0.5, height * 0.5];
        let midpoint = PathCoordinate::absolute(y).shifted(ry);
        let mut path = String::from("M ");
        // Keep the displacement to the left midpoint in the SVG number
        // without introducing an extra empty contour.
        let result = (|| -> fmt::Result {
            write_path_number(&mut path, x, 0.0)?;
            path.push(' ');
            write_path_number(&mut path, midpoint.value, midpoint.remainder)?;
            write!(
                path,
                " a {rx} {ry} 0 1 0 {width} 0 a {rx} {ry} 0 1 0 {} 0 Z",
                -width
            )
        })();
        if result.is_ok() { path } else { String::new() }
    }

    pub(super) fn transformed_path(
        self,
        transform: Transform2D,
        radius: f64,
        cubic: bool,
    ) -> String {
        self.write_outline(radius, cubic, |point| point.mapped(transform))
    }

    fn write_outline(
        self,
        radius: f64,
        cubic: bool,
        project: impl Fn(PathPoint) -> [f64; 2],
    ) -> String {
        let [left, top] = [self.min.x, self.min.y];
        let [right, bottom] = [self.max.x, self.max.y];
        let map = |x, y| project(PathPoint { x, y });
        let move_to = |x, y| {
            let [x, y] = map(x, y);
            SimplePathSegment::MoveTo { x, y }
        };
        let line_to = |x, y| {
            let [x, y] = map(x, y);
            SimplePathSegment::LineTo { x, y }
        };
        let radius = radius.max(0.0).min(self.size[0].min(self.size[1]) * 0.5);
        if radius == 0.0 {
            return write_canvas_path(
                [
                    move_to(left, top),
                    line_to(right, top),
                    line_to(right, bottom),
                    line_to(left, bottom),
                    SimplePathSegment::ClosePath,
                ]
                .into_iter()
                .map(Ok),
            );
        }

        // The inset rectangle uses the same cubic quarter circle as the
        // native renderer. Explicit path paint keeps its quadratic corners.
        let point = |x, y| PathPoint { x, y };
        let corner = |quadratic: PathPoint, a: PathPoint, b: PathPoint, end: PathPoint| {
            let [x, y] = map(end.x, end.y);
            if cubic {
                let [x1, y1] = map(a.x, a.y);
                let [x2, y2] = map(b.x, b.y);
                SimplePathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                }
            } else {
                let [x1, y1] = map(quadratic.x, quadratic.y);
                SimplePathSegment::Quadratic { x1, y1, x, y }
            }
        };
        let inner_left = left.shifted(radius);
        let inner_right = right.shifted(-radius);
        let inner_top = top.shifted(radius);
        let inner_bottom = bottom.shifted(-radius);
        let handle = radius * f64::from(0.552_284_8_f32);
        write_canvas_path(
            [
                move_to(inner_left, top),
                line_to(inner_right, top),
                corner(
                    point(right, top),
                    point(inner_right.shifted(handle), top),
                    point(right, inner_top.shifted(-handle)),
                    point(right, inner_top),
                ),
                line_to(right, inner_bottom),
                corner(
                    point(right, bottom),
                    point(right, inner_bottom.shifted(handle)),
                    point(inner_right.shifted(handle), bottom),
                    point(inner_right, bottom),
                ),
                line_to(inner_left, bottom),
                corner(
                    point(left, bottom),
                    point(inner_left.shifted(-handle), bottom),
                    point(left, inner_bottom.shifted(handle)),
                    point(left, inner_bottom),
                ),
                line_to(left, inner_top),
                corner(
                    point(left, top),
                    point(left, inner_top.shifted(-handle)),
                    point(inner_left.shifted(-handle), top),
                    point(inner_left, top),
                ),
                SimplePathSegment::ClosePath,
            ]
            .into_iter()
            .map(Ok),
        )
    }
}

pub(super) fn canvas_line_path([from, to]: [Point2D; 2], origin: Point2D, unit: f64) -> String {
    let map = |point: Point2D| {
        [
            (point.x.0 - origin.x.0) * unit,
            (point.y.0 - origin.y.0) * unit,
        ]
    };
    let [x0, y0] = map(from);
    let [x1, y1] = map(to);
    write_canvas_path(
        [
            SimplePathSegment::MoveTo { x: x0, y: y0 },
            SimplePathSegment::LineTo { x: x1, y: y1 },
        ]
        .into_iter()
        .map(Ok),
    )
}

pub(super) fn canvas_straight_path(commands: &str) -> Option<[Point2D; 2]> {
    let mut segments = canvas_path_segments(commands, Transform2D::IDENTITY);
    let Some(Ok(SimplePathSegment::MoveTo { x: x0, y: y0 })) = segments.next() else {
        return None;
    };
    let Some(Ok(SimplePathSegment::LineTo { x: x1, y: y1 })) = segments.next() else {
        return None;
    };
    segments.next().is_none().then_some([
        Point2D::new(Length(x0), Length(y0)),
        Point2D::new(Length(x1), Length(y1)),
    ])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ProjectedCanvasPen {
    to_canvas: Transform2D,
    to_metric: ScaledLinearInverse,
    transform: Transform2D,
    metric_unit: f64,
    half_width: f64,
    cap: usize,
}

impl ProjectedCanvasPen {
    pub(super) fn new(
        width: f64,
        cap: usize,
        transform: Transform2D,
        path_in_canvas_space: bool,
    ) -> Option<Self> {
        let (to_canvas, to_metric) = if path_in_canvas_space {
            (Transform2D::IDENTITY, transform.scaled_linear_inverse()?)
        } else {
            (
                transform,
                ScaledLinearInverse::Packed(Transform2D::IDENTITY),
            )
        };
        Some(Self {
            to_canvas,
            to_metric,
            transform,
            metric_unit: to_metric.unit(),
            half_width: width * 0.5,
            cap,
        })
    }

    fn position(self, value: Point<f64>) -> Point<f64> {
        let mapped = self
            .to_canvas
            .map_point(Point2D::new(Length(value.x), Length(value.y)));
        point(mapped.x.0, mapped.y.0)
    }

    fn metric(self, delta: Vector<f64>) -> Vector<f64> {
        let local = self
            .to_metric
            .map_vector(Vector2D::new(Length(delta.x), Length(delta.y)));
        vector(local.x.0, local.y.0)
    }

    fn measure(self, delta: Vector<f64>) -> Option<(Vector<f64>, f64)> {
        let local = self.metric(delta);
        let length = local.x.hypot(local.y);
        if !length.is_finite() {
            return None;
        }
        if length.is_normal() {
            return Some((local / length, length));
        }
        // A fixed metric unit can underflow on the well-conditioned axis
        // of a highly anisotropic pen. Preserve its direction for outlining.
        if let Some(direction) = self
            .to_metric
            .direction(Vector2D::new(Length(delta.x), Length(delta.y)))
        {
            return Some((
                vector(direction.x.0, direction.y.0),
                length.max(f64::from_bits(1)),
            ));
        }
        Some((vector(1.0, 0.0), 0.0))
    }

    fn frame(self, direction: Vector<f64>, use_tangent: bool) -> Option<ProjectedPenFrame> {
        let tangent = if use_tangent {
            project_pen_vector(self.transform, direction * self.half_width)
        } else {
            vector(0.0, 0.0)
        };
        let normal = project_pen_vector(
            self.transform,
            vector(-direction.y, direction.x) * self.half_width,
        );
        (tangent.is_finite() && normal.is_finite()).then_some(ProjectedPenFrame {
            tangent,
            normal,
            direction,
        })
    }

    fn line(self, from: Point<f64>, to: Point<f64>, has_join: bool) -> Option<ProjectedCanvasLine> {
        let (direction, length) = self.measure(to - from)?;
        let frame = self.frame(direction, has_join || self.cap != 0)?;
        let (start, end) = (self.position(from), self.position(to));
        (start.is_finite() && end.is_finite()).then_some(ProjectedCanvasLine {
            start,
            end,
            frames: [frame; 2],
            length,
            metric_unit: self.metric_unit,
            cap: self.cap,
            smooth_start: false,
        })
    }
}

fn project_pen_vector(transform: Transform2D, value: Vector<f64>) -> Vector<f64> {
    let mapped = transform.map_vector(Vector2D::new(Length(value.x), Length(value.y)));
    vector(mapped.x.0, mapped.y.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ProjectedPenFrame {
    tangent: Vector<f64>,
    normal: Vector<f64>,
    direction: Vector<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ProjectedCanvasLine {
    start: Point<f64>,
    end: Point<f64>,
    frames: [ProjectedPenFrame; 2],
    length: f64,
    metric_unit: f64,
    cap: usize,
    smooth_start: bool,
}

impl ProjectedCanvasLine {
    /// Freeze a straight pen stroke before the affine transform has to fit in f32.
    pub(super) fn new(
        [from, to]: [Point2D; 2],
        width: f64,
        cap: usize,
        transform: Transform2D,
        path_in_canvas_space: bool,
    ) -> Option<Self> {
        let pen = ProjectedCanvasPen::new(width, cap, transform, path_in_canvas_space)?;
        pen.line(point(from.x.0, from.y.0), point(to.x.0, to.y.0), false)
    }

    fn frame_at(&self, center: Point<f64>) -> ProjectedPenFrame {
        let [from, to] = self.frames;
        if from == to || center == self.start {
            from
        } else if center == self.end {
            to
        } else {
            let [start, end] = self.dominant_coordinates(self.end);
            let [_, at] = self.dominant_coordinates(center);
            let t = ((at - start) / (end - start)).clamp(0.0, 1.0);
            ProjectedPenFrame {
                tangent: from.tangent.lerp(to.tangent, t),
                normal: from.normal.lerp(to.normal, t),
                direction: from.direction.lerp(to.direction, t),
            }
        }
    }

    pub(super) fn solid_outline(&self) -> String {
        let mut segments = Vec::new();
        if self.length > 0.0 || self.cap == 1 {
            self.push_outline(self.start, self.end, &mut segments);
        }
        write_canvas_path(segments.into_iter().map(Ok))
    }

    pub(super) fn dashed(self, lengths: Vec<f64>, offset: f64) -> ProjectedCanvasDash {
        ProjectedCanvasDash::new(ProjectedDashGeometry::Line(self), lengths, offset)
    }

    fn push_outline(
        &self,
        start: Point<f64>,
        end: Point<f64>,
        segments: &mut Vec<SimplePathSegment>,
    ) {
        self.push_outline_with_caps(start, end, [self.cap; 2], segments);
    }

    fn push_outline_with_caps(
        &self,
        mut start: Point<f64>,
        mut end: Point<f64>,
        [start_cap, end_cap]: [usize; 2],
        segments: &mut Vec<SimplePathSegment>,
    ) {
        let from = self.frame_at(start);
        let to = self.frame_at(end);
        if start_cap == 2 {
            start -= from.tangent;
        }
        if end_cap == 2 {
            end += to.tangent;
        }
        let a = start - from.normal;
        segments.push(SimplePathSegment::MoveTo { x: a.x, y: a.y });
        for (center, normal, tangent, cap) in [
            (end, to.normal, to.tangent, end_cap),
            (start, -from.normal, -from.tangent, start_cap),
        ] {
            let p = center - normal;
            let q = center + normal;
            segments.push(SimplePathSegment::LineTo { x: p.x, y: p.y });
            if cap == 1 {
                push_projected_pen_arc(
                    center,
                    -normal,
                    tangent,
                    normal,
                    std::f64::consts::PI,
                    segments,
                );
            } else {
                segments.push(SimplePathSegment::LineTo { x: q.x, y: q.y });
            }
        }
        segments.push(SimplePathSegment::ClosePath);
    }
}

fn push_projected_pen_arc(
    center: Point<f64>,
    radial: Vector<f64>,
    tangent: Vector<f64>,
    end: Vector<f64>,
    sweep: f64,
    segments: &mut Vec<SimplePathSegment>,
) {
    let step = sweep * 0.5;
    let handle = (4.0 / 3.0) * (step * 0.25).tan();
    let (sin, cos) = if sweep == std::f64::consts::PI {
        (1.0, 0.0)
    } else {
        step.sin_cos()
    };
    let mid = radial * cos + tangent * sin;
    let mid_tangent = tangent * cos - radial * sin;
    let end_tangent = if sweep == std::f64::consts::PI {
        -tangent
    } else {
        let (sin, cos) = sweep.sin_cos();
        tangent * cos - radial * sin
    };
    for (from, from_tangent, to, to_tangent) in [
        (radial, tangent, mid, mid_tangent),
        (mid, mid_tangent, end, end_tangent),
    ] {
        let a = center + from + from_tangent * handle;
        let b = center + to - to_tangent * handle;
        let to = center + to;
        segments.push(SimplePathSegment::CurveTo {
            x1: a.x,
            y1: a.y,
            x2: b.x,
            y2: b.y,
            x: to.x,
            y: to.y,
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ProjectedCanvasPath {
    contours: Vec<ProjectedCanvasContour>,
    pen: ProjectedCanvasPen,
    join: usize,
    miter_limit: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct ProjectedCanvasContour {
    edges: Vec<ProjectedCanvasEdge>,
    closed: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum ProjectedCanvasEdge {
    Line(ProjectedCanvasLine),
    Quadratic([Point<f64>; 3]),
    Cubic([Point<f64>; 4]),
}

enum ProjectedStrokeSpan {
    Line(ProjectedCanvasLine),
    Hidden(f64),
}

impl ProjectedStrokeSpan {
    fn line(&self) -> Option<&ProjectedCanvasLine> {
        if let Self::Line(line) = self {
            Some(line)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
struct ProjectedCurveDash {
    period: f64,
    tolerance: f64,
}

impl ProjectedCanvasPath {
    pub(super) fn new(
        path: &str,
        pen: ProjectedCanvasPen,
        join: usize,
        miter_limit: f64,
    ) -> Option<Self> {
        let mut contours = Vec::new();
        let mut edges = Vec::new();
        let mut start = point(0.0, 0.0);
        let mut current = start;
        for segment in
            canvas_path_segments_with_draw_transform(path, Transform2D::IDENTITY, pen.to_canvas)
        {
            let closed = match segment.ok()? {
                SimplePathSegment::MoveTo { x, y } => {
                    start = point(x, y);
                    current = start;
                    false
                }
                SimplePathSegment::LineTo { x, y } => {
                    let end = point(x, y);
                    edges.push(ProjectedCanvasEdge::Line(pen.line(current, end, true)?));
                    current = end;
                    continue;
                }
                SimplePathSegment::Quadratic { x1, y1, x, y } => {
                    let end = point(x, y);
                    edges.push(ProjectedCanvasEdge::Quadratic([
                        current,
                        point(x1, y1),
                        end,
                    ]));
                    current = end;
                    continue;
                }
                SimplePathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    let end = point(x, y);
                    edges.push(ProjectedCanvasEdge::Cubic([
                        current,
                        point(x1, y1),
                        point(x2, y2),
                        end,
                    ]));
                    current = end;
                    continue;
                }
                SimplePathSegment::ClosePath => {
                    if current != start {
                        edges.push(ProjectedCanvasEdge::Line(pen.line(current, start, true)?));
                    }
                    current = start;
                    true
                }
            };
            if !edges.is_empty() {
                contours.push(ProjectedCanvasContour {
                    edges: std::mem::take(&mut edges),
                    closed,
                });
            }
        }
        if !edges.is_empty() {
            contours.push(ProjectedCanvasContour {
                edges,
                closed: false,
            });
        }
        Some(Self {
            contours,
            pen,
            join,
            miter_limit,
        })
    }

    fn visible_spans(
        &self,
        contour: &ProjectedCanvasContour,
        mut bounds: [f64; 4],
        dash: Option<ProjectedCurveDash>,
    ) -> Option<Vec<ProjectedStrokeSpan>> {
        let [a, b, c, d, _, _] = self.pen.transform.coefficients();
        let half = self.pen.half_width;
        let reach = if self.join == 0 {
            self.miter_limit.max(1.0)
        } else {
            1.0
        };
        let cap = if self.pen.cap == 2 {
            std::f64::consts::SQRT_2
        } else {
            1.0
        };
        let padding = [(a * half).hypot(c * half), (b * half).hypot(d * half)];
        for (axis, radius) in padding.into_iter().enumerate() {
            let padding = radius * reach.max(cap);
            bounds[axis] -= padding;
            bounds[axis + 2] += padding;
        }
        let outside = |positions: &[Point<f64>]| {
            positions.iter().all(|p| p.x < bounds[0])
                || positions.iter().all(|p| p.y < bounds[1])
                || positions.iter().all(|p| p.x > bounds[2])
                || positions.iter().all(|p| p.y > bounds[3])
        };
        let mut output = Vec::new();
        for edge in &contour.edges {
            match edge {
                ProjectedCanvasEdge::Line(line) => {
                    // Keep the established high-precision clipped line metric.
                    output.push(ProjectedStrokeSpan::Line(line.clone()));
                }
                ProjectedCanvasEdge::Quadratic(curve) => {
                    append_projected_curve(self.pen, *curve, dash, outside, &mut output)?;
                }
                ProjectedCanvasEdge::Cubic(curve) => {
                    append_projected_curve(self.pen, *curve, dash, outside, &mut output)?;
                }
            }
        }
        Some(output)
    }

    fn solid_outline(&self, bounds: [f64; 4]) -> Option<String> {
        let mut segments = Vec::new();
        for contour in &self.contours {
            push_projected_contour(
                self.visible_spans(contour, bounds, None)?,
                contour.closed,
                self.join,
                self.miter_limit,
                &mut segments,
            );
        }
        write_projected_stroke(segments, true)
    }

    pub(super) fn deferred(self, lengths: Vec<f64>, offset: f64) -> ProjectedCanvasDash {
        ProjectedCanvasDash::new(ProjectedDashGeometry::Path(self), lengths, offset)
    }
}

fn append_projected_curve<const N: usize>(
    pen: ProjectedCanvasPen,
    curve: [Point<f64>; N],
    dash: Option<ProjectedCurveDash>,
    outside: impl Fn(&[Point<f64>]) -> bool,
    spans: &mut Vec<ProjectedStrokeSpan>,
) -> Option<()> {
    const DEVICE_TOLERANCE: f64 = 1.0 / 64.0;
    const MAX_SPANS: usize = 65_536;

    let first = spans.len();
    let mut pending = vec![(curve, dash)];
    let mut budget = MAX_SPANS;
    while let Some((curve, dash)) = pending.pop() {
        budget = budget.checked_sub(1)?;
        let positions = curve.map(|point| pen.position(point));
        if !positions.iter().all(|point| point.is_finite()) {
            return None;
        }
        if outside(&positions) {
            let phase = if let Some(dash) = dash {
                let metric = curve.map(|point| {
                    let mapped = pen.metric(point.to_vector());
                    [mapped.x, mapped.y]
                });
                canvas_curve_length_mod(metric, dash.period).ok()?
            } else {
                0.0
            };
            spans.push(ProjectedStrokeSpan::Hidden(phase));
            continue;
        }
        let [start, end] = [positions[0], positions[N - 1]];
        let edge = end - start;
        let extent = edge.x.hypot(edge.y);
        let mut metric = [(vector(0.0, 0.0), 0.0); N];
        for (metric, edge) in metric.iter_mut().zip(curve.windows(2)) {
            *metric = pen.measure(edge[1] - edge[0])?;
        }
        let upper: f64 = metric.iter().map(|(_, length)| length).sum();
        let (_, length) = pen.measure(curve[N - 1] - curve[0])?;
        if !upper.is_finite() || !extent.is_finite() {
            return None;
        }
        if upper == 0.0 {
            continue;
        }

        let directions = metric
            .into_iter()
            .filter_map(|(direction, length)| (length > 0.0).then_some(direction));
        let from = pen.frame(directions.clone().next()?, true)?;
        let to = pen.frame(directions.clone().next_back()?, true)?;
        let small = positions.iter().all(|point| {
            let delta = *point - start;
            delta.x.hypot(delta.y) <= DEVICE_TOLERANCE
        });
        let flat = small
            || (extent > 0.0
                && positions.iter().all(|point| {
                    let chord = edge / extent;
                    let delta = *point - start;
                    let along = delta.dot(chord);
                    delta.cross(chord).abs() <= DEVICE_TOLERANCE
                        && along >= -DEVICE_TOLERANCE
                        && along <= extent + DEVICE_TOLERANCE
                }));
        let pen_flat = small
            || directions.clone().all(|direction| {
                pen.frame(direction, true).is_some_and(|frame| {
                    [
                        frame.normal - from.normal,
                        frame.normal - to.normal,
                        frame.tangent - from.tangent,
                        frame.tangent - to.tangent,
                    ]
                    .iter()
                    .all(|delta| delta.x.hypot(delta.y) <= DEVICE_TOLERANCE * 2.0)
                })
            });
        // Chord and control polygon bound the true arc length. Divide the
        // dash-error budget among the subdivisions, independently of zoom.
        let metric_flat = dash
            .is_none_or(|dash| upper - length <= dash.tolerance.max(upper * 16.0 * f64::EPSILON));
        if length > 0.0 && flat && pen_flat && metric_flat {
            spans.push(ProjectedStrokeSpan::Line(ProjectedCanvasLine {
                start,
                end,
                frames: [from, to],
                length,
                metric_unit: pen.metric_unit,
                cap: pen.cap,
                smooth_start: spans.len() != first,
            }));
            continue;
        }

        let (left, right) = split_projected_curve(curve);
        if left == curve || right == curve {
            return None;
        }
        let dash = dash.map(|dash| ProjectedCurveDash {
            tolerance: dash.tolerance * 0.5,
            ..dash
        });
        pending.push((right, dash));
        pending.push((left, dash));
    }
    Some(())
}

fn split_projected_curve<const N: usize>(
    mut points: [Point<f64>; N],
) -> ([Point<f64>; N], [Point<f64>; N]) {
    let mut left = points;
    let mut right = points;
    for end in (1..N).rev() {
        for i in 0..end {
            let a = points[i];
            let b = points[i + 1];
            let midpoint = |a: f64, b: f64| {
                let delta = b - a;
                if delta.is_finite() {
                    delta.mul_add(0.5, a)
                } else {
                    a * 0.5 + b * 0.5
                }
            };
            points[i] = point(midpoint(a.x, b.x), midpoint(a.y, b.y));
        }
        left[N - end] = points[0];
        right[end - 1] = points[end - 1];
    }
    (left, right)
}

/// Integrate an offscreen Bézier in pen space and retain only its dash phase.
#[doc(hidden)]
pub fn canvas_curve_length_mod<const N: usize>(
    points: [[f64; 2]; N],
    period: f64,
) -> Result<f64, &'static str> {
    if N < 2
        || !period.is_finite()
        || period <= 0.0
        || !points.iter().flatten().all(|value| value.is_finite())
    {
        return Err("Canvas stroke arc length is outside the floating-point range");
    }
    // A monotone axis-aligned curve has the exact length of its chord.
    // Subtract the reduced endpoints to keep the phase of a long prefix.
    for axis in 0..2 {
        if points.iter().all(|p| p[1 - axis] == points[0][1 - axis]) {
            let direction = if points[N - 1][axis] >= points[0][axis] {
                1.0
            } else {
                -1.0
            };
            if points
                .windows(2)
                .all(|pair| direction * pair[1][axis] >= direction * pair[0][axis])
            {
                return Ok((direction
                    * (points[N - 1][axis].rem_euclid(period)
                        - points[0][axis].rem_euclid(period)))
                .rem_euclid(period));
            }
        }
    }
    let points = points.map(|[x, y]| point(x, y));
    let estimate = gauss_length(&points);
    let mut stack = vec![(points, estimate, period * 0.000001)];
    let mut total = 0.0;
    while let Some((points, whole, tolerance)) = stack.pop() {
        let (left, right) = split_projected_curve(points);
        let a = gauss_length(&left);
        let b = gauss_length(&right);
        let sum = a + b;
        if !sum.is_finite() {
            return Err("Canvas stroke arc length is outside the floating-point range");
        }
        if (sum - whole).abs() <= tolerance.max(sum * 16.0 * f64::EPSILON)
            || left == points
            || right == points
        {
            // Only the phase is needed for offscreen geometry.
            total = (total + sum.rem_euclid(period)).rem_euclid(period);
        } else {
            stack.push((right, b, tolerance * 0.5));
            stack.push((left, a, tolerance * 0.5));
        }
    }
    Ok(total)
}

fn gauss_length<const N: usize>(points: &[Point<f64>; N]) -> f64 {
    const SAMPLES: [(f64, f64); 5] = [
        (0.046910077030668, 0.118463442528095),
        (0.230765344947158, 0.239314335249683),
        (0.5, 0.284444444444444),
        (0.769234655052842, 0.239314335249683),
        (0.953089922969332, 0.118463442528095),
    ];
    let mut derivative = [[0.0; 2]; N];
    for i in 0..N - 1 {
        derivative[i] = [points[i + 1].x - points[i].x, points[i + 1].y - points[i].y];
    }
    SAMPLES
        .into_iter()
        .map(|(t, weight)| {
            let mut d = derivative;
            for level in 1..N - 1 {
                for i in 0..N - 1 - level {
                    d[i] = [
                        d[i + 1][0].mul_add(t, d[i][0] * (1.0 - t)),
                        d[i + 1][1].mul_add(t, d[i][1] * (1.0 - t)),
                    ];
                }
            }
            d[0][0].hypot(d[0][1]) * (weight * (N - 1) as f64)
        })
        .sum()
}

fn write_projected_stroke(segments: Vec<SimplePathSegment>, merge: bool) -> Option<String> {
    // Draw only the boundary of the union. Individual strips can overlap
    // along the entire edge of a retraced stroke. Antialiasing those edges
    // independently would apply a translucent brush more than once.
    let segments = if merge {
        projected_stroke_boundary(&segments, FillRule::NonZero).unwrap_or(segments)
    } else {
        segments
    };
    let path = write_canvas_path(segments.iter().copied().map(Ok));
    if path.is_empty() && !segments.is_empty() {
        None
    } else {
        Some(path)
    }
}

/// Reduce a projected inset band to its visible boundaries before applying
/// a fringe. Extreme scales can collapse the inner and outer edges onto
/// each other, where antialiasing those edges separately would add ink.
pub(super) fn projected_inset_border(ring: String) -> String {
    let merge = || {
        let segments = canvas_path_segments(&ring, Transform2D::IDENTITY)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let boundary = projected_stroke_boundary(&segments, FillRule::EvenOdd)?;
        Some(write_canvas_path(boundary.into_iter().map(Ok)))
    };
    merge().unwrap_or(ring)
}

fn projected_stroke_boundary(
    segments: &[SimplePathSegment],
    fill_rule: FillRule,
) -> Option<Vec<SimplePathSegment>> {
    use lyon_tessellation::math::point as raster_point;

    let SimplePathSegment::MoveTo { x, y } = *segments.first()? else {
        return None;
    };
    let origin = [x, y];
    let map = |[x, y]: [f64; 2]| {
        let [dx, dy] = [x - origin[0], y - origin[1]];
        // Keep local pixel resolution when constructing a coverage boundary.
        // Wide offscreen geometry still goes through the viewport path clip.
        (dx.abs() <= 1e6 && dy.abs() <= 1e6).then_some(raster_point(dx as f32, dy as f32))
    };
    let mut path = Path::builder();
    for &segment in segments {
        match segment {
            SimplePathSegment::MoveTo { x, y } => {
                path.begin(map([x, y])?);
            }
            SimplePathSegment::LineTo { x, y } => {
                path.line_to(map([x, y])?);
            }
            SimplePathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let last = map([x, y])?;
                path.cubic_bezier_to(map([x1, y1])?, map([x2, y2])?, last);
            }
            SimplePathSegment::ClosePath => path.end(true),
            _ => return None,
        }
    }

    let mut fill = VertexBuffers::<lyon_tessellation::math::Point, u32>::new();
    FillTessellator::new()
        .tessellate_path(
            &path.build(),
            &FillOptions::default()
                .with_fill_rule(fill_rule)
                .with_tolerance(0.025),
            &mut BuffersBuilder::new(&mut fill, Positions),
        )
        .ok()?;

    // Internal edges have a triangle on each side and cancel. Walking the
    // remaining directed edges retains the opposite winding around holes.
    let mut edges = BTreeSet::new();
    for &[a, b, c] in fill.indices.as_chunks::<3>().0 {
        let [p, q, r] = [a, b, c].map(|index| fill.vertices[index as usize].cast::<f64>());
        let area = (q - p).cross(r - p);
        if area == 0.0 {
            continue;
        }
        let [a, b, c] = if area > 0.0 { [a, b, c] } else { [a, c, b] };
        for (from, to) in [(a, b), (b, c), (c, a)] {
            if !edges.remove(&(to, from)) {
                edges.insert((from, to));
            }
        }
    }

    let mut successors: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (from, to) in edges {
        successors.entry(from).or_default().push(to);
    }
    let vertex = |id| fill.vertices[id as usize].cast::<f64>();
    let mut boundary = Vec::new();
    while let Some((&start, _)) = successors.first_key_value() {
        let mut from = start;
        let mut points = Vec::new();
        loop {
            points.push(vertex(from));
            let next = successors.get_mut(&from)?;
            let to = next.pop()?;
            if next.is_empty() {
                successors.remove(&from);
            }
            from = to;
            if to == start {
                break;
            }
        }
        push_boundary_contour(&points, origin, &mut boundary);
    }
    Some(boundary)
}

fn push_boundary_contour(
    points: &[Point<f64>],
    [x, y]: [f64; 2],
    boundary: &mut Vec<SimplePathSegment>,
) {
    let collinear = |before: Point<f64>, middle: Point<f64>, after: Point<f64>| {
        let chord = after - before;
        let offset = middle - before;
        // Tessellation can split a boundary into collinear fragments, or
        // leave a retraced edge at a T junction. Neither needs a fill fringe.
        offset.cross(chord).abs() <= 1e-5 * chord.x.hypot(chord.y)
    };
    let mut contour = VecDeque::new();
    for &point in points {
        while contour.len() >= 2
            && collinear(
                contour[contour.len() - 2],
                contour[contour.len() - 1],
                point,
            )
        {
            contour.pop_back();
        }
        if contour.back() != Some(&point) {
            contour.push_back(point);
        }
    }
    while contour.len() >= 3 {
        let last = contour.len() - 1;
        if collinear(contour[last - 1], contour[last], contour[0]) {
            contour.pop_back();
        } else if collinear(contour[last], contour[0], contour[1]) {
            contour.pop_front();
        } else {
            break;
        }
    }
    if contour.len() < 3 {
        return;
    }
    for (index, point) in contour.into_iter().enumerate() {
        let (x, y) = (x + point.x, y + point.y);
        boundary.push(if index == 0 {
            SimplePathSegment::MoveTo { x, y }
        } else {
            SimplePathSegment::LineTo { x, y }
        });
    }
    boundary.push(SimplePathSegment::ClosePath);
}

fn push_projected_contour(
    mut contour: Vec<ProjectedStrokeSpan>,
    closed: bool,
    join: usize,
    miter_limit: f64,
    segments: &mut Vec<SimplePathSegment>,
) {
    let dot = contour
        .first()
        .and_then(ProjectedStrokeSpan::line)
        .filter(|line| line.cap == 1)
        .cloned();
    contour.retain(|span| span.line().is_none_or(|line| line.length > 0.0));
    if contour.is_empty() {
        if !closed && let Some(dot) = dot {
            dot.push_outline(dot.start, dot.end, segments);
        }
        return;
    }
    let last = contour.len() - 1;
    for (index, span) in contour.iter().enumerate() {
        let Some(line) = span.line() else { continue };
        let start_cap = if !closed && index == 0 { line.cap } else { 0 };
        let end_cap = if !closed && index == last {
            line.cap
        } else {
            0
        };
        line.push_outline_with_caps(line.start, line.end, [start_cap, end_cap], segments);
        if let Some(next) = contour
            .get(index + 1)
            .or_else(|| closed.then(|| &contour[0]))
            .and_then(ProjectedStrokeSpan::line)
        {
            push_projected_join(line, next, join, miter_limit, segments);
        }
    }
}

fn push_projected_join(
    incoming: &ProjectedCanvasLine,
    outgoing: &ProjectedCanvasLine,
    join: usize,
    miter_limit: f64,
    segments: &mut Vec<SimplePathSegment>,
) {
    let [incoming_frame, outgoing_frame] = [incoming.frames[1], outgoing.frames[0]];
    let join = if outgoing.smooth_start { 1 } else { join };
    let (a, b) = (incoming_frame.direction, outgoing_frame.direction);
    let cross = a.cross(b);
    let dot = a.dot(b);
    if cross == 0.0 && (dot >= 0.0 || join != 1) {
        return;
    }

    // Emit the missing outside sector with the same winding as each strip.
    // Reflection reverses the winding of all pieces together.
    let center = incoming.end;
    let (from, to, tangent) = if cross >= 0.0 {
        (
            -incoming_frame.normal,
            -outgoing_frame.normal,
            incoming_frame.tangent,
        )
    } else {
        (
            outgoing_frame.normal,
            incoming_frame.normal,
            -outgoing_frame.tangent,
        )
    };
    let start = center + from;
    segments.push(SimplePathSegment::MoveTo {
        x: center.x,
        y: center.y,
    });
    segments.push(SimplePathSegment::LineTo {
        x: start.x,
        y: start.y,
    });
    if join == 1 {
        push_projected_pen_arc(center, from, tangent, to, cross.abs().atan2(dot), segments);
    } else {
        if join == 0 {
            let sum = a + b;
            let ratio = 2.0 / sum.x.hypot(sum.y);
            if ratio.is_finite() && ratio <= miter_limit {
                let tip = center + (from + to) * (0.5 * ratio * ratio);
                segments.push(SimplePathSegment::LineTo { x: tip.x, y: tip.y });
            }
        }
        let end = center + to;
        segments.push(SimplePathSegment::LineTo { x: end.x, y: end.y });
    }
    segments.push(SimplePathSegment::ClosePath);
}

#[derive(Clone, Debug, PartialEq)]
enum ProjectedDashGeometry {
    Line(ProjectedCanvasLine),
    Path(ProjectedCanvasPath),
}

/// Deferred Canvas stroke outline with an optional high-precision dash pattern.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedCanvasDash {
    geometry: ProjectedDashGeometry,
    lengths: Box<[f64]>,
    period: f64,
    offset: f64,
}

const DASH_TOO_DENSE: &str = "Canvas path dash pattern is too dense in the current transform";
const DASH_INVALID_RANGE: &str = "Canvas dash projection is outside the floating-point range";

struct ProjectedDashOutput {
    bounds: [f64; 4],
    remaining: usize,
    segments: Vec<SimplePathSegment>,
}

#[derive(Clone, Copy)]
struct ProjectedDashCursor {
    index: usize,
    used: f64,
    remaining: f64,
}

impl ProjectedDashCursor {
    fn inside_dash(self) -> bool {
        self.index % 2 == 0 && self.used > 0.0 && self.remaining > 0.0
    }
}

impl ProjectedCanvasDash {
    fn new(geometry: ProjectedDashGeometry, mut lengths: Vec<f64>, offset: f64) -> Self {
        if lengths.len() % 2 != 0 {
            lengths.extend_from_within(..);
        }
        let unit = match &geometry {
            ProjectedDashGeometry::Line(line) => line.metric_unit,
            ProjectedDashGeometry::Path(path) => path.pen.metric_unit,
        };
        if unit != 1.0 {
            for length in &mut lengths {
                *length *= unit;
            }
        }
        Self {
            geometry,
            period: lengths.iter().sum(),
            lengths: lengths.into_boxed_slice(),
            offset: if offset.is_finite() {
                offset * unit
            } else {
                0.0
            },
        }
    }

    /// Expand only the stroke that can reach this region in Canvas coordinates.
    pub fn outline(&self, bounds: [f64; 4]) -> Result<String, &'static str> {
        if self.lengths.is_empty() {
            return match &self.geometry {
                ProjectedDashGeometry::Line(line) => Ok(line.solid_outline()),
                ProjectedDashGeometry::Path(path) => {
                    path.solid_outline(bounds).ok_or(DASH_INVALID_RANGE)
                }
            };
        }
        if !self.period.is_finite() {
            return Err("Canvas stroke dash period is outside the floating-point range");
        }
        if self.period == 0.0 {
            return Ok(String::new());
        }
        let mut output = ProjectedDashOutput {
            bounds,
            remaining: 262_144,
            segments: Vec::new(),
        };
        let origin = self.phase(self.offset);
        match &self.geometry {
            ProjectedDashGeometry::Line(line) => {
                self.append_edge(line, origin, [false; 2], true, &mut output)?;
            }
            ProjectedDashGeometry::Path(path) => {
                let tolerance = self
                    .lengths
                    .iter()
                    .copied()
                    .filter(|&length| length > 0.0)
                    .reduce(f64::min)
                    .map_or(0.0, |length| length * 1e-4);
                let dash = ProjectedCurveDash {
                    period: self.period,
                    tolerance,
                };
                for contour in &path.contours {
                    let mut spans = path
                        .visible_spans(contour, bounds, Some(dash))
                        .ok_or(DASH_INVALID_RANGE)?;
                    spans.retain(|span| span.line().is_none_or(|line| line.length > 0.0));
                    self.append_contour(path, &spans, contour.closed, origin, &mut output)?;
                }
            }
        }
        write_projected_stroke(
            output.segments,
            matches!(self.geometry, ProjectedDashGeometry::Path(_)),
        )
        .ok_or(DASH_INVALID_RANGE)
    }

    fn phase(&self, offset: f64) -> f64 {
        // A negative remainder can round up to the whole period.
        offset.rem_euclid(self.period).min(self.period.next_down())
    }

    fn add_phase(&self, phase: f64, distance: f64) -> f64 {
        let distance = self.phase(distance);
        let to_wrap = self.period - phase;
        if distance >= to_wrap {
            distance - to_wrap
        } else {
            (phase + distance).min(self.period.next_down())
        }
    }

    fn cursor(&self, mut phase: f64) -> ProjectedDashCursor {
        let mut index = 0;
        for &length in &self.lengths {
            if phase == 0.0 || phase < length || index + 1 == self.lengths.len() {
                break;
            }
            phase -= length;
            index += 1;
        }
        ProjectedDashCursor {
            index,
            used: phase,
            remaining: (self.lengths[index] - phase).max(0.0),
        }
    }

    fn append_contour(
        &self,
        path: &ProjectedCanvasPath,
        spans: &[ProjectedStrokeSpan],
        closed: bool,
        origin: f64,
        output: &mut ProjectedDashOutput,
    ) -> Result<(), &'static str> {
        if spans.is_empty() {
            return Ok(());
        }
        let mut phases = Vec::with_capacity(spans.len() + 1);
        let mut phase = origin;
        phases.push(phase);
        for span in spans {
            let advance = match span {
                ProjectedStrokeSpan::Hidden(advance) => *advance,
                // Preserve the low bits of distant straight endpoints when
                // their full rounded distance could shift the dash pattern.
                ProjectedStrokeSpan::Line(edge) => {
                    if edge.length * f64::EPSILON > self.period * 1e-9 {
                        edge.dash_advance(edge.end, self.period)
                            .unwrap_or(edge.length)
                    } else {
                        edge.length
                    }
                }
            };
            phase = self.add_phase(phase, advance);
            phases.push(phase);
        }
        let starts_in_ink = self.cursor(origin).inside_dash()
            || (origin == 0.0
                && self
                    .lengths
                    .iter()
                    .position(|&length| length > 0.0)
                    .is_some_and(|index| index % 2 == 0));
        let seam = closed
            && starts_in_ink
            && self.cursor(phase).inside_dash()
            && spans[0].line().is_some()
            && spans.last().and_then(ProjectedStrokeSpan::line).is_some();
        let mut joins_previous = seam;
        for (index, span) in spans.iter().enumerate() {
            let Some(edge) = span.line() else {
                joins_previous = false;
                continue;
            };
            let next = spans.get(index + 1).and_then(ProjectedStrokeSpan::line);
            let at_end = index + 1 == spans.len();
            let joins_next = if at_end {
                seam
            } else {
                next.is_some() && self.cursor(phases[index + 1]).inside_dash()
            };
            self.append_edge(
                edge,
                phases[index],
                [joins_previous, joins_next],
                at_end,
                output,
            )?;
            if joins_next
                && let Some(next) = next.or_else(|| spans[0].line())
                && edge.join_reaches(output.bounds, path.join, path.miter_limit)
            {
                push_projected_join(
                    edge,
                    next,
                    path.join,
                    path.miter_limit,
                    &mut output.segments,
                );
            }
            joins_previous = joins_next;
        }
        Ok(())
    }

    fn append_edge(
        &self,
        line: &ProjectedCanvasLine,
        phase: f64,
        joined: [bool; 2],
        include_end: bool,
        output: &mut ProjectedDashOutput,
    ) -> Result<(), &'static str> {
        let Some(span) = line.clip_dash_span(output.bounds)? else {
            return Ok(());
        };
        if (span.length / self.period) * self.lengths.len() as f64 > output.remaining as f64 {
            return Err(DASH_TOO_DENSE);
        }
        let advance = line
            .dash_advance(span.first, self.period)
            .ok_or(DASH_INVALID_RANGE)?;
        let ProjectedDashCursor {
            mut index,
            mut remaining,
            ..
        } = self.cursor(self.add_phase(phase, advance));
        let mut travelled = 0.0;
        loop {
            let left = span.length - travelled;
            if left == 0.0 && (remaining > 0.0 || (!include_end && span.last == line.end)) {
                return Ok(());
            }
            output.remaining = output.remaining.checked_sub(1).ok_or(DASH_TOO_DENSE)?;
            let step = remaining.min(left);
            let end = if step == left {
                span.length
            } else {
                travelled + step
            };
            if step > 0.0 && end == travelled {
                return Err(DASH_TOO_DENSE);
            }
            if index % 2 == 0 {
                let dot =
                    line.cap != 0 && self.lengths[index] == 0.0 && self.lengths[index + 1] > 0.0;
                if end > travelled || dot {
                    let from = span.point_at(travelled);
                    let to = span.point_at(end);
                    let start_cap = if !dot && from == line.start && joined[0] {
                        0
                    } else {
                        line.cap
                    };
                    let end_cap = if !dot && to == line.end && joined[1] {
                        0
                    } else {
                        line.cap
                    };
                    line.push_outline_with_caps(
                        from,
                        to,
                        [start_cap, end_cap],
                        &mut output.segments,
                    );
                }
            }
            if step < remaining {
                return Ok(());
            }
            travelled = end;
            index = (index + 1) % self.lengths.len();
            remaining = self.lengths[index];
        }
    }
}

struct ClippedDashSpan {
    first: Point<f64>,
    last: Point<f64>,
    length: f64,
}

impl ClippedDashSpan {
    fn point_at(&self, distance: f64) -> Point<f64> {
        if distance == 0.0 {
            self.first
        } else if distance == self.length {
            self.last
        } else {
            // Convert the metric distance directly. Rounding a normalized
            // fraction first can move an exactly aligned dash off the grid.
            let map = |start: f64, end: f64| {
                let delta = end - start;
                let unit = delta / self.length;
                if unit.is_normal() {
                    unit.mul_add(distance, start)
                } else {
                    delta.mul_add(distance / self.length, start)
                }
            };
            point(
                map(self.first.x, self.last.x),
                map(self.first.y, self.last.y),
            )
        }
    }
}

impl ProjectedCanvasLine {
    fn clip_dash_span(
        &self,
        mut bounds: [f64; 4],
    ) -> Result<Option<ClippedDashSpan>, &'static str> {
        if self.length == 0.0 || self.start == self.end {
            return Ok(None);
        }
        let padding = self.frames.map(|frame| {
            let cap = if self.cap == 0 {
                vector(0.0, 0.0)
            } else {
                vector(frame.tangent.x.abs(), frame.tangent.y.abs())
            };
            [frame.normal.x.abs() + cap.x, frame.normal.y.abs() + cap.y]
        });
        for axis in 0..2 {
            let padding = padding[0][axis].max(padding[1][axis]);
            bounds[axis] -= padding;
            bounds[axis + 2] += padding;
        }
        let Some([[x0, y0], [x1, y1]]) = canvas_clip_line(
            [[self.start.x, self.start.y], [self.end.x, self.end.y]],
            bounds,
        )?
        else {
            return Ok(None);
        };
        let (first, last) = (point(x0, y0), point(x1, y1));
        let [start, end] = self.dominant_coordinates(self.end);
        let span = if first == self.start && last == self.end {
            self.length
        } else {
            let [_, a] = self.dominant_coordinates(first);
            let [_, b] = self.dominant_coordinates(last);
            let unit = (self.length / (end - start)).abs();
            let extent = (b - a).abs();
            if unit.is_finite() && unit > 0.0 {
                extent * unit
            } else {
                (extent / (end - start).abs()) * self.length
            }
        };
        if !span.is_finite() {
            return Err(DASH_INVALID_RANGE);
        }
        Ok((span > 0.0).then_some(ClippedDashSpan {
            first,
            last,
            length: span,
        }))
    }

    fn dominant_coordinates(&self, point: Point<f64>) -> [f64; 2] {
        let delta = self.end - self.start;
        if delta.x.abs() >= delta.y.abs() {
            [self.start.x, point.x]
        } else {
            [self.start.y, point.y]
        }
    }

    fn dash_advance(&self, point: Point<f64>, period: f64) -> Option<f64> {
        if point == self.start {
            return Some(0.0);
        }
        let [start, end] = self.dominant_coordinates(self.end);
        let [_, at] = self.dominant_coordinates(point);
        let axis_length = end - start;
        let unit = (self.length / axis_length).abs();
        let reduce = |position: f64| {
            let product = position * unit;
            product % period + position.mul_add(unit, -product) % period
        };
        let advance = axis_length.signum() * (reduce(at) - reduce(start));
        if unit.is_finite() && unit > 0.0 && advance.is_finite() {
            Some(advance)
        } else {
            let length = ((at - start) / axis_length) * self.length;
            length.is_finite().then_some(length)
        }
    }

    fn join_reaches(&self, bounds: [f64; 4], join: usize, miter_limit: f64) -> bool {
        let reach = if join == 0 { miter_limit.max(1.0) } else { 1.0 };
        let frame = self.frames[1];
        let [x, y] = [
            frame.normal.x.hypot(frame.tangent.x),
            frame.normal.y.hypot(frame.tangent.y),
        ]
        .map(|radius| radius * reach);
        self.end.x + x >= bounds[0]
            && self.end.x - x <= bounds[2]
            && self.end.y + y >= bounds[1]
            && self.end.y - y <= bounds[3]
    }
}

/// Clip an open segment in f64 before narrowing its endpoints for rendering.
#[doc(hidden)]
pub fn canvas_clip_line(
    [mut a, mut b]: [[f64; 2]; 2],
    bounds: [f64; 4],
) -> Result<Option<[[f64; 2]; 2]>, &'static str> {
    for (axis, boundary, minimum) in [
        (0, bounds[0], true),
        (0, bounds[2], false),
        (1, bounds[1], true),
        (1, bounds[3], false),
    ] {
        let inside = |p: [f64; 2]| {
            if minimum {
                p[axis] >= boundary
            } else {
                p[axis] <= boundary
            }
        };
        match (inside(a), inside(b)) {
            (false, false) => return Ok(None),
            (true, false) => b = canvas_clip_intersection(a, b, axis, boundary)?,
            (false, true) => a = canvas_clip_intersection(a, b, axis, boundary)?,
            (true, true) => {}
        }
    }
    Ok((a != b).then_some([a, b]))
}

/// Intersect an edge with a device clip boundary without rounding a distant parameter.
#[doc(hidden)]
pub fn canvas_clip_intersection(
    a: [f64; 2],
    b: [f64; 2],
    axis: usize,
    boundary: f64,
) -> Result<[f64; 2], &'static str> {
    let other = 1 - axis;
    let scale = a[axis].abs().max(b[axis].abs()).max(1.0);
    let delta = b[axis] / scale - a[axis] / scale;
    let slope = (b[other] / scale - a[other] / scale) / delta;
    let intercept = (-slope).mul_add(a[axis], a[other]);
    let crossing = slope.mul_add(boundary, intercept);
    let crossing = if crossing.is_finite() {
        crossing.clamp(a[other].min(b[other]), a[other].max(b[other]))
    } else {
        let t = ((boundary / scale - a[axis] / scale) / delta).clamp(0.0, 1.0);
        a[other] * (1.0 - t) + b[other] * t
    };
    if !crossing.is_finite() {
        return Err("Canvas clip intersection is outside the floating-point range");
    }
    let mut point = [0.0; 2];
    point[axis] = boundary;
    point[other] = crossing;
    Ok(point)
}

pub(super) fn canvas_line_origin(points: [Point2D; 2], transform: Transform2D) -> Option<Point2D> {
    let [from, to] = points.map(|point| transform.map_point(point));
    let [x0, y0, x1, y1] = [from.x.0, from.y.0, to.x.0, to.y.0];
    if ![x0, y0, x1, y1].into_iter().all(f64::is_finite) {
        return None;
    }
    visible_canvas_origin(
        [x0.min(x1), y0.min(y1)],
        [x0.max(x1), y0.max(y1)],
        transform,
    )
}

enum PathControl {
    Cubic(PathPoint),
    Quadratic(PathPoint),
}

/// Simplify SVG segments without rounding relative geometry before mapping it.
#[doc(hidden)]
pub fn canvas_path_segments(
    commands: &str,
    transform: Transform2D,
) -> impl Iterator<Item = Result<SimplePathSegment, svgtypes::Error>> + '_ {
    canvas_path_segments_with_draw_transform(commands, transform, Transform2D::IDENTITY)
}

pub(super) fn canvas_path_for_drawing(commands: &str, draw_transform: Transform2D) -> String {
    write_canvas_path(canvas_path_segments_with_draw_transform(
        commands,
        Transform2D::IDENTITY,
        draw_transform,
    ))
}

pub(super) fn canvas_rebased_path_for_drawing(
    commands: &str,
    origin: Point2D,
    unit: f64,
    draw_transform: Transform2D,
) -> String {
    let mut segments = canvas_path_segments_with_draw_transform(
        commands,
        Transform2D::scale(unit, unit),
        draw_transform,
    );
    if origin != Point2D::default() {
        segments.source_origin = Some(PathPoint::default().position(true, origin.x.0, origin.y.0));
    }
    write_canvas_path(segments)
}

fn canvas_path_segments_with_draw_transform(
    commands: &str,
    transform: Transform2D,
    draw_transform: Transform2D,
) -> CanvasPathSegments<'_> {
    CanvasPathSegments {
        source: PathParser::from(commands),
        numbers: may_need_exact_coordinates(commands).then_some(commands),
        transform,
        draw_transform,
        source_origin: None,
        current: PathPoint::default(),
        start: PathPoint::default(),
        control: None,
        closed: false,
        output: VecDeque::new(),
    }
}

struct CanvasPathSegments<'a> {
    source: PathParser<'a>,
    numbers: Option<&'a str>,
    transform: Transform2D,
    draw_transform: Transform2D,
    source_origin: Option<PathPoint>,
    current: PathPoint,
    start: PathPoint,
    control: Option<PathControl>,
    closed: bool,
    output: VecDeque<SimplePathSegment>,
}

// Walk the numeric tokens alongside the SVG parser for paths that may
// contain extra precision. The SVG parser still validates the grammar and
// resolves implicit commands; the token stream supplies the original spelling.
fn coordinate_remainders(
    source: &mut &str,
    segment: PathSegment,
) -> Result<[f64; 6], svgtypes::Error> {
    *source = source.trim_ascii_start();
    if source
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
    {
        *source = &source[1..];
    }
    let coordinates = match segment {
        PathSegment::MoveTo { .. }
        | PathSegment::LineTo { .. }
        | PathSegment::SmoothQuadratic { .. } => 2,
        PathSegment::HorizontalLineTo { .. } | PathSegment::VerticalLineTo { .. } => 1,
        PathSegment::Quadratic { .. } | PathSegment::SmoothCurveTo { .. } => 4,
        PathSegment::CurveTo { .. } => 6,
        PathSegment::EllipticalArc { .. } => {
            for _ in 0..3 {
                take_path_number(source)?;
            }
            // SVG flags occupy one byte, even when written without separators.
            for _ in 0..2 {
                let flag = source.trim_ascii_start();
                if !matches!(flag.as_bytes().first(), Some(b'0' | b'1')) {
                    return Err(svgtypes::Error::InvalidValue);
                }
                let rest = &flag[1..];
                *source = rest.strip_prefix(',').unwrap_or(rest);
            }
            2
        }
        PathSegment::ClosePath { .. } => 0,
    };
    let mut remainders = [0.0; 6];
    for remainder in remainders.iter_mut().take(coordinates) {
        let token = take_path_number(source)?;
        if token.len() >= 16 {
            let rounded = token.parse().map_err(|_| svgtypes::Error::InvalidValue)?;
            *remainder = path_number_remainder(token, rounded);
        }
    }
    Ok(remainders)
}

fn take_path_number<'a>(source: &mut &'a str) -> Result<&'a str, svgtypes::Error> {
    let text = source.trim_ascii_start();
    let bytes = text.as_bytes();
    let skip_sign = |start| start + usize::from(matches!(bytes.get(start), Some(b'+' | b'-')));
    let skip_digits = |start| {
        start
            + bytes[start..]
                .iter()
                .take_while(|digit| digit.is_ascii_digit())
                .count()
    };
    let mut end = skip_digits(skip_sign(0));
    if bytes.get(end) == Some(&b'.') {
        end = skip_digits(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        end = skip_digits(skip_sign(end + 1));
    }
    if end == 0 {
        return Err(svgtypes::Error::InvalidValue);
    }
    let (token, rest) = text.split_at(end);
    let rest = rest.trim_ascii_start();
    *source = rest.strip_prefix(',').unwrap_or(rest);
    Ok(token)
}

impl CanvasPathSegments<'_> {
    fn project(&self, point: PathPoint) -> [f64; 2] {
        if let Some(origin) = self.source_origin {
            // Subtract in authored space before applying the raster scale.
            // A pre-scaled translation can round away the visible offset.
            let [x, y] = point.difference(origin);
            let point = self.transform.map_point(Point2D::new(Length(x), Length(y)));
            [point.x.0, point.y.0]
        } else {
            point.mapped(self.transform)
        }
    }

    fn push(&mut self, segment: PathSegment) -> Result<(), svgtypes::Error> {
        let remainders = match &mut self.numbers {
            Some(numbers) => coordinate_remainders(numbers, segment)?,
            None => [0.0; 6],
        };
        let from = self.current;
        let position = |absolute, x, y, index: usize| PathPoint {
            x: from.x.apply_command(absolute, x, remainders[index]),
            y: from.y.apply_command(absolute, y, remainders[index + 1]),
        };
        let previous_control = self.control.take();
        if self.closed {
            match segment {
                PathSegment::ClosePath { .. } => return Ok(()),
                PathSegment::MoveTo { .. } => {}
                _ => {
                    let [x, y] = self.project(from);
                    self.output.push_back(SimplePathSegment::MoveTo { x, y });
                }
            }
            self.closed = false;
        }
        match segment {
            PathSegment::MoveTo { abs, x, y } => {
                let to = position(abs, x, y, 0);
                self.current = to;
                self.start = to;
                let [x, y] = self.project(to);
                self.output.push_back(SimplePathSegment::MoveTo { x, y });
            }
            PathSegment::LineTo { abs, x, y } => self.line_to(position(abs, x, y, 0)),
            PathSegment::HorizontalLineTo { abs, x } => self.line_to(PathPoint {
                x: from.x.apply_command(abs, x, remainders[0]),
                y: from.y,
            }),
            PathSegment::VerticalLineTo { abs, y } => self.line_to(PathPoint {
                x: from.x,
                y: from.y.apply_command(abs, y, remainders[0]),
            }),
            PathSegment::CurveTo {
                abs,
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                self.cubic_to(
                    position(abs, x1, y1, 0),
                    position(abs, x2, y2, 2),
                    position(abs, x, y, 4),
                );
            }
            PathSegment::SmoothCurveTo { abs, x2, y2, x, y } => {
                let first = match previous_control {
                    Some(PathControl::Cubic(previous)) => from.reflected_control(previous),
                    _ => from,
                };
                self.cubic_to(first, position(abs, x2, y2, 0), position(abs, x, y, 2));
            }
            PathSegment::Quadratic { abs, x1, y1, x, y } => {
                self.quadratic_to(position(abs, x1, y1, 0), position(abs, x, y, 2));
            }
            PathSegment::SmoothQuadratic { abs, x, y } => {
                let control = match previous_control {
                    Some(PathControl::Quadratic(previous)) => from.reflected_control(previous),
                    _ => from,
                };
                self.quadratic_to(control, position(abs, x, y, 0));
            }
            PathSegment::EllipticalArc {
                abs,
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => {
                self.arc_to(
                    position(abs, x, y, 0),
                    [rx, ry],
                    x_axis_rotation,
                    large_arc,
                    sweep,
                )?;
            }
            PathSegment::ClosePath { .. } => {
                self.current = self.start;
                self.closed = true;
                self.output.push_back(SimplePathSegment::ClosePath);
            }
        }
        Ok(())
    }

    fn line_to(&mut self, to: PathPoint) {
        let [x, y] = self.project(to);
        self.output.push_back(SimplePathSegment::LineTo { x, y });
        self.current = to;
    }

    fn cubic_to(&mut self, first: PathPoint, second: PathPoint, to: PathPoint) {
        let [x1, y1] = self.project(first);
        let [x2, y2] = self.project(second);
        let [x, y] = self.project(to);
        self.output.push_back(SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        });
        self.current = to;
        self.control = Some(PathControl::Cubic(second));
    }

    fn quadratic_to(&mut self, control: PathPoint, to: PathPoint) {
        let [x1, y1] = self.project(control);
        let [x, y] = self.project(to);
        self.output
            .push_back(SimplePathSegment::Quadratic { x1, y1, x, y });
        self.current = to;
        self.control = Some(PathControl::Quadratic(control));
    }

    fn arc_to(
        &mut self,
        to: PathPoint,
        [rx, ry]: [f64; 2],
        rotation: f64,
        large_arc: bool,
        sweep: bool,
    ) -> Result<(), svgtypes::Error> {
        let from = self.current;
        let [x, y] = to.difference(from);
        if x == 0.0 && y == 0.0 {
            return Ok(());
        }
        if rx == 0.0 || ry == 0.0 {
            self.line_to(to);
            return Ok(());
        }
        let (sin, cos) = match rotation % 360.0 {
            0.0 => (0.0, 1.0),
            90.0 | -270.0 => (1.0, 0.0),
            180.0 | -180.0 => (0.0, -1.0),
            270.0 | -90.0 => (-1.0, 0.0),
            angle => angle.to_radians().sin_cos(),
        };
        let rotation = Transform2D::from_coefficients([cos, sin, -sin, cos, 0.0, 0.0]);
        let chord = Transform2D::from_coefficients([cos, -sin, sin, cos, 0.0, 0.0])
            .map_vector(Vector2D::new(Length(x), Length(y)));
        let (direction, half_chord, radii) =
            normalized_svg_chord(vector(chord.x.0, chord.y.0), vector(rx.abs(), ry.abs()))
                .ok_or(svgtypes::Error::InvalidValue)?;
        let side = if large_arc == sweep { -1.0 } else { 1.0 };
        let normal = vector(-direction.y, direction.x);
        let height = ((1.0 - half_chord) * (1.0 + half_chord)).sqrt();
        let radial = direction * -half_chord - normal * (side * height);
        let tangent = |v: Vector<f64>| vector(-v.y, v.x);
        let initial_tangent = tangent(radial);
        let minor_sweep = 2.0 * half_chord.asin();
        let sweep_angle = if large_arc {
            std::f64::consts::TAU - minor_sweep
        } else {
            minor_sweep
        };
        if sweep_angle == 0.0 {
            self.line_to(to);
            return Ok(());
        }

        // Solve in a unit circle, then map its two axes to drawing space.
        // This keeps nonzero source radii independent of the drawing scale.
        let linear = rotation.then(self.transform);
        let x_axis = linear.map_vector(Vector2D::new(Length(radii.x), Length(0.0)));
        let y_axis = linear.map_vector(Vector2D::new(Length(0.0), Length(radii.y)));
        let [x, y] = self.project(from);
        let coefficients = [x_axis.x.0, x_axis.y.0, y_axis.x.0, y_axis.y.0, x, y];
        if !coefficients.into_iter().all(f64::is_finite) {
            return Err(svgtypes::Error::InvalidValue);
        }
        let ellipse = Transform2D::from_coefficients(coefficients);
        // A normalized raster coordinate can be much larger than a canvas
        // coordinate. Measure the arc in the space that determines coverage.
        let x_axis = self.draw_transform.map_vector(x_axis);
        let y_axis = self.draw_transform.map_vector(y_axis);
        let extent = x_axis
            .x
            .0
            .hypot(x_axis.y.0)
            .hypot(y_axis.x.0.hypot(y_axis.y.0))
            .min(f64::MAX);
        let count = svg_arc_steps(sweep_angle, extent);
        let step = sweep_angle.copysign(if sweep { 1.0 } else { -1.0 }) / f64::from(count);
        let handle = (4.0 / 3.0) * (step * 0.25).tan();
        let map = |offset: Vector<f64>| {
            let point = ellipse.map_point(Point2D::new(Length(offset.x), Length(offset.y)));
            [point.x.0, point.y.0]
        };
        let mut offset = vector(0.0, 0.0);
        let mut previous_tangent = initial_tangent;
        for index in 1..=count {
            let angle = step * f64::from(index);
            let (sin, cos) = angle.sin_cos();
            let direction = tangent(radial * cos + initial_tangent * sin);
            // cos(angle) - 1 loses the displacement for shallow arcs.
            let next = radial * (-2.0 * (angle * 0.5).sin().powi(2)) + initial_tangent * sin;
            let [x1, y1] = map(offset + previous_tangent * handle);
            let [x2, y2, x, y] = if index == count {
                let [x, y] = self.project(to);
                let adjustment = ellipse.map_vector(Vector2D::new(
                    Length(direction.x * handle),
                    Length(direction.y * handle),
                ));
                [x - adjustment.x.0, y - adjustment.y.0, x, y]
            } else {
                let [x2, y2] = map(next - direction * handle);
                let [x, y] = map(next);
                [x2, y2, x, y]
            };
            self.output.push_back(SimplePathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            });
            offset = next;
            previous_tangent = direction;
        }
        self.current = to;
        Ok(())
    }
}

// The chord in ellipse coordinates selects the center and the sweep. SVG
// enlarges both radii by the same amount if the chord will not fit.
fn normalized_svg_chord(
    chord: Vector<f64>,
    radii: Vector<f64>,
) -> Option<(Vector<f64>, f64, Vector<f64>)> {
    if !chord.is_finite() || !radii.is_finite() {
        return None;
    }
    let half = vector(chord.x / radii.x * 0.5, chord.y / radii.y * 0.5);
    let length = half.x.hypot(half.y);
    if length.is_normal() {
        return Some((half / length, length.min(1.0), radii * length.max(1.0)));
    }

    // Factor out the largest exponent when the ratios overflow or underflow.
    let x = chord.x.abs().log2() - radii.x.log2() - 1.0;
    let y = chord.y.abs().log2() - radii.y.log2() - 1.0;
    let exponent = x.max(y);
    if !exponent.is_finite() {
        return None;
    }
    let scaled = vector(
        (x - exponent).exp2().copysign(chord.x),
        (y - exponent).exp2().copysign(chord.y),
    );
    let length = scaled.x.hypot(scaled.y);
    let log_length = exponent + length.log2();
    let growth = log_length.max(0.0);
    let radii = if growth == 0.0 {
        radii
    } else {
        vector(
            (radii.x.log2() + growth).exp2(),
            (radii.y.log2() + growth).exp2(),
        )
    };
    Some((scaled / length, log_length.min(0.0).exp2(), radii))
}

fn svg_arc_steps(sweep_angle: f64, extent: f64) -> u32 {
    // Cubic arc error is proportional to the sixth power of the angle.
    // Below the roundoff of the mapped axes, further subdivision cannot
    // improve the drawing. This also bounds work on very distant arcs.
    let tolerance = 0.1_f64.max(extent * (4.0 * f64::EPSILON));
    let steps_per_circle = (1.1163 * (extent / tolerance)).powf(1.0 / 6.0).max(4.0);
    (steps_per_circle * (sweep_angle / std::f64::consts::TAU))
        .ceil()
        .max(1.0) as u32
}

impl Iterator for CanvasPathSegments<'_> {
    type Item = Result<SimplePathSegment, svgtypes::Error>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(segment) = self.output.pop_front() {
                return Some(Ok(segment));
            }
            if let Err(error) = self.source.next()?.and_then(|segment| self.push(segment)) {
                return Some(Err(error));
            }
        }
    }
}

fn segment_coordinates(segment: SimplePathSegment) -> (char, [[f64; 2]; 3], usize) {
    match segment {
        SimplePathSegment::MoveTo { x, y } => ('M', [[x, y], [0.0; 2], [0.0; 2]], 1),
        SimplePathSegment::LineTo { x, y } => ('L', [[x, y], [0.0; 2], [0.0; 2]], 1),
        SimplePathSegment::Quadratic { x1, y1, x, y } => ('Q', [[x1, y1], [x, y], [0.0; 2]], 2),
        SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        } => ('C', [[x1, y1], [x2, y2], [x, y]], 3),
        SimplePathSegment::ClosePath => ('Z', [[0.0; 2]; 3], 0),
    }
}

pub(super) fn canvas_path_origin(commands: &str, transform: Transform2D) -> Option<Point2D> {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for segment in canvas_path_segments(commands, transform) {
        let (_, points, count) = segment_coordinates(segment.ok()?);
        for point in points.into_iter().take(count) {
            for (axis, value) in point.into_iter().enumerate() {
                if !value.is_finite() {
                    return None;
                }
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
    }
    visible_canvas_origin(min, max, transform)
}

fn visible_canvas_origin(min: [f64; 2], max: [f64; 2], transform: Transform2D) -> Option<Point2D> {
    // Include all contours and their control points. A contour can cover the
    // Canvas even if each of its vertices lies outside the layout range.
    const LAYOUT_LIMIT: f64 = 1_000_000.0;
    for (min, max) in min.into_iter().zip(max) {
        if min > LAYOUT_LIMIT || max < -LAYOUT_LIMIT {
            return None;
        }
    }
    let origin = transform.inverse()?.map_point(Point2D::default());
    (origin.x.0.is_finite() && origin.y.0.is_finite()).then_some(origin)
}

/// The current point of an SVG path. Closing a subpath returns to its start.
pub fn canvas_path_last_point(commands: &str) -> Point2D {
    let mut start = Point2D::default();
    let mut last = start;
    for segment in canvas_path_segments(commands, Transform2D::IDENTITY) {
        let Ok(segment) = segment else {
            return Point2D::default();
        };
        last = match segment {
            SimplePathSegment::MoveTo { x, y } => {
                start = Point2D::new(Length(x), Length(y));
                start
            }
            SimplePathSegment::LineTo { x, y }
            | SimplePathSegment::Quadratic { x, y, .. }
            | SimplePathSegment::CurveTo { x, y, .. } => Point2D::new(Length(x), Length(y)),
            SimplePathSegment::ClosePath => start,
        };
    }
    last
}

/// Test the filled area of a Canvas path in its untransformed logical space.
pub fn canvas_path_contains(commands: &str, position: Point2D, even_odd: bool) -> bool {
    let position = point(position.x.0, position.y.0);
    if !position.is_finite() {
        return false;
    }
    let mut hit = Winding {
        position,
        crossings: 0,
        boundary: false,
    };
    let mut start = point(0.0, 0.0);
    let mut current = start;
    for segment in canvas_path_segments(commands, Transform2D::IDENTITY) {
        let Ok(segment) = segment else { return false };
        match segment {
            SimplePathSegment::MoveTo { x, y } => {
                hit.line(current, start);
                start = point(x, y);
                current = start;
            }
            SimplePathSegment::LineTo { x, y } => {
                let to = point(x, y);
                if !to.is_finite() {
                    return false;
                }
                hit.line(current, to);
                current = to;
            }
            SimplePathSegment::Quadratic { x1, y1, x, y } => {
                let to = point(x, y);
                let ctrl = point(x1, y1);
                if !to.is_finite() || !ctrl.is_finite() {
                    return false;
                }
                let [position, from, ctrl, end] =
                    winding_coordinates([position, current, ctrl, to]);
                hit.curve(
                    position,
                    QuadraticBezierSegment {
                        from,
                        ctrl,
                        to: end,
                    }
                    .to_cubic(),
                );
                current = to;
            }
            SimplePathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let to = point(x, y);
                let ctrl1 = point(x1, y1);
                let ctrl2 = point(x2, y2);
                if !to.is_finite() || !ctrl1.is_finite() || !ctrl2.is_finite() {
                    return false;
                }
                let [position, from, ctrl1, ctrl2, end] =
                    winding_coordinates([position, current, ctrl1, ctrl2, to]);
                hit.curve(
                    position,
                    CubicBezierSegment {
                        from,
                        ctrl1,
                        ctrl2,
                        to: end,
                    },
                );
                current = to;
            }
            SimplePathSegment::ClosePath => {
                hit.line(current, start);
                current = start;
            }
        }
        if !current.is_finite() {
            return false;
        }
    }
    hit.line(current, start);
    hit.boundary
        || if even_odd {
            hit.crossings % 2 != 0
        } else {
            hit.crossings != 0
        }
}

fn winding_coordinates<const N: usize>(points: [Point<f64>; N]) -> [Point<f64>; N] {
    // Positive axis scales preserve winding and avoid overflow in crossing
    // products and the curve solver. Normal Canvas coordinates stay exact.
    let [mut x, mut y] = [0.0_f64; 2];
    for point in points {
        x = x.max(point.x.abs());
        y = y.max(point.y.abs());
    }
    if x <= 1e100 && y <= 1e100 {
        return points;
    }
    let scale = |magnitude| if magnitude > 1e100 { magnitude } else { 1.0 };
    let [x, y] = [scale(x), scale(y)];
    points.map(|p| point(p.x / x, p.y / y))
}

struct Winding {
    position: Point<f64>,
    crossings: i64,
    boundary: bool,
}

impl Winding {
    fn crossing_direction(y: f64, from_y: f64, to_y: f64) -> i64 {
        if from_y <= y && y < to_y {
            1
        } else if to_y <= y && y < from_y {
            -1
        } else {
            0
        }
    }

    fn line(&mut self, from: Point<f64>, to: Point<f64>) {
        if from == to {
            return;
        }
        let direction = Self::crossing_direction(self.position.y, from.y, to.y);
        let [position, from, to] = winding_coordinates([self.position, from, to]);
        let side = (to - from).cross(position - from);
        if side == 0.0
            && (from.x.min(to.x)..=from.x.max(to.x)).contains(&position.x)
            && (from.y.min(to.y)..=from.y.max(to.y)).contains(&position.y)
        {
            self.boundary = true;
        }
        if (direction > 0 && side > 0.0) || (direction < 0 && side < 0.0) {
            self.crossings += direction;
        }
    }

    fn curve(&mut self, position: Point<f64>, curve: CubicBezierSegment<f64>) {
        let (min_y, max_y) = curve.fast_bounding_range_y();
        let (min_x, max_x) = curve.fast_bounding_range_x();
        let tolerance =
            |min: f64, max: f64| 64.0 * f64::EPSILON * min.abs().max(max.abs()).max(1.0);
        let x_tolerance = tolerance(min_x, max_x);
        let y_tolerance = tolerance(min_y, max_y);
        if position.y < min_y - y_tolerance
            || position.y > max_y + y_tolerance
            || position.x > max_x + x_tolerance
        {
            return;
        }
        if position.x < min_x - x_tolerance {
            self.crossings += Self::crossing_direction(position.y, curve.from.y, curve.to.y);
            return;
        }
        // Find extrema on a normalized vertical axis for short curves. The
        // geometry solver's absolute discriminant tolerance would otherwise
        // merge separate extrema after a small vertical scale.
        let height = max_y - min_y;
        let extrema_curve = if 0.0 < height && height < 1.0 {
            let normalize = |p: Point<f64>| point(p.x, (p.y - min_y) / height);
            CubicBezierSegment {
                from: normalize(curve.from),
                ctrl1: normalize(curve.ctrl1),
                ctrl2: normalize(curve.ctrl2),
                to: normalize(curve.to),
            }
        } else {
            curve
        };
        extrema_curve.for_each_y_monotonic_range(&mut |range| {
            let from = curve.sample(range.start);
            let to = curve.sample(range.end);
            let y = position.y.clamp(from.y.min(to.y), from.y.max(to.y));
            if (position.y - y).abs() > y_tolerance {
                return;
            }
            if from.y == to.y {
                let (left, right) = curve.split_range(range).bounding_range_x();
                self.boundary |= left < right
                    && (left - x_tolerance..=right + x_tolerance).contains(&position.x);
                return;
            }
            // Each part crosses the horizontal ray at most once. A half-open
            // interval gives adjacent parts consistent ownership at extrema.
            let x = if y == from.y {
                from.x
            } else if y == to.y {
                to.x
            } else {
                let increasing = from.y < to.y;
                let (mut low, mut high) = (range.start, range.end);
                for _ in 0..50 {
                    let t = low.midpoint(high);
                    if (curve.y(t) < y) == increasing {
                        low = t;
                    } else {
                        high = t;
                    }
                }
                curve.x(low.midpoint(high))
            };
            self.boundary |= (x - position.x).abs() <= x_tolerance;
            if x > position.x {
                self.crossings += Self::crossing_direction(position.y, from.y, to.y);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projected_test_path(
        path: &str,
        width: f64,
        cap: usize,
        join: usize,
        miter_limit: f64,
        transform: Transform2D,
        path_in_canvas_space: bool,
    ) -> Option<ProjectedCanvasPath> {
        let pen = ProjectedCanvasPen::new(width, cap, transform, path_in_canvas_space)?;
        ProjectedCanvasPath::new(path, pen, join, miter_limit)
    }

    #[test]
    fn projected_curves_preserve_device_coverage_and_pen_length() {
        let pen = ProjectedCanvasPen::new(3e-160, 0, Transform2D::scale(1e160, 2.0), false)
            .expect("finite pen");
        let curve = "M32.5e-160 16 C28e-160 18 60e-160 20 36e-160 22";
        let bounds = [0.0, 0.0, 96.0, 56.0];
        let dash = Some(ProjectedCurveDash {
            period: 3.0,
            tolerance: 1e-4,
        });
        let projected = ProjectedCanvasPath::new(curve, pen, 0, 10.0).expect("finite cubic");
        let spans = projected
            .visible_spans(&projected.contours[0], bounds, dash)
            .expect("finite visible spans");
        let lines: Vec<_> = spans.iter().filter_map(ProjectedStrokeSpan::line).collect();
        assert!(lines.len() > 1 && lines.len() < 1024);
        assert!((lines.iter().map(|line| line.length).sum::<f64>() - 6.0).abs() < 1e-10);
        assert!(!lines[0].smooth_start && lines[1..].iter().all(|line| line.smooth_start));
        let fill = projected
            .solid_outline(bounds)
            .expect("finite projected outline");
        let dashes = projected
            .deferred(vec![2.0, 1.0], 0.0)
            .outline([0.0, 0.0, 96.0, 56.0])
            .expect("finite projected dashes");
        let inside = |outline, x, y| {
            canvas_path_contains(outline, Point2D::new(Length(x), Length(y)), false)
        };
        assert!(inside(&fill, 42.5, 38.0));
        assert!(!inside(&fill, 26.0, 38.0));
        assert!(inside(&dashes, 33.0, 34.0));
        assert!(!inside(&dashes, 39.0, 37.0));

        // The curve is flat in the picture but has substantial curvature in
        // pen space. Dash placement must use the latter's arc length.
        let pen = ProjectedCanvasPen::new(2.0, 0, Transform2D::scale(1e-160, 2.0), false)
            .expect("finite pen");
        let parabola =
            ProjectedCanvasPath::new("M0 0 Q1 0 2 2", pen, 0, 10.0).expect("finite parabola");
        let spans = parabola
            .visible_spans(&parabola.contours[0], bounds, dash)
            .expect("finite visible spans");
        let edges: Vec<_> = spans.iter().filter_map(ProjectedStrokeSpan::line).collect();
        let length = edges.iter().map(|line| line.length).sum::<f64>();
        let exact = 5.0_f64.sqrt() + 0.5 * 2.0_f64.asinh();
        assert!((length - exact).abs() <= 1e-4, "{length} vs {exact}");
        assert_eq!(edges[0].frames[0].direction, vector(1.0, 0.0));
    }

    #[test]
    fn projected_curve_clipping_keeps_visible_ink_and_hidden_dash_phase() {
        let pen = ProjectedCanvasPen::new(3e-160, 0, Transform2D::scale(1e160, 2.0), false)
            .expect("finite pen");
        let bounds = [0.0, 0.0, 96.0, 56.0];
        let wide = ProjectedCanvasPath::new(
            "M32.5e-160 16 C32.5e-160 16 1e-140 1e20 1e-140 -1e20",
            pen,
            0,
            10.0,
        )
        .expect("finite cubic");
        let spans = wide
            .visible_spans(&wide.contours[0], bounds, None)
            .expect("visible cubic");
        assert!(spans.len() < 1024);
        assert!(
            spans
                .iter()
                .any(|span| matches!(span, ProjectedStrokeSpan::Hidden(_)))
        );
        let outline = wide.solid_outline(bounds).expect("visible outline");
        let inside = |outline, x, y| {
            canvas_path_contains(outline, Point2D::new(Length(x), Length(y)), false)
        };
        assert!(inside(&outline, 36.5, 39.5));
        assert!(!inside(&outline, 42.5, 39.5));

        let pattern = ProjectedCanvasPath::new(
            "M-1e-140 0 Q-2e-140 8 -1e-140 0 L32.5e-160 16 V25",
            pen,
            0,
            10.0,
        )
        .expect("finite dashed path");
        let spans = pattern
            .visible_spans(
                &pattern.contours[0],
                bounds,
                Some(ProjectedCurveDash {
                    period: 3.0,
                    tolerance: 1e-4,
                }),
            )
            .expect("visible dashed spans");
        assert!(
            matches!(spans.first(), Some(ProjectedStrokeSpan::Hidden(phase)) if (*phase - 2.0).abs() < 1e-9)
        );
        let ink = pattern
            .deferred(vec![2.0, 1.0], 0.0)
            .outline(bounds)
            .expect("visible dashes");
        assert!(inside(&ink, 32.5, 35.5));
        assert!(!inside(&ink, 32.5, 37.5));
        assert!(inside(&ink, 32.5, 39.5));
    }

    #[test]
    fn projected_dashes_keep_authored_joins_cuts_and_closed_seams() {
        let open = "M0 6 V0 H6";
        let closed = "M0 0 H6 V6 H0 Z";
        let dash = |path, lengths| {
            projected_test_path(path, 2.0, 0, 0, 10.0, Transform2D::IDENTITY, false)
                .expect("finite path")
                .deferred(lengths, 0.0)
                .outline([-3.0, -3.0, 9.0, 9.0])
                .expect("finite visible dash outline")
        };
        let corner = Point2D::new(Length(-0.75), Length(-0.75));
        assert!(canvas_path_contains(
            &dash(open, vec![10.0, 3.0]),
            corner,
            false
        ));
        assert!(!canvas_path_contains(
            &dash(open, vec![6.0, 0.0]),
            corner,
            false
        ));
        assert!(canvas_path_contains(
            &dash(closed, vec![11.0, 6.0]),
            corner,
            false
        ));
        assert!(!canvas_path_contains(
            &dash(closed, vec![10.0, 4.0]),
            corner,
            false
        ));
    }

    #[test]
    fn projected_dashes_carry_clipped_phase_and_place_vertex_dots_once() {
        let padded = ClippedDashSpan {
            first: point(0.0, -2.0),
            last: point(0.0, 35.0),
            length: 18.5,
        };
        assert_eq!(padded.point_at(1.0), point(0.0, 0.0));

        let outline = projected_test_path(
            "M0 -1152921504606846976 V35 H10 V55",
            2.0,
            0,
            0,
            10.0,
            Transform2D::IDENTITY,
            false,
        )
        .expect("finite wide path")
        .deferred(vec![4.0, 2.0], 2.0)
        .outline([-2.0, 24.0, 14.0, 56.0])
        .expect("finite clipped dash outline");
        let inside =
            |path, x, y| canvas_path_contains(path, Point2D::new(Length(x), Length(y)), false);
        assert!(inside(&outline, 0.0, 32.5));
        assert!(!inside(&outline, 0.0, 34.5));
        assert!(inside(&outline, 10.0, 35.5));
        assert!(!inside(&outline, 10.0, 37.0));
        assert!(inside(&outline, 10.0, 39.0));

        let dot = projected_test_path(
            "M0 0 H6 L9 4",
            2.0,
            2,
            0,
            10.0,
            Transform2D::IDENTITY,
            false,
        )
        .expect("finite polyline")
        .deferred(vec![0.0, 6.0], 0.0)
        .outline([-2.0, -2.0, 12.0, 6.0])
        .expect("finite dash dots");
        assert!(inside(&dot, 6.0, 0.0));
        assert!(!inside(&dot, 6.9, 0.9));
    }

    #[test]
    fn projected_polyline_preserves_caps_and_outside_join_coverage() {
        let make = |cap, join, limit| {
            projected_test_path(
                "M0 4 V0 H4",
                2.0,
                cap,
                join,
                limit,
                Transform2D::scale(2.0, 1.0),
                false,
            )
            .and_then(|path| path.solid_outline([-4.0, -4.0, 14.0, 8.0]))
            .expect("valid finite polyline")
        };
        let inside =
            |path, x, y| canvas_path_contains(path, Point2D::new(Length(x), Length(y)), false);
        let miter = make(0, 0, 10.0);
        let clipped_miter = make(0, 0, 1.2);
        let round = make(1, 1, 10.0);
        let bevel = make(2, 2, 10.0);
        assert!(inside(&miter, -1.8, -0.8));
        assert!(!inside(&clipped_miter, -1.8, -0.8));
        assert!(!inside(&round, -1.8, -0.8));
        assert!(inside(&round, -1.0, -0.7));
        assert!(!inside(&bevel, -1.0, -0.7));
        assert!(!inside(&miter, 8.25, 0.0));
        assert!(inside(&round, 9.75, 0.0));
        assert!(!inside(&round, 9.75, 0.75));
        assert!(inside(&bevel, 9.75, 0.75));
    }

    #[test]
    fn svg_arcs_omit_equal_endpoints_and_connect_zero_radii_with_a_line() {
        let path = "M 2 3 A 10 10 0 1 1 2 3 A 0 4 0 0 1 10 3";
        assert_eq!(
            canvas_transform_path(path, Transform2D::IDENTITY),
            " M 2 3 L 10 3"
        );
    }

    #[test]
    fn svg_arcs_correct_even_subnormal_radii_to_reach_the_endpoint() {
        let path = "M 10 20 A 1e-320 1e-320 0 0 1 30 20 A 1e-320 1e-320 0 0 1 10 20 Z";
        let outline = canvas_transform_path(path, Transform2D::IDENTITY);
        assert_eq!(outline.matches(" C ").count(), 4);
        assert!(canvas_path_contains(
            &outline,
            Point2D::new(Length(20.0), Length(18.0)),
            false
        ));
    }

    #[test]
    fn exact_path_numbers_work_with_implicit_lines_and_packed_arc_flags() {
        let path = "M-33333333333333323,4 -33333333333333321,4 A2 2 0 01-33333333333333319 4 h1";
        let transform = Transform2D::from_coefficients([3.0, 0.0, 0.0, 1.0, 1e17, 0.0]);
        let outline = canvas_transform_path(path, transform);
        assert!(outline.starts_with(" M 31 4 L 37 4 C "), "{outline}");
        assert!(outline.ends_with(" 43 4 L 46 4"), "{outline}");
        assert_eq!(
            canvas_path_last_point(&outline),
            Point2D::new(Length(46.0), Length(4.0))
        );
    }

    #[test]
    fn svg_arc_subdivision_is_bounded_at_the_limits_of_f64_precision() {
        let turn = std::f64::consts::TAU;
        assert_eq!(svg_arc_steps(turn, 10.0), 4);
        assert!(svg_arc_steps(turn, 10_000.0) > 4);
        assert!(svg_arc_steps(turn, f64::MAX) < 512);
    }
}

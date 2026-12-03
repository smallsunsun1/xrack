use super::canvas_path_number::{
    may_need_exact_coordinates, path_number_remainder, write_path_number,
};
use crate::{Length, Point2D, Transform2D, Vector2D};
use lyon_tessellation::geom::{
    CubicBezierSegment, Point, QuadraticBezierSegment, Vector, point, vector,
};
use std::{
    collections::VecDeque,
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

    pub(super) fn inset(self, border: f64) -> Self {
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

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ProjectedCanvasLine {
    start: Point<f64>,
    end: Point<f64>,
    tangent: Vector<f64>,
    normal: Vector<f64>,
    length: f64,
    cap: usize,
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
        let delta = Vector2D::new(Length(to.x.0 - from.x.0), Length(to.y.0 - from.y.0));
        let delta = if path_in_canvas_space {
            let [a, b, c, d, _, _] = transform.coefficients();
            let linear = Transform2D::from_coefficients([a, b, c, d, 0.0, 0.0]);
            linear.inverse()?.map_vector(delta)
        } else {
            delta
        };
        let delta = vector(delta.x.0, delta.y.0);
        let length = delta.x.hypot(delta.y);
        if !length.is_finite() {
            return None;
        }
        let direction = if length == 0.0 {
            vector(1.0, 0.0)
        } else {
            delta / length
        };
        let map_vector = |v: Vector<f64>| {
            let mapped = transform.map_vector(Vector2D::new(Length(v.x), Length(v.y)));
            vector(mapped.x.0, mapped.y.0)
        };
        let map_point = |p: Point2D| {
            let mapped = if path_in_canvas_space {
                p
            } else {
                transform.map_point(p)
            };
            point(mapped.x.0, mapped.y.0)
        };
        let half = width * 0.5;
        let tangent = map_vector(direction * half);
        let normal = map_vector(vector(-direction.y, direction.x) * half);
        let (start, end) = (map_point(from), map_point(to));
        if !start.is_finite() || !end.is_finite() || !tangent.is_finite() || !normal.is_finite() {
            return None;
        }
        Some(Self {
            start,
            end,
            tangent,
            normal,
            length,
            cap,
        })
    }

    pub(super) fn solid_outline(&self) -> String {
        let mut segments = Vec::new();
        if self.length > 0.0 || self.cap == 1 {
            self.push_outline(self.start, self.end, &mut segments);
        }
        write_canvas_path(segments.into_iter().map(Ok))
    }

    pub(super) fn dashed(self, mut lengths: Vec<f64>, offset: f64) -> ProjectedCanvasDash {
        if lengths.len() % 2 != 0 {
            lengths.extend_from_within(..);
        }
        let period = lengths.iter().sum();
        ProjectedCanvasDash {
            line: self,
            lengths: lengths.into_boxed_slice(),
            period,
            offset: if offset.is_finite() { offset } else { 0.0 },
        }
    }

    fn push_outline(
        &self,
        mut start: Point<f64>,
        mut end: Point<f64>,
        segments: &mut Vec<SimplePathSegment>,
    ) {
        let (tangent, normal) = (self.tangent, self.normal);
        if self.cap == 2 {
            start -= tangent;
            end += tangent;
        }
        let a = start - normal;
        segments.push(SimplePathSegment::MoveTo { x: a.x, y: a.y });
        for (center, normal, tangent) in [(end, normal, tangent), (start, -normal, -tangent)] {
            let p = center - normal;
            let q = center + normal;
            segments.push(SimplePathSegment::LineTo { x: p.x, y: p.y });
            if self.cap == 1 {
                let tip = center + tangent;
                let handle = (4.0 / 3.0) * (std::f64::consts::FRAC_PI_8).tan();
                for (a, b, end) in [
                    (p + tangent * handle, tip - normal * handle, tip),
                    (tip + normal * handle, q + tangent * handle, q),
                ] {
                    segments.push(SimplePathSegment::CurveTo {
                        x1: a.x,
                        y1: a.y,
                        x2: b.x,
                        y2: b.y,
                        x: end.x,
                        y: end.y,
                    });
                }
            } else {
                segments.push(SimplePathSegment::LineTo { x: q.x, y: q.y });
            }
        }
        segments.push(SimplePathSegment::ClosePath);
    }
}

/// Deferred Canvas ink whose dash phase and pen cannot be represented in f32.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedCanvasDash {
    line: ProjectedCanvasLine,
    lengths: Box<[f64]>,
    period: f64,
    offset: f64,
}

impl ProjectedCanvasDash {
    /// Expand only dashes that can reach this drawing region in Canvas coordinates.
    pub fn outline(&self, mut bounds: [f64; 4]) -> Result<String, &'static str> {
        const TOO_DENSE: &str = "Canvas path dash pattern is too dense in the current transform";
        const INVALID_RANGE: &str = "Canvas dash projection is outside the floating-point range";
        const MAX_INTERVALS: usize = 262_144;

        let line = &self.line;
        let period = self.period;
        if !period.is_finite() {
            return Err("Canvas stroke dash period is outside the floating-point range");
        }
        if period == 0.0 || line.length == 0.0 {
            return Ok(String::new());
        }
        for (axis, (normal, tangent)) in [
            (line.normal.x, line.tangent.x),
            (line.normal.y, line.tangent.y),
        ]
        .into_iter()
        .enumerate()
        {
            let cap = if line.cap == 0 { 0.0 } else { tangent.abs() };
            let padding = normal.abs() + cap;
            bounds[axis] -= padding;
            bounds[axis + 2] += padding;
        }

        let [original_start, original_end] =
            [[line.start.x, line.start.y], [line.end.x, line.end.y]];
        let Some([first, last]) = canvas_clip_line([original_start, original_end], bounds)? else {
            return Ok(String::new());
        };
        let delta = [
            original_end[0] - original_start[0],
            original_end[1] - original_start[1],
        ];
        let axis = usize::from(delta[1].abs() > delta[0].abs());
        let unit = (line.length / delta[axis]).abs();
        let direction = delta[axis].signum();
        let extent = (last[axis] - first[axis]).abs();
        let visible_length = extent * unit;
        if !unit.is_finite() || unit == 0.0 || !visible_length.is_finite() {
            return Err(INVALID_RANGE);
        }
        if visible_length == 0.0 {
            return Ok(String::new());
        }
        if (visible_length / period) * self.lengths.len() as f64 > MAX_INTERVALS as f64 {
            return Err(TOO_DENSE);
        }

        let reduce = |position: f64| {
            let product = position * unit;
            product % period + position.mul_add(unit, -product) % period
        };
        // Subtract the phases rather than the endpoints, so clipping a long
        // offscreen prefix keeps the low bits of the on-screen offset.
        let advance = direction * (reduce(first[axis]) - reduce(original_start[axis]));
        let mut phase = ((advance % period) + (self.offset % period)).rem_euclid(period);
        if !phase.is_finite() {
            return Err(INVALID_RANGE);
        }
        if phase == period {
            phase = period.next_down();
        }
        let mut index = 0;
        for &length in self.lengths.iter() {
            if phase == 0.0 || phase < length || index + 1 == self.lengths.len() {
                break;
            }
            phase -= length;
            index += 1;
        }

        let first = point(first[0], first[1]);
        let delta = vector(last[0], last[1]) - first.to_vector();
        let point_at = |distance: f64| {
            let t = distance / visible_length;
            point(delta.x.mul_add(t, first.x), delta.y.mul_add(t, first.y))
        };
        let mut travelled = 0.0;
        let mut remainder = (self.lengths[index] - phase).max(0.0);
        let mut segments = Vec::new();
        let finish = |segments: Vec<_>| {
            let has_ink = !segments.is_empty();
            let outline = write_canvas_path(segments.into_iter().map(Ok));
            if outline.is_empty() && has_ink {
                Err(INVALID_RANGE)
            } else {
                Ok(outline)
            }
        };
        for _ in 0..MAX_INTERVALS {
            let left = visible_length - travelled;
            if left == 0.0 && remainder > 0.0 {
                return finish(segments);
            }
            let step = remainder.min(left);
            let end = if step == left {
                visible_length
            } else {
                travelled + step
            };
            if index % 2 == 0 {
                let dot =
                    line.cap != 0 && self.lengths[index] == 0.0 && self.lengths[index + 1] > 0.0;
                if end > travelled || dot {
                    line.push_outline(point_at(travelled), point_at(end), &mut segments);
                }
            }
            if step < remainder {
                return finish(segments);
            }
            travelled = end;
            index = (index + 1) % self.lengths.len();
            remainder = self.lengths[index];
        }
        Err(TOO_DENSE)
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

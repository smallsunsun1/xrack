use crate::{Length, Point2D, Transform2D};
use lyon_tessellation::geom::{
    CubicBezierSegment, Point, QuadraticBezierSegment, Vector, point, vector,
};
use std::fmt::Write;
use svgtypes::{SimplePathSegment, SimplifyingPathParser};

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
    let first = center + radial * r;
    if !first.is_finite() {
        return String::new();
    }
    let join = if join { 'L' } else { 'M' };
    let mut result = format!(" {join} {} {}", first.x, first.y);
    if r == 0.0 || sweep == 0.0 {
        return result;
    }
    let delta = sweep.to_radians() * direction;
    let end = if sweep == 360.0 {
        first
    } else {
        let (sin, cos) = (angle + delta).sin_cos();
        center + vector(cos, sin) * r
    };
    if append_circle_curves(&mut result, first, radial, r, delta, end) {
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
    let first = c + u * distance;
    let last = c + v * distance;
    if !first.is_finite() || !last.is_finite() {
        return String::new();
    }
    let direction = -cross.signum();
    let radial = vector(-u.y * direction, u.x * direction);
    let sweep = cross.abs().atan2(-u.dot(v)) * direction;
    let mut result = format!(" L {} {}", first.x, first.y);
    if append_circle_curves(&mut result, first, radial, r, sweep, last) {
        result
    } else {
        String::new()
    }
}

fn append_circle_curves(
    output: &mut String,
    first: Point<f64>,
    radial: Vector<f64>,
    radius: f64,
    sweep: f64,
    last: Point<f64>,
) -> bool {
    // An angular subdivision keeps the approximation independent of local
    // units. Small segments keep the radial error below pixel resolution
    // for ordinarily sized Canvas geometry.
    let count = (sweep.abs() / (std::f64::consts::PI / 12.0)).ceil() as u32;
    let step = sweep / f64::from(count);
    let handle = ((4.0 / 3.0) * (step * 0.25).tan()) * radius;
    let tangent = |radial: Vector<f64>| vector(-radial.y, radial.x);
    let mut previous = first;
    let mut previous_radial = radial;
    for index in 1..=count {
        let (sin, cos) = (step * f64::from(index)).sin_cos();
        let current_radial = vector(
            radial.x * cos - radial.y * sin,
            radial.x * sin + radial.y * cos,
        );
        let end = if index == count {
            last
        } else {
            first + (current_radial - radial) * radius
        };
        let a = previous + tangent(previous_radial) * handle;
        let b = end - tangent(current_radial) * handle;
        if !a.is_finite()
            || !b.is_finite()
            || !end.is_finite()
            || write!(
                output,
                " C {} {} {} {} {} {}",
                a.x, a.y, b.x, b.y, end.x, end.y
            )
            .is_err()
        {
            return false;
        }
        previous = end;
        previous_radial = current_radial;
    }
    true
}

/// Freeze an SVG path in the coordinate space of the supplied transform.
pub fn canvas_transform_path(commands: &str, transform: Transform2D) -> String {
    transform_path_segments(SimplifyingPathParser::from(commands), transform)
}

/// Transform absolute segments that continue the caller's current subpath.
#[doc(hidden)]
pub fn canvas_transform_path_continuation(commands: &str, transform: Transform2D) -> String {
    // The SVG parser expects a move. The caller owns the real starting
    // point, so only emit the transformed continuation.
    let path = format!("M 0 0 {commands}");
    transform_path_segments(
        SimplifyingPathParser::from(path.as_str()).skip(1),
        transform,
    )
}

fn transform_path_segments(
    segments: impl Iterator<Item = Result<SimplePathSegment, svgtypes::Error>>,
    transform: Transform2D,
) -> String {
    let build = || {
        let mut output = String::new();
        for segment in segments {
            let (opcode, points, count) = segment_coordinates(segment.ok()?);
            write!(output, " {opcode}").ok()?;
            for [x, y] in points.into_iter().take(count) {
                let mapped = transform.map_point(Point2D::new(Length(x), Length(y)));
                if !mapped.x.0.is_finite() || !mapped.y.0.is_finite() {
                    return None;
                }
                write!(output, " {} {}", mapped.x.0, mapped.y.0).ok()?;
            }
        }
        Some(output)
    };
    build().unwrap_or_default()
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
    for segment in SimplifyingPathParser::from(commands) {
        let (_, points, count) = segment_coordinates(segment.ok()?);
        for [x, y] in points.into_iter().take(count) {
            let mapped = transform.map_point(Point2D::new(Length(x), Length(y)));
            for (axis, value) in [mapped.x.0, mapped.y.0].into_iter().enumerate() {
                if !value.is_finite() {
                    return None;
                }
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
    }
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
    for segment in SimplifyingPathParser::from(commands) {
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
    for segment in SimplifyingPathParser::from(commands) {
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

use crate::{Length, Point2D, Transform2D};
use lyon_tessellation::geom::{CubicBezierSegment, Point, QuadraticBezierSegment, point};
use std::fmt::Write;
use svgtypes::{SimplePathSegment, SimplifyingPathParser};

/// Build a circular SVG arc from angles measured clockwise in degrees.
pub fn canvas_arc(
    center: Point2D,
    radius: Length,
    start: f64,
    end: f64,
    clockwise: bool,
    join: bool,
) -> String {
    let (x, y, r) = (center.x.0, center.y.0, radius.0);
    if !valid(point(x, y)) || !r.is_finite() || r < 0.0 || !start.is_finite() || !end.is_finite() {
        return String::new();
    }
    let direction = if clockwise { 1.0 } else { -1.0 };
    let difference = (end - start) * direction;
    let sweep = if difference >= 360.0 {
        360.0
    } else {
        ((end.rem_euclid(360.0) - start.rem_euclid(360.0)) * direction).rem_euclid(360.0)
    };
    let start = start.rem_euclid(360.0);
    let at = |angle: f64| {
        let (sin, cos) = angle.to_radians().sin_cos();
        [x + r * cos, y + r * sin]
    };
    let first = at(start);
    if !valid(point(first[0], first[1])) {
        return String::new();
    }
    let join = if join { 'L' } else { 'M' };
    let [sx, sy] = first;
    let mut result = format!(" {join} {sx} {sy}");
    if r == 0.0 || sweep == 0.0 {
        return result;
    }
    let arc = |output: &mut String, [x, y]: [f64; 2], large: bool| {
        valid(point(x, y))
            && write!(
                output,
                " A {r} {r} 0 {} {} {x} {y}",
                u8::from(large),
                u8::from(clockwise)
            )
            .is_ok()
    };
    let ok = if sweep == 360.0 {
        // SVG considers coincident endpoints an empty arc.
        arc(&mut result, at(start + direction * 180.0), false) && arc(&mut result, first, false)
    } else {
        arc(&mut result, at(start + direction * sweep), sweep > 180.0)
    };
    if ok { result } else { String::new() }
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
    if !valid(p) || !valid(c) || !valid(n) || !r.is_finite() || r < 0.0 {
        return String::new();
    }
    let u = p - c;
    let v = n - c;
    let fallback = || format!(" L {} {}", c.x, c.y);
    if r == 0.0 || u.square_length() == 0.0 || v.square_length() == 0.0 {
        return fallback();
    }
    let u = u.normalize();
    let v = v.normalize();
    let cross = u.cross(v);
    if cross.abs() <= 1e-12 {
        return fallback();
    }
    let distance = r * (1.0 + u.dot(v).clamp(-1.0, 1.0)) / cross.abs();
    let first = c + u * distance;
    let last = c + v * distance;
    if !valid(first) || !valid(last) {
        return String::new();
    }
    format!(
        " L {} {} A {r} {r} 0 0 {} {} {}",
        first.x,
        first.y,
        u8::from(cross < 0.0),
        last.x,
        last.y
    )
}

/// Freeze an SVG path in the coordinate space of the supplied transform.
pub fn canvas_transform_path(commands: &str, transform: Transform2D) -> String {
    let build = || {
        let mut output = String::new();
        for segment in SimplifyingPathParser::from(commands) {
            let (opcode, points) = match segment.ok()? {
                SimplePathSegment::MoveTo { x, y } => ('M', [[x, y], [0.0; 2], [0.0; 2]]),
                SimplePathSegment::LineTo { x, y } => ('L', [[x, y], [0.0; 2], [0.0; 2]]),
                SimplePathSegment::Quadratic { x1, y1, x, y } => {
                    ('Q', [[x1, y1], [x, y], [0.0; 2]])
                }
                SimplePathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => ('C', [[x1, y1], [x2, y2], [x, y]]),
                SimplePathSegment::ClosePath => ('Z', [[0.0; 2]; 3]),
            };
            let count = match opcode {
                'C' => 3,
                'Q' => 2,
                'Z' => 0,
                _ => 1,
            };
            write!(output, " {opcode}").ok()?;
            for [x, y] in points.into_iter().take(count) {
                let mapped = transform.map_point(Point2D::new(Length(x), Length(y)));
                if !valid(point(mapped.x.0, mapped.y.0)) {
                    return None;
                }
                write!(output, " {} {}", mapped.x.0, mapped.y.0).ok()?;
            }
        }
        Some(output)
    };
    build().unwrap_or_default()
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
                if !valid(to) {
                    return false;
                }
                hit.line(current, to);
                current = to;
            }
            SimplePathSegment::Quadratic { x1, y1, x, y } => {
                let to = point(x, y);
                let ctrl = point(x1, y1);
                if !valid(to) || !valid(ctrl) {
                    return false;
                }
                hit.curve(
                    &QuadraticBezierSegment {
                        from: current,
                        ctrl,
                        to,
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
                if !valid(to) || !valid(ctrl1) || !valid(ctrl2) {
                    return false;
                }
                hit.curve(&CubicBezierSegment {
                    from: current,
                    ctrl1,
                    ctrl2,
                    to,
                });
                current = to;
            }
            SimplePathSegment::ClosePath => {
                hit.line(current, start);
                current = start;
            }
        }
        if !valid(current) {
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

fn valid(position: Point<f64>) -> bool {
    position.x.abs() <= 1_000_000.0 && position.y.abs() <= 1_000_000.0
}

struct Winding {
    position: Point<f64>,
    crossings: i64,
    boundary: bool,
}

impl Winding {
    fn crossing_direction(&self, from_y: f64, to_y: f64) -> i64 {
        let y = self.position.y;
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
        let offset = self.position - from;
        let edge = to - from;
        let side = edge.cross(offset);
        if side == 0.0 && offset.dot(edge) >= 0.0 && (self.position - to).dot(edge) <= 0.0 {
            self.boundary = true;
        }
        let direction = self.crossing_direction(from.y, to.y);
        if (direction > 0 && side > 0.0) || (direction < 0 && side < 0.0) {
            self.crossings += direction;
        }
    }

    fn curve(&mut self, curve: &CubicBezierSegment<f64>) {
        let (min_y, max_y) = curve.fast_bounding_range_y();
        let (min_x, max_x) = curve.fast_bounding_range_x();
        let position = self.position;
        let magnitude = min_x
            .abs()
            .max(max_x.abs())
            .max(min_y.abs())
            .max(max_y.abs());
        let tolerance = 64.0 * f64::EPSILON * magnitude.max(1.0);
        if position.y < min_y - tolerance
            || position.y > max_y + tolerance
            || position.x > max_x + tolerance
        {
            return;
        }
        if position.x < min_x - tolerance {
            self.crossings += self.crossing_direction(curve.from.y, curve.to.y);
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
            *curve
        };
        extrema_curve.for_each_y_monotonic_range(&mut |range| {
            let from = curve.sample(range.start);
            let to = curve.sample(range.end);
            let y = position.y.clamp(from.y.min(to.y), from.y.max(to.y));
            if (position.y - y).abs() > tolerance {
                return;
            }
            if from.y == to.y {
                let (left, right) = curve.split_range(range).bounding_range_x();
                self.boundary |=
                    left < right && (left - tolerance..=right + tolerance).contains(&position.x);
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
            self.boundary |= (x - position.x).abs() <= tolerance;
            if x > position.x {
                self.crossings += self.crossing_direction(from.y, to.y);
            }
        });
    }
}

//! Path encoding, chart scaling and editor geometry. Layout, theme and
//! pointer capture remain in the component and share these calculations.
use crate::{Length, Point3D, Quaternion3D, Vector3D, clamp_float, max_float, min_float, world::*};
use std::fmt::Write;

pub fn coordinate(value: Length) -> String {
    if value.0.abs() >= 4503599627370496. {
        format!("{:.0}", value.0)
    } else {
        value.0.to_string()
    }
}
fn coord(value: f64) -> String {
    coordinate(Length(value))
}
pub fn move_to(x: Length, y: Length) -> String {
    format!(" M {} {}", coordinate(x), coordinate(y))
}
pub fn line_to(x: Length, y: Length) -> String {
    format!(" L {} {}", coordinate(x), coordinate(y))
}
pub fn quadratic(cx: Length, cy: Length, x: Length, y: Length) -> String {
    format!(
        " Q {} {} {} {}",
        coordinate(cx),
        coordinate(cy),
        coordinate(x),
        coordinate(y)
    )
}
pub fn cubic(ax: Length, ay: Length, bx: Length, by: Length, x: Length, y: Length) -> String {
    format!(
        " C {} {} {} {} {} {}",
        coordinate(ax),
        coordinate(ay),
        coordinate(bx),
        coordinate(by),
        coordinate(x),
        coordinate(y)
    )
}
pub fn arc_to(
    rx: Length,
    ry: Length,
    angle: f64,
    large: bool,
    clockwise: bool,
    x: Length,
    y: Length,
) -> String {
    format!(
        " A {} {} {} {} {} {} {}",
        rx.0.abs(),
        ry.0.abs(),
        angle,
        u8::from(large),
        u8::from(clockwise),
        coordinate(x),
        coordinate(y)
    )
}
fn edges(path: String, w: f64, h: f64) -> String {
    format!("{} h {} v {} h {} Z", path, coord(w), coord(h), coord(-w))
}
pub fn rect_path(x: Length, y: Length, width: Length, height: Length) -> String {
    edges(move_to(x, y), width.0, height.0)
}
/// Command rectangles normalize negative extents and use quadratic corners.
/// Canvas rounded paths retain the authored winding and use elliptical arcs.
pub fn rounded_path(
    x: Length,
    y: Length,
    width: Length,
    height: Length,
    rx: Length,
    ry: Length,
    elliptical: bool,
) -> String {
    let (w, h) = (width.0.abs(), height.0.abs());
    let (left, top) = (min_float(width.0, 0.), min_float(height.0, 0.));
    let (rx, ry) = if elliptical {
        (clamp_float(rx.0, 0., w / 2.), clamp_float(ry.0, 0., h / 2.))
    } else {
        let r = clamp_float(rx.0, 0., w.min(h) / 2.);
        (r, r)
    };
    let mut path = move_to(x, y);
    if elliptical && (rx == 0. || ry == 0.) {
        return edges(path, width.0, height.0);
    }
    if elliptical || left != 0. || top != 0. {
        let _ = write!(path, " m {} {}", coord(left), coord(top));
    }
    if rx == 0. || ry == 0. {
        return edges(path, w, h);
    }
    let (dw, dh) = (w - 2. * rx, h - 2. * ry);
    let _ = write!(path, " m {} 0 h {}", coord(rx), coord(dw));
    for (i, (sx, sy)) in [(rx, ry), (-rx, ry), (-rx, -ry), (rx, -ry)]
        .into_iter()
        .enumerate()
    {
        if elliptical {
            let _ = write!(path, " a {rx} {ry} 0 0 1 {} {}", coord(sx), coord(sy));
        } else {
            let (dx, dy) = if i % 2 == 0 { (sx, 0.) } else { (0., sy) };
            let _ = write!(
                path,
                " q {} {} {} {}",
                coord(dx),
                coord(dy),
                coord(sx),
                coord(sy)
            );
        }
        if let Some((letter, n)) = [('v', dh), ('h', -dw), ('v', -dh)].get(i) {
            let _ = write!(path, " {letter} {}", coord(*n));
        }
    }
    path.push_str(" Z");
    path
}
pub fn ellipse_path(x: Length, y: Length, w: Length, h: Length) -> String {
    if !(w.0 > 0. && h.0 > 0.) {
        return String::new();
    }
    let (a, b) = (w.0 / 2., h.0 / 2.);
    format!(
        "{} m 0 {} a {a} {b} 0 1 0 {} 0 a {a} {b} 0 1 0 {} 0 Z",
        move_to(x, y),
        coord(b),
        coordinate(w),
        coord(-w.0)
    )
}
pub fn clip(a: CanvasClip, b: CanvasClip, union: bool) -> CanvasClip {
    if !a.enabled {
        return b;
    }
    if !b.enabled {
        return a;
    }
    let (near, far): (fn(f64, f64) -> f64, fn(f64, f64) -> f64) = if union {
        (min_float, max_float)
    } else {
        (max_float, min_float)
    };
    let x = near(a.x.0, b.x.0);
    let y = near(a.y.0, b.y.0);
    let width = far(a.x.0 + a.width.0, b.x.0 + b.width.0) - x;
    let height = far(a.y.0 + a.height.0, b.y.0 + b.height.0) - y;
    CanvasClip {
        enabled: true,
        x: Length(x),
        y: Length(y),
        width: Length(if union { width } else { width.max(0.) }),
        height: Length(if union { height } else { height.max(0.) }),
    }
}

pub fn tick_step(span: f64, count: i64) -> f64 {
    let raw = span / count.saturating_sub(1).max(1) as f64;
    let power = 10_f64.powf((raw.ln() / 10_f64.ln()).floor());
    let factor = raw / power;
    let step = power
        * if factor <= 1. {
            1.
        } else if factor <= 2. {
            2.
        } else if factor <= 5. {
            5.
        } else {
            10.
        };
    if step.is_finite() && step > 0. {
        step
    } else {
        0.
    }
}
pub fn time_step(span: f64, count: i64, unit: ChartTimeUnit) -> f64 {
    match unit {
        ChartTimeUnit::Numeric => tick_step(span, count),
        ChartTimeUnit::Days => tick_step(span, count).max(1.),
        ChartTimeUnit::Seconds => {
            let raw = span / count.saturating_sub(1).max(1) as f64;
            if raw >= 43200. {
                return 86400. * tick_step(span / 86400., count).max(1.);
            }
            [
                1., 5., 15., 30., 60., 300., 900., 1800., 3600., 10800., 21600., 43200.,
            ]
            .into_iter()
            .find(|&n| raw < n)
            .unwrap_or(1.)
        }
    }
}
pub fn first_tick(min: f64, step: f64) -> f64 {
    let offset = (-min).rem_euclid(step);
    min + if offset < step * 1e-7 || step - offset < step * 1e-7 {
        0.
    } else {
        offset
    }
}
fn adjusted_count(min: f64, max: f64, step: f64) -> i64 {
    if step <= 0. {
        return 0;
    }
    crate::floor_to_int((max - first_tick(min, step)) / step + 1e-7).saturating_add(1)
}
pub fn tick_count(min: f64, max: f64, step: f64, count: i64) -> i64 {
    let n = adjusted_count(min, max, step);
    if (2..=16).contains(&n) {
        n
    } else {
        count.clamp(2, 16)
    }
}
pub fn tick_value(min: f64, max: f64, step: f64, count: i64, index: i64) -> f64 {
    if (2..=16).contains(&adjusted_count(min, max, step)) {
        first_tick(min, step) + index as f64 * step
    } else {
        min + (max - min) * index as f64 / count.saturating_sub(1) as f64
    }
}
pub fn axis(mut axis: ChartAxis3D, low: f64, high: f64) -> ChartAxis3D {
    let explicit = axis.maximum > axis.minimum && (axis.maximum - axis.minimum).is_finite();
    if !explicit {
        let (min, max) = if !axis.labels.is_empty() {
            (-0.5, axis.labels.len() as f64 - 0.5)
        } else if !(high - low).is_finite() {
            (-1., 1.)
        } else if high > low {
            (low, high)
        } else {
            (
                low - (low.abs() * 0.05).max(0.5),
                high + (high.abs() * 0.05).max(0.5),
            )
        };
        axis.minimum = min;
        axis.maximum = max;
    }
    axis.segments = if axis.segments > 0 {
        axis.segments.min(12)
    } else {
        4
    };
    axis
}
pub fn chart_path(s: ChartSegment) -> String {
    let x = |v: f64| clamp_float((v - s.left) / s.dx, -1024., 1024.) * s.width.0;
    let y = |v: f64| clamp_float((s.top - v) / s.dy, -1024., 1024.) * s.height.0;
    let (ax, ay, bx, by) = (x(s.a.x), y(s.a.y), x(s.b.x), y(s.b.y));
    match s.kind {
        SegmentKind::Line => format!("M {ax} {ay} L {bx} {by}"),
        SegmentKind::Area => format!(
            "M {ax} {} L {ax} {ay} L {bx} {by} L {bx} {} Z",
            s.base.0, s.base.0
        ),
        SegmentKind::Spline => {
            let k = clamp_float(s.smoothness, 0., 1.) / 6.;
            let good = |p: &ChartPoint| p.x.is_finite() && p.y.is_finite();
            let prev = if good(&s.previous) { &s.previous } else { &s.a };
            let next = if good(&s.following) {
                &s.following
            } else {
                &s.b
            };
            format!(
                "M {ax} {ay} C {} {} {} {} {bx} {by}",
                x(s.a.x + (s.b.x - prev.x) * k),
                y(s.a.y + (s.b.y - prev.y) * k),
                x(s.b.x - (next.x - s.a.x) * k),
                y(s.b.y - (next.y - s.a.y) * k)
            )
        }
    }
}

pub fn snap(value: f64, step: f64) -> f64 {
    let units = value / step;
    if step > 0. && units.abs() < 9007199254740992. {
        units.round() * step
    } else {
        value
    }
}
pub fn axis_normal(direction: Vector3D, axis: Vector3D) -> Vector3D {
    axis.cross(direction).cross(axis).normalized()
}
pub fn axis_delta(delta: Vector3D, axis: Vector3D, step: f64, min: f64, max: f64) -> Vector3D {
    let d = clamp_float(snap(delta.dot(axis), step), min, max);
    Vector3D::new(d * axis.x, d * axis.y, d * axis.z)
}
pub fn plane_delta(delta: Vector3D, u: Vector3D, v: Vector3D, step: f64) -> Vector3D {
    let (a, b) = (snap(delta.dot(u), step), snap(delta.dot(v), step));
    Vector3D::new(a * u.x + b * v.x, a * u.y + b * v.y, a * u.z + b * v.z)
}
pub fn transform_member(
    mut m: GizmoGroupMember3D,
    origin: Point3D,
    translation: Point3D,
    rotation: Quaternion3D,
    factor: f64,
) -> GizmoGroupMember3D {
    let p = m.pose.position;
    let delta = rotation.rotate(Vector3D::new(
        (p.x - origin.x) * factor,
        (p.y - origin.y) * factor,
        (p.z - origin.z) * factor,
    ));
    m.pose.position = Point3D::new(
        translation.x + delta.x,
        translation.y + delta.y,
        translation.z + delta.z,
    );
    m.pose.orientation = m.pose.orientation.then(rotation);
    let s = m.pose.scale;
    m.pose.scale = Vector3D::new(s.x * factor, s.y * factor, s.z * factor);
    m
}
pub fn accept_point(
    p: Point3D,
    previous: Point3D,
    has_previous: bool,
    total: f64,
    minimum: f64,
) -> bool {
    let segment = if has_previous {
        (p.x - previous.x).hypot((p.y - previous.y).hypot(p.z - previous.z))
    } else {
        0.
    };
    let limit = if minimum.is_finite() {
        minimum.max(0.)
    } else {
        0.0001
    };
    p.x.is_finite()
        && p.y.is_finite()
        && p.z.is_finite()
        && (total + segment).is_finite()
        && (!has_previous || segment > limit)
}

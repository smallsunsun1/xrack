//! Swept blade collision in world space. Both endpoint segments and the two
//! triangles between them matter, including degenerate and stationary sweeps.
use super::WeaponPose;

pub type Point = [f64; 3];

pub(super) fn lerp<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn segment(p: Point, a: Point, b: Point) -> f64 {
    let edge = sub(b, a);
    let t = (dot(sub(p, a), edge) / dot(edge, edge).max(1e-18)).clamp(0., 1.);
    let d = sub(p, lerp(a, b, t));
    dot(d, d)
}
fn triangle(p: Point, a: Point, b: Point, c: Point) -> f64 {
    let (u, v, q) = (sub(b, a), sub(c, a), sub(p, a));
    let (uu, uv, vv, qu, qv) = (dot(u, u), dot(u, v), dot(v, v), dot(q, u), dot(q, v));
    let det = uu * vv - uv * uv;
    if det > 1e-16 {
        let x = (vv * qu - uv * qv) / det;
        let y = (uu * qv - uv * qu) / det;
        if x >= 0. && y >= 0. && x + y <= 1. {
            let d = std::array::from_fn(|i| q[i] - x * u[i] - y * v[i]);
            return dot(d, d);
        }
    }
    segment(p, a, b).min(segment(p, b, c)).min(segment(p, c, a))
}
pub fn swept_contact(before: WeaponPose, after: WeaponPose, center: Point, radius: f64) -> bool {
    radius.is_finite()
        && radius >= 0.
        && triangle(center, before.grip, before.tip, after.tip).min(triangle(
            center,
            before.grip,
            after.tip,
            after.grip,
        )) <= radius * radius
}

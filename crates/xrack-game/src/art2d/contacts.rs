//! Share collision outlines between movement queries, physics, visibility and
//! signed distance textures. Coordinates here use the artwork's XY plane.
use super::*;
use crate::{
    physics::{Projection, Sweep2D},
    vfx,
};
use xrack_runtime::{PhysicsCollider3D, PhysicsShape3D, Point3D};

pub(super) fn prism(points: &[Point], scale: f32, half_depth: f32) -> Result<PhysicsShape3D> {
    require(
        points.len() >= 3
            && points.iter().copied().all(valid)
            && scale.is_finite()
            && scale > 0.
            && half_depth.is_finite()
            && half_depth > 0.,
        "Invalid collision prism",
    )?;
    let vertices = points
        .iter()
        .flat_map(|[x, y]| {
            [-half_depth, half_depth]
                .map(|z| Point3D::new(f64::from(x * scale), f64::from(y * scale), f64::from(z)))
        })
        .collect::<Vec<_>>();
    PhysicsShape3D::convex_hull(&vertices).ok_or_else(|| "Degenerate collision prism".into())
}

#[derive(Clone, Debug, Default)]
pub struct Boundary {
    edges: Vec<Occluder>,
    projections: Vec<Projection>,
}
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub side: usize,
    pub point: Point,
    pub sweep: Sweep2D,
    pub speed: f32,
}
impl Touch {
    pub fn effect(
        &self,
        program: &vfx::Compiled,
        signal: &vfx::Signal,
        velocity: Point,
    ) -> Result<vfx::Event> {
        let [x, y] = self.point;
        let [a, b] = self.sweep.normal.map(|n| n as f32);
        let event = vfx::Event::external(program, signal, [x, y, 0.])?.with_motion(
            [velocity[0], velocity[1], 0.],
            [a, b, 0.],
            self.speed,
        );
        require(event.valid(program), "Invalid contact event")?;
        Ok(event)
    }
}
pub struct Travel {
    pub position: Point,
    pub velocity: Point,
    pub contacts: Vec<Touch>,
    /// Time left over when all allowed iterations were consumed.
    pub remainder: f32,
}
impl Boundary {
    pub fn new(pairs: impl IntoIterator<Item = (Point, Point)>) -> Result<Self> {
        let mut out = Self::default();
        for (a, b) in pairs {
            require(
                valid(a) && valid(b) && a != b && out.edges.len() < 131072,
                "Invalid collision segment or too many segments",
            )?;
            let segment = Projection::capsule(a.map(f64::from), b.map(f64::from), 0.)
                .ok_or("Invalid capsule")?;
            out.edges.push(Occluder::line(a, b));
            out.projections.push(segment);
        }
        Ok(out)
    }
    pub fn from_paths(paths: &[Contour], world: Transform) -> Result<Self> {
        for path in paths {
            path.validate()?;
        }
        Self::new(
            paths
                .iter()
                .flat_map(|c| c.edges())
                .map(|(a, b)| (world.map(a), world.map(b))),
        )
    }
    pub fn sprite(frame: &Frame, world: Transform) -> Result<Self> {
        let pivot = Transform::trs(mul(frame.pivot, -1.), 0., [1.; 2]);
        Self::from_paths(&frame.collision, pivot.then(world))
    }
    pub fn from_tiles(
        map: &WorldMap,
        layer: &MapLayer,
        bounds: [Point; 2],
        shadows: bool,
    ) -> Result<Self> {
        let window = map.layout.window(bounds.map(|p| sub(p, layer.offset)))?;
        let lines = map.segments(layer.key, window, shadows)?;
        Self::new(
            lines
                .into_iter()
                .map(|(a, b)| (add(a, layer.offset), add(b, layer.offset))),
        )
    }
    pub fn edges(&self) -> &[Occluder] {
        &self.edges
    }
    /// Parity across all closed outlines includes cutouts.
    pub fn distance(&self, p: Point) -> f32 {
        let mut d = 1e7f32;
        let mut inside = false;
        for &line in &self.edges {
            d = d.min(line.distance(p));
            let [x, y] = line.a;
            let [u, v] = line.b;
            if (y > p[1]) != (v > p[1]) && p[0] < x + (p[1] - y) * (u - x) / (v - y) {
                inside = !inside;
            }
        }
        if inside { -d } else { d }
    }
    pub fn distance_field(&self, grid: vfx::Grid, height: f32) -> Result<vfx::Field> {
        require(
            height.is_finite()
                && height > 0.
                && grid.count()?.saturating_mul(self.edges.len()) <= 128_000_000,
            "Invalid distance field or oversized bake",
        )?;
        vfx::Field::from_fn(grid, |[x, y, z]| {
            let d = self.distance([x, y]);
            let h = z.abs() - 0.5 * height;
            d.max(h).min(0.) + d.max(0.).hypot(h.max(0.))
        })
    }
    /// Continuous casts use the same Minkowski solver as Space2D (oriented
    /// rectangles, disks and capsules). Flat sides have no internal tile seams.
    pub fn cast(&self, body: Projection, delta: Point) -> Option<Touch> {
        let center = body.center().map(|v| v as f32);
        let reach = body.reach() as f32;
        let [rx, ry] = [body.axis(), [-body.axis()[1], body.axis()[0]]];
        let half = body.half_extents();
        let mut first: Option<Touch> = None;
        for (side, (&segment, &edge)) in self.projections.iter().zip(&self.edges).enumerate() {
            if (0..2).any(|i| {
                center[i] + delta[i].max(0.) + reach < edge.a[i].min(edge.b[i])
                    || center[i] + delta[i].min(0.) - reach > edge.a[i].max(edge.b[i])
            }) {
                continue;
            }
            let Some(sweep) = body.cast(delta.map(f64::from), segment) else {
                continue;
            };
            let n = sweep.normal.map(|v| v as f32);
            let speed = -dot(delta, n);
            if speed <= 0. && sweep.penetration < 1e-6 {
                continue;
            }
            if first.as_ref().is_some_and(|f| {
                f.sweep.fraction < sweep.fraction
                    || (f.sweep.fraction == sweep.fraction
                        && f.sweep.penetration >= sweep.penetration)
            }) {
                continue;
            }
            let extent = body.radius()
                + [rx, ry]
                    .iter()
                    .zip(half)
                    .map(|(axis, h)| {
                        h * (axis[0] * sweep.normal[0] + axis[1] * sweep.normal[1]).abs()
                    })
                    .sum::<f64>();
            let point = sub(
                add(center, mul(delta, sweep.fraction as f32)),
                mul(n, extent as f32),
            );
            first = Some(Touch {
                side,
                point,
                sweep,
                speed: speed.max(0.),
            });
        }
        first
    }
    pub fn travel(
        &self,
        mut body: Projection,
        velocity: Point,
        dt: f32,
        bounce: f32,
        friction: f32,
    ) -> Result<Travel> {
        require(
            valid(velocity)
                && dt.is_finite()
                && dt >= 0.
                && (0.0..=1.).contains(&bounce)
                && (0.0..=1.).contains(&friction),
            "Invalid planar movement",
        )?;
        let mut result = Travel {
            velocity,
            position: body.center().map(|v| v as f32),
            contacts: vec![],
            remainder: dt,
        };
        require(
            valid(result.position) && valid(add(result.position, mul(velocity, dt))),
            "Invalid travel extent",
        )?;
        for _ in 0..8 {
            if result.remainder <= 0. {
                break;
            }
            let delta = mul(result.velocity, result.remainder);
            let Some(mut hit) = self.cast(body, delta) else {
                result.position = add(result.position, delta);
                result.remainder = 0.;
                break;
            };
            let time = (hit.sweep.fraction as f32).clamp(0., 1.);
            let n = hit.sweep.normal.map(|v| v as f32);
            let move_by = add(
                mul(delta, time),
                mul(n, hit.sweep.penetration as f32 + 0.0001),
            );
            body = body.translated(move_by.map(f64::from));
            result.position = body.center().map(|v| v as f32);
            result.remainder *= 1. - time;
            let incoming = dot(result.velocity, n);
            hit.speed = (-incoming).max(0.);
            if incoming < 0. {
                let slide = sub(result.velocity, mul(n, incoming));
                result.velocity = sub(mul(slide, 1. - friction), mul(n, bounce * incoming));
            }
            result.contacts.push(hit);
        }
        Ok(result)
    }
    /// A thin prism along each boundary preserves holes and concave corners.
    pub fn walls(&self, meters_per_unit: f32, width: f32, depth: f32) -> Result<PhysicsCollider3D> {
        require(
            !self.edges.is_empty() && self.edges.len() <= 8192 && width > 0. && depth > 0.,
            "Invalid planar wall dimensions",
        )?;
        let mut parts = Vec::new();
        for &line in &self.edges {
            let n = mul(perp(norm(sub(line.b, line.a))), width * 0.5);
            parts.push(prism(
                &[
                    sub(line.a, n),
                    sub(line.b, n),
                    add(line.b, n),
                    add(line.a, n),
                ],
                meters_per_unit,
                depth * meters_per_unit * 0.5,
            )?);
        }
        Ok(PhysicsCollider3D::from_shapes(parts))
    }
}

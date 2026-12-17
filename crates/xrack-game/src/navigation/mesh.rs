//! Walkable triangle tiles. Shared edges and height are quantized together,
//! so bridges do not weld to the roads beneath them.
use crate::partition::Cell;
use std::collections::{BTreeMap, BTreeSet};
use xrack_runtime::scene3d::{NavigationEdge3D, Point3D, find_navigation_path};
type Pos = [f64; 3];
type Key = [i64; 3];
fn valid(p: Pos) -> bool {
    p.iter().all(|n| n.is_finite() && n.abs() < 1e10)
}
fn delta(a: Pos, b: Pos) -> Pos {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Pos, b: Pos) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn len(a: Pos) -> f64 {
    dot(a, a).sqrt()
}
fn point([x, y, z]: Pos) -> Point3D {
    Point3D::new(x, y, z)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Polygon(pub Cell, pub usize);
#[derive(Clone)]
struct Face {
    center: Pos,
    edges: [Key; 3],
}
#[derive(Default)]
pub struct NavMesh {
    tiles: BTreeMap<Cell, BTreeMap<usize, Face>>,
    blocked: BTreeSet<Polygon>,
    links: BTreeMap<(Polygon, Polygon), f64>,
}
impl NavMesh {
    /// Winding is ignored. Degenerate faces and surfaces steeper than the
    /// agent's maximum slope are excluded. Indices refer to the input mesh.
    pub fn replace(
        &mut self,
        cell: Cell,
        triangles: &[[Pos; 3]],
        slope_degrees: f64,
    ) -> Result<usize, &'static str> {
        if !(0.0..90.).contains(&slope_degrees) || triangles.len() > 1_000_000 {
            return Err("invalid tile parameters");
        }
        let mut tile = BTreeMap::new();
        for (i, &tri) in triangles.iter().enumerate() {
            if !tri.into_iter().all(valid) {
                return Err("invalid triangle");
            }
            let a = delta(tri[1], tri[0]);
            let b = delta(tri[2], tri[0]);
            let n = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            if len(n) < 1e-9 || n[1].abs() < len(n) * slope_degrees.to_radians().cos() {
                continue;
            }
            let edges = tri.map(|p| p.map(|x| (x * 1000.).round() as i64));
            if (0..3).any(|k| edges[k] == edges[(k + 1) % 3]) {
                continue;
            }
            let center = std::array::from_fn(|k| (tri[0][k] + tri[1][k] + tri[2][k]) / 3.);
            tile.insert(i, Face { center, edges });
        }
        let count = tile.len();
        self.tiles.insert(cell, tile);
        self.blocked.retain(|p| p.0 != cell);
        self.links.retain(|(a, b), _| a.0 != cell && b.0 != cell);
        Ok(count)
    }
    fn face(&self, p: Polygon) -> Option<&Face> {
        self.tiles.get(&p.0)?.get(&p.1)
    }
    pub fn set_blocked(&mut self, p: Polygon, blocked: bool) -> bool {
        if self.face(p).is_none() {
            return false;
        }
        if blocked {
            self.blocked.insert(p)
        } else {
            self.blocked.remove(&p)
        }
    }
    pub fn link(&mut self, a: Polygon, b: Polygon, cost: f64) -> bool {
        if a == b
            || self.face(a).is_none()
            || self.face(b).is_none()
            || !cost.is_finite()
            || cost < 0.
        {
            return false;
        }
        self.links.insert((a, b), cost);
        true
    }
    /// Compile a traversable graph for the current set of loaded tiles.
    /// Walk across each portal midpoint to stay inside the triangle corridor.
    pub fn route(&self, start: Polygon, end: Polygon, radius: f64) -> Option<Vec<Pos>> {
        if !radius.is_finite() || radius < 0. {
            return None;
        }
        let mut points = Vec::new();
        let mut index = BTreeMap::new();
        let mut links = Vec::new();
        let mut portals = BTreeMap::new();
        let mut neighbors = BTreeMap::<(Key, Key), Vec<usize>>::new();
        for (&cell, faces) in &self.tiles {
            for (&id, f) in faces {
                let p = Polygon(cell, id);
                if self.blocked.contains(&p) {
                    continue;
                }
                let here = points.len();
                points.push(f.center);
                index.insert(p, here);
                for k in 0..3 {
                    let (x, y) = (f.edges[k], f.edges[(k + 1) % 3]);
                    let (x, y) = if x < y { (x, y) } else { (y, x) };
                    let width = ((x[0] - y[0]) as f64).hypot((x[2] - y[2]) as f64) / 1000.;
                    if width < 2. * radius {
                        continue;
                    }
                    neighbors.entry((x, y)).or_default().push(here);
                }
            }
        }
        for ((x, y), group) in neighbors {
            let [a, b] = group.as_slice() else { continue };
            let mid: Pos = std::array::from_fn(|i| (x[i] + y[i]) as f64 / 2000.);
            portals.insert((*a, *b), mid);
            portals.insert((*b, *a), mid);
            links.push(NavigationEdge3D {
                from: *a as i64,
                to: *b as i64,
                two_way: true,
                enabled: true,
                penalty: (len(delta(points[*a], mid)) + len(delta(points[*b], mid))
                    - len(delta(points[*a], points[*b])))
                .max(0.),
            });
        }
        for ((a, b), cost) in &self.links {
            if let (Some(&i), Some(&j)) = (index.get(a), index.get(b)) {
                links.push(NavigationEdge3D {
                    from: i as i64,
                    to: j as i64,
                    enabled: true,
                    two_way: false,
                    penalty: *cost,
                });
            }
        }
        let path = find_navigation_path(
            points.iter().map(|&p| Some(point(p))),
            links,
            *index.get(&start)? as i64,
            *index.get(&end)? as i64,
        )
        .snapshot();
        let mut out = vec![points[*path.first()? as usize]];
        for step in path.windows(2) {
            let (a, b) = (step[0] as usize, step[1] as usize);
            if let Some(mid) = portals.get(&(a, b)) {
                out.push(*mid)
            }
            out.push(points[b]);
        }
        Some(out)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Agent {
    pub position: Pos,
    pub velocity: Pos,
    pub radius: f64,
    pub speed: f64,
}
/// Symmetric collision prediction in the ground plane. The caller supplies
/// preferred velocity from a flow field, a triangle corridor or traffic.
pub fn steer(agents: &[Agent], horizon: f64) -> Option<Vec<Pos>> {
    if !(0.001..=60.).contains(&horizon)
        || agents.iter().any(|a| {
            !valid(a.position)
                || !valid(a.velocity)
                || !(0.0..=100.).contains(&a.radius)
                || !(0.0..=1000.).contains(&a.speed)
        })
    {
        return None;
    }
    let size = agents
        .iter()
        .map(|a| 2. * (a.radius + horizon * a.speed))
        .fold(0.001, f64::max);
    let bin = |a: &Agent| {
        [
            (a.position[0] / size).floor() as i64,
            (a.position[2] / size).floor() as i64,
        ]
    };
    let mut bins = BTreeMap::<_, Vec<usize>>::new();
    let limit = |mut v: Pos, s: f64| {
        v[1] = 0.;
        let d = len(v);
        if d > s { v.map(|x| x * s / d) } else { v }
    };
    let mut out: Vec<_> = agents.iter().map(|a| limit(a.velocity, a.speed)).collect();
    let initial = out.clone();
    for (i, a) in agents.iter().enumerate() {
        let [x, z] = bin(a);
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &j in bins.get(&[x + dx, z + dz]).into_iter().flatten() {
                    let b = agents[j];
                    let r = a.radius + b.radius;
                    let mut p = delta(a.position, b.position);
                    if p[1].abs() > r {
                        continue;
                    }
                    p[1] = 0.;
                    let v = delta(initial[i], initial[j]);
                    let t = (-dot(p, v) / dot(v, v).max(1e-9)).clamp(0., horizon);
                    let gap = std::array::from_fn(|k| p[k] + t * v[k]);
                    let d = len(gap);
                    if d >= r {
                        continue;
                    }
                    let n = if d > 1e-6 {
                        gap.map(|x| x / d)
                    } else if len(v) > 1e-6 {
                        [-v[2] / len(v), 0., v[0] / len(v)]
                    } else {
                        [1., 0., 0.]
                    };
                    for (k, axis) in n.into_iter().enumerate() {
                        let correction = 0.5 * axis * (r - d) / t.max(0.05);
                        out[i][k] += correction;
                        out[j][k] -= correction;
                    }
                }
            }
        }
        bins.entry([x, z]).or_default().push(i);
    }
    for (v, a) in out.iter_mut().zip(agents) {
        *v = limit(*v, a.speed);
    }
    Some(out)
}
#[derive(Debug, Clone, Copy)]
pub struct Sense {
    pub eye: Pos,
    pub forward: Pos,
    pub half_angle_degrees: f64,
    pub range: f64,
}
impl Sense {
    pub fn sees(&self, target: Pos, occluded: impl FnOnce(Pos, Pos) -> bool) -> bool {
        let d = delta(target, self.eye);
        let dist = len(d);
        let forward = len(self.forward);
        valid(self.eye)
            && valid(target)
            && valid(self.forward)
            && forward > 1e-6
            && (0.0..=180.).contains(&self.half_angle_degrees)
            && self.range.is_finite()
            && dist <= self.range
            && dot(d, self.forward) >= dist * forward * self.half_angle_degrees.to_radians().cos()
            && !occluded(self.eye, target)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_a_tile_and_a_one_way_bridge() {
        let mut nav = NavMesh::default();
        let a = [[0., 0., 0.], [1., 0., 0.], [0., 0., 1.]];
        let b = [[1., 0., 0.], [0., 0., 1.], [1., 0., 1.]];
        let c = a.map(|[x, _, z]| [x, 3., z]);
        nav.replace([0, 0], &[a, c], 40.).unwrap();
        nav.replace([1, 0], &[b], 40.).unwrap();
        let (from, to, top) = (Polygon([0, 0], 0), Polygon([1, 0], 0), Polygon([0, 0], 1));
        assert_eq!(nav.route(from, to, 0.2).unwrap()[1], [0.5, 0., 0.5]);
        assert!(nav.route(from, to, 1.).is_none() && nav.route(from, top, 0.).is_none());
        assert!(nav.link(to, top, 1.));
        assert!(nav.route(from, top, 0.).is_some());
        assert!(nav.route(top, to, 0.).is_none());
        nav.set_blocked(to, true);
        assert!(nav.route(from, top, 0.).is_none());
        nav.replace([1, 0], &[b], 40.).unwrap();
        assert!(nav.route(from, top, 0.).is_none());
    }
    #[test]
    fn avoid_and_sense() {
        let a = Agent {
            position: [-1., 0., 0.],
            velocity: [1., 0., 0.],
            radius: 0.25,
            speed: 2.,
        };
        let b = Agent {
            position: [1., 0., 0.],
            velocity: [-1., 0., 0.],
            ..a
        };
        let v = steer(&[a, b], 1.).unwrap();
        assert!(v[0][2] * v[1][2] < 0.);
        let sensor = Sense {
            eye: a.position,
            forward: a.velocity,
            half_angle_degrees: 30.,
            range: 5.,
        };
        assert!(sensor.sees(b.position, |_, _| false));
        assert!(!sensor.sees(b.position, |_, _| true));
    }
}

//! Walkable triangle tiles. Shared edges and height are quantized together,
//! so bridges do not weld to the roads beneath them.
use crate::partition::Cell;
mod obstacles;
pub use obstacles::{MovingObstacle, ObstacleChanges};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use xrack_runtime::{
    Point3D,
    native::navigation::{area, indexed_path, pull},
    world::{MeshCorridor, MeshGate3D},
};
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
    revision: u64,
    obstacles: obstacles::Obstacles,
    tiles: BTreeMap<Cell, BTreeMap<usize, Face>>,
    blocked: BTreeSet<Polygon>,
    links: BTreeMap<(Polygon, Polygon), f64>,
    topology: OnceLock<Topology>,
}
#[derive(Clone, Copy)]
struct Portal {
    ends: [Key; 2],
    width: f64,
}
impl Portal {
    fn midpoint(self) -> Pos {
        std::array::from_fn(|i| (self.ends[0][i] + self.ends[1][i]) as f64 / 2000.)
    }
    fn gate(self, origin: Pos, radius: f64) -> MeshGate3D {
        let [a, b] = self.ends.map(|p| p.map(|v| v as f64 / 1000.));
        let t = if self.width == 0. {
            0.5
        } else {
            (radius / self.width).min(0.5)
        };
        let trim =
            |from: Pos, to: Pos| point(std::array::from_fn(|i| from[i] + t * (to[i] - from[i])));
        let (mut right, mut left) = (trim(a, b), trim(b, a));
        if area(point(a), point(b), point(origin)) < 0. {
            std::mem::swap(&mut left, &mut right);
        }
        MeshGate3D { left, right }
    }
}
struct Way {
    to: usize,
    cost: f64,
    // Explicit traversal links do not share a walkable edge.
    portal: Option<Portal>,
}
impl Way {
    fn fits(&self, radius: f64) -> bool {
        self.portal.is_none_or(|p| p.width >= 2. * radius)
    }
}
struct Topology {
    open: Vec<bool>,
    points: Vec<Pos>,
    index: BTreeMap<Polygon, usize>,
    outgoing: Vec<Vec<Way>>,
}
impl Topology {
    fn path(&self, start: Polygon, end: Polygon, radius: f64) -> Option<Vec<usize>> {
        let a = *self.index.get(&start)?;
        let b = *self.index.get(&end)?;
        if !self.open[a] || !self.open[b] {
            return None;
        }
        let path = indexed_path(self.points.len(), a, b, |here| {
            self.outgoing[here]
                .iter()
                .filter(move |edge| self.open[edge.to] && edge.fits(radius))
                .map(|edge| (edge.to, edge.cost))
        });
        (!path.is_empty()).then_some(path)
    }
}
/// A validated tile can be baked on a worker and attached on the owner thread.
pub struct NavTile {
    cell: Cell,
    faces: BTreeMap<usize, Face>,
}
impl NavTile {
    pub fn cell(&self) -> Cell {
        self.cell
    }
    pub fn len(&self) -> usize {
        self.faces.len()
    }
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Winding is ignored. Degenerate faces and surfaces steeper than the
    /// agent's maximum slope are excluded. Indices refer to the input mesh.
    pub fn bake(
        cell: Cell,
        triangles: &[[Pos; 3]],
        slope_degrees: f64,
    ) -> Result<Self, &'static str> {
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
        Ok(Self { cell, faces: tile })
    }
}

impl NavMesh {
    pub fn replace(
        &mut self,
        cell: Cell,
        triangles: &[[Pos; 3]],
        slope_degrees: f64,
    ) -> Result<usize, &'static str> {
        let tile = NavTile::bake(cell, triangles, slope_degrees)?;
        Ok(self.install(tile))
    }
    pub fn install(&mut self, tile: NavTile) -> usize {
        let NavTile { cell, faces } = tile;
        let count = faces.len();
        self.topology.take();
        self.tiles.insert(cell, faces);
        self.blocked.retain(|p| p.0 != cell);
        self.links.retain(|(a, b), _| a.0 != cell && b.0 != cell);
        self.obstacles.tile(cell, self.tiles.get(&cell));
        self.revision = self.revision.wrapping_add(1);
        count
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    fn face(&self, p: Polygon) -> Option<&Face> {
        self.tiles.get(&p.0)?.get(&p.1)
    }
    pub fn set_blocked(&mut self, p: Polygon, blocked: bool) -> bool {
        if self.face(p).is_none() {
            return false;
        }
        let changed = if blocked {
            self.blocked.insert(p)
        } else {
            self.blocked.remove(&p)
        };
        if changed {
            self.toggle(p);
            self.revision = self.revision.wrapping_add(1);
        }
        changed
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
        if self.links.insert((a, b), cost) != Some(cost) {
            self.topology.take();
            self.revision = self.revision.wrapping_add(1);
        }
        true
    }

    /// Remove a streamed tile and every link touching it.
    pub fn unload(&mut self, cell: Cell) -> bool {
        if self.tiles.remove(&cell).is_none() {
            return false;
        }
        self.obstacles.tile(cell, None);
        self.revision = self.revision.wrapping_add(1);
        self.topology.take();
        self.blocked.retain(|p| p.0 != cell);
        self.links.retain(|(a, b), _| a.0 != cell && b.0 != cell);
        true
    }
    /// Disconnect a single directed traversal without reloading its tile.
    pub fn unlink(&mut self, a: Polygon, b: Polygon) -> bool {
        if self.links.remove(&(a, b)).is_none() {
            return false;
        }
        self.revision = self.revision.wrapping_add(1);
        self.topology.take();
        true
    }
    /// Build once for the current tile, obstacle and traversal revision.
    /// Agent radii are query-time filters and share the same adjacency.
    pub fn prepare(&self) {
        self.topology.get_or_init(|| self.compile());
    }

    fn compile(&self) -> Topology {
        let mut points = Vec::new();
        let mut open = Vec::new();
        let mut index = BTreeMap::new();
        let mut neighbors = BTreeMap::<(Key, Key), Vec<usize>>::new();
        for (&cell, faces) in &self.tiles {
            for (&id, f) in faces {
                let p = Polygon(cell, id);
                open.push(self.is_open(p));
                let here = points.len();
                points.push(f.center);
                index.insert(p, here);
                for k in 0..3 {
                    let (x, y) = (f.edges[k], f.edges[(k + 1) % 3]);
                    let edge = if x < y { (x, y) } else { (y, x) };
                    neighbors.entry(edge).or_default().push(here);
                }
            }
        }
        let mut outgoing: Vec<Vec<Way>> = (0..points.len()).map(|_| Vec::new()).collect();
        let distance = |a: usize, b: usize| {
            let [x, y, z] = delta(points[a], points[b]);
            x.hypot(y).hypot(z)
        };
        for ((x, y), faces) in neighbors {
            let &[a, b] = faces.as_slice() else { continue };
            let portal = Portal {
                ends: [x, y],
                width: ((x[0] - y[0]) as f64).hypot((x[2] - y[2]) as f64) / 1000.,
            };
            let mid = portal.midpoint();
            let penalty = (len(delta(points[a], mid)) + len(delta(points[b], mid))
                - len(delta(points[a], points[b])))
            .max(0.);
            let cost = distance(a, b) + penalty;
            for (from, to) in [(a, b), (b, a)] {
                outgoing[from].push(Way {
                    to,
                    cost,
                    portal: Some(portal),
                });
            }
        }
        for ((a, b), penalty) in &self.links {
            if let (Some(&i), Some(&j)) = (index.get(a), index.get(b)) {
                outgoing[i].push(Way {
                    to: j,
                    cost: distance(i, j) + penalty,
                    portal: None,
                });
            }
        }
        Topology {
            open,
            points,
            index,
            outgoing,
        }
    }

    /// Original midpoint route. Use route_smoothed to pull a path taut.
    pub fn route(&self, start: Polygon, end: Polygon, radius: f64) -> Option<Vec<Pos>> {
        if !radius.is_finite() || radius < 0. {
            return None;
        }
        let graph = self.topology.get_or_init(|| self.compile());
        let path = graph.path(start, end, radius)?;
        let mut out = vec![graph.points[path[0]]];
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if let Some(portal) = graph.outgoing[a]
                .iter()
                .rev()
                .find(|way| way.to == b && way.fits(radius) && way.portal.is_some())
                .and_then(|way| way.portal)
            {
                out.push(portal.midpoint());
            }
            out.push(graph.points[b]);
        }
        Some(out)
    }

    /// Pull the selected corridor through radius-inset openings. Retain
    /// crossing elevations, and break at both endpoints of explicit links.
    /// This is portal clearance, not a continuous swept-capsule collision test.
    pub fn route_smoothed(&self, start: Polygon, end: Polygon, radius: f64) -> Option<Vec<Pos>> {
        self.corridor(
            start,
            end,
            radius,
            self.face(start)?.center,
            self.face(end)?.center,
        )
    }
    fn corridor(
        &self,
        start: Polygon,
        end: Polygon,
        radius: f64,
        from: Pos,
        to: Pos,
    ) -> Option<Vec<Pos>> {
        if !radius.is_finite() || radius < 0. {
            return None;
        }
        let graph = self.topology.get_or_init(|| self.compile());
        let path = graph.path(start, end, radius)?;
        let mut origin = point(from);
        let mut gates = Vec::new();
        let mut out = vec![from];
        let append = |out: &mut Vec<Pos>, start, end, gates| {
            let segment = pull(MeshCorridor { start, end, gates });
            out.extend(
                segment
                    .points
                    .into_iter()
                    .skip(1)
                    .map(|v| [v.position.x, v.position.y, v.position.z]),
            );
        };
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let edge = graph.outgoing[a]
                .iter()
                .filter(|way| way.to == b && way.fits(radius))
                .min_by(|l, r| l.cost.total_cmp(&r.cost))?;
            if let Some(portal) = edge.portal {
                gates.push(portal.gate(graph.points[a], radius));
            } else {
                append(
                    &mut out,
                    origin,
                    point(graph.points[a]),
                    std::mem::take(&mut gates),
                );
                out.push(graph.points[b]);
                origin = point(graph.points[b]);
            }
        }
        append(&mut out, origin, point(to), gates);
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
    fn cached_corridors_preserve_heights_and_explicit_transfer_endpoints() {
        let mut nav = NavMesh::default();
        let a = [[0., 0., 0.], [2., 1., 0.], [0., 0., 2.]];
        let b = [[2., 1., 0.], [0., 0., 2.], [4., 1., 2.]];
        let bridge = a.map(|[x, y, z]| [x, y + 4., z]);
        nav.replace([0, 0], &[a, b], 60.).unwrap();
        nav.replace([0, 1], &[bridge], 60.).unwrap();
        let (from, to, upper) = (Polygon([0, 0], 0), Polygon([0, 0], 1), Polygon([0, 1], 0));
        nav.prepare();
        let old = nav.route(from, to, 0.1).unwrap();
        let route = nav.route_smoothed(from, to, 0.1).unwrap();
        assert_eq!(route.len(), 3);
        assert_eq!(route[0], old[0]);
        assert_eq!(route[2], old[2]);
        assert!((route[1][0] + route[1][2] - 2.).abs() < 1e-9);
        assert!((route[1][1] - route[1][0] * 0.5).abs() < 1e-9);
        let length = |p: &[Pos]| p.windows(2).map(|s| len(delta(s[0], s[1]))).sum::<f64>();
        assert!(length(&route) < length(&old));
        assert!(nav.route_smoothed(from, to, 2.).is_none());
        assert!(
            nav.route_smoothed(to, from, 0.1)
                .unwrap()
                .iter()
                .rev()
                .zip(&route)
                .all(|(l, r)| len(delta(*l, *r)) < 1e-9)
        );
        assert!(!nav.set_blocked(from, false) && nav.topology.get().is_some());
        let buffers = nav.topology.get().unwrap().outgoing.as_ptr();
        assert!(nav.set_blocked(to, true));
        assert_eq!(nav.topology.get().unwrap().outgoing.as_ptr(), buffers);
        assert!(nav.route(from, to, 0.).is_none());
        assert!(nav.set_blocked(to, false));
        assert_eq!(nav.route_smoothed(from, to, 0.1), Some(route.clone()));
        assert_eq!(nav.topology.get().unwrap().outgoing.as_ptr(), buffers);
        assert!(nav.link(to, upper, 0.));
        let up = nav.route_smoothed(from, upper, 0.1).unwrap();
        assert_eq!(up[up.len() - 2], old[2]);
        assert_eq!(
            up.last().copied(),
            nav.route(upper, upper, 0.).unwrap().first().copied()
        );
        assert!(nav.route_smoothed(upper, to, 0.).is_none());
        assert!(nav.unlink(to, upper));
        assert!(nav.route_smoothed(from, upper, 0.).is_none());
        assert!(nav.link(to, upper, 0.));
        assert!(nav.unload([0, 1]));
        assert!(!nav.unload([0, 1]));
        nav.replace([0, 1], &[bridge], 60.).unwrap();
        assert!(nav.route(from, upper, 0.).is_none());
        assert!(nav.route_smoothed(from, to, f64::NAN).is_none());
    }

    #[test]
    fn failed_rebake_does_not_clear_last_good_topology() {
        let mut nav = NavMesh::default();
        let tri = [[0., 0., 0.], [1., 0., 0.], [0., 0., 1.]];
        nav.replace([0, 0], &[tri], 45.).unwrap();
        nav.prepare();
        let p = Polygon([0, 0], 0);
        assert!(nav.replace([0, 0], &[[[f64::NAN; 3]; 3]], 45.).is_err());
        assert!(nav.topology.get().is_some());
        assert_eq!(nav.route(p, p, 0.), nav.route_smoothed(p, p, 0.));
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

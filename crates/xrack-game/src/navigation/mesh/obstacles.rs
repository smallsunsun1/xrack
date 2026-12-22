//! Moving obstacles mask an existing graph. An obstacle update never needs
//! to rebuild adjacency or to disturb portals in a different streamed cell.
use super::{BTreeMap, BTreeSet, Cell, Face, NavMesh, Polygon, Pos, valid};
use crate::spatial::SpatialGrid;
type Xz = [f64; 2];
type Triangle = [Pos; 3];

/// A forecast swept cylinder. Include desired clearance in the radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovingObstacle {
    pub id: u64,
    pub center: Pos,
    pub half_height: f64,
    pub radius: f64,
    pub velocity: Xz,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObstacleChanges {
    pub updated: usize,
    pub removed: usize,
    pub tested: usize,
    pub blocked: usize,
    pub reopened: usize,
}
#[derive(PartialEq, Clone, Copy)]
struct Sweep {
    start: Xz,
    end: Xz,
    low: f64,
    high: f64,
    radius: f64,
}
impl MovingObstacle {
    fn sweep(self, horizon: f64) -> Option<Sweep> {
        let [x, y, z] = self.center;
        let end = [
            x + self.velocity[0] * horizon,
            z + self.velocity[1] * horizon,
        ];
        (valid(self.center)
            && valid([end[0], y, end[1]])
            && self.id > 0
            && (0.0..=1e6).contains(&self.half_height)
            && (0.0..=1e6).contains(&self.radius))
        .then_some(Sweep {
            start: [x, z],
            end,
            low: y - self.half_height,
            high: y + self.half_height,
            radius: self.radius,
        })
    }
}
fn xz(p: Pos) -> Xz {
    [p[0], p[2]]
}
fn corners(f: &Face) -> Triangle {
    f.edges.map(|p| p.map(|n| n as f64 / 1000.))
}
fn orient(a: Xz, b: Xz, c: Xz) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
fn project_height(t: Triangle, p: Xz) -> Option<f64> {
    let [a, b, c] = t.map(xz);
    let d = orient(a, b, c);
    if d.abs() < 1e-12 {
        return None;
    }
    let w = [
        orient(p, b, c) / d,
        orient(p, c, a) / d,
        orient(p, a, b) / d,
    ];
    w.iter()
        .all(|n| *n >= -1e-9)
        .then(|| (0..3).map(|k| w[k] * t[k][1]).sum())
}
fn distance2(p: Xz, a: Xz, b: Xz) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1])
        / (d[0] * d[0] + d[1] * d[1]).max(1e-20))
    .clamp(0., 1.);
    (p[0] - a[0] - t * d[0]).powi(2) + (p[1] - a[1] - t * d[1]).powi(2)
}
impl Sweep {
    fn intersects(self, t: Triangle) -> bool {
        if t.iter().all(|p| p[1] < self.low) || t.iter().all(|p| p[1] > self.high) {
            return false;
        }
        let (a, b, r) = (self.start, self.end, self.radius * self.radius);
        if project_height(t, a).is_some() || project_height(t, b).is_some() {
            return true;
        }
        (0..3).any(|i| {
            let (c, d) = (xz(t[i]), xz(t[(i + 1) % 3]));
            (orient(a, b, c) * orient(a, b, d) < 0. && orient(c, d, a) * orient(c, d, b) < 0.)
                || distance2(a, c, d) <= r
                || distance2(b, c, d) <= r
                || distance2(c, a, b) <= r
                || distance2(d, a, b) <= r
        })
    }
}

struct Index {
    grid: SpatialGrid<usize>,
    lo: Xz,
    hi: Xz,
    reach: f64,
}
impl Index {
    fn new(faces: &BTreeMap<usize, Face>) -> Self {
        let mut out = Self {
            grid: SpatialGrid::new(4.),
            lo: [f64::INFINITY; 2],
            hi: [f64::NEG_INFINITY; 2],
            reach: 0.,
        };
        for (&index, f) in faces {
            let center = xz(f.center);
            out.grid.set(index, center);
            for p in corners(f).map(xz) {
                for k in 0..2 {
                    out.lo[k] = out.lo[k].min(p[k]);
                    out.hi[k] = out.hi[k].max(p[k]);
                    out.reach = out.reach.max((center[k] - p[k]).abs());
                }
            }
        }
        out
    }
    fn query(&self, area: Sweep, out: &mut Vec<usize>) {
        let low: Xz = std::array::from_fn(|k| area.start[k].min(area.end[k]) - area.radius);
        let high: Xz = std::array::from_fn(|k| area.start[k].max(area.end[k]) + area.radius);
        out.clear();
        if (0..2).any(|k| low[k] > self.hi[k] || high[k] < self.lo[k]) {
            return;
        }
        self.grid.query(
            low.map(|v| v - self.reach),
            high.map(|v| v + self.reach),
            out,
        );
    }
    fn cover(
        &self,
        cell: Cell,
        faces: &BTreeMap<usize, Face>,
        s: Sweep,
        cover: &mut BTreeSet<Polygon>,
    ) -> usize {
        let mut candidates = Vec::new();
        self.query(s, &mut candidates);
        for &i in &candidates {
            if s.intersects(corners(&faces[&i])) {
                cover.insert(Polygon(cell, i));
            }
        }
        candidates.len()
    }
}
#[derive(Default)]
pub(super) struct Obstacles {
    cells: BTreeMap<Cell, Index>,
    active: BTreeMap<u64, (Sweep, BTreeSet<Polygon>)>,
    counts: BTreeMap<Polygon, usize>,
}
impl Obstacles {
    pub(super) fn tile(&mut self, cell: Cell, faces: Option<&BTreeMap<usize, Face>>) {
        self.cells.remove(&cell);
        self.counts.retain(|p, _| p.0 != cell);
        let index = faces.map(Index::new);
        for (s, cover) in self.active.values_mut() {
            cover.retain(|p| p.0 != cell);
            if let (Some(index), Some(faces)) = (&index, faces) {
                let mut hits = BTreeSet::new();
                index.cover(cell, faces, *s, &mut hits);
                for p in hits {
                    *self.counts.entry(p).or_default() += 1;
                    cover.insert(p);
                }
            }
        }
        if let Some(i) = index {
            self.cells.insert(cell, i);
        }
    }
}
impl NavMesh {
    pub fn is_open(&self, p: Polygon) -> bool {
        self.face(p).is_some()
            && !self.blocked.contains(&p)
            && !self.obstacles.counts.contains_key(&p)
    }
    pub(super) fn toggle(&mut self, p: Polygon) {
        let enabled = self.is_open(p);
        if let Some(graph) = self.topology.get_mut()
            && let Some(&n) = graph.index.get(&p)
        {
            graph.open[n] = enabled;
        }
    }
    /// Supply the complete active set. Reject bad inputs before any change.
    /// Reconsider only the broad-phase candidates of new or moved obstacles.
    pub fn refresh_obstacles(
        &mut self,
        active: &[MovingObstacle],
        horizon: f64,
    ) -> Result<ObstacleChanges, &'static str> {
        if !(0.0..=60.).contains(&horizon) {
            return Err("invalid prediction horizon");
        }
        let mut next = BTreeMap::new();
        for &obstacle in active {
            let sweep = obstacle.sweep(horizon).ok_or("invalid obstacle bounds")?;
            if next.insert(obstacle.id, sweep).is_some() {
                return Err("duplicate obstacle ID");
            }
        }
        let mut result = ObstacleChanges::default();
        let obs = &mut self.obstacles;
        let mut changes = BTreeMap::<Polygon, i64>::new();
        obs.active.retain(|id, (old, mask)| {
            if next.get(id) == Some(old) {
                return true;
            }
            if !next.contains_key(id) {
                result.removed += 1;
            }
            for &p in mask.iter() {
                *changes.entry(p).or_default() -= 1;
            }
            false
        });
        for (id, shape) in next {
            if obs.active.contains_key(&id) {
                continue;
            }
            result.updated += 1;
            let mut mask = BTreeSet::new();
            for (&cell, index) in &obs.cells {
                result.tested += index.cover(cell, &self.tiles[&cell], shape, &mut mask);
            }
            for &p in &mask {
                *changes.entry(p).or_default() += 1;
            }
            obs.active.insert(id, (shape, mask));
        }
        for (p, n) in changes {
            if n == 0 {
                continue;
            }
            let before = self.is_open(p);
            let count = self.obstacles.counts.get(&p).copied().unwrap_or_default() as i64 + n;
            if count > 0 {
                self.obstacles.counts.insert(p, count as usize);
            } else {
                self.obstacles.counts.remove(&p);
            }
            let after = self.is_open(p);
            if before != after {
                self.toggle(p);
                if after {
                    result.reopened += 1
                } else {
                    result.blocked += 1
                }
            }
        }
        if result.reopened + result.blocked > 0 {
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(result)
    }
    /// Select the closest walkable height at XZ. A bridge never snaps to the
    /// road below if the allowed vertical projection cannot reach it.
    pub fn locate(&self, at: Pos, vertical: f64) -> Option<(Polygon, Pos)> {
        if !valid(at) || !vertical.is_finite() || vertical < 0. {
            return None;
        }
        let shape = Sweep {
            start: xz(at),
            end: xz(at),
            low: at[1] - vertical,
            high: at[1] + vertical,
            radius: 0.,
        };
        let mut candidates = Vec::new();
        let mut best: Option<(Polygon, f64, f64)> = None;
        for (&cell, index) in &self.obstacles.cells {
            index.query(shape, &mut candidates);
            for &i in &candidates {
                let p = Polygon(cell, i);
                if !self.is_open(p) {
                    continue;
                }
                if let Some(y) = project_height(corners(&self.tiles[&cell][&i]), xz(at)) {
                    let d = (y - at[1]).abs();
                    if d <= vertical && best.is_none_or(|b| d < b.2) {
                        best = Some((p, y, d));
                    }
                }
            }
        }
        best.map(|(p, y, _)| (p, [at[0], y, at[2]]))
    }
    pub fn path_between(&self, from: Pos, to: Pos, radius: f64, vertical: f64) -> Option<Vec<Pos>> {
        let (start, a) = self.locate(from, vertical)?;
        let (end, b) = self.locate(to, vertical)?;
        self.corridor(start, end, radius, a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlapping_sweeps_avoid_a_bridge_and_reuse_the_polygon_graph() {
        let mut nav = NavMesh::default();
        let left = [[0., 0., 0.], [2., 0., 0.], [0., 0., 2.]];
        let right = [[2., 0., 0.], [0., 0., 2.], [2., 0., 2.]];
        let upper = left.map(|[x, _, z]| [x, 5., z]);
        nav.replace([0, 0], &[left, upper], 40.).unwrap();
        nav.replace([1, 0], &[right], 40.).unwrap();
        let a = [0.2, 0.1, 0.3];
        let b = [1.8, 0., 1.8];
        let path = nav.path_between(a, b, 0.05, 0.3).unwrap();
        assert_eq!(path.first(), Some(&[0.2, 0., 0.3]));
        assert_eq!(path.last(), Some(&b));
        let graph = nav.topology.get().unwrap().points.as_ptr();
        let mover = MovingObstacle {
            id: 1,
            center: [-2., 0., 0.4],
            half_height: 0.6,
            radius: 0.1,
            velocity: [3., 0.],
        };
        let other = MovingObstacle { id: 2, ..mover };
        let update = nav.refresh_obstacles(&[mover, other], 1.).unwrap();
        assert_eq!(update.blocked, 1);
        assert_eq!(
            nav.refresh_obstacles(&[mover, other], 1.).unwrap().tested,
            0
        );
        assert!(nav.path_between(a, b, 0.05, 0.3).is_none());
        assert_eq!(
            nav.locate([0.5, 5., 0.5], 0.2).unwrap().0,
            Polygon([0, 0], 1)
        );
        let rev = nav.revision();
        assert!(nav.refresh_obstacles(&[mover, mover], 0.).is_err());
        assert_eq!(nav.revision(), rev);
        assert_eq!(nav.refresh_obstacles(&[other], 1.).unwrap().reopened, 0);
        assert_eq!(nav.refresh_obstacles(&[other], 0.).unwrap().reopened, 1);
        assert_eq!(nav.topology.get().unwrap().points.as_ptr(), graph);
        assert!(nav.path_between(a, b, 0.05, 0.3).is_some());
        nav.replace([0, 0], &[left], 40.).unwrap();
        nav.refresh_obstacles(&[mover], 1.).unwrap();
        nav.unload([0, 0]);
        nav.replace([0, 0], &[left], 40.).unwrap();
        assert!(nav.locate(a, 0.3).is_none());
        nav.set_blocked(Polygon([0, 0], 0), true);
        assert_eq!(nav.refresh_obstacles(&[], 0.).unwrap().reopened, 0);
        assert!(!nav.is_open(Polygon([0, 0], 0)));
    }
}

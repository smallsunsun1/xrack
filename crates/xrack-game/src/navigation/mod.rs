//! Sampled world-space navigation shared by editors and fixed-step systems.
//! The runtime Grid owns path costs, corner cutting and closest-goal behavior.
use xrack_runtime::world::grid::Grid;
mod controller;
mod ground;
mod mesh;
pub use ground::{GroundAgent, GroundHit, GroundMotion, GroundTarget};
mod tiles;
pub mod traversal;
pub use controller::{SlideCollision, StepMotion, TopDownController};
pub use mesh::*;

pub type Point = [f64; 2];
/// Cloning a stamped grid gives an independent obstacle mask for a local detour.
#[derive(Clone)]
pub struct NavGrid {
    origin: Point,
    size: [usize; 2],
    step: f64,
    blocked: Vec<bool>,
}
impl NavGrid {
    pub fn new(origin: Point, size: [usize; 2], step: f64) -> Option<Self> {
        let count = size[0].checked_mul(size[1])?;
        if !(1..=4_194_304).contains(&count)
            || !step.is_finite()
            || step <= 0.
            || (0..2).any(|i| !(origin[i] + step * size[i] as f64).is_finite())
        {
            return None;
        }
        Some(Self {
            origin,
            size,
            step,
            blocked: vec![false; count],
        })
    }
    fn cell(&self, p: Point) -> usize {
        let axis = |i: usize| {
            (((p[i] - self.origin[i]) / self.step).round() as usize).min(self.size[i] - 1)
        };
        axis(0) + axis(1) * self.size[0]
    }
    fn point(&self, i: usize) -> Point {
        [
            self.origin[0] + (i % self.size[0]) as f64 * self.step,
            self.origin[1] + (i / self.size[0]) as f64 * self.step,
        ]
    }
    /// Inflate each obstacle by the navigating agent's radius before stamping.
    pub fn block_disc(&mut self, [x, y]: Point, radius: f64) {
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius <= 0. {
            return;
        }
        let w = self.size[0];
        let lo = self.cell([x - radius, y - radius]);
        let hi = self.cell([x + radius, y + radius]);
        for row in lo / w..=hi / w {
            for col in lo % w..=hi % w {
                let i = row * w + col;
                let [px, py] = self.point(i);
                self.blocked[i] |= (px - x).hypot(py - y) < radius;
            }
        }
    }
    /// Check the actual terrain and the nearest stamped occupancy cell.
    pub fn is_open(&self, p: Point, open: impl Fn(Point) -> bool) -> bool {
        if (0..2).any(|i| {
            !p[i].is_finite()
                || p[i] < self.origin[i] - self.step * 0.5
                || p[i] > self.origin[i] + self.step * (self.size[i] as f64 - 0.5)
        }) {
            return false;
        }
        let cell = self.cell(p);
        !self.blocked[cell] && open(p)
    }
    /// Includes the start. A blocked goal can yield a partial path.
    pub fn path_toward(
        &self,
        start: Point,
        end: Point,
        open: impl Fn(Point) -> bool,
        cross: impl Fn(Point, Point) -> bool,
    ) -> Option<Vec<Point>> {
        if !start.into_iter().chain(end).all(f64::is_finite) {
            return None;
        }
        let first = self.cell(start);
        // A disc can stand on the bank even when the closest grid centre
        // overlaps water. Test the first sweep from its actual position so
        // the agent can move out to a free neighbour when replanning.
        let source = if !open(self.point(first)) && open(start) {
            start
        } else {
            self.point(first)
        };
        Grid::new(self.size[0], self.blocked.len())
            .path_toward(
                first,
                self.cell(end),
                |i| !self.blocked[i] && open(self.point(i)),
                |a, b| {
                    cross(
                        if a == first { source } else { self.point(a) },
                        self.point(b),
                    )
                },
            )
            .map(|path| {
                path.into_iter()
                    .map(|i| if i == first { source } else { self.point(i) })
                    .collect()
            })
    }

    /// Share one reverse search across a crowd with the same footprint and goal.
    pub fn flow_toward(
        &self,
        end: Point,
        open: impl Fn(Point) -> bool,
        cross: impl Fn(Point, Point) -> bool,
    ) -> Option<FlowField<'_>> {
        let goal = self.cell(end);
        let pass = |i: usize| !self.blocked[i] && open(self.point(i));
        if !self.is_open(end, &open) || !pass(goal) {
            return None;
        }
        let next = Grid::new(self.size[0], self.blocked.len())
            .flow_toward(goal, pass, |a, b| cross(self.point(a), self.point(b)));
        Some(FlowField { grid: self, next })
    }

    /// Find the connected area for diagnostics, including swept edge checks.
    /// Unlike a partial A* result this cannot approve an unreachable target.
    pub fn reachable(
        &self,
        from: Point,
        open: impl Fn(Point) -> bool,
        cross: impl Fn(Point, Point) -> bool,
    ) -> Reachable<'_> {
        let w = self.size[0];
        let start = self.cell(from);
        let pass = |i: usize| !self.blocked[i] && open(self.point(i));
        let visited = if self.is_open(from, &open) {
            let source = if open(self.point(start)) {
                self.point(start)
            } else {
                from
            };
            Grid::new(w, self.blocked.len()).reachable(start, pass, |i, j| {
                cross(
                    if i == start { source } else { self.point(i) },
                    self.point(j),
                )
            })
        } else {
            vec![false; self.blocked.len()]
        };
        Reachable {
            grid: self,
            visited,
        }
    }
}

pub struct Reachable<'a> {
    grid: &'a NavGrid,
    visited: Vec<bool>,
}
impl Reachable<'_> {
    pub fn near(&self, [x, y]: Point, radius: f64) -> bool {
        if !radius.is_finite() || radius < 0. {
            return false;
        }
        let w = self.grid.size[0];
        let lo = self.grid.cell([x - radius, y - radius]);
        let hi = self.grid.cell([x + radius, y + radius]);
        (lo / w..=hi / w).any(|row| {
            (lo % w..=hi % w).any(|col| {
                let i = row * w + col;
                let [px, py] = self.grid.point(i);
                self.visited[i] && (x - px).hypot(y - py) <= radius
            })
        })
    }
}

pub struct FlowField<'a> {
    grid: &'a NavGrid,
    next: Vec<usize>,
}
impl FlowField<'_> {
    /// Returns the next cell center. At the goal the current center is returned.
    pub fn next(&self, from: Point) -> Option<Point> {
        if !self.grid.is_open(from, |_| true) {
            return None;
        }
        let next = self.next[self.grid.cell(from)];
        (next != usize::MAX).then(|| self.grid.point(next))
    }
}

#[test]
fn shared_flow_obeys_one_way_edges_and_obstacles() {
    let mut grid = NavGrid::new([0., 0.], [6, 5], 1.).unwrap();
    grid.block_disc([2., 2.], 0.5);
    let goal = [4., 2.];
    let flow = grid
        .flow_toward(goal, |_| true, |a, b| a[0] <= b[0])
        .unwrap();
    assert!(flow.next([5., 3.]).is_none());
    assert!(flow.next([2., 2.]).is_none());
    assert!(flow.next([-1., 0.]).is_none());
    for mut at in [[0., 2.], [0., 4.], [1., 2.]] {
        for _ in 0..10 {
            let next = flow.next(at).unwrap();
            if at[0] == 1. && at[1] == 2. {
                assert_eq!(next[0], 1.);
            }
            at = next;
            if at == goal {
                break;
            }
        }
        assert_eq!(at, goal);
    }
}

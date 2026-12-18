//! Geometry shared by tile maps and continuous worlds sampled on a grid.
//! Costs, traversable cells and obstacle heights are supplied by the caller.
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

const SIDE_COST: u128 = 1000;
const DIAGONAL_COST: u128 = 1414;
const STEPS: [(isize, isize); 8] = [
    (0, -1),
    (-1, 0),
    (1, 0),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

/// Row-major grid. The last row may be incomplete.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    columns: usize,
    count: usize,
}

impl Grid {
    pub const fn new(columns: usize, count: usize) -> Self {
        Self { columns, count }
    }

    pub(crate) fn neighbors<'a>(
        self,
        cell: usize,
        diagonal: bool,
        walkable: &'a impl Fn([usize; 2]) -> bool,
    ) -> impl Iterator<Item = (usize, u128)> + 'a {
        let columns = self.columns;
        let [x, y] = [cell % columns, cell / columns];
        let steps = if diagonal { &STEPS[..] } else { &STEPS[..4] };
        steps.iter().filter_map(move |&(dx, dy)| {
            let [nx, ny] = [x.checked_add_signed(dx)?, y.checked_add_signed(dy)?];
            if nx >= columns {
                return None;
            }
            let next = ny.checked_mul(columns)?.checked_add(nx)?;
            if next >= self.count {
                return None;
            }
            let diagonal = dx != 0 && dy != 0;
            if !walkable([nx, ny]) || diagonal && (!walkable([nx, y]) || !walkable([x, ny])) {
                return None;
            }
            Some((next, if diagonal { DIAGONAL_COST } else { SIDE_COST }))
        })
    }

    /// Reverse Dijkstra for many starts sharing one goal. In a directed
    /// graph the edge predicate still receives (source, destination).
    /// Each entry is the next index on a shortest path, or usize::MAX.
    pub fn flow_toward(
        self,
        goal: usize,
        open: impl Fn(usize) -> bool,
        cross: impl Fn(usize, usize) -> bool,
    ) -> Vec<usize> {
        let mut next = vec![usize::MAX; self.count];
        if self.columns == 0 || goal >= self.count || !open(goal) {
            return next;
        }
        next[goal] = goal;
        let mut distance = vec![u64::MAX; self.count];
        distance[goal] = 0;
        let mut queue = BinaryHeap::from([Reverse((0u64, goal))]);
        let pass = |[x, y]: [usize; 2]| open(y * self.columns + x);
        while let Some(Reverse((cost, v))) = queue.pop() {
            if distance[v] != cost {
                continue;
            }
            for (u, step) in self.neighbors(v, true, &pass) {
                let d = cost.saturating_add(step as u64);
                if d >= distance[u] || !cross(u, v) {
                    continue;
                }
                next[u] = v;
                distance[u] = d;
                queue.push(Reverse((d, u)));
            }
        }
        next
    }

    /// Connected area with the same corner and edge tests as path_toward.
    /// The caller validates the actual starting position before rounding it.
    pub fn reachable(
        self,
        start: usize,
        open: impl Fn(usize) -> bool,
        cross: impl Fn(usize, usize) -> bool,
    ) -> Vec<bool> {
        let mut seen = vec![false; self.count];
        if self.columns == 0 || start >= self.count {
            return seen;
        }
        let mut queue = std::collections::VecDeque::from([start]);
        seen[start] = true;
        let pass = |[x, y]: [usize; 2]| open(y * self.columns + x);
        while let Some(i) = queue.pop_front() {
            for (j, _) in self.neighbors(i, true, &pass) {
                if !seen[j] && cross(i, j) {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
        seen
    }

    /// Eight-way A* without diagonal corner cutting. Includes the start and
    /// the reachable cell closest to the requested goal in octile distance.
    /// Check the final index for exact arrival. The occupied start is allowed
    /// even if rounding an agent's footprint put it in a blocked cell.
    pub fn path_toward(
        self,
        start: usize,
        goal: usize,
        open: impl Fn(usize) -> bool,
        cross: impl Fn(usize, usize) -> bool,
    ) -> Option<Vec<usize>> {
        if self.columns == 0 || start >= self.count || goal >= self.count {
            return None;
        }
        let floor = if start == goal || open(goal) {
            0
        } else {
            self.blocked_goal_floor(goal, &open)
        };
        self.search(
            (start, goal),
            floor,
            true,
            |[x, y]| open(y * self.columns + x),
            cross,
            (&[], 1),
        )
    }

    // An occupied destination can otherwise exhaust the entire component.
    // Outside this bounded square every octile distance is >= (R+1) sides.
    // Inside, ignoring edge constraints only *underestimates* the distance.
    // A blocked start is already the initial closest candidate.
    fn blocked_goal_floor(self, goal: usize, open: &impl Fn(usize) -> bool) -> u128 {
        const R: usize = 4;
        let (gx, gy) = (goal % self.columns, goal / self.columns);
        let mut best = (R + 1) as u128 * SIDE_COST;
        for y in gy.saturating_sub(R)..=gy.saturating_add(R).min((self.count - 1) / self.columns) {
            let row = y * self.columns;
            let width = self.columns.min(self.count - row);
            for x in gx.saturating_sub(R)..=gx.saturating_add(R).min(width - 1) {
                let (dx, dy) = (x.abs_diff(gx), y.abs_diff(gy));
                let h = dx.abs_diff(dy) as u128 * SIDE_COST + dx.min(dy) as u128 * DIAGONAL_COST;
                if h > 0 && h < best && open(row + x) {
                    best = h;
                    if h == SIDE_COST {
                        return best;
                    }
                }
            }
        }
        best
    }

    // Tile maps require an exact goal and positive, validated cell weights.
    pub(crate) fn exact_path(
        self,
        start: usize,
        goal: usize,
        diagonal: bool,
        open: impl Fn([usize; 2]) -> bool,
        weights: (&[i64], u128),
    ) -> Option<Vec<usize>> {
        if self.columns == 0
            || start >= self.count
            || goal >= self.count
            || ![start, goal]
                .into_iter()
                .all(|i| open([i % self.columns, i / self.columns]))
        {
            return None;
        }
        self.search((start, goal), 0, diagonal, open, |_, _| true, weights)
            .filter(|p| p.last() == Some(&goal))
    }

    fn search(
        self,
        (start, goal): (usize, usize),
        floor: u128,
        diagonal: bool,
        walkable: impl Fn([usize; 2]) -> bool,
        cross: impl Fn(usize, usize) -> bool,
        (costs, minimum_cost): (&[i64], u128),
    ) -> Option<Vec<usize>> {
        if self.columns == 0 || start >= self.count || goal >= self.count {
            return None;
        }
        let coords = |i| [i % self.columns, i / self.columns];
        let goal_position = coords(goal);
        let estimate = |[x, y]: [usize; 2]| {
            let dx = x.abs_diff(goal_position[0]) as u128;
            let dy = y.abs_diff(goal_position[1]) as u128;
            let paired = if diagonal { dx.min(dy) } else { 0 };
            ((dx + dy - 2 * paired) * SIDE_COST + paired * DIAGONAL_COST)
                .saturating_mul(minimum_cost)
        };
        let h = estimate(coords(start));
        // Prefer the smaller remaining distance, then the lower cell index on ties.
        let mut closest = start;
        let mut queue = BinaryHeap::from([Reverse((h, h, start))]);
        let mut visited = HashMap::from([(start, (0_u128, start))]);
        while let Some(Reverse((score, heuristic, current))) = queue.pop() {
            let cost = score - heuristic;
            if visited.get(&current).is_none_or(|&(best, _)| cost != best) {
                continue;
            }
            if heuristic < estimate(coords(closest)) {
                closest = current;
            }
            // Keep the first settled candidate on ties, exactly as the
            // full search does. A zero floor leaves exact searches unchanged.
            if current == goal || (floor > 0 && heuristic <= floor) {
                break;
            }
            for (next, step) in self.neighbors(current, diagonal, &walkable) {
                if !cross(current, next) {
                    continue;
                }
                let multiplier = costs.get(next).copied().unwrap_or(1) as u128;
                let next_cost = cost.checked_add(step * multiplier)?;
                if visited
                    .get(&next)
                    .is_some_and(|&(best, _)| best <= next_cost)
                {
                    continue;
                }
                visited.insert(next, (next_cost, current));
                let h = estimate(coords(next));
                queue.push(Reverse((next_cost.checked_add(h)?, h, next)));
            }
        }
        let mut path = vec![closest];
        while closest != start {
            closest = visited.get(&closest)?.1;
            path.push(closest);
        }
        path.reverse();
        Some(path)
    }

    /// Sample the line between two absolute elevations, one cell per step
    /// along the dominant axis. Skip endpoints and `margin` adjacent cells
    /// at either end. A missing sample or invalid coordinate blocks sight.
    pub fn height_line(
        self,
        from: (usize, f64),
        to: (usize, f64),
        margin: usize,
        top: impl Fn(usize) -> f64,
    ) -> bool {
        let (a, eye) = from;
        let (b, target) = to;
        if self.columns == 0
            || a >= self.count
            || b >= self.count
            || !eye.is_finite()
            || !target.is_finite()
        {
            return false;
        }
        let (sx, sy) = (a % self.columns, a / self.columns);
        let (ex, ey) = (b % self.columns, b / self.columns);
        let dx = sx.abs_diff(ex);
        let dy = sy.abs_diff(ey);
        let steps = dx.max(dy);
        let first = margin.saturating_add(1);
        let end = steps.saturating_sub(margin);
        if first >= end {
            return true;
        }

        // At sample k, the minor coordinate is floor((minor*k+steps/2)/steps).
        // Carry the remainder along the ray instead of doing two u128 divides
        // per cell. Compare before adding so full-width grids cannot overflow.
        let minor = dx.min(dy);
        let (offset, mut remainder) = if steps <= u32::MAX as usize {
            let n = minor as u64 * first as u64 + (steps / 2) as u64;
            ((n / steps as u64) as usize, (n % steps as u64) as usize)
        } else {
            let n = minor as u128 * first as u128 + (steps / 2) as u128;
            ((n / steps as u128) as usize, (n % steps as u128) as usize)
        };
        let (ox, oy) = if dx >= dy {
            (first, offset)
        } else {
            (offset, first)
        };
        let mut x = if sx <= ex { sx + ox } else { sx - ox };
        let mut y = if sy <= ey { sy + oy } else { sy - oy };
        let threshold = steps - minor;
        for k in first..end {
            let Some(i) = y
                .checked_mul(self.columns)
                .and_then(|base| base.checked_add(x))
                .filter(|&i| i < self.count)
            else {
                return false;
            };
            let h = top(i);
            // Preserve the exact floating-point evaluation at occlusion edges.
            let t = k as f64 / steps as f64;
            if !h.is_finite() || h > eye * (1. - t) + target * t {
                return false;
            }
            let advance = remainder >= threshold;
            if advance {
                remainder -= threshold;
            } else {
                remainder += minor;
            }
            if dx >= dy || advance {
                if sx <= ex { x += 1 } else { x -= 1 }
            }
            if dy > dx || advance {
                if sy <= ey { y += 1 } else { y -= 1 }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn obstacles_edges_and_partial_paths() {
        let g = Grid::new(4, 12);
        let path = g
            .path_toward(0, 3, |i| i != 1, |a, b| a != 5 || b != 6)
            .unwrap();
        assert_eq!(path[0..2], [0, 4]);
        assert!(!path.windows(2).any(|v| v == [5, 6]));
        assert_eq!(path.last(), Some(&3));
        assert_eq!(
            g.path_toward(0, 3, |i| i % 4 != 2, |_, _| true),
            Some(vec![0, 1])
        );
        assert_eq!(g.path_toward(0, 12, |_| true, |_, _| true), None);
        assert_eq!(
            Grid::new(0, 3).path_toward(0, 1, |_| true, |_, _| true),
            None
        );
    }
    #[test]
    fn blocked_goal_keeps_the_same_path_and_stops_locally() {
        let g = Grid::new(128, 128 * 128);
        let checks = std::cell::Cell::new(0);
        let target = 64 * 128 + 45;
        let path = g
            .path_toward(
                target - 20,
                target,
                |i| i != target,
                |_, _| {
                    checks.set(checks.get() + 1);
                    true
                },
            )
            .unwrap();
        assert_eq!(path.last(), Some(&(target - 1)));
        assert!(checks.get() < 200);
        // Compare every waypoint with unbounded A*, including a ragged last
        // row, blocked starts, unreachable neighbours and directed edges.
        let g = Grid::new(5, 23);
        for seed in 0..19 {
            for start in [0, 7, 19, 22] {
                for goal in 0..23 {
                    let open = |i: usize| i != goal && (i * 11 + seed * 7) % 17 > 3;
                    let cross = |a: usize, b: usize| (a + 3 * b + seed) % 7 != 1;
                    let full = g.search(
                        (start, goal),
                        0,
                        true,
                        |[x, y]| open(y * 5 + x),
                        cross,
                        (&[], 1),
                    );
                    assert_eq!(g.path_toward(start, goal, open, cross), full);
                }
            }
        }
    }
    #[test]
    fn height_rays_match_rounded_cells_in_both_directions() {
        use std::cell::RefCell;
        let check = |g: Grid, a: usize, b: usize, m: usize| {
            let (ax, ay) = (a % g.columns, a / g.columns);
            let (bx, by) = (b % g.columns, b / g.columns);
            let len = ax.abs_diff(bx).max(ay.abs_diff(by));
            let mut expected = Vec::new();
            let mut valid = true;
            for k in m.saturating_add(1)..len.saturating_sub(m) {
                let pos = |i: usize, j: usize| {
                    let delta = ((i.abs_diff(j) as u128 * k as u128 + (len / 2) as u128)
                        / len as u128) as usize;
                    if i <= j { i + delta } else { i - delta }
                };
                let cell = pos(ay, by) as u128 * g.columns as u128 + pos(ax, bx) as u128;
                if cell >= g.count as u128 {
                    valid = false;
                    break;
                }
                expected.push(cell as usize);
            }
            let visited = RefCell::new(Vec::new());
            let clear = g.height_line((a, 3.), (b, 4.), m, |index| {
                visited.borrow_mut().push(index);
                0.
            });
            assert_eq!(clear, valid);
            assert_eq!(
                visited.into_inner(),
                expected,
                "{g:?}, {a} to {b}, margin {m}"
            );
        };
        for g in [Grid::new(1, 24), Grid::new(11, 86), Grid::new(29, 98)] {
            for a in 0..g.count {
                for b in 0..g.count {
                    for m in [0, 1, 2, 5, usize::MAX] {
                        check(g, a, b, m);
                    }
                }
            }
        }
        check(
            Grid::new(usize::MAX, usize::MAX),
            usize::MAX - 1,
            0,
            usize::MAX / 2 - 3,
        );
        check(
            Grid::new(usize::MAX / 3, usize::MAX),
            usize::MAX - 1,
            usize::MAX / 3 - 1,
            usize::MAX / 6 - 4,
        );
    }

    #[test]
    fn elevation_interpolation_and_endpoint_margins() {
        let g = Grid::new(5, 25);
        assert!(!g.height_line((0, 4.), (24, 0.), 0, |i| if i == 12 { 2.1 } else { 0. }));
        assert!(g.height_line((24, 0.), (0, 4.), 0, |i| if i == 12 { 2. } else { 0. }));
        assert!(g.height_line((0, 1.), (4, 1.), 1, |i| if i == 1 { 9. } else { 0. }));
        assert!(!g.height_line((25, 0.), (1, 0.), 0, |_| 0.));
        assert!(!g.height_line((0, 0.), (4, 0.), 0, |_| f64::NAN));
    }
}

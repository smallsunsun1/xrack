use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet, VecDeque},
};

use super::{TileCells, TileGrid, navigation::neighbors};
use crate::VecModel;

pub const DEFAULT_TRAFFIC_BUDGET: i64 = 200_000;
const MAX_BRANCHES: usize = 512;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Constraint {
    tick: usize,
    cell: usize,
    from: Option<usize>,
}

struct Plan {
    paths: Vec<Vec<usize>>,
    rules: Vec<Vec<Constraint>>,
}

struct Exhausted;

struct TrafficGrid {
    adjacent: Vec<Vec<usize>>,
    goals: Vec<usize>,
    distances: Vec<Vec<usize>>,
    horizon: usize,
    remaining: usize,
}

impl TrafficGrid {
    fn spend(&mut self) -> Result<(), Exhausted> {
        self.remaining = self.remaining.checked_sub(1).ok_or(Exhausted)?;
        Ok(())
    }

    fn distances_to(&mut self, goal: usize) -> Result<Vec<usize>, Exhausted> {
        let mut distances = vec![usize::MAX; self.adjacent.len()];
        let mut queue = VecDeque::from([goal]);
        distances[goal] = 0;
        while let Some(cell) = queue.pop_front() {
            self.spend()?;
            let distance = distances[cell] + 1;
            if distance > self.horizon {
                continue;
            }
            for &neighbor in &self.adjacent[cell] {
                if distances[neighbor] == usize::MAX {
                    distances[neighbor] = distance;
                    queue.push_back(neighbor);
                }
            }
        }
        Ok(distances)
    }

    fn route(
        &mut self,
        agent: usize,
        start: usize,
        rules: &[Constraint],
    ) -> Result<Option<Vec<usize>>, Exhausted> {
        let goal = self.goals[agent];
        let distance = self.distances[agent][start];
        if distance > self.horizon {
            return Ok(None);
        }
        let earliest_settle = rules
            .iter()
            .filter(|rule| rule.cell == goal && (rule.from.is_none() || rule.from == Some(goal)))
            .map(|rule| rule.tick)
            .max()
            .unwrap_or_default();
        let blocked: HashSet<_> = rules.iter().copied().collect();
        let mut queue = BinaryHeap::from([Reverse((distance, 0, start))]);
        let mut previous = HashMap::from([((0, start), start)]);
        while let Some(Reverse((_, tick, cell))) = queue.pop() {
            self.spend()?;
            if cell == goal && tick >= earliest_settle {
                let mut route = vec![cell];
                let mut position = cell;
                for time in (1..=tick).rev() {
                    position = previous[&(time, position)];
                    route.push(position);
                }
                route.reverse();
                return Ok(Some(route));
            }
            let arrival = tick + 1;
            if arrival > self.horizon {
                continue;
            }
            // Visiting the same tile at different times gives different legal successors.
            for next in std::iter::once(cell).chain(self.adjacent[cell].iter().copied()) {
                let distance = self.distances[agent][next];
                if distance > self.horizon - arrival
                    || blocked.contains(&Constraint {
                        tick: arrival,
                        cell: next,
                        from: None,
                    })
                    || blocked.contains(&Constraint {
                        tick: arrival,
                        cell: next,
                        from: Some(cell),
                    })
                {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    previous.entry((arrival, next))
                {
                    entry.insert(cell);
                    queue.push(Reverse((arrival + distance, arrival, next)));
                }
            }
        }
        Ok(None)
    }

    fn solve(&mut self, starts: &[usize]) -> Result<Option<Vec<Vec<usize>>>, Exhausted> {
        if starts.len() > 1 && cannot_pass(&self.adjacent, starts, &self.goals) {
            return Ok(None);
        }
        let mut paths = Vec::with_capacity(starts.len());
        for (agent, &start) in starts.iter().enumerate() {
            let distances = self.distances_to(self.goals[agent])?;
            self.distances.push(distances);
            let Some(path) = self.route(agent, start, &[])? else {
                return Ok(None);
            };
            paths.push(path);
        }
        let cost = plan_cost(&paths);
        let mut plans = vec![Some(Plan {
            paths,
            rules: vec![Vec::new(); starts.len()],
        })];
        let mut queue = BinaryHeap::from([Reverse((cost, 0))]);
        let mut expanded = 0;
        while let Some(Reverse((_, index))) = queue.pop() {
            self.spend()?;
            if expanded == MAX_BRANCHES {
                return Err(Exhausted);
            }
            expanded += 1;
            let Some(plan) = plans[index].take() else {
                continue;
            };
            let Some(conflict) = first_conflict(&plan.paths) else {
                return Ok(Some(plan.paths));
            };
            // At least one participant must change its conflicting move.
            for (agent, rule) in conflict {
                let mut rules = plan.rules.clone();
                rules[agent].push(rule);
                if let Some(path) = self.route(agent, starts[agent], &rules[agent])? {
                    let mut paths = plan.paths.clone();
                    paths[agent] = path;
                    queue.push(Reverse((plan_cost(&paths), plans.len())));
                    plans.push(Some(Plan { paths, rules }));
                }
            }
        }
        Ok(None)
    }
}

// In a component that is a simple chain, legal orthogonal moves and waits
// preserve the order of actors. Prove these failures without branching on waits.
fn cannot_pass(adjacent: &[Vec<usize>], starts: &[usize], goals: &[usize]) -> bool {
    let mut seen = vec![false; adjacent.len()];
    let mut order = vec![None; adjacent.len()];
    for endpoint in 0..adjacent.len() {
        if seen[endpoint] || adjacent[endpoint].len() != 1 {
            continue;
        }
        let mut corridor = Vec::new();
        let mut previous = None;
        let mut cell = endpoint;
        while adjacent[cell].len() <= 2 {
            seen[cell] = true;
            corridor.push(cell);
            let next = adjacent[cell]
                .iter()
                .copied()
                .find(|&next| Some(next) != previous);
            let Some(next) = next else {
                for (rank, cell) in corridor.into_iter().enumerate() {
                    order[cell] = Some((endpoint, rank));
                }
                break;
            };
            previous = Some(cell);
            cell = next;
        }
    }
    for (left, (&start, &goal)) in starts.iter().zip(goals).enumerate() {
        let Some((corridor, from)) = order[start] else {
            continue;
        };
        let Some((goal_corridor, to)) = order[goal] else {
            continue;
        };
        if goal_corridor != corridor {
            continue;
        }
        for (&other_start, &other_goal) in starts.iter().zip(goals).skip(left + 1) {
            let Some((other_corridor, other_from)) = order[other_start] else {
                continue;
            };
            let Some((other_end, other_to)) = order[other_goal] else {
                continue;
            };
            if other_corridor == corridor
                && other_end == corridor
                && (from < other_from) != (to < other_to)
            {
                return true;
            }
        }
    }
    false
}

fn at(path: &[usize], tick: usize) -> usize {
    path[tick.min(path.len() - 1)]
}

fn plan_cost(paths: &[Vec<usize>]) -> usize {
    paths.iter().map(|path| path.len() - 1).sum()
}

fn first_conflict(paths: &[Vec<usize>]) -> Option<[(usize, Constraint); 2]> {
    let end = paths.iter().map(Vec::len).max()?;
    for tick in 1..end {
        for (left, a) in paths.iter().enumerate() {
            let a_cell = at(a, tick);
            let a_from = at(a, tick - 1);
            for (right, b) in paths.iter().enumerate().skip(left + 1) {
                let b_cell = at(b, tick);
                let b_from = at(b, tick - 1);
                if a_cell == b_cell || (a_cell == b_from && b_cell == a_from) {
                    let edge = a_cell != b_cell;
                    return Some([
                        (
                            left,
                            Constraint {
                                tick,
                                cell: a_cell,
                                from: edge.then_some(a_from),
                            },
                        ),
                        (
                            right,
                            Constraint {
                                tick,
                                cell: b_cell,
                                from: edge.then_some(b_from),
                            },
                        ),
                    ]);
                }
            }
        }
    }
    None
}

/// Plan a shared horizon with orthogonal moves and waits. The first entry is
/// 1 on success, 0 if no plan fits the horizon, -1 on budget exhaustion, or
/// -2 for invalid input. Success appends horizon+1 cells per actor in input order.
#[doc(hidden)]
pub fn plan_tile_traffic(
    cells: TileCells<'_>,
    columns: i64,
    starts: TileCells<'_>,
    goals: TileCells<'_>,
    blocking: TileCells<'_>,
    [horizon, budget]: [i64; 2],
) -> VecModel<i64> {
    let input = || {
        let grid = TileGrid::new(cells, columns)?;
        let columns = grid.size()[0];
        let horizon = usize::try_from(horizon)
            .ok()
            .filter(|h| (1..=64).contains(h))?;
        let budget = usize::try_from(budget)
            .ok()
            .filter(|b| (1..=2_000_000).contains(b))?;
        if cells.len() == 0
            || cells.len() > 65_536
            || starts.len() == 0
            || starts.len() > 16
            || starts.len() != goals.len()
        {
            return None;
        }
        let blocking = blocking.as_set();
        let walkable = |coords| {
            grid.tile(coords)
                .is_some_and(|tile| !blocking.contains(&tile))
        };
        let endpoints = |source: TileCells<'_>| {
            let mut seen = HashSet::new();
            (0..source.len())
                .map(|index| {
                    let cell = usize::try_from(source.get(index)?).ok()?;
                    (cell < cells.len()
                        && walkable([cell % columns, cell / columns])
                        && seen.insert(cell))
                    .then_some(cell)
                })
                .collect::<Option<Vec<_>>>()
        };
        let starts = endpoints(starts)?;
        let goals = endpoints(goals)?;
        let adjacent = (0..cells.len())
            .map(|cell| {
                if walkable([cell % columns, cell / columns]) {
                    neighbors(&grid, cell, false, &walkable)
                        .map(|(next, _)| next)
                        .collect()
                } else {
                    Vec::new()
                }
            })
            .collect();
        Some((
            TrafficGrid {
                adjacent,
                goals,
                distances: Vec::new(),
                horizon,
                remaining: budget,
            },
            starts,
        ))
    };
    let Some((mut grid, starts)) = input() else {
        return vec![-2].into();
    };
    match grid.solve(&starts) {
        Ok(Some(paths)) => {
            let mut result = vec![1];
            for path in paths {
                result.extend((0..=grid.horizon).map(|tick| at(&path, tick) as i64));
            }
            result.into()
        }
        Ok(None) => vec![0].into(),
        Err(Exhausted) => vec![-1].into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(cells: &[i64], starts: &[i64], goals: &[i64], horizon: i64, budget: i64) -> Vec<i64> {
        plan_tile_traffic(
            TileCells::Slice(cells),
            7,
            TileCells::Slice(starts),
            TileCells::Slice(goals),
            TileCells::Slice(&[1]),
            [horizon, budget],
        )
        .snapshot()
    }

    #[test]
    fn opposing_actors_use_a_siding_and_hold_their_goals() {
        let tiles = [1, 1, 1, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1];
        let result = query(&tiles, &[8, 12], &[12, 8], 9, DEFAULT_TRAFFIC_BUDGET);
        assert_eq!(result[0], 1);
        let paths = result[1..].chunks_exact(10).collect::<Vec<_>>();
        assert_eq!((paths[0][0], paths[1][0]), (8, 12));
        assert_eq!((paths[0][9], paths[1][9]), (12, 8));
        assert!(paths.iter().any(|path| path.contains(&3)));
        for time in 1..=9 {
            assert_ne!(paths[0][time], paths[1][time]);
            assert_ne!(
                (paths[0][time], paths[1][time]),
                (paths[1][time - 1], paths[0][time - 1])
            );
        }
        assert_eq!(
            result,
            query(&tiles, &[8, 12], &[12, 8], 9, DEFAULT_TRAFFIC_BUDGET)
        );
    }

    #[test]
    fn invalid_unreachable_and_budget_exhausted_are_distinct() {
        let tiles = [0, 0, 0, 0, 0, 0, 0];
        assert_eq!(query(&tiles, &[1, 4], &[6, 6], 6, 1000), [-2]);
        assert_eq!(query(&tiles, &[1], &[4], 2, 1000), [0]);
        assert_eq!(
            query(&tiles, &[1, 4], &[4, 1], 4, DEFAULT_TRAFFIC_BUDGET),
            [0]
        );
        assert_eq!(query(&tiles, &[1, 4], &[4, 1], 9, 1), [0]);
        assert_eq!(query(&tiles, &[1], &[4], 4, 1), [-1]);
    }

    #[test]
    fn an_actor_starting_at_its_goal_can_yield_then_return() {
        let tiles = [1, 1, 1, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1];
        let result = query(&tiles, &[8, 10], &[12, 10], 6, DEFAULT_TRAFFIC_BUDGET);
        assert_eq!(result[0], 1);
        assert_eq!(&result[1..8], &[8, 9, 10, 11, 12, 12, 12]);
        let yielding = &result[8..];
        assert_eq!(yielding.first(), Some(&10));
        assert_eq!(yielding.last(), Some(&10));
        assert!(yielding.contains(&3));
    }
}

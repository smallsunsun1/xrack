//! Bounded conflict-based search shared by tile maps and spatial link graphs.
//! A path that ends early reserves its final node for the rest of the horizon.

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet, VecDeque},
};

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

#[derive(Clone, Copy, Debug)]
pub(crate) enum Conflict {
    Arrival,
    Traversal,
}

pub(crate) struct TrafficLimits {
    horizon: usize,
    budget: usize,
}

impl TrafficLimits {
    pub(crate) fn new(horizon: i64, budget: i64) -> Option<Self> {
        Some(Self {
            horizon: usize::try_from(horizon)
                .ok()
                .filter(|h| (1..=64).contains(h))?,
            budget: usize::try_from(budget)
                .ok()
                .filter(|b| (1..=2_000_000).contains(b))?,
        })
    }

    pub(crate) fn plan(
        self,
        adjacent: Vec<Vec<usize>>,
        directed: bool,
        starts: &[usize],
        goals: Vec<usize>,
        conflict: impl Fn([usize; 2], [usize; 2]) -> Option<Conflict>,
    ) -> VecModel<i64> {
        // Distances are propagated *backwards* from each destination.
        let incoming = directed.then(|| {
            let mut reverse = vec![Vec::new(); adjacent.len()];
            for (source, edges) in adjacent.iter().enumerate() {
                for &destination in edges {
                    reverse[destination].push(source);
                }
            }
            reverse
        });
        let mut search = TrafficSearch {
            adjacent,
            incoming,
            goals,
            distances: Vec::new(),
            horizon: self.horizon,
            remaining: self.budget,
        };
        match search.solve(starts, conflict) {
            Ok(Some(paths)) => {
                let mut result = vec![1];
                for path in paths {
                    result.extend((0..=self.horizon).map(|tick| at(&path, tick) as i64));
                }
                result.into()
            }
            Ok(None) => vec![0].into(),
            Err(Exhausted) => vec![-1].into(),
        }
    }
}

struct TrafficSearch {
    adjacent: Vec<Vec<usize>>,
    incoming: Option<Vec<Vec<usize>>>,
    goals: Vec<usize>,
    distances: Vec<Vec<usize>>,
    horizon: usize,
    remaining: usize,
}

impl TrafficSearch {
    // Preserve the tile budget for up to four neighbors. A high-degree
    // authored graph must not turn one expansion into unbounded work.
    fn charge_fanout(remaining: &mut usize, degree: usize) -> Result<(), Exhausted> {
        *remaining = remaining
            .checked_sub(degree.saturating_sub(1) / 4)
            .ok_or(Exhausted)?;
        Ok(())
    }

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
            let edges = &self.incoming.as_ref().unwrap_or(&self.adjacent)[cell];
            Self::charge_fanout(&mut self.remaining, edges.len())?;
            for &neighbor in edges {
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
            Self::charge_fanout(&mut self.remaining, self.adjacent[cell].len())?;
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

    fn solve(
        &mut self,
        starts: &[usize],
        conflict: impl Fn([usize; 2], [usize; 2]) -> Option<Conflict>,
    ) -> Result<Option<Vec<Vec<usize>>>, Exhausted> {
        if starts.len() > 1 {
            // Even with every one-way link relaxed, a simple corridor cannot
            // be used to swap order. This proof also works on mixed graphs.
            let undirected = self.incoming.as_ref().map(|incoming| {
                self.adjacent
                    .iter()
                    .zip(incoming)
                    .map(|(outgoing, incoming)| {
                        let mut edges = outgoing.clone();
                        edges.extend_from_slice(incoming);
                        edges.sort_unstable();
                        edges.dedup();
                        edges
                    })
                    .collect::<Vec<_>>()
            });
            if cannot_pass(
                undirected.as_ref().unwrap_or(&self.adjacent),
                starts,
                &self.goals,
            ) {
                return Ok(None);
            }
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
            let Some(conflict) = first_conflict(&plan.paths, &conflict) else {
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

fn first_conflict(
    paths: &[Vec<usize>],
    spatial: &impl Fn([usize; 2], [usize; 2]) -> Option<Conflict>,
) -> Option<[(usize, Constraint); 2]> {
    let end = paths.iter().map(Vec::len).max()?;
    for tick in 1..end {
        for (left, a) in paths.iter().enumerate() {
            let a_cell = at(a, tick);
            let a_from = at(a, tick - 1);
            for (right, b) in paths.iter().enumerate().skip(left + 1) {
                let b_cell = at(b, tick);
                let b_from = at(b, tick - 1);
                let kind = if a_cell == b_cell {
                    Some(Conflict::Arrival)
                } else if a_cell == b_from && b_cell == a_from {
                    Some(Conflict::Traversal)
                } else {
                    spatial([a_from, a_cell], [b_from, b_cell])
                };
                if let Some(kind) = kind {
                    // A mid-edge conflict excludes only that move. Arriving
                    // at the same node from another approach can still work.
                    let edge = matches!(kind, Conflict::Traversal);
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

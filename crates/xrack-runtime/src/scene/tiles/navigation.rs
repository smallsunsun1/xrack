use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

use super::{TileCells, TileGrid};
use crate::{Length, Point2D, VecModel};
use xrack_syntax::stage_route::{StageRoute, StageRouteResult};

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

/// Convert a point in the map's local coordinates to a present cell index.
#[doc(hidden)]
pub fn tile_cell_index(
    cells: TileCells<'_>,
    columns: i64,
    tile_size: [Length; 2],
    point: Point2D,
) -> i64 {
    let index = || {
        let [x, y] = [point.x.0, point.y.0];
        let [width, height] = tile_size.map(|length| length.0);
        if x < 0.0
            || y < 0.0
            || ![x, y, width, height].into_iter().all(f64::is_finite)
            || width <= 0.0
            || height <= 0.0
        {
            return None;
        }
        let cell = [(x / width).floor() as usize, (y / height).floor() as usize];
        let grid = TileGrid::new(cells, columns)?;
        grid.tile(cell)?;
        i64::try_from(grid.index(cell)?).ok()
    };
    index().unwrap_or(-1)
}

/// Find a minimum-cost route, including both endpoints, through present walkable tiles.
#[doc(hidden)]
pub fn find_tile_path(
    cells: TileCells<'_>,
    columns: i64,
    start: i64,
    goal: i64,
    blocking: TileCells<'_>,
    diagonal: bool,
) -> VecModel<i64> {
    find_tile_path_with_costs(
        cells,
        columns,
        start,
        goal,
        blocking,
        diagonal,
        TileCells::Slice(&[]),
    )
}

/// Find a route with an optional positive movement multiplier for each cell.
#[doc(hidden)]
pub fn find_tile_path_with_costs(
    cells: TileCells<'_>,
    columns: i64,
    start: i64,
    goal: i64,
    blocking: TileCells<'_>,
    diagonal: bool,
    costs: TileCells<'_>,
) -> VecModel<i64> {
    let path = || {
        let grid = TileGrid::new(cells, columns)?;
        let start = usize::try_from(start).ok()?;
        let goal = usize::try_from(goal).ok()?;
        let (costs, minimum_cost) = navigation_costs(cells.len(), costs)?;
        let blocking = blocking.as_set();
        let walkable = |coords| {
            grid.tile(coords)
                .is_some_and(|tile| !blocking.contains(&tile))
        };
        shortest_path(&grid, start, goal, diagonal, walkable, &costs, minimum_cost)
    };
    path().unwrap_or_default().into()
}

/// Follow orthogonal moves and forced, directed portal transitions.
/// A portal step is encoded as the entrance, -1, then the landing cell.
#[doc(hidden)]
pub fn find_linked_tile_path(
    tiles: TileCells<'_>,
    columns: i64,
    [start, goal]: [i64; 2],
    blocking: TileCells<'_>,
    links: TileCells<'_>,
    costs: TileCells<'_>,
    enter_goal: bool,
) -> VecModel<i64> {
    if links.len() == 0 {
        return find_tile_path_with_costs(tiles, columns, start, goal, blocking, false, costs);
    }
    let path = || {
        let grid = TileGrid::new(tiles, columns)?;
        let count = tiles.len();
        if links.len() != count {
            return None;
        }
        let (costs, _) = navigation_costs(count, costs)?;
        let blocking = blocking.as_set();
        let columns = grid.size()[0];
        let walkable = |coords| {
            grid.tile(coords)
                .is_some_and(|tile| !blocking.contains(&tile))
        };
        let open = |index| index < count && walkable([index % columns, index / columns]);
        let start = usize::try_from(start).ok().filter(|&cell| open(cell))?;
        let goal = usize::try_from(goal).ok().filter(|&cell| open(cell))?;
        let mut landings = Vec::with_capacity(count);
        for cell in 0..count {
            let landing = match links.get(cell)? {
                -1 => None,
                target => {
                    let target = usize::try_from(target).ok()?;
                    if target == cell || !open(cell) || !open(target) {
                        return None;
                    }
                    Some(target)
                }
            };
            landings.push(landing);
        }
        // Clicking an entrance requests a transit, even if a route can land on that entrance.
        // An actor already standing there must leave before it can use it again.
        let terminal = if enter_goal && start != goal && landings[goal].is_some() {
            count
        } else {
            goal
        };
        let mut queue = BinaryHeap::from([Reverse((0_u128, start))]);
        let mut visited = vec![None; count + 1];
        visited[start] = Some((0, start, start));
        while let Some(Reverse((cost, current))) = queue.pop() {
            if visited[current].is_none_or(|(best, _, _)| cost != best) {
                continue;
            }
            if current == terminal {
                let mut route = Vec::new();
                let mut cursor = terminal;
                while cursor != start {
                    let (_, previous, entry) = visited[cursor]?;
                    if let Some(landing) = landings[entry] {
                        route.push(i64::try_from(landing).ok()?);
                        route.push(-1);
                    }
                    route.push(i64::try_from(entry).ok()?);
                    cursor = previous;
                }
                route.push(i64::try_from(start).ok()?);
                route.reverse();
                return Some(route);
            }
            for (entry, step) in neighbors(&grid, current, false, &walkable) {
                let next = if entry == goal && terminal != goal {
                    terminal
                } else {
                    landings[entry].unwrap_or(entry)
                };
                let total =
                    cost.checked_add(step * costs.get(entry).copied().unwrap_or(1) as u128)?;
                if visited[next].is_none_or(|(best, _, _)| total < best) {
                    visited[next] = Some((total, current, entry));
                    queue.push(Reverse((total, next)));
                }
            }
        }
        None
    };
    path().unwrap_or_default().into()
}

fn navigation_costs(count: usize, costs: TileCells<'_>) -> Option<(Cow<'_, [i64]>, u128)> {
    let costs = match costs {
        TileCells::Slice(slice) => Cow::Borrowed(slice),
        TileCells::Model(model) => Cow::Owned(model.snapshot()),
    };
    if costs.is_empty() {
        return Some((costs, 1));
    }
    let minimum = *costs.iter().min()?;
    (costs.len() == count && minimum > 0).then_some((costs, minimum as u128))
}

/// Check whether a standard stage can be completed from its initial state.
#[doc(hidden)]
pub fn check_stage_route(
    tiles: TileCells<'_>,
    columns: i64,
    endpoints: [i64; 2],
    links: TileCells<'_>,
    doors: TileCells<'_>,
    switches: TileCells<'_>,
) -> i64 {
    stage_route(tiles, columns, endpoints, links, doors, switches)
        .map_or(StageRouteResult::Invalid, |route| route.check()) as i64
}

/// Plan a walk and portal sequence through a stage that uses switches.
#[doc(hidden)]
pub fn find_stage_route(
    tiles: TileCells<'_>,
    columns: i64,
    endpoints: [i64; 2],
    links: TileCells<'_>,
    doors: TileCells<'_>,
    switches: TileCells<'_>,
) -> VecModel<i64> {
    stage_route(tiles, columns, endpoints, links, doors, switches)
        .and_then(|route| route.plan().ok())
        .unwrap_or_default()
        .into()
}

fn stage_route(
    tiles: TileCells<'_>,
    columns: i64,
    [start, goal]: [i64; 2],
    links: TileCells<'_>,
    doors: TileCells<'_>,
    switches: TileCells<'_>,
) -> Option<StageRoute> {
    let collect = |cells: TileCells<'_>| {
        (0..cells.len())
            .map(|index| cells.get(index))
            .collect::<Option<Vec<_>>>()
    };
    Some(StageRoute {
        tiles: collect(tiles)?,
        columns,
        start,
        goal,
        links: collect(links)?,
        doors: collect(doors)?,
        switches: collect(switches)?,
    })
}

pub(super) fn neighbors<'a>(
    grid: &'a TileGrid<'_>,
    cell: usize,
    diagonal: bool,
    walkable: &'a impl Fn([usize; 2]) -> bool,
) -> impl Iterator<Item = (usize, u128)> + 'a {
    let columns = grid.size()[0];
    let [x, y] = [cell % columns, cell / columns];
    let steps = if diagonal { &STEPS[..] } else { &STEPS[..4] };
    steps.iter().filter_map(move |&(dx, dy)| {
        let [nx, ny] = [x.checked_add_signed(dx)?, y.checked_add_signed(dy)?];
        let next = grid.index([nx, ny])?;
        let diagonal = dx != 0 && dy != 0;
        if !walkable([nx, ny]) || diagonal && (!walkable([nx, y]) || !walkable([x, ny])) {
            return None;
        }
        Some((next, if diagonal { DIAGONAL_COST } else { SIDE_COST }))
    })
}

/// Return a next cell per tile for minimum-cost travel to any walkable goal.
///
/// Goals point to themselves. Unreachable, missing, and blocked cells use -1.
#[doc(hidden)]
pub fn tile_flow_field(
    cells: TileCells<'_>,
    columns: i64,
    goals: TileCells<'_>,
    blocking: TileCells<'_>,
    diagonal: bool,
    costs: TileCells<'_>,
) -> VecModel<i64> {
    let field = || {
        let grid = TileGrid::new(cells, columns)?;
        let (costs, _) = navigation_costs(cells.len(), costs)?;
        let blocking = blocking.as_set();
        let walkable = |coords| {
            grid.tile(coords)
                .is_some_and(|tile| !blocking.contains(&tile))
        };
        let columns = grid.size()[0];
        let mut distance = vec![u128::MAX; cells.len()];
        let mut next = vec![-1; cells.len()];
        let mut queue = BinaryHeap::new();
        for goal in (0..goals.len()).filter_map(|index| goals.get(index)) {
            if let Ok(cell) = usize::try_from(goal)
                && cell < cells.len()
                && walkable([cell % columns, cell / columns])
                && distance[cell] != 0
            {
                distance[cell] = 0;
                next[cell] = goal;
                queue.push(Reverse((0, cell)));
            }
        }
        while let Some(Reverse((cost, cell))) = queue.pop() {
            if cost != distance[cell] {
                continue;
            }
            let cell_index = i64::try_from(cell).ok()?;
            // The reverse edge corresponds to entering the current cell in forward travel.
            let enter_cost = costs.get(cell).copied().unwrap_or(1) as u128;
            for (previous, step) in neighbors(&grid, cell, diagonal, &walkable) {
                let candidate = cost.checked_add(step * enter_cost)?;
                if candidate < distance[previous] {
                    distance[previous] = candidate;
                    next[previous] = cell_index;
                    queue.push(Reverse((candidate, previous)));
                } else if candidate == distance[previous] && cell_index < next[previous] {
                    next[previous] = cell_index;
                }
            }
        }
        Some(next)
    };
    field().unwrap_or_default().into()
}

/// Return the minimum cost of reaching each cell with orthogonal moves within a budget.
/// The start costs zero, and cells outside the range use -1.
#[doc(hidden)]
pub fn tile_reach_costs(
    cells: TileCells<'_>,
    columns: i64,
    start: i64,
    budget: i64,
    blocking: TileCells<'_>,
    costs: TileCells<'_>,
    occupied: TileCells<'_>,
) -> VecModel<i64> {
    let range = || {
        let grid = TileGrid::new(cells, columns)?;
        let start = usize::try_from(start).ok()?;
        let (costs, _) = navigation_costs(cells.len(), costs)?;
        let blocking = blocking.as_set();
        let occupied = occupied.as_set();
        let columns = grid.size()[0];
        let walkable = |coords| {
            grid.tile(coords)
                .is_some_and(|tile| !blocking.contains(&tile))
                && grid
                    .index(coords)
                    .is_some_and(|cell| !occupied.contains(&(cell as i64)))
        };
        if budget < 0 || start >= cells.len() || !walkable([start % columns, start / columns]) {
            return None;
        }

        let mut distance = vec![-1; cells.len()];
        distance[start] = 0;
        let mut queue = BinaryHeap::from([Reverse((0_i64, start))]);
        while let Some(Reverse((cost, cell))) = queue.pop() {
            if cost != distance[cell] || cost == budget {
                continue;
            }
            for (next, _) in neighbors(&grid, cell, false, &walkable) {
                let step = costs.get(next).copied().unwrap_or(1);
                if step <= budget - cost {
                    let candidate = cost + step;
                    if distance[next] < 0 || candidate < distance[next] {
                        distance[next] = candidate;
                        queue.push(Reverse((candidate, next)));
                    }
                }
            }
        }
        Some(distance)
    };
    range().unwrap_or_default().into()
}

fn shortest_path(
    grid: &TileGrid<'_>,
    start: usize,
    goal: usize,
    diagonal: bool,
    walkable: impl Fn([usize; 2]) -> bool,
    costs: &[i64],
    minimum_cost: u128,
) -> Option<Vec<i64>> {
    let columns = grid.size()[0];
    let coords = |cell| [cell % columns, cell / columns];
    let goal_position = coords(goal);
    if !walkable(coords(start)) || !walkable(goal_position) {
        return None;
    }
    let estimate = |[x, y]: [usize; 2]| {
        let dx = x.abs_diff(goal_position[0]) as u128;
        let dy = y.abs_diff(goal_position[1]) as u128;
        let paired = if diagonal { dx.min(dy) } else { 0 };
        ((dx + dy - 2 * paired) * SIDE_COST + paired * DIAGONAL_COST).saturating_mul(minimum_cost)
    };
    let h = estimate(coords(start));
    // Prefer the smaller remaining distance, then the lower cell index on ties.
    let mut queue = BinaryHeap::from([Reverse((h, h, start))]);
    let mut visited = HashMap::from([(start, (0_u128, start))]);
    while let Some(Reverse((score, heuristic, current))) = queue.pop() {
        let cost = score - heuristic;
        if visited.get(&current).is_none_or(|&(best, _)| cost != best) {
            continue;
        }
        if current == goal {
            let mut path = Vec::new();
            let mut cursor = goal;
            loop {
                path.push(i64::try_from(cursor).ok()?);
                if cursor == start {
                    break;
                }
                cursor = visited.get(&cursor)?.1;
            }
            path.reverse();
            return Some(path);
        }
        for (next, step) in neighbors(grid, current, diagonal, &walkable) {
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
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_paths_follow_directed_portals_and_charge_the_entrance() {
        let tiles = TileCells::Slice(&[0, 0, 1, 0, 0, 1, 0, 0, 0]);
        let links = TileCells::Slice(&[-1, 3, -1, -1, 6, -1, 1, -1, -1]);
        let solid = TileCells::Slice(&[1]);
        let empty = TileCells::Slice(&[]);
        let route = |start, goal, enter| {
            find_linked_tile_path(tiles, 9, [start, goal], solid, links, empty, enter).snapshot()
        };
        assert_eq!(route(0, 8, false), [0, 1, -1, 3, 4, -1, 6, 7, 8]);
        assert_eq!(route(0, 4, true), [0, 1, -1, 3, 4, -1, 6]);
        assert!(route(0, 4, false).is_empty());
        assert_eq!(route(8, 1, false), [8, 7, 6, -1, 1]);
        assert_eq!(route(1, 1, true), [1]);

        let map = TileCells::Slice(&[0; 8]);
        let shortcut = TileCells::Slice(&[-1, 3, -1, -1, -1, -1, -1, -1]);
        assert_eq!(
            find_linked_tile_path(map, 4, [0, 3], solid, shortcut, empty, false).snapshot(),
            [0, 1, -1, 3]
        );
        let expensive = TileCells::Slice(&[1, 9, 1, 1, 1, 1, 1, 1]);
        let route =
            find_linked_tile_path(map, 4, [0, 3], solid, shortcut, expensive, false).snapshot();
        assert_eq!(route.first(), Some(&0));
        assert_eq!(route.last(), Some(&3));
        assert!(!route.contains(&-1));
        for invalid in [
            &[1, 2][..],
            &[-1, 1, -1, -1, -1, -1, -1, -1],
            &[-1, 8, -1, -1, -1, -1, -1, -1],
        ] {
            assert!(
                find_linked_tile_path(
                    map,
                    4,
                    [0, 3],
                    solid,
                    TileCells::Slice(invalid),
                    empty,
                    false
                )
                .is_empty()
            );
        }
    }

    #[test]
    fn flow_uses_the_cheapest_goal_and_stable_next_step_on_ties() {
        let clear = TileCells::Slice(&[0; 9]);
        let empty = TileCells::Slice(&[]);
        for goals in [[0, 8, -1], [8, 8, 0]] {
            assert_eq!(
                tile_flow_field(clear, 3, TileCells::Slice(&goals), empty, false, empty).snapshot(),
                [0, 0, 1, 0, 1, 8, 3, 8, 8]
            );
        }
        assert_eq!(
            tile_flow_field(
                TileCells::Slice(&[0; 3]),
                3,
                TileCells::Slice(&[0, 2]),
                empty,
                false,
                TileCells::Slice(&[10, 1, 1]),
            )
            .snapshot(),
            [0, 2, 2]
        );
    }

    #[test]
    fn flow_preserves_missing_cells_and_forbids_diagonal_corner_cutting() {
        let solid = TileCells::Slice(&[1]);
        let empty = TileCells::Slice(&[]);
        assert_eq!(
            tile_flow_field(
                TileCells::Slice(&[0, 1, 1, 0]),
                2,
                TileCells::Slice(&[3, 1]),
                solid,
                true,
                empty,
            )
            .snapshot(),
            [-1, -1, -1, 3]
        );
        assert_eq!(
            tile_flow_field(
                TileCells::Slice(&[0, -1, 1, 0, 0]),
                3,
                TileCells::Slice(&[4, 5, -9]),
                solid,
                true,
                empty,
            )
            .snapshot(),
            [3, -1, -1, 4, 4]
        );
        let clear = TileCells::Slice(&[0; 3]);
        assert_eq!(
            tile_flow_field(clear, 3, empty, solid, false, empty).snapshot(),
            [-1, -1, -1]
        );
        assert!(tile_flow_field(clear, 0, empty, solid, false, empty).is_empty());
        assert!(
            tile_flow_field(clear, 3, empty, solid, false, TileCells::Slice(&[1, 0])).is_empty()
        );
    }

    #[test]
    fn reachable_costs_take_cheaper_detours_and_do_not_enter_occupied_cells() {
        let cells = TileCells::Slice(&[0; 9]);
        let solid = TileCells::Slice(&[1]);
        let costs = TileCells::Slice(&[1, 1, 1, 1, 9, 1, 1, 1, 1]);
        let empty = TileCells::Slice(&[]);
        assert_eq!(
            tile_reach_costs(cells, 3, 3, 4, solid, costs, empty).snapshot(),
            [1, 2, 3, 0, -1, 4, 1, 2, 3],
        );
        assert_eq!(
            tile_reach_costs(cells, 3, 3, 4, solid, costs, TileCells::Slice(&[0, 6])).snapshot(),
            [-1, -1, -1, 0, -1, -1, -1, -1, -1],
        );
    }

    #[test]
    fn reachable_costs_handle_partial_grids_invalid_queries_and_large_budgets() {
        let cells = TileCells::Slice(&[0, 1, -1, 0]);
        let solid = TileCells::Slice(&[1]);
        let empty = TileCells::Slice(&[]);
        assert_eq!(
            tile_reach_costs(cells, 3, 0, 0, solid, empty, empty).snapshot(),
            [0, -1, -1, -1],
        );
        assert_eq!(
            tile_reach_costs(
                cells,
                3,
                0,
                i64::MAX,
                solid,
                TileCells::Slice(&[1, 1, 1, i64::MAX]),
                empty
            )
            .snapshot(),
            [0, -1, -1, i64::MAX],
        );
        for (columns, start, budget, costs, occupied) in [
            (0, 0, 3, empty, empty),
            (3, 0, -1, empty, empty),
            (3, 1, 3, empty, empty),
            (3, 2, 3, empty, empty),
            (3, 4, 3, empty, empty),
            (3, 0, 3, TileCells::Slice(&[1]), empty),
            (3, 0, 3, TileCells::Slice(&[1, 1, 1, 0]), empty),
            (3, 0, 3, empty, TileCells::Slice(&[0])),
        ] {
            assert!(
                tile_reach_costs(cells, columns, start, budget, solid, costs, occupied).is_empty()
            );
        }
    }

    #[test]
    fn paths_are_stable_and_diagonal_steps_cannot_cut_corners() {
        let solid = TileCells::Slice(&[1]);
        let clear = TileCells::Slice(&[0; 9]);
        assert_eq!(
            find_tile_path(clear, 3, 0, 8, solid, false).snapshot(),
            [0, 1, 2, 5, 8]
        );
        assert_eq!(
            find_tile_path(clear, 3, 0, 8, solid, true).snapshot(),
            [0, 4, 8]
        );
        let wall = TileCells::Slice(&[0, 1, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(
            find_tile_path(wall, 3, 0, 2, solid, true).snapshot(),
            [0, 3, 6, 7, 8, 5, 2]
        );
        assert!(find_tile_path(TileCells::Slice(&[0, 1, 1, 0]), 2, 0, 3, solid, true).is_empty());
    }

    #[test]
    fn weighted_paths_prefer_lower_cost_and_validate_the_entire_grid() {
        let clear = TileCells::Slice(&[0; 9]);
        let path = |costs, diagonal| {
            find_tile_path_with_costs(clear, 3, 3, 5, TileCells::Slice(&[1]), diagonal, costs)
                .snapshot()
        };
        let costs = TileCells::Slice(&[1, 1, 1, 1, 10, 1, 1, 1, 1]);
        assert_eq!(path(costs, false), [3, 0, 1, 2, 5]);
        assert_eq!(path(costs, true), [3, 1, 5]);
        assert_eq!(path(TileCells::Slice(&[i64::MAX; 9]), false), [3, 4, 5]);
        assert!(path(TileCells::Slice(&[1, 1]), false).is_empty());
        assert!(path(TileCells::Slice(&[1, 1, 1, 1, 1, 1, 1, 1, 0]), false).is_empty());
    }

    #[test]
    fn partial_rows_and_cell_boundaries_preserve_valid_indices() {
        let cells = TileCells::Slice(&[0, -1, 1, 0, 0]);
        let solid = TileCells::Slice(&[1]);
        assert_eq!(find_tile_path(cells, 3, 4, 4, solid, false).snapshot(), [4]);
        assert!(find_tile_path(cells, 3, 0, 5, solid, false).is_empty());
        assert!(find_tile_path(cells, 3, 0, 1, solid, false).is_empty());
        assert!(find_tile_path(cells, 3, 0, 2, solid, false).is_empty());
        let size = [Length(16.0); 2];
        assert_eq!(
            tile_cell_index(cells, 3, size, Point2D::new(Length(16.0), Length(16.0))),
            4
        );
        assert_eq!(
            tile_cell_index(cells, 3, size, Point2D::new(Length(32.0), Length(16.0))),
            -1
        );
        assert_eq!(
            tile_cell_index(cells, 3, size, Point2D::new(Length(-0.01), Length(0.0))),
            -1
        );
        assert_eq!(
            tile_cell_index(cells, 3, size, Point2D::new(Length(f64::NAN), Length(0.0))),
            -1
        );
    }
}

use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

use super::{TileCells, TileGrid};
use crate::{Length, Point2D, VecModel};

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
        let costs = match costs {
            TileCells::Slice(slice) => Cow::Borrowed(slice),
            TileCells::Model(model) => Cow::Owned(model.snapshot()),
        };
        let mut minimum_cost = 1;
        if !costs.is_empty() {
            if costs.len() != cells.len() {
                return None;
            }
            minimum_cost = *costs.iter().min()?;
            if minimum_cost < 1 {
                return None;
            }
        }
        let blocking = blocking.as_set();
        let walkable = |coords| {
            grid.tile(coords)
                .is_some_and(|tile| !blocking.contains(&tile))
        };
        shortest_path(
            &grid,
            start,
            goal,
            diagonal,
            walkable,
            &costs,
            minimum_cost as u128,
        )
    };
    path().unwrap_or_default().into()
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
        let [x, y] = coords(current);
        let steps = if diagonal { &STEPS[..] } else { &STEPS[..4] };
        for &(dx, dy) in steps {
            let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else {
                continue;
            };
            let Some(next) = grid.index([nx, ny]) else {
                continue;
            };
            let is_diagonal = dx != 0 && dy != 0;
            let step = if is_diagonal {
                DIAGONAL_COST
            } else {
                SIDE_COST
            };
            let multiplier = costs.get(next).copied().unwrap_or(1) as u128;
            let next_cost = cost.checked_add(step * multiplier)?;
            if visited
                .get(&next)
                .is_some_and(|&(best, _)| best <= next_cost)
                || !walkable([nx, ny])
                || is_diagonal && (!walkable([nx, y]) || !walkable([x, ny]))
            {
                continue;
            }
            visited.insert(next, (next_cost, current));
            let h = estimate([nx, ny]);
            queue.push(Reverse((next_cost.checked_add(h)?, h, next)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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

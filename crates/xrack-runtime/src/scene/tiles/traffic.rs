use std::collections::HashSet;

use super::{TileCells, TileGrid, navigation::neighbors};
use crate::{VecModel, scene::traffic::TrafficLimits};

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
        let limits = TrafficLimits::new(horizon, budget)?;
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
        Some((limits, adjacent, starts, goals))
    };
    let Some((limits, adjacent, starts, goals)) = input() else {
        return vec![-2].into();
    };
    limits.plan(adjacent, false, &starts, goals, |_, _| None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_TRAFFIC_BUDGET;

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

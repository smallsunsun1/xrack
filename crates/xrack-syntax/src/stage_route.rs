use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
};

const MAX_CELLS: usize = 4096;
const STATE_BUDGET: usize = 65_536;

/// Authored grid geometry. Links contain a landing per cell (-1 for no portal).
/// Each switch is a pair of cell indices: the switch tile and the door it opens.
#[derive(serde::Deserialize)]
pub struct StageRoute {
    pub tiles: Vec<i64>,
    pub columns: i64,
    pub start: i64,
    pub goal: i64,
    pub links: Vec<i64>,
    pub doors: Vec<i64>,
    pub switches: Vec<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(i64)]
pub enum StageRouteResult {
    Invalid = -2,
    Limit = -1,
    Unreachable = 0,
    Reachable = 1,
}

struct Grid<'a> {
    tiles: &'a [i64],
    columns: usize,
    start: usize,
    goal: usize,
    links: Vec<Option<usize>>,
    door_at: Vec<Option<usize>>,
    door_cells: Vec<usize>,
    switches: Vec<Vec<usize>>,
}

struct Visit {
    cell: usize,
    opened: Rc<[u64]>,
    previous: Option<(usize, usize)>,
}

impl StageRoute {
    pub fn check(&self) -> StageRouteResult {
        let Some(grid) = Grid::new(self) else {
            return StageRouteResult::Invalid;
        };
        if grid.links.iter().any(Option::is_some) {
            grid.directed_plan(STATE_BUDGET)
                .map_or_else(|issue| issue, |_| StageRouteResult::Reachable)
        } else {
            grid.reversible_route(|_| {})
        }
    }

    /// Return the route, including its origin and objective. A portal leg
    /// includes its entrance, -1, and its landing cell.
    pub fn plan(&self) -> Result<Vec<i64>, StageRouteResult> {
        let grid = Grid::new(self).ok_or(StageRouteResult::Invalid)?;
        if grid.links.iter().any(Option::is_some) {
            grid.directed_plan(STATE_BUDGET)
        } else {
            grid.reversible_plan()
        }
    }
}

impl<'a> Grid<'a> {
    fn new(input: &'a StageRoute) -> Option<Self> {
        let count = input.tiles.len();
        let columns = usize::try_from(input.columns).ok()?;
        if columns == 0
            || count == 0
            || count > MAX_CELLS
            || count % columns != 0
            || input.tiles.iter().any(|tile| !matches!(tile, 0 | 1))
            || (!input.links.is_empty() && input.links.len() != count)
            || input.doors.len() > count
            || input.switches.len() > MAX_CELLS * 2
        {
            return None;
        }
        let floor = |cell: i64| {
            usize::try_from(cell)
                .ok()
                .filter(|&cell| input.tiles.get(cell) == Some(&0))
        };
        let start = floor(input.start)?;
        let goal = floor(input.goal)?;
        let mut door_at = vec![None; count];
        let mut door_cells = Vec::with_capacity(input.doors.len());
        for &cell in &input.doors {
            let cell = floor(cell)?;
            if cell == start || cell == goal || door_at[cell].replace(door_cells.len()).is_some() {
                return None;
            }
            door_cells.push(cell);
        }
        let mut links = vec![None; count];
        for (cell, &target) in input.links.iter().enumerate() {
            if target != -1 {
                let landing = floor(target)?;
                if cell == landing
                    || input.tiles[cell] != 0
                    || door_at[cell].is_some()
                    || door_at[landing].is_some()
                {
                    return None;
                }
                links[cell] = Some(landing);
            }
        }
        let mut switches = vec![Vec::new(); count];
        let pairs = input.switches.chunks_exact(2);
        if !pairs.remainder().is_empty() {
            return None;
        }
        for pair in pairs {
            let cell = floor(pair[0])?;
            let door = door_at[floor(pair[1])?]?;
            if door_at[cell].is_some() {
                return None;
            }
            switches[cell].push(door);
        }
        for doors in &mut switches {
            doors.sort_unstable();
            doors.dedup();
        }
        Some(Self {
            tiles: &input.tiles,
            columns,
            start,
            goal,
            links,
            door_at,
            door_cells,
            switches,
        })
    }

    fn neighbors(&self, cell: usize) -> impl Iterator<Item = usize> + '_ {
        let column = cell % self.columns;
        [
            cell.checked_sub(self.columns),
            Some(cell + self.columns),
            (column > 0).then(|| cell - 1),
            (column + 1 < self.columns).then_some(cell + 1),
        ]
        .into_iter()
        .flatten()
        .filter(|&neighbor| self.tiles.get(neighbor) == Some(&0))
    }

    // Every walk can be reversed when there are no portals. Each visited
    // switch can therefore open its door for the entire reachable component.
    fn reversible_route(&self, mut opened_at: impl FnMut(usize)) -> StageRouteResult {
        let mut open = vec![false; self.door_cells.len()];
        let mut visited = vec![false; self.tiles.len()];
        visited[self.start] = true;
        let mut frontier = VecDeque::from([self.start]);
        while let Some(cell) = frontier.pop_front() {
            if cell == self.goal {
                return StageRouteResult::Reachable;
            }
            for &door in &self.switches[cell] {
                if !open[door] {
                    open[door] = true;
                    opened_at(cell);
                    let gate = self.door_cells[door];
                    if !visited[gate] && self.neighbors(gate).any(|neighbor| visited[neighbor]) {
                        visited[gate] = true;
                        frontier.push_back(gate);
                    }
                }
            }
            for neighbor in self.neighbors(cell) {
                if !visited[neighbor] && self.door_at[neighbor].is_none_or(|door| open[door]) {
                    visited[neighbor] = true;
                    frontier.push_back(neighbor);
                }
            }
        }
        StageRouteResult::Unreachable
    }

    fn walk(&self, start: usize, goal: usize, open: &[bool]) -> Option<Vec<usize>> {
        let mut previous = vec![None; self.tiles.len()];
        previous[start] = Some(start);
        let mut frontier = VecDeque::from([start]);
        while let Some(cell) = frontier.pop_front() {
            if cell == goal {
                let mut route = vec![cell];
                let mut cursor = cell;
                while cursor != start {
                    cursor = previous[cursor]?;
                    route.push(cursor);
                }
                route.reverse();
                return Some(route);
            }
            for neighbor in self.neighbors(cell) {
                if previous[neighbor].is_none()
                    && self.door_at[neighbor].is_none_or(|door| open[door])
                {
                    previous[neighbor] = Some(cell);
                    frontier.push_back(neighbor);
                }
            }
        }
        None
    }

    fn reversible_plan(&self) -> Result<Vec<i64>, StageRouteResult> {
        let mut switches = Vec::new();
        let result = self.reversible_route(|cell| switches.push(cell));
        if result != StageRouteResult::Reachable {
            return Err(result);
        }
        switches.dedup();
        switches.push(self.goal);
        let mut route = vec![self.start as i64];
        let mut current = self.start;
        let mut open = vec![false; self.door_cells.len()];
        for &door in &self.switches[current] {
            open[door] = true;
        }
        for next in switches {
            if let Some(walk) = self.walk(current, self.goal, &open) {
                route.extend(walk.into_iter().skip(1).map(|cell| cell as i64));
                return Ok(route);
            }
            let walk = self
                .walk(current, next, &open)
                .ok_or(StageRouteResult::Unreachable)?;
            for cell in walk.into_iter().skip(1) {
                route.push(cell as i64);
                for &door in &self.switches[cell] {
                    open[door] = true;
                }
            }
            current = next;
        }
        Ok(route)
    }

    fn activate(&self, cell: usize, opened: &mut Rc<[u64]>) {
        for &door in &self.switches[cell] {
            let word = door / 64;
            let bit = 1u64 << (door % 64);
            if opened[word] & bit == 0 {
                Rc::make_mut(opened)[word] |= bit;
            }
        }
    }

    fn directed_plan(&self, budget: usize) -> Result<Vec<i64>, StageRouteResult> {
        let mut opened = Rc::from(vec![0; self.door_cells.len().div_ceil(64)]);
        self.activate(self.start, &mut opened);
        let mut seen = HashMap::from([((self.start, opened.clone()), 0)]);
        let mut visits = vec![Visit {
            cell: self.start,
            opened,
            previous: None,
        }];
        let mut index = 0;
        while let Some(Visit { cell, opened, .. }) = visits.get(index) {
            let cell = *cell;
            let opened = opened.clone();
            if cell == self.goal {
                let mut route = vec![cell as i64];
                let mut cursor = index;
                while let Some((earlier, entered)) = visits[cursor].previous {
                    if self.links[entered].is_some() {
                        route.push(-1);
                        route.push(entered as i64);
                    }
                    route.push(visits[earlier].cell as i64);
                    cursor = earlier;
                }
                route.reverse();
                return Ok(route);
            }
            for entered in self.neighbors(cell) {
                if self.door_at[entered]
                    .is_some_and(|door| opened[door / 64] & (1u64 << (door % 64)) == 0)
                {
                    continue;
                }
                let mut after = opened.clone();
                self.activate(entered, &mut after);
                let destination = if let Some(landing) = self.links[entered] {
                    self.activate(landing, &mut after);
                    landing
                } else {
                    entered
                };
                // Landing on a portal is stable until the actor leaves it.
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    seen.entry((destination, after.clone()))
                {
                    if visits.len() >= budget {
                        return Err(StageRouteResult::Limit);
                    }
                    entry.insert(visits.len());
                    visits.push(Visit {
                        cell: destination,
                        opened: after,
                        previous: Some((index, entered)),
                    });
                }
            }
            index += 1;
        }
        Err(StageRouteResult::Unreachable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversible_route_opens_only_switches_the_player_can_reach() {
        let mut route = StageRoute {
            tiles: vec![0; 5],
            columns: 5,
            start: 0,
            goal: 4,
            links: vec![],
            doors: vec![2, 3],
            switches: vec![4, 2, 4, 3],
        };
        assert_eq!(route.check(), StageRouteResult::Unreachable);
        route.switches = vec![1, 2, 2, 3];
        assert_eq!(
            route.check(),
            StageRouteResult::Invalid,
            "switches need floor tiles of their own"
        );
        route.switches = vec![1, 2, 1, 3];
        assert_eq!(route.check(), StageRouteResult::Reachable);
        assert_eq!(route.plan(), Ok(vec![0, 1, 2, 3, 4]));
    }

    #[test]
    fn crossing_a_one_way_portal_does_not_merge_incompatible_door_states() {
        let mut route = StageRoute {
            tiles: vec![0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0],
            columns: 11,
            start: 1,
            goal: 10,
            links: vec![4, -1, 7, -1, -1, -1, -1, -1, -1, -1, -1],
            doors: vec![9],
            switches: vec![4, 9],
        };
        assert_eq!(route.check(), StageRouteResult::Unreachable);
        assert_eq!(
            Grid::new(&route).unwrap().directed_plan(1),
            Err(StageRouteResult::Limit)
        );
        route.links[5] = 1;
        assert_eq!(route.check(), StageRouteResult::Reachable);
        assert_eq!(
            route.plan(),
            Ok(vec![1, 0, -1, 4, 5, -1, 1, 2, -1, 7, 8, 9, 10])
        );
        route.links[5] = -1;
        route.switches = vec![2, 9];
        assert_eq!(
            route.check(),
            StageRouteResult::Reachable,
            "entering a portal also samples its own switch"
        );
    }
}

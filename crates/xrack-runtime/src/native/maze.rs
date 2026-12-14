//! Seed-compatible, bounded maze generation. Direction order and random draws
//! are part of the saved seed contract.
use super::game::GameRandom;
use crate::{
    TileCells, find_tile_path,
    world::{MazeIssue, MazeOptions, MazeResult, TileLevel},
};

struct Grid {
    width: usize,
    height: usize,
    columns: usize,
}
impl Grid {
    fn cell(&self, room: usize) -> usize {
        (2 * (room / self.width) + 1) * self.columns + 2 * (room % self.width) + 1
    }
    fn neighbors(&self, room: usize) -> [Option<usize>; 4] {
        let x = room % self.width;
        let y = room / self.width;
        [
            (x + 1 < self.width).then_some(room + 1),
            (y + 1 < self.height).then_some(room + self.width),
            (x > 0).then(|| room - 1),
            (y > 0).then(|| room - self.width),
        ]
    }
    fn wall(&self, room: usize, other: usize) -> usize {
        (self.cell(room) + self.cell(other)) / 2
    }
}

fn invalid(issue: MazeIssue) -> MazeResult {
    MazeResult {
        issue,
        level: TileLevel {
            entrance: -1,
            exit: -1,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn generate(options: MazeOptions) -> MazeResult {
    let (width, height) = (options.rooms_wide, options.rooms_high);
    if !(2..=24).contains(&width) || !(2..=24).contains(&height) {
        return invalid(MazeIssue::Dimensions);
    }
    if !(0..=(width - 1) * (height - 1)).contains(&options.shortcuts) {
        return invalid(MazeIssue::Shortcuts);
    }
    let (width, height) = (width as usize, height as usize);
    let rooms = width * height;
    let grid = Grid {
        width,
        height,
        columns: 2 * width + 1,
    };
    let mut rng = GameRandom::new(options.seed, 31);
    let mut cells = vec![1; grid.columns * (2 * height + 1)];
    let mut stack = Vec::with_capacity(rooms);
    cells[grid.cell(0)] = 0;
    stack.push(0);
    while let Some(&room) = stack.last() {
        let mut choices = [0; 4];
        let mut n = 0;
        for next in grid.neighbors(room).into_iter().flatten() {
            if cells[grid.cell(next)] == 1 {
                choices[n] = next;
                n += 1;
            }
        }
        if let Some(index) = rng.index(n as i64) {
            let next = choices[index as usize];
            cells[grid.wall(room, next)] = 0;
            cells[grid.cell(next)] = 0;
            stack.push(next);
        } else {
            stack.pop();
        }
    }

    if options.shortcuts > 0 {
        let mut walls = Vec::new();
        for room in 0..rooms {
            for next in grid.neighbors(room).into_iter().take(2).flatten() {
                let wall = grid.wall(room, next);
                if cells[wall] == 1 {
                    walls.push(wall);
                }
            }
        }
        for _ in 0..options.shortcuts {
            let Some(index) = rng.index(walls.len() as i64) else {
                return invalid(MazeIssue::Shortcuts);
            };
            cells[walls.swap_remove(index as usize)] = 0;
        }
    }

    // Stable BFS ordering resolves ties for the farthest room and dead ends.
    let mut queue = Vec::with_capacity(rooms);
    let mut seen = vec![false; rooms];
    let mut dead_ends = Vec::new();
    queue.push(0);
    seen[0] = true;
    let mut cursor = 0;
    let mut farthest = 0;
    while let Some(&room) = queue.get(cursor) {
        cursor += 1;
        farthest = room;
        let mut exits = 0;
        for next in grid.neighbors(room).into_iter().flatten() {
            if cells[grid.wall(room, next)] == 0 {
                exits += 1;
                if !seen[next] {
                    seen[next] = true;
                    queue.push(next);
                }
            }
        }
        if exits == 1 {
            dead_ends.push(grid.cell(room) as i64);
        }
    }
    let level = TileLevel {
        cells,
        columns: grid.columns as i64,
        entrance: grid.cell(0) as i64,
        exit: grid.cell(farthest) as i64,
    };
    let route = find_tile_path(
        TileCells::Slice(&level.cells),
        level.columns,
        level.entrance,
        level.exit,
        TileCells::Slice(&[1]),
        false,
    )
    .into_snapshot();
    MazeResult {
        issue: MazeIssue::Valid,
        level,
        route,
        dead_ends,
    }
}

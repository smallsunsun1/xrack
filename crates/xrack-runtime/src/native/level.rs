//! TileLevel text format. Never allocate from unchecked dimensions.
use crate::{TileCells::Slice, character_count, find_tile_path, world::*};
use TileLevelIssue as Issue;

fn reachable(level: &TileLevel) -> bool {
    !find_tile_path(
        Slice(&level.cells),
        level.columns,
        level.entrance,
        level.exit,
        Slice(&[1]),
        false,
    )
    .is_empty()
}
fn parse(text: &str, capacity: usize, required: bool) -> Result<TileLevel, Issue> {
    if character_count(text) > (capacity * 8 + 64) as i64 {
        return Err(Issue::TooLarge);
    }
    let grid = text.replace("\r\n", "\n");
    let grid = grid.trim();
    if grid.is_empty() {
        return Err(Issue::Empty);
    }
    let mut level = TileLevel {
        entrance: -1,
        exit: -1,
        ..Default::default()
    };
    for line in grid.split('\n') {
        let before = level.cells.len();
        for token in line.split([' ', '\t']).filter(|t| !t.is_empty()) {
            let i = level.cells.len();
            if i >= capacity {
                return Err(Issue::TooLarge);
            }
            match token {
                "S" if level.entrance >= 0 => return Err(Issue::Entrance),
                "G" if level.exit >= 0 => return Err(Issue::Exit),
                "S" => level.entrance = i as i64,
                "G" => level.exit = i as i64,
                "." | "#" => {}
                _ => return Err(Issue::UnknownTile),
            }
            level.cells.push(i64::from(token == "#"));
        }
        let width = (level.cells.len() - before) as i64;
        if width == 0 || level.columns != 0 && level.columns != width {
            return Err(Issue::Shape);
        }
        level.columns = width;
    }
    if level.entrance < 0 {
        return Err(Issue::Entrance);
    }
    if level.exit < 0 {
        return Err(Issue::Exit);
    }
    if required && !reachable(&level) {
        return Err(Issue::Unreachable);
    }
    Ok(level)
}
pub fn decode(text: String, capacity: i64, required: bool) -> TileLevelDocument {
    match parse(&text, capacity.clamp(1, 16384) as usize, required) {
        Ok(level) => TileLevelDocument {
            level,
            issue: Issue::Valid,
        },
        Err(issue) => TileLevelDocument {
            issue,
            ..Default::default()
        },
    }
}
pub fn encode(level: TileLevel, capacity: i64, required: bool) -> String {
    let Ok(columns) = usize::try_from(level.columns) else {
        return String::new();
    };
    let open = |index| usize::try_from(index).ok().and_then(|i| level.cells.get(i)) == Some(&0);
    if level.cells.is_empty()
        || level.cells.len() > capacity.clamp(1, 16384) as usize
        || columns == 0
        || !level.cells.len().is_multiple_of(columns)
        || level.entrance == level.exit
        || !open(level.entrance)
        || !open(level.exit)
        || required && !reachable(&level)
    {
        return String::new();
    }
    let mut result = String::with_capacity(2 * level.cells.len());
    for (i, cell) in level.cells.iter().enumerate() {
        if i != 0 {
            result.push(if i.is_multiple_of(columns) { '\n' } else { ' ' });
        }
        result.push(match *cell {
            0 if i as i64 == level.entrance => 'S',
            0 if i as i64 == level.exit => 'G',
            0 => '.',
            1 => '#',
            _ => return String::new(),
        });
    }
    result
}

//! Per-component visibility memory and transactional building occupancy.
use crate::{TileCells, VecModel, find_tile_path, parse_int, tile_visible_cells, world::*};

mod shadow;
pub use shadow::light_rows;

#[derive(Default)]
pub struct Exploration {
    map: VisionMap,
    states: VecModel<i64>,
    marks: Vec<bool>,
    previous: Vec<usize>,
    seen: i64,
}
impl VisionMap {
    fn valid(&self) -> bool {
        !self.key.is_empty()
            && (1..=65536).contains(&self.size)
            && (1..=4096).contains(&self.columns)
            && (self.size + self.columns - 1) / self.columns <= 4096
            && (self.size + self.columns - 1) / self.columns * self.columns <= 65536
    }
}
impl Exploration {
    fn install(&mut self, map: VisionMap, values: Vec<i64>, seen: i64) {
        self.map = map;
        self.marks = vec![false; values.len()];
        self.previous.clear();
        self.states = values.into();
        self.seen = seen;
    }
    pub fn state(&self, cell: i64) -> i64 {
        self.states.row_at(cell).unwrap_or_default()
    }
    pub fn explored(&self) -> i64 {
        self.seen
    }
}
pub fn reset_vision(e: &mut Exploration, map: VisionMap) -> bool {
    if !map.valid() {
        return false;
    }
    let values = vec![0; map.size as usize];
    e.install(map, values, 0);
    true
}
pub fn observe(e: &mut Exploration, tiles: VecModel<i64>, input: VisionInput) -> i64 {
    if input.sources.len() > 16 || !input.map.valid() || input.map.size != tiles.len() as i64 {
        return -1;
    }
    if e.map != input.map {
        reset_vision(e, input.map);
    }
    let mut visible = Vec::new();
    for source in input.sources {
        let cells = tile_visible_cells(
            TileCells::Model(&tiles),
            e.map.columns,
            [input.width, input.height],
            source.position,
            source.radius,
            TileCells::Slice(&input.blocking),
        );
        for cell in cells.into_snapshot() {
            let i = cell as usize;
            if e.marks[i] {
                continue;
            }
            e.marks[i] = true;
            visible.push(i);
            let before = e.state(cell);
            if before == 0 {
                e.seen += 1;
            }
            if before != 2 {
                e.states.set_row(i, 2);
            }
        }
    }
    for &i in &e.previous {
        if !e.marks[i] {
            e.states.set_row(i, 1);
        }
    }
    for &i in &visible {
        e.marks[i] = false;
    }
    e.previous = visible;
    e.seen
}
pub fn states(e: &mut Exploration) -> VecModel<i64> {
    e.states.clone()
}
pub fn save(e: &mut Exploration, map: VisionMap) -> Vec<String> {
    if !map.valid() {
        return vec![];
    }
    let mut out = vec![
        "tile-exploration-1".to_owned(),
        map.key.clone(),
        map.columns.to_string(),
        map.size.to_string(),
    ];
    if e.map == map {
        for (i, level) in e.states.snapshot_field().into_iter().enumerate() {
            if level != 0 {
                out.push(i.to_string())
            }
        }
    }
    out
}
pub fn load(e: &mut Exploration, map: VisionMap, tokens: Vec<String>, commit: bool) -> i64 {
    let [version, key, cols, count, rows @ ..] = tokens.as_slice() else {
        return -1;
    };
    if !map.valid()
        || version != "tile-exploration-1"
        || *key != map.key
        || parse_int(cols) != Some(map.columns)
        || parse_int(count) != Some(map.size)
        || rows.len() > map.size as usize
    {
        return -1;
    }
    let mut prev = -1;
    let mut cells = if commit {
        vec![0; map.size as usize]
    } else {
        vec![]
    };
    for row in rows {
        let Some(i) = parse_int(row).filter(|&i| i > prev && i < map.size) else {
            return -1;
        };
        prev = i;
        if commit {
            cells[i as usize] = 1;
        }
    }
    let seen = rows.len() as i64;
    if commit {
        e.install(map, cells, seen);
    }
    seen
}

#[derive(Default)]
pub struct BuildGrid {
    columns: i64,
    map: Vec<i64>,
    view: VecModel<i64>,
    protected: Vec<GridRoute>,
    placed: Vec<GridBuilding>,
}
impl BuildGrid {
    pub fn buildings(&self) -> &[GridBuilding] {
        &self.placed
    }
    pub fn tiles(&self) -> &[i64] {
        &self.map
    }
    fn open(&self, r: &GridRoute) -> bool {
        !find_tile_path(
            TileCells::Slice(&self.map),
            self.columns,
            r.start,
            r.goal,
            TileCells::Slice(&[1]),
            false,
        )
        .is_empty()
    }
    fn footprint(&self, b: &GridBuilding) -> Option<Vec<usize>> {
        let n = self.map.len() as i64;
        let w = self.columns;
        if w <= 0
            || b.id.is_empty()
            || !(0..n).contains(&b.cell)
            || !(1..=w - b.cell % w).contains(&b.width)
            || !(1..=n / w - b.cell / w).contains(&b.height)
        {
            return None;
        }
        Some(
            (0..b.height)
                .flat_map(|dy| (0..b.width).map(move |dx| (b.cell + dy * w + dx) as usize))
                .collect(),
        )
    }
}
pub fn reset_build(
    g: &mut BuildGrid,
    tiles: VecModel<i64>,
    columns: i64,
    protected: RouteList,
) -> bool {
    let n = tiles.len() as i64;
    if n == 0 || columns <= 0 || n % columns != 0 {
        return false;
    }
    let mut map = tiles.snapshot_field();
    for tile in &mut map {
        *tile = i64::from(*tile != 0);
    }
    let mut next = BuildGrid {
        map,
        columns,
        protected: protected.routes,
        ..Default::default()
    };
    if !next.protected.iter().all(|r| next.open(r)) {
        return false;
    }
    next.view = next.map.clone().into();
    *g = next;
    true
}
pub fn place(g: &mut BuildGrid, building: GridBuilding, live: RouteList) -> GridBuildResult {
    use GridBuildResult::*;
    let Some(indices) = g.footprint(&building) else {
        return Invalid;
    };
    if g.placed.iter().any(|b| b.id == building.id) {
        return Duplicate;
    }
    if indices.iter().any(|&i| g.map[i] != 0) {
        return Occupied;
    }
    // Nothing is visible to observers until every route succeeds.
    for &i in &indices {
        g.map[i] = 1;
    }
    if !g.protected.iter().chain(&live.routes).all(|r| g.open(r)) {
        for i in indices {
            g.map[i] = 0;
        }
        return Unreachable;
    }
    g.placed.push(building);
    for i in indices {
        g.view.set_row(i, 1);
    }
    Placed
}
pub fn remove(g: &mut BuildGrid, id: String) -> i64 {
    let Some(row) = g.placed.iter().position(|b| b.id == id) else {
        return -1;
    };
    let Some(indices) = g.footprint(&g.placed[row]) else {
        return -1;
    };
    g.placed.remove(row);
    for i in indices {
        g.map[i] = 0;
        g.view.set_row(i, 0);
    }
    row as i64
}
pub fn cells(g: &mut BuildGrid) -> VecModel<i64> {
    g.view.clone()
}

//! Sparse world coordinates, point picking and transactional chunk IO.
//! Negative cells use Euclidean division, including on the left/top seams.
use super::*;
use std::collections::{BTreeSet, HashMap};

pub type Cell = [i32; 2];
const BOUND: i32 = 4_194_303;
pub const CHUNK: i32 = 32;
pub const CHUNK_CELLS: usize = (CHUNK * CHUNK) as usize;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Region {
    pub layer: i32,
    pub chunk: Cell,
}
impl Region {
    pub fn locate(layer: i32, [x, y]: Cell) -> (Self, usize) {
        (
            Self {
                layer,
                chunk: [x.div_euclid(CHUNK), y.div_euclid(CHUNK)],
            },
            (x.rem_euclid(CHUNK) + y.rem_euclid(CHUNK) * CHUNK) as usize,
        )
    }
    pub fn cell(self, index: usize) -> Cell {
        [
            self.chunk[0]
                .saturating_mul(CHUNK)
                .saturating_add(index as i32 % CHUNK),
            self.chunk[1]
                .saturating_mul(CHUNK)
                .saturating_add(index as i32 / CHUNK),
        ]
    }
    pub(super) fn valid(self) -> bool {
        self.chunk
            .iter()
            .all(|v| v.unsigned_abs() <= BOUND as u32 / CHUNK as u32 + 1)
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum GridKind {
    #[default]
    Orthogonal,
    Isometric,
    HexPointy,
    HexFlat,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Layout {
    pub kind: GridKind,
    /// Length in pixels of the parallel sides. The default is half a tile.
    pub hex_side: Option<f32>,
    pub origin: Point,
    pub size: Point,
}
impl Layout {
    pub fn hex(self) -> bool {
        matches!(self.kind, GridKind::HexPointy | GridKind::HexFlat)
    }
    fn side(self) -> f32 {
        let span = self.size[usize::from(self.kind == GridKind::HexPointy)];
        self.hex_side.unwrap_or(span * 0.5) / span
    }
    pub fn validate(self) -> Result<()> {
        require(
            valid(self.origin)
                && self.size.iter().all(|v| (0.001..=1e6).contains(v))
                && (self.hex_side.is_none() || self.hex() && (0.000001..1.).contains(&self.side())),
            "Invalid tile dimensions",
        )
    }
    /// Axial q,r for hexes. Use integer coordinates in a quarter-cell lattice
    /// for seams so a shared world edge always has exactly two representations.
    fn lattice(self, cell: Cell) -> Cell {
        let [q, r] = cell.map(|v| v.clamp(-BOUND - 4, BOUND + 4));
        match self.kind {
            GridKind::Orthogonal => [4 * q, 4 * r],
            GridKind::Isometric => [2 * (q - r), 2 * (q + r)],
            GridKind::HexPointy => [4 * q + 2 * r, 3 * r],
            GridKind::HexFlat => [3 * q, 4 * r + 2 * q],
        }
    }
    fn offsets(self) -> &'static [Cell] {
        match self.kind {
            GridKind::Orthogonal => &[[-2, -2], [2, -2], [2, 2], [-2, 2]],
            GridKind::Isometric => &[[0, -2], [2, 0], [0, 2], [-2, 0]],
            GridKind::HexPointy => &[[0, -2], [2, -1], [2, 1], [0, 2], [-2, 1], [-2, -1]],
            GridKind::HexFlat => &[[-1, -2], [1, -2], [2, 0], [1, 2], [-1, 2], [-2, 0]],
        }
    }
    fn project(self, k: Cell) -> Point {
        let hex_axis = usize::from(self.kind == GridKind::HexPointy);
        std::array::from_fn(|i| {
            let u = if self.hex() && i == hex_axis {
                // A vertex is one third-step away from the nearest row. Keep
                // integer seam keys even for non-regular hex side lengths.
                let row = (k[i] + 1).div_euclid(3);
                let side = self.side();
                (row as f32 * (1. + side) + (k[i] - 3 * row) as f32 * side) * 0.5
            } else {
                k[i] as f32 * 0.25
            };
            self.origin[i] + u * self.size[i]
        })
    }
    pub fn center(self, c: Cell) -> Point {
        self.project(self.lattice(c))
    }
    pub fn polygon(self, c: Cell) -> Contour {
        let [x, y] = self.lattice(c);
        Contour {
            vertices: self
                .offsets()
                .iter()
                .map(|[a, b]| self.project([x + a, y + b]))
                .collect(),
        }
    }
    /// Connect sparse pointer samples through actual neighbors. Every
    /// chosen cell reduces the grid distance, including on axial hex maps.
    pub fn stroke(self, from: Cell, to: Cell) -> Result<Vec<Cell>> {
        self.validate()?;
        require(
            valid_cell(from) && valid_cell(to),
            "Invalid stroke coordinates",
        )?;
        let steps = |p: Cell| {
            let x = to[0] - p[0];
            let y = to[1] - p[1];
            if self.hex() {
                x.abs().max(y.abs()).max((x + y).abs())
            } else {
                x.abs() + y.abs()
            }
        };
        let n = steps(from);
        require(n <= 65536, "Use shorter paint strokes")?;
        let dx = i64::from(to[0] - from[0]);
        let dy = i64::from(to[1] - from[1]);
        let mut cursor = from;
        let mut out = vec![cursor];
        for remaining in (0..n).rev() {
            cursor = self
                .neighbors(cursor)
                .into_iter()
                .filter(|&p| valid_cell(p) && steps(p) == remaining)
                .min_by_key(|p| {
                    (dx * i64::from(p[1] - from[1]) - dy * i64::from(p[0] - from[0])).abs()
                })
                .ok_or("No reachable neighbor on stroke")?;
            out.push(cursor);
        }
        Ok(out)
    }
    pub fn neighbors(self, cell: Cell) -> Vec<Cell> {
        let [x, y] = cell.map(|v| v.clamp(-BOUND, BOUND));
        let mut list = vec![[x + 1, y], [x, y + 1], [x - 1, y], [x, y - 1]];
        if matches!(self.kind, GridKind::HexFlat | GridKind::HexPointy) {
            list.extend([[x + 1, y - 1], [x - 1, y + 1]]);
        }
        list
    }
    fn coordinates(self, p: Point) -> Point {
        let x = (p[0] - self.origin[0]) / self.size[0];
        let y = (p[1] - self.origin[1]) / self.size[1];
        match self.kind {
            GridKind::Orthogonal => [x, y],
            GridKind::Isometric => [x + y, y - x],
            GridKind::HexPointy => [x - y / (1. + self.side()), 2. * y / (1. + self.side())],
            GridKind::HexFlat => [2. * x / (1. + self.side()), y - x / (1. + self.side())],
        }
    }
    pub fn pick(self, p: Point) -> Option<Cell> {
        self.validate().ok()?;
        if !valid(p) {
            return None;
        }
        let [q, r] = self.coordinates(p);
        let mut cell = [q.round() as i32, r.round() as i32];
        if matches!(self.kind, GridKind::HexFlat | GridKind::HexPointy) {
            let s = -q - r;
            let cs = s.round();
            let [x, y] = cell.map(|n| n as f32);
            let dx = (x - q).abs();
            let dy = (y - r).abs();
            let ds = (cs - s).abs();
            if dx > dy && dx > ds {
                cell[0] = (-cs - y) as i32
            } else if dy > ds {
                cell[1] = (-cs - x) as i32
            }
        }
        if self.hex()
            && self.hex_side.is_some()
            && valid_cell(cell)
            && !self.polygon(cell).contains(p)
            && let Some(other) = self
                .neighbors(cell)
                .into_iter()
                .find(|&c| valid_cell(c) && self.polygon(c).contains(p))
        {
            return Some(other);
        }
        valid_cell(cell).then_some(cell)
    }
    pub fn window(self, bounds: [Point; 2]) -> Result<[Cell; 2]> {
        self.validate()?;
        let [[l, t], [r, b]] = bounds;
        require(
            bounds.iter().copied().all(valid) && l < r && t < b,
            "Invalid view rectangle",
        )?;
        let (mut lo, mut hi) = ([BOUND; 2], [-BOUND; 2]);
        for p in [[l, t], [l, b], [r, t], [r, b]] {
            let c = self.coordinates(p);
            for k in 0..2 {
                lo[k] = lo[k].min((c[k].floor() as i32).saturating_sub(2).max(-BOUND));
                hi[k] = hi[k].max((c[k].ceil() as i32).saturating_add(2).min(BOUND));
            }
        }
        Ok([lo, hi])
    }
}
fn valid_cell(cell: Cell) -> bool {
    cell.iter().all(|v| v.unsigned_abs() <= BOUND as u32)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TileInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<Platform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<AutoTile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Point>,
    pub frame: String,
    pub extent: Option<Point>,
    pub offset: Point,
    pub solid: bool,
    pub occludes: bool,
    pub hit_points: u16,
    pub sound: Option<String>,
    pub material: Option<String>,
    pub action: Option<String>,
    /// Custom collider points use fractions of the full tile relative to its centre.
    pub outlines: Vec<Contour>,
    pub properties: BTreeMap<String, serde_json::Value>,
    /// Frame key and duration in milliseconds.
    pub animation: Vec<(String, u32)>,
}
impl TileInfo {
    pub fn sample(&self, ms: u64) -> &str {
        let total: u64 = self.animation.iter().map(|(_, n)| u64::from(*n)).sum();
        if total > 0 {
            let mut time = ms % total;
            for (key, millis) in &self.animation {
                if time < u64::from(*millis) {
                    return key;
                }
                time -= u64::from(*millis);
            }
        }
        &self.frame
    }
    pub fn new(frame: impl Into<String>) -> Self {
        Self {
            frame: frame.into(),
            platform: None,
            alignment: None,
            terrain: None,
            extent: None,
            offset: [0.; 2],
            solid: false,
            occludes: false,
            hit_points: 0,
            sound: None,
            material: None,
            action: None,
            outlines: vec![],
            properties: BTreeMap::new(),
            animation: vec![],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub id: u32,
    pub transform: u8,
    pub damage: u16,
}
impl Tile {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            transform: 0,
            damage: 0,
        }
    }
    /// Bit 0/1 reflect, bit 2 swaps axes, upper bits count hex turns.
    pub fn offset(self, p: Point, size: Point) -> Point {
        let s = if self.transform >> 3 != 0 {
            size
        } else {
            [1.; 2]
        };
        let q = self.map([p[0] * s[0], p[1] * s[1]]);
        [q[0] * size[0] / s[0], q[1] * size[1] / s[1]]
    }
    pub fn map(self, p: Point) -> Point {
        let turn = self.transform >> 3;
        let p = if turn > 0 {
            Transform::trs(
                [0.; 2],
                f32::from(turn) * std::f32::consts::FRAC_PI_3,
                [1.; 2],
            )
            .map(p)
        } else {
            p
        };
        let [mut x, mut y] = p;
        if self.transform & 4 != 0 {
            std::mem::swap(&mut x, &mut y)
        }
        if self.transform & 1 != 0 {
            x = -x
        }
        if self.transform & 2 != 0 {
            y = -y
        }
        [x, y]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub layer: i32,
    pub at: Cell,
    pub value: Option<Tile>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub previous: Vec<Edit>,
    pub applied: Vec<Edit>,
    pub chunks: BTreeSet<Region>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brush {
    pub stamps: Vec<(Cell, Option<Tile>)>,
}
impl Brush {
    /// Capture an inclusive grid region. The cell under pointer-down is
    /// the pivot even when the user drags toward negative coordinates.
    pub fn capture(
        map: &WorldMap,
        layer: i32,
        pivot: Cell,
        corner: Cell,
        include_empty: bool,
    ) -> Result<Self> {
        require(
            valid_cell(pivot) && valid_cell(corner),
            "Invalid brush corners",
        )?;
        let [x, y] = std::array::from_fn(|i| pivot[i].min(corner[i])..=pivot[i].max(corner[i]));
        let area = (u64::from(pivot[0].abs_diff(corner[0])) + 1)
            * (u64::from(pivot[1].abs_diff(corner[1])) + 1);
        require(area <= 65536, "Brush area exceeds 65536 cells")?;
        let mut stamps = Vec::new();
        for v in y {
            for u in x.clone() {
                let tile = map.get(layer, [u, v]);
                if tile.is_some() || include_empty {
                    stamps.push(([u - pivot[0], v - pivot[1]], tile));
                }
            }
        }
        require(!stamps.is_empty(), "Select at least one occupied tile")?;
        Ok(Self { stamps })
    }
    pub fn validate(&self, map: &WorldMap) -> Result<()> {
        require(
            !self.stamps.is_empty() && self.stamps.len() <= 65536,
            "Invalid brush size",
        )?;
        let mut cells = BTreeSet::new();
        for &(at, tile) in &self.stamps {
            require(
                valid_cell(at) && cells.insert(at),
                "Repeated or invalid brush coordinate",
            )?;
            if let Some(value) = tile {
                map.validate_tile(value)?;
            }
        }
        Ok(())
    }
    pub fn stamp(
        &self,
        layout: Layout,
        layer: i32,
        cell: Cell,
        turns: i32,
        mirror: bool,
    ) -> Result<Vec<Edit>> {
        layout.validate()?;
        require(
            self.stamps.len() <= 65536 && valid_cell(cell),
            "Invalid brush",
        )?;
        let hex = layout.hex();
        let turns = turns.rem_euclid(if hex { 6 } else { 4 });
        self.stamps
            .iter()
            .map(|&(at, value)| {
                require(valid_cell(at), "Invalid brush coordinate")?;
                let [mut x, mut y] = at;
                if mirror {
                    (x, y) = match layout.kind {
                        GridKind::HexFlat => (-x, y + x),
                        GridKind::HexPointy => (-x - y, y),
                        GridKind::Isometric => (y, x),
                        GridKind::Orthogonal => (-x, y),
                    };
                }
                for _ in 0..turns {
                    (x, y) = (-y, if hex { x + y } else { x });
                }
                let at = [cell[0] + x, cell[1] + y];
                require(valid_cell(at), "Brush extends past world bounds")?;
                let value = value
                    .map(|mut tile| {
                        let mut sample = tile.map([1., 2.]);
                        if mirror {
                            sample[0] *= -1.;
                        }
                        let angle = if hex {
                            std::f32::consts::FRAC_PI_3
                        } else {
                            std::f32::consts::FRAC_PI_2
                        };
                        sample = Transform::trs([0.; 2], turns as f32 * angle, [1.; 2]).map(sample);
                        tile.transform = (0u8..if hex { 48 } else { 8 })
                            .find(|&transform| {
                                (!hex || transform & 4 == 0)
                                    && len(sub(Tile { transform, ..tile }.map([1., 2.]), sample))
                                        < 1e-4
                            })
                            .ok_or("Unsupported brush transform")?;
                        Ok::<_, String>(tile)
                    })
                    .transpose()?;
                Ok(Edit { layer, at, value })
            })
            .collect()
    }
}
#[derive(Clone, Debug)]
struct Chunk {
    cells: Box<[Option<Tile>; CHUNK_CELLS]>,
    dirty: bool,
}
impl Default for Chunk {
    fn default() -> Self {
        Self {
            cells: Box::new([None; CHUNK_CELLS]),
            dirty: false,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    region: Region,
    tiles: Vec<(usize, Tile)>,
}
#[derive(Clone, Debug)]
pub struct WorldMap {
    pub layout: Layout,
    pub palette: BTreeMap<u32, TileInfo>,
    chunks: BTreeMap<Region, Chunk>,
}
#[derive(Clone, Debug)]
pub struct Shatter {
    pub tile: Tile,
    pub layer: i32,
    pub cell: Cell,
    pub position: Point,
    pub shapes: Vec<Contour>,
    pub sound: Option<String>,
    pub action: Option<String>,
}
pub trait ChunkStore {
    fn load(&mut self, region: Region) -> Result<Option<Vec<u8>>>;
    fn save(&mut self, region: Region, data: &[u8]) -> Result<()>;
}
impl ChunkStore for BTreeMap<Region, Vec<u8>> {
    fn load(&mut self, k: Region) -> Result<Option<Vec<u8>>> {
        Ok(self.get(&k).cloned())
    }
    fn save(&mut self, k: Region, data: &[u8]) -> Result<()> {
        self.insert(k, data.to_vec());
        Ok(())
    }
}
impl WorldMap {
    pub fn new(layout: Layout, palette: BTreeMap<u32, TileInfo>) -> Result<Self> {
        layout.validate()?;
        for t in palette.values() {
            if let Some(p) = t.platform {
                p.validate()?;
            }
            if let Some(rule) = &t.terrain {
                rule.validate()?;
                require(
                    rule.palette.iter().all(|id| palette.contains_key(id)),
                    "Terrain variation references an unknown tile",
                )?;
            }
            require(
                !t.frame.is_empty()
                    && t.alignment
                        .is_none_or(|a| a.iter().all(|x| (0.0..=1.).contains(x)))
                    && valid(t.offset)
                    && t.extent
                        .is_none_or(|v| v.iter().all(|x| (0.001..=1e6).contains(x))),
                "Invalid tile frame or offset",
            )?;
            require(
                t.outlines.len() <= 256
                    && t.animation.iter().all(|(key, d)| !key.is_empty() && *d > 0),
                "Invalid tile collider or animation",
            )?;
            for shape in &t.outlines {
                shape.validate()?;
            }
        }
        Ok(Self {
            layout,
            palette,
            chunks: BTreeMap::new(),
        })
    }
    pub fn resident(&self, r: Region) -> bool {
        self.chunks.contains_key(&r)
    }
    pub fn regions(&self) -> impl Iterator<Item = Region> + '_ {
        self.chunks.keys().copied()
    }
    pub fn get(&self, layer: i32, cell: Cell) -> Option<Tile> {
        let (k, i) = Region::locate(layer, cell);
        self.chunks.get(&k)?.cells[i]
    }
    fn validate_tile(&self, tile: Tile) -> Result<()> {
        let info = self.palette.get(&tile.id).ok_or("Unknown tile ID")?;
        require(
            (if self.layout.hex() {
                tile.transform & 4 == 0 && tile.transform >> 3 < 6
            } else {
                tile.transform < 8
            }) && (tile.damage == 0 || tile.damage < info.hit_points),
            "Invalid tile transform or damage",
        )
    }
    pub fn transaction(&mut self, edits: impl IntoIterator<Item = Edit>) -> Result<Patch> {
        let mut folded = BTreeMap::new();
        for (i, edit) in edits.into_iter().enumerate() {
            require(i < 1_048_576 && valid_cell(edit.at), "Invalid edit extent")?;
            if let Some(t) = edit.value {
                self.validate_tile(t)?;
            }
            folded.insert((edit.layer, edit.at), edit.value);
        }
        let mut patch = Patch {
            previous: vec![],
            applied: vec![],
            chunks: BTreeSet::new(),
        };
        for ((layer, at), value) in folded {
            let previous = self.get(layer, at);
            if previous == value {
                continue;
            }
            let (key, _) = Region::locate(layer, at);
            patch.chunks.insert(key);
            patch.previous.push(Edit {
                layer,
                at,
                value: previous,
            });
            patch.applied.push(Edit { layer, at, value });
        }
        require(
            patch
                .chunks
                .iter()
                .filter(|k| !self.chunks.contains_key(k))
                .count()
                + self.chunks.len()
                <= 8192,
            "Too many resident chunks. Save and stream a smaller window.",
        )?;
        for change in &patch.applied {
            let (k, i) = Region::locate(change.layer, change.at);
            let c = self.chunks.entry(k).or_default();
            c.cells[i] = change.value;
            c.dirty = true;
        }
        Ok(patch)
    }
    pub fn undo(&mut self, patch: &Patch) -> Result<Patch> {
        require(
            patch
                .applied
                .iter()
                .all(|e| self.get(e.layer, e.at) == e.value),
            "Cannot overwrite a concurrent tile edit",
        )?;
        self.transaction(patch.previous.iter().copied())
    }
    pub fn fill(
        &mut self,
        layer: i32,
        seed: Cell,
        value: Option<Tile>,
        window: [Cell; 2],
    ) -> Result<Patch> {
        let [lo, hi] = window;
        let inside = |c: Cell| (0..2).all(|i| c[i] >= lo[i] && c[i] < hi[i]);
        require(
            inside(seed) && valid_cell(lo) && valid_cell(hi),
            "Invalid fill bounds",
        )?;
        let prior = self.get(layer, seed);
        let mut edits = Vec::new();
        let mut queue = vec![seed];
        let mut visited = BTreeSet::new();
        while let Some(at) = queue.pop() {
            if !inside(at) || !visited.insert(at) || self.get(layer, at) != prior {
                continue;
            }
            require(edits.len() < 262144, "Fill too large")?;
            edits.push(Edit { layer, at, value });
            queue.extend(self.layout.neighbors(at));
        }
        self.transaction(edits)
    }
    pub fn damage(&mut self, layer: i32, cell: Cell, amount: u16) -> Result<Option<Shatter>> {
        self.damage_at(layer, cell, amount, 0)
    }
    pub fn damage_at(
        &mut self,
        layer: i32,
        cell: Cell,
        amount: u16,
        ms: u64,
    ) -> Result<Option<Shatter>> {
        let Some(mut t) = self.get(layer, cell) else {
            return Ok(None);
        };
        let meta = self.palette.get(&t.id).ok_or("Missing tile metadata")?;
        if meta.hit_points == 0 || amount == 0 {
            return Ok(None);
        }
        t.damage = t.damage.saturating_add(amount);
        let destroyed = t.damage >= meta.hit_points;
        let effect = destroyed.then(|| Shatter {
            tile: t,
            cell,
            layer,
            position: add(self.layout.center(cell), meta.displacement(ms)),
            shapes: self
                .shapes(cell, t, meta)
                .into_iter()
                .map(|s| s.transform(Transform::trs(meta.displacement(ms), 0., [1.; 2])))
                .collect(),
            sound: meta.sound.clone(),
            action: meta.action.clone(),
        });
        self.transaction([Edit {
            layer,
            at: cell,
            value: (!destroyed).then_some(t),
        }])?;
        Ok(effect)
    }
    pub fn shapes(&self, cell: Cell, t: Tile, meta: &TileInfo) -> Vec<Contour> {
        if meta.outlines.is_empty() {
            return vec![self.layout.polygon(cell)];
        }
        let origin = add(self.layout.center(cell), meta.offset);
        meta.outlines
            .iter()
            .map(|c| Contour {
                vertices: c
                    .vertices
                    .iter()
                    .map(|&p| add(origin, t.offset(p, meta.extent.unwrap_or(self.layout.size))))
                    .collect(),
            })
            .collect()
    }
    pub fn visit(
        &self,
        layer: i32,
        window: [Cell; 2],
        mut f: impl FnMut(Cell, Tile, &TileInfo),
    ) -> Result<()> {
        let [lo, hi] = window;
        let regions = Self::window_regions(layer, [lo, hi])?;
        for region in regions {
            let Some(chunk) = self.chunks.get(&region) else {
                continue;
            };
            for (i, tile) in chunk.cells.iter().enumerate() {
                if let Some(tile) = tile {
                    let cell = region.cell(i);
                    if (0..2).all(|k| cell[k] >= lo[k] && cell[k] < hi[k]) {
                        f(
                            cell,
                            *tile,
                            self.palette
                                .get(&tile.id)
                                .ok_or("Missing tile descriptor")?,
                        );
                    }
                }
            }
        }
        Ok(())
    }
    pub fn window_regions(layer: i32, window: [Cell; 2]) -> Result<Vec<Region>> {
        let [lo, hi] = window;
        require(
            valid_cell(lo) && valid_cell(hi) && (0..2).all(|k| hi[k] > lo[k]),
            "Invalid map window",
        )?;
        let start = lo.map(|i| i.div_euclid(CHUNK));
        let stop = hi.map(|i| (i - 1).div_euclid(CHUNK) + 1);
        require(
            i64::from(stop[0] - start[0]) * i64::from(stop[1] - start[1]) <= 8192,
            "Map window exceeds residency limit",
        )?;
        Ok((start[1]..stop[1])
            .flat_map(|y| {
                (start[0]..stop[0]).map(move |x| Region {
                    layer,
                    chunk: [x, y],
                })
            })
            .collect())
    }
    /// Opposing tile edges cancel before projection. This works across chunk
    /// boundaries and for isometric and both hex orientation conventions.
    pub fn segments(
        &self,
        layer: i32,
        window: [Cell; 2],
        shadows: bool,
    ) -> Result<Vec<(Point, Point)>> {
        self.segments_at(layer, window, shadows, 0)
    }
    pub fn segments_at(
        &self,
        layer: i32,
        window: [Cell; 2],
        shadows: bool,
        ms: u64,
    ) -> Result<Vec<(Point, Point)>> {
        self.segments_over(layer, &[window], shadows, ms)
    }
    /// Visit each occupied cell once, even when two active bodies request
    /// overlapping areas. Opposing edges still cancel across area seams.
    pub(super) fn segments_over(
        &self,
        layer: i32,
        windows: &[[Cell; 2]],
        shadows: bool,
        ms: u64,
    ) -> Result<Vec<(Point, Point)>> {
        let mut seen = BTreeSet::new();
        let mut edges = BTreeSet::new();
        let mut outline = Vec::new();
        for &window in windows {
            self.visit(layer, window, |cell, tile, info| {
                if windows.len() > 1 && !seen.insert(cell) {
                    return;
                }
                if !(if shadows { info.occludes } else { info.solid }) {
                    return;
                }
                if !shadows && info.platform.is_some_and(|p| p.one_way) {
                    return;
                }
                if !info.outlines.is_empty() || info.platform.is_some_and(|p| p.travel != [0.; 2]) {
                    let movement = info.displacement(ms);
                    for c in self.shapes(cell, tile, info) {
                        outline
                            .extend(c.edges().map(|(a, b)| (add(a, movement), add(b, movement))));
                    }
                    return;
                }
                let vertices = self.layout.offsets();
                let [x, y] = self.layout.lattice(cell);
                for i in 0..vertices.len() {
                    let a = vertices[i];
                    let b = vertices[(i + 1) % vertices.len()];
                    let edge = ([x + a[0], y + a[1]], [x + b[0], y + b[1]]);
                    if !edges.remove(&(edge.1, edge.0)) {
                        edges.insert(edge);
                    }
                }
            })?;
        }
        let mut from = HashMap::new();
        for &(a, b) in &edges {
            from.insert((a, [b[0] - a[0], b[1] - a[1]]), b);
        }
        for (a, b) in edges {
            let d = [b[0] - a[0], b[1] - a[1]];
            if from.contains_key(&([a[0] - d[0], a[1] - d[1]], d)) {
                continue;
            }
            let mut end = b;
            while let Some(&c) = from.get(&(end, d)) {
                end = c;
            }
            outline.push((self.layout.project(a), self.layout.project(end)));
        }
        Ok(outline)
    }
    pub fn encode_chunk(&self, region: Region) -> Result<Vec<u8>> {
        let chunk = self.chunks.get(&region).ok_or("Region not resident")?;
        let tiles = chunk
            .cells
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| v.map(|t| (i, t)))
            .collect();
        serde_json::to_vec(&Payload { region, tiles }).map_err(|e| e.to_string())
    }
    fn decode_chunk(&self, region: Region, bytes: &[u8]) -> Result<Chunk> {
        require(bytes.len() <= 262144, "Region payload exceeds 256 KiB")?;
        let p: Payload = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        require(
            p.region == region && region.valid() && p.tiles.len() <= CHUNK_CELLS,
            "Invalid region coordinate or tile count",
        )?;
        let mut chunk = Chunk::default();
        for (i, tile) in p.tiles {
            self.validate_tile(tile)?;
            require(
                i < CHUNK_CELLS && valid_cell(region.cell(i)) && chunk.cells[i].is_none(),
                "Invalid region cell",
            )?;
            chunk.cells[i] = Some(tile);
        }
        Ok(chunk)
    }
    pub fn save(&mut self, store: &mut impl ChunkStore) -> Result<usize> {
        let keys: Vec<_> = self
            .chunks
            .iter()
            .filter_map(|(&k, c)| c.dirty.then_some(k))
            .collect();
        for &k in &keys {
            store.save(k, &self.encode_chunk(k)?)?;
        }
        for k in &keys {
            if let Some(c) = self.chunks.get_mut(k) {
                c.dirty = false;
            }
        }
        Ok(keys.len())
    }
    /// A failed fetch never evicts a valid old region. Save dirty chunks
    /// (including empty tombstones) before committing a new resident set.
    pub fn stream(
        &mut self,
        regions: impl IntoIterator<Item = Region>,
        store: &mut impl ChunkStore,
    ) -> Result<()> {
        let mut keep = BTreeSet::new();
        for region in regions {
            require(region.valid(), "Region out of range")?;
            keep.insert(region);
            require(keep.len() <= 8192, "Too many resident regions")?;
        }
        let mut arrivals = vec![];
        for &key in &keep {
            if self.chunks.contains_key(&key) {
                continue;
            }
            let next = if let Some(data) = store.load(key)? {
                self.decode_chunk(key, &data)?
            } else {
                Chunk::default()
            };
            arrivals.push((key, next));
        }
        self.save(store)?;
        self.chunks.retain(|k, _| keep.contains(k));
        self.chunks.extend(arrivals);
        Ok(())
    }
}

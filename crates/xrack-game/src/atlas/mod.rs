//! Fixed-step, data-driven 2D artwork. The semantic terrain remains the
//! source of truth for navigation, picking and 3D views.
mod layer;
mod patterns;
pub(crate) use layer::merge_layers;
pub use layer::{TileLayer, validate_layers};
pub use patterns::{TerrainPattern, TileVariant};
mod sprite;
mod timing;
pub use timing::{FrameKey, SpriteMarker};
#[cfg(test)]
mod tests;
use crate::terrain::{Surface, Terrain};
use serde::{Deserialize, Serialize};
pub(crate) use sprite::advance_sprites;
pub use sprite::{
    Flipbook, Playback, SpriteClip, SpriteFinished, SpriteFrameChanged, SpriteLooped,
};
use std::{collections::BTreeMap, io};
use xrack_ecs::{AssetRef, Reflect};

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// Row-major grid of equally sized frames with symmetric outer margins.
/// Pixel dimensions must be exact so preview and export cannot disagree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields, default)]
pub struct Grid {
    #[inspect(min = 1, max = 256)]
    pub columns: u16,
    #[inspect(min = 1, max = 256)]
    pub rows: u16,
    #[inspect(min = 0, max = 4096)]
    pub margin: u16,
    #[inspect(min = 0, max = 4096)]
    pub spacing: u16,
}
impl Default for Grid {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: 1,
            margin: 0,
            spacing: 0,
        }
    }
}
impl Grid {
    pub fn count(self) -> io::Result<u32> {
        if !(1..=256).contains(&self.columns)
            || !(1..=256).contains(&self.rows)
            || self.margin > 4096
            || self.spacing > 4096
        {
            return Err(invalid("Invalid sprite grid"));
        }
        Ok(u32::from(self.columns) * u32::from(self.rows))
    }
    pub fn frame_size(self, [w, h]: [u32; 2]) -> io::Result<[u32; 2]> {
        self.count()?;
        let size = |total: u32, n: u16| {
            let n = u32::from(n);
            let pixels = total
                .saturating_sub(2 * u32::from(self.margin) + (n - 1) * u32::from(self.spacing));
            if pixels < n || !pixels.is_multiple_of(n) {
                return Err(invalid(
                    "Image does not fit the selected grid, margin and spacing",
                ));
            }
            Ok(pixels / n)
        };
        Ok([size(w, self.columns)?, size(h, self.rows)?])
    }
    /// Map a pixel in the original image to its frame, excluding gutters.
    pub fn pick(self, image: [u32; 2], point: [u32; 2]) -> Option<u16> {
        let [w, h] = self.frame_size(image).ok()?;
        let at = |v: u32, size: u32, n: u16| {
            let pos = v.checked_sub(u32::from(self.margin))?;
            let stride = u64::from(size) + u64::from(self.spacing);
            let slot = u64::from(pos) / stride;
            (slot < u64::from(n) && u64::from(pos) % stride < u64::from(size))
                .then_some(slot as u16)
        };
        Some(at(point[1], h, self.rows)? * self.columns + at(point[0], w, self.columns)?)
    }
}

/// A run of frames, sampled in simulation ticks. A single frame is static.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Reflect, PartialOrd, Ord)]
#[serde(default, deny_unknown_fields)]
pub struct Strip {
    pub first: u16,
    #[inspect(min = 1, max = 65535)]
    pub frames: u16,
    #[inspect(label = "Ticks per frame", min = 1, max = 65535)]
    pub ticks: u16,
}
impl Default for Strip {
    fn default() -> Self {
        Self {
            first: 0,
            frames: 1,
            ticks: 5,
        }
    }
}
impl Strip {
    pub fn validate(self, grid: Grid) -> io::Result<()> {
        if self.frames == 0
            || self.ticks == 0
            || u32::from(self.first) + u32::from(self.frames) > grid.count()?
        {
            return Err(invalid(
                "Animation extends beyond the sprite grid or has a zero duration",
            ));
        }
        Ok(())
    }
    pub fn frame(self, tick: u64) -> u16 {
        let index = tick / u64::from(self.ticks.max(1)) % u64::from(self.frames.max(1));
        self.first.saturating_add(index as u16)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tile {
    pub fallback: Strip,
    /// Ordered transition patterns take precedence over exact edge overrides.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<TerrainPattern>,
    /// Exact matches, in north/east/south/west bit order. Missing masks
    /// use the fallback strip. Zero denotes an isolated tile.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub connections: BTreeMap<u8, Strip>,
    /// Extra variants with NE, SE, SW, NW in bits 4..7. The low nibble
    /// keeps the existing cardinal order, so old sets work unchanged.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub corners: BTreeMap<u8, Strip>,
    /// Zero connects only identical surfaces. Positive values join surfaces
    /// that share a terrain set without changing their gameplay semantics.
    #[serde(skip_serializing_if = "ungrouped")]
    pub terrain_set: u8,
}
fn ungrouped(value: &u8) -> bool {
    *value == 0
}
impl Tile {
    pub fn rules_mut(&mut self, mask: u8) -> &mut BTreeMap<u8, Strip> {
        if mask > 15 {
            &mut self.corners
        } else {
            &mut self.connections
        }
    }
    pub fn assigned(&self, mask: u8) -> bool {
        if mask > 15 {
            self.corners.contains_key(&mask)
        } else {
            self.connections.contains_key(&mask)
        }
    }

    /// One ordered match and variation rule for finite and signed maps.
    pub fn resolve_at(&self, mask: u8, peers: &[Option<Surface>; 8], cell: [i32; 2]) -> Strip {
        self.patterns
            .iter()
            .find(|p| p.matches(mask, peers))
            .map_or_else(
                || self.strip(mask),
                |p| p.choose(cell[0] as u32 as usize, cell[1] as u32 as usize),
            )
    }
    pub fn validate_rules(&self, count: u32) -> io::Result<()> {
        if !(1..=65536).contains(&count) || self.patterns.len() > 256 {
            return Err(invalid("Invalid terrain frame or pattern count"));
        }
        let grid = Grid {
            columns: 256,
            rows: 256,
            ..Default::default()
        };
        for p in &self.patterns {
            p.validate(grid)?;
        }
        if self.corners.keys().any(|k| *k < 16) || self.connections.keys().any(|k| *k > 15) {
            return Err(invalid("Use the diagonal table for corner rules"));
        }
        for s in std::iter::once(&self.fallback)
            .chain(self.corners.values())
            .chain(self.connections.values())
            .chain(
                self.patterns
                    .iter()
                    .flat_map(|p| p.variants.iter().map(|v| &v.strip)),
            )
        {
            s.validate(grid)?;
            if u32::from(s.first) + u32::from(s.frames) > count {
                return Err(invalid("Terrain variation exceeds its palette"));
            }
        }
        Ok(())
    }
    pub fn strip(&self, mask: u8) -> Strip {
        self.corners
            .get(&mask)
            .or_else(|| self.connections.get(&(mask & 15)))
            .copied()
            .unwrap_or(self.fallback)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileSet {
    pub image: String,
    pub grid: Grid,
    /// Indexed by the stable editing palette, independent of enum layout.
    pub tiles: [Tile; 6],
    pub play_2d: bool,
}
pub const PALETTE: [Surface; 6] = [
    Surface::Grass,
    Surface::Earth,
    Surface::Rock,
    Surface::Road,
    Surface::Water,
    Surface::Bridge,
];
impl Surface {
    pub fn palette_index(self) -> usize {
        match self {
            Self::Grass => 0,
            Self::Earth => 1,
            Self::Rock => 2,
            Self::Road => 3,
            Self::Water => 4,
            Self::Bridge => 5,
        }
    }
}
impl TileSet {
    pub fn new(image: String, grid: Grid) -> io::Result<Self> {
        let count = grid.count()?;
        let mut set = Self {
            image,
            grid,
            play_2d: true,
            ..Self::default()
        };
        for (i, rule) in set.tiles.iter_mut().enumerate() {
            rule.fallback.first = (i as u32 % count) as u16;
        }
        set.validate()?;
        Ok(set)
    }
    pub fn validate(&self) -> io::Result<()> {
        if AssetRef::new(&self.image)
            .ok()
            .is_none_or(|a| a.key().is_none())
        {
            return Err(invalid("Expected a logical atlas image key"));
        }
        let count = self.grid.count()?;
        for rule in &self.tiles {
            rule.validate_rules(count)?;
        }
        Ok(())
    }
    fn neighbors(
        &self,
        cells: &[Surface],
        [width, height]: [usize; 2],
        i: usize,
        surface: Surface,
        full: bool,
    ) -> (u8, [Option<Surface>; 8]) {
        const DIR: [(isize, isize); 8] = [
            (0, -1),
            (1, 0),
            (0, 1),
            (-1, 0),
            (1, -1),
            (1, 1),
            (-1, 1),
            (-1, -1),
        ];
        let tile = &self.tiles[surface.palette_index()];
        let mut peers = [None; 8];
        if !full && tile.connections.is_empty() && tile.corners.is_empty() {
            return (0, peers);
        }
        let mut mask = 0;
        for (bit, &(dx, dy)) in DIR
            .iter()
            .take(if !full && tile.corners.is_empty() {
                4
            } else {
                8
            })
            .enumerate()
        {
            let Some(x) = (i % width).checked_add_signed(dx).filter(|&x| x < width) else {
                continue;
            };
            let Some(y) = (i / width).checked_add_signed(dy).filter(|&y| y < height) else {
                continue;
            };
            let peer = cells[y * width + x];
            peers[bit] = Some(peer);
            if peer == surface
                || (tile.terrain_set != 0
                    && tile.terrain_set == self.tiles[peer.palette_index()].terrain_set)
            {
                mask |= 1 << bit;
            }
        }
        (mask, peers)
    }

    /// Resolve topology once per terrain edit. Animated ticks only resample
    /// the strips, including overrides for connected water, roads and banks.
    pub fn resolve(&self, terrain: &Terrain) -> io::Result<TilePlan> {
        self.validate()?;
        let cells = terrain.surfaces();
        let [width, height] = terrain.size();
        let mut frames = Vec::with_capacity(cells.len());
        let mut animated = Vec::new();
        let mut strips = BTreeMap::new();
        let mut clips = Vec::new();
        for (i, &surface) in cells.iter().enumerate() {
            let rule = &self.tiles[surface.palette_index()];
            let (mask, peers) = self.neighbors(
                cells,
                [width, height],
                i,
                surface,
                !rule.patterns.is_empty(),
            );
            let strip = rule.resolve_at(mask, &peers, [(i % width) as i32, (i / width) as i32]);
            frames.push(i64::from(strip.first));
            if strip.frames > 1 {
                let group = *strips.entry(strip).or_insert_with(|| {
                    // At most 6 * (257 strips + 256 patterns * 16 variants).
                    let index = clips.len() as u16;
                    clips.push((strip, strip.first));
                    index
                });
                animated.push((i as u32, group));
            }
        }
        Ok(TilePlan {
            frames,
            animated,
            clips,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct TilePlan {
    frames: Vec<i64>,
    animated: Vec<(u32, u16)>,
    clips: Vec<(Strip, u16)>,
}
impl TilePlan {
    pub fn frames(&self) -> &[i64] {
        &self.frames
    }
    pub fn sample(&mut self, tick: u64) -> bool {
        self.sample_changed(tick, |_, _| {}) != 0
    }

    /// A frame that crosses no animation boundary costs one lookup per
    /// distinct strip. Changed indices are strictly increasing and unique.
    pub fn sample_changed(&mut self, tick: u64, mut set: impl FnMut(usize, i64)) -> usize {
        let mut dirty = false;
        for (strip, value) in &mut self.clips {
            let next = strip.frame(tick);
            dirty |= next != *value;
            *value = next;
        }
        if !dirty {
            return 0;
        }
        let mut count = 0;
        for &(i, group) in &self.animated {
            let i = i as usize;
            let next = i64::from(self.clips[group as usize].1);
            if self.frames[i] != next {
                self.frames[i] = next;
                set(i, next);
                count += 1;
            }
        }
        count
    }
}

/// Reusable artwork contains a logical texture key. A consumer resolves the
/// texture in its own project and checks the grid before publishing it.
/// Runtime cursors and cameras belong to the receiving scene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtlasPreset {
    Tiles(Box<TileSet>),
    Sprite(Flipbook),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetFile {
    version: u8,
    art: StoredArt,
}

#[derive(Serialize, Deserialize)]
#[serde(
    rename_all = "snake_case",
    tag = "kind",
    content = "content",
    deny_unknown_fields
)]
enum StoredArt {
    Tiles(Box<TileSet>),
    Sprite(xrack_ecs::Fields),
}
impl AtlasPreset {
    pub const LIMIT: usize = 128 * 1024;
    pub fn image(&self) -> &str {
        match self {
            Self::Tiles(s) => &s.image,
            Self::Sprite(s) => s.image.key().unwrap_or_default(),
        }
    }
    pub fn grid(&self) -> Grid {
        match self {
            Self::Tiles(s) => s.grid,
            Self::Sprite(s) => s.grid,
        }
    }
    fn validate(&self) -> io::Result<()> {
        match self {
            Self::Tiles(set) => set.validate(),
            Self::Sprite(sprite) => {
                if sprite.image.key().is_none()
                    || !(1..=10000).contains(&sprite.width_cm)
                    || sprite.anchor_y > 100
                {
                    return Err(invalid("Invalid sprite image, size or anchor"));
                }
                sprite.validate()
            }
        }
    }
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let art = match self {
            Self::Tiles(set) => StoredArt::Tiles(set.clone()),
            Self::Sprite(s) => {
                let mut fields = xrack_ecs::Inspection::collect(s).stored;
                for key in [
                    "elapsed",
                    "playing",
                    "pending_start",
                    "subtick",
                    "completed",
                ] {
                    fields.remove(key);
                }
                fields.retain(|key, _| !key.starts_with("queued"));
                StoredArt::Sprite(fields)
            }
        };
        let bytes = serde_json::to_vec_pretty(&PresetFile { version: 1, art })?;
        if bytes.len() > Self::LIMIT {
            return Err(invalid("Atlas preset exceeds the size limit"));
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > Self::LIMIT {
            return Err(invalid("Atlas preset exceeds the size limit"));
        }
        let input: PresetFile = serde_json::from_slice(bytes)?;
        if input.version != 1 {
            return Err(invalid("Unsupported atlas preset version"));
        }
        let result = match input.art {
            StoredArt::Tiles(set) => Self::Tiles(set),
            StoredArt::Sprite(fields) => {
                if [
                    "elapsed",
                    "playing",
                    "pending_start",
                    "subtick",
                    "completed",
                ]
                .iter()
                .any(|key| fields.contains_key(*key))
                    || fields.keys().any(|k| k.starts_with("queued"))
                {
                    return Err(invalid("Unexpected playback state in atlas preset"));
                }
                let mut s = Flipbook::from_fields(&fields).map_err(io::Error::other)?;
                s.rewind();
                Self::Sprite(s)
            }
        };
        result.validate()?;
        Ok(result)
    }
}

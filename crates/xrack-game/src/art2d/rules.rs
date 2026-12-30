//! Rules choose appearance. Logical cells retain their hit points, actions
//! and material when a neighboring chunk arrives, changes or leaves.
use super::*;
use crate::{atlas, terrain::Surface};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AutoTile {
    pub surface: Surface,
    pub rules: atlas::Tile,
    /// Strip indices map to world palette IDs, including animated tiles.
    pub palette: Vec<u32>,
    pub hz: u16,
}
impl AutoTile {
    pub fn from_set(
        set: &atlas::TileSet,
        surface: Surface,
        palette: Vec<u32>,
        hz: u16,
    ) -> Result<Self> {
        set.validate().map_err(|e| e.to_string())?;
        require(
            set.grid.count().map_err(|e| e.to_string())? as usize == palette.len(),
            "Map each atlas frame to one tile",
        )?;
        let v = Self {
            surface,
            palette,
            rules: set.tiles[surface.palette_index()].clone(),
            hz,
        };
        v.validate()?;
        Ok(v)
    }
    pub fn single(tile: u32, surface: Surface) -> Self {
        Self {
            surface,
            palette: vec![tile],
            rules: atlas::Tile::default(),
            hz: 60,
        }
    }
    pub fn validate(&self) -> Result<()> {
        require(
            (1..=240).contains(&self.hz) && self.palette.len() <= 65536,
            "Invalid tile clock or palette",
        )?;
        self.rules
            .validate_rules(self.palette.len() as u32)
            .map_err(|e| e.to_string())
    }
    pub fn assign(&mut self, mask: u8, target: u32) -> Result<()> {
        let at = if let Some(i) = self.palette.iter().position(|v| *v == target) {
            i
        } else {
            require(self.palette.len() < 65536, "Full terrain palette")?;
            self.palette.push(target);
            self.palette.len() - 1
        };
        self.rules.rules_mut(mask).insert(
            mask,
            atlas::Strip {
                first: at as u16,
                ..Default::default()
            },
        );
        self.validate()
    }
}
impl WorldMap {
    pub fn neighborhood(&self, layer: i32, at: Cell, tile: Tile) -> (u8, [Option<Surface>; 8]) {
        let mut mask = 0u8;
        let mut surfaces = [None; 8];
        let base = self.palette.get(&tile.id).and_then(|p| p.terrain.as_ref());
        let directions = [
            [0, -1],
            [1, 0],
            [0, 1],
            [-1, 0],
            [1, -1],
            [1, 1],
            [-1, 1],
            [-1, -1],
        ];
        for (slot, [x, y]) in directions.into_iter().enumerate() {
            // On axial maps NE and SW are the remaining edge neighbors.
            if self.layout.hex() && matches!(slot, 5 | 7) {
                continue;
            }
            let cell = [at[0].saturating_add(x), at[1].saturating_add(y)];
            let Some(other) = self.get(layer, cell) else {
                continue;
            };
            let peer = self.palette.get(&other.id).and_then(|p| p.terrain.as_ref());
            surfaces[slot] = peer.map(|v| v.surface);
            if tile.id == other.id
                || base.zip(peer).is_some_and(|(a, b)| {
                    a.surface == b.surface
                        || a.rules.terrain_set != 0 && a.rules.terrain_set == b.rules.terrain_set
                })
            {
                mask |= 1 << slot;
            }
        }
        (mask, surfaces)
    }
    pub fn appearance(&self, layer: i32, at: Cell, tile: Tile, ms: u64) -> Result<&TileInfo> {
        let info = self.palette.get(&tile.id).ok_or("Missing logical tile")?;
        let Some(set) = &info.terrain else {
            return Ok(info);
        };
        let (mask, peers) = self.neighborhood(layer, at, tile);
        let strip = set.rules.resolve_at(mask, &peers, at);
        let tick = (u128::from(ms) * u128::from(set.hz) / 1000) as u64;
        let id = set
            .palette
            .get(strip.frame(tick) as usize)
            .ok_or("Missing terrain frame")?;
        self.palette
            .get(id)
            .ok_or_else(|| "Missing terrain appearance".into())
    }
}

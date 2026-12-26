//! Deterministic transitions and tile variation. A pattern can require the
//! actual surface in any direction, even when two surfaces share a set.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileVariant {
    pub strip: Strip,
    pub weight: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerrainPattern {
    pub connected: u8,
    pub disconnected: u8,
    /// Each key is one direction bit, in N E S W NE SE SW NW order.
    pub neighbors: BTreeMap<u8, Surface>,
    pub variants: Vec<TileVariant>,
    pub seed: u32,
}
impl TerrainPattern {
    pub(super) fn validate(&self, grid: Grid) -> io::Result<()> {
        if self.connected & self.disconnected != 0
            || self.neighbors.keys().any(|bit| !bit.is_power_of_two())
            || !(1..=16).contains(&self.variants.len())
        {
            return Err(invalid("Invalid terrain pattern"));
        }
        for v in &self.variants {
            if v.weight == 0 {
                return Err(invalid("Tile weight must be positive"));
            }
            v.strip.validate(grid)?;
        }
        Ok(())
    }
    pub(super) fn matches(&self, mask: u8, peers: &[Option<Surface>; 8]) -> bool {
        mask & self.connected == self.connected
            && mask & self.disconnected == 0
            && self
                .neighbors
                .iter()
                .all(|(bit, surface)| peers[bit.trailing_zeros() as usize] == Some(*surface))
    }
    pub(super) fn choose(&self, x: usize, y: usize) -> Strip {
        if self.variants.len() == 1 {
            return self.variants[0].strip;
        }
        // SplitMix64 finalizer over grid coordinates. No dependence on map
        // stride, camera position, visit order or the current animation tick.
        let mut bits = ((x as u64) << 32) | y as u64;
        bits = bits.wrapping_add(u64::from(self.seed).wrapping_mul(0x9e3779b97f4a7c15));
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
        bits ^= bits >> 31;
        let total: u64 = self.variants.iter().map(|v| u64::from(v.weight)).sum();
        let mut pick = bits % total;
        for variant in &self.variants {
            if pick < u64::from(variant.weight) {
                return variant.strip;
            }
            pick -= u64::from(variant.weight);
        }
        self.variants[0].strip
    }
}

impl TileSet {
    /// Infer exact connected masks and frequencies from a row-major painted
    /// example. None skips a sample. Replace only the chosen surface's patterns.
    pub fn learn_patterns(
        &mut self,
        terrain: &Terrain,
        surface: Surface,
        examples: &[Option<Strip>],
    ) -> io::Result<usize> {
        let cells = terrain.surfaces();
        if cells.len() != examples.len() {
            return Err(invalid("Tile example size mismatch"));
        }
        let mut counts = BTreeMap::<u8, BTreeMap<Strip, u32>>::new();
        for (i, sample) in examples.iter().enumerate() {
            let Some(strip) = sample else {
                continue;
            };
            if cells[i] != surface {
                continue;
            }
            strip.validate(self.grid)?;
            let (mask, _) = self.neighbors(cells, terrain.size(), i, surface, true);
            let choices = counts.entry(mask).or_default();
            *choices.entry(*strip).or_default() += 1;
            if choices.len() > 16 {
                return Err(invalid("Too many variations for one mask"));
            }
        }
        if counts.is_empty() {
            return Err(invalid("No tile examples for this surface"));
        }
        let patterns = counts
            .into_iter()
            .map(|(mask, choices)| TerrainPattern {
                connected: mask,
                disconnected: !mask,
                variants: choices
                    .into_iter()
                    .map(|(strip, weight)| TileVariant { strip, weight })
                    .collect(),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let count = patterns.len();
        self.tiles[surface.palette_index()].patterns = patterns;
        Ok(count)
    }
}

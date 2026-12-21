//! Decorative instances live outside the actor hierarchy. Authoring keeps
//! immutable snapshots in source-map coordinates. Bundles carry a directory
//! of fixed-stride pages and compact canopy proxies for unloaded cells.
use crate::{
    partition::{CELL_METERS, Cell},
    terrain::{Surface, Terrain},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
mod pages;
pub(crate) use pages::checksum as page_checksum;
pub use pages::{Page, PageFile, Proxy};
pub mod mesh;
#[cfg(test)]
mod tests;

const LIMIT: usize = 32768;
const MAX_CELLS: usize = 8192;
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
pub fn cell(at: [u32; 2]) -> Cell {
    at.map(|v| i64::from(v / (CELL_METERS as u32)))
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Species {
    Fir,
    Oak,
    Grass,
    Rock,
}
impl Species {
    pub const ALL: [Self; 4] = [Self::Fir, Self::Oak, Self::Grass, Self::Rock];
    pub fn spacing(self) -> u32 {
        match self {
            Self::Fir => 24,
            Self::Oak => 32,
            Self::Grass => 9,
            Self::Rock => 18,
        }
    }
}
/// Source position, family, size as a percentage, and stable variation.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Plant(pub [u32; 2], pub Species, pub u8, pub u16);
impl Plant {
    fn valid(self, extent: [u32; 2]) -> bool {
        self.0[0] < extent[0] && self.0[1] < extent[1] && (30..=220).contains(&self.2)
    }
}
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Data {
    Inline(Vec<Plant>),
    Paged(Vec<Page>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foliage(Arc<Data>);
impl Default for Foliage {
    fn default() -> Self {
        Self(Arc::new(Data::Inline(Vec::new())))
    }
}
impl Serialize for Foliage {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(s)
    }
}
impl<'de> Deserialize<'de> for Foliage {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self(Arc::new(Data::deserialize(d)?)))
    }
}

#[derive(Clone, Copy)]
pub struct Brush {
    pub species: Species,
    pub radius: u32,
    pub density: u8,
    pub scale: u8,
    pub seed: u32,
    pub max_slope: u8,
    pub mirror: bool,
    pub erase: bool,
}

/// Only this adapter translates Tiled coordinates into the centered height field.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    pub extent: [u32; 2],
    pub terrain: Option<&'a Terrain>,
}
impl Ground<'_> {
    fn local(self, t: &Terrain, at: [u32; 2]) -> [f64; 2] {
        std::array::from_fn(|i| {
            (f64::from(at[i]) / f64::from(self.extent[i]) - 0.5) * t.size()[i] as f64 * t.spacing()
        })
    }
    pub fn height(self, at: [u32; 2]) -> f64 {
        self.terrain.map_or(0., |t| t.elevation(self.local(t, at)))
    }
    fn accepts(self, at: [u32; 2], brush: Brush) -> bool {
        let Some(t) = self.terrain else { return true };
        let p = self.local(t, at);
        match t.surface(p) {
            Surface::Water | Surface::Bridge | Surface::Road => return false,
            Surface::Rock if brush.species != Species::Rock => return false,
            _ => {}
        }
        let step = t.spacing() * 0.5;
        let slope = |axis: usize| {
            let mut a = p;
            let mut b = p;
            a[axis] -= step;
            b[axis] += step;
            (t.elevation(b) - t.elevation(a)) / (2. * step)
        };
        slope(0).hypot(slope(1)).atan().to_degrees() <= f64::from(brush.max_slope)
    }
}
fn noise(at: [u32; 2], seed: u32) -> u32 {
    let mut v = at[0].wrapping_mul(0x9e3779b9) ^ at[1].wrapping_mul(0x85ebca6b) ^ seed;
    v = (v ^ (v >> 16)).wrapping_mul(0x7feb352d);
    v = (v ^ (v >> 15)).wrapping_mul(0x846ca68b);
    v ^ (v >> 16)
}

impl Foliage {
    pub fn same_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn plants(&self) -> Option<&[Plant]> {
        if let Data::Inline(rows) = &*self.0 {
            Some(rows)
        } else {
            None
        }
    }
    pub fn pages(&self) -> Option<&[Page]> {
        if let Data::Paged(rows) = &*self.0 {
            Some(rows)
        } else {
            None
        }
    }
    pub fn len(&self) -> usize {
        match &*self.0 {
            Data::Inline(v) => v.len(),
            Data::Paged(p) => p.iter().map(|v| v.count as usize).sum(),
        }
    }
    pub fn is_empty(&self) -> bool {
        match &*self.0 {
            Data::Inline(v) => v.is_empty(),
            Data::Paged(p) => p.is_empty(),
        }
    }
    pub fn validate(&self, extent: [u32; 2]) -> io::Result<()> {
        if extent.contains(&0) {
            return Err(invalid("invalid vegetation extent"));
        }
        let Some(rows) = self.plants() else {
            return self.validate_pages(extent);
        };
        if rows.len() > LIMIT {
            return Err(invalid("Foliage exceeds 32,768 instances"));
        }
        let mut ids = BTreeSet::new();
        let mut cells = BTreeSet::new();
        for &p in rows {
            if !p.valid(extent) || !ids.insert(p.0) {
                return Err(invalid("invalid or duplicate plant"));
            }
            cells.insert(cell(p.0));
        }
        if cells.len() > MAX_CELLS {
            return Err(invalid("too many foliage cells"));
        }
        Ok(())
    }

    /// Clear decorative instances only where this stroke introduced a new
    /// road, bridge or water surface. Preserve hand-placed items elsewhere.
    pub fn clear_new_corridors(
        &mut self,
        extent: [u32; 2],
        before: &Terrain,
        after: &Terrain,
    ) -> io::Result<usize> {
        if extent.contains(&0)
            || before.size() != after.size()
            || before.spacing() != after.spacing()
        {
            return Err(invalid("Corridor edits require matching terrain grids"));
        }
        if self.is_empty() || before.surfaces() == after.surfaces() {
            return Ok(0);
        }
        let ground = Ground {
            extent,
            terrain: Some(after),
        };
        let rows = self
            .plants()
            .ok_or_else(|| invalid("Load foliage before editing a corridor"))?;
        let retained: Vec<_> = rows
            .iter()
            .copied()
            .filter(|plant| {
                let p = ground.local(after, plant.0);
                let surface = after.surface(p);
                !matches!(surface, Surface::Road | Surface::Bridge | Surface::Water)
                    || before.surface(p) == surface
            })
            .collect();
        let removed = rows.len() - retained.len();
        if removed != 0 {
            self.0 = Arc::new(Data::Inline(retained));
        }
        Ok(removed)
    }

    /// A seeded jittered lattice makes overlapping strokes idempotent and
    /// independent of pointer event frequency. No mutation on validation failure.
    pub fn stroke(
        &mut self,
        ground: Ground<'_>,
        from: [u32; 2],
        to: [u32; 2],
        brush: Brush,
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> io::Result<usize> {
        self.stroke_path(ground, &[from, to], brush, allowed)
    }
    /// Apply a sampled polyline as one transaction. The union of capsules
    /// is sampled once, including the overlaps at bends in the path.
    pub fn stroke_path(
        &mut self,
        ground: Ground<'_>,
        path: &[[u32; 2]],
        brush: Brush,
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> io::Result<usize> {
        let rows = self
            .plants()
            .ok_or_else(|| invalid("Load the foliage cell before editing"))?;
        let [w, h] = ground.extent;
        if !(2..=256).contains(&path.len())
            || path.iter().any(|p| p[0] >= w || p[1] >= h)
            || !(1..=4096).contains(&brush.radius)
            || brush.density > 100
            || !(40..=180).contains(&brush.scale)
            || brush.max_slope > 90
        {
            return Err(invalid("Invalid foliage stroke"));
        }
        let mirror = |[x, z]: [u32; 2]| [w - 1 - x, h - 1 - z];
        let segments: Vec<_> = path
            .windows(2)
            .map(|pair| {
                let [x, z] = pair[0].map(f64::from);
                let dx = f64::from(pair[1][0]) - x;
                let dz = f64::from(pair[1][1]) - z;
                (x, z, dx, dz, 1. / (dx * dx + dz * dz).max(1.))
            })
            .collect();
        let r2 = f64::from(brush.radius).powi(2);
        let inside = |p: [u32; 2]| {
            segments.iter().any(|&(x, z, dx, dz, k)| {
                let (a, b) = (f64::from(p[0]) - x, f64::from(p[1]) - z);
                let u = ((a * dx + b * dz) * k).clamp(0., 1.);
                (a - u * dx).powi(2) + (b - u * dz).powi(2) <= r2
            })
        };
        let mut next = rows.to_vec();
        if brush.erase {
            next.retain(|p| {
                p.1 != brush.species
                    || !allowed(p.0)
                    || !(inside(p.0) || brush.mirror && inside(mirror(p.0)))
            });
        } else {
            let step = (brush.species.spacing() * u32::from(brush.scale) / 100).max(4);
            let buckets = |p: [u32; 2]| p.map(|v| v / step);
            let mut occupied = BTreeMap::<[u32; 2], Vec<[u32; 2]>>::new();
            for p in rows {
                occupied.entry(buckets(p.0)).or_default().push(p.0);
            }
            let range = |i: usize| {
                let bounds = path
                    .iter()
                    .map(|p| p[i])
                    .fold((u32::MAX, 0u32), |(low, high), v| (v.min(low), v.max(high)));
                bounds.0.saturating_sub(brush.radius) / step
                    ..=bounds
                        .1
                        .saturating_add(brush.radius)
                        .min(ground.extent[i] - 1)
                        / step
            };
            let cols = range(0);
            let lines = range(1);
            let length = |r: &std::ops::RangeInclusive<u32>| u64::from(r.end() - r.start()) + 1;
            if length(&cols) * length(&lines) > 200_000 {
                return Err(invalid("Stroke too long, draw in shorter segments"));
            }
            let near = |a: [u32; 2], b: [u32; 2]| {
                let [dx, dz] = [a[0].abs_diff(b[0]), a[1].abs_diff(b[1])].map(u64::from);
                dx <= u64::from(step)
                    && dz <= u64::from(step)
                    && dx * dx + dz * dz < (u64::from(step) * 3 / 4).pow(2)
            };
            for j in lines {
                for i in cols.clone() {
                    let n = noise([i, j], brush.seed ^ 0xd18c6a35);
                    if n % 100 >= u32::from(brush.density) {
                        continue;
                    }
                    let position = |v: u32, k: u32| {
                        (u64::from(v) * u64::from(step)
                            + u64::from(step / 6 + (k % ((step * 2 / 3).max(1)))))
                        .min(u64::from(u32::MAX)) as u32
                    };
                    let p = [position(i, n >> 8), position(j, n >> 18)];
                    if p[0] >= w || p[1] >= h || !inside(p) {
                        continue;
                    }
                    let pair = [p, mirror(p)];
                    let pair = &pair[..if brush.mirror && pair[0] != pair[1] {
                        2
                    } else {
                        1
                    }];
                    if pair.len() == 2 && near(pair[0], pair[1]) {
                        continue;
                    }
                    if pair.iter().any(|&at| {
                        let [x, z] = buckets(at);
                        !allowed(at)
                            || !ground.accepts(at, brush)
                            || (x.saturating_sub(1)..=x + 1).any(|u| {
                                (z.saturating_sub(1)..=z + 1).any(|v| {
                                    occupied.get(&[u, v]).is_some_and(|points| {
                                        points.iter().any(|&prev| near(at, prev))
                                    })
                                })
                            })
                    }) {
                        continue;
                    }
                    let size = (u32::from(brush.scale) * (82 + (n >> 12) % 39) / 100) as u8;
                    for &at in pair {
                        if next.len() >= LIMIT {
                            return Err(invalid("Foliage limit reached"));
                        }
                        occupied.entry(buckets(at)).or_default().push(at);
                        next.push(Plant(at, brush.species, size, (n >> 16) as u16));
                    }
                }
            }
        }
        let count = rows.len().abs_diff(next.len());
        if count > 0 {
            next.sort_unstable_by_key(|p| (cell(p.0), p.0));
            let draft = Self(Arc::new(Data::Inline(next)));
            draft.validate(ground.extent)?;
            *self = draft;
        }
        Ok(count)
    }
}

impl Foliage {
    /// Scatter the selected species in one transaction. Each pass respects
    /// previously occupied positions and a deterministic seed per species.
    pub fn paint_palette(
        &mut self,
        ground: Ground<'_>,
        path: &[[u32; 2]],
        brush: Brush,
        palette: &[Species],
        height_cm: [i32; 2],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> io::Result<usize> {
        if palette.is_empty()
            || palette.len() > Species::ALL.len()
            || height_cm[0] > height_cm[1]
            || palette.iter().copied().collect::<BTreeSet<_>>().len() != palette.len()
            || brush.density > 100
        {
            return Err(invalid("Invalid foliage mix or elevation range"));
        }
        let mut draft = self.clone();
        let mut total = 0;
        for &species in palette {
            let mut pass = brush;
            pass.species = species;
            if palette.len() > 1 {
                pass.seed ^= (species as u32 + 1).wrapping_mul(0x9e3779b9);
                pass.density = brush.density.div_ceil(palette.len() as u8);
            }
            total += draft.stroke_path(ground, path, pass, |at| {
                if !allowed(at) {
                    return false;
                }
                let h = (ground.height(at) * 100.).round() as i32;
                (height_cm[0]..=height_cm[1]).contains(&h)
            })?;
        }
        *self = draft;
        Ok(total)
    }
}

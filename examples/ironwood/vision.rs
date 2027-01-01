//! Visibility used by picking, combat, scene projection and the tactical map.
use crate::battle::{Body, Kind, Pos};
use crate::frontier::{BANK, HALF_X, HALF_Z, Place, Site, channel, on_land};
use crate::skirmish::Side;
use crate::terrain::{elevation, unproject};
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};
use xrack_runtime::{Image, LoadedImage};

const W: usize = (2. * HALF_X * SCALE) as usize;
const H: usize = (2. * HALF_Z * SCALE) as usize;
const SCALE: f64 = 4.;
const SIZE: usize = W * H;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Observer {
    cell: usize,
    radius: usize,
    raised: bool,
}

fn point(i: usize) -> Pos {
    Pos(
        ((i % W) as f64 + 0.5) / SCALE - HALF_X,
        ((i / W) as f64 + 0.5) / SCALE - HALF_Z,
    )
}

// A vision sample is a grid cell plus its brightness. Keep the index
// narrow enough to stream overlapping footprints without padding each
// byte of brightness out to two machine words.
const _: () = assert!(SIZE <= u16::MAX as usize + 1);
type VisibleCells = Vec<(u16, u8)>;
type Footprints = BTreeMap<Observer, VisibleCells>;

/// One bit covers a short horizontal run. Set bits may block visibility.
/// Clear bits guarantee flat terrain with no tree cover.
#[derive(Clone)]
struct SightRows(Box<[u64]>);

impl SightRows {
    const STRIDE: usize = W.div_ceil(u64::BITS as usize);

    fn build(heights: &[f64], canopy: &[bool]) -> Self {
        let mut rows = vec![0; H];
        for (i, (&height, &wooded)) in heights.iter().zip(canopy).enumerate() {
            if height != 0. || wooded {
                rows[i / W] |= 1 << ((i % W) / Self::STRIDE);
            }
        }
        Self(rows.into_boxed_slice())
    }

    /// All cells crossed by a ray lie in its axis-aligned bounding box.
    /// Intersect the open horizontal spans of every row in the box. If the
    /// source block is occupied, the range is empty and every ray is tested.
    fn open_span(&self, x: usize, y: usize, row: usize) -> std::ops::Range<usize> {
        let blocked = self.0[y.min(row)..=y.max(row)]
            .iter()
            .fold(0, |all, r| all | r);
        let column = x / Self::STRIDE;
        let left = blocked & (u64::MAX >> (63 - column));
        let right = blocked & (u64::MAX << column);
        let first = (u64::BITS - left.leading_zeros()) as usize;
        let end = right.trailing_zeros() as usize;
        first * Self::STRIDE..end * Self::STRIDE
    }
}

#[derive(Clone)]
pub(crate) struct Vision {
    heights: Vec<f64>,
    custom: Option<(crate::terrain::Ground, std::sync::OnceLock<Cartography>)>,
    canopy: Vec<bool>,
    sight: SightRows,
    trees: Vec<usize>,
    // Cells lit by an observer are reused until it moves or a tree falls.
    footprints: Footprints,
    pub percent: usize,
    light: Arc<Vec<u8>>,
    charted: Vec<bool>,
}

// Immutable projection data shared by all matches. Never built by the simulator.
#[derive(Clone)]
struct Cartography {
    fog_index: Vec<usize>,
    terrain: Vec<([u8; 3], u8)>,
}
static MAP: LazyLock<Cartography> = LazyLock::new(|| Cartography {
    fog_index: (0..SIZE)
        .map(|i| Vision::index(unproject(point(i))))
        .collect(),
    terrain: (0..SIZE)
        .map(|i| {
            let (x, z) = (
                (i % W) as f64 / SCALE - HALF_X,
                (i / W) as f64 / SCALE - HALF_Z,
            );
            let grain = (x * 3.2 + z).sin() * (z * 2.4 - x).cos();
            let shadow = (grain * 6.0 + 10.0) as u8;

            let road = (z - x.signum() + x * 0.17 - (x * 0.34).sin() * 0.9).abs() < 1.0;
            let color = if x.abs() > 28.6 || z.abs() > 16.6 {
                [29, 42, 40]
            } else if !on_land(Pos(x, z), 0.) {
                [50, 128, 165]
            } else if (x - channel(z)).abs() < BANK
                || road
                || ((z.abs() - 10.).abs() < 0.5 && x.abs() < 10.)
            {
                [165, 128, 74]
            } else if elevation(point(i)) > 0.45 {
                [151, 139, 89]
            } else if x > 4. {
                [107, 85, 68]
            } else {
                [77, 113, 72]
            };
            let relief = 0.94 + grain * 0.14 + 0.10 * (x * 14.7 + z * 7.35).cos();
            (color.map(|c| (f64::from(c) * relief) as u8), shadow)
        })
        .collect(),
});

fn image(data: Vec<u8>) -> Image {
    LoadedImage::from_rgba8([W as u32, H as u32], data)
        .map(Image::Loaded)
        .unwrap_or_default()
}

impl Default for Vision {
    fn default() -> Self {
        let heights: Vec<_> = (0..SIZE).map(|i| elevation(point(i))).collect();
        let canopy = vec![false; SIZE];
        Self {
            percent: 0,
            custom: None,
            sight: SightRows::build(&heights, &canopy),
            heights,
            canopy,
            trees: Vec::new(),
            footprints: BTreeMap::new(),
            light: Arc::new(vec![0; SIZE]),
            charted: vec![false; SIZE],
        }
    }
}
impl Vision {
    /// Only used on a paused authoring world. Playing starts with fresh visibility.
    #[cfg(feature = "studio")]
    pub fn reveal_for_editing(&mut self) {
        Arc::make_mut(&mut self.light).fill(255);
        self.charted.fill(true);
        self.percent = 100;
    }
    pub fn use_ground(&mut self, ground: &crate::terrain::Ground) {
        self.heights = (0..SIZE).map(|i| ground.height(point(i))).collect();
        self.footprints.clear();
        self.sight = SightRows::build(&self.heights, &self.canopy);
        self.custom = Some((ground.clone(), Default::default()));
    }
    fn cartography(&self) -> &Cartography {
        let Some((ground, cached)) = &self.custom else {
            return &MAP;
        };
        let Some(terrain) = ground.0.as_ref() else {
            return &MAP;
        };
        cached.get_or_init(|| Cartography {
            fog_index: (0..SIZE)
                .map(|i| Self::index(ground.unproject(point(i))))
                .collect(),
            terrain: (0..SIZE)
                .map(|i| {
                    let Pos(x, z) = point(i);
                    let color = crate::terrain::palette(terrain.surface([x, z]));
                    let shade = 0.92 + self.heights[i] * 0.055 + (x * 5. + z * 3.).sin() * 0.035;
                    (color.map(|v| (f64::from(v) * shade) as u8), 10)
                })
                .collect(),
        })
    }
    fn index(p: Pos) -> usize {
        let x = ((p.0 + HALF_X) * SCALE) as usize;
        let y = ((p.1 + HALF_Z) * SCALE) as usize;
        x.min(W - 1) + y.min(H - 1) * W
    }
    pub fn sees(&self, p: Pos) -> bool {
        self.light[Self::index(p)] >= 96
    }
    pub fn explored(&self, p: Pos) -> bool {
        self.charted[Self::index(p)]
    }
    fn clear(&self, a: usize, b: usize, raised: bool) -> bool {
        let (sx, sz) = ((a % W) as i32, (a / W) as i32);
        let (dx, dz) = ((b % W) as i32 - sx, (b / W) as i32 - sz);
        // A unit on a plateau can see over its own shoulder. Limit the
        // allowance to downhill rays so it cannot reveal another summit.
        let downhill = (self.heights[a] - self.heights[b]).max(0.);
        let eye = self.heights[a] + if raised { 3.4 } else { 1. + 0.55 * downhill };
        let target = self.heights[b] + 0.65;
        if target > eye + 0.68 && dx * dx + dz * dz > 13 * 13 {
            return false;
        }
        // Skip the observer and target footprints so the front row of
        // harvestable trees remains visible and can be targeted.
        xrack_runtime::world::grid::Grid::new(W, SIZE).height_line((a, eye), (b, target), 2, |i| {
            self.heights[i] + if self.canopy[i] { 2.15 } else { 0. }
        })
    }

    pub fn line(&self, from: Pos, to: Pos, raised: bool) -> bool {
        self.clear(Self::index(from), Self::index(to), raised)
    }

    fn footprint(&self, source: Observer, cells: &mut VisibleCells) {
        let (x, y, r) = (source.cell % W, source.cell / W, source.radius);
        cells.clear();
        for v in y.saturating_sub(r)..=(y + r).min(H - 1) {
            let open = self.sight.open_span(x, y, v);
            for u in x.saturating_sub(r)..=(x + r).min(W - 1) {
                let i = u + v * W;
                let d2 = x.abs_diff(u).pow(2) + y.abs_diff(v).pow(2);
                if d2 < r * r && (open.contains(&u) || self.clear(source.cell, i, source.raised)) {
                    cells.push((i as u16, (((r * r - d2) * 255) / (r * 11)).min(255) as u8));
                }
            }
        }
    }

    pub fn update(&mut self, bodies: &[Body], sites: &[Site], extra_sight: [usize; 3], night: f64) {
        self.update_for(Side::West, bodies, sites, extra_sight, night)
    }

    pub fn update_for(
        &mut self,
        side: Side,
        bodies: &[Body],
        sites: &[Site],
        extra_sight: [usize; 3],
        night: f64,
    ) {
        let trees: Vec<_> = bodies
            .iter()
            .filter(|b| b.kind == Kind::Wood)
            .map(|b| Self::index(b.pos))
            .collect();
        if self.trees != trees {
            self.trees = trees;
            self.canopy.fill(false);
            self.footprints.clear();
            for &tree in &self.trees {
                let (x, y) = (tree % W, tree / W);
                for v in y.saturating_sub(2)..=(y + 2).min(H - 1) {
                    for u in x.saturating_sub(2)..=(x + 2).min(W - 1) {
                        if x.abs_diff(u).pow(2) + y.abs_diff(v).pow(2) <= 5 {
                            self.canopy[u + v * W] = true;
                        }
                    }
                }
            }
            self.sight = SightRows::build(&self.heights, &self.canopy);
        }
        let units = bodies
            .iter()
            .filter(|b| side.owns(b.kind) && b.complete)
            .map(|b| {
                (
                    b.pos,
                    match b.kind.base() {
                        Kind::Kite => 9.6,
                        Kind::Keep => 10.4,
                        Kind::Tower | Kind::Altar => 8.8,
                        Kind::Champion => 8.8 + extra_sight[0] as f64,
                        Kind::Oracle => 8.8 + extra_sight[1] as f64,
                        Kind::Ranger => 10.0 + extra_sight[2] as f64,
                        Kind::Worker => 5.,
                        _ => 6.,
                    },
                    matches!(
                        b.kind.base(),
                        Kind::Tower | Kind::Keep | Kind::Altar | Kind::Kite
                    ),
                )
            });
        let beacons = sites
            .iter()
            .filter(|s| s.controlled_by(side) && s.place == Place::Beacon)
            .map(|s| (s.pos, 11.5, true));
        let mut active = BTreeMap::new();
        let reset = self.footprints.is_empty();
        let mut new = Vec::new();
        for (p, r, raised) in units.chain(beacons) {
            let cell = Self::index(p);
            let r = if raised { r } else { r * (1. - 0.27 * night) };
            let observer = Observer {
                cell,
                radius: ((r + self.heights[cell] * 0.8) * SCALE).round() as usize,
                raised,
            };
            if active.contains_key(&observer) {
                continue;
            }
            match self.footprints.remove(&observer) {
                Some(cells) => {
                    active.insert(observer, cells);
                }
                None => {
                    active.insert(observer, Vec::new());
                    new.push((observer, Vec::new()));
                }
            }
        }
        // Only departed observers remain in the previous map. The maximum can
        // decrease exclusively inside their old footprints. Additions never
        // require revisiting stationary observers.
        if !reset && self.footprints.is_empty() && new.is_empty() {
            self.footprints = active;
            return;
        }
        let mut brightness = if reset {
            vec![0; SIZE]
        } else {
            let mut light = self.light.as_ref().clone();
            if !self.footprints.is_empty() {
                repair_light(&mut light, &self.footprints, &active);
            }
            light
        };
        // A departed observer's buffer is no longer needed after repair.
        // Reuse it for a moving observer without retaining a separate pool.
        for ((_, cells), old) in new
            .iter_mut()
            .zip(std::mem::take(&mut self.footprints).into_values())
        {
            *cells = old;
        }
        // Workers see the same terrain and canopy. Reduce in input order on
        // the owner thread so visibility never depends on completion order.
        let project = |(observer, cells): &mut (Observer, VisibleCells)| {
            self.footprint(*observer, cells);
        };
        if new.len() >= 4 {
            xrack_ecs::ComputeBudget::current().for_each_adaptive(&mut new, project);
        } else {
            new.iter_mut().for_each(project);
        }
        for (observer, cells) in new {
            for &(i, v) in &cells {
                let i = usize::from(i);
                brightness[i] = brightness[i].max(v);
            }
            active.insert(observer, cells);
        }
        self.footprints = active;
        if *self.light == brightness {
            return;
        }
        for (known, &light) in self.charted.iter_mut().zip(&brightness) {
            *known |= light >= 96;
        }
        self.percent = self.charted.iter().filter(|&&v| v).count() * 100 / SIZE;
        self.light = Arc::new(brightness);
    }
}

// Sorted cell IDs let us skip whole rows of an overlapping footprint.
// A reset (tree or terrain edit) bypasses this path entirely.
fn repair_light(light: &mut [u8], removed: &Footprints, retained: &Footprints) {
    let mut rows = [(W, 0usize); H];
    for observer in removed.keys() {
        let (x, y, r) = (observer.cell % W, observer.cell / W, observer.radius);
        for (start, end) in &mut rows[y.saturating_sub(r)..=(y + r).min(H - 1)] {
            *start = (*start).min(x.saturating_sub(r));
            *end = (*end).max((x + r + 1).min(W));
        }
    }
    for (y, &(start, end)) in rows.iter().enumerate() {
        if start < end {
            light[y * W + start..y * W + end].fill(0);
        }
    }
    for (observer, cells) in retained {
        let (x, y, r) = (observer.cell % W, observer.cell / W, observer.radius);
        let mut rest = &cells[..];
        let first = y.saturating_sub(r);
        for (offset, &(lo, hi)) in rows[first..=(y + r).min(H - 1)].iter().enumerate() {
            let row = first + offset;
            if lo >= hi || x + r < lo || x.saturating_sub(r) >= hi {
                continue;
            }
            let begin = row * W + lo;
            let end = row * W + hi;
            rest = &rest[rest.partition_point(|&(i, _)| usize::from(i) < begin)..];
            let n = rest.partition_point(|&(i, _)| usize::from(i) < end);
            for &(i, v) in &rest[..n] {
                let i = usize::from(i);
                light[i] = light[i].max(v);
            }
            rest = &rest[n..];
        }
    }
}

// Keep the unfiltered projection separate. A changed fog row also changes
// two output rows on either side, including rows with no movement.
#[derive(Default)]
pub(crate) struct MapCache {
    light: Option<Arc<Vec<u8>>>,
    terrain: Option<std::sync::Weak<xrack_game::terrain::Terrain>>,
    charted: Vec<bool>,
    source_rows: Vec<std::ops::RangeInclusive<usize>>,
    preserves_columns: bool,
    #[cfg(test)]
    filtered_pixels: usize,
    alpha: Vec<u8>,
    sums: Vec<u16>,
    fog: Vec<u8>,
    map: Vec<u8>,
}
impl MapCache {
    pub fn update(&mut self, vision: &Vision) -> Option<(Image, Image)> {
        let terrain = vision
            .custom
            .as_ref()
            .and_then(|(ground, _)| ground.0.as_ref())
            .map(Arc::downgrade);
        let reset = self.light.is_none()
            || match (&terrain, &self.terrain) {
                (Some(a), Some(b)) => !a.ptr_eq(b),
                (None, None) => false,
                _ => true,
            };
        if !reset
            && self
                .light
                .as_ref()
                .is_some_and(|v| Arc::ptr_eq(v, &vision.light))
        {
            return None;
        }
        let projection = vision.cartography();
        if reset {
            self.terrain = terrain;
            // Current terrain projection only shifts rows. Keep the full row
            // fallback for any future projection that also moves columns.
            self.preserves_columns = projection
                .fog_index
                .iter()
                .enumerate()
                .all(|(i, &j)| i % W == j % W);
            self.source_rows = projection
                .fog_index
                .chunks_exact(W)
                .map(|row| {
                    let (lo, hi) = row
                        .iter()
                        .fold((SIZE, 0), |(lo, hi), &j| (lo.min(j), hi.max(j)));
                    lo / W..=hi / W
                })
                .collect();
            self.map.resize(SIZE * 4, 255);
            self.fog.resize(SIZE * 4, 0);
            self.alpha.resize(SIZE, 0);
            self.sums.resize(SIZE, 0);
            for (pixel, &(_, shade)) in self.fog.chunks_exact_mut(4).zip(&projection.terrain) {
                pixel[..3].copy_from_slice(&[shade, shade + 4, shade + 9]);
            }
        }
        let mut changed = [(W, 0); H];
        for (y, span) in changed.iter_mut().enumerate() {
            let start = y * W;
            let row = start..start + W;
            if !reset && let Some(old) = &self.light {
                if old[row.clone()] == vision.light[row.clone()]
                    && self.charted[row.clone()] == vision.charted[row.clone()]
                {
                    continue;
                }
                let differs =
                    |&i: &usize| old[i] != vision.light[i] || self.charted[i] != vision.charted[i];
                let Some(first) = row.clone().find(differs) else {
                    continue;
                };
                let last = row.rev().find(differs).unwrap_or(first);
                *span = (first - start, last - start + 1);
            } else {
                *span = (0, W);
            }
            for i in start + span.0..start + span.1 {
                let shade = if vision.charted[i] {
                    0.53 + f64::from(vision.light[i]) * 0.0018
                } else {
                    0.26
                };
                let rgb = projection.terrain[i]
                    .0
                    .map(|c| (f64::from(c) * shade) as u8);
                self.map[i * 4..i * 4 + 3].copy_from_slice(&rgb);
            }
        }
        // A dirty source row can project onto several destination rows.
        // Expand each axis exactly once for the separable 5x5 box filter.
        let mut filter = [(W, 0); H];
        for (y, src) in self.source_rows.iter().enumerate() {
            let (mut lo, mut hi) = changed[src.clone()]
                .iter()
                .fold((W, 0), |(a, b), &(l, h)| (a.min(l), b.max(h)));
            if lo >= hi {
                continue;
            }
            if !self.preserves_columns {
                (lo, hi) = (0, W);
            }
            let start = y * W;
            for i in start + lo..start + hi {
                let j = projection.fog_index[i];
                let level = vision.light[j];
                let value = if vision.charted[j] || level >= 96 {
                    (255 - level) as u16 * 132 / 255
                } else {
                    211 - u16::from(level) * 128 / 96
                } as u8;
                self.alpha[i] = value;
                self.fog[4 * i + 3] = value;
            }
            let left = lo.saturating_sub(2).max(2);
            let right = (hi + 2).min(W - 2);
            for (sum, window) in self.sums[start + left..start + right]
                .iter_mut()
                .zip(self.alpha[start + left - 2..start + right + 2].windows(5))
            {
                *sum = window.iter().map(|&v| u16::from(v)).sum();
            }
            for (l, h) in &mut filter[y.saturating_sub(2)..=(y + 2).min(H - 1)] {
                *l = (*l).min(left);
                *h = (*h).max(right);
            }
        }
        #[cfg(test)]
        {
            self.filtered_pixels = 0;
        }
        for (y, &(lo, hi)) in filter.iter().enumerate().take(H - 2).skip(2) {
            if lo < hi {
                #[cfg(test)]
                {
                    self.filtered_pixels += hi - lo;
                }
                for i in y * W + lo..y * W + hi {
                    self.fog[i * 4 + 3] = ((self.sums[i - 2 * W]
                        + self.sums[i - W]
                        + self.sums[i]
                        + self.sums[i + W]
                        + self.sums[i + 2 * W])
                        / 25) as u8;
                }
            }
        }
        self.light = Some(vision.light.clone());
        self.charted.clone_from(&vision.charted);
        Some((image(self.fog.clone()), image(self.map.clone())))
    }
}

#[cfg(test)]
impl Vision {
    fn reference_pixels(&self) -> (Vec<u8>, Vec<u8>) {
        let map_data = self.cartography();
        let mut fog = Vec::with_capacity(SIZE * 4);
        let mut map = Vec::with_capacity(SIZE * 4);
        for (i, &level) in self.light.iter().enumerate() {
            let (color, shadow) = map_data.terrain[i];
            let shade = if self.charted[i] {
                0.53 + f64::from(level) * 0.0018
            } else {
                0.26
            };
            // Map pixels are top down. The veil follows the projected slope.
            let j = map_data.fog_index[i];
            let level = self.light[j];
            let alpha = if self.charted[j] || level >= 96 {
                (255 - level) as u16 * 132 / 255
            } else {
                211 - u16::from(level) * 128 / 96
            };
            fog.extend_from_slice(&[shadow, shadow + 4, shadow + 9, alpha as u8]);

            map.extend(color.map(|c| (f64::from(c) * shade) as u8));
            map.push(255);
        }
        // Feather only the overlay. Picking, attacks and the minimap all
        // keep the same unfiltered line-of-sight threshold.
        let mut row = vec![0u16; SIZE];
        for i in 2..SIZE - 2 {
            if (2..W - 2).contains(&(i % W)) {
                row[i] = (i - 2..=i + 2).map(|j| u16::from(fog[j * 4 + 3])).sum();
            } else {
                row[i] = u16::from(fog[i * 4 + 3]) * 5;
            }
        }
        for i in W * 2..SIZE - W * 2 {
            if (2..W - 2).contains(&(i % W)) {
                fog[i * 4 + 3] =
                    ((row[i - W * 2] + row[i - W] + row[i] + row[i + W] + row[i + W * 2]) / 25)
                        as u8;
            }
        }
        (fog, map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::Battle;
    use crate::terrain::projected_z;

    #[test]
    fn incremental_fog_matches_full_projection_across_edges_and_terrain_changes() {
        let mut cache = MapCache::default();
        let mut v = Vision::default();
        for i in [0, 1, W - 1, 2 * W + 2, 12345, SIZE - W - 3, SIZE - 1, 12345] {
            Arc::make_mut(&mut v.light)[i] ^= 160;
            v.charted[i] = true;
            assert!(cache.update(&v).is_some());
            let (fog, map) = v.reference_pixels();
            assert!(cache.fog == fog && cache.map == map);
        }
        assert!(cache.filtered_pixels > 0 && cache.filtered_pixels < SIZE / 8);
        let ground = crate::terrain::Ground(Some(Arc::new(crate::terrain::initial().unwrap())));
        v.use_ground(&ground);
        assert!(cache.update(&v).is_some());
        let (fog, map) = v.reference_pixels();
        assert!(cache.fog == fog && cache.map == map);
        assert!(cache.update(&v).is_none());
        for step in 0..27 {
            let light = Arc::make_mut(&mut v.light);
            for i in [step, W * 4 + step * 3, SIZE - 1 - step, W * 80 + step] {
                light[i] ^= 173;
                v.charted[i] = !v.charted[i];
            }
            assert!(cache.update(&v).is_some());
            let (fog, map) = v.reference_pixels();
            assert!(cache.fog == fog && cache.map == map, "step {step}");
        }
    }

    #[test]
    fn map_projection_is_cached_until_visibility_changes_or_the_match_restarts() {
        let mut cache = MapCache::default();
        let game = Battle::seeded(44);
        assert!(cache.update(&game.blue.vision).is_some());
        assert!(cache.update(&game.blue.vision).is_none());
        drop(game);
        let restarted = Battle::seeded(44);
        assert!(cache.update(&restarted.blue.vision).is_some());
    }
    #[test]
    fn elevation_changes_visibility_and_targeting_round_trips_on_slopes() {
        let mut v = Vision::default();
        let game = Battle::seeded(42);
        let mut scout = game.hero().unwrap();
        let summit = Pos(-24.2, -10.8);
        let foot = Pos(-24.2, -5.3);
        scout.pos = foot;
        v.update(&[scout], &[], [0; 3], 0.);
        assert!(!v.sees(summit));
        scout.pos = summit;
        v.update(&[scout], &[], [0; 3], 0.);
        assert!(v.sees(foot));
        assert!(v.sees(Pos(-24.2, -1.6)));
        for camp in game.wilds.camps {
            for step in -24..=24 {
                let p = Pos(camp.pos.0, camp.pos.1 + f64::from(step) * 0.18);
                assert!(unproject(Pos(p.0, projected_z(p))).dist(p) < 1e-5);
            }
        }
    }

    #[test]
    fn night_contracts_mobile_sight_but_towers_keep_their_range() {
        let game = Battle::seeded(7);
        let mut vision = Vision::default();
        let mut scout = game.hero().unwrap();
        let edge = Pos(scout.pos.0 + 7., scout.pos.1);
        vision.update(&[scout], &[], [0; 3], 0.);
        assert!(vision.sees(edge));
        vision.update(&[scout], &[], [0; 3], 1.);
        assert!(!vision.sees(edge) && vision.explored(edge));
        scout.kind = Kind::Tower;
        vision.update(&[scout], &[], [0; 3], 1.);
        assert!(vision.sees(edge));
    }

    #[test]
    fn flat_spans_match_rays_at_map_edges_and_after_occluder_changes() {
        fn compare(v: &Vision) {
            // Mark every block occupied to force the precise height test.
            let mut reference = v.clone();
            reference.sight.0.fill(u64::MAX);
            let mut fast = Vec::new();
            let mut exact = Vec::new();
            for cell in [
                0,
                W - 1,
                SIZE - 1,
                Vision::index(Pos(-9., 0.)),
                Vision::index(Pos(-24., -11.)),
                Vision::index(Pos(1., 2.)),
            ] {
                for raised in [false, true] {
                    let source = Observer {
                        cell,
                        radius: 38,
                        raised,
                    };
                    v.footprint(source, &mut fast);
                    reference.footprint(source, &mut exact);
                    assert!(!fast.is_empty());
                    assert!(fast == exact, "cell={cell}, raised={raised}");
                    assert!(fast.iter().any(|&(i, _)| usize::from(i) == cell));
                }
            }
        }

        let game = Battle::seeded(7);
        let mut scout = game.hero().unwrap();
        scout.pos = Pos(-9., 0.);
        let tree = Body {
            pos: Pos(-6., 0.),
            kind: Kind::Wood,
            ..scout
        };
        let mut vision = Vision::default();
        vision.update(&[scout], &[], [0; 3], 0.);
        compare(&vision);
        vision.update(&[scout, tree], &[], [0; 3], 0.);
        compare(&vision);
        let ground = crate::terrain::Ground(Some(Arc::new(crate::terrain::initial().unwrap())));
        vision.use_ground(&ground);
        compare(&vision);
        vision.update(&[scout], &[], [0; 3], 0.);
        compare(&vision);
    }

    #[test]
    fn sparse_visibility_matches_full_rebuild_with_overlapping_moving_groups() {
        let game = Battle::seeded(7);
        let scout = game.hero().unwrap();
        let mut incremental = Vision::default();
        let mut reference = Vision::default();
        let mut bodies: Vec<_> = (0..18)
            .map(|i| Body {
                pos: Pos((i % 6) as f64 * 5. - 17., (i / 6) as f64 * 4. - 6.),
                ..scout
            })
            .collect();
        for tick in 0..20 {
            bodies[0].pos = Pos(-30. + tick as f64 * 3., -17.);
            bodies[2].pos = bodies[3].pos;
            if tick == 8 {
                bodies.truncate(10);
            }
            if tick == 14 {
                bodies.clear();
            }
            let night = if tick > 10 { 1. } else { 0. };
            reference.footprints.clear();
            reference.update(&bodies, &[], [0; 3], night);
            incremental.update(&bodies, &[], [0; 3], night);
            assert!(reference.light == incremental.light, "tick {tick}");
            assert!(reference.charted == incremental.charted);
            assert_eq!(reference.percent, incremental.percent);
            if bodies.is_empty() {
                break;
            }
        }
    }
    #[test]
    fn chopping_a_tree_reopens_sight_without_moving_the_observer() {
        let game = Battle::seeded(7);
        let mut v = Vision::default();
        let mut scout = game.hero().unwrap();
        scout.pos = Pos(-9., 0.);
        let tree = Body {
            pos: Pos(-6., 0.),
            kind: Kind::Wood,
            ..scout
        };
        let target = Pos(-3., 0.);
        v.update(&[scout, tree], &[], [0; 3], 0.);
        assert!(v.sees(tree.pos));
        assert!(!v.sees(target) && !v.line(scout.pos, target, false));
        v.update(&[scout], &[], [0; 3], 0.);
        assert!(v.sees(target));
        v.update(&[scout, tree], &[], [0; 3], 0.);
        assert!(!v.sees(target) && v.explored(target));
    }
}

impl Vision {
    /// Strategic preview from the starting layout. Never render live hidden
    /// opponents into the setup screen when it is opened during a match.
    pub fn briefing(&self, bodies: &[Body]) -> Image {
        let mut pixels = Vec::with_capacity(SIZE * 4);
        for (i, (color, _)) in self.cartography().terrain.iter().enumerate() {
            let mut c = *color;
            if self.canopy[i] {
                c = [32, 65, 46];
            }
            pixels.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
        for b in bodies {
            let (radius, rgb): (usize, [u8; 3]) = match b.kind {
                Kind::Mine => (3, [255, 206, 66]),
                Kind::Keep => (5, [97, 204, 255]),
                Kind::Citadel => (5, [246, 88, 69]),
                _ => continue,
            };
            let i = Self::index(b.pos);
            for d in 0..=2 * radius {
                for e in 0..=2 * radius {
                    let dist = d.abs_diff(radius) + e.abs_diff(radius);
                    if dist <= radius {
                        let j = 4 * (i + (d + e * W) - radius * (1 + W));
                        pixels[j..j + 3].copy_from_slice(if dist == radius {
                            &[20, 20, 20]
                        } else {
                            &rgb
                        });
                    }
                }
            }
        }
        image(pixels)
    }
}

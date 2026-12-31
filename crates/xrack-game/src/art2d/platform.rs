//! Contact geometry uses Y-down canvas coordinates. Convert only at the
//! boundary to simulation units. A moving support follows the same timeline
//! as its drawn tile, collision field and shadow.
use super::*;
use crate::navigation::NavGrid;
use crate::vfx;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Platform {
    pub one_way: bool,
    /// Displacement from origin to the other end of a smooth round trip.
    pub travel: Point,
    pub period_ms: u32,
    pub phase_ms: u32,
    pub conveyor: f32,
}
impl Default for Platform {
    fn default() -> Self {
        Self {
            one_way: false,
            travel: [0.; 2],
            period_ms: 2000,
            phase_ms: 0,
            conveyor: 0.,
        }
    }
}
impl Platform {
    pub fn validate(self) -> Result<()> {
        require(
            valid(self.travel)
                && self.conveyor.is_finite()
                && self.conveyor.abs() <= 1e5
                && (2..=86_400_000).contains(&self.period_ms),
            "Invalid platform period or displacement",
        )
    }
    pub fn offset(self, ms: u64) -> Point {
        let period = u64::from(self.period_ms.max(1));
        let tick = (ms % period + u64::from(self.phase_ms)) % period;
        let progress = 0.5 - 0.5 * (std::f32::consts::TAU * (tick as f32 / period as f32)).cos();
        mul(self.travel, progress)
    }
    pub fn carry(self, prev: u64, now: u64) -> Point {
        let mut d = sub(self.offset(now), self.offset(prev));
        d[0] += self.conveyor * now.saturating_sub(prev) as f32 / 1000.;
        d
    }
}
impl TileInfo {
    pub fn displacement(&self, ms: u64) -> Point {
        self.platform.map_or([0.; 2], |p| p.offset(ms))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Support {
    pub cell: Cell,
    pub tile: u32,
    pub point: Point,
    pub normal: Point,
    pub one_way: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Feet {
    pub previous: Point,
    pub desired: Point,
    pub half_width: f32,
    pub drop: bool,
    /// Ignore the support just left until both feet are below it.
    pub ignored_y: Option<f32>,
    pub max_slope: f32,
    pub grounded: bool,
}
impl Feet {
    pub fn at(previous: Point, desired: Point, half_width: f32) -> Self {
        Self {
            previous,
            desired,
            half_width,
            drop: false,
            ignored_y: None,
            max_slope: 1.,
            grounded: false,
        }
    }
}
impl Layout {
    pub fn coverage(
        self,
        palette: &BTreeMap<u32, TileInfo>,
        mut bounds: [Point; 2],
    ) -> Result<[Cell; 2]> {
        let initial = bounds;
        for meta in palette.values() {
            let reach = meta.platform.map_or([0.; 2], |p| p.travel);
            for i in 0..2 {
                let spill = meta.offset[i].abs()
                    + meta
                        .extent
                        .map_or(0., |v| (v[i] - self.size[i]).max(0.) * 0.5);
                bounds[0][i] = bounds[0][i].min(initial[0][i] - reach[i].max(0.) - spill);
                bounds[1][i] = bounds[1][i].max(initial[1][i] - reach[i].min(0.) + spill);
            }
        }
        self.window(bounds)
    }
}
impl WorldMap {
    pub fn coverage(&self, bounds: [Point; 2]) -> Result<[Cell; 2]> {
        self.layout.coverage(&self.palette, bounds)
    }
    pub fn carry(&self, layer: i32, support: Support, previous: u64, now: u64) -> Point {
        self.get(layer, support.cell)
            .filter(|t| t.id == support.tile)
            .and_then(|t| self.palette.get(&t.id))
            .filter(|meta| meta.solid)
            .and_then(|meta| meta.platform)
            .map_or([0.; 2], |p| p.carry(previous, now))
    }

    /// Sample both feet against upward-facing edges. Moving surfaces are
    /// compared in relative coordinates to avoid tunnelling on a lift.
    pub fn landing(
        &self,
        layer: i32,
        feet: Feet,
        previous_ms: u64,
        now_ms: u64,
    ) -> Result<Option<Support>> {
        require(
            valid(feet.previous)
                && valid(feet.desired)
                && previous_ms <= now_ms
                && (0.0..=100000.).contains(&feet.half_width)
                && (0.0..=10.).contains(&feet.max_slope)
                && feet.ignored_y.is_none_or(f32::is_finite),
            "Invalid platform sweep",
        )?;
        let mut result: Option<Support> = None;
        let width = feet.half_width;
        let snap = if feet.grounded {
            (feet.desired[0] - feet.previous[0]).abs() * feet.max_slope + 0.25
        } else {
            0.1
        };
        let window = self.coverage([
            [
                feet.desired[0] - width - 1.,
                feet.previous[1].min(feet.desired[1]) - snap - 1.,
            ],
            [
                feet.desired[0] + width + 1.,
                feet.previous[1].max(feet.desired[1]) + snap + 1.,
            ],
        ])?;
        self.visit(layer, window, |cell, tile, meta| {
            if !meta.solid {
                return;
            }
            let one_way = meta.platform.is_some_and(|p| p.one_way);
            if one_way && feet.drop {
                return;
            }
            let now = meta.displacement(now_ms);
            let delta = sub(now, meta.displacement(previous_ms));
            for poly in self.shapes(cell, tile, meta) {
                let clockwise = poly.signed_area() > 0.;
                for (mut a, mut b) in poly.edges() {
                    if !clockwise {
                        std::mem::swap(&mut a, &mut b);
                    }
                    a = add(a, now);
                    b = add(b, now);
                    let [dx, dy] = sub(b, a);
                    if dx <= 1e-5 || dy.abs() > dx * feet.max_slope + 1e-6 {
                        continue;
                    }
                    let slope = dy / dx;
                    for x in [feet.desired[0] - width, feet.desired[0] + width] {
                        if x < a[0] || x >= b[0] {
                            continue;
                        }
                        let y = a[1] + (x - a[0]) * slope;
                        if feet.ignored_y.is_some_and(|v| (v - y).abs() < 0.5)
                            || result.is_some_and(|f| f.point[1] <= y)
                        {
                            continue;
                        }
                        let tolerance = if feet.grounded && dy != 0. { snap } else { 0.2 };
                        if feet.previous[1] > y - delta[1] + tolerance || feet.desired[1] < y - snap
                        {
                            continue;
                        }
                        if !feet.grounded && feet.desired[1] - feet.previous[1] < delta[1] - 0.0001
                        {
                            continue;
                        }
                        result = Some(Support {
                            cell,
                            tile: tile.id,
                            point: [x, y],
                            normal: norm([dy, -dx]),
                            one_way,
                        });
                    }
                }
            }
        })?;
        Ok(result)
    }
}

/// All dependent fields are derived before publication. Failed edits leave
/// the previous map and contact data available to the running scene.
pub struct ContactFrame {
    pub collisions: Boundary,
    pub occlusion: Vec<Occluder>,
    pub one_way: Vec<Occluder>,
    pub bounds: [Point; 2],
    pub ms: u64,
}
impl WorldIndex {
    pub fn contacts(&self, map: &WorldMap, bounds: [Point; 2], ms: u64) -> Result<ContactFrame> {
        let center = mul(add(bounds[0], bounds[1]), 0.5);
        let mut walls = vec![];
        let mut occlusion = vec![];
        let mut one_way = vec![];
        for layer in self.layers.iter().filter(|l| l.visible) {
            occlusion.extend_from_slice(self.boundary_at(map, layer, bounds, true, ms)?.edges());
            let collision = self.boundary_at(map, layer, bounds, false, ms)?;
            walls.extend(collision.edges().iter().map(|e| (e.a, e.b)));
            let transform = layer.translation(center);
            let window = map.coverage(bounds.map(|v| sub(v, transform)))?;
            map.visit(layer.key, window, |cell, tile, meta| {
                if !meta.solid || !meta.platform.is_some_and(|p| p.one_way) {
                    return;
                }
                let offset = add(transform, meta.displacement(ms));
                for poly in map.shapes(cell, tile, meta) {
                    let cw = poly.signed_area() > 0.;
                    for (a, b) in poly.edges() {
                        let (a, b) = if cw { (a, b) } else { (b, a) };
                        if a[0] < b[0] {
                            one_way.push(Occluder::line(add(a, offset), add(b, offset)));
                        }
                    }
                }
            })?;
        }
        Ok(ContactFrame {
            bounds,
            ms,
            collisions: Boundary::new(walls)?,
            occlusion,
            one_way,
        })
    }
}
impl ContactFrame {
    pub fn navigation(&self, step: f32, radius: f32) -> Result<NavGrid> {
        require(
            step > 0. && step.is_finite() && radius.is_finite() && radius >= 0.,
            "Invalid navigation sampling",
        )?;
        let [lo, hi] = self.bounds;
        let size = sub(hi, lo).map(|v| (v / step).ceil() as usize);
        let mut nav = NavGrid::new(lo.map(f64::from), size, step.into())
            .ok_or("Invalid navigation dimensions")?;
        require(
            size[0]
                .saturating_mul(size[1])
                .saturating_mul(self.collisions.edges().len())
                <= 128_000_000,
            "Reduce the navigation window",
        )?;
        for y in 0..size[1] {
            for x in 0..size[0] {
                let at = add(lo, mul([x as f32, y as f32], step));
                if self.collisions.distance(at) <= radius {
                    nav.block_disc(at.map(f64::from), f64::from(step) * 0.25);
                }
            }
        }
        Ok(nav)
    }
    pub fn particles(&self, step: f32, depth: f32) -> Result<vfx::Scene> {
        require(step.is_finite() && step > 0., "Invalid particle spacing")?;
        let mut shapes = vec![];
        if !self.collisions.edges().is_empty() {
            let [lo, hi] = self.bounds;
            let [w, h] = sub(hi, lo).map(|d| ((d / step).ceil() as u32).saturating_add(1));
            let grid = vfx::Grid {
                origin: [lo[0], lo[1], 0.],
                size: [w, h, 1],
                step: [step; 3],
            };
            shapes.push(vfx::Collider::Distance(
                self.collisions.distance_field(grid, depth)?,
            ));
        }
        vfx::Scene::new(shapes)
    }
}

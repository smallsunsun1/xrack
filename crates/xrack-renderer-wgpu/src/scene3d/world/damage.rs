//! Sparse invalidation for the GPU occupancy grids. One bit represents a
//! brick of at most 8x8x8 cells. Separate old/new footprints avoid filling long travel paths.
use super::*;

pub(super) const WORDS: usize = 512;
pub(super) fn edges(size: [u32; 3]) -> [u32; 3] {
    size.map(|n| n.div_ceil(16).next_power_of_two())
}
const MAX_BOUNDS: usize = 256;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    min: Float3,
    max: Float3,
}
impl Bounds {
    pub fn corners(corners: [[f32; 3]; 8]) -> Self {
        let mut out = Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        };
        for point in corners {
            for (i, v) in point.into_iter().enumerate() {
                out.min[i] = out.min[i].min(v);
                out.max[i] = out.max[i].max(v);
            }
        }
        out
    }
}
#[derive(Clone, Default)]
pub(super) struct Damage {
    areas: Vec<Bounds>,
    full: bool,
}
impl Damage {
    pub fn invalidate(&mut self) {
        self.full = true;
        self.areas.clear();
    }

    pub fn actor(&mut self, actor: Actor, binding: Instance) {
        if !binding.voxelize || self.full {
            return;
        }
        let r = actor.radius * actor.scale;
        self.add(Bounds {
            min: actor.position.map(|p| p - r),
            max: actor.position.map(|p| p + r),
        });
    }
    pub fn add(&mut self, area: Bounds) {
        if self.full {
            return;
        }
        if self.areas.len() >= MAX_BOUNDS || !finite(area.min) || !finite(area.max) {
            self.full = true;
            self.areas.clear();
        } else {
            self.areas.push(area);
        }
    }
    pub fn animate(&mut self, batch: &Batch, frame: &Frame, bindings: &[Instance], count: usize) {
        if count > MAX_BOUNDS {
            self.full = true;
        }
        if !self.full && count != 0 {
            for (&a, &b) in frame.actors.iter().zip(bindings) {
                if b.voxelize && batch.moving(&a) {
                    self.actor(a, b);
                }
            }
        }
    }
    pub fn plan(&self, v: Volume, grids: &[[f32; 4]; 4], levels: u8, shifted: u8) -> Repair {
        let mut result = Repair::default();
        let edge = edges(v.size);
        let total = v.size.iter().product::<u32>();
        let tile_count = (0..3)
            .map(|axis| v.size[axis].div_ceil(edge[axis]))
            .product::<u32>();
        for (level, grid) in grids.iter().enumerate().take(usize::from(levels)) {
            let bit = 1u8 << level;
            let start = result.jobs.len();
            let mut cells = 0;
            if !self.full && shifted & bit == 0 {
                for a in &self.areas {
                    let mut low = [0; 3];
                    let mut high = [0; 3];
                    for axis in 0..3 {
                        let cell =
                            |n: f32| (f64::from(n) - f64::from(grid[axis])) / f64::from(grid[3]);
                        // Include boundary contact and a conservative rounding margin.
                        low[axis] = ((cell(a.min[axis]) - 0.501).ceil() as u32) / edge[axis];
                        high[axis] = (((cell(a.max[axis]) + 1.501).floor() as u32)
                            .min(v.size[axis]))
                        .div_ceil(edge[axis]);
                    }
                    for z in low[2]..high[2] {
                        for y in low[1]..high[1] {
                            for x in low[0]..high[0] {
                                let key = ((level as u32) << 12) | (z << 8) | (y << 4) | x;
                                let word = &mut result.bits[key as usize / 32];
                                let flag = 1u32 << (key % 32);
                                if *word & flag == 0 {
                                    *word |= flag;
                                    result.jobs.push(key);
                                    cells += (0..3)
                                        .map(|i| (v.size[i] - [x, y, z][i] * edge[i]).min(edge[i]))
                                        .product::<u32>();
                                }
                            }
                        }
                    }
                    if (result.jobs.len() - start) as u32 * 2 >= tile_count {
                        break;
                    }
                }
            }
            if self.full
                || shifted & bit != 0
                || (result.jobs.len() - start) as u32 * 2 >= tile_count
            {
                result.jobs.truncate(start);
                result.layers |= bit;
                result.cells += total;
            } else if cells > 0 {
                result.layers |= bit;
                result.partial |= bit;
                result.cells += cells;
            }
        }
        result
    }
}
pub(super) struct Repair {
    pub layers: u8,
    pub partial: u8,
    pub cells: u32,
    pub bits: [u32; WORDS],
    pub jobs: Vec<u32>,
}
impl Default for Repair {
    fn default() -> Self {
        Self {
            layers: 0,
            partial: 0,
            cells: 0,
            bits: [0; WORDS],
            jobs: vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distant_updates_do_not_rebuild_the_corridor() {
        let v = Volume {
            size: [65, 19, 17],
            spacing: 1.,
            origin: [0.; 3],
            bounces: 2,
            reflectance: 0.7,
        };
        let grids = scene::grids(v, None);
        let mut damage = Damage::default();
        for x in [2., 2., 64., 140.] {
            damage.actor(
                Actor {
                    position: [x, 0., 0.],
                    radius: 0.1,
                    ..Default::default()
                },
                Instance::default(),
            );
        }
        let plan = damage.plan(v, &grids, 2, 2);
        assert_eq!((plan.partial, plan.layers), (1, 3));
        assert_eq!(plan.jobs, [0, 8]);
        assert_eq!(plan.cells, 32 + 4 + 65 * 19 * 17);
    }
}

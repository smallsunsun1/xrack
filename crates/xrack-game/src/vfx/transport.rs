//! Optional midpoint tracing, bounded MacCormack transport, molecular
//! mixing and a soft outflow band. The pressure step is separate.
use super::medium::{cell, sample, side};
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Advection {
    #[default]
    Euler,
    Midpoint,
    MacCormack,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Transport {
    pub method: Advection,
    pub substeps: u32,
    /// Kinematic viscosity and scalar diffusivity in distance²/s.
    pub viscosity: f32,
    pub diffusivity: f32,
    /// Target divergence per unit fuel consumed per second.
    pub expansion: f32,
    /// Absorb smoke, fuel and heat in the outer two cell layers (1/s).
    pub edge_loss: f32,
}
impl Default for Transport {
    fn default() -> Self {
        Self {
            method: Advection::Euler,
            substeps: 1,
            viscosity: 0.,
            diffusivity: 0.,
            expansion: 0.,
            edge_loss: 0.,
        }
    }
}
impl Transport {
    pub(super) fn valid(&self) -> bool {
        (1..=8).contains(&self.substeps)
            && (0.0..=16.).contains(&self.expansion)
            && [self.viscosity, self.diffusivity, self.edge_loss]
                .into_iter()
                .all(|v| (0.0..=4096.).contains(&v))
    }
}
impl FlowPlan {
    /// Curl and predictor arrays share one GPU binding.
    pub fn auxiliary_bytes(&self) -> u64 {
        let curl = if self.medium.confinement > 0. { 16 } else { 0 };
        let predicted = if self.medium.transport.method == Advection::MacCormack {
            32
        } else {
            0
        };
        (self.cells as u64 * (curl + predicted)).max(16)
    }
}
impl Voxel {
    fn vector(self) -> [f32; 6] {
        let [x, y, z] = self.velocity;
        [x, y, z, self.density, self.heat, self.fuel]
    }
    fn unpack([x, y, z, density, heat, fuel]: [f32; 6]) -> Self {
        Self {
            velocity: [x, y, z],
            density,
            heat,
            fuel,
            burn: 0.,
        }
    }
    pub(super) fn edge(&mut self, g: &Grid, i: usize, loss: f32) {
        if loss == 0. {
            return;
        }
        let mut edge = 2;
        let mut at = i as u32;
        for n in g.size {
            let k = at % n;
            if n > 3 {
                edge = edge.min(k.min(n - k - 1));
            }
            at /= n;
        }
        let gain = 1. / (1. + loss * (1. - 0.5 * edge as f32));
        self.heat *= gain;
        self.fuel *= gain;
        self.density *= gain;
    }
}
impl Flow {
    fn trace(&self, g: &Grid, i: usize, dt: f32, method: Advection) -> V3 {
        let p = g.point(i);
        let v = self.cells[i].velocity;
        if method == Advection::Euler {
            return sub(p, scale(v, dt));
        }
        let mid = sub(p, scale(v, 0.5 * dt));
        if cell(g, mid).is_some_and(|k| self.solid[k] != 0) {
            return p;
        }
        let back = sub(p, scale(sample(g, &self.cells, mid).velocity, dt));
        if cell(g, back).is_some_and(|k| self.solid[k] != 0) {
            return p;
        }
        back
    }
    pub(super) fn predict(&mut self, g: &Grid, dt: f32) {
        for i in 0..self.cells.len() {
            self.predicted[i] = if self.solid[i] != 0 {
                Voxel::default()
            } else {
                sample(g, &self.cells, self.trace(g, i, dt, Advection::MacCormack))
            };
        }
    }
    pub(super) fn carried(&self, g: &Grid, i: usize, dt: f32, t: Transport) -> Voxel {
        let back = self.trace(g, i, dt, t.method);
        let mut result = if t.method == Advection::MacCormack {
            let forward = self.trace(g, i, -dt, t.method);
            let returned = sample(g, &self.predicted, forward).vector();
            let advected = self.predicted[i].vector();
            let src = self.cells[i].vector();
            let mut min = [f32::INFINITY; 6];
            let mut max = [f32::NEG_INFINITY; 6];
            for (k, _) in g.corners(back) {
                let v = self.cells[k].vector();
                for a in 0..6 {
                    min[a] = min[a].min(v[a]);
                    max[a] = max[a].max(v[a]);
                }
            }
            Voxel::unpack(std::array::from_fn(|a| {
                (advected[a] + 0.5 * (src[a] - returned[a])).clamp(min[a], max[a])
            }))
        } else {
            sample(g, &self.cells, back)
        };
        if t.viscosity > 0. || t.diffusivity > 0. {
            // One diagonally damped diffusion sweep. Positive coefficients
            // keep the stencil bounded for non-square cells and large dt.
            let mut total = 0.;
            let mut sum = Voxel::default();
            for axis in 0..3 {
                let a = dt / (g.step[axis] * g.step[axis]);
                for sign in [false, true] {
                    if let Some(n) = side(g, &self.solid, i, axis, sign) {
                        sum.accumulate(self.cells[n], a);
                        total += a;
                    }
                }
            }
            let v = result.vector();
            let s = sum.vector();
            result = Voxel::unpack(std::array::from_fn(|k| {
                let a = if k < 3 { t.viscosity } else { t.diffusivity };
                (v[k] + a * s[k]) / (1. + total * a)
            }));
        }
        result
    }
}

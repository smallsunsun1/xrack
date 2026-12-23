use super::*;
pub(super) const STEP_SECONDS: f32 = 1. / 120.;
pub(super) const BYTES: u64 = 16 + 16 * 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Force {
    Wind(Float3),
    Attract {
        center: Float3,
        strength: f32,
        radius: f32,
    },
    Vortex {
        center: Float3,
        strength: f32,
        radius: f32,
    },
    Drag(f32),
    SpeedLimit(f32),
}
#[derive(Clone, Default, PartialEq)]
pub struct ParticleProgram(Rc<[Force]>);
impl ParticleProgram {
    pub fn compile(ops: &[Force]) -> Result<Self, String> {
        let value = |v: f32| v.is_finite() && v.abs() <= 1e6;
        if ops.len() > 16
            || !ops.iter().all(|&op| match op {
                Force::Wind(v) => v.into_iter().all(value),
                Force::Vortex {
                    center,
                    strength,
                    radius,
                }
                | Force::Attract {
                    center,
                    strength,
                    radius,
                } => {
                    center.into_iter().all(value) && value(strength) && value(radius) && radius > 0.
                }
                Force::Drag(v) | Force::SpeedLimit(v) => value(v) && v >= 0.,
            })
        {
            return Err("invalid GPU particle program".into());
        }
        let active = ops.iter().copied().filter(|op| match op {
            Force::Wind(w) => *w != [0.; 3],
            Force::Drag(d) => *d != 0.,
            Force::Attract { strength, .. } | Force::Vortex { strength, .. } => *strength != 0.,
            Force::SpeedLimit(_) => true,
        });
        Ok(Self(active.collect()))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(super) fn is_linear(&self) -> bool {
        self.0
            .iter()
            .all(|op| matches!(op, Force::Wind(_) | Force::Drag(_)))
    }
    pub(super) fn kernel(&self) -> &'static str {
        if self.is_linear() {
            "simulate_linear"
        } else {
            "simulate"
        }
    }
    pub(super) fn pack(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(BYTES as usize);
        gpu::words(&mut bytes, [self.0.len() as u32, 0, 0, 0]);
        for &op in &*self.0 {
            let (code, p, a, b) = match op {
                Force::Wind(v) => (0., v, 0., 0.),
                Force::Attract {
                    center,
                    strength,
                    radius,
                } => (1., center, strength, radius),
                Force::Vortex {
                    center,
                    strength,
                    radius,
                } => (2., center, strength, radius),
                Force::Drag(v) => (3., [0.; 3], v, 0.),
                Force::SpeedLimit(v) => (4., [0.; 3], v, 0.),
            };
            gpu::xyz(&mut bytes, p, code);
            let extra = match op {
                Force::Wind([x, y, z]) => {
                    [x * STEP_SECONDS, y * STEP_SECONDS, z * STEP_SECONDS, 0.]
                }
                Force::Drag(d) => [d, 0., (-d * STEP_SECONDS).exp(), 0.],
                _ => [a, b, 0., 0.],
            };
            gpu::floats(&mut bytes, extra);
        }
        bytes.resize(BYTES as usize, 0);
        bytes
    }
}
impl GpuWorld {
    /// Swap the simulation program without resetting any particle positions.
    pub fn set_particle_program(&self, program: ParticleProgram) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive particle program change")?;
        if state.catalog.scene.particles.is_none() {
            return Err("missing particle system".into());
        }
        if state.catalog.program != program {
            state.catalog.program = program;
            drop(state);
            self.registration.invalidate();
        }
        Ok(())
    }
}

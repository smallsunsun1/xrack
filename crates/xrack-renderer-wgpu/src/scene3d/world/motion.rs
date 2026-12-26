//! Time-based instancing for decorative, non-voxelized batches. The CPU
//! remains authoritative for the rest transform and gameplay queries.
use super::{Float3, GpuWorld, finite};

/// A translation in world units, phase in radians and angular speed in rad/s.
#[derive(Clone, Copy, Debug, Default)]
pub struct MotionWave {
    pub sine: Float3,
    pub cosine: Float3,
    pub phase: f32,
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ResidentMotion {
    pub waves: [MotionWave; 2],
}

impl ResidentMotion {
    pub fn valid(&self) -> bool {
        self.waves.iter().all(|w| {
            finite(w.sine) && finite(w.cosine) && w.phase.is_finite() && w.speed.is_finite()
        })
    }
    /// CPU reference for tools, validation and hosts without a compute path.
    pub fn offset(&self, seconds: f32) -> Float3 {
        let mut delta = [0.; 3];
        for wave in self.waves {
            let (s, c) = (wave.phase + seconds * wave.speed).sin_cos();
            for (i, v) in delta.iter_mut().enumerate() {
                *v += s * wave.sine[i] + c * wave.cosine[i];
            }
        }
        delta
    }
}

impl GpuWorld {
    /// Install one immutable track per physical slot before the first submit.
    /// Reusing a slot also reuses its track. Keep slot order stable if motion
    /// has a semantic identity. The GPU applies offsets before classification.
    pub fn with_resident_motion(self, tracks: Vec<ResidentMotion>) -> Result<Self, String> {
        {
            let mut state = self
                .state
                .try_borrow_mut()
                .map_err(|_| "recursive motion configuration")?;
            if state.gpu.is_some()
                || !state.frame.actors.is_empty()
                || state.catalog.scene.voxelize
                || tracks.len() != state.batch.capacity as usize
                || tracks.iter().any(|p| !p.valid())
            {
                return Err("Resident motion requires one finite track per slot on a fresh, non-voxelized batch".into());
            }
            state.catalog.motion = tracks;
        }
        Ok(self)
    }
}

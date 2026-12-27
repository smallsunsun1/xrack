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
                || !state.catalog.segments.is_empty()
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

/// Two world-space offsets relative to the actor's rest position and two
/// absolute XYZW rotations. The clock is clamped to the specified interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RootSegment {
    pub offsets: [Float3; 2],
    pub rotations: [super::Quaternion; 2],
    pub seconds: [f32; 2],
}
impl Default for RootSegment {
    fn default() -> Self {
        Self {
            offsets: [[0.; 3]; 2],
            rotations: [[0., 0., 0., 1.]; 2],
            seconds: [0., 1.],
        }
    }
}
impl RootSegment {
    fn valid(&self) -> bool {
        let [start, end] = self.seconds;
        let width = end - start;
        width.is_normal()
            && width > 0.
            && self.offsets.into_iter().all(finite)
            && self.rotations.into_iter().all(super::quaternion)
            && (0..3).all(|k| (self.offsets[1][k] - self.offsets[0][k]).is_finite())
    }
    pub(super) fn pack(self, out: &mut Vec<u8>) {
        for i in 0..2 {
            super::gpu::xyz(out, self.offsets[i], self.seconds[i]);
            super::gpu::floats(out, self.rotations[i]);
        }
    }
}

impl GpuWorld {
    /// Reserve one segment for each physical slot before publishing actors.
    /// Static rows should supply equal endpoints. Slot reuse retains the track.
    pub fn with_root_segments(self, segments: Vec<RootSegment>) -> Result<Self, String> {
        {
            let mut s = self
                .state
                .try_borrow_mut()
                .map_err(|_| "recursive segment installation")?;
            if s.gpu.is_some()
                || !s.frame.actors.is_empty()
                || s.catalog.scene.voxelize
                || !s.catalog.motion.is_empty()
                || segments.len() != s.batch.capacity as usize
                || !segments.iter().all(RootSegment::valid)
            {
                return Err(
                    "expected a fresh non-voxelized batch and one valid segment per slot".into(),
                );
            }
            s.catalog.segments = segments;
        }
        Ok(self)
    }

    /// Validate the complete edit before publishing any slot. The next render
    /// uploads only the edited spans, even for a seek at the same clock time.
    pub fn update_root_segments(&self, edits: &[(usize, RootSegment)]) -> Result<usize, String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive segment update")?;
        if edits
            .iter()
            .any(|(i, v)| *i >= s.catalog.segments.len() || !v.valid())
            || edits.windows(2).any(|w| w[0].0 >= w[1].0)
        {
            return Err("expected valid segments in ascending unique slot order".into());
        }
        let mut changed = 0;
        for &(i, segment) in edits {
            if s.catalog.segments[i] != segment {
                s.catalog.segments[i] = segment;
                s.changes.segments.insert(i);
                changed += 1;
            }
        }
        drop(s);
        if changed > 0 {
            self.registration.invalidate();
        }
        Ok(changed)
    }
}

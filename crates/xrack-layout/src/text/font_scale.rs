use std::sync::Arc;

/// The host's conversion from authored font sizes to logical pixels.
#[derive(Clone, Debug)]
pub struct FontScale {
    body_ratio: f32,
    samples: Option<Arc<[f32; Self::SAMPLE_COUNT]>>,
}

impl PartialEq for FontScale {
    fn eq(&self, other: &Self) -> bool {
        self.body_ratio == other.body_ratio
            && match (&self.samples, &other.samples) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref(),
                _ => false,
            }
    }
}

impl Default for FontScale {
    fn default() -> Self {
        Self {
            body_ratio: 1.0,
            samples: None,
        }
    }
}

impl FontScale {
    pub const SAMPLE_COUNT: usize = 513;

    pub fn linear(ratio: f32) -> Option<Self> {
        (ratio.is_finite() && ratio > 0.0).then_some(Self {
            body_ratio: ratio,
            samples: None,
        })
    }

    /// Samples cover every whole size from zero to 512 logical pixels.
    pub fn sampled(samples: [f32; Self::SAMPLE_COUNT]) -> Option<Self> {
        if samples[0] != 0.0
            || samples[16] <= 0.0
            || samples
                .windows(2)
                .any(|pair| !pair[1].is_finite() || pair[1] < pair[0])
        {
            return None;
        }
        Some(Self {
            body_ratio: samples[16] / 16.0,
            samples: Some(Arc::new(samples)),
        })
    }

    /// Ratio at the default body size, for layout heuristics that need a scalar.
    pub fn body_ratio(&self) -> f32 {
        self.body_ratio
    }

    pub fn scale(&self, size: f64) -> f64 {
        let Some(samples) = &self.samples else {
            return size * f64::from(self.body_ratio);
        };
        let magnitude = size.abs();
        let last = samples.len() - 1;
        if magnitude >= last as f64 {
            return size * f64::from(samples[last]) / last as f64;
        }
        let lower = magnitude as usize;
        let base = f64::from(samples[lower]);
        let next = f64::from(samples[lower + 1]);
        (base + (next - base) * (magnitude - lower as f64)).copysign(size)
    }

    pub fn layout_size(&self, size: f32) -> f32 {
        (self.scale(f64::from(size)) as f32).clamp(1.0, 512.0)
    }
}

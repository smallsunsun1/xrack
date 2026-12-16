//! Decisions for the experimental XRS path. Never consulted by the default renderer.
use super::plans;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Generated kernels with the same optimizations as mlir-fused.
    Generated,
    /// Select material hoisting by estimated work, without temporal storage.
    Adaptive,
    /// Also retain the solved lighting independently of the temporal blend.
    Temporal,
    /// Keep identical decisions with 16-byte storage instead of packed RGB.
    Aligned,
}

impl Policy {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "mlir-ir" => Some(Self::Generated),
            "mlir-smart" => Some(Self::Adaptive),
            "mlir-auto" => Some(Self::Temporal),
            "mlir-aligned" => Some(Self::Aligned),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub outputs: &'static [usize],
    pub slots: usize,
    intermediates: usize,
    pub rgb_bytes: u64,
    pub seed_bytes: u64,
    pub solution_bytes: u64,
}

impl Layout {
    pub fn for_graph(bounces: u32, cells: u64, levels: u8) -> Result<Self, &'static str> {
        if crate::graph::Backend::selected().is_none() {
            return Self::new(bounces, cells, levels);
        }
        // Reserve only the maximum simultaneous readers/writers before
        // the first frame. The live compiler supplies actual slot indices.
        if !(1..=12).contains(&bounces)
            || !(1..=4).contains(&levels)
            || !(1..=128u64.pow(3)).contains(&cells)
        {
            return Err("unsupported live volume");
        }
        let intermediates = bounces as usize - 1;
        Ok(Self {
            outputs: &[],
            slots: intermediates.min(2),
            intermediates,
            rgb_bytes: cells * 12,
            seed_bytes: cells * 16,
            solution_bytes: cells * 16 * u64::from(levels),
        })
    }
    pub fn new(bounces: u32, cells: u64, levels: u8) -> Result<Self, &'static str> {
        if !(1..=4).contains(&levels) || !(1..=128u64.pow(3)).contains(&cells) {
            return Err("unsupported XRS volume");
        }
        let outputs = *plans::SCRATCH
            .get(bounces.wrapping_sub(1) as usize)
            .ok_or("unsupported XRS propagation count")?;
        let slots = outputs.iter().copied().max().map_or(0, |i| i + 1);
        if slots > 2
            || outputs.len() + 1 != bounces as usize
            || outputs.windows(2).any(|s| s[0] == s[1])
        {
            return Err("conflicting XRS stencil allocation");
        }
        Ok(Self {
            outputs,
            slots,
            intermediates: outputs.len(),
            rgb_bytes: cells * 12,
            seed_bytes: cells * 16,
            solution_bytes: cells * 16 * u64::from(levels),
        })
    }

    pub fn for_policy(mut self, policy: Policy) -> Self {
        if policy == Policy::Aligned {
            self.rgb_bytes = self.seed_bytes;
        }
        self
    }

    pub fn transient(self) -> u64 {
        self.seed_bytes + self.rgb_bytes * self.slots as u64
    }
}

// The budget applies to additional buffers, not to mandatory render targets.
// Cached work must pay for a material write and N reads. Eight extra box
// evaluations per probe are a conservative break-even margin, not a device law.
#[derive(Debug)]
pub struct Model {
    pub policy: Policy,
    pub layout: Layout,
    pub budget: u64,
    valid: u8,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub material: bool,
    pub record: u8,
    pub replay: u8,
}

impl Model {
    pub fn new(policy: Policy, layout: Layout, budget: u64) -> Self {
        Self {
            policy,
            layout,
            budget,
            valid: 0,
        }
    }

    pub fn material(&self, solids: usize) -> bool {
        let saved = self.layout.intermediates;
        saved != 0
            && self.budget >= self.layout.rgb_bytes
            && (self.policy == Policy::Generated || solids.saturating_mul(saved) >= 8 + saved + 2)
    }

    pub fn choose(&mut self, solids: usize, active: u8, full: u8, invalid: u8) -> Decision {
        self.valid &= !invalid;
        let material = self.material(solids);
        let extra = if material { self.layout.rgb_bytes } else { 0 };
        let reuse = matches!(self.policy, Policy::Temporal | Policy::Aligned)
            && self.layout.solution_bytes + extra <= self.budget;
        if !reuse {
            self.valid = 0;
        }
        // Partial commits invalidate the whole cached level. Record only
        // when a complete level is requested again with unchanged inputs.
        self.valid &= !(active & !full);
        let replay = active & self.valid;
        let record = if reuse {
            active & full & !replay & !invalid
        } else {
            0
        };
        Decision {
            material,
            record,
            replay,
        }
    }

    pub fn recorded(&mut self, levels: u8) {
        self.valid |= levels;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stencil_input_lives_through_the_writing_dispatch() {
        for n in 1..=12 {
            let layout = Layout::new(n, 100, 4).unwrap();
            assert_eq!(layout.slots, (n - 1).min(2) as usize);
            for (step, &slot) in layout.outputs.iter().enumerate() {
                assert_eq!(slot, step % 2);
            }
            assert_eq!(layout.transient(), 1600 + 1200 * layout.slots as u64);
        }
        for n in [0, 13, u32::MAX] {
            assert!(Layout::new(n, 10, 4).is_err());
        }
        assert!(Layout::new(2, u64::MAX, 1).is_err());
    }

    #[test]
    fn cost_and_budget_are_applied_before_allocation() {
        let medium = Layout::new(5, 30720, 4).unwrap();
        let m = Model::new(Policy::Adaptive, medium, u64::MAX);
        let aligned = medium.for_policy(Policy::Aligned);
        assert_eq!(aligned.rgb_bytes, medium.seed_bytes);
        assert_eq!(aligned.transient(), 3 * medium.seed_bytes);
        assert!(!m.material(1));
        assert!(m.material(32));
        let mut m = Model::new(Policy::Temporal, medium, medium.rgb_bytes - 1);
        assert_eq!(m.choose(128, 15, 15, 0), Decision::default());
        let one = Model::new(Policy::Generated, Layout::new(1, 10, 1).unwrap(), u64::MAX);
        assert!(!one.material(128));
    }

    #[test]
    fn invalidation_is_per_layer_and_only_successful_full_writes_are_reusable() {
        let mut m = Model::new(Policy::Temporal, Layout::new(3, 100, 4).unwrap(), u64::MAX);
        assert_eq!(m.choose(1, 15, 15, 15), Decision::default());
        assert_eq!(m.choose(1, 15, 15, 0).record, 15);
        assert_eq!(m.choose(1, 15, 15, 0).replay, 0);
        m.recorded(15);
        assert_eq!(m.choose(1, 15, 15, 1).replay, 14);
        assert_eq!(
            m.choose(1, 15, 9, 0),
            Decision {
                material: false,
                record: 1,
                replay: 8
            }
        );
        assert_eq!(m.choose(1, 0, 0, 15), Decision::default());
        assert_eq!(m.choose(1, 15, 15, 0).replay, 0);
    }
}

//! Compile the two chains together. Their half-resolution exports survive
//! display composition, but the smaller mips can share physical storage.
use super::*;
use crate::rdg::{FrameGraph, Kind, Plan, ShaderInterface};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub size: [u32; 2],
    pub masks: [u8; 2],
    pub high: [bool; 2],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Mode {
    pub fused: bool,
    pub pairs: usize,
}
impl Mode {
    pub const SPLIT: Self = Self {
        fused: false,
        pairs: 0,
    };
    pub fn paired(pairs: usize) -> Self {
        Self { fused: true, pairs }
    }
}

impl Key {
    fn depths(self) -> [usize; 2] {
        let extent = *self.size.iter().max().unwrap_or(&1);
        let limit = (u32::BITS - extent.saturating_sub(1).leading_zeros()).max(1) as usize;
        self.masks
            .map(|v| ((u8::BITS - v.leading_zeros()) as usize).min(limit))
    }
    pub fn count(self, mode: Mode) -> usize {
        let [a, b] = self.depths();
        2 * (a + b - mode.pairs) - 2 - usize::from(mode.fused)
    }
    // Only merge rungs with identical sampling and attachment load state.
    // A paired mip pins both images through reconstruction. Unpaired inner
    // mips can share slots and are included in the baseline budget.
    pub fn max_pairs(self, extra: u64) -> usize {
        if self.high[0] != self.high[1] {
            return 0;
        }
        let [a, b] = self.depths();
        let mut size = self.size.map(|x| x.div_ceil(2));
        let mut used = 0;
        for i in 0..a.min(b).saturating_sub(1) {
            size = size.map(|x| x.div_ceil(2));
            used += u64::from(size[0]) * u64::from(size[1]) * 8;
            if (self.masks[0] ^ self.masks[1]) & (1 << i) != 0 || used > extra {
                return i;
            }
        }
        a.min(b).saturating_sub(1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Op {
    Reduce,
    High,
    Blend,
    Replace,
}
impl Op {
    pub const ALL: [Self; 4] = [Self::Reduce, Self::High, Self::Blend, Self::Replace];
    pub fn paired(self) -> &'static str {
        match self {
            Self::Reduce => "reduce_pair",
            Self::High => "reduce_high_pair",
            Self::Blend => "expand_pair",
            Self::Replace => "expand_only_pair",
        }
    }
    pub fn entry(self) -> &'static str {
        match self {
            Self::Reduce => "reduce",
            Self::High => "reduce_high",
            Self::Blend => "expand",
            Self::Replace => "expand_only",
        }
    }
}
pub(super) struct Step {
    pub op: Op,
    pub input: usize,
    pub target: usize,
    pub second: Option<(usize, usize)>,
}
pub(super) struct Layout {
    graph: FrameGraph,
    hdr: crate::rdg::Resource,
    linked: VecDeque<(crate::rdg::Resource, bool, crate::rdg::Handoff)>,
    pub key: Key,
    pub mode: Mode,
    pub plan: Plan,
    pub heads: [usize; 2],
    pub steps: Vec<Step>,
    pub slots: Vec<([u32; 2], usize)>,
    pub passes: [u64; 2],
    pub pixels: [u64; 2],
}

impl Layout {
    pub fn connect(
        &mut self,
        lighting: &Released<'_>,
        retained: bool,
    ) -> Result<&crate::rdg::Handoff, String> {
        let idx = if let Some(i) = self
            .linked
            .iter()
            .position(|(output, pin, _)| *output == lighting.output && *pin == retained)
        {
            i
        } else {
            let plan = crate::rdg::Handoff::build(
                (lighting.graph, lighting.plan),
                (&self.graph, &self.plan),
                &[(self.hdr, lighting.output)],
                retained,
            )?;
            self.linked.truncate(3);
            self.linked.push_front((lighting.output, retained, plan));
            0
        };
        Ok(&self.linked[idx].2)
    }
    pub fn build(interface: &ShaderInterface, key: Key, mode: Mode) -> Result<Self, String> {
        let Mode { fused, pairs } = mode;
        if pairs > key.max_pairs(u64::MAX) || !fused && pairs > 0 {
            return Err("incompatible highlight levels".into());
        }
        let mut graph = FrameGraph::default();
        let hdr = graph.resource(
            "resolved HDR",
            Kind::Attachment {
                size: key.size,
                format: HDR_FORMAT,
                samples: 1,
            },
            true,
        );
        let params = ["bloom settings", "flare settings"]
            .map(|name| graph.resource(name, Kind::Buffer { bytes: 32 }, true));
        let mut levels = [Vec::new(), Vec::new()];
        for (i, name) in ["bloom", "flare"].into_iter().enumerate() {
            let mut size = key.size;
            let depth = u8::BITS - key.masks[i].leading_zeros();
            if depth == 0 || size.contains(&0) {
                return Err("empty highlight pyramid".into());
            }
            for j in 0..depth {
                size = size.map(|v| v.div_ceil(2));
                levels[i].push((
                    graph.resource(
                        format!("{name} mip {j}"),
                        Kind::Image {
                            size,
                            format: HDR_FORMAT,
                            mips: 1,
                            layers: 1,
                        },
                        false,
                    ),
                    size,
                ));
                if size == [1, 1] {
                    break;
                }
            }
        }
        let outputs = levels.each_ref().map(|l| l[0].0);
        let count = if fused { 1 } else { 2 };
        let entry = interface.entry(if fused { "extract_pair" } else { "extract" })?;
        for i in 0..count {
            let colors = outputs.map(|id| (id, false));
            graph.reflected(
                if fused {
                    "Bloom + flare samples"
                } else if i == 0 {
                    "Bloom extraction"
                } else {
                    "Flare extraction"
                },
                entry,
                |b| match (b.group, b.binding) {
                    (0, 0) => Some(hdr),
                    (0, 2) => Some(params[i]),
                    (0, 3) if fused => Some(params[1]),
                    _ => None,
                },
                if fused {
                    &colors
                } else {
                    std::slice::from_ref(&colors[i])
                },
                false,
            )?;
        }
        let mut passes = [1, u64::from(!fused)];
        let area = |size: [u32; 2]| u64::from(size[0]) * u64::from(size[1]);
        let mut pixels = passes.map(|n| n * area(levels[0][0].1));
        let mut work = Vec::new();
        let mut add = |i: usize, from: usize, to: usize, dual: bool| -> Result<(), String> {
            let op = if from < to {
                if key.high[i] { Op::High } else { Op::Reduce }
            } else if key.masks[i] & (1 << to) != 0 {
                Op::Blend
            } else {
                Op::Replace
            };
            let entry = if dual { op.paired() } else { op.entry() };
            let input = levels[i][from].0;
            let (target, size) = levels[i][to];
            let second = dual.then(|| (levels[1][from].0, levels[1][to].0));
            let load = op == Op::Blend;
            let targets = [(target, load), (second.map_or(target, |r| r.1), load)];
            graph.reflected(
                entry,
                interface.entry(entry)?,
                |b| match (b.group, b.binding) {
                    (0, 0) => Some(input),
                    (0, 4) => second.map(|p| p.0),
                    _ => None,
                },
                &targets[..1 + usize::from(dual)],
                false,
            )?;
            passes[i] += 1;
            pixels[i] += area(size);
            work.push((op, input, target, second));
            Ok(())
        };
        for j in 1..=pairs {
            add(0, j - 1, j, true)?;
        }
        for (i, chain) in levels.iter().enumerate() {
            for j in pairs + 1..chain.len() {
                add(i, j - 1, j, false)?;
            }
            for j in (pairs + 1..chain.len()).rev() {
                add(i, j, j - 1, false)?;
            }
        }
        for j in (1..=pairs).rev() {
            add(0, j, j - 1, true)?;
        }
        for output in outputs {
            graph.export(output)?;
        }
        let plan = graph.compile(false)?;
        if plan.passes.len() != count + work.len() || (0..count).any(|i| plan.passes[i].index != i)
        {
            return Err("invalid extract span".into());
        }
        let slot = |r| {
            plan.lifetime(r)
                .and_then(|v| v.slot)
                .ok_or("missing highlight image")
        };
        let heads = [slot(outputs[0])?, slot(outputs[1])?];
        let mut slots = vec![([0; 2], 0); plan.slots.len()];
        for (i, chain) in levels.iter().enumerate().rev() {
            for &(id, size) in chain {
                slots[slot(id)?] = (size, i);
            }
        }
        let mut steps = Vec::new();
        for p in &plan.passes[count..] {
            let (op, from, to, other) = work[p.index - count];
            let (input, target) = (slot(from)?, slot(to)?);
            if input == target {
                return Err("highlight pass would read its render target".into());
            }
            let second = if let Some((a, b)) = other {
                let (a, b) = (slot(a)?, slot(b)?);
                if a == b || [input, target].contains(&a) || [input, target].contains(&b) {
                    return Err("overlapping MRT inputs or targets".into());
                }
                Some((a, b))
            } else {
                None
            };
            steps.push(Step {
                op,
                input,
                target,
                second,
            });
        }
        Ok(Self {
            graph,
            hdr,
            linked: VecDeque::new(),
            key,
            mode,
            plan,
            heads,
            steps,
            slots,
            passes,
            pixels,
        })
    }
}

#[test]
fn shared_highlight_storage_and_sampling() -> Result<(), String> {
    let shader = generate()?;
    assert_eq!(shader.targets, 2);
    assert_eq!(shader.eliminated, 1);
    assert_eq!(
        shader
            .source
            .split("@fragment fn extract_pair")
            .last()
            .unwrap()
            .matches("highlight_samples(")
            .count(),
        1
    );
    #[cfg(all(xrg_experiment, xrg_live))]
    if crate::RenderOptimizer::configured() != crate::RenderOptimizer::Native {
        assert!(shader.used_mlir);
    }
    let key = Key {
        size: [1920, 1080],
        masks: [31, 7],
        high: [false; 2],
    };
    assert_eq!(key.max_pairs(0), 0);
    assert_eq!(key.max_pairs(1_036_800), 1);
    assert_eq!(key.max_pairs(1_296_000), 2);
    for (depth, bytes) in [(0, 9_672_000), (1, 10_708_800), (2, 10_968_000)] {
        let mode = Mode::paired(depth);
        let plan = Layout::build(&shader.interface, key, mode)?;
        assert_eq!(plan.plan.allocated_bytes, bytes);
        assert_eq!(plan.plan.passes.len(), 13 - 2 * depth);
        assert_eq!(plan.plan.passes.len(), key.count(mode));
        assert_eq!(plan.passes.iter().sum::<u64>(), key.count(mode) as u64);
        assert_eq!(
            plan.steps.iter().filter(|s| s.second.is_some()).count(),
            2 * depth
        );
    }
    for bad in [
        Key {
            high: [true, false],
            ..key
        },
        Key {
            masks: [30, 7],
            ..key
        },
    ] {
        assert!(Layout::build(&shader.interface, bad, Mode::paired(1)).is_err());
    }
    for fused in [true, false] {
        let l = Layout::build(&shader.interface, key, Mode { fused, pairs: 0 })?;
        assert_eq!(l.plan.passes.len(), 14 - usize::from(fused));
        assert_ne!(l.heads[0], l.heads[1]);
        assert_eq!(l.plan.slots.len(), 6);
        assert_eq!(
            l.plan.logical_bytes - l.plan.allocated_bytes,
            (480 * 270 + 240 * 135) * 8
        );
        let small = Layout::build(
            &shader.interface,
            Key {
                size: [1, 1],
                ..key
            },
            Mode { fused, pairs: 0 },
        )?;
        assert_eq!(small.plan.slots.len(), 2);
        assert_eq!(small.steps.len(), 0);
    }
    Ok(())
}

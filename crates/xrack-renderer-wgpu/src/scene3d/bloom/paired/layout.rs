//! Compile the two chains together. Their half-resolution exports survive
//! display composition, but the smaller mips can share physical storage.
use super::*;
use crate::rdg::{FrameGraph, Kind, Plan, Resource, ShaderInterface};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub size: [u32; 2],
    pub masks: [u8; 2],
    pub high: [bool; 2],
}
#[derive(Clone, Copy)]
pub(super) enum Op {
    Reduce,
    High,
    Blend,
    Replace,
}
impl Op {
    fn entry(self) -> &'static str {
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
}
pub(super) struct Layout {
    pub key: Key,
    pub fused: bool,
    pub plan: Plan,
    pub heads: [usize; 2],
    pub steps: Vec<Step>,
    pub slots: Vec<([u32; 2], usize)>,
    pub passes: [u64; 2],
    pub pixels: [u64; 2],
}

impl Layout {
    pub fn build(interface: &ShaderInterface, key: Key, fused: bool) -> Result<Self, String> {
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
        for (i, chain) in levels.iter().enumerate() {
            let mut add =
                |op: Op, from: Resource, (to, size): (Resource, [u32; 2])| -> Result<(), String> {
                    graph.reflected(
                        op.entry(),
                        interface.entry(op.entry())?,
                        |b| ((b.group, b.binding) == (0, 0)).then_some(from),
                        &[(to, matches!(op, Op::Blend))],
                        false,
                    )?;
                    passes[i] += 1;
                    pixels[i] += area(size);
                    work.push((op, from, to));
                    Ok(())
                };
            for j in 1..chain.len() {
                add(
                    if key.high[i] { Op::High } else { Op::Reduce },
                    chain[j - 1].0,
                    chain[j],
                )?;
            }
            for j in (1..chain.len()).rev() {
                add(
                    if key.masks[i] & (1 << (j - 1)) != 0 {
                        Op::Blend
                    } else {
                        Op::Replace
                    },
                    chain[j].0,
                    chain[j - 1],
                )?;
            }
            graph.export(outputs[i])?;
        }
        // Keep the extract draws adjacent for the exact GPU timestamp span.
        // Serial reconstruction already reaches the per-extent storage floor.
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
            let (op, from, to) = work[p.index - count];
            let (input, target) = (slot(from)?, slot(to)?);
            if input == target {
                return Err("highlight pass would read its render target".into());
            }
            steps.push(Step { op, input, target });
        }
        Ok(Self {
            key,
            fused,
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
    for fused in [true, false] {
        let l = Layout::build(&shader.interface, key, fused)?;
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
            fused,
        )?;
        assert_eq!(small.plan.slots.len(), 2);
        assert_eq!(small.steps.len(), 0);
    }
    Ok(())
}

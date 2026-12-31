//! Build the bindings and the visibility dispatch order from one reflected
//! program. A dispatch boundary remains between dependent storage operations
//! even when wgpu records the whole sequence in one compute pass.
use super::*;
use crate::rdg::{FrameGraph, Kind, ShaderInterface};
use std::sync::OnceLock;

#[derive(Clone, Copy, Hash)]
pub(super) enum Program {
    Rows64,
    Rows256,
    Meshlets,
}

impl Program {
    pub(super) fn source(self) -> &'static str {
        match self {
            Self::Rows64 => concat!("const LANES=64u;\n", include_str!("../compact.wgsl")),
            Self::Rows256 => concat!("const LANES=256u;\n", include_str!("../compact.wgsl")),
            Self::Meshlets => concat!(
                include_str!("../geometry.wgsl"),
                "\n",
                include_str!("../meshlet.wgsl"),
                "\n",
                include_str!("../../render_world/depth.wgsl")
            ),
        }
    }
    fn interface(self) -> Result<&'static ShaderInterface> {
        static ENTRIES: [OnceLock<Result<ShaderInterface>>; 3] = [const { OnceLock::new() }; 3];
        ENTRIES[self as usize]
            .get_or_init(|| ShaderInterface::wgsl(&shader_source(self.source())))
            .as_ref()
            .map_err(Clone::clone)
    }
    fn label(self) -> &'static str {
        match self {
            Self::Meshlets => "Meshlet compaction",
            _ => "Actor compaction",
        }
    }
    fn kernels(self) -> &'static [&'static str] {
        match self {
            Self::Meshlets => &[
                "mark_meshlets",
                "prefix_meshlets",
                "scatter_meshlets",
                "publish_meshlets",
            ],
            _ => &["mask_bins", "prefix_bins", "scatter_bins"],
        }
    }
}

pub(super) struct Chain {
    program: Program,
    plan: crate::rdg::Plan,
    batches: crate::rdg::BatchPlan,
    stages: Vec<Compute>,
    groups: u32,
}

impl Chain {
    pub(super) fn build(
        device: &Device,
        module: &crate::rdg::ComputeModule,
        program: Program,
        bindings: &[(u32, &Buffer)],
        groups: u32,
    ) -> Result<Self> {
        let interface = program.interface()?;
        let mut graph = FrameGraph::default();
        let mut resources = BTreeMap::new();
        let mut stages = Vec::new();
        for &name in program.kernels() {
            let entry = interface.entry(name)?;
            let mut set = Vec::new();
            for b in &entry.bindings {
                let &(index, buffer) = bindings
                    .iter()
                    .find(|&&(n, _)| b.group == 0 && n == b.binding)
                    .ok_or_else(|| format!("missing visibility binding {name}:{}", b.binding))?;
                resources.entry(index).or_insert_with(|| {
                    let size = buffer.size();
                    (
                        graph.resource(&b.name, Kind::Buffer { bytes: size }, true),
                        size,
                    )
                });
                set.push((index, buffer));
            }
            graph.reflected_ranges(
                name,
                entry,
                |b| {
                    let &(id, size) = resources.get(&b.binding)?;
                    // The prefix writes the counts following the index array.
                    // The two meshlet counters are consecutive atomic u32s.
                    let range = match (name, b.binding) {
                        ("prefix_bins", 3) => size.checked_sub(u64::from(groups) * 4)?..size,
                        ("scatter_bins", 3) => 0..size.checked_sub(u64::from(groups) * 4)?,
                        ("mark_meshlets", 9) => 0..4,
                        ("prefix_meshlets", 9) => 4..8,
                        _ => 0..size,
                    };
                    Some((id, range))
                },
                &[],
                false,
            )?;
            stages.push(Compute::new(device, module, name, &[&set]));
        }
        let outputs = match program {
            Program::Meshlets => [9, 10],
            _ => [3, 4],
        };
        for n in outputs {
            graph.export(resources.get(&n).ok_or("missing visibility output")?.0)?;
        }
        let plan = graph.compile(false)?;
        if plan.passes.len() != stages.len() {
            return Err("visibility program lost a required dispatch".into());
        }
        let batches = graph.recording_plan(&plan, &[])?;
        Ok(Self {
            program,
            batches,
            plan,
            stages,
            groups,
        })
    }

    pub(super) fn record(&self, enc: &mut wgpu::CommandEncoder, count: u32) {
        if !crate::rdg::adaptive() {
            self.encode(enc, count, false);
            return;
        }
        let choice = crate::specialization::Family::new(
            self.program.label(),
            1,
            ("one pass", true),
            ("split passes", false),
        )
        .measure(
            [count.next_power_of_two(), self.groups],
            self.program,
            [self.batches.physical_count(), self.stages.len(), 0],
        );
        self.encode(enc, count, choice.as_ref().is_none_or(|v| v.value));
        if let Some(probe) = choice.and_then(|v| v.probe) {
            probe.finish(enc);
        }
    }

    pub(super) fn encode(&self, enc: &mut wgpu::CommandEncoder, count: u32, joined: bool) {
        crate::rdg::observe(self.program.label(), &self.plan);
        let grid = [count.div_ceil(32), self.groups, count.div_ceil(64), 1];
        let dispatch = |i: usize| {
            let stage = &self.stages[i];
            crate::rdg::Dispatch {
                pipeline: &stage.pipeline,
                groups: &stage.groups,
                grid: [grid[i], 1, 1],
            }
        };
        if self
            .batches
            .encode_compute(enc, self.program.label(), joined, dispatch)
            .is_err()
        {
            // Mixed regions are rejected before any encoder work is issued.
            for task in &self.plan.passes {
                self.stages[task.index].dispatch(enc, 0, [grid[task.index], 1, 1]);
            }
        }
    }
}

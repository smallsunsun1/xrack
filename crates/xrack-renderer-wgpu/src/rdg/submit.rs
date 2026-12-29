//! One ordering contract for direct and worker submission. AOT schedules
//! include empty nodes because they can carry transitive dependencies.
use super::*;
use crate::render_graph::Submission;
use std::sync::OnceLock;

const STAGES: [Stage; 9] = {
    use Stage::*;
    [
        Upload,
        Rounded,
        OpacitySource,
        Opacity,
        Scene,
        Coverage,
        Canvas,
        Transfer,
        Readback,
    ]
};
const MASKS: usize = 1 << STAGES.len();

/// Compile a critical-path order for each possible occupancy mask. Inputs
/// come from the same declaration used by the live XRG compiler. Vacant
/// stages propagate dependencies but contribute no recording cost.
const fn compile_mask(mask: usize) -> [Stage; 9] {
    let mut dependencies = [0usize; 9];
    let mut rank = [0u16; 9];
    let mut i = 9;
    while i > 0 {
        i -= 1;
        let stage = STAGES[i];
        if mask & (1 << i) != 0 {
            rank[i] += match stage {
                Stage::Coverage => 12,
                Stage::Scene => 6,
                Stage::Canvas => 4,
                _ => 1,
            };
        }
        let inputs = stage.inputs();
        let mut k = 0;
        while k < inputs.len() {
            let parent = inputs[k] as usize;
            assert!(parent < i);
            dependencies[i] |= 1 << parent;
            if rank[i] > rank[parent] {
                rank[parent] = rank[i];
            }
            k += 1;
        }
    }
    let mut order = STAGES;
    let mut completed = 0usize;
    while i < 9 {
        let mut best = 9;
        let mut j = 0;
        while j < 9 {
            if completed & (1 << j) == 0
                && dependencies[j] & !completed == 0
                && (best == 9 || rank[j] > rank[best])
            {
                best = j;
            }
            j += 1;
        }
        assert!(best < 9);
        order[i] = STAGES[best];
        completed |= 1 << best;
        i += 1;
    }
    order
}
static ORDERS: [[Stage; 9]; MASKS] = {
    let mut table = [STAGES; MASKS];
    let mut mask = 0;
    while mask < MASKS {
        table[mask] = compile_mask(mask);
        mask += 1;
    }
    table
};
pub(super) fn frame(order: &[Stage], mask: u16) -> Result<Plan, String> {
    let mut graph = FrameGraph::default();
    let mut handles = BTreeMap::<Stage, Resource>::new();
    for &stage in order {
        let mut uses = Vec::new();
        for parent in stage.inputs() {
            uses.push(
                handles
                    .get(parent)
                    .ok_or("unresolved frame input")?
                    .all(Access::Read),
            );
        }
        let occupied = mask & (1 << stage as usize) != 0;
        let name = if occupied {
            format!("{stage:?}")
        } else {
            format!("{stage:?} (edge)")
        };
        let result = graph.resource(format!("{stage:?}"), Kind::Token, false);
        uses.push(result.all(Access::Write));
        let pipe = match stage {
            Stage::Upload | Stage::Transfer | Stage::Readback => Pipe::Copy,
            _ => Pipe::Graphics,
        };
        graph.pass(name, pipe, uses, false);
        handles.insert(stage, result);
    }
    graph.export(*handles.get(&Stage::Readback).ok_or("missing output")?)?;
    graph.compile(false)
}
pub(crate) fn checked(stages: &[Stage], mask: u16) -> Result<SubmissionOrder, String> {
    let plan = frame(stages, mask)?;
    SubmissionOrder::checked(plan.passes.iter().map(|p| stages[p.index]).collect())
}
pub(crate) fn order(mask: u16, live: Option<&SubmissionOrder>) -> Option<&SubmissionOrder> {
    static AOT: [OnceLock<Option<SubmissionOrder>>; MASKS] = [const { OnceLock::new() }; MASKS];
    let plan = live.or_else(|| {
        if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
            return None;
        }
        let i = usize::from(mask);
        AOT.get(i)?
            .get_or_init(|| checked(&ORDERS[i], mask).ok())
            .as_ref()
    });
    if inspect::active()
        && let Ok(graph) = frame(
            plan.map_or_else(|| submission_order(), SubmissionOrder::stages),
            mask,
        )
    {
        observe("submission", &graph);
    }
    plan
}
pub(crate) fn submit(
    batch: Submission,
    queue: &wgpu::Queue,
    live: Option<&SubmissionOrder>,
) -> wgpu::SubmissionIndex {
    let plan = order(batch.mask(), live);
    batch.submit_planned(queue, plan)
}

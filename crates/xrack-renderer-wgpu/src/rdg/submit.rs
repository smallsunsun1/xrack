//! One ordering contract for direct and worker submission. AOT schedules
//! include empty nodes because they can carry transitive dependencies.
use super::*;
use crate::render_graph::Submission;
use std::sync::OnceLock;

// Every occupancy mask was scheduled by the XRG pass manager offline.
// Device-specific command buffers are never part of the artifact.
const MASKS: usize = tables::MASKS.len();
fn decode(mask: u16) -> Result<SubmissionOrder, String> {
    let index = *tables::MASKS
        .get(usize::from(mask))
        .ok_or("unknown frame mask")?;
    let stages = submission_order();
    let row = tables::SUBMISSION
        .get(usize::from(index))
        .ok_or("invalid XRG stage table")?;
    let sequence = row
        .iter()
        .map(|&id| stages.get(usize::from(id)).copied().ok_or("unknown stage"))
        .collect::<Result<Vec<_>, _>>()?;
    SubmissionOrder::checked(sequence)
}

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
pub(crate) fn order(mask: u16) -> Option<&'static SubmissionOrder> {
    static AOT: [OnceLock<Option<SubmissionOrder>>; MASKS] = [const { OnceLock::new() }; MASKS];
    let plan = if crate::RenderOptimizer::configured() == crate::RenderOptimizer::Native {
        None
    } else {
        AOT.get(usize::from(mask))?
            .get_or_init(|| decode(mask).ok())
            .as_ref()
    };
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
pub(crate) fn submit(batch: Submission, queue: &wgpu::Queue) -> wgpu::SubmissionIndex {
    let plan = order(batch.mask());
    batch.submit_planned(queue, plan)
}

#[test]
fn checked_frame_order_uses_actual_dependencies() -> Result<(), String> {
    let expected = submission_order();
    assert_eq!(MASKS, 1 << expected.len());
    let mut bad = expected.to_vec();
    bad.swap(0, 1);
    assert!(SubmissionOrder::checked(bad).is_err());
    assert!(SubmissionOrder::checked(vec![Stage::Upload; expected.len()]).is_err());
    assert!(SubmissionOrder::checked(expected[1..].to_vec()).is_err());
    assert!(decode(u16::MAX).is_err());
    for mask in 0..MASKS as u16 {
        let plan = decode(mask)?;
        assert_eq!(plan.stages().last(), Some(&Stage::Readback));
        let pos = |stage| plan.stages().iter().position(|s| *s == stage).unwrap();
        assert!(pos(Stage::Opacity) < pos(Stage::Canvas));
        assert!(pos(Stage::Canvas) < pos(Stage::Transfer));
        if usize::from(mask) == MASKS - 1 {
            assert!(pos(Stage::Coverage) < pos(Stage::Scene));
        }
        #[cfg(xrg_live)]
        {
            let mut ids = BTreeMap::new();
            let mut graph = xrg_plans::graph::RenderGraph::default();
            for &stage in expected {
                let inputs = stage.inputs().iter().map(|i| ids[i]).collect::<Vec<_>>();
                ids.insert(
                    stage,
                    graph.weighted(&format!("frame.{stage:?}"), &inputs, stage.weight(mask))?,
                );
            }
            graph.output(ids[&Stage::Readback])?;
            let (live, _) = graph.compile(false)?;
            assert!(
                live.order
                    .iter()
                    .map(|id| expected[id.index()])
                    .eq(plan.stages().iter().copied()),
                "stale precompiled XRG mask {mask}"
            );
        }
    }
    Ok(())
}

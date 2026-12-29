//! Compile the frame-level submission DAG through the shared XRG compiler.
//! The checked plan never crosses a prior queue submission or a readback.
use crate::render_graph::{self, Stage, SubmissionOrder};
use std::collections::VecDeque;
use xrg_plans::graph::{Backend, RenderGraph};

#[derive(Default)]
pub(crate) struct Planner {
    backend: Option<Backend>,
    entries: VecDeque<(u16, Option<SubmissionOrder>)>,
}
impl Planner {
    pub fn configured() -> Self {
        let backend = crate::optimization::setting("XRACK_XRG_SUBMISSION")
            .ok()
            .and_then(|v| Backend::parse(&v))
            .filter(|b| b.available());
        Self {
            backend,
            ..Default::default()
        }
    }
    pub fn active(&self) -> bool {
        self.backend.is_some()
    }
    pub fn plan(&mut self, mask: u16) -> Option<&SubmissionOrder> {
        let backend = self.backend?;
        if let Some(i) = self.entries.iter().position(|v| v.0 == mask) {
            return self.entries[i].1.as_ref();
        }
        let plan = compile(backend, mask)
            .inspect_err(|e| tracing::warn!(%e,"XRG submit fallback"))
            .ok();
        if std::env::var_os("XRACK_XRG_TRACE").is_some() {
            eprintln!("xrg-submit backend={backend:?} mask={mask} order={plan:?}");
        }
        self.entries.truncate(31);
        self.entries.push_front((mask, plan));
        self.entries.front()?.1.as_ref()
    }
}

fn compile(backend: Backend, mask: u16) -> Result<SubmissionOrder, String> {
    let stages = render_graph::submission_order();
    let mut graph = RenderGraph::default();
    let mut ids = std::collections::BTreeMap::new();
    for &stage in stages {
        let inputs = stage
            .inputs()
            .iter()
            .map(|k| ids.get(k).copied().ok_or("missing producer"))
            .collect::<Result<Vec<_>, _>>()?;
        // Image coverage has independent input and can start before
        // the rounded-mask and opacity chain. Never move the consumer.
        let cost = if mask & (1 << stage as usize) == 0 {
            0
        } else {
            match stage {
                Stage::Coverage => 12,
                Stage::Scene => 6,
                Stage::Canvas => 4,
                _ => 1,
            }
        };
        let id = graph.weighted(&format!("frame.{stage:?}"), &inputs, cost)?;
        ids.insert(stage, id);
    }
    graph.output(ids[&Stage::Readback])?;
    let (plan, _) = graph.compile(backend, std::env::var_os("XRACK_XRG_DUMP").is_some())?;
    let order = plan
        .order
        .iter()
        .map(|id| stages.get(id.index()).copied().ok_or("unknown stage"))
        .collect::<Result<Vec<_>, _>>()?;
    crate::rdg::checked_submission(&order, mask)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_frame_order_uses_actual_dependencies() {
        let expected = render_graph::submission_order();
        let mut bad = expected.to_vec();
        bad.swap(0, 1);
        assert!(SubmissionOrder::checked(bad).is_err());
        assert!(SubmissionOrder::checked(vec![Stage::Upload; expected.len()]).is_err());
        assert!(SubmissionOrder::checked(expected[1..].to_vec()).is_err());
        for backend in [Backend::Rust, Backend::Mlir]
            .into_iter()
            .filter(|b| b.available())
        {
            for mask in [
                0u16,
                u16::MAX,
                1 << Stage::Canvas as usize,
                1 << Stage::Coverage as usize,
            ] {
                let plan = compile(backend, mask).unwrap();
                assert_eq!(plan.stages().last(), Some(&Stage::Readback));
                let pos = |stage| plan.stages().iter().position(|s| *s == stage).unwrap();
                assert!(pos(Stage::Opacity) < pos(Stage::Canvas));
                assert!(pos(Stage::Canvas) < pos(Stage::Transfer));
                if mask == u16::MAX {
                    assert!(pos(Stage::Coverage) < pos(Stage::Scene));
                }
            }
        }
    }
}

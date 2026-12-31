//! The live compiler and precompiled host policy share hazard collection,
//! packet constraints and final physical placement.
use super::*;

impl FrameGraph {
    pub(super) fn recording_order(
        &self,
        scope: &str,
        movable: &[usize],
        jobs: &[window::WindowJob],
    ) -> Result<Plan, String> {
        if movable.windows(2).any(|w| w[0] >= w[1])
            || movable.last().is_some_and(|&i| i >= self.tasks.len())
        {
            return Err("invalid movable work list".into());
        }
        let versions = self.versions()?;
        let mut edges = versions.edges.clone();
        // When every pass is fixed, the declared order is already a
        // witness for anti-dependencies. Otherwise collect the hazards
        // before letting XRG move any pending draw.
        if movable.len() > 1 {
            self.place(
                QueueAssignment::Primary,
                &versions,
                &mut edges,
                &versions.declared,
                None,
            )?;
        }
        #[cfg(xrg_live)]
        let (proposed, aliases) = {
            let schedule =
                self.lower_frame(&versions, &edges, false, None, false, Some(movable))?;
            let order = schedule.order.iter().map(|q| q.task).collect::<Vec<_>>();
            #[cfg(test)]
            assert_eq!(
                order,
                self.portable_recording(&versions.declared, &edges, movable)?,
                "live and precompiled recording order diverged for {scope}"
            );
            (order, Some(schedule.predecessor))
        };
        #[cfg(not(xrg_live))]
        let (proposed, aliases): (_, Option<Vec<Option<usize>>>) = (
            self.portable_recording(&versions.declared, &edges, movable)?,
            None,
        );
        let order = if jobs.iter().any(|j| j.scene.is_some()) {
            window::packet_order(&versions.declared, &proposed, jobs, &edges)?
        } else {
            proposed.clone()
        };
        let adjusted = proposed != order;
        let plan = self.place(
            QueueAssignment::Primary,
            &versions,
            &mut edges,
            &order,
            if adjusted { None } else { aliases.as_deref() },
        )?;
        event(|| {
            serde_json::json!({"type":"xrg_recording","scope":scope,"movable":movable,
            "planner":if cfg!(xrg_live) {"live"}else{"precompiled"},
            "reordered":order!=versions.declared,"order":order,"slots":plan.slots.len(),
            "allocated_bytes":plan.allocated_bytes,"aliases":plan.passes.iter().flat_map(|p|&p.barriers).filter(|b| b.alias.is_some()).count(),
            "packet_adjustment":adjusted})
        });
        Ok(plan)
    }
}

#[test]
fn rdg_xrg_moves_only_pending_commands_in_a_recording_region() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let token = g.resource("a", Kind::Token, false);
    let first = g.pass("prefix", Pipe::Copy, [], true);
    g.recorded(first);
    g.pass("independent", Pipe::Graphics, [], true);
    g.pass("branch", Pipe::Graphics, [token.all(Access::Write)], true);
    g.pass("consumer", Pipe::Graphics, [token.all(Access::Read)], true);
    g.pass("present", Pipe::Graphics, [], true);
    let order = |plan: Plan| plan.passes.iter().map(|p| p.index).collect::<Vec<_>>();
    assert_eq!(
        order(g.recording_order("test", &[0, 1, 2, 3], &[])?),
        [0, 2, 1, 3, 4]
    );
    assert_eq!(
        order(g.recording_order("test", &[1, 3], &[])?),
        [0, 1, 2, 3, 4]
    );
    assert!(g.recording_order("test", &[2, 1], &[]).is_err());
    Ok(())
}

#[test]
fn rdg_recording_prioritizes_release_then_depth_without_moving_raw_commands() -> Result<(), String>
{
    let mut g = FrameGraph::default();
    let temporary = |bytes| Kind::Buffer { bytes };
    let x = g.resource("first", temporary(64), false);
    let y = g.resource("second", temporary(32), false);
    let z = g.resource("upload", temporary(64), true);
    g.pass("large", Pipe::Copy, [x.all(Access::CopyDst)], true);
    g.pass("small", Pipe::Copy, [y.all(Access::CopyDst)], true);
    g.pass("consume large", Pipe::Copy, [x.all(Access::CopySrc)], true);
    g.pass("consume small", Pipe::Copy, [y.all(Access::CopySrc)], true);
    let cut = g.pass("external", Pipe::Copy, [], true);
    g.recorded(cut);
    g.pass("read", Pipe::Copy, [z.at(0..32, Access::CopySrc)], true);
    g.pass("replace", Pipe::Copy, [z.at(16..48, Access::CopyDst)], true);
    g.pass("unrelated", Pipe::Copy, [], true);
    let plan = g.recording_order("mobile", &(0..8).collect::<Vec<_>>(), &[])?;
    assert_eq!(
        plan.passes.iter().map(|p| p.index).collect::<Vec<_>>(),
        [1, 3, 0, 2, 4, 5, 6, 7]
    );
    assert!(plan.passes[6].dependencies.contains(&5));
    Ok(())
}

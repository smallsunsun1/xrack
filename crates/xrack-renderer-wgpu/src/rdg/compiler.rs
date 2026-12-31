//! Lower the range validator's version graph into XRG. Logical inputs drive
//! liveness. Physical order edges are kept separate until dead stores vanish.
use super::*;
use xrg_plans::graph::frame;

impl FrameGraph {
    /// Dump the same XRG input and candidate used by the whole-frame search.
    /// Capturing is explicit, so normal compilation does not print MLIR.
    pub fn frame_ir(&self, async_compute: bool, times: Option<&[u64]>) -> Result<String, String> {
        Ok(self.frame_proposal(async_compute, times, true)?.1.dump)
    }

    pub(super) fn frame_proposal(
        &self,
        async_compute: bool,
        times: Option<&[u64]>,
        dump: bool,
    ) -> Result<(Plan, frame::Schedule), String> {
        let versions = self.versions()?;
        let mut edges = versions.edges.clone();
        let plan = self.place(
            QueueAssignment::declared(async_compute),
            &versions,
            &mut edges,
            &versions.declared,
            None,
        )?;
        Ok((
            plan,
            self.lower_frame(&versions, &edges, async_compute, times, dump, None)?,
        ))
    }

    pub(super) fn recording_order(&self, scope: &str, movable: &[usize]) -> Result<Plan, String> {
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
        let schedule = self.lower_frame(&versions, &edges, false, None, false, Some(movable))?;
        let order = schedule.order.iter().map(|q| q.task).collect::<Vec<_>>();
        let plan = self.place(
            QueueAssignment::Primary,
            &versions,
            &mut edges,
            &order,
            Some(&schedule.predecessor),
        )?;
        event(|| {
            serde_json::json!({"type":"xrg_recording","scope":scope,"movable":movable,
            "reordered":order!=versions.declared,"order":order,"slots":plan.slots.len(),
            "allocated_bytes":plan.allocated_bytes,"aliases":schedule.predecessor.iter().flatten().count()})
        });
        Ok(plan)
    }
    pub(super) fn lower_frame(
        &self,
        versions: &Versions,
        edges: &[BTreeSet<usize>],
        async_compute: bool,
        times: Option<&[u64]>,
        dump: bool,
        movable: Option<&[usize]>,
    ) -> Result<frame::Schedule, String> {
        if times.is_some_and(|ns| {
            ns.len() != self.tasks.len()
                || versions
                    .declared
                    .iter()
                    .any(|&i| !(1..=1_000_000_000).contains(&ns[i]))
        }) {
            return Err("incomplete or invalid GPU profile".into());
        }
        let mut classes = std::collections::HashMap::new();
        let mut resources = Vec::with_capacity(self.resources.len());
        for r in &self.resources {
            let storage = if r.dedicated || r.sized_binding || r.imported || r.kind == Kind::Token {
                0
            } else {
                let next =
                    u32::try_from(classes.len() + 1).map_err(|_| "too many XRG storage classes")?;
                *classes.entry(r.kind).or_insert(next)
            };
            let mut writers = Vec::new();
            if r.exported {
                writers.extend(versions.exports[r.id.0].iter().copied().flatten());
                writers.sort_unstable();
                writers.dedup();
            }
            resources.push(frame::Resource {
                name: &r.name,
                storage,
                units: r.kind.units(),
                bytes: r.kind.bytes(),
                imported: r.imported,
                exported: r.exported,
                writers,
            });
        }
        let mut tasks = Vec::with_capacity(self.tasks.len());
        for (i, t) in self.tasks.iter().enumerate() {
            let accesses = versions.uses[i]
                .iter()
                .map(|(&(ri, j), &state)| {
                    let range = versions.keys[ri][j]..versions.keys[ri][j + 1];
                    let bytes = self.resources[ri].kind.view_bytes(range.clone());
                    frame::Access {
                        resource: ri,
                        range,
                        bytes,
                        state: state as u32,
                        reads: state.reads(),
                        writes: state.writes(),
                    }
                })
                .collect();
            tasks.push(frame::Task {
                name: &t.name,
                inputs: versions.edges[i].iter().copied().collect(),
                barriers: edges[i].difference(&versions.edges[i]).copied().collect(),
                accesses,
                compute: async_compute && t.async_eligible,
                pinned: t.recorded
                    || movable.map_or_else(
                        || self.observable(i),
                        |positions| positions.binary_search(&i).is_err(),
                    ),
                filter: match &t.program {
                    Some(Program::Compute {
                        filter: Some(source),
                        ..
                    }) if !t.keep && t.dependencies.is_empty() => source.role(),
                    _ => frame::Filter::None,
                },
                nanoseconds: times.map(|v| v[i]).filter(|&ns| ns != 0),
            });
        }
        let frame = frame::Frame {
            resources,
            tasks,
            outputs: versions.effects.clone(),
        };
        let result = frame.compile(dump)?;
        let mut ranks = vec![usize::MAX; self.tasks.len()];
        if result.order.len() != versions.declared.len() {
            return Err("XRG changed the live task set".into());
        }
        for (rank, q) in result.order.iter().enumerate() {
            if edges[q.task].iter().any(|&before| ranks[before] >= rank) {
                return Err("XRG moved a pass across a barrier".into());
            }
            ranks[q.task] = rank;
        }
        // A pinned effect must have exactly the same preceding live set.
        let mut latest = 0;
        for (rank, &id) in versions.declared.iter().enumerate() {
            latest = latest.max(ranks[id]);
            if ranks[id] == usize::MAX
                || (frame.tasks[id].pinned && (rank != ranks[id] || latest != rank))
            {
                return Err("XRG moved an observable effect".into());
            }
        }
        event(|| {
            serde_json::json!({
                "type":"xrg_variant", "order":result.order.iter().map(|q|q.task).collect::<Vec<_>>(),
                "measured":result.measured, "span":result.span, "allocated_bytes":result.allocated,
                "read_bytes":result.read_bytes, "written_bytes":result.written_bytes, "waits":result.waits,
                "aliases":result.predecessor.iter().flatten().count(),
                "inline":result.order.iter().filter_map(|q|Some([q.previous?,q.task])).collect::<Vec<_>>(),
                "critical":result.order.iter().map(|q|q.critical).collect::<Vec<_>>(),
            })
        });
        Ok(result)
    }
}

#[test]
fn rdg_frame_ir_tracks_partial_exports_and_retired_readers() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let buffer = g.resource("large", Kind::Buffer { bytes: 1 << 35 }, false);
    let out = g.resource("out", Kind::Buffer { bytes: 4 }, false);
    g.pass(
        "old",
        Pipe::Compute,
        [buffer.all(Access::StorageWrite)],
        false,
    );
    g.pass(
        "lo",
        Pipe::Compute,
        [buffer.at(0..1 << 34, Access::StorageWrite)],
        false,
    );
    g.pass(
        "snapshot",
        Pipe::Graphics,
        [
            buffer.at(0..4, Access::StorageRead),
            out.all(Access::CopyDst),
        ],
        false,
    );
    g.pass(
        "replace",
        Pipe::Compute,
        [buffer.at(0..4, Access::StorageWrite)],
        false,
    );
    g.pass(
        "hi",
        Pipe::Compute,
        [buffer.at(1 << 34..1 << 35, Access::StorageWrite)],
        false,
    );
    g.export(buffer)?;
    g.export(out)?;
    let ir = g.frame_ir(true, Some(&[0, 30, 50, 10, 12]))?;
    let lowered = ir
        .split_once("// Scheduled frame")
        .ok_or("missing lowered frame")?
        .1;
    assert!(lowered.contains("xrg.barrier") && lowered.contains("xrg.profile"));
    assert!(lowered.contains("xrg.history") && lowered.contains("34359738368"));
    assert!(!lowered.contains("\"old\""));
    let plan = g.compile_inner(true, true, Some((&[0, 30, 50, 10, 12], u64::MAX)))?;
    assert_eq!(plan.culled, [(0, "old".into())]);
    let replace = plan
        .passes
        .iter()
        .find(|p| p.index == 3)
        .ok_or("missing replacement")?;
    assert!(replace.waits.contains(&2));
    assert!(g.frame_ir(true, Some(&[0, 30, 0, 10, 12])).is_err());
    Ok(())
}

#[test]
fn rdg_frame_view_traffic_accounts_for_array_boundaries() {
    let kind = Kind::Image {
        size: [16, 8],
        mips: 4,
        layers: 3,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    assert_eq!(kind.view_bytes(3..6), (2 + 128 + 32) * 4);
    assert_eq!(kind.view_bytes(0..12), kind.bytes());
    assert_eq!(
        kind.view_bytes(3..9),
        kind.view_bytes(3..8) + kind.view_bytes(8..9)
    );
}

#[test]
fn rdg_frame_compiler_aliases_only_after_graphics_join() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let kind = Kind::Buffer { bytes: 1024 };
    let a = g.resource("a", kind, false);
    let b = g.resource("b", kind, false);
    let c = g.resource("c", Kind::Token, false);
    g.pass(
        "prepare a",
        Pipe::Compute,
        [a.all(Access::StorageWrite)],
        false,
    );
    g.pass(
        "prepare b",
        Pipe::Compute,
        [b.all(Access::StorageWrite)],
        false,
    );
    g.pass(
        "consume a",
        Pipe::Graphics,
        [a.all(Access::StorageRead), c.all(Access::Write)],
        false,
    );
    g.pass(
        "finish",
        Pipe::Graphics,
        [b.all(Access::StorageRead), c.all(Access::Read)],
        true,
    );
    let (plan, trace) = capture(|| g.compile_packed(false, Some(1024)));
    let plan = plan?;
    assert_eq!(
        plan.lifetime(a).unwrap().slot,
        plan.lifetime(b).unwrap().slot
    );
    assert!(
        trace
            .events
            .iter()
            .any(|e| e["type"] == "xrg_variant" && e["aliases"] == 1)
    );
    assert!(g.compile_packed(true, Some(1024)).is_err());
    g.depends_on(1, 0)?;
    let ir = g.frame_ir(true, None)?;
    let lowered = ir
        .split_once("// Scheduled frame")
        .ok_or("missing schedule")?
        .1;
    assert!(!lowered.contains("xrg.alias"));
    Ok(())
}

#[test]
fn rdg_wide_budget_retains_a_verified_candidate_above_the_floor() -> Result<(), String> {
    // Releasing the smaller seed first makes its slot available to
    // expand. Releasing the larger one first reserves a fourth slot.
    let mut g = FrameGraph::default();
    let mk = |g: &mut FrameGraph, size| g.resource("storage", Kind::Buffer { bytes: size }, false);
    let input = mk(&mut g, 256);
    let old = mk(&mut g, 128);
    let a = g.pass(
        "large seed",
        Pipe::Compute,
        [input.all(Access::StorageWrite)],
        false,
    );
    let b = g.pass(
        "small seed",
        Pipe::Compute,
        [old.all(Access::StorageWrite)],
        false,
    );
    let outputs = [0; 3].map(|_| mk(&mut g, 128));
    let word = mk(&mut g, 4);
    let mut writes = vec![input.all(Access::StorageRead)];
    writes.extend(outputs.map(|r| r.all(Access::StorageWrite)));
    let expand = g.pass("expand", Pipe::Compute, writes, false);
    let reduce = g.pass(
        "reduce",
        Pipe::Compute,
        [old.all(Access::StorageRead), word.all(Access::StorageWrite)],
        false,
    );
    g.depends_on(expand, b)?;
    g.depends_on(reduce, a)?;
    for r in outputs.into_iter().chain([word]) {
        g.export(r)?;
    }
    g.pass("fence", Pipe::Graphics, [], true);
    // Pairwise users force three simultaneous allocations. The largest
    // individual pair proves a bound of only two, eight bytes short.
    let [x, y, z] = [0; 3].map(|_| mk(&mut g, 8));
    for r in [x, y, z] {
        g.pass("write", Pipe::Compute, [r.all(Access::StorageWrite)], false);
    }
    for (r, s) in [(x, y), (y, z), (z, x)] {
        g.pass(
            "pair",
            Pipe::Graphics,
            [r.all(Access::StorageRead), s.all(Access::StorageRead)],
            true,
        );
    }
    // Cross the bounded search limit without adding more allocations.
    for _ in 0..54 {
        g.pass("fixed", Pipe::Graphics, [], true);
    }
    let (plan, trace) = capture(|| g.compile_packed(false, Some(668)));
    let plan = plan?;
    assert_eq!(plan.baseline_bytes, 796);
    assert_eq!(plan.lower_bound_bytes, Some(660));
    assert_eq!(plan.allocated_bytes, 668);
    assert!(!plan.minimum_storage_proven());
    let ids = plan.passes.iter().map(|p| p.index).collect::<Vec<_>>();
    assert_eq!(&ids[2..4], &[reduce, expand]);
    assert!(trace.events.iter().any(|e| e["type"] == "xrg_variant"));
    assert!(
        !trace
            .events
            .iter()
            .any(|e| e["type"] == "xrg_storage_bound")
    );
    assert!(g.compile_packed(false, Some(667)).is_err());
    Ok(())
}

#[test]
fn rdg_precompiled_order_must_prove_storage_and_yield_to_profiles() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let mut scratch = Vec::new();
    for i in 0..33 {
        let r = g.resource(format!("scratch {i}"), Kind::Buffer { bytes: 256 }, false);
        g.pass("write", Pipe::Compute, [r.all(Access::StorageWrite)], false);
        scratch.push(r);
    }
    for r in scratch {
        let output = g.resource("word", Kind::Buffer { bytes: 4 }, false);
        g.pass(
            "read",
            Pipe::Graphics,
            [r.all(Access::StorageRead), output.all(Access::StorageWrite)],
            false,
        );
        g.export(output)?;
    }
    let cap = 256 + 4 * 33;
    let (plan, trace) = capture(|| {
        let plan = g.compile_packed(false, Some(cap))?;
        observe("storage proof", &plan);
        Ok::<_, String>(plan)
    });
    let plan = plan?;
    assert_eq!(plan.allocated_bytes, cap);
    assert_eq!(plan.schedules_tested, 2);
    assert!(plan.minimum_storage_proven());
    assert!(trace.events.iter().any(|e| e["type"] == "xrg_storage_bound"
        && e["baseline_bytes"] == plan.baseline_bytes
        && e["allocated_bytes"] == cap));
    assert!(!trace.events.iter().any(|e| e["type"] == "xrg_variant"));
    trace.save_test("storage-proof")?;
    assert!(g.compile_packed(false, Some(cap - 1)).is_err());

    let (timed, trace) = capture(|| g.compile_inner(false, true, Some((&[25; 66], cap))));
    assert_eq!(timed?.allocated_bytes, cap);
    assert!(
        trace
            .events
            .iter()
            .any(|e| e["type"] == "xrg_variant" && e["measured"] == true)
    );
    assert!(
        !trace
            .events
            .iter()
            .any(|e| e["type"] == "xrg_storage_bound")
    );
    // The two producer regions cannot exchange scratch across recorded work.
    g.recorded(32);
    let (fixed, trace) = capture(|| g.compile_packed(false, None));
    let fixed = fixed?;
    assert!(fixed.allocated_bytes > cap);
    assert_eq!(fixed.passes[32].index, 32);
    assert!(trace.events.iter().any(|e| e["type"] == "xrg_variant"));
    assert!(
        !trace
            .events
            .iter()
            .any(|e| e["type"] == "xrg_storage_bound")
    );
    Ok(())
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
        order(g.recording_order("test", &[0, 1, 2, 3])?),
        [0, 2, 1, 3, 4]
    );
    assert_eq!(order(g.recording_order("test", &[1, 3])?), [0, 1, 2, 3, 4]);
    assert!(g.recording_order("test", &[2, 1]).is_err());
    Ok(())
}

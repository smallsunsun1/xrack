//! Move an independent producer to the queue frontier even when it was
//! declared later. Rebuild hazards, lifetimes and allocation after lifting
//! it. Preserve externally visible callback indices and serial order.
use super::*;

pub(in crate::rdg) fn lift(
    graph: &FrameGraph,
    plan: &Plan,
    programs: &[ProducerSpec<'_>],
    parallel: bool,
    limit: u64,
) -> Result<Plan, String> {
    // Preserve the producer frontier when a kernel consumes earlier data.
    // Input buffers are snapshotted before the independent graphics interval.
    if let [program] = programs
        && let Some(task) = graph.tasks.get(program.pass)
        && task
            .uses
            .iter()
            .any(|u| matches!(u.access, Access::StorageRead | Access::StorageReadWrite))
    {
        let position = plan
            .passes
            .iter()
            .position(|p| p.index == program.pass)
            .ok_or("culled transform")?;
        let mut outputs = 0;
        for arg in &task.uses {
            let desc = &graph.resources[arg.resource.0];
            let valid = match arg.access {
                Access::StorageRead => true,
                Access::StorageWrite | Access::StorageReadWrite => {
                    outputs += 1;
                    !desc.imported && (arg.access == Access::StorageWrite || position > 0)
                }
                _ => false,
            };
            if !valid
                || desc.sized_binding
                || !matches!(desc.kind, Kind::Buffer { .. })
                || arg.range.start != 0
                || !matches!(arg.range.end,n if n==u64::MAX||n==desc.kind.units())
            {
                return Err("expected complete storage buffers at the compute fork".into());
            }
        }
        if outputs != 1 || task.keep || task.pipe != Pipe::Compute || plan.allocated_bytes > limit {
            return Err("expected a private compute transform".into());
        }
        return Ok(plan.clone());
    }
    let mut roots = BTreeSet::new();
    for p in programs {
        let task = graph.tasks.get(p.pass).ok_or("unknown compute producer")?;
        let [output] = task.uses.as_slice() else {
            return Err("expected one producer output".into());
        };
        let desc = &graph.resources[output.resource.0];
        if !roots.insert(p.pass)
            || task.pipe != Pipe::Compute
            || !task.dependencies.is_empty()
            || task.keep
            || desc.imported
            || desc.sized_binding
            || output.access != Access::StorageWrite
            || output.range.start != 0
            || !matches!(output.range.end,n if n==u64::MAX||n==desc.kind.units())
        {
            return Err("ineligible private compute producer".into());
        }
        let pos = plan
            .passes
            .iter()
            .position(|s| s.index == p.pass)
            .ok_or("culled producer")?;
        if plan
            .lifetime(output.resource)
            .is_none_or(|r| r.first != pos)
        {
            return Err("producer output is not a fresh version".into());
        }
    }
    if roots.is_empty() {
        return Err("empty producer list".into());
    }
    let mut order = plan.passes.iter().map(|p| p.index).collect::<Vec<_>>();
    // Queue the earliest consumer's input first. Otherwise a large late
    // producer could still delay an early consumer on the same compute lane.
    let mut consumer = BTreeMap::new();
    for (i, p) in plan.passes.iter().enumerate() {
        for id in &p.dependencies {
            if roots.contains(id) {
                consumer.entry(*id).or_insert(i);
            }
        }
    }
    if consumer.len() != roots.len() {
        return Err("unused producer".into());
    }
    order.sort_by_key(|id| consumer.get(id).copied().unwrap_or(usize::MAX));
    if plan
        .passes
        .iter()
        .map(|p| p.index)
        .eq(order.iter().copied())
    {
        return Ok(plan.clone());
    }
    let mut next = FrameGraph {
        resources: graph.resources.clone(),
        tasks: Vec::with_capacity(order.len()),
    };
    let mut placed = BTreeMap::new();
    for (i, &id) in order.iter().enumerate() {
        let mut task = graph.tasks[id].clone();
        for edge in &mut task.dependencies {
            *edge = *placed.get(edge).ok_or("invalid lifted dependency")?;
        }
        next.tasks.push(task);
        placed.insert(id, i);
    }
    let mut updated = next.compile(parallel)?;
    if updated.allocated_bytes > limit {
        return Err("producer lift exceeds the transient budget".into());
    }
    if updated.passes.len() != order.len() {
        return Err("producer lift changed liveness".into());
    }
    for pass in &mut updated.passes {
        pass.index = order[pass.index];
        for i in pass.dependencies.iter_mut().chain(&mut pass.waits) {
            *i = order[*i];
        }
    }
    Ok(updated)
}

#[test]
fn rdg_lift_keeps_graph_ids_and_rejects_side_effects() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let r = g.resource("storage", Kind::Buffer { bytes: 64 }, false);
    let first = g.pass("independent", Pipe::Graphics, [], true);
    let p = g.pass(
        "generate",
        Pipe::Compute,
        [r.all(Access::StorageWrite)],
        false,
    );
    let end = g.pass("reader", Pipe::Graphics, [r.all(Access::StorageRead)], true);
    g.depends_on(end, first)?;
    let specs = [ProducerSpec {
        pass: p,
        wgsl: "",
        groups: [1; 3],
    }];
    let plan = lift(&g, &g.compile(true)?, &specs, true, 64)?;
    assert_eq!(
        plan.passes.iter().map(|p| p.index).collect::<Vec<_>>(),
        [p, first, end]
    );
    assert_eq!(plan.passes[2].waits, [p]);
    assert!(lift(&g, &g.compile(true)?, &specs, true, 63).is_err());
    g.depends_on(p, first)?;
    assert!(lift(&g, &g.compile(true)?, &specs, true, 64).is_err());
    Ok(())
}

//! Place a contiguous, dependency-closed region on the compute lane.
//! Only resources entering or leaving the region require a primary copy.
use super::*;

#[derive(Default, Debug)]
pub(super) struct Fork {
    pub start: usize,
    pub end: usize,
    pub joins: Vec<(usize, Vec<usize>)>,
    pub slots: BTreeMap<Resource, usize>,
    pub sizes: Vec<u64>,
    pub logical_bytes: u64,
    pub snapshots: BTreeSet<Resource>,
    pub image_sources: BTreeMap<Resource, usize>,
    pub publish: BTreeSet<usize>,
    pub direct: BTreeMap<Resource, usize>,
    pub direct_bytes: u64,
    pub after_compute: BTreeSet<usize>,
    pub bytes: u64,
    pub upload_bytes: u64,
    pub return_bytes: u64,
    pub internal_reads: usize,
}

impl Fork {
    pub fn window(&self, plan: &Plan) -> usize {
        self.joins.first().map_or(plan.passes.len(), |j| j.0)
    }

    pub fn seeded(&self) -> bool {
        self.start != 0 || !self.snapshots.is_empty()
    }

    /// Snapshot inputs exist at the fork. Published buffers must survive
    /// until the primary queue has consumed the last returned version. A
    /// recycled slot can only be activated by a full, clearing dispatch.
    fn place(&mut self, graph: &FrameGraph, jobs: &[Scheduled]) {
        let mut intervals = BTreeMap::new();
        let mut component = vec![0; jobs.len()];
        for (join, (_, indices)) in self.joins.iter().enumerate() {
            for &index in indices {
                component[index] = join;
            }
        }
        for (i, p) in jobs.iter().enumerate() {
            for u in &p.uses {
                let input = self.snapshots.contains(&u.resource);
                let first = if input { 0 } else { i };
                let end = if u.access.writes() && self.publish.contains(&i) {
                    jobs.len()
                } else {
                    i
                };
                let (_, last, group) =
                    intervals
                        .entry(u.resource)
                        .or_insert((first, end, Some(component[i])));
                *last = (*last).max(end);
                if *group != Some(component[i]) {
                    *group = None;
                }
            }
        }
        let mut ordered = intervals
            .into_iter()
            .map(|(id, (first, last, group))| (first, id, last, group))
            .collect::<Vec<_>>();
        ordered.sort_unstable();
        let mut available = BTreeMap::<(usize, u64), BTreeSet<(usize, usize)>>::new();
        for (first, id, last, group) in ordered {
            let desc = &graph.resources[id.0];
            let bytes = desc.kind.bytes();
            let key = group.filter(|_| !desc.dedicated).map(|g| (g, bytes));
            let reuse = key.and_then(|k| {
                let ranges = available.get_mut(&k)?;
                if ranges.first().is_some_and(|&(end, _)| end < first) {
                    ranges.pop_first().map(|(_, slot)| slot)
                } else {
                    None
                }
            });
            let slot = if let Some(slot) = reuse {
                self.after_compute.insert(first);
                slot
            } else {
                let slot = self.sizes.len();
                self.sizes.push(bytes);
                self.bytes += bytes;
                slot
            };
            if let Some(k) = key
                && last < jobs.len()
            {
                available.entry(k).or_default().insert((last, slot));
            }
            self.slots.insert(id, slot);
        }
    }

    pub fn inspect(
        graph: &FrameGraph,
        plan: &Plan,
        programs: &[ProducerSpec<'_>],
    ) -> Result<Self, String> {
        let mut region = Self::default();
        if programs.is_empty() {
            return Ok(region);
        }
        let selected: BTreeSet<_> = programs.iter().map(|s| s.pass).collect();
        if selected.len() != programs.len() {
            return Err("duplicate producer declaration".into());
        }
        region.start = plan
            .passes
            .iter()
            .position(|p| selected.contains(&p.index))
            .ok_or("no live producer")?;
        region.end = region
            .start
            .checked_add(selected.len())
            .ok_or("invalid producer count")?;
        let jobs = plan
            .passes
            .get(region.start..region.end)
            .ok_or("missing producer region")?;
        let mut numbers = BTreeMap::<usize, usize>::new();
        let mut writers = BTreeMap::new();
        let mut resources = BTreeSet::new();
        let mut neighbors = vec![Vec::<usize>::new(); jobs.len()];
        for (i, pass) in jobs.iter().enumerate() {
            if !selected.contains(&pass.index)
                || graph.tasks[pass.index].keep
                || pass.pipe != Pipe::Compute
            {
                return Err("expected a private contiguous compute region".into());
            }
            let mut output = None;
            for u in &pass.uses {
                let desc = &graph.resources[u.resource.0];
                let id = u.resource;
                let bytes = desc.kind.bytes();
                if !matches!(desc.kind, Kind::Buffer { .. })
                    || desc.sized_binding
                    || u.range.start != 0
                    || u.range.end.min(bytes) != bytes
                    || !matches!(
                        u.access,
                        Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite
                    )
                {
                    return Err("expected complete storage buffers at the compute fork".into());
                }
                if resources.insert(id) {
                    region.logical_bytes = region
                        .logical_bytes
                        .checked_add(bytes)
                        .ok_or("private storage size overflow")?;
                    if u.access != Access::StorageWrite {
                        region.snapshots.insert(id);
                        region.upload_bytes += bytes;
                    }
                } else if u.access != Access::StorageWrite && writers.contains_key(&id) {
                    region.internal_reads += 1;
                }
                if u.access.writes() && (desc.imported || output.replace(id).is_some()) {
                    return Err("each kernel requires exactly one private output".into());
                }
            }
            let dst = output.ok_or("missing compute output")?;
            writers.insert(dst, i);
            for &dep in &pass.dependencies {
                if let Some(&producer) = numbers.get(&dep) {
                    // A connected component returns as a whole. An earlier
                    // output may still be bound as an SRV by a later job.
                    neighbors[i].push(producer);
                    neighbors[producer].push(i);
                    region.after_compute.insert(i);
                }
            }
            numbers.insert(pass.index, i);
        }
        // Fold an adjacent image upload into the sealed fork encoder. A
        // snapshot with any additional consumer still needs its own copy.
        for p in plan.passes[..region.start].iter().rev() {
            let task = &graph.tasks[p.index];
            let Some(copy) = pixels::Copy::from(p, task) else {
                break;
            };
            if copy.to_image
                || !region.snapshots.contains(&copy.buffer)
                || plan
                    .lifetime(copy.buffer)
                    .is_none_or(|r| r.last >= region.end)
            {
                break;
            }
            region.image_sources.insert(copy.buffer, p.index);
        }
        // A buffer can bypass the bridge only if all remaining uses are
        // sealed draws or image copies. A single opaque reader keeps the copy.
        let mut ordinary = BTreeSet::new();
        for p in &plan.passes[region.end..] {
            if !matches!(
                graph.tasks[p.index].program,
                Some(Program::StorageDraw(_) | Program::WriteImage(_))
            ) {
                ordinary.extend(p.uses.iter().map(|u| u.resource));
            }
        }
        for (id, i) in writers {
            let life = plan.lifetime(id).ok_or("missing storage lifetime")?;
            if life.last >= region.end {
                region.publish.insert(i);
                region.return_bytes += life.bytes;
                if !life.exported && !ordinary.contains(&id) {
                    region.direct.insert(id, i);
                    region.direct_bytes += life.bytes;
                }
            }
        }
        let mut first = vec![usize::MAX; jobs.len()];
        for (pos, stage) in plan.passes.iter().enumerate().skip(region.end) {
            for dep in &stage.dependencies {
                if let Some(&slot) = numbers.get(dep) {
                    first[slot] = first[slot].min(pos);
                }
            }
        }
        let mut joins = BTreeMap::<usize, Vec<usize>>::new();
        let mut visited = vec![false; jobs.len()];
        for i in 0..jobs.len() {
            if visited[i] {
                continue;
            }
            let mut group = Vec::new();
            let mut todo = vec![i];
            let mut at = usize::MAX;
            while let Some(job) = todo.pop() {
                if std::mem::replace(&mut visited[job], true) {
                    continue;
                }
                at = at.min(first[job]);
                group.push(job);
                todo.extend(neighbors[job].iter().copied());
            }
            if at == usize::MAX {
                return Err("compute component has no primary consumer".into());
            }
            joins.entry(at).or_default().extend(group);
        }
        region.joins = joins
            .into_iter()
            .map(|(at, mut jobs)| {
                jobs.sort_unstable();
                (at, jobs)
            })
            .collect();
        let cut = region.window(plan);
        if !plan.passes[region.end..cut]
            .iter()
            .any(|p| p.pipe == Pipe::Graphics)
        {
            return Err("no independent graphics prefix".into());
        }
        // Explicit edges can force a join before the actual data read.
        // The converse would permit an unfenced private read.
        let mut published = BTreeSet::new();
        let mut pending: BTreeSet<_> = jobs
            .iter()
            .flat_map(|p| {
                p.uses
                    .iter()
                    .filter(|u| u.access.writes())
                    .map(|u| u.resource)
            })
            .collect();
        for (pos, p) in plan.passes.iter().enumerate().skip(region.end) {
            if let Ok(i) = region.joins.binary_search_by_key(&pos, |j| j.0) {
                for &slot in &region.joins[i].1 {
                    if region.publish.contains(&slot) {
                        for u in &jobs[slot].uses {
                            if u.access.writes() {
                                published.insert(u.resource);
                            }
                        }
                    }
                }
            }
            for u in &p.uses {
                if pending.remove(&u.resource) && !published.contains(&u.resource) {
                    return Err("unfenced compute output".into());
                }
            }
        }
        region.place(graph, jobs);
        Ok(region)
    }
}

// Defer a private image store up to its first dependent task. The
// original dependency list includes explicit edges and all RAW/WAR/WAW
// hazards, including an overwrite of its scratch buffer.
fn delayed_stores<'a>(
    graph: &FrameGraph,
    plan: &'a Plan,
    selected: &BTreeSet<usize>,
) -> Vec<&'a Scheduled> {
    let mut result = Vec::with_capacity(plan.passes.len());
    let mut pending = Vec::new();
    let mut delayed = BTreeSet::new();
    for p in &plan.passes {
        if p.dependencies.iter().any(|dep| delayed.contains(dep)) {
            result.append(&mut pending);
            delayed.clear();
        }
        let task = &graph.tasks[p.index];
        if matches!(task.program, Some(Program::WriteImage(_)))
            && !task.keep
            && task.dependencies.is_empty()
            && p.dependencies.iter().any(|dep| selected.contains(dep))
            && let Some(dst) = task.uses.get(1).map(|u| &graph.resources[u.resource.0])
            && !dst.imported
            && !dst.exported
            && !dst.dedicated
        {
            pending.push(p);
            delayed.insert(p.index);
        } else {
            result.push(p);
        }
    }
    result.extend(pending);
    result
}

pub(in crate::rdg) fn lift(
    graph: &FrameGraph,
    plan: &Plan,
    programs: &[ProducerSpec<'_>],
    parallel: bool,
    limit: u64,
) -> Result<Plan, String> {
    let selected: BTreeSet<_> = programs.iter().map(|p| p.pass).collect();
    if selected.len() != programs.len() || selected.is_empty() {
        return Err("expected distinct live producers".into());
    }
    let mut outside = Vec::new();
    let mut inside = Vec::new();
    let mut positions = BTreeMap::new();
    let mut consumers = BTreeMap::new();
    let mut fork = 0;
    let mut deadline = usize::MAX;
    let mut independent = true;
    for p in delayed_stores(graph, plan, &selected) {
        if selected.contains(&p.index) {
            if p.pipe != Pipe::Compute || graph.tasks[p.index].keep {
                return Err("ineligible compute pass".into());
            }
            for &dep in &p.dependencies {
                independent = false;
                if !selected.contains(&dep) {
                    let pos = *positions
                        .get(&dep)
                        .ok_or("missing input to compute region")?;
                    fork = fork.max(pos + 1);
                }
            }
            // Snapshot imported data at the declaration boundary when
            // there is no graph producer to anchor the read.
            if p.uses.iter().any(|u| u.access != Access::StorageWrite) {
                independent = false;
                if inside.is_empty() {
                    fork = fork.max(outside.len());
                }
            }
            inside.push(p.index);
        } else {
            for &dep in &p.dependencies {
                if selected.contains(&dep) {
                    deadline = deadline.min(outside.len());
                    consumers.entry(dep).or_insert(outside.len());
                }
            }
            positions.insert(p.index, outside.len());
            outside.push(p.index);
        }
    }
    if inside.len() != selected.len() || deadline == usize::MAX || fork >= deadline {
        return Err("no common compute fork before first use".into());
    }
    if independent {
        inside.sort_by_key(|id| consumers.get(id).copied().unwrap_or(usize::MAX));
    }
    let mut order = outside;
    order.splice(fork..fork, inside);
    let mut next = FrameGraph {
        resources: graph.resources.clone(),
        tasks: Vec::with_capacity(order.len()),
    };
    let mut placed = BTreeMap::new();
    for (i, &id) in order.iter().enumerate() {
        let mut task = graph.tasks[id].clone();
        task.async_eligible = selected.contains(&id);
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
    updated.culled.clone_from(&plan.culled);
    let layout = Fork::inspect(graph, &updated, programs)?;
    if parallel {
        // Every job signals once. Charge exactly one primary wait at the
        // earliest outside use of its connected component.
        for stage in &mut updated.passes[layout.end..] {
            stage.waits.clear();
        }
        for (pos, group) in layout.joins {
            let ids = group
                .into_iter()
                .map(|i| updated.passes[layout.start + i].index)
                .collect::<Vec<_>>();
            let stage = &mut updated.passes[pos];
            for &id in &ids {
                if !stage.dependencies.contains(&id) {
                    stage.dependencies.push(id);
                }
            }
            stage.waits = ids;
        }
        let mut waves = vec![0; graph.tasks.len()];
        for stage in &mut updated.passes {
            stage.wave = stage
                .dependencies
                .iter()
                .map(|&i| waves[i] + 1)
                .max()
                .unwrap_or(0);
            waves[stage.index] = stage.wave;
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

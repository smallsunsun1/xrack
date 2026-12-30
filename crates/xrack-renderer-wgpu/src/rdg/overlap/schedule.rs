//! Place a contiguous, dependency-closed region on the compute lane.
//! Only resources entering or leaving the region require a primary copy.
use super::*;

/// Native descriptors bind the selected range at offset zero. The primary
/// encoder alone addresses the parent mip, layer or buffer interval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::rdg) struct Slice {
    pub span: Range<u64>,
    pub kind: Kind,
}
impl Slice {
    pub fn new(kind: Kind, u: &Use) -> Option<Self> {
        let span = u.range.start..u.range.end.min(kind.units());
        if span.is_empty() {
            return None;
        }
        let n = span.end - span.start;
        let kind = match kind {
            Kind::Buffer { .. } if span.start.is_multiple_of(4) && n.is_multiple_of(4) => {
                Kind::Buffer { bytes: n }
            }
            Kind::Image {
                size, mips, format, ..
            } if n == 1 && mips != 0 => {
                let mip = (span.start % u64::from(mips)) as u32;
                if mip >= 32 {
                    return None;
                }
                Kind::Image {
                    size: size.map(|v| (v >> mip).max(1)),
                    mips: 1,
                    layers: 1,
                    format,
                }
            }
            Kind::Attachment { samples: 1, .. } => kind,
            _ => return None,
        };
        Some(Self { span, kind })
    }
    fn intersects(&self, u: &Use) -> bool {
        self.span.start < u.range.end && u.range.start < self.span.end
    }
}
#[derive(Clone, Default, Debug)]
pub(super) struct Fork {
    pub start: usize,
    pub end: usize,
    pub joins: Vec<(usize, Vec<usize>)>,
    pub slots: BTreeMap<Resource, usize>,
    pub kinds: Vec<Kind>,
    pub slices: BTreeMap<Resource, Slice>,
    pub image_writes: BTreeSet<Resource>,
    pub indirect: BTreeSet<Resource>,
    pub logical_bytes: u64,
    pub snapshots: BTreeSet<Resource>,
    pub image_sources: BTreeMap<Resource, usize>,
    pub uploads: BTreeMap<Resource, usize>,
    pub staged_bytes: u64,
    upload_begin: Option<usize>,
    pub publish: BTreeMap<usize, Vec<Resource>>,
    pub direct: BTreeMap<Resource, usize>,
    pub direct_bytes: u64,
    draw_inputs: BTreeMap<Resource, wgpu::BufferUsages>,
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
        self.start != 0 || !self.snapshots.is_empty() || !self.image_writes.is_empty()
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
                let end = if u.access.writes()
                    && self
                        .publish
                        .get(&i)
                        .is_some_and(|ids| ids.contains(&u.resource))
                {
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
            let kind = self.slices[&id].kind;
            let bytes = kind.bytes();
            let key = group
                .filter(|_| {
                    !desc.dedicated
                        && !self.indirect.contains(&id)
                        && matches!(desc.kind, Kind::Buffer { .. })
                })
                .map(|g| (g, bytes));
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
                let slot = self.kinds.len();
                self.kinds.push(kind);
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
            let mut outputs = 0;
            for u in &pass.uses {
                let desc = &graph.resources[u.resource.0];
                let id = u.resource;
                let slice = Slice::new(desc.kind, u).ok_or("incompatible native compute view")?;
                let bytes = slice.kind.bytes();
                let typed = matches!(graph.tasks[pass.index].program, Some(Program::Shader(_)))
                    && graph.tasks[pass.index].async_eligible;
                if u.access == Access::Indirect {
                    if bytes != 12 || !typed {
                        return Err("invalid native argument block".into());
                    }
                    region.indirect.insert(id);
                }
                let valid = match slice.kind {
                    Kind::Buffer { .. } => {
                        matches!(
                            u.access,
                            Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite
                        ) || typed && matches!(u.access, Access::Uniform | Access::Indirect)
                    }
                    Kind::Image {
                        mips: 1, layers: 1, ..
                    }
                    | Kind::Attachment { samples: 1, .. }
                        if typed =>
                    {
                        if u.access == Access::StorageWrite {
                            region.image_writes.insert(id);
                        }
                        matches!(u.access, Access::Sample | Access::StorageWrite)
                    }
                    _ => false,
                };
                if !valid || desc.sized_binding || !typed && slice.span != (0..desc.kind.units()) {
                    return Err("incompatible resource at compute fork".into());
                }
                if let Some(other) = region.slices.insert(id, slice.clone())
                    && other != slice
                {
                    return Err("conflicting private views in one interval".into());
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
                if u.access.writes() {
                    if desc.imported || !typed && outputs != 0 {
                        return Err("unrepresentable native output".into());
                    }
                    outputs += 1;
                    writers.insert(id, i);
                }
            }
            if outputs == 0 {
                return Err("missing compute output".into());
            }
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
        // Validate the fork snapshot before native execution. Any shader
        // that also accesses the argument bytes would invalidate this proof.
        if !region.indirect.is_empty()
            && jobs
                .iter()
                .flat_map(|p| &p.uses)
                .any(|u| region.indirect.contains(&u.resource) && u.access != Access::Indirect)
        {
            return Err("indirect arguments must be immutable within one native interval".into());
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
                || region.slices[&copy.buffer].span
                    != (0..graph.resources[copy.buffer.0].kind.units())
                || plan
                    .lifetime(copy.buffer)
                    .is_none_or(|r| r.last >= region.end)
            {
                break;
            }
            region.image_sources.insert(copy.buffer, p.index);
        }
        // Upload an exact, single-use input straight to this interval's
        // private slot. The upload keeps its pass ID and its original order.
        // A prior interval must retire before this slot can be populated.
        if region.image_sources.is_empty() {
            let mut seen = BTreeSet::new();
            for (pos, p) in plan.passes[..region.start].iter().enumerate().rev() {
                let task = &graph.tasks[p.index];
                let [u] = p.uses.as_slice() else { break };
                let id = u.resource;
                if !matches!(&task.program,Some(Program::Transfer(t)) if t.direct_upload())
                    || task.keep
                    || !task.dependencies.is_empty()
                {
                    break;
                }
                if !seen.insert(id)
                    || graph.resources[id.0].dedicated
                    || !region.snapshots.contains(&id)
                    || region.slices[&id].span != u.range
                    || plan.lifetime(id).is_none_or(|r| {
                        r.imported
                            || r.exported
                            || r.first != pos
                            || (r.last >= region.end && !writers.contains_key(&id))
                    })
                {
                    continue;
                }
                region.upload_begin = Some(pos);
                region.uploads.insert(id, p.index);
                let bytes = region.slices[&id].kind.bytes();
                region.staged_bytes += bytes;
                region.upload_bytes -= bytes;
            }
        }
        // A callback may take ownership of its encoder. Bind private
        // results to reflected shaders only inside a wholly managed tail.
        // Existing dedicated storage draws and copies use isolated encoders.
        let tail = &plan.passes[region.end..];
        let sealed = tail.iter().all(|p| graph.tasks[p.index].program.is_some());
        let mut ordinary = BTreeSet::new();
        for p in tail {
            for u in &p.uses {
                let Some(slice) = region.slices.get(&u.resource) else {
                    continue;
                };
                if !slice.intersects(u) {
                    continue;
                }
                let kind = graph.resources[u.resource.0].kind;
                let forwarded = match &graph.tasks[p.index].program {
                    Some(Program::StorageDraw(_) | Program::WriteImage(_)) => {
                        matches!(kind, Kind::Buffer { .. })
                            && slice.span == (0..kind.units())
                            && !u.access.writes()
                    }
                    Some(Program::Transfer(t)) if sealed && t.direct_read() => {
                        u.access == Access::CopySrc
                            && slice.span.start <= u.range.start
                            && u.range.end <= slice.span.end
                    }
                    Some(Program::Shader(_))
                        if sealed
                            && matches!(kind, Kind::Buffer { .. })
                            && matches!(
                                u.access,
                                Access::Vertex | Access::Index | Access::Indirect
                            )
                            && slice.span.start <= u.range.start
                            && u.range.end <= slice.span.end =>
                    {
                        *region
                            .draw_inputs
                            .entry(u.resource)
                            .or_insert(wgpu::BufferUsages::empty()) |=
                            execute::buffer_use(u.access).0;
                        true
                    }
                    Some(Program::Shader(_)) if sealed && slice.span == u.range => match kind {
                        Kind::Buffer { .. } => {
                            matches!(u.access, Access::StorageRead | Access::Uniform)
                        }
                        Kind::Image { .. } | Kind::Attachment { .. } => u.access == Access::Sample,
                        _ => false,
                    },
                    _ => false,
                };
                if !forwarded {
                    ordinary.insert(u.resource);
                }
            }
        }
        for (id, i) in writers {
            let life = plan.lifetime(id).ok_or("missing storage lifetime")?;
            let slice = &region.slices[&id];
            if life.exported
                || life.last >= region.end
                    && plan.passes[region.end..].iter().any(|p| {
                        p.uses
                            .iter()
                            .any(|u| u.resource == id && slice.intersects(u))
                    })
            {
                region.publish.entry(i).or_default().push(id);
                region.return_bytes += slice.kind.bytes();
                if !life.exported && !graph.resources[id.0].dedicated && !ordinary.contains(&id) {
                    region.direct.insert(id, i);
                    region.direct_bytes += slice.kind.bytes();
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
                    if let Some(ids) = region.publish.get(&slot) {
                        published.extend(ids.iter().copied());
                    }
                }
            }
            for u in &p.uses {
                if pending.contains(&u.resource)
                    && region.slices[&u.resource].intersects(u)
                    && pending.remove(&u.resource)
                    && !published.contains(&u.resource)
                {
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
pub(super) fn delayed_stores<'a>(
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
    place_order(graph, plan, programs, &order, parallel, limit)
}

impl Fork {
    /// No private handle survives its owning interval. If a later interval
    /// reads the value, publish once to the primary version at the first join.
    pub fn windows(
        graph: &FrameGraph,
        plan: &Plan,
        programs: &[ProducerSpec<'_>],
    ) -> Result<Vec<Self>, String> {
        if programs.is_empty() {
            return Ok(vec![Self::default()]);
        }
        let registry = programs
            .iter()
            .map(|p| (p.pass, *p))
            .collect::<BTreeMap<_, _>>();
        let mut regions = Vec::new();
        let mut covered = 0;
        for group in groups(plan, &registry) {
            covered += group.len();
            regions.push(Self::inspect(graph, plan, &group)?);
        }
        if covered != programs.len() {
            return Err("unknown or duplicate queue kernel".into());
        }
        if regions.len() > 1 {
            let mut next = plan.passes.len();
            for region in regions.iter_mut().rev() {
                if !region.joins.last().is_some_and(|(at, _)| *at < next) {
                    return Err("compute intervals cross an outstanding join".into());
                }
                region.direct.retain(|&id, _| {
                    let slice = &region.slices[&id];
                    !plan.passes[next..].iter().any(|p| {
                        p.uses
                            .iter()
                            .any(|u| u.resource == id && slice.intersects(u))
                    })
                });
                region.direct_bytes = region
                    .direct
                    .keys()
                    .map(|r| region.slices[r].kind.bytes())
                    .sum();
                next = region.upload_at();
            }
        }
        Ok(regions)
    }

    pub fn upload_at(&self) -> usize {
        self.upload_begin
            .unwrap_or(self.start - self.image_sources.len())
    }
}

pub(super) fn groups<'a>(
    plan: &Plan,
    registry: &BTreeMap<usize, ProducerSpec<'a>>,
) -> Vec<Vec<ProducerSpec<'a>>> {
    let mut result = Vec::new();
    let mut run = Vec::new();
    for p in &plan.passes {
        if let Some(&spec) = registry.get(&p.index) {
            run.push(spec);
        } else if !run.is_empty() {
            result.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        result.push(run)
    }
    result
}

#[derive(Default, Debug)]
pub(super) struct Scratch {
    pub kinds: Vec<Kind>,
    pub image_writes: BTreeSet<usize>,
    pub extra: BTreeMap<usize, wgpu::BufferUsages>,
    pub slots: Vec<Vec<usize>>,
    pub bytes: u64,
}
impl Scratch {
    /// Every earlier consumer has joined before a later fork starts.
    /// Matching descriptors may therefore use the same private allocation.
    pub fn new(graph: &FrameGraph, regions: &[Fork]) -> Result<Self, String> {
        let mut result = Self::default();
        let mut shared = std::collections::HashMap::<(Kind, usize), usize>::new();
        for r in regions {
            let dedicated = r
                .slots
                .iter()
                .filter_map(|(id, &slot)| graph.resources[id.0].dedicated.then_some(slot))
                .collect::<BTreeSet<_>>();
            let mut counts = std::collections::HashMap::<Kind, usize>::new();
            let mut slots = Vec::with_capacity(r.kinds.len());
            for (i, &kind) in r.kinds.iter().enumerate() {
                let bytes = kind.bytes();
                let slot = if dedicated.contains(&i) {
                    result.kinds.len()
                } else {
                    let ordinal = counts.entry(kind).or_default();
                    let slot = *shared.entry((kind, *ordinal)).or_insert(result.kinds.len());
                    *ordinal += 1;
                    slot
                };
                if slot == result.kinds.len() {
                    result.bytes = result
                        .bytes
                        .checked_add(bytes)
                        .ok_or("compute scratch overflow")?;
                    result.kinds.push(kind);
                }
                slots.push(slot);
            }
            for id in &r.image_writes {
                result.image_writes.insert(slots[r.slots[id]]);
            }
            let mut require = |id: &Resource, usage| {
                let physical = slots[r.slots[id]];
                *result
                    .extra
                    .entry(physical)
                    .or_insert(wgpu::BufferUsages::empty()) |= usage;
            };
            for id in &r.indirect {
                require(id, wgpu::BufferUsages::INDIRECT);
            }
            for (id, &usage) in &r.draw_inputs {
                if r.direct.contains_key(id) {
                    require(id, usage);
                }
            }
            result.slots.push(slots);
        }
        Ok(result)
    }
}

pub(super) fn place_order(
    graph: &FrameGraph,
    plan: &Plan,
    programs: &[ProducerSpec<'_>],
    order: &[usize],
    parallel: bool,
    limit: u64,
) -> Result<Plan, String> {
    let selected = programs
        .iter()
        .map(|spec| spec.pass)
        .collect::<BTreeSet<_>>();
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
    let layouts = Fork::windows(graph, &updated, programs)?;
    if parallel {
        // Preserve inbound compute waits. Each primary join waits only
        // for components whose first outside consumer starts here.
        for stage in &mut updated.passes {
            if !stage.on_compute {
                stage.waits.clear();
            }
        }
        for layout in layouts {
            for (pos, group) in layout.joins {
                let ids = group
                    .into_iter()
                    .map(|i| updated.passes[layout.start + i].index)
                    .collect::<Vec<_>>();
                let stage = &mut updated.passes[pos];
                for &id in &ids {
                    if !stage.dependencies.contains(&id) {
                        stage.dependencies.push(id)
                    }
                }
                stage.waits.extend(ids);
            }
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
        grid: Grid::Direct([1; 3]),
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

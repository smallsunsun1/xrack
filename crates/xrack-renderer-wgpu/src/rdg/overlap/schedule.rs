//! Place a contiguous, dependency-closed region on the compute lane.
//! Only resources entering or leaving the region require a primary copy.
use super::*;

/// Native descriptors bind the selected range at offset zero. The primary
/// encoder alone addresses the parent mip, layer or buffer interval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::rdg) struct Slice {
    pub span: Range<u64>,
    stride: u64,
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
            } if mips != 0 => {
                let levels = u64::from(mips);
                let mip = (span.start % levels) as u32;
                let last = ((span.end - 1) % levels) as u32;
                let layers =
                    u32::try_from((span.end - 1) / levels - span.start / levels + 1).ok()?;
                // A multi-layer linear span is rectangular only when it
                // contains the complete mip chain of each selected layer.
                if mip >= 32 || (layers > 1 && (mip != 0 || last + 1 != mips)) {
                    return None;
                }
                let count = last + 1 - mip;
                if u.access != Access::Sample && count != 1 {
                    return None;
                }
                Kind::Image {
                    size: size.map(|v| (v >> mip).max(1)),
                    mips: count,
                    layers,
                    format,
                }
            }
            Kind::Attachment { samples: 1, .. } => kind,
            _ => return None,
        };
        Some(Self {
            span,
            kind,
            stride: 0,
        })
    }
    /// A texture descriptor can have several disjoint graph operands.
    /// Reassemble only the exact layer stride validated by reflection.
    fn binding(kind: Kind, uses: &[Use]) -> Result<Self, String> {
        let first = uses.first().ok_or("empty native view")?;
        let mut slice = Self::new(kind, first).ok_or("incompatible native compute view")?;
        if uses.len() == 1 {
            return Ok(slice);
        }
        let (Kind::Image { mips, .. }, Kind::Image { layers, .. }) = (kind, &mut slice.kind) else {
            return Err("strided binding requires a texture".into());
        };
        let stride = u64::from(mips);
        if *layers != 1
            || !uses.iter().enumerate().all(|(i, u)| {
                let delta = i as u64 * stride;
                u.resource == first.resource
                    && u.access == first.access
                    && u.range == (first.range.start + delta..first.range.end + delta)
            })
        {
            return Err("invalid layered binding operands".into());
        }
        *layers = u32::try_from(uses.len()).map_err(|e| e.to_string())?;
        slice.stride = stride;
        slice.span.end += u64::from(*layers - 1) * stride;
        Ok(slice)
    }
    pub(super) fn ranges(&self) -> impl Iterator<Item = Range<u64>> + '_ {
        let (width, rows) = match self.kind {
            Kind::Image { mips, layers, .. } if self.stride != 0 => (u64::from(mips), layers),
            _ => (self.span.end - self.span.start, 1),
        };
        (0..rows).map(move |row| {
            let start = self.span.start + u64::from(row) * self.stride;
            start..start + width
        })
    }
    fn touches(&self, range: &Range<u64>) -> bool {
        if self.span.start >= range.end || range.start >= self.span.end {
            return false;
        }
        if let Kind::Image { mips, .. } = self.kind
            && self.stride != 0
        {
            let offset = range.start.saturating_sub(self.span.start);
            let row = self.span.start + (offset / self.stride) * self.stride;
            return range.start < row + u64::from(mips) || range.end > row + self.stride;
        }
        true
    }
    fn intersects(&self, u: &Use) -> bool {
        self.touches(&u.range)
    }
    fn intersects_slice(&self, other: &Self) -> bool {
        self.touches(&other.span) && other.ranges().any(|r| self.touches(&r))
    }
}
/// Read views can overlap. The variant keeps snapshots with the same
/// start and different extents distinct. Writable overlaps must be exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::rdg) struct ViewKey {
    pub resource: Resource,
    pub start: u64,
    variant: u64,
}
impl ViewKey {
    pub fn of(u: &Use) -> Self {
        Self {
            resource: u.resource,
            start: u.range.start,
            variant: 0,
        }
    }
    pub fn base(resource: Resource) -> Self {
        Self::at(resource, 0)
    }
    pub fn at(resource: Resource, start: u64) -> Self {
        Self {
            resource,
            start,
            variant: 0,
        }
    }
    fn range(resource: Resource) -> std::ops::RangeInclusive<Self> {
        Self::base(resource)..=Self {
            resource,
            start: u64::MAX,
            variant: u64::MAX,
        }
    }
}

#[derive(Clone, Default, Debug)]
pub(in crate::rdg) struct Fork {
    pub start: usize,
    pub end: usize,
    pub joins: Vec<(usize, Vec<usize>)>,
    pub slots: BTreeMap<ViewKey, usize>,
    pub operands: Vec<Vec<ViewKey>>,
    pub kinds: Vec<Kind>,
    pub slices: BTreeMap<ViewKey, Slice>,
    pub storage_images: BTreeSet<ViewKey>,
    pub reused_images: BTreeSet<ViewKey>,
    pub full_store: BTreeSet<ViewKey>,
    pub preserve: BTreeSet<ViewKey>,
    pub indirect: BTreeSet<ViewKey>,
    pub logical_bytes: u64,
    pub snapshots: BTreeSet<ViewKey>,
    pub image_sources: BTreeMap<ViewKey, usize>,
    pub uploads: BTreeMap<ViewKey, usize>,
    pub staged_bytes: u64,
    upload_begin: Option<usize>,
    pub publish: BTreeMap<usize, Vec<ViewKey>>,
    pub direct: BTreeMap<ViewKey, usize>,
    pub direct_bytes: u64,
    draw_inputs: BTreeMap<ViewKey, wgpu::BufferUsages>,
    pub after_compute: BTreeSet<usize>,
    pub bytes: u64,
    pub upload_bytes: u64,
    pub return_bytes: u64,
    pub internal_reads: usize,
    pub boundary_joins: usize,
}

impl Fork {
    /// A primary consumer can bind an offset within a returned buffer.
    pub fn direct_view(&self, u: &Use) -> Option<ViewKey> {
        let (&id, _) = self
            .direct
            .range(ViewKey::base(u.resource)..=ViewKey::of(u))
            .next_back()?;
        (u.range.end <= self.slices[&id].span.end).then_some(id)
    }

    pub fn window(&self, plan: &Plan) -> usize {
        self.joins.first().map_or(plan.passes.len(), |j| j.0)
    }

    pub fn seeded(&self) -> bool {
        self.start != 0 || !self.snapshots.is_empty() || !self.storage_images.is_empty()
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
            for (u, &id) in p.uses.iter().zip(&self.operands[i]) {
                let input = self.snapshots.contains(&id);
                let first = if input { 0 } else { i };
                let end = if u.access.writes()
                    && self.publish.get(&i).is_some_and(|ids| ids.contains(&id))
                {
                    jobs.len()
                } else {
                    i
                };
                let (_, last, group) =
                    intervals
                        .entry(id)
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
        let mut available =
            std::collections::HashMap::<(usize, Kind), BTreeSet<(usize, usize)>>::new();
        for (first, id, last, group) in ordered {
            let desc = &graph.resources[id.resource.0];
            let kind = self.slices[&id].kind;
            let bytes = kind.bytes();
            let key = group
                .filter(|_| {
                    !desc.dedicated
                        && !self.indirect.contains(&id)
                        && match kind {
                            Kind::Buffer { .. } => true,
                            Kind::Image {
                                format, mips: 1, ..
                            }
                            | Kind::Attachment {
                                format, samples: 1, ..
                            } => !format.is_depth_stencil_format(),
                            _ => false,
                        }
                })
                .map(|g| (g, kind));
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
                // The replacement does not exist at fork time. Initialize
                // it at the first dispatch after the old owner's last read.
                if !matches!(kind, Kind::Buffer { .. }) {
                    debug_assert!(!self.snapshots.contains(&id));
                    self.reused_images.insert(id);
                }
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
            let mut keys = Vec::with_capacity(pass.uses.len());
            while let Some(u) = pass.uses.get(keys.len()) {
                let desc = &graph.resources[u.resource.0];
                let rows = graph.tasks[pass.index].binding_rows(keys.len());
                let bindings = pass
                    .uses
                    .get(keys.len()..keys.len() + rows)
                    .ok_or("truncated native view")?;
                let slice = Slice::binding(desc.kind, bindings)?;
                let mut id = ViewKey::of(u);
                for (&key, other) in region.slices.range(ViewKey::range(id.resource)) {
                    if *other == slice {
                        id = key;
                        continue;
                    }
                    if (u.access.writes() || writers.contains_key(&key))
                        && other.intersects_slice(&slice)
                    {
                        return Err(
                            "partially overlapping writes require separate queue intervals".into(),
                        );
                    }
                    if key.start == id.start && key.variant == 0 {
                        id.variant = slice.span.end;
                    }
                }
                keys.extend(std::iter::repeat_n(id, rows));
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
                    Kind::Image { .. } | Kind::Attachment { samples: 1, .. } if typed => {
                        if u.access != Access::Sample {
                            region.storage_images.insert(id);
                        }
                        matches!(
                            u.access,
                            Access::Sample
                                | Access::StorageWrite
                                | Access::StorageRead
                                | Access::StorageReadWrite
                        )
                    }
                    _ => false,
                };
                if !valid || !typed && (desc.sized_binding || slice.span != (0..desc.kind.units()))
                {
                    return Err("incompatible resource at compute fork".into());
                }
                region.slices.insert(id, slice.clone());
                if resources.insert(id) {
                    if let Some(Program::Shader(shader)) = &graph.tasks[pass.index].program
                        && shader.full_store == Some(keys.len() - rows)
                    {
                        region.full_store.insert(id);
                    }
                    region.logical_bytes = region
                        .logical_bytes
                        .checked_add(bytes)
                        .ok_or("private storage size overflow")?;
                    // A renderer-owned full-buffer store can publish without
                    // first copying the old contents. External partial writes
                    // must preserve every byte not covered by the dispatch.
                    let full_buffer = matches!(slice.kind, Kind::Buffer { .. })
                        && region.full_store.contains(&id)
                        && slice.span == (0..desc.kind.units());
                    if u.access != Access::StorageWrite || (desc.imported && !full_buffer) {
                        region.snapshots.insert(id);
                        region.upload_bytes += bytes;
                    }
                } else if u.access != Access::StorageWrite && writers.contains_key(&id) {
                    region.internal_reads += 1;
                }
                if u.access.writes() {
                    if desc.imported {
                        region.preserve.insert(id);
                    }
                    if !typed && (desc.imported || outputs != 0) {
                        return Err("unrepresentable native output".into());
                    }
                    outputs += 1;
                    writers.insert(id, i);
                }
            }
            region.operands.push(keys);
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
        // Only the checked snapshot may be sanitized. A wider, read-only
        // descriptor can start at the same byte and still own a different
        // snapshot. Compare the resolved operand keys, including variants.
        if !region.indirect.is_empty()
            && jobs
                .iter()
                .zip(&region.operands)
                .flat_map(|(p, keys)| p.uses.iter().zip(keys))
                .any(|(u, key)| region.indirect.contains(key) && u.access != Access::Indirect)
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
                || region.slices.range(ViewKey::range(copy.buffer)).count() != 1
                || !region.snapshots.contains(&ViewKey::base(copy.buffer))
                || region.slices[&ViewKey::base(copy.buffer)].span
                    != (0..graph.resources[copy.buffer.0].kind.units())
                || plan
                    .lifetime(copy.buffer)
                    .is_none_or(|r| r.last >= region.end)
            {
                break;
            }
            region
                .image_sources
                .insert(ViewKey::base(copy.buffer), p.index);
        }
        // Upload an exact, single-use input straight to this interval's
        // private slot. The upload keeps its pass ID and its original order.
        // A prior interval must retire before this slot can be populated.
        if region.image_sources.is_empty() {
            let mut seen = BTreeSet::new();
            for (pos, p) in plan.passes[..region.start].iter().enumerate().rev() {
                let task = &graph.tasks[p.index];
                let [u] = p.uses.as_slice() else { break };
                let id = ViewKey::of(u);
                if !matches!(&task.program,Some(Program::Transfer(t)) if t.direct_upload())
                    || task.keep
                    || !task.dependencies.is_empty()
                {
                    break;
                }
                if !seen.insert(id)
                    || graph.resources[id.resource.0].dedicated
                    || !region.snapshots.contains(&id)
                    || region.slices[&id].span != u.range
                    || region
                        .slices
                        .range(ViewKey::range(id.resource))
                        .any(|(key, other)| *key != id && other.intersects(u))
                    || plan.lifetime(id.resource).is_none_or(|r| {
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
                for (&id, slice) in region.slices.range(ViewKey::range(u.resource)) {
                    if !slice.intersects(u) {
                        continue;
                    }
                    let kind = graph.resources[u.resource.0].kind;
                    let forwarded = slice.stride == 0
                        && match &graph.tasks[p.index].program {
                            Some(Program::StorageDraw(_) | Program::WriteImage(_)) => {
                                matches!(kind, Kind::Buffer { .. })
                                    && slice.span == (0..kind.units())
                                    && !u.access.writes()
                            }
                            Some(Program::Transfer(t)) if sealed && t.direct_read() => {
                                u.access == Access::CopySrc
                                    && (matches!(kind, Kind::Buffer { .. })
                                        || slice.span == u.range)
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
                                    .entry(id)
                                    .or_insert(wgpu::BufferUsages::empty()) |=
                                    execute::buffer_use(u.access).0;
                                true
                            }
                            Some(Program::Shader(_)) if sealed && slice.span == u.range => {
                                match kind {
                                    Kind::Buffer { .. } => {
                                        matches!(u.access, Access::StorageRead | Access::Uniform)
                                    }
                                    Kind::Image { .. } | Kind::Attachment { .. } => {
                                        u.access == Access::Sample
                                    }
                                    _ => false,
                                }
                            }
                            _ => false,
                        };
                    if !forwarded {
                        ordinary.insert(id);
                    }
                }
            }
        }
        for (id, i) in writers {
            let life = plan
                .lifetime(id.resource)
                .ok_or("missing storage lifetime")?;
            let slice = &region.slices[&id];
            if life.imported
                || life.exported
                || life.last >= region.end
                    && plan.passes[region.end..].iter().any(|p| {
                        p.uses
                            .iter()
                            .any(|u| u.resource == id.resource && slice.intersects(u))
                    })
            {
                region.publish.entry(i).or_default().push(id);
                region.return_bytes += slice.kind.bytes();
                if !life.imported
                    && !life.exported
                    && !graph.resources[id.resource.0].dedicated
                    && !ordinary.contains(&id)
                {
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
                if !group.iter().any(|i| region.publish.contains_key(i)) {
                    return Err("compute component has no primary consumer".into());
                }
                at = plan.passes.len();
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
            .flat_map(|p| p.uses.iter().filter(|u| u.access.writes()).map(ViewKey::of))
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
                for (&id, slice) in region.slices.range(ViewKey::range(u.resource)) {
                    if slice.intersects(u) && pending.remove(&id) && !published.contains(&id) {
                        return Err("unfenced compute output".into());
                    }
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
    versions: &Versions,
    plan: &Plan,
    programs: &[ProducerSpec<'_>],
    parallel: bool,
    limit: u64,
) -> Result<Plan, String> {
    let selected: BTreeSet<_> = programs.iter().map(|p| p.pass).collect();
    if selected.len() != programs.len() || selected.is_empty() {
        return Err("expected distinct live producers".into());
    }
    let mut outside = Vec::with_capacity(plan.passes.len());
    let mut inside = Vec::with_capacity(selected.len());
    let mut positions = vec![usize::MAX; graph.tasks.len()];
    let mut consumers = vec![usize::MAX; graph.tasks.len()];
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
                    let pos = positions[dep];
                    if pos == usize::MAX {
                        return Err("missing input to compute region".into());
                    }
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
                    consumers[dep] = consumers[dep].min(outside.len());
                }
            }
            positions[p.index] = outside.len();
            outside.push(p.index);
        }
    }
    if deadline == usize::MAX
        && inside.iter().any(|&i| {
            graph.tasks[i].uses.iter().any(|u| {
                u.access.writes()
                    && plan
                        .lifetime(u.resource)
                        .is_some_and(|r| r.imported || r.exported)
            })
        })
    {
        deadline = outside.len();
    }
    if inside.len() != selected.len() || deadline == usize::MAX || fork >= deadline {
        return Err("no common compute fork before first use".into());
    }
    if independent {
        inside.sort_by_key(|&id| consumers[id]);
    }
    let mut order = outside;
    order.splice(fork..fork, inside);
    place_order(graph, versions, plan, programs, &order, parallel, limit)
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
                if next < plan.passes.len()
                    && region.joins.last().is_some_and(|(at, _)| *at >= next)
                {
                    // The next fork can overwrite the same private scratch.
                    // Publish any still-live components on the primary queue
                    // before its first snapshot, even when their real readers
                    // occur later. Earlier joins keep their original waits.
                    if next >= plan.passes.len()
                        || next <= region.end
                        || !plan.passes[region.end..next]
                            .iter()
                            .any(|p| p.pipe == Pipe::Graphics)
                    {
                        return Err("no graphics work before the next compute fork".into());
                    }
                    let at = region.joins.partition_point(|(pos, _)| *pos < next);
                    let mut jobs = region
                        .joins
                        .drain(at..)
                        .flat_map(|(_, jobs)| jobs)
                        .collect::<Vec<_>>();
                    jobs.sort_unstable();
                    region.boundary_joins = jobs.len();
                    region.joins.push((next, jobs));
                }
                region.direct.retain(|&id, _| {
                    let slice = &region.slices[&id];
                    !plan.passes[next..].iter().any(|p| {
                        p.uses
                            .iter()
                            .any(|u| u.resource == id.resource && slice.intersects(u))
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
    pub storage_images: BTreeSet<usize>,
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
                .filter_map(|(id, &slot)| graph.resources[id.resource.0].dedicated.then_some(slot))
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
            for id in &r.storage_images {
                result.storage_images.insert(slots[r.slots[id]]);
            }
            let mut require = |id: &ViewKey, usage| {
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
    versions: &Versions,
    plan: &Plan,
    programs: &[ProducerSpec<'_>],
    order: &[usize],
    parallel: bool,
    limit: u64,
) -> Result<Plan, String> {
    // A trial changes the order and lane membership, never the program
    // or its reaching definitions. Verify the original live set and every
    // physical hazard before reusing the immutable range analysis.
    if order.len() != plan.passes.len() || order.len() != versions.declared.len() {
        return Err("producer lift changed liveness".into());
    }
    let mut rank = vec![usize::MAX; graph.tasks.len()];
    for (i, &id) in order.iter().enumerate() {
        if id >= rank.len() || rank[id] != usize::MAX {
            return Err("invalid lifted pass".into());
        }
        rank[id] = i;
    }
    for p in &plan.passes {
        if rank[p.index] == usize::MAX || p.dependencies.iter().any(|&id| rank[id] >= rank[p.index])
        {
            return Err("invalid lifted dependency".into());
        }
    }
    let mut mask = vec![false; graph.tasks.len()];
    for spec in programs {
        let id = spec.pass;
        if id >= rank.len()
            || rank[id] == usize::MAX
            || std::mem::replace(&mut mask[id], true)
            || graph.tasks[id].pipe != Pipe::Compute
            || graph.tasks[id].keep
            || graph.tasks[id].recorded
        {
            return Err("invalid queue assignment".into());
        }
    }
    // Queue clocks, alias ownership and wait sites belong to this order.
    // Each worker owns its edge changes, even for disjoint subresources.
    let queues = if parallel {
        QueueAssignment::Selected(&mask)
    } else {
        QueueAssignment::Primary
    };
    let mut updated = graph.place(queues, versions, &mut versions.edges.clone(), order, None)?;
    if updated.allocated_bytes > limit {
        return Err("producer lift exceeds the transient budget".into());
    }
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
                // A graph-external consumer has no task ID. The submission
                // tail waits and publishes the result before signalling.
                if pos == updated.passes.len() {
                    continue;
                }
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
                // At a boundary join the next declaration may itself be a
                // producer. The release is observed by the first primary
                // command after that boundary. Never attach a same-lane wait.
                let receiver = updated.passes[pos..]
                    .iter_mut()
                    .find(|p| !p.on_compute)
                    .ok_or("missing primary join receiver")?;
                for id in ids {
                    if !receiver.dependencies.contains(&id) {
                        receiver.dependencies.push(id);
                    }
                    if !receiver.waits.contains(&id) {
                        receiver.waits.push(id);
                    }
                }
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
    let plan = lift(&g, &g.versions()?, &g.compile(true)?, &specs, true, 64)?;
    assert_eq!(
        plan.passes.iter().map(|p| p.index).collect::<Vec<_>>(),
        [p, first, end]
    );
    assert_eq!(plan.passes[2].waits, [p]);
    assert!(lift(&g, &g.versions()?, &g.compile(true)?, &specs, true, 63).is_err());
    g.depends_on(p, first)?;
    assert!(lift(&g, &g.versions()?, &g.compile(true)?, &specs, true, 64).is_err());
    Ok(())
}

#[test]
fn rdg_queue_trials_reuse_versions_and_recheck_the_live_order() -> Result<(), String> {
    let mut g = FrameGraph::default();
    let data = g.resource("versions", Kind::Buffer { bytes: 64 }, false);
    let dead = g.pass(
        "overwritten",
        Pipe::Compute,
        [data.all(Access::StorageWrite)],
        false,
    );
    let write = g.pass(
        "write",
        Pipe::Compute,
        [data.all(Access::StorageWrite)],
        false,
    );
    let read = g.pass(
        "observe",
        Pipe::Graphics,
        [data.at(0..32, Access::StorageRead)],
        true,
    );
    let update = g.pass(
        "replace",
        Pipe::Compute,
        [data.at(16..64, Access::StorageWrite)],
        false,
    );
    g.export(data)?;
    let independent = g.pass("separate", Pipe::Graphics, [], true);
    let plan = g.compile(false)?;
    let versions = g.versions()?;
    let place = |order: &[usize]| place_order(&g, &versions, &plan, &[], order, false, 64);
    assert_eq!(plan.culled, [(dead, "overwritten".into())]);
    let other = place(&[independent, write, read, update])?;
    assert_eq!(other.culled, plan.culled);
    assert!(other.passes[3].dependencies.contains(&read));
    // The replacement cuts only part of the previous read. That WAR
    // edge is physical, so looking only at the SSA inputs would miss it.
    assert!(place(&[write, update, read, independent]).is_err());
    assert!(place(&[read, write, update, independent]).is_err());
    assert!(place(&[write, read, update, dead]).is_err());
    assert!(place(&[write, read, update, update]).is_err());
    assert!(place(&[write, read, update]).is_err());
    let again = place(&versions.declared)?;
    assert_eq!(again.passes, plan.passes);
    assert_eq!(again.slots, plan.slots);
    Ok(())
}

//! Stream only visible LOD chains. Each level occupies consecutive pages,
//! keeping the indirect draw ABI identical to resident geometry.
use super::*;
mod forest;
use std::collections::BTreeSet;
use xrack_assets::AssetPool;
use xrack_runtime::SceneScope;

const RECORD: usize = 112;
const PAGE_BYTES: usize = PAGE_VERTICES * RECORD;
type Key = (usize, usize);

#[derive(Clone, Copy, Default)]
struct Block {
    start: usize,
    pages: usize,
    uploaded: usize,
}
impl Block {
    fn complete(self) -> bool {
        self.uploaded == self.pages
    }
}
pub(super) struct Residency {
    source: GeometryStream,
    base: usize,
    pub(super) demand: Buffer,
    result: Buffer,
    flight: Option<mpsc::Receiver<std::result::Result<(), wgpu::BufferAsyncError>>>,
    again: bool,
    blocks: BTreeMap<usize, Block>,
    rejected: BTreeSet<usize>,
    jobs: AssetPool<Key, Vec<u8>>,
    scope: SceneScope,
    forest: Option<forest::Cut>,
}

pub(super) fn pack(data: &mut Vec<u8>, level: usize, vertices: &[Vertex]) {
    for v in vertices {
        xyz(data, v.position, 1.);
        xyz(data, v.normal, 0.);
        floats(data, [v.uv[0], v.uv[1], level as f32, 0.]);
        words(data, v.bones);
        floats(data, v.weights);
    }
}

// Validate and pack on the IO worker, before the page competes for a
// resident slot. Never retain both representations in the CPU page pool.
fn ready_page(
    vertices: Vec<Vertex>,
    expected: usize,
    level: usize,
    joints: u32,
    skinned: bool,
    kind: &str,
) -> Result<Vec<u8>> {
    if expected > PAGE_VERTICES
        || vertices.len() != expected
        || Batch::validate_joints(&vertices, joints).is_err()
        || (!skinned
            && vertices
                .iter()
                .any(|v| v.weights != [1., 0., 0., 0., 0., 0., 0., 0.]))
    {
        return Err(format!("invalid {kind} page"));
    }
    let mut bytes = Vec::with_capacity(expected * RECORD);
    pack(&mut bytes, level, &vertices);
    Ok(bytes)
}

impl Residency {
    pub(super) fn new(
        d: &Device,
        source: GeometryStream,
        c: &Catalog,
        arena: Option<crate::scene3d::world::paging::arena::Binding>,
    ) -> Self {
        let base = arena.as_ref().map_or(c.vertices, |a| a.base());
        let forest = source
            .tree
            .as_ref()
            .map(|tree| forest::Cut::new(d, tree.clone(), arena));
        let size = source
            .tree
            .as_ref()
            .map_or(c.ranges.len() + 1, |t| t.nodes.len() + 5) as u64
            * 4;
        let make = |usage, label| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let demand = make(
            Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
            "Geometry demand",
        );
        let result = make(
            Use::MAP_READ | Use::COPY_DST,
            "Geometry visibility readback",
        );
        let jobs = AssetPool::new(source.cpu_bytes(), 4);
        Self {
            source,
            base,
            forest,
            demand,
            result,
            flight: None,
            again: false,
            blocks: BTreeMap::new(),
            rejected: BTreeSet::new(),
            jobs,
            scope: SceneScope::new(),
        }
    }
    pub(super) fn retry(&mut self) {
        self.scope = SceneScope::new();
        self.jobs.trim();
        self.rejected.clear();
        self.again = true;
    }
    pub(super) fn readback(&mut self, enc: &mut wgpu::CommandEncoder) {
        if self.flight.is_some() {
            self.again = true;
            return;
        }
        enc.copy_buffer_to_buffer(&self.demand, 0, &self.result, 0, self.result.size());
        let (tx, rx) = mpsc::sync_channel(1);
        enc.map_buffer_on_submit(&self.result, wgpu::MapMode::Read, .., move |v| {
            let _ = tx.send(v);
        });
        self.flight = Some(rx);
        self.again = false;
    }
    fn plan(&mut self, c: &Catalog, counts: &[u32], stats: &mut Statistics) -> bool {
        let mut active: Vec<_> = counts
            .iter()
            .take(c.ranges.len())
            .enumerate()
            .filter(|(_, n)| **n != 0)
            .map(|(i, &n)| (std::cmp::Reverse(n), i))
            .collect();
        active.sort_unstable();
        let mut spare = self.source.budget.pages as usize;
        let mut selected = BTreeMap::new();
        // Highest visible instance count wins. If a requested level does
        // not fit, walk down its chain, ending at the always-present root.
        for (_, wanted) in active {
            let end = c.ranges[wanted][3] as usize;
            for (index, range) in c.ranges.iter().enumerate().take(end - 1).skip(wanted) {
                if selected.contains_key(&index) {
                    break;
                }
                let pages = (range[1] as usize).div_ceil(PAGE_VERTICES);
                if pages <= spare && !self.rejected.contains(&index) {
                    spare -= pages;
                    selected.insert(index, pages);
                    break;
                }
            }
        }
        // Use leftover pages for one cheap ancestor per active chain.
        // Never displace requested levels to do so.
        for level in selected.keys().copied().collect::<Vec<_>>() {
            let ancestor = c.ranges[level][3] as usize - 2;
            if ancestor <= level
                || self.rejected.contains(&ancestor)
                || selected.contains_key(&ancestor)
            {
                continue;
            }
            let n = (c.ranges[ancestor][1] as usize).div_ceil(PAGE_VERTICES);
            if n <= spare && n <= self.source.budget.pages as usize / 4 {
                selected.insert(ancestor, n);
                spare -= n;
            }
        }
        // Keep allocations stable if the selected set is unchanged. On a
        // change, retain existing extents first; compact only on fragmentation.
        let mut next = BTreeMap::new();
        let mut occupied = vec![false; self.source.budget.pages as usize];
        for &i in selected.keys() {
            if let Some(&block) = self.blocks.get(&i) {
                occupied[block.start..block.start + block.pages].fill(true);
                next.insert(i, block);
            }
        }
        for (&i, &pages) in &selected {
            if next.contains_key(&i) {
                continue;
            }
            let mut run = 0;
            let start = occupied
                .iter()
                .position(|&used| {
                    run = if used { 0 } else { run + 1 };
                    run == pages
                })
                .map(|last| last + 1 - pages);
            let Some(start) = start else {
                next.clear();
                let mut start = 0;
                for (&key, &pages) in &selected {
                    let uploaded = self
                        .blocks
                        .get(&key)
                        .filter(|b| b.start == start)
                        .map_or(0, |b| b.uploaded);
                    next.insert(
                        key,
                        Block {
                            start,
                            pages,
                            uploaded,
                        },
                    );
                    start += pages;
                }
                break;
            };
            occupied[start..start + pages].fill(true);
            next.insert(
                i,
                Block {
                    start,
                    pages,
                    uploaded: 0,
                },
            );
        }
        let mut changed = false;
        for (&level, b) in &self.blocks {
            if next.get(&level).is_none_or(|n| n.start != b.start) {
                stats.geometry_evictions += b.uploaded as u64;
                changed |= b.complete();
            }
        }
        self.blocks = next;
        changed
    }
    fn fail(&mut self, i: usize, why: String, stats: &mut Statistics) {
        self.blocks.remove(&i);
        self.rejected.insert(i);
        stats.geometry_failures += 1;
        stats.geometry_error = Some(why);
        self.again = true;
    }
    pub(super) fn update(
        &mut self,
        q: &Queue,
        c: &Catalog,
        batch: &Batch,
        mesh: &Buffer,
        ranges: &Buffer,
        stats: &mut Statistics,
    ) -> Result<bool> {
        let mut changed = false;
        if let Some(cut) = self.forest.as_mut() {
            cut.submitted = false;
            changed |= cut.predict(q, c.prediction);
        }
        stats.geometry_pool_bytes = self.source.budget.pages as u64 * PAGE_BYTES as u64;
        if let Some(rx) = &self.flight {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    let bytes = self
                        .result
                        .slice(..)
                        .get_mapped_range()
                        .map_err(|e| e.to_string())?;
                    let counts: Vec<_> = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|v| u32::from_le_bytes(*v))
                        .collect();
                    drop(bytes);
                    self.result.unmap();
                    self.flight = None;
                    stats.geometry_feedback += 1;
                    if self.clustered() {
                        changed |= self.plan_clusters(&counts, stats);
                    } else {
                        stats.geometry_visible_instances = counts[..c.ranges.len()].iter().sum();
                        stats.geometry_fallback_instances = counts[c.ranges.len()];
                        changed |= self.plan(c, &counts, stats);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                _ => return Err("geometry feedback unavailable".into()),
            }
        }
        for ((i, _), why) in self.jobs.poll() {
            if self.blocks.contains_key(&i) {
                self.fail(i, why, stats);
            }
        }
        if self.clustered() {
            return self.upload_clusters(q, batch, mesh, stats, changed);
        }
        let mut left = self.source.budget.uploads_per_frame;
        let mut bytes = Vec::new();
        // Publish small ancestors first so a re-entering object does not
        // stay at the pinned root throughout a multi-frame high-LOD upload.
        let mut pending = self.blocks.keys().copied().collect::<Vec<_>>();
        pending.sort_by_key(|i| self.blocks[i].pages);
        for i in pending {
            let mut block = self.blocks[&i];
            if block.complete() || left == 0 {
                continue;
            }
            let root = c.roots.partition_point(|&r| r as usize <= i) - 1;
            let level = i - c.roots[root] as usize;
            let first_page = block.uploaded;
            bytes.clear();
            while left > 0 && block.uploaded < block.pages {
                let page = block.uploaded;
                let Some(vertices) = self.jobs.get(&(i, page)) else {
                    break;
                };
                bytes.extend_from_slice(&vertices);
                block.uploaded += 1;
                left -= 1;
                changed |= block.complete();
            }
            if !self.blocks.contains_key(&i) {
                continue;
            }
            if !bytes.is_empty() {
                let start = self.base + (block.start + first_page) * PAGE_VERTICES;
                q.write_buffer(mesh, (start * RECORD) as u64, &bytes);
                stats.geometry_page_uploads += (block.uploaded - first_page) as u64;
                stats.geometry_upload_bytes += bytes.len() as u64;
            }
            self.blocks.insert(i, block);
            let window = self.source.budget.uploads_per_frame.clamp(4, 32) as usize;
            if !self.jobs.worker_available() {
                continue;
            }
            let mut jobs = vec![];
            for page in block.uploaded..(block.uploaded + window).min(block.pages) {
                if self.jobs.pending(&(i, page)) || self.jobs.get(&(i, page)).is_some() {
                    continue;
                }
                jobs.push(((i, page), PAGE_BYTES, self.scope.token()));
            }
            if jobs.is_empty()
                || self.jobs.usage().loading_bytes + jobs.len() * PAGE_BYTES
                    > self.source.cpu_bytes()
            {
                continue;
            }
            let load = self.source.read.clone();
            let count = c.ranges[i][1] as usize;
            let joints = batch.skin.joints();
            self.jobs.preload_group(&jobs, move |(_, page), _| {
                let expected = count
                    .saturating_sub(page * PAGE_VERTICES)
                    .min(PAGE_VERTICES);
                ready_page(
                    load(GeometryRequest {
                        mesh: root,
                        level,
                        page,
                    })?,
                    expected,
                    i,
                    joints,
                    false,
                    "rigid geometry",
                )
            })?;
            stats.geometry_requested += jobs.len() as u64;
        }
        if changed {
            bytes.clear();
            for (i, &range) in c.ranges.iter().enumerate() {
                let mut resolved = range;
                if i + 1 < range[3] as usize {
                    if let Some(b) = self.blocks.get(&i).filter(|v| v.complete()) {
                        resolved[0] = (self.base + b.start * PAGE_VERTICES) as u32;
                    } else {
                        resolved[1] = 0;
                    }
                }
                words(&mut bytes, resolved);
            }
            q.write_buffer(ranges, 0, &bytes);
        }
        stats.geometry_resident_pages = self.blocks.values().map(|b| b.uploaded as u32).sum();
        stats.geometry_resident_levels =
            self.blocks.values().filter(|b| b.complete()).count() as u32;
        Ok(changed || (self.again && self.flight.is_none()))
    }
    pub(super) fn pending(&self) -> bool {
        self.flight.is_some()
            || self.again
            || self.forest.as_ref().is_some_and(|cut| cut.submitted)
            || self.blocks.values().any(|b| !b.complete())
    }
}

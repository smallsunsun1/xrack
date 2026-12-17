//! Streaming for independently refinable meshlets. Physical slots contain
//! one sibling pair. The GPU table is written only after its data is queued.
use super::*;
use crate::scene3d::world::paging::Hierarchy;
use std::sync::Arc;

pub(super) struct Cut {
    tree: Arc<Hierarchy>,
    table: Buffer,
    prediction: Buffer,
    displacement: Float3,
    speculative: Vec<bool>,
    prefetched: BTreeSet<usize>,
    lookahead: Vec<usize>,
    warm_reads: BTreeSet<usize>,
    metadata: Option<Buffer>,
    kernel: Option<Compute>,
    priority: Vec<usize>,
    last_seen: Vec<u64>,
    shared: Option<crate::scene3d::world::paging::arena::Binding>,
    bids: Vec<crate::scene3d::world::paging::arena::Bid>,
    generations: Vec<u64>,
    pub(super) submitted: bool,
}
impl Cut {
    pub(super) fn new(
        device: &Device,
        tree: Arc<Hierarchy>,
        shared: Option<crate::scene3d::world::paging::arena::Binding>,
    ) -> Self {
        let table = buffer(
            device,
            "Cluster page table",
            &vec![255; tree.nodes.len() * 4],
            Use::STORAGE | Use::COPY_DST,
        );
        Self {
            prediction: buffer(
                device,
                "Predicted camera displacement",
                &[0; 16],
                Use::UNIFORM | Use::COPY_DST,
            ),
            displacement: [0.; 3],
            speculative: vec![false; tree.nodes.len()],
            prefetched: Default::default(),
            lookahead: vec![],
            warm_reads: Default::default(),
            last_seen: vec![0; tree.nodes.len()],
            generations: vec![0; tree.nodes.len()],
            bids: vec![],
            shared,
            submitted: false,
            tree,
            table,
            kernel: None,
            metadata: None,
            priority: vec![],
        }
    }
    pub(super) fn predict(&mut self, q: &Queue, delta: Float3) -> bool {
        if self.displacement == delta {
            return false;
        }
        self.displacement = delta;
        let [x, y, z] = delta;
        let bytes = [x, y, z, if delta == [0.; 3] { 0. } else { 1. }].map(f32::to_le_bytes);
        q.write_buffer(&self.prediction, 0, bytes.as_flattened());
        true
    }
    fn metadata(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.tree.nodes.len() * 48);
        let mut pinned = self.shared.as_ref().map_or(0, |s| s.root() as u32);
        let mut depths = vec![0; self.tree.nodes.len()];
        for (i, n) in self.tree.nodes.iter().enumerate() {
            let p = self.tree.parents[i];
            let base = if p == u32::MAX {
                let start = pinned;
                pinned += n.vertices;
                start
            } else {
                depths[i] = depths[p as usize] + 1;
                if self.tree.nodes[p as usize].children == Some(i as u32) {
                    0
                } else {
                    self.tree.nodes[i - 1].vertices
                }
            };
            xyz(&mut bytes, n.center, n.radius);
            words(
                &mut bytes,
                [p, n.children.unwrap_or(u32::MAX), base, n.vertices],
            );
            floats(
                &mut bytes,
                [
                    n.error / self.tree.tolerance,
                    depths[i] as f32,
                    self.tree.owners[i] as f32,
                    self.tree.partners[i].wrapping_add(1) as f32,
                ],
            );
        }
        bytes
    }
}
impl Residency {
    pub(in crate::scene3d::world::gpu) fn shadow_pages(&self) -> Option<(Buffer, Buffer, u64)> {
        let cut = self.forest.as_ref()?;
        Some((
            cut.metadata.clone()?,
            cut.table.clone(),
            cut.tree.nodes.len() as u64,
        ))
    }
    pub(in crate::scene3d::world::gpu) fn clustered(&self) -> bool {
        self.forest.is_some()
    }
    pub(in crate::scene3d::world::gpu) fn bind_clusters(
        &mut self,
        d: &Device,
        frame: &Buffer,
        actors: &Buffer,
        flags: &Buffer,
        m: &meshlet::Meshlets,
    ) {
        if let Some(cut) = self.forest.as_mut() {
            let metadata = buffer(d, "Cluster tree", &cut.metadata(), Use::STORAGE);
            cut.metadata = Some(metadata.clone());
            let module = shader(
                d,
                "Independent geometry selection",
                include_str!("../../clusters.wgsl"),
            );
            cut.kernel = Some(Compute::new(
                d,
                &module,
                "select_clusters",
                &[&[
                    (0, frame),
                    (1, actors),
                    (2, flags),
                    (3, &metadata),
                    (4, &cut.table),
                    (5, &self.demand),
                    (6, &m.clusters),
                    (7, &m.args),
                    (8, &cut.prediction),
                ]],
            ));
        }
    }
    pub(in crate::scene3d::world::gpu) fn select_clusters(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        m: &meshlet::Meshlets,
        count: u32,
        feedback: bool,
    ) -> Result<()> {
        let kernel = self
            .forest
            .as_ref()
            .and_then(|t| t.kernel.as_ref())
            .ok_or("missing cluster selection kernel")?;
        enc.clear_buffer(&self.demand, 0, None);
        enc.clear_buffer(&m.args, 0, None);
        kernel.dispatch(enc, 0, [count, 1, 1]);
        m.pack_selected(enc);
        if feedback {
            self.readback(enc);
        }
        Ok(())
    }
    pub(super) fn plan_clusters(&mut self, feedback: &[u32], stats: &mut Statistics) -> bool {
        let Some(cut) = self.forest.as_mut() else {
            return false;
        };
        let n = cut.tree.nodes.len();
        stats.cluster_nodes = n as u32;
        stats.geometry_visible_instances = feedback[n];
        stats.geometry_fallback_instances = feedback[n + 1];
        stats.cluster_selected = feedback[n + 2];
        stats.cluster_mixed_instances = feedback[n + 3];
        stats.cluster_missing_splits = feedback[n + 4];
        let mut scores = feedback[..n].to_vec();
        // Prefer a resident page for near ties at the budget boundary.
        for (&i, b) in &self.blocks {
            if b.complete() && scores[i] > 1f32.to_bits() {
                scores[i] = (f32::from_bits(scores[i]) * 1.125).to_bits();
            }
        }
        // A hot descendant can never evict its path to a pinned root.
        // Parents have lower indices, breaking ties in ancestor order.
        for i in (0..n).rev() {
            let partner = cut.tree.partners[i] as usize;
            if partner < i {
                let score = scores[i].max(scores[partner]);
                scores[partner] = score;
                scores[i] = score;
            }
            let parent = cut.tree.parents[i];
            if parent != u32::MAX {
                scores[parent as usize] = scores[parent as usize].max(scores[i]);
            }
        }
        // Positive float scores below one are future-only bids. Propagate
        // dependency scores before attributing a hit to a promoted ancestor.
        for (i, &score) in scores.iter().enumerate() {
            cut.speculative[i] = score != 0 && score < 1f32.to_bits();
            if score > 1f32.to_bits() && cut.prefetched.remove(&i) {
                stats.predicted_hits += 1;
            }
        }
        let capacity = if cut.shared.is_some() {
            n
        } else {
            self.source.budget.pages as usize
        };
        let mut wanted = vec![false; n];
        let mut order: Vec<_> = (0..n)
            .filter(|i| scores[*i] != 0 && !self.rejected.contains(i))
            .collect();
        order.sort_unstable_by_key(|&i| (std::cmp::Reverse(scores[i]), i));
        // Disk I/O can run ahead even if the current view fills every GPU
        // slot. Keep at least one worker and half the loading budget free.
        cut.lookahead.clear();
        if cut.displacement != [0.; 3] {
            let limit = self.source.budget.uploads_per_frame.clamp(4, 32) as usize;
            cut.lookahead.extend(
                order
                    .iter()
                    .copied()
                    .filter(|&i| cut.speculative[i])
                    .take(limit),
            );
        }
        cut.priority.clear();
        for i in order {
            if cut.priority.len() >= capacity {
                break;
            }
            let p = cut.tree.parents[i];
            let peer = cut.tree.partners[i];
            if peer < i as u32 || (p != u32::MAX && !wanted[p as usize]) {
                continue;
            }
            if peer != u32::MAX {
                if capacity - cut.priority.len() < 2 || self.rejected.contains(&(peer as usize)) {
                    continue;
                }
                cut.priority.push(i + 1);
                wanted[i + 1] = true;
            }
            cut.priority.push(i);
            wanted[i] = true;
        }
        if cut.shared.is_some() {
            let next = cut
                .priority
                .iter()
                .filter(|&&i| cut.tree.partners[i] >= i as u32)
                .map(|&i| crate::scene3d::world::paging::arena::Bid {
                    first: i,
                    score: scores[i],
                    paired: cut.tree.partners[i] != u32::MAX,
                })
                .collect::<Vec<_>>();
            cut.submitted = next != cut.bids;
            cut.bids = next;
            return false;
        }
        // Retain complete pages in otherwise unused physical slots. Cold
        // pages cannot displace a requested split; evict the oldest first.
        for &i in &cut.priority {
            cut.last_seen[i] = stats.geometry_feedback;
        }
        let mut cold = self
            .blocks
            .iter()
            .filter_map(|(&i, b)| (!wanted[i] && b.complete()).then_some(i))
            .collect::<Vec<_>>();
        cold.sort_unstable_by_key(|&i| (std::cmp::Reverse(cut.last_seen[i]), i));
        for i in cold.into_iter().take(capacity - cut.priority.len()) {
            wanted[i] = true;
        }
        let mut used = vec![false; capacity];
        let mut changed = false;
        self.blocks.retain(|&i, b| {
            if wanted[i] {
                used[b.start] = true;
                true
            } else {
                if b.complete() {
                    stats.geometry_evictions += 1;
                    changed = true;
                }
                false
            }
        });
        let mut free = used
            .iter()
            .enumerate()
            .filter_map(|(slot, &taken)| (!taken).then_some(slot));
        for &i in &cut.priority {
            if !self.blocks.contains_key(&i)
                && let Some(start) = free.next()
            {
                self.blocks.insert(
                    i,
                    Block {
                        start,
                        pages: 1,
                        uploaded: 0,
                    },
                );
            }
        }
        changed
    }
    pub(super) fn upload_clusters(
        &mut self,
        q: &Queue,
        batch: &Batch,
        mesh: &Buffer,
        stats: &mut Statistics,
        mut changed: bool,
    ) -> Result<bool> {
        let cut = self.forest.as_mut().ok_or("missing cluster state")?;
        if let Some(shared) = &cut.shared {
            let grants = shared.assign(&cut.bids);
            self.blocks.retain(|&key, block| {
                let keep = grants
                    .get(&key)
                    .is_some_and(|g| g.slot == block.start && cut.generations[key] == g.generation)
                    && (block.complete() || cut.priority.contains(&key));
                if !keep && block.complete() {
                    stats.geometry_evictions += 1;
                    changed = true;
                }
                keep
            });
            for &key in &cut.priority {
                if let Some(g) = grants.get(&key)
                    && !self.rejected.contains(&key)
                {
                    cut.generations[key] = g.generation;
                    self.blocks.entry(key).or_insert(Block {
                        start: g.slot,
                        pages: 1,
                        uploaded: 0,
                    });
                }
            }
        }
        cut.prefetched
            .retain(|i| self.blocks.get(i).is_some_and(|b| b.complete()));
        let tree = cut.tree.clone();
        let todo = cut
            .priority
            .iter()
            .copied()
            .filter(|i| self.blocks.get(i).is_some_and(|b| !b.complete()))
            .collect::<Vec<_>>();
        let mut bytes = Vec::with_capacity(PAGE_BYTES);
        let mut left = self.source.budget.uploads_per_frame;
        let mut jobs = Vec::new();
        let window = left.clamp(4, 32) as usize;
        for &i in &todo {
            if left == 0 {
                break;
            }
            let Some(vertices) = self.jobs.get(&(i, 0)) else {
                if let Some(cut) = self.forest.as_mut() {
                    cut.warm_reads.remove(&i);
                }
                if jobs.len() < window && !self.jobs.pending(&(i, 0)) {
                    jobs.push(((i, 0), PAGE_BYTES, self.scope.token()));
                }
                continue;
            };
            let first = tree.nodes[i].children.ok_or("invalid leaf request")? as usize;
            let expected = tree.nodes[first].vertices + tree.nodes[first + 1].vertices;
            if vertices.len() != expected as usize
                || batch.validate_vertices(&vertices).is_err()
                || !self.source.skinned
                    && vertices
                        .iter()
                        .any(|v| v.weights != [1., 0., 0., 0., 0., 0., 0., 0.])
            {
                self.fail(i, "invalid cluster refinement page".into(), stats);
                continue;
            }
            if self
                .forest
                .as_ref()
                .and_then(|c| c.shared.as_ref())
                .is_some_and(|pool| !pool.admit_upload())
            {
                stats.upload_deferrals += 1;
                break;
            }
            if let Some(cut) = self.forest.as_mut() {
                if cut.warm_reads.remove(&i) {
                    stats.predicted_read_hits += 1;
                }
                if cut.speculative[i] {
                    stats.predicted_uploads += 1;
                    cut.prefetched.insert(i);
                }
            }
            let b = self
                .blocks
                .get_mut(&i)
                .ok_or("missing cluster allocation")?;
            bytes.clear();
            pack(&mut bytes, 0, &vertices);
            q.write_buffer(
                mesh,
                ((self.base + b.start * PAGE_VERTICES) * RECORD) as u64,
                &bytes,
            );
            stats.geometry_page_uploads += 1;
            stats.geometry_upload_bytes += bytes.len() as u64;
            b.uploaded = 1;
            changed = true;
            left -= 1;
        }
        let mut speculative_read = false;
        if let Some(cut) = self.forest.as_mut() {
            if jobs.is_empty()
                && self.jobs.available_workers() > 1
                && self.jobs.usage().loading_bytes < window * PAGE_BYTES / 2
            {
                for &i in &cut.lookahead {
                    if self.blocks.contains_key(&i)
                        || self.jobs.pending(&(i, 0))
                        || self.jobs.get(&(i, 0)).is_some()
                    {
                        continue;
                    }
                    jobs.push(((i, 0), PAGE_BYTES, self.scope.token()));
                    if jobs.len() >= window / 4 {
                        break;
                    }
                }
                speculative_read = true;
            }
            cut.lookahead.clear();
        }
        if !jobs.is_empty()
            && self.jobs.worker_available()
            && self.jobs.usage().loading_bytes + jobs.len() * PAGE_BYTES <= self.source.cpu_bytes()
        {
            let read = self.source.read.clone();
            self.jobs.preload_group(&jobs, move |(page, _), _| {
                read(GeometryRequest {
                    mesh: 0,
                    level: 0,
                    page,
                })
            })?;
            if speculative_read && let Some(cut) = self.forest.as_mut() {
                cut.warm_reads.extend(jobs.iter().map(|((i, _), _, _)| *i));
                stats.predicted_reads += jobs.len() as u64;
            }
            stats.geometry_requested += jobs.len() as u64;
        }
        if changed {
            let mut map = vec![u32::MAX; tree.nodes.len()];
            for (&i, b) in &self.blocks {
                if b.complete() {
                    map[i] = (self.base + b.start * PAGE_VERTICES) as u32;
                }
            }
            bytes.clear();
            words(&mut bytes, map);
            q.write_buffer(
                &self.forest.as_ref().ok_or("missing cluster table")?.table,
                0,
                &bytes,
            );
        }
        stats.geometry_resident_pages =
            self.blocks.values().filter(|b| b.complete()).count() as u32;
        stats.geometry_resident_levels = 0;
        Ok(changed || (self.again && self.flight.is_none()))
    }
}

//! Same-frame raster DAG. Inputs are immutable image versions, in binding
//! order. External reads, uniforms and sampler state belong to the caller's
//! kernel identity. The caller explicitly exports every observable result.
use super::{Backend, Id, Op, RenderGraph, Timing};
use std::{collections::BTreeMap, time::Instant};

/// Bound the work of compiling one image program. Longer chains keep all
/// their stages and materialize the intermediate at each batch boundary.
/// The MLIR FuseImages pass and the reference planner agree on this budget.
pub const FUSION_BATCH: usize = 32;

/// Per-start optimal width and suffix cost. Each valid input describes the
/// imported expression count and number of source taps. None is a barrier.
/// Scores rank legal options only and are not GPU duration estimates.
pub fn fusion_widths(
    effects: &[Option<(usize, usize)>],
    raster_only: bool,
    budget: u64,
) -> (Vec<usize>, Vec<u64>) {
    // Dynamic programming over legal contiguous intervals. A write/read
    // has a fixed cost. Replaying expensive prefixes and keeping large
    // programs live increases the cost of a single combined program.
    let n = effects.len();
    let mut suffix = vec![0u64; n + 1];
    let mut widths = vec![1usize; n];
    for first in (0..n).rev() {
        suffix[first] = suffix[first + 1] + 1024;
        let (mut body, mut replay, mut windows) = (0u64, 0u64, 1);
        for (i, &(cost, taps)) in effects[first..]
            .iter()
            .map_while(Option::as_ref)
            .take(FUSION_BATCH)
            .enumerate()
        {
            let taps = taps as u64;
            if i != 0 && taps > 1 {
                windows += 1;
            }
            if windows > 8 {
                break;
            }
            let cost = cost.min(1 << 20) as u64;
            body += cost;
            replay = replay.saturating_mul(taps).saturating_add(cost);
            if i == 0 {
                continue;
            }
            let expansion = replay.saturating_sub(body);
            let stencil = if raster_only {
                expansion
            } else {
                expansion.min((windows - 1) * 96)
            };
            let pressure = body.saturating_sub(budget.clamp(64, 512));
            let score = suffix[first + i + 1]
                .saturating_add(768)
                .saturating_add(stencil)
                .saturating_add(pressure * pressure / 1024);
            if score < suffix[first] {
                suffix[first] = score;
                widths[first] = i + 1;
            }
        }
    }
    (widths, suffix)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageDesc {
    /// Equal nonzero IDs promise identical pure work given equal operands.
    /// Use zero for a pass which must not be shared.
    pub kernel: u32,
    /// Exact device descriptor class including extent, format and usage.
    /// Zero is an external write: always live, never merged or recycled.
    pub storage: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub producer: Id,
    /// Inclusive scheduled position, or the graph length for an export.
    pub last_read: usize,
    pub slot: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImagePlan {
    /// None for unreachable passes. Aliases refer to the same binding.
    pub bindings: Vec<Option<Binding>>,
    pub slots: usize,
    pub tasks: usize,
    pub order: Vec<Id>,
    /// Predecessor folded into each stage. Only the tail owns a texture.
    pub previous: Vec<Option<Id>>,
}

impl ImagePlan {
    /// Original stage IDs in execution order for a surviving draw.
    pub fn stages(&self, tail: Id) -> Vec<Id> {
        let mut stages = vec![tail];
        let mut id = tail;
        while let Some(&Some(prev)) = self.previous.get(id.index()) {
            if prev >= id {
                break;
            }
            stages.push(prev);
            id = prev;
        }
        stages.reverse();
        stages
    }
    pub fn runs(&self, index: usize) -> bool {
        self.bindings
            .get(index)
            .is_some_and(|v| v.is_some_and(|b| b.producer.index() == index))
    }
}

impl RenderGraph {
    /// Compile a pure raster region, keeping declaration order unless a dependency traversal reduces peak storage.
    /// This is a separate contract from mutable resources in RenderGraph::access.
    pub fn plan_images(
        &self,
        descs: &[ImageDesc],
        backend: Backend,
        dump: bool,
    ) -> Result<(ImagePlan, Timing), String> {
        self.plan_pointwise_images(descs, &vec![false; descs.len()], backend, dump)
    }

    /// A true flag certifies an immutable, same-coordinate transform. The
    /// caller must preserve each removed image's storage conversion in IR.
    pub fn plan_pointwise_images(
        &self,
        descs: &[ImageDesc],
        pointwise: &[bool],
        backend: Backend,
        dump: bool,
    ) -> Result<(ImagePlan, Timing), String> {
        self.plan_local_images(descs, pointwise, backend, dump)
    }

    /// Also accepts compiler-proven bounded neighborhoods. The caller must
    /// materialize a legal tiled/recomputed schedule or discard this plan.
    pub fn plan_local_images(
        &self,
        descs: &[ImageDesc],
        pointwise: &[bool],
        backend: Backend,
        dump: bool,
    ) -> Result<(ImagePlan, Timing), String> {
        let start = Instant::now();
        if pointwise.len() != descs.len()
            || descs.is_empty()
            || descs.len() != self.nodes.len()
            || descs.len() > i32::MAX as usize
            || self.nodes.iter().any(|n| n.op != Op::Raster)
            || (self.outputs.is_empty() && descs.iter().all(|d| d.storage != 0))
        {
            return Err("invalid raster region or missing outputs".into());
        }
        let mut timing = Timing::default();
        let plan = match backend {
            Backend::Rust => {
                let p = self.reference_images(descs, pointwise);
                timing.optimize_ns = start.elapsed().as_nanos() as u64;
                p
            }
            #[cfg(xrg_live)]
            Backend::Mlir => self.native_images(descs, pointwise, dump, &mut timing)?,
            #[cfg(not(xrg_live))]
            Backend::Mlir => {
                let _ = dump;
                return Err("image graph requires --define=xrg_live=true".into());
            }
        };
        timing.total_ns = start.elapsed().as_nanos() as u64;
        Ok((plan, timing))
    }

    fn reference_images(&self, descs: &[ImageDesc], pointwise: &[bool]) -> ImagePlan {
        let n = descs.len();
        let mut live = vec![false; n];
        let mut queue = self.outputs.clone();
        queue.extend(
            descs
                .iter()
                .enumerate()
                .filter(|(_, d)| d.storage == 0)
                .map(|(i, _)| Id(i as u32)),
        );
        while let Some(id) = queue.pop() {
            if !std::mem::replace(&mut live[id.index()], true) {
                queue.extend_from_slice(&self.nodes[id.index()].inputs);
            }
        }
        let mut memo = BTreeMap::new();
        let mut roots = vec![0; n];
        for (i, d) in descs.iter().enumerate() {
            if !live[i] {
                continue;
            }
            let deps: Vec<usize> = self.nodes[i]
                .inputs
                .iter()
                .map(|x| roots[x.index()])
                .collect();
            let owner = if d.kernel == 0 || d.storage == 0 {
                i
            } else {
                *memo
                    .entry((d.kernel, d.storage, pointwise[i], deps))
                    .or_insert(i)
            };
            roots[i] = owner;
        }
        let mut original: Vec<_> = (0..n).filter(|&i| live[i] && roots[i] == i).collect();
        let mut previous = vec![None; n];
        let mut head: Vec<_> = (0..n).collect();
        if pointwise.iter().any(|&v| v) {
            let mut uses = vec![0usize; n];
            for dep in original
                .iter()
                .flat_map(|&i| &self.nodes[i].inputs)
                .chain(&self.outputs)
            {
                uses[roots[dep.index()]] += 1;
            }
            let mut depth = vec![1usize; n];
            let mut begin = 0;
            for (rank, &b) in original.iter().enumerate() {
                if !pointwise[b] || descs[b].kernel == 0 || descs[b].storage == 0 {
                    begin = b + 1;
                    continue;
                }
                let [input] = self.nodes[b].inputs.as_slice() else {
                    continue;
                };
                let a = roots[input.index()];
                if a < begin
                    || uses[a] != 1
                    || !pointwise[a]
                    || descs[a].kernel == 0
                    || descs[a].storage != descs[b].storage
                    || self.nodes[a].inputs.len() > 1
                    || depth[a] >= FUSION_BATCH
                {
                    continue;
                }
                if rank > 0
                    && original[rank - 1] != a
                    && let Some(base) = self.nodes[head[a]].inputs.first()
                {
                    let source = descs[roots[base.index()]].storage;
                    if source != 0 && source != descs[a].storage {
                        continue;
                    }
                }
                previous[b] = Some(Id(a as u32));
                head[b] = head[a];
                live[a] = false;
                depth[b] = depth[a] + 1;
            }
            original.retain(|&i| live[i]);
        }
        let allocate = |order: &[usize]| {
            let mut last = vec![0; n];
            for (rank, &i) in order.iter().enumerate() {
                last[i] = rank;
                for input in &self.nodes[head[i]].inputs {
                    last[roots[input.index()]] = rank;
                }
            }
            for id in &self.outputs {
                last[roots[id.index()]] = n;
            }
            let mut release = vec![Vec::new(); n + 1];
            let mut free = BTreeMap::<u32, Vec<usize>>::new();
            let mut counts = BTreeMap::<u32, usize>::new();
            let mut plan = ImagePlan {
                bindings: vec![None; n],
                slots: 0,
                tasks: order.len(),
                previous: previous.clone(),
                order: order.iter().map(|&i| Id(i as u32)).collect(),
            };
            for (rank, &i) in order.iter().enumerate() {
                let class = descs[i].storage;
                let slot = (class != 0).then(|| {
                    let slot = free.entry(class).or_default().pop().unwrap_or_else(|| {
                        *counts.entry(class).or_default() += 1;
                        plan.slots += 1;
                        plan.slots - 1
                    });
                    release[last[i]].push((class, slot));
                    slot
                });
                plan.bindings[i] = Some(Binding {
                    producer: Id(i as u32),
                    last_read: last[i],
                    slot,
                });
                for &(k, slot) in &release[rank] {
                    free.entry(k).or_default().push(slot);
                }
            }
            for i in 0..n {
                if live[i] {
                    plan.bindings[i] = plan.bindings[roots[i]];
                }
            }
            (plan, counts)
        };
        let (baseline, counts) = allocate(&original);
        if original
            .iter()
            .any(|&i| descs[i].kernel == 0 || descs[i].storage == 0)
        {
            return baseline;
        }
        let mut seen = vec![false; n];
        let mut post = Vec::with_capacity(original.len());
        for output in &self.outputs {
            let mut stack = vec![(roots[output.index()], false)];
            while let Some((i, done)) = stack.pop() {
                if done {
                    post.push(i);
                    continue;
                }
                if std::mem::replace(&mut seen[i], true) {
                    continue;
                }
                stack.push((i, true));
                for input in self.nodes[head[i]].inputs.iter().rev() {
                    stack.push((roots[input.index()], false));
                }
            }
        }
        if post == original {
            return baseline;
        }
        let (alternative, other) = allocate(&post);
        if alternative.slots < baseline.slots
            && counts
                .iter()
                .all(|(k, v)| other.get(k).is_some_and(|c| c <= v))
        {
            alternative
        } else {
            baseline
        }
    }

    #[cfg(xrg_live)]
    fn native_images(
        &self,
        descs: &[ImageDesc],
        pointwise: &[bool],
        dump: bool,
        t: &mut Timing,
    ) -> Result<ImagePlan, String> {
        use crate::xrg_ffi::{XrgImage, xrackXrgImages};
        use std::ffi::CStr;
        let start = Instant::now();
        super::native::with_session(|session| {
            t.setup_ns = start.elapsed().as_nanos() as u64;
            let start = Instant::now();
            let mut module = session.build(|root| {
                let ops = crate::xrg_ops::Builder(root);
                let mut values = Vec::with_capacity(descs.len());
                let mut inputs = Vec::new();
                for (i, (node, desc)) in self.nodes.iter().zip(descs).enumerate() {
                    inputs.clear();
                    inputs.extend(node.inputs.iter().map(|id| values[id.index()]));
                    values.push(ops.image(
                        &inputs,
                        i as u32,
                        desc.kernel,
                        desc.storage,
                        pointwise[i],
                    )?);
                }
                inputs.clear();
                inputs.extend(self.outputs.iter().map(|id| values[id.index()]));
                ops.outputs(&inputs)
            })?;
            let mut records: Vec<_> = (0..descs.len())
                .map(|_| XrgImage {
                    producer: u32::MAX,
                    slot: u32::MAX,
                    last: u32::MAX,
                    rank: u32::MAX,
                    previous: u32::MAX,
                })
                .collect();
            t.build_ops_ns = start.elapsed().as_nanos() as u64;
            // SAFETY: The session owns the module, the Rust builder scope has
            // ended, and the writable output has exactly one item per image.
            let result = unsafe {
                xrackXrgImages(
                    module.as_raw_mut(),
                    records.as_mut_ptr(),
                    records.len(),
                    i32::from(dump),
                )
            };
            let start = Instant::now();
            // SAFETY: Copy the borrowed diagnostics before any other native call.
            unsafe {
                if !result.error.is_null() {
                    return Err(CStr::from_ptr(result.error).to_string_lossy().into_owned());
                }
                if !result.dump.is_null() {
                    t.dump = CStr::from_ptr(result.dump).to_string_lossy().into_owned();
                }
            }
            t.verify_ns = result.verify_ns;
            t.optimize_ns = result.optimize_ns;
            t.export_ns = result.export_ns;
            if result.tasks > descs.len() || result.slots > result.tasks {
                return Err("invalid number of image draws".into());
            }
            let mut order = vec![Id(u32::MAX); result.tasks];
            for (id, r) in records.iter().enumerate() {
                if r.producer as usize == id {
                    *order
                        .get_mut(r.rank as usize)
                        .ok_or("invalid image position")? = Id(r.producer);
                }
            }
            let plan = ImagePlan {
                order,
                previous: records
                    .iter()
                    .map(|r| (r.previous != u32::MAX).then_some(Id(r.previous)))
                    .collect(),
                tasks: result.tasks,
                slots: result.slots,
                bindings: records
                    .into_iter()
                    .map(|r| {
                        (r.producer != u32::MAX).then_some(Binding {
                            producer: Id(r.producer),
                            last_read: r.last as usize,
                            slot: (r.slot != u32::MAX).then_some(r.slot as usize),
                        })
                    })
                    .collect(),
            };
            // Validate before any slot, consumer or producer can reach wgpu.
            if plan != self.reference_images(descs, pointwise) {
                return Err("invalid XRG image lifetimes or aliases".into());
            }
            t.decode_ns = start.elapsed().as_nanos() as u64;
            Ok(plan)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fusion_widths_respect_costs_windows_and_opaque_stages() {
        let light = vec![Some((8, 1)); 33];
        let (w, _) = fusion_widths(&light, false, 256);
        assert!(w[0] > 1 && w[0] + w[w[0]] == 33);
        let mut heavy = vec![Some((600, 1)); 12];
        assert!(fusion_widths(&heavy, false, 128).0[0] < 12);
        heavy[1] = None;
        assert_eq!(fusion_widths(&heavy, false, 256).0[0], 1);
        assert!(fusion_widths(&[Some((20, 5)); 11], false, 256).0[0] <= 8);
    }
    #[test]
    fn fuse_interleaved_branches_only_across_proven_pure_work() {
        let mut g = RenderGraph::default();
        let nodes = [vec![], vec![0], vec![0], vec![1], vec![2]];
        for deps in nodes {
            g.add(
                "branch",
                Op::Raster,
                &deps.into_iter().map(Id).collect::<Vec<_>>(),
            )
            .unwrap();
        }
        g.output(Id(3)).unwrap();
        g.output(Id(4)).unwrap();
        let mut d = [1, 2, 3, 4, 5].map(|kernel| ImageDesc { kernel, storage: 1 });
        let check = |g: &RenderGraph, d: &[ImageDesc], flags: &[bool]| {
            let p = g
                .plan_pointwise_images(d, flags, Backend::Rust, false)
                .unwrap()
                .0;
            if Backend::Mlir.available() {
                assert_eq!(
                    p,
                    g.plan_pointwise_images(d, flags, Backend::Mlir, true)
                        .unwrap()
                        .0
                );
            }
            p
        };
        let fused = check(&g, &d, &[true; 5]);
        assert_eq!(fused.tasks, 3);
        assert_eq!(fused.stages(Id(3)), [Id(1), Id(3)]);
        assert_eq!(fused.stages(Id(4)), [Id(2), Id(4)]);
        assert_eq!(check(&g, &d, &[true, true, false, true, true]).tasks, 5);
        d[0].storage = 2;
        assert_eq!(check(&g, &d, &[true; 5]).tasks, 5);
        d[0].storage = 1;
        g.output(Id(1)).unwrap();
        assert!(check(&g, &d, &[true; 5]).runs(1));
        d[2].storage = 0;
        assert!(check(&g, &d, &[true; 5]).runs(2));
    }

    #[test]
    fn fuse_chains_but_keep_shared_outputs_and_storage_boundaries() {
        for n in (2usize..=12).chain([FUSION_BATCH, FUSION_BATCH + 1, 2 * FUSION_BATCH + 3]) {
            let mut graph = RenderGraph::default();
            let mut ids = Vec::new();
            for i in 0..n {
                ids.push(
                    graph
                        .add("point", Op::Raster, &ids[i.saturating_sub(1)..])
                        .unwrap(),
                );
            }
            graph.output(ids[n - 1]).unwrap();
            let mut descs: Vec<_> = (0..n)
                .map(|i| ImageDesc {
                    kernel: i as u32 + 1,
                    storage: 1,
                })
                .collect();
            let check = |g: &RenderGraph, d: &[ImageDesc], flags: &[bool]| {
                let reference = g
                    .plan_pointwise_images(d, flags, Backend::Rust, false)
                    .unwrap()
                    .0;
                if Backend::Mlir.available() {
                    assert_eq!(
                        g.plan_pointwise_images(d, flags, Backend::Mlir, true)
                            .unwrap()
                            .0,
                        reference
                    );
                }
                reference
            };
            let mut flags = vec![true; n];
            let p = check(&graph, &descs, &flags);
            assert_eq!(p.tasks, n.div_ceil(FUSION_BATCH));
            assert_eq!(p.stages(ids[n - 1]).len(), (n - 1) % FUSION_BATCH + 1);
            assert_eq!(p.slots, p.tasks.min(2));
            graph.output(ids[0]).unwrap();
            assert!(check(&graph, &descs, &flags).runs(0));
            if n > 3 {
                flags[2] = false;
                let p = check(&graph, &descs, &flags);
                assert!(p.runs(1) && p.runs(2));
                flags[2] = true;
                descs[2].storage = 2;
                let p = check(&graph, &descs, &flags);
                assert!(p.runs(1) && p.runs(2));
            }
        }
    }

    fn check(rows: &[(u32, u32, &[usize])], outputs: &[usize]) -> ImagePlan {
        let mut graph = RenderGraph::default();
        let mut descs = Vec::new();
        for &(kernel, storage, inputs) in rows {
            let deps: Vec<_> = inputs.iter().map(|&i| Id(i as u32)).collect();
            graph.add("effect", Op::Raster, &deps).unwrap();
            descs.push(ImageDesc { kernel, storage });
        }
        for &i in outputs {
            graph.output(Id(i as u32)).unwrap();
        }
        let (reference, _) = graph.plan_images(&descs, Backend::Rust, false).unwrap();
        if Backend::Mlir.available() {
            let (native, t) = graph.plan_images(&descs, Backend::Mlir, true).unwrap();
            assert_eq!(native, reference);
            assert!(t.dump.contains("xrg.producers"));
        }
        reference
    }
    #[test]
    fn fold_rewrites_downstream_inputs_but_keeps_exports_and_side_effects() {
        let p = check(
            &[
                (1, 1, &[]),
                (2, 1, &[0]),
                (1, 1, &[]),
                (2, 1, &[2]),
                (3, 1, &[1, 3]),
                (4, 1, &[0]),
                (5, 0, &[4]),
                (6, 1, &[4]),
            ],
            &[7, 3],
        );
        assert_eq!(p.tasks, 5);
        assert_eq!(p.bindings[0], p.bindings[2]);
        assert_eq!(p.bindings[1], p.bindings[3]);
        assert_eq!(p.bindings[1].unwrap().last_read, 8);
        assert_eq!(p.bindings[6].unwrap().slot, None);
        assert_eq!(p.bindings[5], None);
        assert_eq!(p.bindings[0].unwrap().slot, p.bindings[4].unwrap().slot);
        assert_ne!(p.bindings[4].unwrap().slot, p.bindings[7].unwrap().slot);
    }
    #[test]
    fn distinct_samplers_formats_order_and_multiplicity_cannot_alias() {
        let p = check(
            &[
                (0, 1, &[]),
                (0, 1, &[]),
                (1, 1, &[0, 1]),
                (1, 1, &[1, 0]),
                (1, 2, &[0, 1]),
                (2, 1, &[0, 1]),
                (1, 1, &[0, 1, 1]),
            ],
            &[2, 3, 4, 5, 6],
        );
        assert_eq!((p.tasks, p.slots), (7, 7));
        assert_eq!(
            check(
                &[(1, 1, &[]), (2, 1, &[0]), (3, 1, &[1]), (4, 1, &[2])],
                &[3]
            )
            .slots,
            2
        );
        assert_eq!(check(&[(1, 0, &[]), (1, 0, &[])], &[]).tasks, 2);
    }
    #[test]
    fn independent_groups_run_next_to_their_consumer() {
        let rows = &[
            (1, 1, &[][..]),
            (2, 1, &[]),
            (3, 1, &[]),
            (4, 1, &[]),
            (5, 1, &[0, 1]),
            (6, 1, &[2, 3]),
            (7, 1, &[4, 5]),
        ];
        let p = check(rows, &[6]);
        assert_eq!(
            p.order.iter().map(|i| i.index()).collect::<Vec<_>>(),
            [0, 1, 4, 2, 3, 5, 6]
        );
        assert_eq!(p.slots, 4);
        let mut fenced = rows.to_vec();
        fenced[0].0 = 0;
        let ordered = check(&fenced, &[6]);
        assert_eq!(ordered.slots, 5);
        assert!(ordered.order.windows(2).all(|ids| ids[0] < ids[1]));
    }
    #[test]
    fn many_graphs_never_reuse_a_live_version() {
        for seed in 0..192usize {
            let mut rows = Vec::new();
            for i in 0usize..24 {
                let deps = if i == 0 {
                    vec![]
                } else {
                    vec![(seed * 5 + i * 7) % i, (seed * 13 + i / 2) % i]
                };
                rows.push((((i + seed) % 5) as u32, ((i * 3 + seed) % 4) as u32, deps));
            }
            let refs: Vec<_> = rows.iter().map(|(k, s, d)| (*k, *s, &d[..])).collect();
            let p = check(&refs, &[21, 23]);
            for (i, id) in p.order.iter().enumerate() {
                let b = p.bindings[id.index()].unwrap();
                if b.slot.is_none() {
                    continue;
                }
                for prev in &p.order[..i] {
                    let c = p.bindings[prev.index()].unwrap();
                    if c.slot == b.slot {
                        assert!(c.last_read < i);
                    }
                }
            }
        }
    }
}

//! Same-frame raster DAG. Inputs are immutable image versions, in binding
//! order. External reads, uniforms and sampler state belong to the caller's
//! kernel identity. The caller explicitly exports every observable result.
use super::Id;
#[cfg(xrg_live)]
use super::{Op, RenderGraph, Timing};
#[cfg(xrg_live)]
use std::time::Instant;

/// Bound the work of compiling one image program. Longer chains keep all
/// their stages and materialize the intermediate at each batch boundary.
pub use crate::plans::FUSION_BATCH;

/// Obtain legal prefix widths and restart costs from XRG. The host
/// supplies workload facts and validates returned ranges before slicing.
#[cfg(xrg_live)]
pub fn fusion_widths(
    effects: &[Option<(usize, usize)>],
    raster_only: bool,
    lanes: u64,
) -> Result<(Vec<usize>, Vec<u64>), String> {
    use crate::xrg_ffi::{XrgCut, xrackXrgProgramCuts};
    if effects.is_empty() {
        return Ok((Vec::new(), vec![0]));
    }
    let n = effects.len();
    if n > i32::MAX as usize {
        return Err("too many image stages".into());
    }
    super::native::with_session(|session| {
        let mut module = session.build(|root| {
            let ops = crate::xrg_ops::Builder(root);
            for item in effects {
                let (expressions, samples) = item.unwrap_or_default();
                ops.program_stage(
                    u32::try_from(expressions).unwrap_or(u32::MAX),
                    u32::try_from(samples).map_err(|_| "too many samples")?,
                    item.is_some(),
                )?;
            }
            ops.program_budget(u32::try_from(lanes).unwrap_or(u32::MAX), raster_only)
        })?;
        let mut rows = vec![XrgCut { cost: 0, width: 0 }; n];
        // SAFETY: The session owns the module and the output slice is live
        // and writable for the complete, synchronous compiler call.
        if !unsafe { xrackXrgProgramCuts(module.as_raw_mut(), rows.as_mut_ptr(), n) } {
            return Err("XRG program partition failed".into());
        }
        let mut suffix = Vec::with_capacity(n + 1);
        let mut widths = Vec::with_capacity(n);
        for (i, row) in rows.iter().enumerate() {
            let width = row.width as usize;
            if !(1..=FUSION_BATCH).contains(&width)
                || width > n - i
                || (width > 1 && effects[i..i + width].iter().any(Option::is_none))
            {
                return Err("invalid XRG program boundary".into());
            }
            widths.push(width);
            suffix.push(row.cost);
        }
        suffix.push(0);
        Ok((widths, suffix))
    })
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

#[cfg(xrg_live)]
impl RenderGraph {
    /// Compile a pure raster region, keeping declaration order unless a dependency traversal reduces peak storage.
    /// This is a separate contract from mutable resources in RenderGraph::access.
    pub fn plan_images(
        &self,
        descs: &[ImageDesc],
        dump: bool,
    ) -> Result<(ImagePlan, Timing), String> {
        self.plan_pointwise_images(descs, &vec![false; descs.len()], dump)
    }

    /// A true flag certifies an immutable, same-coordinate transform. The
    /// caller must preserve each removed image's storage conversion in IR.
    pub fn plan_pointwise_images(
        &self,
        descs: &[ImageDesc],
        pointwise: &[bool],
        dump: bool,
    ) -> Result<(ImagePlan, Timing), String> {
        self.plan_local_images(descs, pointwise, dump)
    }

    /// Also accepts compiler-proven bounded neighborhoods. The caller must
    /// materialize a legal tiled/recomputed schedule or discard this plan.
    pub fn plan_local_images(
        &self,
        descs: &[ImageDesc],
        pointwise: &[bool],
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
        let plan = self.native_images(descs, pointwise, dump, &mut timing)?;
        timing.total_ns = start.elapsed().as_nanos() as u64;
        Ok((plan, timing))
    }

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
                    value: u32::MAX,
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
            let values: Vec<_> = records
                .iter()
                .map(|r| (r.value != u32::MAX).then_some(Id(r.value)))
                .collect();
            let mut plan = ImagePlan {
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
            self.verify_images(descs, pointwise, &values, &plan)?;
            plan.number_for_binding();
            t.decode_ns = start.elapsed().as_nanos() as u64;
            Ok(plan)
        })
    }
}

#[cfg(all(test, xrg_live))]
mod tests {
    use super::*;
    #[test]
    fn fusion_widths_respect_costs_windows_and_opaque_stages() {
        let light = vec![Some((8, 1)); 33];
        let (w, _) = fusion_widths(&light, false, 256).unwrap();
        assert!(w[0] > 1 && w[0] + w[w[0]] == 33);
        let mut heavy = vec![Some((600, 1)); 12];
        assert!(fusion_widths(&heavy, false, 128).unwrap().0[0] < 12);
        heavy[1] = None;
        assert_eq!(fusion_widths(&heavy, false, 256).unwrap().0[0], 1);
        assert!(fusion_widths(&[Some((20, 5)); 11], false, 256).unwrap().0[0] <= 8);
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
            let (plan, timing) = g.plan_pointwise_images(d, flags, true).unwrap();
            assert!(timing.dump.contains("xrg.producers"));
            plan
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
                let (plan, timing) = g.plan_pointwise_images(d, flags, true).unwrap();
                assert!(timing.dump.contains("xrg.producers"));
                plan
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
        let (plan, t) = graph.plan_images(&descs, true).unwrap();
        assert!(t.dump.contains("xrg.producers"));
        plan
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

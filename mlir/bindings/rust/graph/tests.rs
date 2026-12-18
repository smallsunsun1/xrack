use super::*;

fn sample(reverse: bool, mask: u8, bounces: u32) -> RenderGraph {
    let mut g = RenderGraph::default();
    let upload = g.add("upload", Op::Task, &[]).unwrap();
    let a = g.add("shadow", Op::Task, &[upload]).unwrap();
    let b = g.add("skin", Op::Task, &[upload]).unwrap();
    g.add("unused", Op::Task, &[b]).unwrap();
    let mut last = g
        .add(
            "join",
            Op::Task,
            if reverse { vec![b, a] } else { vec![a, b] }.as_slice(),
        )
        .unwrap();
    for level in 0..4 {
        if mask & (1 << level) == 0 {
            continue;
        }
        last = g.add("grid", Op::Grid(level), &[last]).unwrap();
        last = g.add("inject", Op::Inject, &[last]).unwrap();
        for i in 0..bounces {
            last = g.add("diffuse", Op::Bounce(i), &[last]).unwrap();
        }
        last = g.add("history", Op::Accumulate, &[last]).unwrap();
    }
    let dst = g.add("opaque", Op::Raster, &[last]).unwrap();
    g.output(dst).unwrap();
    g
}
#[test]
fn graph_identity_covers_edges_and_producers() {
    let mut cache = Cache::default();
    let g = sample(false, 5, 3);
    assert!(!cache.get(g.clone(), Backend::Rust).unwrap().1);
    assert!(cache.get(g, Backend::Rust).unwrap().1);
    let (plan, hit) = cache.get(sample(true, 5, 3), Backend::Rust).unwrap();
    assert!(!hit);
    assert_eq!(plan.order[..4], [Id(0), Id(2), Id(1), Id(4)]);
    assert_eq!(plan.slots, [0, 1]);
}
#[test]
fn resource_reads_order_later_writes_and_reject_invalid_phases() {
    let mut g = RenderGraph::default();
    let mut image = Resource::default();
    let a = g
        .access("fill", Op::Task, &mut [], &mut [&mut image])
        .unwrap();
    let b = g
        .access("copy", Op::Task, &mut [&mut image], &mut [])
        .unwrap();
    let c = g
        .access("rewrite", Op::Task, &mut [], &mut [&mut image])
        .unwrap();
    let dst = g.add("present", Op::Raster, &[c]).unwrap();
    g.output(dst).unwrap();
    assert!(g.add("backwards", Op::Task, &[dst]).is_err());
    assert!(g.add("missing", Op::Task, &[Id(99)]).is_err());
    assert_eq!(
        g.compile(Backend::Rust, false).unwrap().0.order,
        [a, b, c, dst]
    );
    #[cfg(xrg_live)]
    assert_eq!(
        g.compile(Backend::Mlir, false).unwrap().0.order,
        [a, b, c, dst]
    );
}
#[cfg(xrg_live)]
#[test]
fn mlir_compiles_the_actual_graph_and_prunes_unused_branches() {
    for reverse in [false, true] {
        for mask in 0..16 {
            for bounces in 1..=12 {
                let g = sample(reverse, mask, bounces);
                let reference = g.compile(Backend::Rust, false).unwrap().0;
                let (plan, stats) = g.compile(Backend::Mlir, true).unwrap();
                assert_eq!(reference, plan);
                let (before, after) = stats.dump.split_once("// Scheduled DAG").unwrap();
                assert!(before.contains("unused"));
                assert!(!after.contains("unused"));
                if mask != 0 {
                    assert!(after.contains("xrg.finish"));
                }
            }
        }
    }
}
#[test]
fn malformed_light_graph_is_rejected() {
    let mut g = RenderGraph::default();
    let grid = g.add("grid", Op::Grid(2), &[]).unwrap();
    let light = g.add("inject", Op::Inject, &[grid]).unwrap();
    let wrong = g.add("skip", Op::Bounce(1), &[light]).unwrap();
    let output = g.add("store", Op::Accumulate, &[wrong]).unwrap();
    g.output(output).unwrap();
    assert!(g.compile(Backend::Rust, false).is_err());
    assert!(g.compile(Backend::Mlir, false).is_err());
}

#[test]
fn only_adjacent_private_images_may_disappear() {
    let mut graph = RenderGraph::default();
    let a = graph.add("input", Op::Filter, &[]).unwrap();
    let b = graph.add("blur", Op::Filter, &[a]).unwrap();
    let c = graph.add("blur", Op::Filter, &[b]).unwrap();
    let d = graph.add("reduce", Op::Filter, &[c]).unwrap();
    graph.add("dead", Op::Task, &[b]).unwrap();
    let stop = graph.add("readback", Op::Task, &[d]).unwrap();
    let last = graph.add("final", Op::Filter, &[stop]).unwrap();
    graph.output(last).unwrap();
    graph.output(a).unwrap();
    graph.output(c).unwrap();
    assert!(graph.add("multi", Op::Filter, &[a, b]).is_err());
    assert!(graph.access("write", Op::Filter, &mut [], &mut []).is_err());
    let (plan, _) = graph.compile(Backend::Rust, false).unwrap();
    assert_eq!(
        plan.filters,
        vec![
            FilterRun {
                start: 0,
                depth: 3,
                keep_first: true
            },
            FilterRun {
                start: 1,
                depth: 2,
                keep_first: false
            },
            FilterRun {
                start: 2,
                depth: 2,
                keep_first: true
            },
        ]
    );
    #[cfg(xrg_live)]
    {
        let (native, ir) = graph.compile(Backend::Mlir, true).unwrap();
        assert_eq!(native, plan);
        assert!(ir.dump.contains("xrg.filter_depth = 3"));
        assert!(ir.dump.contains("xrg.keep_first = true"));
    }
}

#[test]
fn exported_depth_reductions_stop_at_workgroup_and_kernel_boundaries() {
    for backend in [Backend::Rust, Backend::Mlir]
        .into_iter()
        .filter(|b| b.available())
    {
        for (levels, expected) in [
            (1, vec![1]),
            (3, vec![3]),
            (5, vec![4, 1]),
            (12, vec![4, 4, 4]),
            (13, vec![4, 4, 4, 1]),
        ] {
            let (stages, timing) = RenderGraph::depth_reductions(backend, levels, true).unwrap();
            assert_eq!(stages, expected);
            if backend == Backend::Mlir && levels >= 4 {
                assert!(timing.dump.contains("xrg.retain_mips"));
            }
        }
        assert!(RenderGraph::depth_reductions(backend, 0, false).is_err());
        let mut g = RenderGraph::default();
        let a = g.add("initial", Op::Filter, &[]).unwrap();
        let b = g.add("depth", Op::DepthInterval, &[a]).unwrap();
        let c = g.add("other", Op::Filter, &[b]).unwrap();
        g.output(c).unwrap();
        assert!(g.compile(backend, false).unwrap().0.filters.is_empty());
    }
}

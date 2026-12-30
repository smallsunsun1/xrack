use std::{hint::black_box, time::Instant};
use xrg_plans::{Pipeline, Shape};

use clap::Parser;
use xrg_plans::graph::{Cache, Op, RenderGraph};

#[derive(Parser)]
struct Options {
    /// Measure dynamic XRG compilation and cached plan lookup.
    #[arg(long)]
    graphs: bool,
}

fn main() -> Result<(), String> {
    if Options::parse().graphs {
        return graphs();
    }
    table_bench().map_err(String::from)
}

fn synthetic(n: usize) -> Result<RenderGraph, String> {
    let mut g = RenderGraph::default();
    let mut last = g.add("upload", Op::Task, &[])?;
    let mut shared = last;
    for i in 1..n - 1 {
        if i % 7 == 0 {
            g.add(format!("unused_{i}"), Op::Task, &[last])?;
        } else {
            let deps = if i % 3 == 0 {
                vec![last, shared]
            } else {
                vec![last]
            };
            last = g.add(format!("dispatch_{i}"), Op::Task, &deps)?;
            if i % 20 == 0 {
                shared = last;
            }
        }
    }
    let output = g.add("present", Op::Raster, &[last])?;
    g.output(output)?;
    Ok(g)
}

fn graphs() -> Result<(), String> {
    println!(
        "nodes,kept,round,backend,build_ns,setup_ns,build_ops_ns,verify_ns,optimize_ns,export_ns,decode_ns,total_ns,structural_lookup_ns"
    );
    for n in [32, 256, 1024, 4096, 10000] {
        for round in 0..12 {
            let start = Instant::now();
            let graph = synthetic(n)?;
            let build = start.elapsed().as_nanos();
            let (plan, t) = graph.compile(false)?;
            let kept = plan.order.len();
            if kept != n - (n - 2) / 7 {
                return Err("unexpected dead pass count".into());
            }
            let mut cache = Cache::default();
            let (cached, hit) = cache.get(graph.clone())?;
            if hit || cached != &plan {
                return Err("inconsistent plan cache".into());
            }
            {
                let start = Instant::now();
                for _ in 0..32 {
                    black_box(cache.find(black_box(&graph)).ok_or("cache miss")?);
                }
                let lookup = start.elapsed().as_nanos() / 32;
                println!(
                    "{n},{kept},{round},Mlir,{build},{},{},{},{},{},{},{},{lookup}",
                    t.setup_ns,
                    t.build_ops_ns,
                    t.verify_ns,
                    t.optimize_ns,
                    t.export_ns,
                    t.decode_ns,
                    t.total_ns
                );
            }
        }
    }
    Ok(())
}

fn table_bench() -> Result<(), &'static str> {
    println!("pipeline,mask,bounces,round,kind,ns");
    for p in Pipeline::ALL {
        for (mask, n) in [(1, 1), (5, 3), (15, 5), (15, 12)] {
            let shape = Shape::new(mask, n)?;
            for round in 0..12 {
                for kind in ["lookup", "decode"] {
                    let start = Instant::now();
                    for _ in 0..10000 {
                        let s = black_box(shape);
                        match kind {
                            "lookup" => {
                                black_box(s.aot(p));
                            }
                            _ => {
                                black_box(s.mlir(p)?);
                            }
                        }
                    }
                    let ns = start.elapsed().as_nanos() as f64 / 10000.;
                    println!("{p:?},{mask},{n},{round},{kind},{ns:.3}");
                }
            }
        }
    }
    Ok(())
}

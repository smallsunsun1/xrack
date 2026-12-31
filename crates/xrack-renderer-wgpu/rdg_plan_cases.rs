//! Generate paired declaration-order and packed plans for the offline
//! validator. Keep graph generation independent of the Python version oracle.
//! No GPU or shell-specific build paths are required.
use clap::Parser;
use std::io::{self, Write};
use std::time::Instant;
use xrack_renderer_wgpu::rdg::{Access, FrameGraph, Kind, Pipe};

#[derive(Parser)]
struct Options {
    /// Measure the graph compiler on independent branches, with no GPU work.
    #[arg(long)]
    timings: bool,
}

struct Cases(u64);

impl Cases {
    fn pick(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((self.0 >> 24) % limit as u64) as usize
    }

    fn range(&mut self, resource: usize) -> std::ops::Range<u64> {
        // A cell is an aligned word or a single mip of an array layer.
        let unit = if resource.is_multiple_of(2) { 4 } else { 1 };
        let start = self.pick(16);
        let end = start + 1 + self.pick(16 - start);
        start as u64 * unit..end as u64 * unit
    }

    fn graph(&mut self, case: usize) -> Result<(FrameGraph, Vec<u64>), String> {
        let mut graph = FrameGraph::default();
        let n = 4 + 2 * self.pick(5);
        let mut resources = Vec::with_capacity(n);
        for i in 0..n {
            let kind = if i.is_multiple_of(2) {
                Kind::Buffer { bytes: 64 }
            } else {
                Kind::Image {
                    size: [64, 32],
                    mips: 4,
                    layers: 4,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                }
            };
            let r = graph.resource(format!("r{i}"), kind, i == 1);
            if i != 1 {
                graph.pass(
                    format!("seed{i}"),
                    Pipe::Compute,
                    [r.all(Access::StorageWrite)],
                    false,
                );
            }
            resources.push(r);
        }
        let dead = graph.resource("dead", Kind::Buffer { bytes: 64 }, false);
        graph.pass(
            "orphan",
            Pipe::Compute,
            [dead.all(Access::StorageWrite)],
            false,
        );

        // Exercise both short schedules and graphs beyond the bounded search.
        let steps = if case.is_multiple_of(16) {
            100 + self.pick(52)
        } else {
            8 + self.pick(21)
        };
        for t in 0..steps {
            let a = self.pick(n);
            let b = (a + 1 + self.pick(n - 1)) % n;
            let source = self.range(a);
            let target = self.range(b);
            let pipe = if self.pick(3) == 0 {
                Pipe::Graphics
            } else {
                Pipe::Compute
            };
            let read = match self.pick(5) {
                0 => Access::CopySrc,
                1 if a.is_multiple_of(2) => Access::Uniform,
                1 => Access::Sample,
                _ => Access::StorageRead,
            };
            let write = match self.pick(7) {
                0 => Access::CopyDst,
                1 => Access::StorageReadWrite,
                _ => Access::StorageWrite,
            };
            let output = if self.pick(3) == 0 {
                resources[b].all(write)
            } else {
                resources[b].at(target, write)
            };
            let i = graph.pass(
                format!("work{t}"),
                pipe,
                [resources[a].at(source, read), output],
                t % 9 == 1,
            );
            if t > 0 && self.pick(7) == 0 {
                graph.depends_on(i, i - 1)?;
            }
        }
        for &r in &resources[..3] {
            graph.export(r)?;
        }
        let times = (0..n + steps)
            .map(|_| (self.pick(200) + 1) as u64)
            .collect();
        Ok((graph, times))
    }
}

/// Each summary must keep its input until the graphics read. On one lane
/// the next producer can reuse the same slot. Across lanes, moving a task
/// later in the list cannot make its preceding graphics read retire.
fn independent_scratch(outputs: usize, timings: bool) -> Result<(), String> {
    const BYTES: u64 = 65536;
    let mut graph = FrameGraph::default();
    let mut layers = Vec::with_capacity(outputs);
    for i in 0..outputs {
        let scratch = graph.resource(format!("scratch {i}"), Kind::Buffer { bytes: BYTES }, false);
        graph.pass(
            format!("compute {i}"),
            Pipe::Compute,
            [scratch.all(Access::StorageWrite)],
            false,
        );
        layers.push(scratch);
    }
    for (i, scratch) in layers.into_iter().enumerate() {
        let result = graph.resource(format!("word {i}"), Kind::Buffer { bytes: 4 }, false);
        graph.pass(
            format!("summarize {i}"),
            Pipe::Graphics,
            [
                scratch.all(Access::StorageRead),
                result.all(Access::StorageWrite),
            ],
            false,
        );
        graph.export(result)?;
    }
    for parallel in [false, true] {
        let base = graph.compile(parallel)?;
        assert_eq!(base.allocated_bytes, outputs as u64 * (BYTES + 4));
        let expected = if parallel {
            base.allocated_bytes
        } else {
            BYTES + outputs as u64 * 4
        };
        let mut samples = Vec::new();
        for round in 0..if timings { 9 } else { 1 } {
            let start = Instant::now();
            let plan = graph.compile_packed(parallel, None)?;
            let elapsed = start.elapsed();
            assert_eq!(plan.passes.len(), outputs * 2);
            assert_eq!(plan.allocated_bytes, expected);
            assert_eq!(
                plan.passes.iter().map(|p| p.waits.len()).sum::<usize>(),
                if parallel { outputs } else { 0 }
            );
            if round >= 2 {
                samples.push(elapsed.as_nanos());
            }
        }
        if timings {
            samples.sort_unstable();
            println!(
                "passes={} parallel={parallel} baseline_bytes={} planned_bytes={expected} median_ns={}",
                outputs * 2,
                base.allocated_bytes,
                samples[3]
            );
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse();
    for width in [32, 128, 512, 2048] {
        independent_scratch(width, options.timings)?;
    }
    if options.timings {
        return Ok(());
    }
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut cases = Cases(0xd8ee9354);
    for case in 0..512 {
        let (graph, _times) = cases.graph(case)?;
        for parallel in [false, true] {
            let base = graph.compile(parallel)?;
            let packed = graph.compile_packed(parallel, None)?;
            #[cfg(xrg_live)]
            {
                let ir = graph
                    .frame_ir(parallel, Some(&_times))
                    .map_err(|e| format!("frame {case}, parallel {parallel}, {e}"))?;
                for op in ["xrg.history", "xrg.variant", "xrg.profile"] {
                    assert!(ir.contains(op), "missing {op} in frame {case}");
                }
            }
            // The two private exports can never fit under a zero-byte cap.
            assert!(
                graph.compile_packed(parallel, Some(0)).is_err(),
                "unbounded frame {case}"
            );
            serde_json::to_writer(&mut output, &(case, parallel, base.json(), packed.json()))?;
            writeln!(&mut output)?;
        }
    }
    output.flush()?;
    Ok(())
}

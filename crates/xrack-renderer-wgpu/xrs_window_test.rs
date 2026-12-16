//! Use the renderer's unmodified authored SSAO shader as the reference.
//! No simulated CPU result and no change to its buffer or uniform ABI.
use super::{Gpu, Result, gpu, measure_ordered};
use gpu::util::DeviceExt;
use std::{borrow::Cow, time::Instant};
use xrg_plans::graph::naga_ir::{self, WindowPass, specialize_window};
const AO: &str = concat!(
    include_str!("src/scene3d/screen_depth.wgsl"),
    "\n",
    include_str!("src/scene3d/occlusion.wgsl")
);

#[test]
fn window_shape_and_rejections() -> Result<()> {
    let m = naga_ir::parse_wgsl(AO)?;
    for r in [1, 2] {
        let fixed = specialize_window(&m, "soften", r, WindowPass::Fixed, true)?;
        let flat = specialize_window(&m, "soften", r, WindowPass::Unroll, true)?;
        let interior = specialize_window(&m, "soften", r, WindowPass::Interior, true)?;
        assert!(interior.after.contains("xrs.interior"));
        assert!(interior.after.matches("scf.if").count() < flat.after.matches("scf.if").count());
        assert_eq!(fixed.before, flat.before);
        assert_eq!(fixed.after.matches("scf.for").count(), 2);
        assert!(fixed.after.contains("scf.if"));
        assert!(fixed.after.contains("math.absi"));
        assert!(!flat.after.contains("scf.for"));
        assert!(!flat.after.contains("math.absi"));
        assert_eq!(
            flat.after.matches("xrs.assign").count(),
            fixed.after.matches("xrs.assign").count() * (r as usize * 2 + 1).pow(2)
        );
        println!("radius={r} fixed={} unrolled={}", fixed.steps, flat.steps);
        if let Some(dir) = std::env::var_os("XRACK_WINDOW_DUMP") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::write(dir.join(format!("input-{r}.mlir")), fixed.before)?;
            std::fs::write(dir.join(format!("interior-{r}.mlir")), interior.after)?;
            #[cfg(xrs_wgsl)]
            std::fs::write(
                dir.join(format!("interior-{r}.wgsl")),
                naga_ir::write_wgsl(&interior.module)?.source,
            )?;
            std::fs::write(dir.join(format!("fixed-{r}.mlir")), fixed.after)?;
            std::fs::write(dir.join(format!("unroll-{r}.mlir")), flat.after)?;
            #[cfg(xrs_wgsl)]
            std::fs::write(
                dir.join(format!("unroll-{r}.wgsl")),
                naga_ir::write_wgsl(&flat.module)?.source,
            )?;
        }
    }
    for (entry, r) in [("compute", 1), ("soften", 0), ("soften", 4), ("absent", 1)] {
        assert!(specialize_window(&m, entry, r, WindowPass::Unroll, false).is_err());
    }
    for modified in [
        AO.replace("x <= radius", "x < radius"),
        AO.replace("y += 1", "y += 2"),
        AO.replace("x <= radius", "x <= radius + 1"),
        AO.replace("sum += sample.x", "x += 1; sum += sample.x"),
        AO.replace(
            "weights += weight;",
            "weights += weight; workgroupBarrier();",
        ),
    ] {
        if let Ok(m) = naga_ir::parse_wgsl(&modified) {
            assert!(specialize_window(&m, "soften", 1, WindowPass::Unroll, false).is_err());
        }
    }
    Ok(())
}

struct Inputs {
    raw: gpu::Buffer,
    out: gpu::Buffer,
    uniform: gpu::Buffer,
    size: [u32; 2],
}
impl Inputs {
    fn new(g: &Gpu, size: [u32; 2], amount: f32, sparse: bool) -> Self {
        let [w, h] = size;
        let mut samples = Vec::with_capacity(16 + w as usize * h as usize * 8);
        for v in [w, h, 0, 0] {
            samples.extend(v.to_le_bytes());
        }
        for y in 0..h {
            for x in 0..w {
                let id = y * w + x;
                let hash = id.wrapping_mul(2654435761) ^ x.rotate_left(13);
                // A sloping surface, two abrupt depth steps and optionally
                // empty sky blocks. Every workload also has isolated holes.
                let z = if (sparse && (x / 32 + y / 32) % 4 != 0) || id % 79 == 13 {
                    0.
                } else {
                    1. + (x % 31) as f32 * 0.002
                        + (y % 29) as f32 * 0.003
                        + if x > w / 2 { 12. } else { 0. }
                };
                let ao = if z == 0. {
                    0.
                } else {
                    (hash & 65535) as f32 / 65535.
                };
                samples.extend(ao.to_le_bytes());
                samples.extend(z.to_le_bytes());
            }
        }
        let mut params = [0u8; 224];
        params[192..196].copy_from_slice(&1.5f32.to_le_bytes());
        params[208..212].copy_from_slice(&amount.to_le_bytes());
        let init = |contents, usage| {
            g.device
                .create_buffer_init(&gpu::util::BufferInitDescriptor {
                    label: None,
                    contents,
                    usage,
                })
        };
        Self {
            raw: init(&samples, gpu::BufferUsages::STORAGE),
            out: g.buffer(
                samples.len() as u64,
                gpu::BufferUsages::STORAGE
                    | gpu::BufferUsages::COPY_SRC
                    | gpu::BufferUsages::COPY_DST,
            ),
            uniform: init(&params, gpu::BufferUsages::UNIFORM),
            size,
        }
    }
    fn bind(&self, g: &Gpu, p: &gpu::ComputePipeline) -> gpu::BindGroup {
        g.device.create_bind_group(&gpu::BindGroupDescriptor {
            label: None,
            layout: &p.get_bind_group_layout(0),
            entries: &[(1, &self.uniform), (2, &self.out), (3, &self.raw)].map(
                |(binding, buffer)| gpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                },
            ),
        })
    }
    fn encode(
        &self,
        encoder: &mut gpu::CommandEncoder,
        p: &gpu::ComputePipeline,
        group: &gpu::BindGroup,
        q: Option<&gpu::QuerySet>,
    ) {
        let mut pass = encoder.begin_compute_pass(&gpu::ComputePassDescriptor {
            label: Some("SSAO soften"),
            timestamp_writes: q.map(|query_set| gpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            }),
        });
        pass.set_pipeline(p);
        pass.set_bind_group(0, group, &[]);
        pass.dispatch_workgroups(self.size[0].div_ceil(8), self.size[1].div_ceil(8), 1);
    }
    fn read(&self, g: &Gpu, p: &gpu::ComputePipeline, group: &gpu::BindGroup) -> Result<Vec<u8>> {
        let mut enc = g.device.create_command_encoder(&Default::default());
        enc.clear_buffer(&self.out, 0, None);
        self.encode(&mut enc, p, group, None);
        let buf = g.buffer(
            self.out.size(),
            gpu::BufferUsages::COPY_DST | gpu::BufferUsages::MAP_READ,
        );
        enc.copy_buffer_to_buffer(&self.out, 0, &buf, 0, self.out.size());
        g.queue.submit([enc.finish()]);
        g.read(&buf)
    }
}

fn pipeline(g: &Gpu, source: gpu::ShaderSource<'_>) -> gpu::ComputePipeline {
    let module = g.device.create_shader_module(gpu::ShaderModuleDescriptor {
        label: None,
        source,
    });
    g.device
        .create_compute_pipeline(&gpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("soften"),
            compilation_options: Default::default(),
            cache: None,
        })
}

fn check(
    inputs: &Inputs,
    g: &Gpu,
    pipelines: &[gpu::ComputePipeline],
) -> Result<Vec<gpu::BindGroup>> {
    let groups: Vec<_> = pipelines.iter().map(|p| inputs.bind(g, p)).collect();
    let expected = inputs.read(g, &pipelines[0], &groups[0])?;
    assert_eq!(
        &expected[..8],
        &inputs
            .size
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>()
    );
    assert!(expected[16..].iter().any(|&b| b != 0));
    for (i, p) in pipelines.iter().enumerate().skip(1) {
        let actual = inputs.read(g, p, &groups[i])?;
        let mut changed = 0;
        let mut max = 0f32;
        let mut ulp = 0;
        for (exp, got) in expected
            .as_chunks::<8>()
            .0
            .iter()
            .zip(actual.as_chunks::<8>().0)
        {
            assert_eq!(&exp[4..], &got[4..], "depth or header changed");
            let a = f32::from_le_bytes(exp[..4].try_into()?);
            let b = f32::from_le_bytes(got[..4].try_into()?);
            assert!(a.is_finite() && b.is_finite());
            changed += usize::from(a.to_bits() != b.to_bits());
            max = max.max((a - b).abs());
            ulp = ulp.max(a.to_bits().abs_diff(b.to_bits()));
        }
        println!(
            "compare {:?} variant={i} changed={changed} max_abs={max} ulp={ulp}",
            inputs.size
        );
        assert!(max <= 1e-6);
    }
    Ok(groups)
}

#[test]
fn window_gpu_matches_dynamic_wgsl() -> Result<()> {
    let g = Gpu::new(false)?;
    let m = naga_ir::parse_wgsl(AO)?;
    let direct = pipeline(&g, gpu::ShaderSource::Wgsl(AO.into()));
    for r in [1, 2] {
        let mut variants = vec![direct.clone()];
        for pass in [WindowPass::Fixed, WindowPass::Unroll, WindowPass::Interior] {
            let code = specialize_window(&m, "soften", r, pass, false)?;
            #[cfg(xrs_wgsl)]
            if pass != WindowPass::Fixed {
                let wgsl = naga_ir::write_wgsl(&code.module)?;
                variants.push(pipeline(&g, gpu::ShaderSource::Wgsl(wgsl.source.into())));
            }
            variants.push(pipeline(
                &g,
                gpu::ShaderSource::Naga(Cow::Owned(code.module)),
            ));
        }
        for (size, amount, sparse) in [
            ([1, 1], 0.2, false),
            ([3, 7], 0.9, true),
            ([87, 53], 0.25, false),
            ([65, 49], 1., true),
            ([47, 13], 1. / 3., false),
            ([139, 81], 0.8, false),
        ] {
            // Force both matching and nonmatching specialization hints.
            println!("hint={r} amount={amount} sparse={sparse}");
            check(&Inputs::new(&g, size, amount, sparse), &g, &variants)?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "paired Metal/Vulkan benchmark"]
fn benchmark_window() -> Result<()> {
    let g = Gpu::new(true)?;
    let start = Instant::now();
    let m = naga_ir::parse_wgsl(AO)?;
    println!("parse_ns={}", start.elapsed().as_nanos());
    let start = Instant::now();
    let direct = pipeline(&g, gpu::ShaderSource::Wgsl(AO.into()));
    println!("direct_pipeline_ns={}", start.elapsed().as_nanos());
    // A balanced Latin square and its reverse balance position and predecessor.
    let orders: [[usize; 5]; 10] = std::array::from_fn(|i| {
        std::array::from_fn(|j| ([0, 1, 4, 2, 3][if i < 5 { j } else { 4 - j }] + i) % 5)
    });
    for (r, amount) in [(1, 0.25), (2, 0.8)] {
        let mut variants = vec![direct.clone()];
        // Only this test control freezes the radius in the authored text.
        let source = AO.replace(
            "let radius = i32(ceil(support)) - 1;",
            &format!("let radius = {r}i;"),
        );
        assert_ne!(source, AO);
        let start = Instant::now();
        variants.push(pipeline(&g, gpu::ShaderSource::Wgsl(source.into())));
        println!("literal_pipeline,{r},{}", start.elapsed().as_nanos());
        for pass in [WindowPass::Fixed, WindowPass::Unroll, WindowPass::Interior] {
            let start = Instant::now();
            let program = specialize_window(&m, "soften", r, pass, false)?;
            let first = start.elapsed().as_nanos();
            let start = Instant::now();
            variants.push(pipeline(
                &g,
                gpu::ShaderSource::Naga(Cow::Owned(program.module)),
            ));
            let driver = start.elapsed().as_nanos();
            let mut compile = Vec::new();
            let mut passes = Vec::new();
            for _ in 0..31 {
                let t = Instant::now();
                let p = specialize_window(&m, "soften", r, pass, false)?;
                compile.push(t.elapsed().as_nanos());
                passes.push(p.optimize_ns);
            }
            compile.sort_unstable();
            passes.sort_unstable();
            println!(
                "compile,{r},{pass:?},{first},{driver},{},{}",
                compile[15], passes[15]
            );
        }
        for (size, sparse) in [
            ([960, 540], false),
            ([1920, 1080], false),
            ([1920, 1080], true),
        ] {
            let inputs = Inputs::new(&g, size, amount, sparse);
            let groups = check(&inputs, &g, &variants)?;
            let [w, h] = size;
            measure_ordered(
                &g,
                &orders,
                4,
                |i, enc, q| inputs.encode(enc, &variants[i], &groups[i], Some(q)),
                |i, round, cpu, ns| {
                    println!(
                        "window,{r},{w},{h},{sparse},{round},{},{cpu},{ns}",
                        ["hand", "literal", "fixed", "unroll", "interior"][i]
                    );
                },
            )?;
        }
    }
    Ok(())
}

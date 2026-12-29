//! Hardware checks for tiled filter graphs. The reference uses the renderer's
//! original fragment entries and two independent RGBA16Float attachments.
use super::{Draw, Format, Gpu, Result, Run, Usage, gpu, measure_three};
use gpu::util::DeviceExt;
use xrg_plans::graph::tiles::{Chain, Filter, Program, half_constants};

const BLOOM: &str = include_str!("src/scene3d/bloom.wgsl");

fn compile(
    chain: Chain,
    lanes: u32,
    bytes: u32,
    dump: bool,
) -> std::result::Result<Program, String> {
    static LIB: std::sync::OnceLock<std::result::Result<gpu::naga::Module, String>> =
        std::sync::OnceLock::new();
    let library = LIB
        .get_or_init(|| {
            gpu::naga::front::wgsl::parse_str(BLOOM).map_err(|e| e.emit_to_string(BLOOM))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    xrg_plans::graph::naga_ir::tiles(chain, lanes, bytes, library, dump)
}

struct Inputs {
    source: gpu::TextureView,
    sampler: gpu::Sampler,
    uniform: gpu::Buffer,
    levels: [gpu::TextureView; 2],
}

impl Inputs {
    fn new(gpu: &Gpu, chain: Chain, size: [u32; 2], per_channel: bool) -> Self {
        let [w, h] = size;
        let mut bytes = Vec::with_capacity((w * h * 8) as usize);
        for i in 0..w * h {
            let seed = i.wrapping_mul(2654435761);
            for shift in [1, 8, 16] {
                let v = if i == 0 || i + 1 == w * h {
                    0x4800u16
                } else {
                    0x3000 + ((seed >> shift) & 0x17ffu32) as u16
                };
                bytes.extend(v.to_le_bytes());
            }
            bytes.extend(0x3c00u16.to_le_bytes());
        }
        let source = gpu
            .texture(w, h, Format::Rgba16Float, Some(&bytes))
            .create_view(&Default::default());
        let Some(extents) = chain.extents(size) else {
            panic!("incompatible tile input {size:?} for {chain:?}");
        };
        let levels = extents.map(|[width, height]| {
            gpu.device
                .create_texture(&gpu::TextureDescriptor {
                    label: None,
                    size: gpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: gpu::TextureDimension::D2,
                    format: Format::Rgba16Float,
                    usage: Usage::STORAGE_BINDING
                        | Usage::TEXTURE_BINDING
                        | Usage::RENDER_ATTACHMENT
                        | Usage::COPY_SRC,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let settings = [
            1f32,
            0.5,
            65504.,
            1.1,
            0.02,
            f32::from(u8::from(per_channel)),
            0.,
            0.,
        ];
        let uniform = gpu
            .device
            .create_buffer_init(&gpu::util::BufferInitDescriptor {
                label: None,
                contents: &settings
                    .into_iter()
                    .flat_map(f32::to_le_bytes)
                    .collect::<Vec<_>>(),
                usage: gpu::BufferUsages::UNIFORM,
            });
        let sampler = gpu.device.create_sampler(&gpu::SamplerDescriptor {
            min_filter: gpu::FilterMode::Linear,
            mag_filter: gpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            source,
            sampler,
            uniform,
            levels,
        }
    }

    fn bind(
        &self,
        gpu: &Gpu,
        layout: &gpu::BindGroupLayout,
        mask: u32,
        second: bool,
    ) -> gpu::BindGroup {
        let entries: Vec<_> = (0..5)
            .filter(|i| mask & (1u32 << i) != 0)
            .map(|binding| {
                use gpu::BindingResource::{Sampler, TextureView};
                let resource = match binding {
                    0 => TextureView(if second {
                        &self.levels[0]
                    } else {
                        &self.source
                    }),
                    1 => Sampler(&self.sampler),
                    2 => self.uniform.as_entire_binding(),
                    3 | 4 => TextureView(&self.levels[binding as usize - 3]),
                    _ => unreachable!(),
                };
                gpu::BindGroupEntry { binding, resource }
            })
            .collect();
        gpu.device.create_bind_group(&gpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &entries,
        })
    }

    fn legacy(&self, gpu: &Gpu, high: bool) -> Run {
        let module = gpu
            .device
            .create_shader_module(gpu::ShaderModuleDescriptor {
                label: None,
                source: gpu::ShaderSource::Wgsl(BLOOM.into()),
            });
        let draws = ["extract", if high { "reduce_high" } else { "reduce" }]
            .into_iter()
            .enumerate()
            .map(|(i, entry)| {
                let pipeline = gpu
                    .device
                    .create_render_pipeline(&gpu::RenderPipelineDescriptor {
                        label: Some(entry),
                        layout: None,
                        vertex: gpu::VertexState {
                            module: &module,
                            entry_point: Some("vertex"),
                            compilation_options: Default::default(),
                            buffers: &[],
                        },
                        fragment: Some(gpu::FragmentState {
                            module: &module,
                            entry_point: Some(entry),
                            compilation_options: Default::default(),
                            targets: &[Some(gpu::ColorTargetState {
                                format: Format::Rgba16Float,
                                blend: None,
                                write_mask: gpu::ColorWrites::ALL,
                            })],
                        }),
                        primitive: Default::default(),
                        depth_stencil: None,
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    });
                let group = self.bind(
                    gpu,
                    &pipeline.get_bind_group_layout(0),
                    if i == 0 { 7 } else { 3 },
                    i == 1,
                );
                Draw {
                    pipeline,
                    group,
                    target: self.levels[i].clone(),
                }
            })
            .collect();
        Run(draws)
    }

    fn kernels(&self, gpu: &Gpu, p: &Program) -> [Kernel; 3] {
        let source = gpu::ShaderSource::Naga(std::borrow::Cow::Owned(p.shader.clone()));
        let module = gpu
            .device
            .create_shader_module(gpu::ShaderModuleDescriptor {
                label: None,
                source,
            });
        std::array::from_fn(|i| {
            let entry = ["xrs_first", "xrs_second", "xrs_fused"][i];
            let pipeline = compute(gpu, &module, entry);
            let group = self.bind(
                gpu,
                &pipeline.get_bind_group_layout(0),
                p.bindings[i],
                i == 1,
            );
            let target = self.levels[i.min(1)].texture();
            Kernel {
                pipeline,
                group,
                groups: p.dispatch([target.width(), target.height()]),
            }
        })
    }

    fn read(&self, gpu: &Gpu, level: usize) -> Result<Vec<u8>> {
        let encoder = gpu.device.create_command_encoder(&Default::default());
        gpu.read_texture(encoder, self.levels[level].texture())
    }
}

fn compute(gpu: &Gpu, module: &gpu::ShaderModule, entry: &str) -> gpu::ComputePipeline {
    let info = gpu.device.adapter_info();
    let pipeline = gpu
        .device
        .create_compute_pipeline(&gpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: None,
            module,
            entry_point: Some(entry),
            compilation_options: gpu::PipelineCompilationOptions {
                // Each slot is written by exactly one lane before the barrier.
                zero_initialize_workgroup_memory: false,
                constants: &half_constants(info.backend.to_str(), &info.driver),
                ..Default::default()
            },
            cache: None,
        });
    pipeline
}

struct Kernel {
    pipeline: gpu::ComputePipeline,
    group: gpu::BindGroup,
    groups: [u32; 2],
}

fn dispatch(kernels: &[Kernel], encoder: &mut gpu::CommandEncoder, query: Option<&gpu::QuerySet>) {
    for (i, k) in kernels.iter().enumerate() {
        let mut pass = encoder.begin_compute_pass(&gpu::ComputePassDescriptor {
            label: None,
            timestamp_writes: query.map(|q| gpu::ComputePassTimestampWrites {
                query_set: q,
                beginning_of_pass_write_index: (i == 0).then_some(0),
                end_of_pass_write_index: (i + 1 == kernels.len()).then_some(1),
            }),
        });
        pass.set_pipeline(&k.pipeline);
        pass.set_bind_group(0, &k.group, &[]);
        pass.dispatch_workgroups(k.groups[0], k.groups[1], 1);
    }
}

fn compare(a: &[u8], b: &[u8], tag: &str) -> (usize, u16, f32) {
    fn half(v: u16) -> f32 {
        assert!(v < 0x7c00);
        let e = i32::from(v >> 10);
        let m = f32::from(v & 1023) / 1024.;
        if e == 0 {
            m * 2f32.powi(-14)
        } else {
            (1. + m) * 2f32.powi(e - 15)
        }
    }
    let (mut changed, mut delta, mut abs) = (0, 0, 0f32);
    assert_eq!(a.len(), b.len());
    for (&a, &b) in a.as_chunks::<2>().0.iter().zip(b.as_chunks::<2>().0) {
        let (a, b) = (u16::from_le_bytes(a), u16::from_le_bytes(b));
        if a != b {
            changed += 1;
            delta = delta.max(a.abs_diff(b));
            abs = abs.max((half(a) - half(b)).abs());
        }
    }
    println!(
        "compare {tag} changed={changed}/{} ulp={delta} abs={abs}",
        a.len() / 2
    );
    (changed, delta, abs)
}

fn check(gpu: &Gpu, size: [u32; 2], chain: Chain, lanes: u32, per_channel: bool) -> Result<()> {
    let p = compile(chain, lanes, 16384, false)?;
    println!("case={size:?} {chain:?} group={:?}", p.group);
    let inputs = Inputs::new(gpu, chain, size, per_channel);
    let reference = if chain.first == Filter::Extract
        && matches!(chain.second, Filter::Reduce | Filter::ReduceHigh)
    {
        let run = inputs.legacy(gpu, chain.second == Filter::ReduceHigh);
        Some((run.pixels(gpu)?, inputs.read(gpu, 0)?))
    } else {
        None
    };
    let kernels = inputs.kernels(gpu, &p);
    let execute = |which: &[Kernel]| {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        dispatch(which, &mut encoder, None);
        gpu.read_texture(encoder, inputs.levels[1].texture())
    };
    let split = execute(&kernels[..2])?;
    let first = inputs.read(gpu, 0)?;
    // Clear both attachments. A missing store cannot pass via stale data.
    let reset = || {
        let mut clear = gpu.device.create_command_encoder(&Default::default());
        for view in &inputs.levels {
            let _pass = clear.begin_render_pass(&gpu::RenderPassDescriptor {
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load: gpu::LoadOp::Clear(gpu::Color::TRANSPARENT),
                        store: gpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        gpu.queue.submit([clear.finish()]);
    };
    reset();
    let fused = execute(&kernels[2..])?;
    let retained = inputs.read(gpu, 0)?;
    if chain.keep {
        assert_eq!(compare(&first, &retained, "keep").0, 0);
    } else {
        assert!(retained.iter().all(|&v| v == 0));
    }
    if let Some((expected, mid)) = reference {
        let adapter = gpu.device.adapter_info();
        let bit_exact = adapter.vendor == 0x10de
            && matches!(adapter.backend, gpu::Backend::Vulkan | gpu::Backend::Dx12);
        for (a, b, label) in [
            (&mid, &first, "raster-mid"),
            (&expected, &split, "raster-split"),
            (&expected, &fused, "raster-fused"),
        ] {
            let delta = compare(a, b, label);
            if bit_exact {
                assert_eq!(delta.0, 0, "{label} changed a stored half value");
            }
            assert!(delta.1 <= 1);
        }
    }
    let diff = compare(&split, &fused, "split-final");
    assert!(diff.1 <= 1);
    if chain.first == Filter::BlurX {
        assert_eq!(diff.0, 0);
    }
    Ok(())
}

#[test]
fn tile_parity() -> Result<()> {
    let gpu = Gpu::new(false)?;
    for high in [false, true] {
        for (size, keep, lanes) in [
            ([4, 4], true, 128),
            ([68, 36], false, 64),
            ([256, 128], true, 192),
            ([1920, 1080], true, 128),
        ] {
            check(&gpu, size, Chain::bloom(high, keep), lanes, !keep)?;
        }
    }
    for size in [[1, 1], [3, 27], [151, 77]] {
        check(
            &gpu,
            size,
            Chain {
                first: Filter::BlurX,
                second: Filter::BlurY,
                keep: false,
            },
            64,
            false,
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU timestamps"]
fn benchmark_tiles() -> Result<()> {
    use std::time::Instant;
    let gpu = Gpu::new(true)?;
    let lanes = std::env::var("XRACK_TILE_LANES")
        .ok()
        .map(|n| n.parse::<u32>())
        .transpose()?
        .unwrap_or(128);
    let mut compile_ns = vec![];
    let mut pass_ns = vec![];
    for i in 0..101 {
        let t = Instant::now();
        let p = compile(Chain::bloom(false, true), lanes, 16384, false)?;
        let ns = t.elapsed().as_nanos();
        if i == 0 {
            println!("cold_ns={ns}");
        } else {
            compile_ns.push(ns);
            pass_ns.push(p.optimize_ns);
        }
    }
    compile_ns.sort_unstable();
    pass_ns.sort_unstable();
    println!("warm_ns={} pass_ns={}", compile_ns[50], pass_ns[50]);
    for size in [[1920, 1080], [3840, 2160]] {
        for (high, keep) in [(false, true), (true, true), (false, false)] {
            let chain = Chain::bloom(high, keep);
            let inputs = Inputs::new(&gpu, chain, size, false);
            let legacy = inputs.legacy(&gpu, high);
            let expected = legacy.pixels(&gpu)?;
            let p = compile(chain, lanes, 16384, true)?;
            if let Some(dir) = std::env::var_os("XRACK_TILE_DUMP")
                && keep
                && !high
            {
                let dir = std::path::Path::new(&dir);
                std::fs::write(dir.join("before.mlir"), &p.before)?;
                std::fs::write(dir.join("after.mlir"), &p.after)?;
                std::fs::write(dir.join("bloom-naga.txt"), format!("{:#?}", p.shader))?;
            }
            let kernels = inputs.kernels(&gpu, &p);
            for (kind, which) in [("split", &kernels[..2]), ("fused", &kernels[2..])] {
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                dispatch(which, &mut encoder, None);
                let actual = gpu.read_texture(encoder, inputs.levels[1].texture())?;
                println!("benchmark size={size:?} high={high} keep={keep}");
                let delta = compare(&expected, &actual, kind);
                assert!(delta.1 <= 1);
            }
            measure_three(
                &gpu,
                |i, enc, q| match i {
                    0 => legacy.encode(enc, Some(q)),
                    1 => dispatch(&kernels[..2], enc, Some(q)),
                    _ => dispatch(&kernels[2..], enc, Some(q)),
                },
                |i, round, cpu, ns| {
                    println!(
                        "tile,{},{},{high},{keep},{round},{},{cpu},{ns}",
                        size[0],
                        size[1],
                        ["hand", "split", "fused"][i]
                    );
                },
            )?;
        }
    }
    Ok(())
}

#[test]
fn validate_filter_pairs_and_binding_masks() -> Result<()> {
    use gpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let filters = [
        Filter::Highlight,
        Filter::Extract,
        Filter::Reduce,
        Filter::ReduceHigh,
        Filter::BlurX,
        Filter::BlurY,
    ];
    let library = wgsl::parse_str(BLOOM)?;
    for first in filters {
        for second in filters {
            for keep in [false, true] {
                let ir = xrg_plans::graph::naga_ir::tiles(
                    Chain {
                        first,
                        second,
                        keep,
                    },
                    128,
                    16384,
                    &library,
                    false,
                )?;
                let first_mask = if matches!(first, Filter::Extract | Filter::Highlight) {
                    5
                } else if matches!(first, Filter::Reduce | Filter::ReduceHigh) {
                    3
                } else {
                    1
                };
                let second_mask = if matches!(second, Filter::Extract | Filter::Highlight) {
                    5
                } else if matches!(second, Filter::Reduce | Filter::ReduceHigh) {
                    3
                } else {
                    1
                };
                assert_eq!(
                    ir.bindings,
                    [
                        first_mask | 8,
                        second_mask | 16,
                        first_mask
                            | 16
                            | if keep { 8 } else { 0 }
                            | if matches!(second, Filter::Extract | Filter::Highlight) {
                                4
                            } else {
                                0
                            }
                    ]
                );
                assert_eq!(ir.shader.entry_points.len(), 3);
                // The barrier must be unconditional. Every invocation writes
                // its share of the cache before any output bounds test.
                let body = &ir.shader.entry_points[2].function.body;
                if second == Filter::Highlight {
                    assert_eq!(ir.shared_bytes, 0);
                    assert!(!body.iter().any(|s| matches!(
                        s,
                        gpu::naga::Statement::ControlBarrier(_) | gpu::naga::Statement::Loop { .. }
                    )));
                } else {
                    let fill = body
                        .iter()
                        .position(|s| matches!(s, gpu::naga::Statement::Loop { .. }))
                        .unwrap();
                    assert!(
                        matches!(body[fill+1],gpu::naga::Statement::ControlBarrier(flags) if flags==gpu::naga::Barrier::WORK_GROUP)
                    );
                    assert!(
                        body[fill + 2..]
                            .iter()
                            .any(|s| matches!(s, gpu::naga::Statement::If { .. }))
                    );
                }
                assert!(
                    ir.shader
                        .functions
                        .iter()
                        .any(|(_, f)| f.name.as_deref() == Some("xrs_b")
                            && !f.named_expressions.is_empty())
                );
                let module = &ir.shader;
                let info = Validator::new(
                    ValidationFlags::all(),
                    Capabilities::SHADER_FLOAT16_IN_FLOAT32,
                )
                .validate(module)?;
                for (name, mask) in ["xrs_first", "xrs_second", "xrs_fused"]
                    .into_iter()
                    .zip(ir.bindings)
                {
                    let i = module
                        .entry_points
                        .iter()
                        .position(|entry| entry.name == name)
                        .ok_or("missing XRS entry")?;
                    let entry = info.get_entry_point(i);
                    let mut actual = 0;
                    for (id, var) in module.global_variables.iter() {
                        if let Some(slot) = &var.binding
                            && !entry[id].is_empty()
                        {
                            assert_eq!(slot.group, 0);
                            actual |= 1u32 << slot.binding;
                        }
                    }
                    assert_eq!(mask, actual, "{first:?}/{second:?} {name}");
                    assert_eq!(
                        module.entry_points[i].workgroup_size,
                        [ir.group[0], ir.group[1], 1]
                    );
                }
            }
        }
    }
    Ok(())
}

// Inspect the post-specialization Metal emitted by Naga. This is a diagnostic
// reproduction with placeholder resource indices, not a driver binary dump.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "dumps Metal sources on demand"]
fn dump_naga_msl() -> Result<()> {
    use gpu::naga::{
        self,
        back::{PipelineConstants, msl, pipeline_constants},
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let dir = std::path::PathBuf::from(std::env::var("XRACK_NAGA_DUMP")?);
    let library = naga::front::wgsl::parse_str(BLOOM)?;
    let chain = Chain::bloom(true, true);
    let native = xrg_plans::graph::naga_ir::tiles(chain, 128, 16384, &library, false)?;
    let mut constants = PipelineConstants::default();
    for (name, value) in half_constants("metal", "") {
        constants.insert(name.to_owned(), value);
    }
    let mut unnamed = native.shader.clone();
    for (_, f) in unnamed.functions.iter_mut() {
        if matches!(f.name.as_deref(), Some("xrs_a" | "xrs_b")) {
            f.named_expressions.clear();
        }
    }
    for (tag, module) in [("naga", native.shader), ("unnamed", unnamed)] {
        let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module)?;
        for ep in ["xrs_first", "xrs_second", "xrs_fused"] {
            let (m, info) = pipeline_constants::process_overrides(
                &module,
                &info,
                Some((naga::ShaderStage::Compute, ep)),
                &constants,
            )?;
            let mut options = msl::Options {
                lang_version: (2, 4),
                zero_initialize_workgroup_memory: false,
                ..Default::default()
            };
            options.bounds_check_policies.index = naga::proc::BoundsCheckPolicy::Restrict;
            options.bounds_check_policies.image_load = naga::proc::BoundsCheckPolicy::Restrict;
            let (code, report) = msl::write_string(
                &m,
                &info,
                &options,
                &msl::PipelineOptions {
                    entry_point: Some((naga::ShaderStage::Compute, ep.into())),
                    ..Default::default()
                },
            )?;
            assert!(report.entry_point_names.iter().all(|name| name.is_ok()));
            std::fs::write(dir.join(format!("{tag}-{ep}.metal")), code)?;
        }
    }
    Ok(())
}

#[test]
fn infer_bilinear_window_and_respect_limits() {
    let chain = Chain::bloom(true, true);
    assert_eq!(chain.extents([68, 36]), Some([[34, 18], [17, 9]]));
    assert_eq!(chain.extents([67, 36]), None);
    assert_eq!(chain.extents([0, 4]), None);
    let big = compile(chain, 128, 16384, true).unwrap();
    assert_eq!(big.group, [16, 8]);
    assert_eq!(big.candidates, [[16, 8], [8, 8], [8, 4]]);
    assert!(big.after.contains("xrs.candidate_groups"));
    for [x, y] in big.candidates {
        let variant = compile(chain, x * y, 16384, false).unwrap();
        assert_eq!(variant.group, [x, y]);
        assert!(variant.shared_bytes <= 16384);
        assert_eq!(variant.bindings, big.bindings);
    }
    assert_eq!(big.shared_bytes, 34 * 18 * 16);
    assert_eq!(big.bindings, [13, 19, 29]);
    assert_eq!(big.dispatch([17, 9]), [2, 2]);
    assert!(big.after.contains("xrs.window"));
    let small = compile(Chain::bloom(false, false), 128, 5184, false).unwrap();
    assert_eq!(small.group, [8, 8]);
    assert_eq!(small.candidates, [[8, 8], [8, 4], [4, 4]]);
    assert_eq!(
        compile(chain, 16, 16384, false).unwrap().candidates,
        [[4, 4], [0, 0], [0, 0]]
    );
    assert_eq!(small.bindings, [13, 19, 21]);
    assert_eq!(small.bindings[2] & (1 << 3), 0);
    assert!(compile(chain, 15, 16384, false).is_err());
    assert!(compile(chain, 128, 1599, false).is_err());
}

#[test]
fn separable_blur_requires_only_vertical_halo() {
    let chain = Chain {
        first: Filter::BlurX,
        second: Filter::BlurY,
        keep: false,
    };
    assert!(chain.extents([7, 13]).is_some());
    let p = compile(chain, 128, 16384, false).unwrap();
    assert_eq!(p.shared_bytes, 16 * 12 * 16);
    assert_eq!(p.bindings, [9, 17, 17]);
    assert!(
        p.shader.entry_points[2]
            .function
            .body
            .iter()
            .any(|op| matches!(op, gpu::naga::Statement::ControlBarrier(_)))
    );
}

#[cfg(xrg_live)]
#[test]
fn estimate_uses_real_tile_metadata() {
    use xrg_plans::graph::bloom::{Estimate, Path};
    for high in [true, false] {
        let chain = Chain::bloom(high, true);
        let p = compile(chain, 128, 16384, true).unwrap();
        assert_eq!(p.taps, [4, if high { 13 } else { 5 }]);
        let cost = Estimate::prefix(chain, &p, [1920, 1080]).unwrap();
        assert!(cost.halo_pixels > 0);
        assert_eq!(cost.best(), if high { Path::Tile } else { Path::Split });
        assert_eq!(
            Estimate::prefix(chain, &p, [3840, 2160]).unwrap().best(),
            Path::Raster
        );
        assert!(Estimate::prefix(chain, &p, [1921, 1080]).is_none());
    }
}

#[test]
fn cascades_match_separate_rgba16f_stages() -> Result<()> {
    use Filter::*;
    let gpu = Gpu::new(false)?;
    let lib = gpu::naga::front::wgsl::parse_str(BLOOM)?;
    let make =
        |filters: &[Filter]| xrg_plans::graph::naga_ir::cascade(filters, 128, 16384, &lib, true);
    assert!(make(&[BlurX]).is_err());
    assert!(make(&[BlurY; 8]).is_err());
    assert!(make(&[ReduceHigh; 7]).is_err());
    for (size, filters) in [
        ([151, 77], vec![BlurX, BlurY, BlurX]),
        (
            [17, 19],
            vec![BlurX, BlurY, BlurX, BlurY, BlurX, BlurY, BlurX],
        ),
        ([97, 19], vec![BlurX, BlurY, Highlight]),
        ([38, 46], vec![Extract, Highlight, Highlight]),
        ([68, 36], vec![Extract, BlurX, BlurY, ReduceHigh]),
        ([256, 128], vec![Extract, Reduce, Reduce]),
        ([5, 3], vec![BlurX, BlurY, BlurX, BlurY]),
    ] {
        let cascade = make(&filters)?;
        let count = filters.iter().rposition(|&f| f != Highlight).unwrap_or(0);
        assert_eq!(cascade.after.matches("scf.for").count(), count);
        assert_eq!(cascade.after.matches("gpu.barrier").count(), count);
        assert_eq!(cascade.after.matches("memref.store").count(), count);
        assert_eq!(cascade.after.contains("memref.load"), count > 0);
        if count > 0 {
            assert!(cascade.after.contains("vector.broadcast"));
        }
        assert!(cascade.shared_bytes <= 16384);
        assert_eq!(cascade.bindings & (1 << 3), 0);
        if filters.contains(&Extract) {
            assert!(cascade.dispatch([size[0] - 1, size[1]]).is_none());
        }
        if let Some(dir) = std::env::var_os("XRACK_TILE_DUMP") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("cascade-{}.mlir", size[0])),
                &cascade.after,
            )?;
        }
        let mut input = None;
        let mut original = None;
        let mut extent = size;
        for &filter in &filters {
            let chain = Chain {
                first: filter,
                second: BlurX,
                keep: false,
            };
            let p = compile(chain, 128, 16384, false)?;
            let mut stage = Inputs::new(&gpu, chain, extent, false);
            if let Some(view) = input.take() {
                stage.source = view;
            } else {
                original = Some(stage.source.clone());
            }
            let kernels = stage.kernels(&gpu, &p);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            dispatch(&kernels[..1], &mut encoder, None);
            gpu.queue.submit([encoder.finish()]);
            input = Some(stage.levels[0].clone());
            extent = chain.extents(extent).unwrap()[0];
        }
        let mut out = Inputs::new(
            &gpu,
            Chain {
                first: BlurX,
                second: BlurY,
                keep: false,
            },
            extent,
            false,
        );
        out.source = original.unwrap();
        let module = gpu
            .device
            .create_shader_module(gpu::ShaderModuleDescriptor {
                label: None,
                source: gpu::ShaderSource::Naga(std::borrow::Cow::Owned(cascade.shader.clone())),
            });
        let pipeline = compute(&gpu, &module, "xrs_fused");
        let group = out.bind(
            &gpu,
            &pipeline.get_bind_group_layout(0),
            cascade.bindings,
            false,
        );
        let kernel = Kernel {
            pipeline,
            group,
            groups: cascade.dispatch(size).unwrap(),
        };
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        dispatch(&[kernel], &mut enc, None);
        let actual = gpu.read_texture(enc, out.levels[1].texture())?;
        let expected = gpu.read_texture(
            gpu.device.create_command_encoder(&Default::default()),
            input.unwrap().texture(),
        )?;
        println!(
            "cascade {size:?} {filters:?} group={:?} shared={}",
            cascade.group, cascade.shared_bytes
        );
        let diff = compare(&expected, &actual, "cascade");
        assert!(diff.1 <= 1);
        if filters.iter().all(|f| matches!(f, BlurX | BlurY)) {
            assert_eq!(diff.0, 0);
        }
    }
    Ok(())
}

#[test]
fn cascade_preserves_first_image_for_other_consumers() -> Result<()> {
    use xrg_plans::graph::naga_ir;
    let gpu = Gpu::with_shared(false, 48 * 1024)?;
    let lib = naga_ir::parse_wgsl(BLOOM)?;
    for (high, depth) in [(false, 3usize), (true, 3), (false, 4)] {
        let limit = gpu.device.limits().max_compute_workgroup_storage_size;
        // A four-stage 4x4 tile retains the 46², 22² and 10² source windows.
        if depth == 4 && limit < 16 * (46 * 46 + 22 * 22 + 10 * 10) {
            continue;
        }
        let size = if depth == 4 { [272, 144] } else { [152, 88] };
        let chain = Chain::bloom(high, true);
        let refs = Inputs::new(&gpu, chain, size, false);
        let two = compile(chain, 128, 16384, false)?;
        let first = refs.kernels(&gpu, &two);
        let last_chain = Chain {
            first: chain.second,
            second: if depth == 4 {
                chain.second
            } else {
                Filter::BlurX
            },
            keep: false,
        };
        let mut tail = Inputs::new(&gpu, last_chain, size.map(|v| v / 4), false);
        tail.source = refs.levels[1].clone();
        let end = tail.kernels(&gpu, &compile(last_chain, 128, 16384, false)?);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        dispatch(&first[..2], &mut enc, None);
        dispatch(&end[..depth - 2], &mut enc, None);
        gpu.queue.submit([enc.finish()]);
        let expected = [refs.read(&gpu, 0)?, tail.read(&gpu, depth - 3)?];
        let filters = [chain.first, chain.second, chain.second, chain.second];
        let cascade = naga_ir::cascade_with_output(
            &filters[..depth],
            true,
            128,
            if depth == 4 { limit } else { 16384 },
            &lib,
            false,
        )?;
        assert_ne!(cascade.bindings & (1 << 3), 0);
        let mut inputs = Inputs::new(&gpu, chain, size, false);
        inputs.levels[1] =
            Inputs::new(&gpu, last_chain, size.map(|v| v / 4), false).levels[depth - 3].clone();
        println!("cascade depth={depth} shared={}", cascade.shared_bytes);
        let groups = cascade.dispatch(size).unwrap();
        let module = gpu
            .device
            .create_shader_module(gpu::ShaderModuleDescriptor {
                label: None,
                source: gpu::ShaderSource::Naga(std::borrow::Cow::Owned(cascade.shader)),
            });
        let pipeline = compute(&gpu, &module, "xrs_fused");
        let group = inputs.bind(
            &gpu,
            &pipeline.get_bind_group_layout(0),
            cascade.bindings,
            false,
        );
        let kernel = Kernel {
            pipeline,
            group,
            groups,
        };
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        dispatch(&[kernel], &mut enc, None);
        gpu.queue.submit([enc.finish()]);
        assert_eq!(
            compare(&expected[0], &inputs.read(&gpu, 0)?, "kept first").0,
            0
        );
        assert!(compare(&expected[1], &inputs.read(&gpu, 1)?, "cascade tail").1 <= 1);
        #[cfg(xrs_wgsl)]
        {
            let wgsl = naga_ir::write_wgsl(&two.shader)?;
            let module = gpu
                .device
                .create_shader_module(gpu::ShaderModuleDescriptor {
                    label: None,
                    source: gpu::ShaderSource::Wgsl(wgsl.source.into()),
                });
            let pipeline = compute(&gpu, &module, "xrs_fused");
            let inputs = Inputs::new(&gpu, chain, size, false);
            let group = inputs.bind(
                &gpu,
                &pipeline.get_bind_group_layout(0),
                two.bindings[2],
                false,
            );
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            let kernel = Kernel {
                pipeline,
                group,
                groups: two.dispatch(size.map(|n| n / 4)),
            };
            dispatch(&[kernel], &mut enc, None);
            gpu.queue.submit([enc.finish()]);
            assert_eq!(
                compare(&expected[0], &inputs.read(&gpu, 0)?, "exported first").0,
                0
            );
            assert!(
                compare(
                    &refs.read(&gpu, 1)?,
                    &inputs.read(&gpu, 1)?,
                    "exported tile"
                )
                .1 <= 1
            );
        }
    }
    Ok(())
}

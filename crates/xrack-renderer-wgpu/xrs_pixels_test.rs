//! Offscreen comparison. Run with --define=xrg_live=true. The benchmark is
//! opt-in and uses GPU timestamps, not wall time around a synchronous readback.
use std::{error::Error, time::Instant};
use wgpu::{self as gpu, TextureFormat as Format, TextureUsages as Usage, util::DeviceExt};
use xrg_plans::graph::pixels::{Pipeline, Program};

#[cfg(xrg_live)]
mod xrs_tiles_test;
#[cfg(xrg_live)]
mod xrs_window_test;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const ORIGINAL: &str = concat!(
    include_str!("src/scene3d/display_color.wgsl"),
    "\n",
    include_str!("src/scene3d/tone_map.wgsl")
);
const FRAGMENTS: [&str; 8] = [
    "fragment",
    "fragment_bloom",
    "fragment_lut",
    "fragment_bloom_lut",
    "fragment_flare",
    "fragment_bloom_flare",
    "fragment_flare_lut",
    "fragment_bloom_flare_lut",
];

// Independent reference: same helpers, one fullscreen draw per operation.
// No part of this schedule or shader is obtained from the compiler.
const SEPARATE: &str = r#"
@group(0) @binding(9) var a: texture_2d<f32>;
@group(0) @binding(10) var b: texture_2d<f32>;
@group(0) @binding(11) var c: texture_2d<f32>;
@group(0) @binding(12) var d: texture_2d<f32>;
@group(0) @binding(13) var e: texture_2d<f32>;
@fragment fn read_color(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return scene_sample(p.xy);
}
@fragment fn read_bloom(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return vec4f(bloom_glow(p), 0.);
}
@fragment fn read_flare(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return vec4f(flare_glow(p), 0.);
}
@fragment fn map_color(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let at = vec2i(p.xy);
    return display_with_bloom(textureLoad(a, at, 0), textureLoad(b, at, 0).rgb, textureLoad(c, at, 0).rgb);
}
@fragment fn grade_color(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return lut_color(textureLoad(d, vec2i(p.xy), 0));
}
@fragment fn finish_color(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return encode_composite(textureLoad(e, vec2i(p.xy), 0), p.xy);
}
"#;

fn library() -> &'static gpu::naga::Module {
    static LIBRARY: std::sync::OnceLock<gpu::naga::Module> = std::sync::OnceLock::new();
    LIBRARY.get_or_init(|| {
        gpu::naga::front::wgsl::parse_str(ORIGINAL)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(ORIGINAL)))
    })
}

fn tone_map(mode: usize, pipeline: Pipeline, dump: bool) -> std::result::Result<Program, String> {
    xrg_plans::graph::pixels::tone_map(library(), mode, pipeline, dump)
}

struct Shader {
    source: gpu::ShaderSource<'static>,
    entries: Vec<(String, u32)>,
}

impl Shader {
    fn manual(mode: usize) -> Self {
        let mask = 67
            | if mode & 1 != 0 { 12 } else { 0 }
            | if mode & 2 != 0 { 48 } else { 0 }
            | if mode & 4 != 0 { 128 } else { 0 };
        Self {
            source: gpu::ShaderSource::Wgsl(ORIGINAL.into()),
            entries: vec![(FRAGMENTS[mode].into(), mask)],
        }
    }

    fn separate() -> Self {
        Self {
            source: gpu::ShaderSource::Wgsl(format!("{ORIGINAL}\n{SEPARATE}").into()),
            entries: [
                ("read_color", 67),
                ("read_bloom", 14),
                ("read_flare", 194),
                ("map_color", 2 | 512 | 1024 | 2048),
                ("grade_color", 50 | 4096),
                ("finish_color", 2 | 8192),
            ]
            .map(|(name, mask)| (name.to_owned(), mask))
            .into(),
        }
    }

    fn generated(mode: usize, p: &Program) -> Self {
        if p.bindings.len() == 1 {
            if let Err(error) = p.validate_display(mode) {
                panic!("invalid display bindings for mode {mode}: {error}");
            }
        }
        Self {
            source: gpu::ShaderSource::Naga(std::borrow::Cow::Owned(p.module.clone())),
            entries: p
                .bindings
                .iter()
                .enumerate()
                .map(|(i, &mask)| (format!("xrs_pixel_{i}"), mask))
                .collect(),
        }
    }
}

#[test]
#[cfg_attr(not(xrg_live), ignore = "requires --define=xrg_live=true")]
fn reflect_every_stage() {
    use gpu::naga::valid::{Capabilities, ValidationFlags, Validator};
    for mode in 0..8 {
        for pipeline in [Pipeline::Separate, Pipeline::Fuse] {
            let p = tone_map(mode, pipeline, false).unwrap();
            let shader = Shader::generated(mode, &p);
            let module = &p.module;
            let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
                .validate(module)
                .unwrap();
            if pipeline == Pipeline::Fuse {
                assert_eq!(shader.entries[0].1, Shader::manual(mode).entries[0].1);
            }
            for (name, mask) in shader.entries {
                let i = module
                    .entry_points
                    .iter()
                    .position(|e| e.name == name)
                    .unwrap();
                let entry = info.get_entry_point(i);
                let mut actual = 0u32;
                for (id, var) in module.global_variables.iter() {
                    if let Some(slot) = &var.binding
                        && !entry[id].is_empty()
                    {
                        assert_eq!(slot.group, 0);
                        actual |= 1 << slot.binding;
                    }
                }
                assert_eq!(actual, mask, "{mode} {name}");
            }
        }
    }
}

struct Gpu {
    device: gpu::Device,
    queue: gpu::Queue,
}

impl Gpu {
    fn new(timed: bool) -> Result<Self> {
        Self::with_shared(
            timed,
            gpu::Limits::default().max_compute_workgroup_storage_size,
        )
    }
    fn with_shared(timed: bool, bytes: u32) -> Result<Self> {
        let instance =
            gpu::Instance::new(gpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let info = adapter.get_info();
        println!("adapter={}, backend={:?}", info.name, info.backend);
        let (device, queue) = pollster::block_on(adapter.request_device(&gpu::DeviceDescriptor {
            required_limits: gpu::Limits {
                max_compute_workgroup_storage_size:
                    bytes.min(adapter.limits().max_compute_workgroup_storage_size),
                ..Default::default()
            },
            required_features: if timed {
                gpu::Features::TIMESTAMP_QUERY
            } else {
                gpu::Features::empty()
            },
            ..Default::default()
        }))?;
        Ok(Self { device, queue })
    }

    fn read(&self, buffer: &gpu::Buffer) -> Result<Vec<u8>> {
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(gpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(gpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let bytes = buffer.slice(..).get_mapped_range()?.to_vec();
        buffer.unmap();
        Ok(bytes)
    }

    fn buffer(&self, size: u64, usage: gpu::BufferUsages) -> gpu::Buffer {
        self.device.create_buffer(&gpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    fn read_texture(
        &self,
        mut encoder: gpu::CommandEncoder,
        out: &gpu::Texture,
    ) -> Result<Vec<u8>> {
        let row = out.width()
            * if out.format() == Format::Rgba16Float {
                8
            } else {
                4
            };
        let pitch = row.next_multiple_of(256);
        let read = self.buffer(
            u64::from(pitch) * u64::from(out.height()),
            gpu::BufferUsages::COPY_DST | gpu::BufferUsages::MAP_READ,
        );
        encoder.copy_texture_to_buffer(
            out.as_image_copy(),
            gpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: gpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(out.height()),
                },
            },
            out.size(),
        );
        self.queue.submit([encoder.finish()]);
        let mut bytes = self.read(&read)?;
        if row != pitch {
            for y in 0..out.height() as usize {
                let start = y * pitch as usize;
                bytes.copy_within(start..start + row as usize, y * row as usize);
            }
            bytes.truncate(row as usize * out.height() as usize);
        }
        Ok(bytes)
    }

    fn texture(
        &self,
        width: u32,
        height: u32,
        format: Format,
        data: Option<&[u8]>,
    ) -> gpu::Texture {
        let desc = gpu::TextureDescriptor {
            label: None,
            size: gpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: gpu::TextureDimension::D2,
            format,
            usage: Usage::TEXTURE_BINDING
                | if data.is_some() {
                    Usage::COPY_DST
                } else {
                    Usage::RENDER_ATTACHMENT | Usage::COPY_SRC
                },
            view_formats: &[],
        };
        if let Some(bytes) = data {
            self.device
                .create_texture_with_data(&self.queue, &desc, Default::default(), bytes)
        } else {
            self.device.create_texture(&desc)
        }
    }
}

struct Inputs {
    textures: [gpu::TextureView; 4],
    sampler: gpu::Sampler,
    uniform: gpu::Buffer,
    width: u32,
    height: u32,
    format: Format,
    constants: [(&'static str, f64); 3],
}

impl Inputs {
    fn new(gpu: &Gpu, width: u32, height: u32, case: usize) -> Self {
        // Exact binary16 swatches including HDR, transparent and translucent.
        let hdr = |w: u32, h: u32, salt: u32| {
            let mut bytes = Vec::with_capacity((w * h * 8u32) as usize);
            for i in 0..w * h {
                let n = i.wrapping_mul(2654435761u32).wrapping_add(salt);
                let alpha = [0, 0x3400, 0x3800, 0x3c00][(n % 4) as usize];
                for x in [0u32, 7, 15] {
                    let c = if alpha == 0 {
                        0
                    } else {
                        0x2800u16 + ((n >> x) & 0x1fff_u32) as u16
                    };
                    bytes.extend(c.to_le_bytes());
                }
                bytes.extend((alpha as u16).to_le_bytes());
            }
            gpu.texture(w, h, Format::Rgba16Float, Some(&bytes))
                .create_view(&Default::default())
        };
        let lut: Vec<_> = (0..8 * 8 * 8)
            .flat_map(|i| [(i * 13) as u8, (i * 23) as u8, (i * 7) as u8, 255])
            .collect();
        let textures = [
            hdr(width - u32::from(case % 2 == 1) * 7, height, 37),
            hdr(width / 2, height / 2, 53),
            gpu.texture(64, 8, Format::Rgba8Unorm, Some(&lut))
                .create_view(&Default::default()),
            hdr(width / 4, height / 4, 711),
        ];
        let sampler = gpu.device.create_sampler(&gpu::SamplerDescriptor {
            min_filter: gpu::FilterMode::Linear,
            mag_filter: gpu::FilterMode::Linear,
            ..Default::default()
        });
        let (w, h) = (width as f32, height as f32);
        let settings = [
            1.1,
            0.32,
            (case % 6) as f32,
            4.,
            1.12,
            0.91,
            1.08,
            1.,
            8.,
            0.43,
            w,
            h,
            0.1,
            0.2,
            0.3,
            0.25,
            0.4,
            0.15,
            1.,
            2. / w.hypot(h),
            0.22,
            (case % 4) as f32,
            (case % 2) as f32,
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
        let format = match case % 3 {
            0 => Format::Rgba8UnormSrgb,
            1 => Format::Rgba8Unorm,
            _ => Format::Rgba16Float,
        };
        let constants = [
            ("COMPOSITE_ALPHA", (case % 2) as f64),
            ("LINEAR_OUTPUT", f64::from(u8::from(case % 3 == 2))),
            ("PACKED_SIGNAL", f64::from(u8::from(case % 3 == 1))),
        ];
        Self {
            textures,
            sampler,
            uniform,
            width,
            height,
            format,
            constants,
        }
    }
}

struct Draw {
    pipeline: gpu::RenderPipeline,
    group: gpu::BindGroup,
    target: gpu::TextureView,
}

struct Run(Vec<Draw>);

impl Run {
    fn new(gpu: &Gpu, inputs: &Inputs, shader: Shader) -> Self {
        let module = gpu
            .device
            .create_shader_module(gpu::ShaderModuleDescriptor {
                label: None,
                source: shader.source,
            });
        let mut draws: Vec<Draw> = Vec::new();
        for (name, mask) in &shader.entries {
            let last = draws.len() + 1 == shader.entries.len();
            let format = if last {
                inputs.format
            } else {
                Format::Rgba32Float
            };
            let pipeline = gpu
                .device
                .create_render_pipeline(&gpu::RenderPipelineDescriptor {
                    label: Some(name),
                    layout: None,
                    vertex: gpu::VertexState {
                        module: &module,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(gpu::FragmentState {
                        module: &module,
                        entry_point: Some(name),
                        compilation_options: gpu::PipelineCompilationOptions {
                            constants: &inputs.constants,
                            ..Default::default()
                        },
                        targets: &[Some(gpu::ColorTargetState {
                            format,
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
            let entries: Vec<_> = (0..32u32)
                .filter(|i| mask & (1u32 << i) != 0)
                .map(|binding| {
                    use gpu::BindingResource::{Sampler, TextureView};
                    let resource = match binding {
                        0 => TextureView(&inputs.textures[0]),
                        1 => inputs.uniform.as_entire_binding(),
                        2 => TextureView(&inputs.textures[1]),
                        4 => TextureView(&inputs.textures[2]),
                        7 => TextureView(&inputs.textures[3]),
                        3 | 5 | 6 => Sampler(&inputs.sampler),
                        9.. => TextureView(&draws[binding as usize - 9].target),
                        _ => panic!("unexpected binding {binding}"),
                    };
                    gpu::BindGroupEntry { binding, resource }
                })
                .collect();
            let group = gpu.device.create_bind_group(&gpu::BindGroupDescriptor {
                label: Some(name),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let target = gpu
                .texture(inputs.width, inputs.height, format, None)
                .create_view(&Default::default());
            draws.push(Draw {
                pipeline,
                group,
                target,
            });
        }
        Self(draws)
    }

    fn encode(&self, enc: &mut gpu::CommandEncoder, query: Option<&gpu::QuerySet>) {
        for (i, draw) in self.0.iter().enumerate() {
            let timestamps = query
                .filter(|_| i == 0 || i + 1 == self.0.len())
                .map(|set| gpu::RenderPassTimestampWrites {
                    query_set: set,
                    beginning_of_pass_write_index: (i == 0).then_some(0),
                    end_of_pass_write_index: (i + 1 == self.0.len()).then_some(1),
                });
            let mut pass = enc.begin_render_pass(&gpu::RenderPassDescriptor {
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &draw.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load: gpu::LoadOp::Clear(gpu::Color::BLACK),
                        store: gpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timestamps,
                ..Default::default()
            });
            pass.set_pipeline(&draw.pipeline);
            pass.set_bind_group(0, &draw.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    fn pixels(&self, gpu: &Gpu) -> Result<Vec<u8>> {
        let out = self
            .0
            .last()
            .ok_or("empty render pass sequence")?
            .target
            .texture();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, None);
        gpu.read_texture(encoder, out)
    }
}

fn compare(a: &[u8], b: &[u8], name: &str, format: Format) {
    assert_eq!(a.len(), b.len());
    let mut count = 0usize;
    let mut max = 0u16;
    let mut record = |delta: u16| {
        count += usize::from(delta != 0);
        max = max.max(delta);
    };
    if format == Format::Rgba16Float {
        for (&lhs, &rhs) in a.as_chunks::<2>().0.iter().zip(b.as_chunks::<2>().0) {
            record(u16::from_le_bytes(lhs).abs_diff(u16::from_le_bytes(rhs)));
        }
    } else {
        for (&lhs, &rhs) in a.iter().zip(b) {
            record(u16::from(lhs.abs_diff(rhs)));
        }
    }
    println!("pixels {name} {format:?} changed_channels={count} max_delta={max}");
    assert!(max <= 1, "{name}: {max}");
}

#[test]
#[cfg_attr(not(xrg_live), ignore = "requires --define=xrg_live=true")]
fn hardware_parity() -> Result<()> {
    let gpu = Gpu::new(false)?;
    for mode in 0..8 {
        // Cover each output encoding with and without alpha, all tone curves,
        // both sampling scales and each bloom blend mode.
        for case in 0..6 {
            let inputs = Inputs::new(&gpu, 128, 81, case);
            let reference = Run::new(&gpu, &inputs, Shader::manual(mode)).pixels(&gpu)?;
            let stride = if inputs.format == Format::Rgba16Float {
                8
            } else {
                4
            };
            assert!(
                reference
                    .chunks_exact(stride)
                    .any(|v| v != &reference[..stride])
            );
            for pipeline in [Pipeline::Fuse, Pipeline::Separate] {
                let p = tone_map(mode, pipeline, false)?;
                let actual = Run::new(&gpu, &inputs, Shader::generated(mode, &p)).pixels(&gpu)?;
                compare(
                    &reference,
                    &actual,
                    &format!("{mode}-{case}-{pipeline:?}"),
                    inputs.format,
                );
            }
            if mode == 7 {
                let actual = Run::new(&gpu, &inputs, Shader::separate()).pixels(&gpu)?;
                compare(&reference, &actual, "handwritten separate", inputs.format);
            }
        }
    }
    Ok(())
}

#[cfg(xrg_live)]
#[test]
fn shifted_texels_preserve_an_intermediate() -> Result<()> {
    use xrg_plans::graph::pixels::compile;
    let gpu = Gpu::new(false)?;
    let inputs = Inputs::new(&gpu, 128, 81, 2);
    let source = compile(library(), Pipeline::Fuse, false, |b| b.present(b.scene()?))?;
    let shifted = compile(library(), Pipeline::Fuse, false, |b| {
        let image = b.materialize(b.scene()?, false)?;
        let neighbor = b.offset(image, 1, (-1i32) as u32)?;
        b.present(b.materialize(neighbor, false)?)
    })?;
    assert_eq!(shifted.bindings, [67, 1 << 9]);
    let read = |p| Run::new(&gpu, &inputs, Shader::generated(0, p)).pixels(&gpu);
    let original = read(&source)?;
    let actual = read(&shifted)?;
    let w = inputs.width as usize;
    for (i, texel) in actual.as_chunks::<8>().0.iter().enumerate() {
        let x = (i % w + 1).min(w - 1);
        let y = (i / w).saturating_sub(1);
        assert_eq!(texel, &original.as_chunks::<8>().0[y * w + x]);
    }
    Ok(())
}

#[test]
#[ignore = "requires GPU timestamps and large offscreen render targets"]
fn benchmark_pixels() -> Result<()> {
    let gpu = Gpu::new(true)?;
    let mut times = Vec::new();
    let mut passes = Vec::new();
    for i in 0..101 {
        let start = Instant::now();
        let p = tone_map(7, Pipeline::Fuse, false)?;
        let ns = start.elapsed().as_nanos();
        if i == 0 {
            println!("first_compile_ns={ns}");
        } else {
            times.push(ns);
            passes.push(p.optimize_ns);
        }
    }
    times.sort_unstable();
    passes.sort_unstable();
    println!(
        "compile_median_ns={} optimize_median_ns={}",
        times[50], passes[50]
    );
    let p = tone_map(7, Pipeline::Fuse, true)?;
    if let Some(dir) = std::env::var_os("XRACK_PIXEL_DUMP") {
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join("before.mlir"), &p.before)?;
        std::fs::write(dir.join("after.mlir"), &p.after)?;
        std::fs::write(dir.join("fused-naga.txt"), format!("{:#?}", p.module))?;
        std::fs::write(
            dir.join("separate-naga.txt"),
            format!("{:#?}", tone_map(7, Pipeline::Separate, false)?.module),
        )?;
    }
    for (w, h) in [(1920, 1080), (3840, 2160)] {
        let inputs = Inputs::new(&gpu, w, h, 9);
        let runs = [
            ("separate", Run::new(&gpu, &inputs, Shader::separate())),
            ("hand", Run::new(&gpu, &inputs, Shader::manual(7))),
            ("mlir", Run::new(&gpu, &inputs, Shader::generated(7, &p))),
        ];
        let expected = runs[1].1.pixels(&gpu)?;
        for i in [0, 2] {
            compare(
                &expected,
                &runs[i].1.pixels(&gpu)?,
                runs[i].0,
                inputs.format,
            );
        }
        measure_three(
            &gpu,
            |i, encoder, query| runs[i].1.encode(encoder, Some(query)),
            |i, round, encode_ns, gpu_ns| {
                let (name, run) = &runs[i];
                println!(
                    "sample,{w},{h},{round},{name},{},{encode_ns},{gpu_ns}",
                    run.0.len()
                );
            },
        )?;
    }
    Ok(())
}

fn measure_three(
    gpu: &Gpu,
    encode: impl FnMut(usize, &mut gpu::CommandEncoder, &gpu::QuerySet),
    record: impl FnMut(usize, usize, u128, u64),
) -> Result<()> {
    // Six warmup rounds. Balance the order across all permutations.
    let orders = [
        [0, 1, 2],
        [2, 1, 0],
        [1, 2, 0],
        [0, 2, 1],
        [2, 0, 1],
        [1, 0, 2],
    ];
    measure_ordered(gpu, &orders, 6, encode, record)
}

fn measure_ordered<const N: usize>(
    gpu: &Gpu,
    orders: &[[usize; N]],
    repetitions: usize,
    mut encode: impl FnMut(usize, &mut gpu::CommandEncoder, &gpu::QuerySet),
    mut record: impl FnMut(usize, usize, u128, u64),
) -> Result<()> {
    let query = gpu.device.create_query_set(&gpu::QuerySetDescriptor {
        label: None,
        ty: gpu::QueryType::Timestamp,
        count: 2,
    });
    let resolve = gpu.buffer(
        16,
        gpu::BufferUsages::QUERY_RESOLVE | gpu::BufferUsages::COPY_SRC,
    );
    let read = gpu.buffer(
        16,
        gpu::BufferUsages::COPY_DST | gpu::BufferUsages::MAP_READ,
    );
    let period = f64::from(gpu.queue.get_timestamp_period());
    for round in 0..(repetitions + 1) * orders.len() {
        for i in orders[round % orders.len()] {
            let start = Instant::now();
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encode(i, &mut encoder, &query);
            let encode_ns = start.elapsed().as_nanos();
            encoder.resolve_query_set(&query, 0..2, &resolve, 0);
            encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, 16);
            gpu.queue.submit([encoder.finish()]);
            let bytes = gpu.read(&read)?;
            let t = bytes.as_chunks::<8>().0;
            let ticks = u64::from_le_bytes(t[1])
                .checked_sub(u64::from_le_bytes(t[0]))
                .ok_or("invalid GPU timestamp")?;
            let gpu_ns = (ticks as f64 * period).round() as u64;
            assert!(gpu_ns > 0);
            if round >= orders.len() {
                record(i, round - orders.len(), encode_ns, gpu_ns);
            }
        }
    }
    Ok(())
}

#[cfg(xrg_live)]
#[test]
fn authored_grade_round_trip() -> Result<()> {
    use xrg_plans::graph::{naga_ir, pixels};
    const GRADE: &str = include_str!("../../mlir/examples/grade.wgsl");
    let gpu = Gpu::new(false)?;
    let (mixed, functions) = naga_ir::grade_library(ORIGINAL, GRADE, &["warm_curve"], true)?;
    let (manual, _) = naga_ir::grade_library(ORIGINAL, GRADE, &[], false)?;
    let f = functions.ok_or("missing imported function")?;
    assert_eq!(f.before().matches("xrs.fmul").count(), 3);
    assert_eq!(f.after().matches("arith.mulf").count(), 2);
    let reference = [
        ORIGINAL,
        GRADE,
        r#"
        @fragment fn check_grade(@builtin(position) p:vec4f)->@location(0) vec4f {
            let c=lut_color(display_with_bloom(scene_sample(p.xy),bloom_glow(p),flare_glow(p)));
            return encode_composite(xrs_grade(c),p.xy);
        }
    "#,
    ]
    .join("\n");
    for mode in 0..8 {
        let compiled = pixels::tone_map(&mixed, mode, Pipeline::Fuse, true)?;
        compiled.validate_display(mode)?;
        assert!(compiled.after.contains("xrs.grade"));
        assert!(!compiled.after.contains("xrs.materialize"));
        if mode != 7 {
            continue;
        }
        let raw = pixels::tone_map(&manual, mode, Pipeline::Fuse, false)?;
        #[cfg(xrs_wgsl)]
        let exported = naga_ir::write_wgsl(&compiled.module)?;
        for case in 0..6 {
            let inputs = Inputs::new(&gpu, 97, 53, case);
            let mut shader = Shader::manual(mode);
            shader.source = gpu::ShaderSource::Wgsl(reference.clone().into());
            shader.entries[0].0 = "check_grade".into();
            let target = Run::new(&gpu, &inputs, shader).pixels(&gpu)?;
            let stock = Run::new(&gpu, &inputs, Shader::manual(mode)).pixels(&gpu)?;
            assert_ne!(
                target, stock,
                "the custom grade must have an observable effect"
            );
            for (name, p) in [("authored", &raw), ("imported", &compiled)] {
                let actual = Run::new(&gpu, &inputs, Shader::generated(mode, p)).pixels(&gpu)?;
                compare(&target, &actual, name, inputs.format);
            }
            #[cfg(xrs_wgsl)]
            {
                let mut shader = Shader::generated(mode, &compiled);
                shader.source = gpu::ShaderSource::Wgsl(exported.source.clone().into());
                shader.entries[0].0 = exported
                    .entries
                    .iter()
                    .find(|(name, _)| name == "xrs_pixel_0")
                    .ok_or("no exported display entry")?
                    .1
                    .clone();
                let actual = Run::new(&gpu, &inputs, shader).pixels(&gpu)?;
                compare(&target, &actual, "exported", inputs.format);
            }
        }
    }
    Ok(())
}

#[cfg(xrg_live)]
#[test]
fn authored_grade_rejects_incompatible_inputs() {
    use xrg_plans::graph::naga_ir;
    for source in [
        "fn xrs_grade(v:f32)->f32{return v;}",
        "enable f16; fn xrs_grade(v:vec4f)->vec4f{return vec4f(vec4h(v));}",
        "fn xrs_grade(v:vec4f)->vec4f{return dpdx(v);}",
        "fn xrs_grade(v:vec4f)->vec4f{if v.x<0.{discard;}return v;}",
        "fn xrs_grade(v:vec4f)->vec4f{return scene_sample(v.xy);}",
        "var<private> hidden:f32; fn xrs_grade(v:vec4f)->vec4f{return v*hidden;}",
        "override boost:f32=1.; fn xrs_grade(v:vec4f)->vec4f{return v*boost;}",
        "@compute @workgroup_size(1) fn run(){} fn xrs_grade(v:vec4f)->vec4f{return v;}",
    ] {
        assert!(
            naga_ir::grade_library(ORIGINAL, source, &[], false).is_err(),
            "{source}"
        );
    }
}

#[cfg(xrg_live)]
#[test]
fn material_fp32_matches_scene_library() -> Result<()> {
    let gpu = Gpu::new(false)?;
    let reference = include_str!("src/scene3d/scene_common.wgsl");
    let reference = &reference[reference
        .find("fn fresnel_edge(")
        .ok_or("missing PBR library")?..];
    let source = [
        reference,
        r#"
@group(0) @binding(0) var<storage,read_write> pairs:array<vec2f>;
@compute @workgroup_size(64)
fn verify_pbr(@builtin(global_invocation_id) gid:vec3u) {
    let i=gid.x;
    let nl=f32(i&15u)/15.;
    let nv=f32((i>>4u)&15u)/15.;
    let nh=f32((i>>8u)&15u)/15.;
    let r=max(f32((i>>12u)&15u)/15.,0.05);
    let a2=r*r*r*r;
    let smith=sqrt(nv*nv*(1.-a2)+a2);
    pairs[i]=vec2f(fresnel_edge(nl),ggx_scale(nl,nv,nh,a2,smith));
}
"#,
    ]
    .join("\n");
    let typed = xrg_plans::graph::naga_ir::material(true)?;
    let original = gpu::naga::front::wgsl::parse_str(&source)?;
    let imported =
        xrg_plans::graph::naga_ir::compile_wgsl(&original, &["fresnel_edge", "ggx_scale"], true)?
            .link(original.clone())?;
    let ir = typed.link(original)?;
    if let Some(dir) = std::env::var_os("XRACK_MATERIAL_DUMP") {
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join("before.mlir"), typed.before())?;
        std::fs::write(dir.join("lowered.mlir"), typed.after())?;
        std::fs::write(dir.join("naga.txt"), format!("{:#?}", ir.functions))?;
    }
    let run = |source: gpu::ShaderSource| -> Result<Vec<u8>> {
        let module = gpu
            .device
            .create_shader_module(gpu::ShaderModuleDescriptor {
                label: Some("PBR reference comparison"),
                source,
            });
        let pipeline = gpu
            .device
            .create_compute_pipeline(&gpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("verify_pbr"),
                compilation_options: Default::default(),
                cache: None,
            });
        let len = 65536 * 8;
        let values = gpu.buffer(
            len,
            gpu::BufferUsages::STORAGE | gpu::BufferUsages::COPY_SRC,
        );
        let read = gpu.buffer(
            len,
            gpu::BufferUsages::MAP_READ | gpu::BufferUsages::COPY_DST,
        );
        let group = gpu.device.create_bind_group(&gpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[gpu::BindGroupEntry {
                binding: 0,
                resource: values.as_entire_binding(),
            }],
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1024, 1, 1);
        }
        enc.copy_buffer_to_buffer(&values, 0, &read, 0, len);
        gpu.queue.submit([enc.finish()]);
        gpu.read(&read)
    };
    let direct = run(gpu::ShaderSource::Wgsl(source.into()))?;
    let generated = run(gpu::ShaderSource::Naga(std::borrow::Cow::Owned(ir)))?;
    let from_wgsl = run(gpu::ShaderSource::Naga(std::borrow::Cow::Owned(imported)))?;
    assert!(
        direct == from_wgsl,
        "WGSL import changed the FP32 reference"
    );
    let mut max_delta = [0u32; 2];
    assert_eq!(direct.len(), generated.len());
    assert_eq!(generated.len(), 65536 * 8);
    for (i, (&lhs, &rhs)) in direct
        .as_chunks::<4>()
        .0
        .iter()
        .zip(generated.as_chunks::<4>().0)
        .enumerate()
    {
        let a = f32::from_ne_bytes(lhs);
        let b = f32::from_ne_bytes(rhs);
        assert!(a.is_finite() && b.is_finite());
        max_delta[i % 2] = max_delta[i % 2].max(a.to_bits().abs_diff(b.to_bits()));
    }
    println!(
        "PBR samples=65536 max_ulp={max_delta:?} optimize_ns={}",
        typed.optimize_ns()
    );
    assert_eq!(max_delta, [0, 0]);
    Ok(())
}

#[cfg(all(test, xrg_live))]
mod pixel_ir_tests {
    use super::*;
    use Pipeline::*;
    use xrg_plans::graph::pixels::compile;

    #[test]
    fn variants_remove_only_dead_features_and_private_textures() {
        for mode in 0usize..8 {
            let separate = tone_map(mode, Separate, true).unwrap();
            let fused = tone_map(mode, Fuse, true).unwrap();
            assert_eq!(separate.before, fused.before);
            assert_eq!(separate.bindings.len(), 3 + mode.count_ones() as usize);
            assert_eq!(fused.bindings.len(), 1);
            assert!(!fused.after.contains("xrs.materialize"));
            assert!(!fused.after.contains("xrs.choose"));
            for (bit, name) in [(1, "xrs.bloom"), (2, "xrs.lut"), (4, "xrs.flare")] {
                assert_eq!(fused.after.contains(name), mode & bit != 0);
            }
        }
        assert!(tone_map(8, Fuse, false).is_err());
    }

    #[test]
    fn arbitrary_color_dag_keeps_shared_input_but_fuses_tail() {
        let p = compile(library(), Fuse, true, |b| {
            let image = b.materialize(b.scene()?, false)?;
            let rgb = b.rgb(image)?;
            let alpha = b.alpha(image)?;
            let mixed = b.add(b.mul(rgb, rgb)?, b.scale(alpha, rgb)?)?;
            let output = b.materialize(b.pack(mixed, alpha)?, false)?;
            b.present(b.lut(output)?)
        })
        .unwrap();
        assert_eq!(p.bindings, [0b1000011, (1 << 9) | 0b110010]);
        assert_eq!(
            p.module
                .entry_points
                .iter()
                .flat_map(|ep| ep.function.expressions.iter())
                .filter(|(_, e)| matches!(e, gpu::naga::Expression::ImageLoad { .. }))
                .count(),
            1
        );
        assert_eq!(p.after.matches("xrs.scene").count(), 1);
        assert!(p.after.contains("xrs.add"));
    }

    #[test]
    fn cse_reuses_sampling_and_arithmetic_after_fusion() {
        let p = compile(library(), Fuse, true, |b| {
            let left = b.materialize(b.scene()?, false)?;
            let right = b.materialize(b.scene()?, false)?;
            let sum = b.add(b.rgb(left)?, b.rgb(right)?)?;
            b.present(b.pack(sum, b.alpha(b.black()?)?)?)
        })
        .unwrap();
        assert_eq!(p.before.matches("xrs.scene").count(), 2);
        assert_eq!(p.after.matches("xrs.scene").count(), 1);
        assert_eq!(p.after.matches("xrs.rgb").count(), 1);
        assert_eq!(p.after.matches("xrs.scene").count(), 1);
        assert_eq!(p.bindings, [67]);
    }

    #[test]
    fn sampling_and_explicit_boundaries_survive() {
        for (required, dx, stages) in [(true, 0, 2), (false, 0, 1), (false, -1, 2)] {
            let p = compile(library(), Fuse, false, |b| {
                let image = b.materialize(b.scene()?, required)?;
                b.present(b.offset(image, dx as u32, 0)?)
            })
            .unwrap();
            assert_eq!(p.bindings.len(), stages);
            assert_eq!(
                p.module
                    .entry_points
                    .iter()
                    .flat_map(|ep| ep.function.expressions.iter())
                    .any(|(_, e)| matches!(
                        e,
                        gpu::naga::Expression::Math {
                            fun: gpu::naga::MathFunction::Clamp,
                            ..
                        }
                    )),
                dx != 0
            );
        }
    }

    #[test]
    fn renderer_rejects_wrong_bindings_or_draw_count() {
        let p = tone_map(7, Fuse, false).unwrap();
        assert!(p.validate_display(3).is_err());
        assert!(p.validate_display(7).is_ok());
        assert!(
            tone_map(7, Separate, false)
                .unwrap()
                .validate_display(7)
                .is_err()
        );
        assert!(
            xrg_plans::graph::pixels::tone_map(&gpu::naga::Module::default(), 7, Fuse, false)
                .is_err()
        );
        assert_eq!(p.module.entry_points.len(), 2);
    }

    #[test]
    fn reject_invalid_or_mixed_programs() {
        assert!(
            compile(library(), Fuse, false, |b| b.present(b.offset(
                b.scene()?,
                1,
                0
            )?))
            .is_err()
        );
        assert!(
            compile(library(), Fuse, false, |b| b
                .present(b.load_history(b.cell()?)?))
            .is_err()
        );
        assert!(
            compile(library(), Fuse, false, |b| {
                b.present(b.black()?)?;
                b.present(b.black()?)
            })
            .is_err()
        );
        assert!(compile(library(), Fuse, false, |_| Ok(())).is_err());
        assert!(
            compile(library(), Fuse, false, |b| {
                let mut c = b.scene()?;
                for _ in 0..24 {
                    c = b.materialize(c, true)?;
                }
                b.present(c)
            })
            .is_err()
        );
    }
}

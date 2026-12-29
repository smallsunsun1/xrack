use super::*;
use crate::{
    PaintContext,
    frame::{viewport_commands::ViewportCommands, viewport_gpu_timing::ViewportGpuTimer},
};
use std::time::{Duration, Instant};
use xrack_runtime::{
    VecModel, Vector3D,
    scene_effect::{BufferInputDefinition, Pass, model_passes},
};
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const FILTER: &str = r#"
fn scene_effect(uv: vec2f) -> vec4f {
    let c=scene_color(uv);
    let d=scene_effect_parameters().xy / scene_input_size();
    let v=0.5*c+0.25*(scene_color(uv-d)+scene_color(uv+d));
    return vec4f(v.rgb*scene_effect_parameters().z,c.a);
}"#;
const JOIN: &str = r#"
fn scene_effect(uv:vec2f)->vec4f {
    let a=scene_color(uv);
    let b=scene_buffer_color(0u,uv);
    return vec4f(a.r,b.g,0.65*a.b+0.35*b.b,a.a);
}"#;

fn pass(name: &str, source: &str, input: &str, buffer: &str, scale: f64, values: [f64; 3]) -> Pass {
    let [x, y, z] = values;
    let buffers = if buffer.is_empty() {
        vec![]
    } else {
        vec![
            BufferInputDefinition {
                name: buffer.to_owned(),
                previous_frame: false,
                texture: "",
                data: None,
                item: "",
                capture: "",
                attachment: Default::default(),
                color_space: "",
                enabled: true,
                sampling: BufferSampling::DEFAULT,
            }
            .prepare(|_| None),
        ]
    };
    Pass::new(source.to_owned(), 1., false, scale, Vector3D::new(x, y, z))
        .unwrap_or_else(|| panic!("invalid effect fixture {name} at scale {scale}"))
        .with_buffers(name.into(), input.into(), buffers)
}

fn chain(passes: Vec<Pass>) -> Arc<Chain> {
    model_passes(VecModel::from(passes), Some)
}

// Two independent branches sample the original scene. The join reads both,
// one as "previous" and one via a named binding. Changing either gain breaks
// equivalence and must also invalidate the downstream common subexpression.
fn fork(a: f64, c: f64, manual: bool) -> Arc<Chain> {
    let mut steps = vec![
        pass("a", FILTER, "original", "", 1., [1., 0., a]),
        pass("b", FILTER, "", "", 0.5, [0., 2., 0.87]),
    ];
    if !manual {
        steps.extend([
            pass("unused", FILTER, "a", "", 1., [5., 6., 0.2]),
            pass("c", FILTER, "original", "", 1., [1., 0., c]),
            pass("d", FILTER, "", "", 0.5, [0., 2., 0.87]),
        ]);
    }
    steps.extend([
        pass("joined", JOIN, "", "b", 1., [0.; 3]),
        pass("tail", FILTER, "", "", 1., [1., 1., 0.92]),
        pass("final", FILTER, "", "", 1., [2., 0., 0.95]),
    ]);
    chain(steps)
}

fn schedule(chain: &Chain) -> Arc<ImagePlan> {
    let region = Region::describe(
        &EffectList::from_chain(chain),
        [512, 256],
        OutputFormats::default(),
    )
    .unwrap_or_else(|| panic!("effect fixture did not produce a schedulable region"));
    compile(&region.passes, Backend::Mlir, false)
        .unwrap_or_else(|error| panic!("effect schedule failed: {error}"))
}

#[test]
fn effect_identity_and_nonlocal_barriers() {
    let template = fork(0.9, 0.9, false);
    let p = schedule(&template);
    assert_eq!((p.tasks, p.slots), (5, 3));
    assert!(p.bindings[2].is_none());
    assert_eq!(p.bindings[0], p.bindings[3]);
    assert_eq!(p.bindings[1], p.bindings[4]);
    assert_eq!(p.bindings[1].unwrap().last_read, 2);
    assert_eq!(schedule(&fork(0.9, 0.8, false)).tasks, 7);
    for variant in 0..4 {
        let mut steps = template.passes().to_vec();
        let x = &mut steps[3];
        match variant {
            0 => x.strength = 0.7,
            1 => x.scale = 0.5,
            2 => x.format = OutputFormat::Rgba8,
            _ => x.source = Arc::from(FILTER.to_owned() + "\n"),
        }
        assert_eq!(schedule(&chain(steps)).tasks, 7);
    }
    for variant in 0..3 {
        let mut steps = template.passes().to_vec();
        let mut p = steps.remove(0);
        match variant {
            0 => p = p.with_history(true),
            1 => p.depth = true,
            _ => {
                p.source = Arc::from(format!(
                    "{}{FILTER}",
                    xrack_runtime::scene_effect::EFFECT_CLOCK_HEADER
                ))
            }
        }
        steps.insert(0, p);
        assert!(
            Region::describe(
                &EffectList::from_chain(&chain(steps)),
                [32, 32],
                OutputFormats::default()
            )
            .is_none()
        );
    }
}

struct Rig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    timer: ViewportGpuTimer,
    commands: ViewportCommands,
    serial: u64,
    span_ns: Option<u64>,
}
impl Rig {
    fn new(timed: bool) -> TestResult<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_features: if timed {
                    wgpu::Features::TIMESTAMP_QUERY
                } else {
                    wgpu::Features::empty()
                },
                ..Default::default()
            }))?;
        println!(
            "device={} backend={:?}",
            device.adapter_info().name,
            device.adapter_info().backend
        );
        Ok(Self {
            device,
            queue,
            timer: Default::default(),
            commands: ViewportCommands::new(false),
            serial: 0,
            span_ns: None,
        })
    }
    fn source(&self, size: [u32; 2]) -> wgpu::TextureView {
        let view = attachment_view(
            &self.device,
            size,
            wgpu::TextureFormat::Rgba8Unorm,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            "test scene",
        );
        let data: Vec<_> = (0..size[0] * size[1])
            .flat_map(|n| {
                let k = n.wrapping_mul(2654435761);
                [
                    (k & 127) as u8,
                    ((k >> 9) & 127) as u8,
                    ((k >> 18) & 127) as u8,
                    128 + (n % 128) as u8,
                ]
            })
            .collect();
        self.queue.write_texture(
            view.texture().as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: Some(size[1]),
            },
            view.texture().size(),
        );
        view
    }
    fn draw(
        &mut self,
        fx: &mut Effects,
        steps: &Chain,
        src: &wgpu::TextureView,
        timed: bool,
    ) -> TestResult<(Attachment, EffectStats, u128, u64)> {
        self.draw_to(fx, steps, src, timed, None)
    }
    fn draw_to(
        &mut self,
        fx: &mut Effects,
        steps: &Chain,
        src: &wgpu::TextureView,
        timed: bool,
        target: Option<&Attachment>,
    ) -> TestResult<(Attachment, EffectStats, u128, u64)> {
        self.draw_list(fx, EffectList::from_chain(steps), src, timed, target)
    }
    fn draw_list(
        &mut self,
        fx: &mut Effects,
        steps: EffectList<'_>,
        src: &wgpu::TextureView,
        timed: bool,
        target: Option<&Attachment>,
    ) -> TestResult<(Attachment, EffectStats, u128, u64)> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let size = [src.texture().width(), src.texture().height()];
        self.serial += 1;
        let guard = timed.then(|| {
            self.timer.start_frame(Some(self.serial));
            self.timer
                .enter(&self.device, &[0], None, &[], &self.commands)
        });
        let mut ctx = GpuPaintContext {
            paint: PaintContext {
                bounds: Default::default(),
                scale: 1.,
                data: "",
                revision: 0,
            },
            device: &self.device,
            encoder: &mut encoder,
            target: target.map_or(src, |t| &t.view),
            size,
            format: target.map_or(src, |t| &t.view).texture().format(),
        };
        let items = BTreeMap::new();
        let leases = DisplayLeases::default();
        let start = Instant::now();
        let (attachment, stats) = fx.render(
            &mut ctx,
            src,
            (None, None, None),
            &steps,
            None,
            (&self.queue, &items, None),
            (&leases, target),
        );
        let cpu = start.elapsed().as_nanos();
        let interval = timed
            .then(crate::viewport_gpu_timing::profile::recording_interval)
            .flatten();
        drop(guard);
        let mut enc = Some(encoder);
        if timed {
            self.timer.finish(&self.device, &mut enc);
        }
        self.queue
            .submit([enc.ok_or("missing effect encoder")?.finish()]);
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let ns = if timed {
            let sample = self
                .timer
                .poll(&self.device, &self.queue)
                .0
                .ok_or("missing viewport timings")?;
            assert_eq!(sample.frame, self.serial);
            assert!(!sample.truncated);
            let view = &sample.views[0];
            assert_eq!(
                view.passes.iter().map(|s| u64::from(s.count)).sum::<u64>(),
                stats.passes
            );
            view.gpu_nanos
        } else {
            0
        };
        self.span_ns = interval.and_then(|rx| rx.try_recv().ok().flatten());
        Ok((attachment.ok_or("missing effect output")?, stats, cpu, ns))
    }
    // A separate textureLoad pass avoids requiring COPY_SRC on the real
    // renderer attachments. Compare all four float components before display.
    fn pixels(&self, a: &Attachment) -> TestResult<Vec<u8>> {
        let d = &self.device;
        let shader = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                r#"
            @group(0) @binding(0) var src:texture_2d<f32>;
            @group(0) @binding(1) var<storage,read_write> dst:array<vec4f>;
            @compute @workgroup_size(8,8) fn copy(@builtin(global_invocation_id) id:vec3u){
                let size=textureDimensions(src);
                if all(id.xy<size){dst[id.x+id.y*size.x]=textureLoad(src,vec2i(id.xy),0);}
            }
        "#
                .into(),
            ),
        });
        let pipeline = d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("copy"),
            compilation_options: Default::default(),
            cache: None,
        });
        let [x, y] = a.size;
        let size = u64::from(x) * u64::from(y) * 16;
        let make = |usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let gpu = make(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let read = make(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&a.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: gpu.as_entire_binding(),
                },
            ],
        });
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(x.div_ceil(8), y.div_ceil(8), 1);
        }
        enc.copy_buffer_to_buffer(&gpu, 0, &read, 0, size);
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        d.poll(wgpu::PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = read.slice(..).get_mapped_range()?.to_vec();
        read.unmap();
        assert!(data.chunks_exact(16).any(|p| p != &data[..16]));
        Ok(data)
    }
}

fn effects(backend: Option<Backend>) -> Effects {
    let mut fx = Effects::default();
    fx.graph.backend = backend;
    fx.graph.fuse = false;
    fx.graph.policy = Policy::Point;
    fx.graph.background = false;
    fx
}

#[test]
fn changing_graphs_preserve_pixels_and_invalidate_only_structural_keys() -> TestResult {
    let mut rig = Rig::new(false)?;
    let mut reference = effects(None);
    let mut compiled = effects(Some(Backend::Mlir));
    for (size, a, c, passes, keys) in [
        ([137, 77], 0.9, 0.9, 5, 1),
        ([137, 77], 0.7, 0.7, 5, 1),
        ([137, 77], 0.9, 0.6, 7, 2),
        ([91, 51], 0.9, 0.9, 5, 2),
        ([1, 17], 0.8, 0.8, 5, 2),
    ] {
        let src = rig.source(size);
        let scene = fork(a, c, false);
        let (unoptimized, before, ..) = rig.draw(&mut reference, &scene, &src, false)?;
        let (optimized, after, ..) = rig.draw(&mut compiled, &scene, &src, false)?;
        assert_eq!(before.passes, 8);
        assert_eq!(after.passes, passes);
        assert_eq!(compiled.graph.entries.len(), keys);
        assert!(rig.pixels(&unoptimized)? == rig.pixels(&optimized)?);
        println!(
            "match size={size:?} gain={a}/{c} draws={}/{} allocations={}/{} bytes={}/{}",
            before.passes,
            after.passes,
            before.allocations,
            after.allocations,
            before.allocated_bytes,
            after.allocated_bytes
        );
        let (_, warm, ..) = rig.draw(&mut compiled, &scene, &src, false)?;
        assert_eq!(warm.allocations, 0);
    }
    let src = rig.source([128, 65]);
    let mut invalid = fork(1., 1., false).passes().to_vec();
    invalid[4].source = "not valid WGSL".into();
    let broken = chain(invalid);
    let (a, before, ..) = rig.draw(&mut reference, &broken, &src, false)?;
    let (b, after, ..) = rig.draw(&mut compiled, &broken, &src, false)?;
    assert_eq!(before.passes, 7);
    assert_eq!(after.passes, 7);
    assert!(rig.pixels(&a)? == rig.pixels(&b)?);
    compiled.graph.entries.clear();
    compiled.graph.background = true;
    let start = Instant::now();
    loop {
        let (_, stats, ..) = rig.draw(&mut compiled, &fork(0.9, 0.9, false), &src, false)?;
        if stats.passes == 5 {
            break;
        }
        assert_eq!(stats.passes, 8);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    Ok(())
}

// A reduction tree. All leaf results are needed, but keeping all eight
// resident until the first join wastes three more slots than postorder.
fn tree(manual: bool) -> Arc<Chain> {
    let mut steps = Vec::new();
    let mut names = Vec::new();
    for n in 0..8 {
        let name = format!("leaf{n}");
        steps.push(pass(
            &name,
            FILTER,
            "original",
            "",
            1.,
            [n as f64 + 1., 1., 0.72 + n as f64 * 0.03],
        ));
        names.push(name);
    }
    while names.len() > 1 {
        names = names
            .chunks_exact(2)
            .enumerate()
            .map(|(i, pair)| {
                let name = format!("join{}_{}", names.len(), i);
                steps.push(pass(&name, JOIN, &pair[0], &pair[1], 1., [0.; 3]));
                name
            })
            .collect();
    }
    if manual {
        steps = [0, 1, 8, 2, 3, 9, 12, 4, 5, 10, 6, 7, 11, 13, 14]
            .into_iter()
            .map(|i| steps[i].clone())
            .collect();
    }
    chain(steps)
}

#[test]
fn schedule_uses_fewer_textures_with_all_draws_live() -> TestResult {
    let mut g = Rig::new(false)?;
    let src = g.source([169, 99]);
    let full = tree(false);
    let manual = tree(true);
    let plan = schedule(&full);
    assert_eq!(
        plan.order.iter().map(|i| i.index()).collect::<Vec<_>>(),
        [0, 1, 8, 2, 3, 9, 12, 4, 5, 10, 6, 7, 11, 13, 14]
    );
    assert_eq!(plan.slots, 5);
    let mut baseline = effects(None);
    let mut compiled = effects(Some(Backend::Mlir));
    let (a, old, ..) = g.draw(&mut baseline, &full, &src, false)?;
    let (b, new, ..) = g.draw(&mut compiled, &full, &src, false)?;
    let (c, hand, ..) = g.draw(&mut effects(None), &manual, &src, false)?;
    assert_eq!([old.passes, new.passes, hand.passes], [15; 3]);
    assert_eq!((old.allocations, new.allocations), (9, 5));
    let original = g.pixels(&a)?;
    assert!(original == g.pixels(&b)?);
    assert!(original == g.pixels(&c)?);
    let (_, cached, ..) = g.draw(&mut compiled, &full, &src, false)?;
    assert_eq!(cached.allocations, 0);
    Ok(())
}

#[test]
#[ignore = "paired effect DAG measurements on a timestamp-capable GPU"]
fn benchmark_effect_graph() -> TestResult {
    let mut g = Rig::new(true)?;
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        % 4;
    let orders = [[0, 1, 3, 2], [1, 2, 0, 3], [2, 3, 1, 0], [3, 0, 2, 1]];
    for (case, full, manual) in [
        ("fork", fork(0.9, 0.9, false), fork(0.9, 0.9, true)),
        ("tree", tree(false), tree(true)),
        ("linear", fork(0.9, 0.9, true), fork(0.9, 0.9, true)),
    ] {
        let region = Region::describe(
            &EffectList::from_chain(&full),
            [960, 540],
            OutputFormats::default(),
        )
        .unwrap();
        for backend in [Backend::Rust, Backend::Mlir] {
            let mut samples = Vec::new();
            for _ in 0..51 {
                let start = Instant::now();
                let _ = compile(&region.passes, backend, false)?;
                samples.push(start.elapsed().as_nanos());
            }
            samples.sort_unstable();
            println!("planning,{case},{backend:?},{}", samples[25]);
        }
        for size in [[960, 540], [1920, 1080]] {
            let src = g.source(size);
            let mut paths = [
                effects(None),
                effects(Some(Backend::Rust)),
                effects(Some(Backend::Mlir)),
                effects(None),
            ];
            let graphs = [&full, &full, &full, &manual];
            let mut expected = None;
            for i in 0..4 {
                let (attachment, stats, cpu, _) = g.draw(&mut paths[i], graphs[i], &src, false)?;
                println!(
                    "cold,{case},{},{i},{},{},{},{cpu}",
                    size[0], stats.passes, stats.allocations, stats.allocated_bytes
                );
                let actual = g.pixels(&attachment)?;
                if let Some(pixels) = &expected {
                    assert!(pixels == &actual, "{case}/{i}");
                } else {
                    expected = Some(actual);
                }
            }
            for round in 0..32 {
                for i in orders[(round + rotation) % 4] {
                    let (_, stats, cpu, gpu) = g.draw(&mut paths[i], graphs[i], &src, true)?;
                    assert_eq!(stats.allocations, 0);
                    if round >= 8 {
                        println!(
                            "effect,{case},{},{},{i},{},{cpu},{gpu}",
                            size[0],
                            round - 8,
                            stats.passes
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn graph_wraps_external_capture_and_protects_prior_input() -> TestResult {
    let mut rig = Rig::new(false)?;
    let size = [131, 73];
    let src = rig.source(size);
    let scene = fork(0.7, 0.7, false);
    let mut fx = effects(Some(Backend::Mlir));
    let (first, _, ..) = rig.draw(&mut fx, &scene, &src, false)?;
    let saved = rig.pixels(&first)?;
    let target = Attachment {
        size,
        view: attachment_view(
            &rig.device,
            size,
            HDR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "capture target",
        ),
    };
    let (external, stats, ..) = rig.draw_to(&mut fx, &scene, &src, false, Some(&target))?;
    assert_eq!(stats.passes, 5);
    assert_eq!(external.view, target.view);
    assert!(
        fx.outputs
            .iter()
            .all(|a| a.view.texture() != target.view.texture())
    );
    assert!(rig.pixels(&external)? == saved);
    let (retained, _, ..) = rig.draw(&mut fx, &scene, &src, false)?;
    let before = rig.pixels(&retained)?;
    let (second, _, ..) = rig.draw(&mut fx, &scene, &retained.view, false)?;
    assert_ne!(retained.view.texture(), second.view.texture());
    assert!(rig.pixels(&retained)? == before);
    let (expected, _, ..) = rig.draw(&mut effects(None), &scene, &retained.view, false)?;
    assert!(rig.pixels(&expected)? == rig.pixels(&second)?);
    Ok(())
}

mod fusion;

#[test]
#[ignore = "paired RDG kernel selection timings, requires XRACK_RDG_BENCH_PACKAGE"]
fn benchmark_rdg_kernels() -> TestResult {
    let package = std::fs::read_to_string(std::env::var("XRACK_RDG_BENCH_PACKAGE")?)?;
    let feature = crate::RenderFeature::from_compiled_effects(
        &package,
        &[[1.13, 0., 0.], [1., 0., 0.], [0., 1., 0.], [0.9, 1.1, 0.7]],
    )?;
    let mut rig = Rig::new(true)?;
    let rotation = std::env::var("XRACK_EFFECT_ROUND")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or_default();
    for size in [[1920, 1080], [3840, 2160]] {
        let src = rig.source(size);
        let mut paths = [Effects::default(), Effects::default()];
        paths[0].trials.enabled = false;
        paths[1].trials.enabled = true;
        let mut expected: Option<Vec<u8>> = None;
        for round in 0..64 {
            let order = if (round + rotation) % 2 == 0 {
                [0, 1]
            } else {
                [1, 0]
            };
            for i in order {
                let (out, stats, cpu, gpu) = rig.draw_list(
                    &mut paths[i],
                    EffectList::from_feature(&feature),
                    &src,
                    true,
                    None,
                )?;
                let span = rig.span_ns.ok_or("missing GPU interval")?;
                assert_eq!(stats.passes, 1);
                if round == 0 || round == 63 {
                    let rgba = rig.pixels(&out)?;
                    if let Some(reference) = &expected {
                        fusion::compare("rdg comparison", reference, &rgba);
                    } else {
                        expected = Some(rgba);
                    }
                }
                println!(
                    "rdg,{},{round},{i},{},{cpu},{gpu},{span},{},{}",
                    size[0], stats.route, stats.pipelines, stats.allocated_bytes
                );
            }
        }
    }
    Ok(())
}

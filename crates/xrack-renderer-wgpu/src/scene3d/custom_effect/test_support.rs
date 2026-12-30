use super::*;
use crate::{
    PaintContext,
    frame::{viewport_commands::ViewportCommands, viewport_gpu_timing::ViewportGpuTimer},
};
use std::{sync::Arc, time::Instant};
use xrack_runtime::{
    VecModel, Vector3D,
    scene_effect::{BufferInputDefinition, Pass, model_passes},
};
pub(super) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub(super) const FILTER: &str = r#"
fn scene_effect(uv: vec2f) -> vec4f {
    let c=scene_color(uv);
    let d=scene_effect_parameters().xy / scene_input_size();
    let v=0.5*c+0.25*(scene_color(uv-d)+scene_color(uv+d));
    return vec4f(v.rgb*scene_effect_parameters().z,c.a);
}"#;
pub(super) const JOIN: &str = r#"
fn scene_effect(uv:vec2f)->vec4f {
    let a=scene_color(uv);
    let b=scene_buffer_color(0u,uv);
    return vec4f(a.r,b.g,0.65*a.b+0.35*b.b,a.a);
}"#;

pub(super) fn pass(
    name: &str,
    source: &str,
    input: &str,
    buffer: &str,
    scale: f64,
    values: [f64; 3],
) -> Pass {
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

pub(super) fn chain(passes: Vec<Pass>) -> Arc<Chain> {
    model_passes(VecModel::from(passes), Some)
}

// Two independent branches sample the original scene. The join reads both,
// one as "previous" and one via a named binding. Changing either gain breaks
// equivalence and must also invalidate the downstream common subexpression.
pub(super) fn fork(a: f64, c: f64, manual: bool) -> Arc<Chain> {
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

pub(super) struct Rig {
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    timer: ViewportGpuTimer,
    commands: ViewportCommands,
    serial: u64,
    #[cfg(xrg_live)]
    pub(super) span_ns: Option<u64>,
}
impl Rig {
    pub(super) fn new(timed: bool) -> TestResult<Self> {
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
            #[cfg(xrg_live)]
            span_ns: None,
        })
    }
    pub(super) fn source(&self, size: [u32; 2]) -> wgpu::TextureView {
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
    pub(super) fn draw(
        &mut self,
        fx: &mut Effects,
        steps: &Chain,
        src: &wgpu::TextureView,
        timed: bool,
    ) -> TestResult<(Attachment, EffectStats, u128, u64)> {
        self.draw_to(fx, steps, src, timed, None)
    }
    pub(super) fn draw_to(
        &mut self,
        fx: &mut Effects,
        steps: &Chain,
        src: &wgpu::TextureView,
        timed: bool,
        target: Option<&Attachment>,
    ) -> TestResult<(Attachment, EffectStats, u128, u64)> {
        self.draw_list(fx, EffectList::from_chain(steps), src, timed, target)
    }
    pub(super) fn draw_list(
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
        #[cfg(xrg_live)]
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
        #[cfg(xrg_live)]
        {
            self.span_ns = interval.and_then(|rx| rx.try_recv().ok().flatten());
        }
        Ok((attachment.ok_or("missing effect output")?, stats, cpu, ns))
    }
    // A separate textureLoad pass avoids requiring COPY_SRC on the real
    // renderer attachments. Compare all four float components before display.
    pub(super) fn pixels(&self, a: &Attachment) -> TestResult<Vec<u8>> {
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

// A reduction tree. All leaf results are needed, but keeping all eight
// resident until the first join wastes three more slots than postorder.
pub(super) fn tree(manual: bool) -> Arc<Chain> {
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

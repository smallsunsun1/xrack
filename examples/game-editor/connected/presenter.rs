//! The UI holds one lease while a frame is visible. Each GPU submission
//! retains its own reference until the consumer has finished sampling it.
use std::{cell::RefCell, rc::Rc, sync::Arc};
use xrack_game_editor::ipc::frames::{Frames, Lease};
use xrack_renderer_wgpu::{GpuPaintContext, PaintRegistration};

struct Imported {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    groups: Vec<wgpu::BindGroup>,
}
impl Imported {
    fn new(
        frames: &Frames,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        let slots = frames.textures(device, false).map_err(|e| e.to_string())?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Studio linked viewport"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
                struct Vertex { @builtin(position) pos:vec4f, @location(0) uv:vec2f }
                @vertex fn vs(@builtin(vertex_index) i:u32)->Vertex {
                    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
                    return Vertex(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
                }
                @group(0) @binding(0) var source:texture_2d<f32>;
                @group(0) @binding(1) var linear_sampler:sampler;
                @fragment fn fs(vertex:Vertex)->@location(0) vec4f {
                    return textureSample(source,linear_sampler,vertex.uv);
                }
            "#
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Studio viewport compositor"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let layout = pipeline.get_bind_group_layout(0);
        let groups = slots
            .iter()
            .map(|tex| {
                let view = tex.create_view(&Default::default());
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Studio shared texture slot"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                    ],
                })
            })
            .collect();
        Ok(Self {
            device: device.clone(),
            format,
            pipeline,
            groups,
        })
    }
}

#[derive(Default)]
pub struct Presenter {
    source: Option<Arc<Frames>>,
    current: Option<Arc<Lease>>,
    textures: Option<Imported>,
    pub problem: Option<String>,
}
impl Presenter {
    pub fn register(shared: &Rc<RefCell<Self>>) -> Result<PaintRegistration, String> {
        Self::register_as(shared, "studio-ipc")
    }
    pub fn register_as(
        shared: &Rc<RefCell<Self>>,
        name: &'static str,
    ) -> Result<PaintRegistration, String> {
        let target = Rc::downgrade(shared);
        xrack_renderer_wgpu::register_gpu(name, move |ctx| {
            if let Some(channel) = target.upgrade() {
                let mut channel = channel.borrow_mut();
                if let Err(e) = channel.paint(ctx) {
                    channel.problem = Some(e);
                }
            }
            Ok(())
        })
    }
    pub fn show(&mut self, frames: &Arc<Frames>, lease: Arc<Lease>) {
        if self
            .source
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, frames))
        {
            self.source = Some(frames.clone());
            self.textures = None;
        }
        self.current = Some(lease);
    }
    pub fn poll(&self) {
        if let Some(imported) = &self.textures {
            let _ = imported.device.poll(wgpu::PollType::Poll);
        }
    }
    fn paint(&mut self, ctx: GpuPaintContext<'_>) -> Result<(), String> {
        let (Some(frames), Some(lease)) = (&self.source, &self.current) else {
            return Ok(());
        };
        if self
            .textures
            .as_ref()
            .is_none_or(|saved| saved.device != *ctx.device || saved.format != ctx.format)
        {
            self.textures = Some(Imported::new(frames, ctx.device, ctx.format)?);
        }
        let Some(imported) = self.textures.as_ref() else {
            return Err("No shared textures".into());
        };
        let group = imported
            .groups
            .get(lease.index)
            .ok_or("Unregistered texture slot")?;
        {
            let mut pass = ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Studio player viewport"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ctx.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&imported.pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        let gpu_read = lease.clone();
        ctx.encoder.on_submitted_work_done(move || drop(gpu_read));
        Ok(())
    }
}

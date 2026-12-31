//! Isolate the UI transfer function from the scene and offline HDR paths.
use super::w;
use crate::renderer::{self, GpuPaintContext, PaintRegistration};
use std::cell::RefCell;

struct Canvas {
    device: w::Device,
    size: [u32; 2],
    view: w::TextureView,
    pipeline: w::RenderPipeline,
    group: w::BindGroup,
}
impl Canvas {
    fn new(device: &w::Device, size: [u32; 2]) -> Self {
        let view = device
            .create_texture(&w::TextureDescriptor {
                label: Some("Linear effect composition"),
                size: w::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                format: w::TextureFormat::Rgba16Float,
                dimension: w::TextureDimension::D2,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
                mip_level_count: 1,
                sample_count: 1,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Linear to UI color"),
            source: w::ShaderSource::Wgsl(include_str!("display.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("Resolve effects to canvas"),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("resolve"),
                compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState {
                    format: w::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: w::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let group = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Linear effect colors"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: w::BindingResource::TextureView(&view),
            }],
        });
        Self {
            device: device.clone(),
            size,
            view,
            pipeline,
            group,
        }
    }
    fn resolve(&self, encoder: &mut w::CommandEncoder, target: &w::TextureView) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Effect display transfer"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
pub(super) struct Registration {
    _handle: PaintRegistration,
    canvas: std::rc::Rc<RefCell<Option<Canvas>>>,
}
impl Registration {
    pub(super) fn reset(&self) {
        self.canvas.borrow_mut().take();
    }
}
pub(super) fn register(
    name: &str,
    render: impl Fn(GpuPaintContext<'_>, &w::Queue) -> Result<(), String> + 'static,
) -> Result<Registration, String> {
    let canvas = std::rc::Rc::new(RefCell::new(None::<Canvas>));
    let cache = canvas.clone();
    let handle = renderer::register_gpu_with_queue(name, move |ctx, queue| {
        if ctx.format != w::TextureFormat::Rgba8Unorm {
            return render(ctx, queue);
        }
        let mut slot = cache
            .try_borrow_mut()
            .map_err(|_| "Reentrant canvas resolve")?;
        if slot
            .as_ref()
            .is_none_or(|t| t.device != *ctx.device || t.size != ctx.size)
        {
            *slot = Some(Canvas::new(ctx.device, ctx.size));
        }
        let target = slot.as_ref().ok_or("Missing linear canvas")?;
        render(
            GpuPaintContext {
                paint: ctx.paint,
                device: ctx.device,
                encoder: ctx.encoder,
                target: &target.view,
                size: ctx.size,
                format: w::TextureFormat::Rgba16Float,
            },
            queue,
        )?;
        target.resolve(ctx.encoder, ctx.target);
        Ok(())
    })?;
    Ok(Registration {
        _handle: handle,
        canvas,
    })
}

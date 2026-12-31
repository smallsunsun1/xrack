//! Artistic blend modes read the last committed layer. Isolate the art
//! stack so a viewport or swapchain never needs texture-copy permissions.
use super::*;

pub(super) fn patch(src: &str, mode: Blend) -> String {
    if mode == Blend::Water {
        let shader = include_str!("water.wgsl");
        let expr=src.replace("return material_at(v);","var s=material_at(v); s.outgoing=liquid(v,s.outgoing); s.albedo=liquid_albedo(v,s.albedo); return s;")
            .replace("return material_at(v).outgoing;","return liquid(v,material_at(v).outgoing);");
        return format!("{expr}\n{shader}");
    }
    let op = match mode {
        Blend::Screen => "a+b-a*b",
        Blend::Multiply => "a*b",
        Blend::Darken => "min(a,b)",
        Blend::Lighten => "max(a,b)",
        Blend::Overlay => "select(2.*a*b,1.-2.*(1.-a)*(1.-b),b>=vec3f(0.5))",
        Blend::Difference => "abs(a-b)",
        Blend::Subtract => "max(b-a,vec3f(0.))",
        Blend::LinearDodge => "min(a+b,vec3f(1.))",
        _ => return src.to_owned(),
    };
    let code = include_str!("mix.wgsl").replace("DOC_OP", op);
    let body = src
        .replace(
            "return material_at(v);",
            r#"
        var sample=material_at(v);
        let at=vec2i(v.pos.xy);
        sample.outgoing=over(sample.outgoing,textureLoad(backdrop,at,0));
        sample.albedo=over(sample.albedo,textureLoad(diffuse_backdrop,at,0));
        return sample;
    "#,
        )
        .replace(
            "return material_at(v).outgoing;",
            "return over(material_at(v).outgoing,textureLoad(backdrop,vec2i(v.pos.xy),0));",
        );
    format!("{body}\n{code}")
}

pub(super) fn image(d: &w::Device, size: [u32; 2]) -> w::TextureView {
    d.create_texture(&w::TextureDescriptor {
        label: Some("Layer composition"),
        size: w::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: w::TextureFormat::Rgba16Float,
        usage: w::TextureUsages::COPY_DST
            | w::TextureUsages::COPY_SRC
            | w::TextureUsages::RENDER_ATTACHMENT
            | w::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
    .create_view(&Default::default())
}

pub(super) struct Stack {
    pub canvas: w::TextureView,
    pub view: w::TextureView,
    pipeline: w::RenderPipeline,
    group: w::BindGroup,
    pub size: [u32; 2],
    pub format: w::TextureFormat,
}
impl Stack {
    pub fn new(device: &w::Device, size: [u32; 2], format: w::TextureFormat) -> Self {
        let canvas = image(device, size);
        let view = image(device, size);
        let shader = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Advanced blend resolve"),
            source: w::ShaderSource::Wgsl(include_str!("resolve.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("2D blend resolve"),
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
                    format,
                    blend: Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: w::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let group = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: w::BindingResource::TextureView(&canvas),
            }],
        });
        Self {
            canvas,
            view,
            pipeline,
            group,
            size,
            format,
        }
    }
    pub fn resolve(&self, encoder: &mut w::CommandEncoder, surface: &Surface<'_>) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("2D composed layers"),
            color_attachments: &[Some(color(surface.target, surface.clear))],
            ..Default::default()
        });
        if let Some([x, y, w, h]) = surface.scissor {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
fn color(view: &w::TextureView, clear: bool) -> w::RenderPassColorAttachment<'_> {
    w::RenderPassColorAttachment {
        view,
        resolve_target: None,
        depth_slice: None,
        ops: w::Operations {
            load: if clear {
                w::LoadOp::Clear(w::Color::TRANSPARENT)
            } else {
                w::LoadOp::Load
            },
            store: w::StoreOp::Store,
        },
    }
}
pub(super) struct Layers<'a> {
    pub colors: Vec<&'a w::TextureView>,
    pub stencil: &'a w::TextureView,
    pub snapshots: &'a [w::TextureView],
    pub clear: bool,
    pub rect: Option<[u32; 4]>,
}
impl Layers<'_> {
    pub fn paint(
        &self,
        encoder: &mut w::CommandEncoder,
        indices: &w::Buffer,
        batches: &[Prepared],
    ) {
        self.segment(encoder, indices, batches, true, true);
    }
    /// Preserve the current color and stencil while particle layers interleave.
    pub(super) fn segment(
        &self,
        encoder: &mut w::CommandEncoder,
        indices: &w::Buffer,
        batches: &[Prepared],
        first: bool,
        finish: bool,
    ) {
        let mut start = 0;
        let mut clear = first && self.clear;
        let mut fresh = first;
        loop {
            let special = batches.get(start).is_some_and(|v| v.4);
            // An artistic first layer sees transparent black, independent of
            // stale pixels left by an earlier frame using this stack.
            let end = if special && fresh {
                0
            } else {
                (start + 1..batches.len())
                    .find(|&i| batches[i].4)
                    .unwrap_or(batches.len())
            };
            if special && !fresh {
                for (destination, source) in self.snapshots.iter().zip(&self.colors) {
                    encoder.copy_texture_to_texture(
                        source.texture().as_image_copy(),
                        destination.texture().as_image_copy(),
                        destination.texture().size(),
                    );
                }
            }
            let last = end == batches.len();
            let colors = self
                .colors
                .iter()
                .map(|v| Some(color(v, clear)))
                .collect::<Vec<_>>();
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Planar art layers"),
                color_attachments: &colors,
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: self.stencil,
                    depth_ops: None,
                    stencil_ops: Some(w::Operations {
                        load: if fresh {
                            w::LoadOp::Clear(0)
                        } else {
                            w::LoadOp::Load
                        },
                        store: if last && finish {
                            w::StoreOp::Discard
                        } else {
                            w::StoreOp::Store
                        },
                    }),
                }),
                ..Default::default()
            });
            if let Some([x, y, w, h]) = self.rect {
                pass.set_scissor_rect(x, y, w, h);
            }
            pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            for (pipe, group, mask, range, _) in &batches[start..end] {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, group, &[]);
                pass.set_stencil_reference(*mask);
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
            if last {
                break;
            }
            clear = false;
            fresh = false;
            start = end;
        }
    }
}

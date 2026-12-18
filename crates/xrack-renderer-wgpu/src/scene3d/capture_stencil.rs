use std::collections::HashMap;
use xrack_painter::renderer::programs::DevicePrograms as _;

use super::{Attachment, HDR_FORMAT, attachment_view, pipeline::stencil_state};
use crate::viewport_gpu_timing::RecordedRenderPass;
use xrack_runtime::scene_effect::CapturePipelineState;

pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;

#[derive(Default)]
pub(super) struct StencilBuffers {
    depth: Option<Attachment>,
    color: Option<Attachment>,
    transfer: Option<wgpu::Buffer>,
    sampled: [Option<SampledStencil>; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StencilCopy {
    None,
    Buffer,
    Gpu,
}

struct SampledStencil {
    layout: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    pipelines: HashMap<u32, [wgpu::RenderPipeline; 8]>,
}

#[derive(Clone)]
pub(super) struct StencilPass {
    pub view: wgpu::TextureView,
    clear: u8,
    load: bool,
    reference: u8,
    pub read_only: bool,
}

impl StencilPass {
    pub fn with_reference(&self, pipeline: CapturePipelineState) -> Self {
        Self {
            reference: pipeline.stencil.map_or(0, |stencil| stencil.reference),
            ..self.clone()
        }
    }

    pub fn operations(&self, first: bool) -> Option<wgpu::Operations<u32>> {
        self.operations_with_store(first, wgpu::StoreOp::Store)
    }

    pub fn operations_with_store(
        &self,
        first: bool,
        store: wgpu::StoreOp,
    ) -> Option<wgpu::Operations<u32>> {
        (!self.read_only).then_some(wgpu::Operations {
            load: if first && !self.load {
                wgpu::LoadOp::Clear(u32::from(self.clear))
            } else {
                wgpu::LoadOp::Load
            },
            store,
        })
    }

    pub fn set_reference(&self, pass: &mut RecordedRenderPass<'_>) {
        pass.set_stencil_reference(u32::from(self.reference));
    }
}

impl StencilBuffers {
    pub fn color(&mut self, device: &wgpu::Device, size: [u32; 2]) -> wgpu::TextureView {
        Attachment::get(&mut self.color, device, size, HDR_FORMAT, 1, true).clone()
    }

    pub fn prepare(
        &mut self,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        (size, samples): ([u32; 2], u32),
        exported: Option<&wgpu::TextureView>,
        source: Option<&wgpu::TextureView>,
        (clear, pipeline, retained): (u8, CapturePipelineState, bool),
        shared: bool,
    ) -> (StencilPass, StencilCopy) {
        let reference = pipeline.stencil.map_or(0, |stencil| stencil.reference);
        if !shared
            && exported.is_none()
            && stencil_state(pipeline).is_read_only(None)
            && let Some(source) = source.filter(|view| {
                let texture = view.texture();
                [texture.width(), texture.height()] == size && texture.sample_count() == samples
            })
        {
            // Only the stencil aspect belongs to the producer. Depth is cleared
            // for the consumer and is never published from this attachment.
            return (
                StencilPass {
                    view: source.clone(),
                    clear,
                    load: true,
                    reference,
                    read_only: true,
                },
                StencilCopy::None,
            );
        }
        let view = exported.cloned().unwrap_or_else(|| {
            if self.depth.as_ref().is_some_and(|target| {
                target.size != size || target.view.texture().sample_count() != samples
            }) {
                self.depth = None;
            }
            self.depth
                .get_or_insert_with(|| Attachment {
                    size,
                    view: attachment_view(
                        device,
                        size,
                        FORMAT,
                        samples,
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING
                            | if samples == 1 {
                                wgpu::TextureUsages::COPY_DST
                            } else {
                                wgpu::TextureUsages::empty()
                            },
                        "XRack capture stencil scratch",
                    ),
                })
                .view
                .clone()
        });
        let copied = match source {
            Some(source) if [source.texture().width(), source.texture().height()] == size => {
                if source.texture() == view.texture() {
                    StencilCopy::Buffer
                } else if samples == 1 && source.texture().sample_count() == 1 {
                    if self.copy(device, encoder, size, source.texture(), view.texture()) {
                        StencilCopy::Buffer
                    } else {
                        StencilCopy::None
                    }
                } else {
                    self.copy_samples(device, encoder, source.texture(), &view);
                    StencilCopy::Gpu
                }
            }
            _ => StencilCopy::None,
        };
        (
            StencilPass {
                view,
                clear,
                load: retained || copied != StencilCopy::None,
                reference,
                read_only: false,
            },
            copied,
        )
    }

    fn copy_samples(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        destination: &wgpu::TextureView,
    ) {
        let multisampled = source.sample_count() > 1;
        let mode = self.sampled[usize::from(multisampled)]
            .get_or_insert_with(|| SampledStencil::new(device, multisampled));
        let samples = destination.texture().sample_count();
        let pipelines = mode.pipelines.entry(samples).or_insert_with(|| {
            sampled_stencil_pipelines(device, &mode.layout, &mode.shader, samples)
        });
        let view = source.create_view(&wgpu::TextureViewDescriptor {
            label: Some("XRack sampled stencil aspect"),
            aspect: wgpu::TextureAspect::StencilOnly,
            usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack stencil transfer source"),
            layout: &mode.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack stencil sample transfer"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: destination,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                ..Default::default()
            },
        );
        pass.set_bind_group(0, &group, &[]);
        pass.set_stencil_reference(255);
        for pipeline in pipelines {
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
        }
    }

    fn copy(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        source: &wgpu::Texture,
        destination: &wgpu::Texture,
    ) -> bool {
        if [source.width(), source.height()] != size || !can_copy(device, size) {
            return false;
        }
        if source == destination {
            return true;
        }
        let [width, height] = size;
        let bytes_per_row = aligned_row(width);
        let bytes = u64::from(bytes_per_row) * u64::from(height);
        if self
            .transfer
            .as_ref()
            .is_none_or(|buffer| buffer.size() < bytes)
        {
            self.transfer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("XRack capture stencil transfer"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let Some(buffer) = &self.transfer else {
            return false;
        };
        let buffer = wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
        };
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        // WebGPU texture-to-texture copies require all depth/stencil aspects.
        // The intermediate buffer moves only the byte-wide stencil aspect.
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: source,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::StencilOnly,
            },
            buffer,
            extent,
        );
        encoder.copy_buffer_to_texture(
            buffer,
            wgpu::TexelCopyTextureInfo {
                texture: destination,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::StencilOnly,
            },
            extent,
        );
        true
    }
}

impl SampledStencil {
    fn new(device: &wgpu::Device, multisampled: bool) -> Self {
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack sampled stencil"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled,
                },
                count: None,
            }],
        });
        let (texture, read) = if multisampled {
            (
                "texture_multisampled_2d<u32>",
                "textureLoad(source, vec2<i32>(at.xy), i32(select(0u, sample, textureNumSamples(source) == destination_samples))).r",
            )
        } else {
            (
                "texture_2d<u32>",
                "textureLoad(source, vec2<i32>(at.xy), 0).r",
            )
        };
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack stencil sample transfer"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    r#"
@group(0) @binding(0) var source: {texture};
override bit: u32 = 1u;
override destination_samples: u32 = 1u;
@vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {{
    let uv = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y, 0.0, 1.0);
}}
@fragment fn fragment(@builtin(position) at: vec4<f32>, @builtin(sample_index) sample: u32) {{
    if ({read} & bit) == 0u {{ discard; }}
}}
"#
                )
                .into(),
            ),
        });
        Self {
            layout,
            shader,
            pipelines: HashMap::new(),
        }
    }
}

fn sampled_stencil_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    samples: u32,
) -> [wgpu::RenderPipeline; 8] {
    let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("XRack stencil sample transfer"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let stencil = wgpu::StencilFaceState {
        compare: wgpu::CompareFunction::Always,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op: wgpu::StencilOperation::Replace,
    };
    std::array::from_fn(|index| {
        let bit = 1u32 << index;
        device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack copy one stencil bit"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[
                        ("bit", f64::from(bit)),
                        ("destination_samples", f64::from(samples)),
                    ],
                    ..Default::default()
                },
                targets: &[],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState {
                    front: stencil,
                    back: stencil,
                    read_mask: 0,
                    write_mask: bit,
                },
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        })
    })
}

pub(super) fn can_copy(device: &wgpu::Device, [width, height]: [u32; 2]) -> bool {
    u64::from(aligned_row(width)) * u64::from(height) <= device.limits().max_buffer_size
}

fn aligned_row(width: u32) -> u32 {
    let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    width.div_ceil(alignment) * alignment
}

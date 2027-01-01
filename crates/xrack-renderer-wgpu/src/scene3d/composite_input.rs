use crate::viewport_gpu_timing::RecordedRenderPass;
use std::collections::{HashMap, VecDeque};
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::{
    Node,
    scene_effect::{CAPTURE_DEPTH_READ, CaptureAttachment, CaptureInputs, CaptureRead},
    scene3d::SceneCamera,
};

use super::multisampling::SampleCount;
use super::{
    buffer,
    color_capture::{CaptureViews, CapturedTexture},
    item_textures::{ItemTextureViews, published_capture},
    pipeline::{ColorOutput, GeometryOutput, orient_depth_compare},
};

pub(super) fn viewport_sources(node: &Node) -> impl Iterator<Item = (&str, CaptureAttachment)> {
    let depth = !node.scene_internal_passes_disabled();
    [
        (node.text("scene-color-capture"), CaptureAttachment::Color),
        (
            node.text("scene-depth-capture").filter(|_| depth),
            CaptureAttachment::Depth,
        ),
    ]
    .into_iter()
    .filter_map(|(name, attachment)| Some((name.filter(|name| !name.is_empty())?, attachment)))
}

pub(super) fn capture_reads(node: &Node) -> CaptureInputs {
    let mut reads = CaptureInputs::default();
    for (name, attachment) in viewport_sources(node) {
        let read = Some(CaptureRead {
            name: name.into(),
            attachment,
        });
        if attachment == CaptureAttachment::Color {
            reads.color = read;
        } else {
            reads.depth = read;
        }
    }
    if let Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) =
        node.properties.get("scene-captures")
    {
        reads.resolve(captures)
    } else {
        reads
    }
}

pub(super) fn capture_input<'a>(
    read: &CaptureRead,
    captures: &'a CaptureViews,
    items: &'a ItemTextureViews,
) -> Option<&'a CapturedTexture> {
    captures
        .get(read)
        .or_else(|| published_capture(items, read))
}

#[derive(Clone, Copy)]
pub(super) struct CompositeInput<'a> {
    color: Option<&'a wgpu::TextureView>,
    depth: Option<&'a wgpu::TextureView>,
}

impl<'a> CompositeInput<'a> {
    pub(super) fn replacement(
        color: &'a wgpu::TextureView,
        depth: Option<&'a wgpu::TextureView>,
    ) -> Self {
        Self {
            color: Some(color),
            depth,
        }
    }

    pub fn has_depth(self) -> bool {
        self.depth.is_some()
    }

    pub fn from_node(
        node: &Node,
        camera: SceneCamera,
        captures: &'a CaptureViews,
        items: &'a ItemTextureViews,
    ) -> Option<Self> {
        Self::resolve(&capture_reads(node), camera, |read| {
            capture_input(read, captures, items)
        })
    }

    pub fn from_reads(
        reads: &CaptureInputs,
        camera: SceneCamera,
        captures: &'a CaptureViews,
    ) -> Option<Self> {
        Self::resolve(reads, camera, |read| captures.get(read))
    }

    fn resolve(
        reads: &CaptureInputs,
        camera: SceneCamera,
        get: impl Fn(&CaptureRead) -> Option<&'a CapturedTexture>,
    ) -> Option<Self> {
        let color = reads
            .color
            .as_ref()
            .and_then(&get)
            .map(|capture| &capture.view);
        let depth = reads
            .depth
            .as_ref()
            .and_then(get)
            .filter(|capture| capture.has_projection(camera))
            .map(|capture| &capture.view);
        (color.is_some() || depth.is_some()).then_some(Self { color, depth })
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct PipelineKey {
    color: bool,
    depth: bool,
    depth_format: wgpu::TextureFormat,
    format: wgpu::TextureFormat,
    sample_count: SampleCount,
    surfaces: bool,
    indirect: super::screen_lighting::IndirectLayout,
    geometry: Option<GeometryOutput>,
    reverse_depth: bool,
}

#[derive(Default)]
pub(super) struct CompositeInputs {
    pipelines: HashMap<PipelineKey, wgpu::RenderPipeline>,
    bindings: VecDeque<Binding>,
    layout: Option<wgpu::BindGroupLayout>,
    shader: Option<wgpu::ShaderModule>,
}

struct Binding {
    views: [wgpu::TextureView; 2],
    offset: [f32; 2],
    group: wgpu::BindGroup,
}

impl CompositeInputs {
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        pass: &mut RecordedRenderPass<'_>,
        source: CompositeInput<'_>,
        output: ColorOutput,
        clip_offset: [f32; 2],
    ) {
        let key = PipelineKey {
            color: source.color.is_some(),
            depth: source.depth.is_some(),
            depth_format: output.depth_format(),
            format: output.format(),
            sample_count: output.sample_count,
            surfaces: output.screen_reflections || output.screen_indirect_light.enabled(),
            indirect: output.screen_indirect_light,
            geometry: output.capture_geometry.filter(|_| output.named_geometry),
            reverse_depth: output.reverse_depth,
        };
        let Some(fallback) = source.color.or(source.depth) else {
            return;
        };
        let views = [
            source.color.unwrap_or(fallback),
            source.depth.unwrap_or(fallback),
        ];
        let offset = [-clip_offset[0] * 0.5, clip_offset[1] * 0.5];
        let layout = self.layout.get_or_insert_with(|| {
            let texture = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("XRack scene capture inputs"),
                entries: &[
                    texture(0),
                    texture(1),
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            })
        });
        let pipeline = self.pipelines.entry(key).or_insert_with(|| {
            let shader = self.shader.get_or_insert_with(|| {
                device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("XRack capture composite"),
                    source: wgpu::ShaderSource::Wgsl(
                        format!(
                            "{CAPTURE_DEPTH_READ}\n{}",
                            include_str!("composite_input.wgsl")
                        )
                        .into(),
                    ),
                })
            });
            let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("XRack scene capture composite"),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            let mut targets = super::screen_lighting::surface_targets(
                key.sample_count.multisampled(),
                key.indirect,
            );
            let color = wgpu::ColorTargetState {
                format: key.format,
                blend: key
                    .color
                    .then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: if key.color {
                    wgpu::ColorWrites::ALL
                } else {
                    wgpu::ColorWrites::empty()
                },
            };
            let depth_output = |targets: &mut [Option<wgpu::ColorTargetState>]| {
                if key.depth
                    && let Some(target) = &mut targets[3]
                {
                    target.write_mask = wgpu::ColorWrites::ALL;
                }
            };
            let combined_targets = key.geometry.and_then(|geometry| {
                let (mut targets, len) =
                    geometry.geometry_mrt_targets(color.clone(), wgpu::ColorWrites::empty())?;
                depth_output(&mut targets);
                Some((targets, len))
            });
            let geometry_targets = key
                .geometry
                .filter(|geometry| matches!(geometry, GeometryOutput::Named(_)))
                .map(|geometry| {
                    let mut targets = geometry.geometry_targets(wgpu::ColorWrites::empty());
                    depth_output(&mut targets);
                    targets
                });
            let data_targets = key
                .geometry
                .filter(|geometry| matches!(geometry, GeometryOutput::Data(_)))
                .map(|geometry| geometry.data_targets(wgpu::ColorWrites::empty()));
            targets[0] = Some(color);
            for target in targets[1..].iter_mut().flatten() {
                target.write_mask = wgpu::ColorWrites::empty();
            }
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("XRack scene capture composite"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(match key.geometry {
                        Some(GeometryOutput::Combined(..)) => "composite_named_color",
                        Some(GeometryOutput::Named(_) | GeometryOutput::Sampled(..)) => {
                            "composite_named_geometry"
                        }
                        Some(GeometryOutput::Data(_)) => "composite_named_data",
                        _ => "composite",
                    }),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[
                            ("HAS_COLOR", f64::from(key.color)),
                            ("HAS_DEPTH", f64::from(key.depth)),
                            ("REVERSE_DEVICE_DEPTH", f64::from(key.reverse_depth)),
                        ],
                        ..Default::default()
                    },
                    targets: if let Some((targets, len)) = &combined_targets {
                        &targets[..*len]
                    } else if let Some(targets) = &geometry_targets {
                        targets
                    } else if let Some(targets) = &data_targets {
                        let len = targets
                            .iter()
                            .rposition(Option::is_some)
                            .map_or(0, |last| last + 1);
                        &targets[..len]
                    } else if key.surfaces {
                        &targets
                    } else {
                        &targets[..1]
                    },
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: output.depth_format(),
                    depth_write_enabled: Some(key.depth),
                    depth_compare: Some(if key.depth && key.geometry.is_none() {
                        orient_depth_compare(wgpu::CompareFunction::LessEqual, key.reverse_depth)
                    } else {
                        wgpu::CompareFunction::Always
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: output.samples(),
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        });
        let index = self.bindings.iter().position(|entry| {
            entry.offset == offset && [&entry.views[0], &entry.views[1]] == views
        });
        let binding = index
            .and_then(|index| self.bindings.remove(index))
            .unwrap_or_else(|| {
                let bytes = offset.map(f32::to_ne_bytes).concat();
                let uniform = buffer(
                    device,
                    "XRack scene capture reprojection offset",
                    &bytes,
                    wgpu::BufferUsages::UNIFORM,
                );
                Binding {
                    views: views.map(Clone::clone),
                    offset,
                    group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("XRack scene capture inputs"),
                        layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(views[0]),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(views[1]),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: uniform.as_entire_binding(),
                            },
                        ],
                    }),
                }
            });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &binding.group, &[]);
        pass.draw(0..3, 0..1);
        self.bindings.push_front(binding);
        self.bindings.truncate(8);
    }
}

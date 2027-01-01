//! Rasterize an Item2D once for offscreen consumers, including sliced cubemaps.

use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_layout::{LayoutNode, spatial_items_for_layers};
use xrack_runtime::{
    Node,
    scene_effect::CapturePipelineState,
    scene3d::{SceneCamera, SpatialPanelPlane},
};

use crate::{GpuPaintContext, PaintFrame, Palette, Renderer};

use super::{
    append_floats, buffer,
    capture_region::CaptureRegion,
    effect_history::Owner,
    item_textures::{Feedback, ItemTextureVersions},
};

#[derive(Clone, PartialEq)]
pub(super) struct PanelStamp {
    revision: u64,
    plane: SpatialPanelPlane,
    extent: [f32; 2],
}

#[derive(Clone)]
pub(crate) struct Panel {
    pub name: Arc<str>,
    pub source_name: Arc<str>,
    pub layers: u64,
    pub(super) stamp: PanelStamp,
    image: Arc<wgpu::TextureView>,
}

pub(crate) type Panels = Arc<[Panel]>;

struct Snapshot {
    node: Node,
    layout: LayoutNode,
    scale: f32,
    palette: Palette,
    feedback: Feedback,
    item_versions: ItemTextureVersions,
    image: Arc<wgpu::TextureView>,
    revision: u64,
    frame: u64,
}

#[derive(Default)]
pub(crate) struct SpatialSnapshots {
    entries: BTreeMap<Vec<usize>, Snapshot>,
    frame: u64,
    revision: u64,
}

impl SpatialSnapshots {
    pub fn begin_frame(&mut self, canvas_changed: bool) {
        self.frame = self.frame.wrapping_add(1);
        if canvas_changed {
            self.entries.clear();
        } else {
            self.entries
                .retain(|_, entry| self.frame.wrapping_sub(entry.frame) <= 1);
        }
    }
}

impl Renderer {
    fn snapshot_spatial_items(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        owner: Owner<'_>,
        frame: PaintFrame<'_>,
    ) -> Result<Panels, String> {
        let mut panels = Vec::new();
        for item in spatial_items_for_layers(node, layout, u64::MAX) {
            // The plane carries the effective spatial opacity. Rasterize the
            // panel without its root opacity so fading can reuse this texture.
            let mut content = Cow::Borrowed(item.node);
            if content.properties.contains_key("opacity") {
                content.to_mut().remove_input("opacity");
            }
            let edge = item.layout.bounds.width.max(item.layout.bounds.height);
            let limit = self.device.limits().max_texture_dimension_2d.min(2048);
            let scale = frame.scale.min(limit as f32 / edge);
            let mut path = owner.path.to_vec();
            path.extend(item.path);
            let feedback = Feedback::within(frame.input, &path);
            let item_versions = self.scene3d.viewport_item_versions(item.node, &self.device);
            let old = self.spatial_snapshots.entries.remove(&path);
            let mut snapshot = match old {
                Some(old)
                    if old.scale == scale
                        && old.palette == frame.theme
                        && old.feedback == feedback
                        && old.item_versions == item_versions
                        && old.node == *content
                        && old.layout == *item.layout =>
                {
                    old
                }
                old => {
                    let previous = old
                        .as_ref()
                        .filter(|old| Arc::strong_count(&old.image) == 1);
                    let capture_frame = PaintFrame {
                        damage: None,
                        prepared_layout: None,
                        cleared_background: None,
                        scale,
                        ..frame
                    };
                    let texture = self.capture_scene_item(
                        item.layout.bounds,
                        scale,
                        previous.map(|old| old.image.texture()),
                        |renderer| {
                            renderer.paint_subtree(
                                &content,
                                item.layout,
                                &mut path,
                                capture_frame,
                                false,
                            )
                        },
                    )?;
                    let Some(texture) = texture else {
                        continue;
                    };
                    self.spatial_snapshots.revision =
                        self.spatial_snapshots.revision.wrapping_add(1);
                    Snapshot {
                        node: content.into_owned(),
                        layout: item.layout.clone(),
                        scale,
                        palette: frame.theme,
                        feedback,
                        item_versions,
                        image: Arc::new(texture.create_view(&Default::default())),
                        revision: self.spatial_snapshots.revision,
                        frame: 0,
                    }
                }
            };
            snapshot.frame = self.spatial_snapshots.frame;
            panels.push(Panel {
                name: Arc::from(item.name),
                source_name: Arc::from(item.source_name),
                layers: item.node.int("layers").unwrap_or(-1) as u64,
                stamp: PanelStamp {
                    revision: snapshot.revision,
                    plane: item.plane,
                    extent: [item.layout.bounds.width, item.layout.bounds.height],
                },
                image: snapshot.image.clone(),
            });
            self.spatial_snapshots.entries.insert(path, snapshot);
        }
        Ok(panels.into())
    }

    pub(crate) fn prepare_spatial_snapshots(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        owner: Owner<'_>,
        frame: PaintFrame<'_>,
    ) -> Result<Panels, String> {
        if !node.boolean("__xr-spatial-ui", false)
            || !(super::has_scene_reflections(node)
                || uses_scene_composition(node)
                || matches!(node.properties.get("scene-captures"),
                    Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) if !captures.is_empty()))
        {
            return Ok(Arc::default());
        }
        self.snapshot_spatial_items(node, layout, owner, frame)
    }
}

pub(crate) fn uses_scene_composition(node: &Node) -> bool {
    node.boolean("__xr-spatial-ui", false)
}

#[derive(Default)]
pub(super) struct PanelDraws {
    gpu: Option<PanelGpu>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PipelineKey {
    color: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    samples: u32,
    reverse: bool,
    depth_only: bool,
    state: CapturePipelineState,
}

struct PanelGpu {
    sampler: wgpu::Sampler,
    shader: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    pipelines: VecDeque<(PipelineKey, wgpu::RenderPipeline)>,
}

impl PanelDraws {
    pub fn draw(
        &mut self,
        ctx: GpuPaintContext<'_>,
        panels: &[&Panel],
        (depth, resolve, stencil, store): (
            &wgpu::TextureView,
            Option<&wgpu::TextureView>,
            Option<&super::StencilPass>,
            wgpu::StoreOp,
        ),
        camera: SceneCamera,
        region: CaptureRegion,
        state: CapturePipelineState,
    ) {
        let Some([x, y, w, h]) = region.pixels(ctx.size) else {
            return;
        };
        if panels.is_empty() {
            return;
        }
        let gpu = self.gpu.get_or_insert_with(|| PanelGpu::new(ctx.device));
        let key = PipelineKey {
            color: ctx.format,
            depth: depth.texture().format(),
            samples: depth.texture().sample_count(),
            reverse: camera.reverse_depth(),
            depth_only: false,
            state,
        };
        let color = gpu.pipeline(ctx.device, key);
        let coverage = gpu.pipeline(
            ctx.device,
            PipelineKey {
                depth_only: true,
                ..key
            },
        );
        let mut panels: Vec<_> = panels
            .iter()
            .map(|&panel| {
                let plane = panel.stamp.plane.for_camera(&camera, panel.stamp.extent);
                (panel, plane)
            })
            .collect();
        panels
            .sort_by(|(_, a), (_, b)| camera.view_depth(b[0]).total_cmp(&camera.view_depth(a[0])));
        let groups: Vec<_> = panels
            .into_iter()
            .map(|(panel, plane)| gpu.bind(ctx.device, panel, plane, camera))
            .collect();
        let mut pass = crate::viewport_gpu_timing::render_pass(
            ctx.encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack spatial 2D color and opaque coverage"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: ctx.target,
                    resolve_target: resolve,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store,
                    }),
                    stencil_ops: stencil.and_then(|pass| pass.operations_with_store(false, store)),
                }),
                ..Default::default()
            },
        );
        pass.set_scissor_rect(x, y, w, h);
        if let Some(stencil) = state.stencil {
            pass.set_stencil_reference(u32::from(stencil.reference));
        }
        for group in &groups {
            pass.set_bind_group(0, group, &[]);
            pass.set_pipeline(&color);
            pass.draw(0..6, 0..1);
            if state.depth_write != Some(false) {
                pass.set_pipeline(&coverage);
                pass.draw(0..6, 0..1);
            }
        }
    }
}

impl PanelGpu {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack spatial 2D capture"),
            source: crate::rdg::shader_values::source(
                device,
                wgpu::ShaderSource::Wgsl(include_str!("spatial_capture.wgsl").into()),
            ),
        });
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack spatial 2D capture inputs"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            sampler,
            shader,
            layout,
            pipelines: VecDeque::new(),
        }
    }

    fn pipeline(&mut self, device: &wgpu::Device, key: PipelineKey) -> wgpu::RenderPipeline {
        let entry = self
            .pipelines
            .iter()
            .position(|(cached, _)| *cached == key)
            .and_then(|index| self.pipelines.remove(index))
            .unwrap_or_else(|| {
                let layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: None,
                    bind_group_layouts: &[Some(&self.layout)],
                    immediate_size: 0,
                });
                let mut stencil = super::pipeline::stencil_state(key.state);
                // A panel consumes the capture stencil and leaves it available to later passes.
                stencil.write_mask = 0;
                let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("XRack spatial 2D capture"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vertex"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
                        entry_point: Some(if key.depth_only {
                            "coverage"
                        } else {
                            "fragment"
                        }),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: key.color,
                            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                            write_mask: if key.depth_only {
                                wgpu::ColorWrites::empty()
                            } else {
                                super::pipeline::color_writes(key.state)
                            },
                        })],
                    }),
                    primitive: Default::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: key.depth,
                        depth_write_enabled: Some(key.depth_only),
                        depth_compare: Some(super::pipeline::depth_compare(
                            key.state,
                            wgpu::CompareFunction::LessEqual,
                            key.reverse,
                        )),
                        stencil,
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: key.samples,
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                });
                (key, pipeline)
            });
        let pipeline = entry.1.clone();
        self.pipelines.truncate(31);
        self.pipelines.push_front(entry);
        pipeline
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        panel: &Panel,
        [origin, x, y]: [[f32; 3]; 3],
        camera: SceneCamera,
    ) -> wgpu::BindGroup {
        let rows = camera.clip_rows();
        let [width, height] = panel.stamp.extent;
        let mut bytes = Vec::with_capacity(64 + super::SECTION_UNIFORM_BYTES);
        for (axis, extent, point) in [(x, width, false), (y, height, false), (origin, 1.0, true)] {
            append_floats(
                &mut bytes,
                rows.map(|row| {
                    let value = (row[0] * axis[0] + row[1] * axis[1] + row[2] * axis[2]) * extent;
                    value + if point { row[3] } else { 0.0 }
                }),
            );
        }
        append_floats(&mut bytes, [panel.stamp.plane.opacity(), 0.0, 0.0, 0.0]);
        let sections = camera.sections().for_rank(panel.stamp.plane.section_rank());
        super::append_section_planes(&mut bytes, &sections, |[sx, sy, sz, offset]| {
            let dot = |axis: [f32; 3]| sx * axis[0] + sy * axis[1] + sz * axis[2];
            [dot(x) * width, dot(y) * height, dot(origin) + offset, 0.0]
        });
        let uniforms = buffer(
            device,
            "XRack spatial 2D capture projection",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack spatial 2D capture inputs"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&panel.image),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}

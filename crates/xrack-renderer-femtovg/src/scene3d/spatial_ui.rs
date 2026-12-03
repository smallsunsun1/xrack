//! Paint layout-managed 2D descendants directly into a viewport's color target.

use femtovg::renderer::{SpatialLayer, WGPURenderOutput};
use xrack_layout::{LayoutNode, spatial_items};
use xrack_runtime::{Node, scene3d::SceneCamera};

use crate::{PaintFrame, Renderer};

use super::{
    Attachment, capture_region::CaptureRegion, depth_of_field::FocusDepth,
    retained_view::ViewOutput,
};

#[derive(Default)]
pub(super) struct PanelDepth {
    attachment: Option<Attachment>,
    pipelines: [Option<wgpu::RenderPipeline>; 3],
}

impl PanelDepth {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        camera: SceneCamera,
        source: Option<FocusDepth>,
    ) -> wgpu::TextureView {
        if let Some(input) = source.as_ref().filter(|input| {
            let texture = input.view.texture();
            !input.multisampled && [texture.width(), texture.height()] == size
        }) {
            return input.view.clone();
        }
        let target = Attachment::get(
            &mut self.attachment,
            device,
            size,
            super::DEPTH_FORMAT,
            1,
            true,
        );
        let resolve = source.map(|source| {
            let index = if source.multisampled {
                1 + usize::from(camera.reverse_depth())
            } else {
                0
            };
            let pipeline = self.pipelines[index].get_or_insert_with(|| {
                copy_pipeline(device, source.multisampled, camera.reverse_depth())
            });
            let input = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("XRack spatial 2D depth input"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source.view),
                }],
            });
            (pipeline, input)
        });
        {
            let mut pass = crate::viewport_gpu_timing::render_pass(
                encoder,
                &wgpu::RenderPassDescriptor {
                    label: Some("XRack spatial 2D shared depth"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: target,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(camera.depth_clear()),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            );
            if let Some((pipeline, input)) = resolve {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &input, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        target.clone()
    }
}

fn copy_pipeline(device: &wgpu::Device, multisampled: bool, reverse: bool) -> wgpu::RenderPipeline {
    let (texture, read) = if multisampled {
        let (nearest, clear) = if reverse {
            ("max", "0.0")
        } else {
            ("min", "1.0")
        };
        (
            "texture_depth_multisampled_2d",
            format!(
                r"var depth = {clear};
                for (var sample = 0u; sample < textureNumSamples(source); sample++) {{
                    depth = {nearest}(depth, textureLoad(source, pixel, i32(sample)));
                }}
                return depth;"
            ),
        )
    } else {
        (
            "texture_depth_2d",
            "return textureLoad(source, pixel, 0);".into(),
        )
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRack spatial 2D depth resolve"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                r"
            @group(0) @binding(0) var source: {texture};
            struct Vertex {{
                @builtin(position) position: vec4f,
                @location(0) uv: vec2f,
            }}
            @vertex fn vertex(@builtin(vertex_index) index: u32) -> Vertex {{
                let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
                return Vertex(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
            }}
            @fragment fn depth(in: Vertex) -> @builtin(frag_depth) f32 {{
                let size = textureDimensions(source);
                let pixel = min(vec2i(in.uv * vec2f(size)), vec2i(size) - 1);
                {read}
            }}"
            )
            .into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("XRack spatial 2D depth resolve"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("depth"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: super::DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl Renderer {
    pub(crate) fn paint_spatial_ui(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        view_path: &[usize],
        frame: PaintFrame<'_>,
        output: &ViewOutput,
        camera: SceneCamera,
        scissor: Option<[f64; 4]>,
    ) -> Result<(), String> {
        let mut items: Vec<_> = spatial_items(node, layout, &camera)
            .into_iter()
            .map(|item| {
                let plane = item.plane.for_camera(&camera);
                (item, plane)
            })
            .collect();
        let source = self.scene3d.spatial_depth.take();
        if items.is_empty() {
            return Ok(());
        }
        let size = [output.texture.width(), output.texture.height()];
        let Some(scissor) = CaptureRegion::scissor(scissor, size).pixels(size) else {
            return Ok(());
        };
        items.sort_by(|(_, a), (_, b)| camera.view_depth(b[0]).total_cmp(&camera.view_depth(a[0])));
        let encoder = crate::primitive::native_encoder(&mut self.custom_encoder, &self.device);
        let depth =
            self.scene3d
                .spatial_depth_target
                .prepare(&self.device, encoder, size, camera, source);
        let rows = camera.clip_rows();
        let target = WGPURenderOutput::from(&output.texture);
        self.with_capture_canvas(|renderer| {
            renderer.images.begin_frame();
            let rendered = (|| {
                for (item, [origin, right, down]) in items {
                    let [x, y, translation] = [right, down, origin].map(|axis| {
                        rows.map(|row| row[0] * axis[0] + row[1] * axis[1] + row[2] * axis[2])
                    });
                    let translation: [f32; 4] =
                        std::array::from_fn(|i| translation[i] + rows[i][3]);
                    let Some((depth_plane, flip_winding)) = projected_depth(x, y, translation)
                    else {
                        continue;
                    };
                    let scale = frame.scale;
                    let limit = renderer.device.limits().max_texture_dimension_2d;
                    let pixels = |extent: f32| ((extent * scale).ceil() as u32).clamp(1, limit);
                    renderer.canvas.set_size(
                        pixels(item.layout.bounds.width),
                        pixels(item.layout.bounds.height),
                        scale,
                    );
                    renderer.canvas.reset();
                    renderer.canvas.scale(scale, scale);
                    let mut path = view_path.to_vec();
                    path.extend(item.path);
                    renderer.paint_subtree(
                        item.node,
                        item.layout,
                        &mut path,
                        PaintFrame {
                            damage: None,
                            prepared_layout: None,
                            cleared_background: None,
                            ..frame
                        },
                        false,
                    )?;
                    renderer
                        .canvas
                        .renderer_mut()
                        .set_spatial_layer(SpatialLayer {
                            clip_from_pixels: [
                                x.map(|value| value / scale),
                                y.map(|value| value / scale),
                                [0.0; 4],
                                translation,
                            ],
                            depth: depth.clone(),
                            reverse_depth: camera.reverse_depth(),
                            flip_winding,
                            depth_plane,
                            scissor: Some(scissor),
                        });
                    renderer.submit_canvas_output(target.clone());
                }
                Ok(())
            })();
            renderer.images.end_frame(&mut renderer.canvas);
            rendered
        })?;
        Ok(())
    }
}

/// A plane in homogeneous clip coordinates satisfies z = ax + by + cw.
fn projected_depth(x: [f32; 4], y: [f32; 4], origin: [f32; 4]) -> Option<([f32; 3], bool)> {
    let xyw = |p: [f32; 4]| [p[0], p[1], p[3]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let yt = cross(xyw(y), xyw(origin));
    let tx = cross(xyw(origin), xyw(x));
    let xy = cross(xyw(x), xyw(y));
    let det = x[0] * yt[0] + x[1] * yt[1] + x[3] * yt[2];
    if !det.is_finite() || det == 0.0 {
        return None;
    }
    let depth = std::array::from_fn(|axis| {
        (x[2] * yt[axis] + y[2] * tx[axis] + origin[2] * xy[axis]) / det
    });
    depth
        .into_iter()
        .all(f32::is_finite)
        .then_some((depth, det > 0.0))
}

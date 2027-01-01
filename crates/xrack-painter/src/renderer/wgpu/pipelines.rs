//! Materialize paint programs, blend state, and pipeline layouts.

use super::*;

pub(super) fn fast_display_image() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("XRACK_VIEW_IMAGE").is_none_or(|v| v != "0"))
}

pub(super) fn atlas_topology() -> wgpu::PrimitiveTopology {
    static STRIP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *STRIP.get_or_init(|| std::env::var_os("XRACK_ATLAS_QUADS").is_none_or(|v| v != "0")) {
        wgpu::PrimitiveTopology::TriangleStrip
    } else {
        wgpu::PrimitiveTopology::TriangleList
    }
}

impl PipelineState {
    // Use the production winding, fringe and cover descriptors. Reference
    // values are dynamic and don't split a render pipeline. Plain paint is
    // distinct from both MaskLayer and AtlasInstances.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn overlay_paint(format: wgpu::TextureFormat) -> Vec<Self> {
        use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};
        let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let back = Some(wgpu::Face::Back);
        let mut keys = Vec::with_capacity(10);
        for stencil in [true, false] {
            for topology in [TriangleList, TriangleStrip] {
                keys.push(Self::new(
                    blend,
                    StencilTest::Disabled,
                    format,
                    true,
                    topology,
                    back,
                    stencil,
                ));
            }
        }
        keys.push(Self::new(
            None,
            concave_winding(false),
            format,
            true,
            TriangleList,
            None,
            true,
        ));
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            keys.push(Self::new(
                blend,
                concave_fringe(false, rule),
                format,
                true,
                TriangleStrip,
                back,
                true,
            ));
            keys.push(Self::new(
                blend,
                concave_cover(false, rule),
                format,
                true,
                TriangleStrip,
                back,
                true,
            ));
        }
        keys
    }

    pub(super) fn new(
        color_blend: Option<wgpu::BlendState>,
        stencil_test: StencilTest,
        format: wgpu::TextureFormat,
        render_to_texture: bool,
        primitive_topology: wgpu::PrimitiveTopology,
        cull_mode: Option<wgpu::Face>,
        has_stencil_buffer: bool,
    ) -> Self {
        let (stencil_state, color_target_state) = match &stencil_test {
            StencilTest::Enabled { stencil_state, .. } => (
                stencil_state.clone(),
                wgpu::ColorTargetState {
                    format,
                    blend: color_blend,
                    write_mask: if color_blend.is_some() {
                        wgpu::ColorWrites::ALL
                    } else {
                        wgpu::ColorWrites::empty()
                    },
                },
            ),
            StencilTest::Disabled => (
                wgpu::StencilState {
                    front: wgpu::StencilFaceState::IGNORE,
                    back: wgpu::StencilFaceState::IGNORE,
                    read_mask: !0,
                    write_mask: !0,
                },
                wgpu::ColorTargetState {
                    format,
                    blend: color_blend,
                    write_mask: wgpu::ColorWrites::ALL,
                },
            ),
        };
        Self {
            program: DrawProgram::Paint,
            subtree: false,
            position_stream: false,
            render_to_texture,
            color_target_state,
            primitive_topology,
            cull_mode,
            stencil_state: has_stencil_buffer.then_some(stencil_state),
            clip_shape: false,
            clip_mask: false,
        }
    }

    #[deny(unused_variables)]
    pub(super) fn materialize(
        &self,
        device: &wgpu::Device,
        pipeline_layout: &wgpu::PipelineLayout,
        shader_module: &wgpu::ShaderModule,
    ) -> wgpu::RenderPipeline {
        // Exhaustively bind the key so adding a field or leaving one unused here is a compile error.
        let Self {
            program,
            subtree,
            position_stream,
            render_to_texture,
            color_target_state,
            primitive_topology,
            cull_mode,
            stencil_state,
            clip_shape,
            clip_mask,
        } = self;
        let geometry_attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2];
        let quad_attributes =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let atlas_instances = matches!(
            program,
            DrawProgram::AtlasInstances | DrawProgram::SolidInstances
        );
        let glyph_instances = matches!(
            program,
            DrawProgram::GlyphInstances | DrawProgram::ColorInstances
        );
        let mesh_attributes = wgpu::vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Float32x2];
        let matrix_attributes = wgpu::vertex_attr_array![3=>Float32x4,4=>Float32x4];
        let frozen = *program == DrawProgram::FrozenFills;
        let indexed = matches!(
            program,
            DrawProgram::IndexedMesh | DrawProgram::IndexedShader(_)
        );
        let vertex_entry_point = if indexed {
            if *render_to_texture {
                "vs_indexed_texture"
            } else {
                "vs_indexed"
            }
        } else if frozen {
            "vs_frozen"
        } else if *subtree && glyph_instances {
            "vs_retained_glyph"
        } else if *subtree && !*position_stream {
            "vs_subtree"
        } else if glyph_instances {
            "vs_glyph_strip"
        } else if *program == DrawProgram::SolidInstances {
            "vs_solid_instances"
        } else if atlas_instances {
            if *primitive_topology == wgpu::PrimitiveTopology::TriangleStrip {
                "vs_atlas_strip"
            } else {
                "vs_atlas_instances"
            }
        } else if *render_to_texture {
            "vs_main_texture"
        } else {
            "vs_main"
        };
        let fragment_entry_point = match (*clip_shape, *clip_mask) {
            (false, false) if indexed => "fs_indexed",
            (true, false) if indexed => "fs_indexed_clip",
            (false, true) if indexed => "fs_indexed_mask",
            (true, true) if indexed => "fs_indexed_clip_mask",
            (false, false) if frozen => "fs_frozen",
            (false, false) if *program == DrawProgram::SolidInstances => "fs_solid_instances",
            (false, false) if atlas_instances => "fs_atlas_instances",
            (false, false) if *program == DrawProgram::GlyphInstances => "fs_glyph_strip",
            (false, false)
                if matches!(
                    program,
                    DrawProgram::ColorQuads | DrawProgram::ColorInstances
                ) =>
            {
                "fs_color_quads"
            }
            (false, false) if *program == DrawProgram::MaskLayer => "fs_mask_layer",
            (false, false) if *program == DrawProgram::CanvasResolve => "fs_canvas_resolve",
            (false, false) if *program == DrawProgram::DisplayImage => "fs_display_image",
            (false, false) => "fs_main",
            (true, false) => "fs_main_clip",
            (false, true) => "fs_main_mask",
            (true, true) => "fs_main_clip_mask",
        };

        let positions_layout = [
            Some(wgpu::VertexBufferLayout {
                array_stride: 24,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &mesh_attributes[1..2],
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 8,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &geometry_attributes[..1],
            }),
        ];
        let color_attributes = wgpu::vertex_attr_array![5=>Float32x4];
        let mesh_layout = [
            Some(wgpu::VertexBufferLayout {
                array_stride: 24,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &mesh_attributes,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &matrix_attributes,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &color_attributes,
            }),
        ];
        let plain_layout = [Some(if glyph_instances {
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<[Vertex; 2]>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &quad_attributes[..2],
            }
        } else if atlas_instances {
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<[Vertex; 3]>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &quad_attributes,
            }
        } else {
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &geometry_attributes,
            }
        })];
        let offset_attributes = wgpu::vertex_attr_array![2=>Float32x2];
        let glyph_layout = [
            plain_layout[0].clone(),
            Some(wgpu::VertexBufferLayout {
                array_stride: 8,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &offset_attributes,
            }),
        ];
        device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader_module,
                entry_point: Some(vertex_entry_point),
                buffers: if *position_stream {
                    &positions_layout
                } else if *subtree && glyph_instances {
                    &glyph_layout
                } else if frozen || indexed {
                    &mesh_layout
                } else if *subtree {
                    &mesh_layout[..2]
                } else {
                    &plain_layout
                },
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader_module,
                entry_point: Some(fragment_entry_point),
                compilation_options: Default::default(),
                targets: &[Some(color_target_state.clone())],
            }),
            primitive: wgpu::PrimitiveState {
                topology: *primitive_topology,
                front_face: if *render_to_texture {
                    wgpu::FrontFace::Cw
                } else {
                    wgpu::FrontFace::Ccw
                },
                cull_mode: *cull_mode,
                ..Default::default()
            },
            depth_stencil: stencil_state
                .as_ref()
                .map(|stencil_state| wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Stencil8,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: stencil_state.clone(),
                    bias: Default::default(),
                }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }
}

impl DrawLayout {
    pub(super) fn new(
        device: &wgpu::Device,
        viewport_bind_group_layout: &wgpu::BindGroupLayout,
        mask: bool,
    ) -> Self {
        let entries = [
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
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
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            // The coverage mask of a clip, read texel by texel.
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ];
        let bind_group = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &entries[..if mask { 6 } else { 5 }],
        });
        let pipeline = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(viewport_bind_group_layout), Some(&bind_group)],
            immediate_size: 0,
        });
        Self {
            bind_group,
            pipeline,
        }
    }
}

pub(super) fn blend_state(command: &crate::renderer::Command) -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: blend_factor(command.composite_operation.src_rgb),
            dst_factor: blend_factor(command.composite_operation.dst_rgb),
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: blend_factor(command.composite_operation.src_alpha),
            dst_factor: blend_factor(command.composite_operation.dst_alpha),
            operation: wgpu::BlendOperation::Add,
        },
    }
}

fn blend_factor(factor: BlendFactor) -> wgpu::BlendFactor {
    match factor {
        BlendFactor::Zero => wgpu::BlendFactor::Zero,
        BlendFactor::One => wgpu::BlendFactor::One,
        BlendFactor::SrcColor => wgpu::BlendFactor::Src,
        BlendFactor::OneMinusSrcColor => wgpu::BlendFactor::OneMinusSrc,
        BlendFactor::DstColor => wgpu::BlendFactor::Dst,
        BlendFactor::OneMinusDstColor => wgpu::BlendFactor::OneMinusDst,
        BlendFactor::SrcAlpha => wgpu::BlendFactor::SrcAlpha,
        BlendFactor::OneMinusSrcAlpha => wgpu::BlendFactor::OneMinusSrcAlpha,
        BlendFactor::DstAlpha => wgpu::BlendFactor::DstAlpha,
        BlendFactor::OneMinusDstAlpha => wgpu::BlendFactor::OneMinusDstAlpha,
        BlendFactor::SrcAlphaSaturate => wgpu::BlendFactor::SrcAlphaSaturated,
    }
}

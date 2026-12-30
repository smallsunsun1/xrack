use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::{
    scene_effect::CapturePipelineState,
    scene3d::{MeshBlendMode, MeshCullMode, MeshDepthDraw, MeshTopology},
};

use super::{
    BinormalSource, COMPACT_VERTEX_LAYOUT, ColorOutput, CompactProjection, Deformation, FogMode,
    GEOMETRY_LAYOUTS, PACKED_VERTEX_LAYOUT, RasterMode, Surface, blend_state, color_writes,
    depth_compare, mesh_primitive, stencil_state, uses_material_prepass,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::scene3d) struct CompactPipelineKey {
    pub(super) deformation: Deformation,
    pub(super) wide_lines: bool,
    pub(super) packed_vertices: bool,
    pub(super) palette: bool,
    pub(super) textured: bool,
    format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    samples: u32,
    projection: CompactProjection,
    directional_lights: u8,
    cull: MeshCullMode,
    depth_draw: MeshDepthDraw,
    expanded: bool,
    alpha_mask: bool,
    blend: bool,
    pbr: bool,
    unlit_primitive: bool,
    vertex_colors: bool,
    selection_highlight: bool,
    encode_srgb: bool,
    stenciled: bool,
    clip_sections: bool,
    reverse_depth: bool,
    reverse_winding: bool,
}

impl CompactPipelineKey {
    pub(in crate::scene3d) fn new(
        surface: Surface,
        output: ColorOutput<'_>,
        deformation: Deformation,
    ) -> Option<Self> {
        let directional_lights = output.global_directional_count?;
        if !output.direct_lighting
            || !output.compact_view
            || !surface.imported_material
            || surface.texture_maps
            || surface.topology != MeshTopology::Triangles
            || surface.vertex_tangents
            || surface.binormals != BinormalSource::Derived
            || surface.replace_instance_rgb
            || surface.transmission
            || surface.reflection_map
            || surface.clearcoat
            || surface.anisotropy
            || surface.sheen
            || surface.scattering
            || surface.diffuse_transmission
            || surface.iridescent
            || surface.tinted_dielectric
            || surface.vertex_masks
            || surface.custom_base_fresnel
            || surface.blend_mode != MeshBlendMode::SourceOver
            || !matches!(deformation, Deformation::Rigid | Deformation::Morph)
            || output.lightmapped
            || output.lod_fade
            || output.model_particles
            || output.debug_material
            || output.screen_data()
            || output.weighted()
            || output.linked_transparency
            || output.fog != FogMode::Off
            || output.raster != RasterMode::Fill
            || output.pipeline_state != CapturePipelineState::default()
            || output.capture_geometry.is_some()
        {
            return None;
        }
        Some(Self {
            deformation,
            wide_lines: surface.wide_lines,
            packed_vertices: surface.packed_vertices,
            palette: false,
            textured: false,
            format: output.format(),
            depth_format: output.depth_format(),
            samples: output.samples(),
            projection: output.compact_projection,
            directional_lights,
            cull: surface.cull,
            depth_draw: surface.depth_draw,
            expanded: surface.expanded(),
            alpha_mask: surface.alpha_mask,
            blend: surface.blend,
            pbr: surface.pbr_material && !surface.unlit_primitive,
            unlit_primitive: surface.unlit_primitive,
            vertex_colors: surface.vertex_colors && !surface.all_white_colors,
            selection_highlight: output.selection_highlight,
            encode_srgb: output.encode_srgb,
            stenciled: output.stenciled(),
            clip_sections: !output.no_sections,
            reverse_depth: output.reverse_depth,
            reverse_winding: output.reverse_winding,
        })
    }

    pub(in crate::scene3d) fn as_palette(mut self, textured: bool) -> Option<Self> {
        if self.alpha_mask
            || self.blend
            || self.clip_sections
            || self.stenciled
            || self.deformation != Deformation::Rigid
            || self.wide_lines
        {
            return None;
        }
        if textured {
            if self.vertex_colors || self.projection == CompactProjection::FlatOrthographic {
                return None;
            }
            self.packed_vertices = false;
            self.textured = true;
        }
        self.palette = true;
        Some(self)
    }

    pub(super) fn create(
        self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
    ) -> wgpu::RenderPipeline {
        let orthographic = matches!(
            self.projection,
            CompactProjection::Orthographic
                | CompactProjection::OrthographicModelBasis
                | CompactProjection::FlatOrthographic
        );
        let fragment_constants = [
            ("CLIP_SECTIONS", f64::from(self.clip_sections)),
            (
                "GLOBAL_DIRECTIONAL_COUNT",
                f64::from(self.directional_lights),
            ),
            ("ALPHA_COVERAGE", f64::from(self.alpha_mask || self.blend)),
            ("USE_VERTEX_COLORS", f64::from(self.vertex_colors)),
            ("PBR_MATERIAL", f64::from(self.pbr)),
            ("ORTHOGRAPHIC_PROJECTION", f64::from(orthographic)),
            (
                "PERSPECTIVE_PROJECTION",
                f64::from(self.projection == CompactProjection::Perspective),
            ),
            (
                "VERTEX_ILLUMINATION",
                f64::from(self.projection == CompactProjection::FlatOrthographic),
            ),
            ("SELECTION_HIGHLIGHT", f64::from(self.selection_highlight)),
            ("UNLIT_PRIMITIVE", f64::from(self.unlit_primitive)),
            ("ENCODE_SRGB", f64::from(self.encode_srgb)),
        ];
        let vertex_constants: [(_, _); 12] = std::array::from_fn(|index| {
            fragment_constants.get(index).copied().unwrap_or((
                "NORMAL_USES_MODEL_BASIS",
                f64::from(self.projection == CompactProjection::OrthographicModelBasis),
            ))
        });
        let state = CapturePipelineState::default();
        let material_prepass = !self.stenciled && uses_material_prepass(state);
        let depth_write = if self.depth_draw == MeshDepthDraw::OpaquePrepass && !material_prepass {
            !self.blend
        } else {
            self.depth_draw.writes_color_depth(self.blend)
        };
        device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if self.blend {
                "XRack 3D blended meshes"
            } else {
                "XRack 3D depth-writing meshes"
            }),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(if self.textured {
                    "vertex_textured_palette"
                } else if self.palette && self.packed_vertices {
                    "vertex_palette_packed"
                } else if self.palette {
                    "vertex_palette"
                } else if self.packed_vertices {
                    "vertex_packed"
                } else if self.deformation.morph() {
                    "vertex_morph"
                } else {
                    "vertex_main"
                }),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &vertex_constants,
                    ..Default::default()
                },
                buffers: &[
                    Some(if self.textured {
                        wgpu::VertexBufferLayout {
                            array_stride: COMPACT_VERTEX_LAYOUT.array_stride,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &const {
                                wgpu::vertex_attr_array![
                                    0 => Float32x3, 1 => Float32x3, 9 => Float32x2, 3 => Float32x4
                                ]
                            },
                        }
                    } else if self.packed_vertices {
                        PACKED_VERTEX_LAYOUT
                    } else {
                        COMPACT_VERTEX_LAYOUT
                    }),
                    GEOMETRY_LAYOUTS[1].clone(),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 4,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![2 => Uint32],
                    }),
                ][..if self.palette { 3 } else { 2 }],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(if self.textured {
                    "fragment_textured_palette"
                } else if self.palette {
                    "fragment_palette"
                } else if self.alpha_mask || self.blend {
                    "fragment_main"
                } else {
                    "fragment_opaque"
                }),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &fragment_constants,
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.format,
                    blend: self.blend.then(|| blend_state(MeshBlendMode::SourceOver)),
                    write_mask: color_writes(state),
                })],
            }),
            primitive: mesh_primitive(
                MeshTopology::Triangles,
                self.expanded,
                RasterMode::Fill,
                self.reverse_winding,
                self.cull,
            ),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth_format,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(depth_compare(
                    state,
                    if self.depth_draw == MeshDepthDraw::OpaquePrepass && material_prepass {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    },
                    self.reverse_depth,
                )),
                stencil: stencil_state(state),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        })
    }
}

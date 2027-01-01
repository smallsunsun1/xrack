//! Derive mesh output, raster, blend, depth, and stencil settings.

use super::*;

impl Surface {
    pub(in crate::scene3d) fn expanded(self) -> bool {
        self.wide_points || self.wide_lines
    }

    pub(super) const fn index(self) -> usize {
        4 * self.vertex_tangents as usize
            + 2 * self.blend as usize
            + matches!(self.cull, MeshCullMode::None) as usize
    }
}

pub(in crate::scene3d) fn mesh_primitive(
    topology: MeshTopology,
    expanded: bool,
    raster: RasterMode,
    reverse_winding: bool,
    cull: MeshCullMode,
) -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        topology: match (topology, expanded) {
            (MeshTopology::Triangles, _) | (_, true) => wgpu::PrimitiveTopology::TriangleList,
            (MeshTopology::Lines, false) => wgpu::PrimitiveTopology::LineList,
            (MeshTopology::Points, false) => wgpu::PrimitiveTopology::PointList,
        },
        front_face: if reverse_winding && !expanded {
            wgpu::FrontFace::Cw
        } else {
            wgpu::FrontFace::Ccw
        },
        cull_mode: if topology == MeshTopology::Triangles {
            culled_face(cull)
        } else {
            None
        },
        polygon_mode: raster.polygon_mode(),
        ..Default::default()
    }
}

pub(in crate::scene3d) fn culled_face(mode: MeshCullMode) -> Option<wgpu::Face> {
    match mode {
        MeshCullMode::Back => Some(wgpu::Face::Back),
        MeshCullMode::Front => Some(wgpu::Face::Front),
        MeshCullMode::None => None,
    }
}

pub(super) fn blend_state(mode: MeshBlendMode) -> wgpu::BlendState {
    use wgpu::BlendFactor::{Dst, One, OneMinusSrc, OneMinusSrcAlpha, Zero};
    let (src_factor, dst_factor) = match mode {
        MeshBlendMode::SourceOver => return wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        MeshBlendMode::Screen => (One, OneMinusSrc),
        MeshBlendMode::Multiply => (Dst, OneMinusSrcAlpha),
    };
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: if mode == MeshBlendMode::Multiply {
            wgpu::BlendComponent {
                src_factor: Zero,
                dst_factor: One,
                operation: wgpu::BlendOperation::Add,
            }
        } else {
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING.alpha
        },
    }
}

pub(in crate::scene3d) fn override_blend(mode: CaptureBlend) -> Option<wgpu::BlendState> {
    match mode {
        CaptureBlend::Replace => None,
        CaptureBlend::SourceOver => Some(blend_state(MeshBlendMode::SourceOver)),
        CaptureBlend::Screen => Some(blend_state(MeshBlendMode::Screen)),
        CaptureBlend::Multiply => Some(blend_state(MeshBlendMode::Multiply)),
        CaptureBlend::Additive => Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING.alpha,
        }),
        CaptureBlend::Custom { color, alpha } => Some(wgpu::BlendState {
            color: blend_component(color, false),
            alpha: blend_component(alpha, true),
        }),
    }
}

fn blend_component(component: CaptureBlendComponent, alpha: bool) -> wgpu::BlendComponent {
    let factor = |value| match value {
        CaptureBlendFactor::Zero => wgpu::BlendFactor::Zero,
        CaptureBlendFactor::One => wgpu::BlendFactor::One,
        CaptureBlendFactor::Src if alpha => wgpu::BlendFactor::SrcAlpha,
        CaptureBlendFactor::Src => wgpu::BlendFactor::Src,
        CaptureBlendFactor::OneMinusSrc if alpha => wgpu::BlendFactor::OneMinusSrcAlpha,
        CaptureBlendFactor::OneMinusSrc => wgpu::BlendFactor::OneMinusSrc,
        CaptureBlendFactor::SrcAlpha => wgpu::BlendFactor::SrcAlpha,
        CaptureBlendFactor::OneMinusSrcAlpha => wgpu::BlendFactor::OneMinusSrcAlpha,
        CaptureBlendFactor::Dst if alpha => wgpu::BlendFactor::DstAlpha,
        CaptureBlendFactor::Dst => wgpu::BlendFactor::Dst,
        CaptureBlendFactor::OneMinusDst if alpha => wgpu::BlendFactor::OneMinusDstAlpha,
        CaptureBlendFactor::OneMinusDst => wgpu::BlendFactor::OneMinusDst,
        CaptureBlendFactor::DstAlpha => wgpu::BlendFactor::DstAlpha,
        CaptureBlendFactor::OneMinusDstAlpha => wgpu::BlendFactor::OneMinusDstAlpha,
        CaptureBlendFactor::SrcAlphaSaturated if alpha => wgpu::BlendFactor::One,
        CaptureBlendFactor::SrcAlphaSaturated => wgpu::BlendFactor::SrcAlphaSaturated,
        CaptureBlendFactor::Constant => wgpu::BlendFactor::Constant,
        CaptureBlendFactor::OneMinusConstant => wgpu::BlendFactor::OneMinusConstant,
    };
    wgpu::BlendComponent {
        src_factor: factor(component.source),
        dst_factor: factor(component.destination),
        operation: match component.operation {
            CaptureBlendOp::Add => wgpu::BlendOperation::Add,
            CaptureBlendOp::Subtract => wgpu::BlendOperation::Subtract,
            CaptureBlendOp::ReverseSubtract => wgpu::BlendOperation::ReverseSubtract,
            CaptureBlendOp::Min => wgpu::BlendOperation::Min,
            CaptureBlendOp::Max => wgpu::BlendOperation::Max,
        },
    }
}

pub(in crate::scene3d) fn fixed_state(mut state: CapturePipelineState) -> CapturePipelineState {
    // The constant and reference are set on the pass, not the pipeline.
    state.blend_constant = None;
    if let Some(stencil) = &mut state.stencil {
        stencil.reference = 0;
    }
    state
}

pub(in crate::scene3d) fn depth_compare(
    state: CapturePipelineState,
    default: wgpu::CompareFunction,
    reverse_depth: bool,
) -> wgpu::CompareFunction {
    orient_depth_compare(
        state.depth_compare.map_or(default, compare_function),
        reverse_depth,
    )
}

pub(in crate::scene3d) fn orient_depth_compare(
    compare: wgpu::CompareFunction,
    reverse_depth: bool,
) -> wgpu::CompareFunction {
    use wgpu::CompareFunction::*;
    if reverse_depth {
        match compare {
            Less => Greater,
            LessEqual => GreaterEqual,
            Greater => Less,
            GreaterEqual => LessEqual,
            _ => compare,
        }
    } else {
        compare
    }
}

fn compare_function(value: CaptureDepthCompare) -> wgpu::CompareFunction {
    match value {
        CaptureDepthCompare::Never => wgpu::CompareFunction::Never,
        CaptureDepthCompare::Less => wgpu::CompareFunction::Less,
        CaptureDepthCompare::LessEqual => wgpu::CompareFunction::LessEqual,
        CaptureDepthCompare::Equal => wgpu::CompareFunction::Equal,
        CaptureDepthCompare::NotEqual => wgpu::CompareFunction::NotEqual,
        CaptureDepthCompare::GreaterEqual => wgpu::CompareFunction::GreaterEqual,
        CaptureDepthCompare::Greater => wgpu::CompareFunction::Greater,
        CaptureDepthCompare::Always => wgpu::CompareFunction::Always,
    }
}

pub(in crate::scene3d) fn stencil_state(state: CapturePipelineState) -> wgpu::StencilState {
    let Some(stencil) = state.stencil else {
        return wgpu::StencilState::default();
    };
    let operation = |op| match op {
        CaptureStencilOp::Keep => wgpu::StencilOperation::Keep,
        CaptureStencilOp::Zero => wgpu::StencilOperation::Zero,
        CaptureStencilOp::Replace => wgpu::StencilOperation::Replace,
        CaptureStencilOp::Invert => wgpu::StencilOperation::Invert,
        CaptureStencilOp::IncrementClamp => wgpu::StencilOperation::IncrementClamp,
        CaptureStencilOp::DecrementClamp => wgpu::StencilOperation::DecrementClamp,
        CaptureStencilOp::IncrementWrap => wgpu::StencilOperation::IncrementWrap,
        CaptureStencilOp::DecrementWrap => wgpu::StencilOperation::DecrementWrap,
    };
    let face = wgpu::StencilFaceState {
        compare: compare_function(stencil.compare),
        fail_op: operation(stencil.fail),
        depth_fail_op: operation(stencil.depth_fail),
        pass_op: operation(stencil.pass),
    };
    wgpu::StencilState {
        front: face,
        back: face,
        read_mask: u32::from(stencil.read_mask),
        write_mask: u32::from(stencil.write_mask),
    }
}

pub(in crate::scene3d) fn color_writes(state: CapturePipelineState) -> wgpu::ColorWrites {
    wgpu::ColorWrites::from_bits_truncate(u32::from(state.color_write_mask))
}

pub(in crate::scene3d) fn uses_material_prepass(state: CapturePipelineState) -> bool {
    !state.wireframe && state.depth_compare.is_none() && state.depth_write.is_none()
}

impl GeometryOutput {
    pub(super) fn has_attachment(self, attachment: CaptureAttachment) -> bool {
        match self {
            Self::Named(mask) | Self::Sampled(mask, _) | Self::Combined(mask, _) => {
                mask & (1 << attachment.index()) != 0
            }
            Self::Data(data) => attachment
                .material_data_slot()
                .is_some_and(|index| data[index].is_some()),
            Self::Surface => false,
        }
    }

    pub(in crate::scene3d) fn combined(self) -> bool {
        matches!(self, Self::Combined(..))
    }

    pub(in crate::scene3d) fn geometry_targets(
        self,
        writes: wgpu::ColorWrites,
    ) -> [Option<wgpu::ColorTargetState>; 4] {
        NAMED_GEOMETRY_ATTACHMENTS.map(|attachment| {
            self.has_attachment(attachment)
                .then(|| wgpu::ColorTargetState {
                    format: attachment_format(attachment),
                    blend: None,
                    write_mask: writes,
                })
        })
    }

    pub(super) fn data_formats(self) -> DataTargets {
        match self {
            Self::Data(data) | Self::Sampled(_, data) | Self::Combined(_, data) => data,
            _ => [None; MATERIAL_DATA_ATTACHMENTS.len()],
        }
    }

    pub(in crate::scene3d) fn data_targets(
        self,
        writes: wgpu::ColorWrites,
    ) -> [Option<wgpu::ColorTargetState>; 3] {
        self.data_formats().map(|format| {
            format.map(|format| wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: writes,
            })
        })
    }

    pub(in crate::scene3d) fn geometry_mrt_targets(
        self,
        color: wgpu::ColorTargetState,
        writes: wgpu::ColorWrites,
    ) -> Option<([Option<wgpu::ColorTargetState>; 8], usize)> {
        if !matches!(self, Self::Sampled(..) | Self::Combined(..)) {
            return None;
        }
        let [normal, base, emissive, depth] = self.geometry_targets(writes);
        let [data0, data1, data2] = self.data_targets(writes);
        let targets = [
            normal,
            base,
            emissive,
            depth,
            self.combined().then_some(color),
            data0,
            data1,
            data2,
        ];
        let len = targets
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |index| index + 1);
        Some((targets, len))
    }
}

impl ColorOutput<'_> {
    pub(in crate::scene3d) fn writes_material_data(self) -> bool {
        self.capture_geometry
            .is_some_and(|geometry| geometry.data_formats().iter().any(Option::is_some))
    }

    pub(in crate::scene3d) fn draws_geometry(self) -> bool {
        self.renderables.includes(self.transparent())
    }

    pub(in crate::scene3d) fn transparent(self) -> bool {
        matches!(self.pass, ColorPass::Transparent | ColorPass::Weighted)
    }

    pub(super) fn weighted(self) -> bool {
        matches!(self.pass, ColorPass::Weighted)
    }

    pub(super) fn screen_data(self) -> bool {
        self.screen_reflections || self.screen_indirect_light.enabled()
    }

    pub(in crate::scene3d) fn depth_format(self) -> wgpu::TextureFormat {
        self.depth_format
    }

    pub(in crate::scene3d) fn stenciled(self) -> bool {
        self.depth_format.has_stencil_aspect()
    }

    pub(in crate::scene3d) fn format(self) -> wgpu::TextureFormat {
        match self.capture_geometry {
            Some(GeometryOutput::Surface | GeometryOutput::Named(_)) => HDR_FORMAT,
            Some(GeometryOutput::Data(formats)) => {
                formats.into_iter().flatten().next().unwrap_or(HDR_FORMAT)
            }
            _ => self
                .format_override
                .unwrap_or(if self.hdr { HDR_FORMAT } else { COLOR_FORMAT }),
        }
    }

    pub(in crate::scene3d) fn samples(self) -> u32 {
        self.sample_count.get()
    }

    pub(in crate::scene3d) fn multisampling(self) -> bool {
        self.sample_count.multisampled()
    }

    pub(super) fn multisample_state(self) -> wgpu::MultisampleState {
        wgpu::MultisampleState {
            count: self.samples(),
            ..Default::default()
        }
    }
}

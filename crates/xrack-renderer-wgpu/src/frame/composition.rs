//! Device-only composition. A window transfers one ordered list for the
//! entire pass. A synchronous capture writes directly into its own encoder.
use super::layer_compositor::{ImageDraw, begin_composition};
use std::ops::Range;
use xrack_runtime::Color;

pub(crate) enum Pass {
    Shader(crate::items::shader_effect::ShaderDraw),
    Images(wgpu::Texture, Color, ImageDraw),
    Layers {
        target: wgpu::Texture,
        view: wgpu::TextureView,
        background: Color,
        ops: Vec<Op>,
    },
    Geometry {
        pipeline: wgpu::RenderPipeline,
        vertices: wgpu::Buffer,
        view: wgpu::TextureView,
        count: u32,
    },
}
pub(crate) enum Op {
    Pipeline(wgpu::RenderPipeline),
    Vertices(wgpu::Buffer, u64),
    Bind(u32, wgpu::BindGroup),
    Draw(Range<u32>),
    Image(Box<ImageDraw>),
}
impl Pass {
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn encode(self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        match self {
            Self::Shader(draw) => draw.encode(device, encoder),
            Self::Images(target, background, image) => {
                let view = target.create_view(&Default::default());
                let mut pass =
                    begin_composition(encoder, &view, background, "XRack composite window images");
                image.draw(&mut pass, &target);
            }
            Self::Geometry {
                pipeline,
                vertices,
                view,
                count,
            } => super::retained_geometry::draw(encoder, &pipeline, &vertices, &view, count),
            Self::Layers {
                target,
                view,
                background,
                ops,
            } => {
                let mut pass =
                    begin_composition(encoder, &view, background, "XRack composite cached layers");
                for op in ops {
                    match op {
                        Op::Pipeline(p) => pass.set_pipeline(&p),
                        Op::Vertices(b, offset) => pass.set_vertex_buffer(0, b.slice(offset..)),
                        Op::Bind(i, g) => pass.set_bind_group(i, &g, &[]),
                        Op::Draw(range) => pass.draw(0..4, range),
                        Op::Image(image) => image.draw(&mut pass, &target),
                    }
                }
            }
        }
    }
}

pub(super) enum Recorder<'a> {
    Inline(wgpu::RenderPass<'a>),
    Deferred(&'a wgpu::Texture, &'a wgpu::TextureView, Color, Vec<Op>),
}
impl<'a> Recorder<'a> {
    pub fn new(
        detach: bool,
        encoder: &'a mut wgpu::CommandEncoder,
        target: &'a wgpu::Texture,
        view: &'a wgpu::TextureView,
        background: Color,
    ) -> Self {
        if detach {
            Self::Deferred(target, view, background, Vec::new())
        } else {
            Self::Inline(begin_composition(
                encoder,
                view,
                background,
                "XRack composite cached layers",
            ))
        }
    }
    pub fn pipeline(&mut self, p: &wgpu::RenderPipeline) {
        match self {
            Self::Inline(pass) => pass.set_pipeline(p),
            Self::Deferred(.., ops) => ops.push(Op::Pipeline(p.clone())),
        }
    }
    pub fn vertices(&mut self, b: &wgpu::Buffer, offset: u64) {
        match self {
            Self::Inline(pass) => pass.set_vertex_buffer(0, b.slice(offset..)),
            Self::Deferred(.., ops) => ops.push(Op::Vertices(b.clone(), offset)),
        }
    }
    pub fn bind(&mut self, index: u32, group: &wgpu::BindGroup) {
        match self {
            Self::Inline(pass) => pass.set_bind_group(index, group, &[]),
            Self::Deferred(.., ops) => ops.push(Op::Bind(index, group.clone())),
        }
    }
    pub fn draw(&mut self, range: Range<u32>) {
        match self {
            Self::Inline(pass) => pass.draw(0..4, range),
            Self::Deferred(.., ops) => ops.push(Op::Draw(range)),
        }
    }
    pub fn image(&mut self, image: &ImageDraw, target: &wgpu::Texture) {
        match self {
            Self::Inline(pass) => image.draw(pass, target),
            Self::Deferred(.., ops) => ops.push(Op::Image(Box::new(image.clone()))),
        }
    }
    pub fn finish(self) -> Option<Pass> {
        match self {
            Self::Inline(_) => None,
            Self::Deferred(target, view, background, ops) => Some(Pass::Layers {
                target: target.clone(),
                view: view.clone(),
                background,
                ops,
            }),
        }
    }
}

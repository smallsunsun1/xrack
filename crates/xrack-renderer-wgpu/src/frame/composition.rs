//! Device-only composition. A window transfers one ordered list for the
//! entire pass. A synchronous capture writes directly into its own encoder.
use super::layer_compositor::{ImageDraw, begin_composition};
use super::viewport_gpu_timing::deferred::{Packet, Scope};
use std::ops::Range;
use xrack_runtime::Color;

/// A viewport ends in a continuation encoder. Seal its display before
/// another viewport can reuse HDR, Bloom or effect attachments.
#[derive(Default)]
pub(crate) struct SceneEncoder {
    encoder: Option<wgpu::CommandEncoder>,
    display: Option<crate::scene3d::DisplayDraw>,
    separate: Option<wgpu::Device>,
    packets: Vec<Packet>,
    #[cfg(not(target_family = "wasm"))]
    recorded: Vec<RecordedDisplay>,
}
/// Keep physical identities only until the window plan has been linked.
/// An earlier view can be sealed here and recorded later by the worker.
#[cfg(not(target_family = "wasm"))]
pub(crate) struct RecordedDisplay {
    pub packet: Option<usize>,
    pub direct: bool,
    pub output: wgpu::Texture,
    pub inputs: Vec<wgpu::Texture>,
    pub producer: Option<crate::rdg::FrozenScene>,
}

#[cfg(not(target_family = "wasm"))]
impl From<&crate::scene3d::DisplayDraw> for RecordedDisplay {
    fn from(draw: &crate::scene3d::DisplayDraw) -> Self {
        Self {
            packet: None,
            direct: draw.direct(),
            output: draw.output().clone(),
            inputs: draw.inputs().to_vec(),
            producer: draw.prefix().map(crate::rdg::FrozenScene::recorded),
        }
    }
}
impl SceneEncoder {
    pub(crate) fn is_none(&self) -> bool {
        self.encoder.is_none()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn packet_count(&self) -> usize {
        self.packets.len()
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn previous_heap(&self) -> Option<&crate::rdg::Activation> {
        self.packets.iter().rev().find_map(Packet::activation)
    }
    pub(crate) fn has_packets(&self) -> bool {
        !self.packets.is_empty() || self.separate.is_some()
    }
    pub(crate) fn window_display(
        &mut self,
        device: &wgpu::Device,
        scope: Option<Scope>,
        mut draw: Option<crate::scene3d::DisplayDraw>,
    ) {
        debug_assert!(self.encoder.is_some() && self.display.is_none());
        let separate = scope.is_some();
        #[cfg(not(target_family = "wasm"))]
        let mut sealed = None;
        if let Some(scope) = scope {
            let packets = scope.take();
            #[cfg(not(target_family = "wasm"))]
            if let Some(draw) = &mut draw {
                sealed = packets
                    .iter()
                    .position(|p| p.phase.kind == crate::rdg::PassKind::DisplayTransform)
                    .map(|i| i + self.packets.len());
                draw.bind_packets(self.packets.len(), &packets);
            }
            self.packets.extend(packets);
        }
        let Some(draw) = draw.take() else { return };
        if draw.pending() {
            self.separate = separate.then(|| device.clone());
            self.display = Some(draw);
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        self.recorded.push(RecordedDisplay {
            packet: sealed,
            ..RecordedDisplay::from(&draw)
        });
    }

    pub(crate) fn commands(&mut self) -> &mut Option<wgpu::CommandEncoder> {
        if let (Some(encoder), Some(draw)) = (&mut self.encoder, self.display.take()) {
            if let Some(device) = self.separate.take() {
                #[cfg(not(target_family = "wasm"))]
                self.recorded.push(RecordedDisplay {
                    packet: Some(self.packets.len()),
                    producer: draw.prefix().cloned(),
                    ..RecordedDisplay::from(&draw)
                });
                let before =
                    std::mem::replace(encoder, device.create_command_encoder(&Default::default()));
                self.packets.push(Packet::display(before, draw));
            } else {
                #[cfg(not(target_family = "wasm"))]
                self.recorded.push(RecordedDisplay::from(&draw));
                draw.encode(encoder);
            }
        }
        &mut self.encoder
    }

    pub(crate) fn get_or_insert_with(
        &mut self,
        create: impl FnOnce() -> wgpu::CommandEncoder,
    ) -> &mut wgpu::CommandEncoder {
        self.commands().get_or_insert_with(create)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn drain_recorded(&mut self) -> Vec<RecordedDisplay> {
        let _ = self.commands();
        std::mem::take(&mut self.recorded)
    }

    pub(crate) fn take(&mut self) -> Option<(Vec<Packet>, wgpu::CommandEncoder)> {
        let result = self.commands().take();
        #[cfg(not(target_family = "wasm"))]
        self.recorded.clear();
        result.map(|enc| (std::mem::take(&mut self.packets), enc))
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn handoff(
        &mut self,
    ) -> (
        Option<wgpu::CommandEncoder>,
        Option<crate::scene3d::DisplayDraw>,
        Vec<RecordedDisplay>,
        Vec<Packet>,
    ) {
        self.separate = None;
        (
            self.encoder.take(),
            self.display.take(),
            std::mem::take(&mut self.recorded),
            std::mem::take(&mut self.packets),
        )
    }
}

pub(crate) enum Pass {
    Shader(crate::items::shader_effect::ShaderDraw),
    Images(wgpu::Texture, Color, ImageDraw),
    Layers {
        target: wgpu::Texture,
        view: wgpu::TextureView,
        background: Color,
        ops: Vec<Op>,
    },
}
pub(crate) enum Op {
    Pipeline(wgpu::RenderPipeline),
    Vertices(wgpu::Buffer, u64, Range<u64>),
    Bind(u32, wgpu::BindGroup, wgpu::Texture),
    Draw(Range<u32>),
    Image(Box<ImageDraw>),
}
impl Pass {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn encode(self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        match self {
            Self::Shader(draw) => draw.encode(device, encoder),
            Self::Images(target, background, image) => {
                let view = target.create_view(&Default::default());
                let mut pass =
                    begin_composition(encoder, &view, background, "XRack composite window images");
                image.draw(&mut pass, &target);
            }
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
                        Op::Vertices(b, offset, range) => {
                            pass.set_vertex_buffer(0, b.slice(offset..range.end))
                        }
                        Op::Bind(i, g, _) => pass.set_bind_group(i, &g, &[]),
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
    pub fn vertices(&mut self, b: &wgpu::Buffer, offset: u64, range: Range<u64>) {
        match self {
            Self::Inline(pass) => pass.set_vertex_buffer(0, b.slice(offset..range.end)),
            Self::Deferred(.., ops) => ops.push(Op::Vertices(b.clone(), offset, range)),
        }
    }
    pub fn bind(&mut self, index: u32, group: &wgpu::BindGroup, texture: &wgpu::Texture) {
        match self {
            Self::Inline(pass) => pass.set_bind_group(index, group, &[]),
            Self::Deferred(.., ops) => ops.push(Op::Bind(index, group.clone(), texture.clone())),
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

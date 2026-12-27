//! Select the producer of depth and multisampled color. Inline views use
//! window-sized attachments. Transparency owns its pair for the entire resolve.
use super::*;
use crate::transient_textures::{Scratch, TransientTextures};
use setup::Source;

fn acquire_view<'a>(
    slot: &'a mut Option<Attachment>,
    scratch: &mut TransientTextures,
    role: Scratch,
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    sample_count: u32,
    readable: bool,
) -> &'a wgpu::TextureView {
    let usage = attachment_usage(readable);
    if slot
        .as_ref()
        .is_some_and(|a| !a.matches(size, format, sample_count, usage))
        && let Some(previous) = slot.take()
        && let Some(view) = scratch.swap_scratch(
            role,
            previous.view.texture().clone(),
            size,
            format,
            sample_count,
            usage,
        )
    {
        *slot = Some(Attachment { size, view });
    }
    Attachment::get(slot, device, size, format, sample_count, readable)
}

type Pair = [Option<Attachment>; 2];

pub(super) struct Pool<'a> {
    pub scratch: &'a mut TransientTextures,
    pub inline_depth: &'a mut Pair,
    pub depth: &'a mut Pair,
    pub sampled_depth: &'a mut Pair,
    pub continued_color: &'a mut Pair,
    pub multisampled_color: &'a mut Pair,
}

pub(super) struct Allocation<'a> {
    pub output: ColorOutput<'a>,
    pub mode: TransparencyMode,
    pub size: [u32; 2],
    pub retain_depth: bool,
    pub opaque_prepass: bool,
    pub capturing: bool,
    pub screen: bool,
    pub snapshot: bool,
    pub defer_direct_sprites: bool,
}

impl Allocation<'_> {
    fn transparency<'a>(
        &self,
        cache: &'a mut Transparency,
        device: &wgpu::Device,
        source: &Source<'a>,
        linked: Option<[u32; 4]>,
    ) -> TransparencyFrame<'a> {
        cache.prepare(
            device,
            self.size,
            self.output,
            (self.retain_depth || self.snapshot || self.screen, linked),
            (
                source.depth.supplied,
                source.multisample.map(|capture| capture.color),
            ),
        )
    }

    fn attachments<'a>(
        &self,
        pool: Pool<'a>,
        ctx: &GpuPaintContext<'_>,
        source: &Source<'a>,
        transparency: Option<&TransparencyFrame<'a>>,
    ) -> (&'a wgpu::TextureView, Option<&'a wgpu::TextureView>) {
        let device = ctx.device;
        if source.inline_origin().is_some() {
            let target = ctx.target.texture();
            let depth = acquire_view(
                &mut pool.inline_depth[usize::from(self.opaque_prepass)],
                pool.scratch,
                Scratch::InlineDepth,
                device,
                [target.width(), target.height()],
                DEPTH_FORMAT,
                1,
                self.opaque_prepass,
            );
            return (depth, None);
        }
        if let Some(frame) = transparency {
            return (frame.depth, frame.multisampled_color);
        }
        let preserve = self.retain_depth
            || self.capturing
            || self.screen
            || self.opaque_prepass
            || self.snapshot;
        let depths = if preserve {
            &mut *pool.sampled_depth
        } else {
            &mut *pool.depth
        };
        let output = self.output;
        let depth = source.depth.supplied.unwrap_or_else(|| {
            acquire_view(
                &mut depths[usize::from(output.multisampling())],
                pool.scratch,
                Scratch::Depth,
                device,
                self.size,
                source.depth.format,
                output.samples(),
                preserve,
            )
        });
        let color = source.multisample.map(|c| c.color).or_else(|| {
            (source.named_geometry().is_none() && output.multisampling()).then(|| {
                let persistent = self.capturing || self.screen || self.defer_direct_sprites;
                let colors = if persistent {
                    &mut *pool.continued_color
                } else {
                    &mut *pool.multisampled_color
                };
                acquire_view(
                    &mut colors[usize::from(output.hdr)],
                    pool.scratch,
                    Scratch::Multisample,
                    device,
                    self.size,
                    output.format(),
                    output.samples(),
                    persistent,
                )
            })
        });
        (depth, color)
    }
}

pub(super) enum TransparencyMode {
    Direct,
    Weighted,
    Linked,
}

impl TransparencyMode {
    pub(super) fn select(weighted: bool, linked: bool) -> Self {
        if !weighted {
            Self::Direct
        } else if linked {
            Self::Linked
        } else {
            Self::Weighted
        }
    }
}

pub(super) struct Allocated<'a> {
    pub transparency: Option<TransparencyFrame<'a>>,
    pub depth: &'a wgpu::TextureView,
    pub multisampled: Option<&'a wgpu::TextureView>,
    pub focus_depth: Option<FocusDepth>,
}

impl Allocation<'_> {
    pub(super) fn allocate<'a>(
        &self,
        pool: Pool<'a>,
        ctx: &mut GpuPaintContext<'_>,
        frame: &Frame<'a>,
        pipelines: &mut Pipelines,
        stats: &mut SceneDrawStats,
        cache: &'a mut Transparency,
    ) -> Allocated<'a> {
        let view = &frame.view;
        let source = frame.source;
        let transparency = match self.mode {
            TransparencyMode::Direct => None,
            TransparencyMode::Weighted => Some(self.transparency(cache, ctx.device, source, None)),
            TransparencyMode::Linked => {
                Some(self.transparency(cache, ctx.device, source, view.region.pixels(self.size)))
            }
        };
        if let Some(frame) = transparency.as_ref().and_then(|t| t.linked.as_ref()) {
            pipelines.prepare_linked_layout(ctx.device, self.output.multisampling());
            frame.clear(ctx.encoder);
            stats.linked_transparency_bytes = frame.bytes();
            stats.linked_transparency_allocations = frame.allocations;
        }
        let (depth, multisampled) = self.attachments(pool, ctx, source, transparency.as_ref());
        if source.color_pass.is_some() {
            stats.last_capture_depth_format = Some(depth.texture().format());
        }
        let focus_depth = self.retain_depth.then(|| FocusDepth {
            view: depth.clone(),
            camera: *view.camera,
            multisampled: self.output.multisampling(),
        });
        Allocated {
            transparency,
            depth,
            multisampled,
            focus_depth,
        }
    }
}

pub(super) type TransmissionPass<'a> = (
    &'a transmission::Capture,
    &'a mut supersampling::Supersampling,
    usize,
);

/// The transmission filter and multisampled surfaces stay borrowed until
/// the last color resolve. Only the retained depth can reach presentation.
pub(super) struct Targets<'a> {
    pub allocated: Allocated<'a>,
    pub screen: Option<OpaqueSurfaces>,
    pub capture: Option<TransmissionPass<'a>>,
    pub defer_sprites: bool,
    pub continue_opaque: bool,
}

impl<'a> Pool<'a> {
    pub(super) fn acquire(
        self,
        ctx: &mut GpuPaintContext<'_>,
        frame: &Frame<'a>,
        surface: &surfaces::SurfacePlan,
        output: ColorOutput<'_>,
        buffers: Buffers<'a, '_>,
        target: &wgpu::TextureView,
    ) -> Targets<'a> {
        let view = &frame.view;
        let raster_size = view.raster_size;
        let transmission = surface.transmission;
        let blend = &surface.blend;
        let depth_prepasses = surface.depth;
        let soft_direct = surface.samples.soft_direct;
        let depth_snapshot = &surface.samples.snapshot;
        let plan = &frame.plan;
        let load_color = frame.source.load_color();
        let weighted_meshes = blend.weighted_meshes;
        let surfaces = buffers.screen;
        let mut capture = transmission.map(|spec| {
            buffers
                .transmission
                .prepare(ctx.device, raster_size, output, spec.blur)
        });
        if load_color && let Some((frame, filter, _)) = capture.as_mut() {
            filter.resolve(
                ctx.device,
                ctx.encoder,
                (target, &frame.levels[0]),
                raster_size,
                output.format(),
            );
        }
        let capturing = capture.is_some();
        let defer_direct_sprites =
            view.panels.is_empty() && soft_direct && !capturing && surfaces.is_none();
        let continue_opaque = transmission.is_some_and(|spec| {
            !weighted_meshes
                || spec.writes_depth
                || blend.has_custom_blend
                || depth_prepasses.explicit[1]
        });
        let allocated = Allocation {
            output,
            size: raster_size,
            retain_depth: plan.retain_depth,
            opaque_prepass: depth_prepasses.opaque(),
            capturing,
            screen: surfaces.is_some(),
            snapshot: depth_snapshot.is_some(),
            defer_direct_sprites,
            mode: TransparencyMode::select(blend.weighted, surface.linked),
        }
        .allocate(
            self,
            ctx,
            frame,
            buffers.pipelines,
            buffers.stats,
            buffers.transparency,
        );

        Targets {
            allocated,
            screen: surfaces,
            capture,
            defer_sprites: defer_direct_sprites,
            continue_opaque,
        }
    }
}

pub(super) struct Buffers<'a, 'b> {
    pub screen: Option<OpaqueSurfaces>,
    pub transmission: &'a mut Transmission,
    pub transparency: &'a mut Transparency,
    pub pipelines: &'b mut Pipelines,
    pub stats: &'b mut SceneDrawStats,
}

//! Resolve scene-linear HDR after rendering and optional bloom.
use std::{
    collections::VecDeque,
    rc::{Rc, Weak},
};
use xrack_painter::renderer::programs::DevicePrograms as _;

use crate::{GpuPaintContext, transient_textures::create_render_texture};
use xrack_runtime::{
    Color, Node, SceneToneMap,
    scene3d::{SceneCamera, linear_color},
};

use super::{
    Attachment, COLOR_FORMAT, HDR_FORMAT, append_floats, attachment_view,
    bloom::{Bloom, BloomDraw, BloomOutput, BloomSettings},
    buffer,
    color_capture::CaptureViews,
    custom_effect::{EffectList, EffectStats, EffectSurface, Effects},
    depth_of_field::{DepthOfField, FocusDepth, FocusSettings},
    effect_history::Owner,
    fxaa::{Fxaa, FxaaSettings},
    item_textures::ItemTextureView,
    lens_flare::{FlareSettings, LensFlare},
    lut::{LutCache, LutSettings},
    motion::MotionInputs,
    progressive::Accumulator,
    retained_view::{AaSample, DisplayFlare, DisplayFrame},
    supersampling::Supersampling,
    temporal::TemporalFilter,
};

pub(super) struct PostSettings<'a> {
    pub hdr: bool,
    pub identity_region: Option<(super::CaptureRegion, wgpu::Color)>,
    linear_intermediate: bool,
    composite_alpha: bool,
    pub focus: Option<FocusSettings>,
    exposure: f32,
    metering: Option<super::exposure::Settings>,
    bloom: Option<BloomSettings>,
    flare: Option<FlareSettings>,
    tone_map: SceneToneMap,
    white_point: f32,
    adjustments: Option<[f32; 3]>,
    lut: Option<LutSettings>,
    finish: DisplayFinish,
    fxaa: Option<FxaaSettings>,
    effects: EffectList<'a>,
    features: &'a [crate::render_feature::ImageBatch],
}

#[derive(Default)]
struct DisplayFinish {
    vignette: [f32; 4],
    radius: f32,
    sharpness: f32,
    dithering: bool,
}

impl DisplayFinish {
    fn from_node(node: &Node) -> Self {
        let unit = |name, default| {
            node.float(name)
                .filter(|value| value.is_finite())
                .unwrap_or(default)
                .clamp(0.0, 1.0)
        };
        let color = node
            .color("scene-vignette-color")
            .unwrap_or(Color(0x000000ff));
        let radius = unit("scene-vignette-radius", 0.55);
        let amount = if radius < 1.0 {
            unit("scene-vignette-strength", 0.0) * (f32::from(color.0 as u8) / 255.0)
        } else {
            0.0
        };
        let vignette = if amount > 0.0 {
            let [r, g, b] = linear_color(color);
            [r, g, b, amount]
        } else {
            [0.0; 4]
        };
        Self {
            vignette,
            radius,
            sharpness: unit("scene-sharpness", 0.0),
            dithering: node.boolean("scene-dithering", false),
        }
    }

    fn active(&self) -> bool {
        self.vignette[3] > 0.0 || self.sharpness > 0.0 || self.dithering
    }
}

impl<'a> PostSettings<'a> {
    pub fn for_retained(node: &'a Node, frame: &DisplayFrame) -> Self {
        let mut settings = Self::from_node(node, false, false, frame.composite_alpha);
        settings.hdr = frame.hdr;
        settings
    }

    pub fn from_node(
        node: &'a Node,
        environment: bool,
        has_geometry: bool,
        composite_alpha: bool,
    ) -> Self {
        let bloom = BloomSettings::from_node(node);
        let flare = FlareSettings::from_node(node);
        let metering = super::exposure::Settings::from_node(node);
        let curve = match node.properties.get("scene-tone-map") {
            Some(xrack_runtime::PropertyRef::SceneToneMap(curve)) => Some(*curve),
            _ => None,
        };
        let adjustments = ["scene-brightness", "scene-contrast", "scene-saturation"]
            .map(|name| node.float(name).unwrap_or(1.0).clamp(0.0, 4.0));
        let effects = EffectList::from_node(node);
        Self {
            identity_region: None,
            metering,
            hdr: environment
                || metering.is_some()
                || node.boolean("scene-hdr", false)
                || bloom.is_some()
                || flare.is_some()
                || curve.is_some(),
            linear_intermediate: false,
            composite_alpha: composite_alpha || !effects.is_empty(),
            focus: has_geometry
                .then(|| FocusSettings::from_node(node))
                .flatten(),
            exposure: node
                .float("scene-exposure")
                .unwrap_or(1.0)
                .clamp(0.0, 100.0),
            bloom,
            flare,
            tone_map: curve.unwrap_or_default(),
            white_point: node
                .float("scene-white-point")
                .unwrap_or(11.2)
                .clamp(0.01, 65_000.0),
            adjustments: (adjustments != [1.0; 3]).then_some(adjustments),
            lut: LutSettings::from_node(node),
            finish: DisplayFinish::from_node(node),
            fxaa: FxaaSettings::from_node(node),
            effects,
            features: &[],
        }
    }

    pub fn unprocessed(composite_alpha: bool) -> Self {
        Self {
            identity_region: None,
            hdr: false,
            linear_intermediate: false,
            composite_alpha,
            focus: None,
            exposure: 1.0,
            metering: None,
            bloom: None,
            flare: None,
            tone_map: SceneToneMap::None,
            white_point: 1.0,
            adjustments: None,
            lut: None,
            finish: DisplayFinish::default(),
            fxaa: None,
            effects: EffectList::default(),
            features: &[],
        }
    }

    pub fn custom(node: &'a Node) -> Self {
        Self {
            linear_intermediate: true,
            effects: EffectList::from_node(node),
            ..Self::unprocessed(true)
        }
    }

    pub(super) fn select_features(&mut self, features: &'a [crate::render_feature::ImageBatch]) {
        self.features = features;
        self.composite_alpha |= !features.is_empty();
    }

    fn fxaa_format(&self, target: wgpu::TextureFormat) -> wgpu::TextureFormat {
        if target != COLOR_FORMAT {
            target
        } else if self.finish.dithering {
            HDR_FORMAT
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        }
    }

    pub(super) fn display_graph(
        &self,
        target: wgpu::TextureFormat,
        retained: bool,
    ) -> Option<super::display_graph::Display> {
        // Focus and image plugins can change both the HDR source and its grid.
        if self.focus.is_some()
            || self.has_effects()
            || self.bloom.is_none() && (self.fxaa.is_none() || self.flare.is_some())
        {
            return None;
        }
        let pair = self
            .bloom
            .zip(self.flare.as_ref())
            .filter(|(b, f)| b.source != f.source)
            .map(|(b, f)| super::bloom::HighlightPair::new([b.source, f.source]));
        if pair.is_some() && !crate::rdg::adaptive() {
            return None;
        }
        Some(super::display_graph::Display {
            mask: self.bloom.map_or(0, |b| b.source.mask()),
            pair,
            retained,
            fxaa: self.fxaa.as_ref().map(|_| self.fxaa_format(target)),
            target,
        })
    }

    pub fn has_effects(&self) -> bool {
        !self.features.is_empty() || !self.effects.is_empty()
    }

    pub fn require_linear_intermediate(&mut self) {
        self.linear_intermediate = true;
    }

    pub fn uses_linear_intermediate(&self) -> bool {
        self.hdr || self.linear_intermediate || self.has_effects()
    }

    pub fn needs_effect_depth(&self) -> bool {
        self.effects.needs_depth()
            || self
                .features
                .iter()
                .any(|f| EffectList::from_feature(&f.feature).needs_depth())
    }

    pub fn needs_effect_surface(&self) -> bool {
        self.effects.needs_surface()
    }

    /// A neutral opaque display transform. Never absorb a custom grade,
    /// retained HDR reader or a later screen-space filter into a direct draw.
    pub(super) fn neutral(&self) -> bool {
        self.simple_display() && self.tone_map == SceneToneMap::None && self.exposure == 1.
    }
    pub(super) fn reconstructible(&self, region: super::CaptureRegion) -> bool {
        self.neutral()
            || (region == super::CaptureRegion::Full
                && self.simple_display()
                && self.tone_map == SceneToneMap::Reinhard)
    }
    pub(super) fn reconstruction_exposure(&self) -> Option<f32> {
        (self.metering.is_none() && self.tone_map == SceneToneMap::Reinhard)
            .then_some(self.exposure)
    }
    fn simple_display(&self) -> bool {
        #[cfg(xrg_live)]
        if authored_grade().is_some() {
            return false;
        }
        self.hdr
            && self.metering.is_none()
            && !self.composite_alpha
            && !self.linear_intermediate
            && self.adjustments.is_none()
            && self.focus.is_none()
            && self.bloom.is_none()
            && self.flare.is_none()
            && self.fxaa.is_none()
            && self.lut.is_none()
            && !self.finish.active()
            && !self.has_effects()
    }

    pub fn needs_target(&self) -> bool {
        self.converts_color() || self.focus.is_some() || self.fxaa.is_some()
    }

    fn converts_color(&self) -> bool {
        #[cfg(xrg_live)]
        if authored_grade().is_some() {
            return true;
        }
        self.uses_linear_intermediate()
            || self.composite_alpha
            || self.adjustments.is_some()
            || self.lut.is_some()
            || self.finish.active()
    }

    pub fn composites_alpha(&self) -> bool {
        self.composite_alpha
    }

    pub fn has_adjustments(&self) -> bool {
        self.adjustments.is_some()
    }
}

#[derive(Default)]
pub(super) struct PostStats {
    pub display_resolves: u64,
    pub fused_display: u64,
    pub display_pipeline_builds: u64,
    pub fxaa_passes: u64,
    pub fxaa_pixels: u64,
    pub fxaa_input_allocations: u64,
    pub bloom_passes: u64,
    pub bloom_tile_savings: u64,
    pub bloom_pixels: u64,
    pub bloom_target_allocations: u64,
    pub flare: FlareStats,
    pub focus_filtered_pixels: u64,
    pub custom_effect_passes: u64,
    pub custom_effect_pipelines: u64,
    pub custom_effect_pixels: u64,
    pub custom_effect_target_allocations: u64,
    pub custom_effect_history_allocations: u64,
    pub custom_effect_bytes_allocated: u64,
    pub lut_resolves: u64,
    pub lut_uploads: u64,
}

#[derive(Default)]
pub(super) struct FlareStats {
    pub passes: u64,
    pub pixels: u64,
    pub highlight_passes: u64,
    pub highlight_tile_savings: u64,
    pub shared_highlights: u64,
    pub uploads: u64,
    pub allocations: u64,
}

pub(super) const RETAINED_VIEW_SIZES: usize = 2;

#[derive(Default)]
pub(super) struct DisplayLeases(Vec<Weak<DisplayFrame>>);

impl DisplayLeases {
    pub(super) fn contains(&self, view: &wgpu::TextureView) -> bool {
        self.0
            .iter()
            .filter_map(Weak::upgrade)
            .any(|frame| frame.views().any(|input| input.texture() == view.texture()))
    }
}

// A binding refers to the views, not their previous pixel contents. Keep
// only the most recent full-effect set to avoid pinning a history of images.
#[derive(PartialEq)]
struct DisplayInputs {
    slot: (usize, usize),
    source: wgpu::TextureView,
    glow: Option<wgpu::TextureView>,
    lookup: Option<(wgpu::TextureView, wgpu::Sampler)>,
    flare: Option<wgpu::TextureView>,
    settings: Vec<u8>,
}

impl DisplayInputs {
    fn images(&self) -> impl Iterator<Item = &wgpu::TextureView> {
        std::iter::once(&self.source)
            .chain(&self.glow)
            .chain(&self.flare)
            .chain(self.lookup.as_ref().map(|v| &v.0))
    }
    fn observe(&self, group: &wgpu::BindGroup) {
        crate::rdg::image_group(group, self.images());
    }
}

#[derive(Default)]
pub(super) struct PostProcess {
    pub(super) meter: super::exposure::Meter,
    pub(super) window_target: Option<(wgpu::TextureView, bool)>,
    pub(super) window_display: Option<DisplayDraw>,
    pending_bloom: Vec<BloomDraw>,
    display_inputs: Option<(DisplayInputs, wgpu::BindGroup)>,
    colors: [VecDeque<Attachment>; 4],
    supersampling: Option<Supersampling>,
    tone_maps: [[Option<ToneMap>; 16]; 5],
    identity: Option<IdentityResolve>,
    #[cfg(test)]
    pub(super) area_override: Option<bool>,
    reinhard_map: Option<ToneMap>,
    reinhard_bindings: VecDeque<ReinhardBindings>,
    resolve_sampler: Option<wgpu::Sampler>,
    transparent_source: Option<wgpu::TextureView>,
    accumulator: Option<Accumulator>,
    temporal: TemporalFilter,
    bloom: Option<Bloom>,
    lens_flare: Option<LensFlare>,
    fxaa: Fxaa,
    focus: Option<DepthOfField>,
    luts: Option<LutCache>,
    leases: DisplayLeases,
    pub(super) effects: Effects,
}

#[cfg(not(target_arch = "wasm32"))]
impl super::SceneRenderer {
    pub(crate) fn feature_scratch_bytes(&self) -> u64 {
        self.postprocess
            .effects
            .scratch_bytes(&self.postprocess.leases)
    }

    pub(crate) fn trim_feature_scratch(&mut self, limit: u64) -> u64 {
        self.postprocess
            .effects
            .trim_scratch(&self.postprocess.leases, limit)
    }
}

impl PostProcess {
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(super) fn select_highlights(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        shared: Option<bool>,
    ) {
        self.bloom
            .get_or_insert_with(|| Bloom::new(d, q))
            .force_shared = shared;
    }
    pub(super) fn capture_effects(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        source: &wgpu::TextureView,
        camera: SceneCamera,
        chain: &xrack_runtime::scene_effect::Chain,
        owner: Owner<'_>,
        inputs: (
            &wgpu::Queue,
            &super::item_textures::ItemTextureViews,
            Option<&CaptureViews>,
        ),
    ) -> (super::custom_effect::EffectStats, bool) {
        let target = Attachment {
            size: ctx.size,
            view: ctx.target.clone(),
        };
        let (result, work) = self.effects.render(
            ctx,
            source,
            (None, None, Some(camera)),
            &EffectList::from_chain(chain),
            Some(owner),
            inputs,
            (&self.leases, Some(&target)),
        );
        let result = result.as_ref().map_or(source, |output| &output.view);
        let resolve = result != ctx.target;
        if resolve {
            self.area_filter(ctx.device).resolve(
                ctx.device,
                ctx.encoder,
                (result, ctx.target),
                ctx.size,
                ctx.format,
            );
        }
        (work, resolve)
    }

    pub(super) fn area_filter(&mut self, device: &wgpu::Device) -> &mut Supersampling {
        self.supersampling
            .get_or_insert_with(|| Supersampling::new(device))
    }

    pub fn transparent_source(&mut self, device: &wgpu::Device) -> &wgpu::TextureView {
        // GPU texture initialization guarantees zero for the first read.
        self.transparent_source.get_or_insert_with(|| {
            attachment_view(
                device,
                [1; 2],
                HDR_FORMAT,
                1,
                wgpu::TextureUsages::TEXTURE_BINDING,
                "XRack empty custom pipeline input",
            )
        })
    }

    pub fn target(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        hdr: bool,
        supersampled: bool,
    ) -> wgpu::TextureView {
        let slot = usize::from(hdr) + 2 * usize::from(supersampled);
        let targets = &mut self.colors[slot];
        let index = targets
            .iter()
            .position(|target| target.size == size && !self.leases.contains(&target.view));
        let entry = index
            .and_then(|index| targets.remove(index))
            .or_else(|| {
                if hdr {
                    self.effects.take_hdr(size, &self.leases)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| Attachment {
                size,
                view: color_target(
                    device,
                    size,
                    if hdr { HDR_FORMAT } else { COLOR_FORMAT },
                    "XRack 3D postprocessing source",
                ),
            });
        let view = entry.view.clone();
        while targets.len() >= RETAINED_VIEW_SIZES {
            if let Some(old) = targets.pop_back() {
                self.effects.recycle_hdr(old, &self.leases);
            }
        }
        targets.push_front(entry);
        view
    }

    pub fn resolve(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        (queue, items, captures): (
            &wgpu::Queue,
            &std::collections::BTreeMap<String, ItemTextureView>,
            Option<&CaptureViews>,
        ),
        (source, raster_size): (&wgpu::TextureView, Option<[u32; 2]>),
        (depth, surface, camera): (
            Option<&FocusDepth>,
            Option<&EffectSurface>,
            Option<SceneCamera>,
        ),
        (settings, sample, motion, owner, retain_display): (
            &PostSettings<'_>,
            Option<&AaSample>,
            Option<&MotionInputs>,
            Option<Owner<'_>>,
            bool,
        ),
        lighting: Option<super::screen_lighting::Released<'_>>,
    ) -> (PostStats, Option<Rc<DisplayFrame>>) {
        // Custom pipelines may sample sources at different resolutions. Their
        // final pass scales directly into the viewport without the SSAA resolve.
        let raster_size = raster_size.unwrap_or(ctx.size);
        let supersampled = raster_size != ctx.size;
        let linear = settings.uses_linear_intermediate();
        let format = if linear { HDR_FORMAT } else { COLOR_FORMAT };
        let convert = settings.converts_color() || sample.is_some();
        let retain_color = convert || settings.fxaa.is_some();
        // The intermediate has exactly one reader. A retained display,
        // custom effect, capture or temporal sample keeps its own texture.
        static FUSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let fuse = *FUSE
            .get_or_init(|| std::env::var_os("XRACK_HDR_AREA_FUSION").is_some_and(|v| v == "1"));
        #[cfg(test)]
        let fuse = self.area_override.unwrap_or(fuse);
        if supersampled
            && !retain_display
            && sample.is_none()
            && settings.neutral()
            && ctx.format == COLOR_FORMAT
            && source.texture().format() == HDR_FORMAT
            && [source.texture().width(), source.texture().height()] == raster_size
            && raster_size[0] >= ctx.size[0]
            && raster_size[1] >= ctx.size[1]
            && u64::from(ctx.size[0]) * u64::from(ctx.size[1]) >= 512 * 512
            && fuse
            && ctx.device.adapter_info().backend == wgpu::Backend::Metal
        {
            self.area_filter(ctx.device).resolve_display(
                ctx.device,
                ctx.encoder,
                (source, ctx.target),
                ctx.size,
            );
            return (
                PostStats {
                    display_resolves: 1,
                    fused_display: 1,
                    ..Default::default()
                },
                None,
            );
        }
        let focus = settings.focus.zip(depth).map(|(focus, depth)| {
            let mut focus_ctx = GpuPaintContext {
                size: raster_size,
                encoder: &mut *ctx.encoder,
                ..*ctx
            };
            self.focus
                .get_or_insert_with(|| DepthOfField::new(ctx.device))
                .render(
                    &mut focus_ctx,
                    source,
                    depth,
                    focus,
                    (
                        (retain_color || supersampled).then_some(format),
                        settings.composite_alpha,
                    ),
                    &self.leases,
                )
        });
        let focus_filtered_pixels = focus.as_ref().map_or(0, |result| result.filtered_pixels);
        let resolved_focus = focus.and_then(|result| result.color);
        let source = resolved_focus.as_ref().unwrap_or(source);
        let reduced = if supersampled {
            let reduced = retain_color.then(|| self.target(ctx.device, ctx.size, linear, false));
            self.area_filter(ctx.device).resolve(
                ctx.device,
                ctx.encoder,
                (source, reduced.as_ref().unwrap_or(ctx.target)),
                ctx.size,
                if reduced.is_some() {
                    format
                } else {
                    ctx.format
                },
            );
            reduced
        } else {
            None
        };
        if !retain_color {
            return (
                PostStats {
                    focus_filtered_pixels,
                    ..Default::default()
                },
                None,
            );
        }
        let source = reduced.as_ref().unwrap_or(source);
        let temporal = match sample {
            Some(AaSample::Temporal(sample)) => Some(self.temporal.resolve(
                ctx.device,
                ctx.encoder,
                source,
                (sample, motion),
                ctx.size,
            )),
            _ => None,
        };
        let source = if let Some(AaSample::Progressive(sample)) = sample {
            self.accumulator
                .get_or_insert_with(|| Accumulator::new(ctx.device))
                .blend(ctx.device, ctx.encoder, source, sample);
            &sample.history
        } else {
            temporal.as_ref().unwrap_or(source)
        };
        // Each feature has private names and sees the preceding color as its
        // original input. Registration revisions isolate history namespaces.
        let mut effect_output: Option<Attachment> = None;
        let mut effect_stats = EffectStats::default();
        let features = settings.features.iter().map(|f| {
            let mut effects = EffectList::from_feature(&f.feature);
            effects.revision = Some(f.revision);
            (effects, owner, f.names.as_ref())
        });
        for (effects, owner, name) in
            features.chain(std::iter::once((settings.effects, owner, "scene-effects")))
        {
            if effects.is_empty() {
                continue;
            }
            let marker = crate::feature_profile::begin(name);
            let input = effect_output.as_ref().map_or(source, |a| &a.view);
            let (output, stats) = self.effects.render(
                ctx,
                input,
                (depth, surface, camera),
                &effects,
                owner,
                (queue, items, captures),
                (&self.leases, None),
            );
            if let Some(marker) = marker {
                marker.finish(stats.route, stats.passes, stats.allocated_bytes);
            }
            if output.is_some() {
                effect_output = output;
            }
            effect_stats.passes += stats.passes;
            effect_stats.pipelines += stats.pipelines;
            effect_stats.pixels += stats.pixels;
            effect_stats.allocations += stats.allocations;
            effect_stats.history_allocations += stats.history_allocations;
            effect_stats.allocated_bytes += stats.allocated_bytes;
        }
        let (source, source_size) = effect_output
            .as_ref()
            .map_or((source, ctx.size), |output| (&output.view, output.size));
        // Verify the planned HDR edge against the actual view. A replacement source
        // (e.g. reconstruction) keeps independent allocations.
        let lighting = lighting.as_ref().filter(|v| v.view == *source);
        let bloom_marker = settings
            .bloom
            .and_then(|_| crate::feature_profile::begin("bloom"));
        debug_assert!(self.pending_bloom.is_empty());
        let _batch = (settings.bloom.is_some()
            && settings.flare.is_none()
            && settings.fxaa.is_none()
            && settings.metering.is_none())
        .then(|| crate::viewport_gpu_timing::deferred::consecutive(ctx.encoder));
        let defer_bloom = crate::rdg::adaptive()
            && !retain_display
            && settings.fxaa.is_none()
            && settings.flare.is_none()
            && settings.metering.is_none()
            && self
                .window_target
                .as_ref()
                .is_some_and(|(t, defer)| *defer && t == ctx.target)
            && lighting.is_some_and(|l| l.display.is_some());
        let (glow, shared) = settings.bloom.map_or((None, None), |bloom| {
            self.bloom
                .get_or_insert_with(|| Bloom::new(ctx.device, queue))
                .highlights(
                    ctx.device,
                    ctx.encoder,
                    source,
                    source_size,
                    bloom.source,
                    settings.flare.as_ref().map(|flare| flare.source),
                    &self.leases,
                    lighting,
                    retain_display,
                    defer_bloom.then_some(&mut self.pending_bloom),
                )
        });
        if let Some(m) = bloom_marker {
            m.finish("pyramid", glow.as_ref().map_or(0, |g| g.passes), 0);
        }
        let flare = settings.flare.as_ref().and_then(|flare| {
            self.build_flare(
                ctx,
                queue,
                source,
                settings.bloom.zip(glow.as_ref().map(|glow| &glow.view)),
                flare,
                None,
                shared,
            )
        });
        let (flare, flare_work) = flare.map_or_else(
            || (None, FlareStats::default()),
            |(flare, work)| (Some(flare), work),
        );
        let frame = DisplayFrame {
            color: source.clone(),
            glow: glow.as_ref().map(|glow| glow.view.clone()),
            flare,
            hdr: settings.hdr,
            composite_alpha: settings.composite_alpha,
        };
        let mut work = self.render_display(ctx, queue, &frame, settings, owner, lighting);
        #[cfg(not(target_family = "wasm"))]
        if let Some(display) = &mut self.window_display
            && let Some(previous) = lighting
            && display.inputs.first() == Some(previous.view.texture())
        {
            let glow = frame
                .glow
                .as_ref()
                .is_some_and(|v| display.inputs.get(1) == Some(v.texture()));
            let filters = display
                .pending
                .as_ref()
                .map_or(&[][..], |cmd| cmd.filters.as_slice());
            let prefix = previous.prefix.for_display(glow, filters);
            if prefix.pending_filters() != filters.len() {
                for step in display.take_filters() {
                    step.encode(ctx.encoder);
                }
            }
            crate::rdg::event(
                || serde_json::json!({"type":"deferred_bloom","draws":prefix.pending_filters()}),
            );
            display.prefix = Some(prefix);
        }
        work.bloom_passes = glow.as_ref().map_or(0, |glow| glow.passes);
        work.bloom_tile_savings = glow.as_ref().map_or(0, |glow| glow.tile_savings);
        work.bloom_pixels = glow.as_ref().map_or(0, |glow| glow.pixels);
        work.bloom_target_allocations = glow.as_ref().map_or(0, |glow| glow.allocations);
        work.flare = flare_work;
        work.focus_filtered_pixels = focus_filtered_pixels;
        work.custom_effect_passes = effect_stats.passes;
        work.custom_effect_pipelines = effect_stats.pipelines;
        work.custom_effect_pixels = effect_stats.pixels;
        work.custom_effect_target_allocations = effect_stats.allocations;
        work.custom_effect_history_allocations = effect_stats.history_allocations;
        work.custom_effect_bytes_allocated = effect_stats.allocated_bytes;
        (work, retain_display.then(|| self.pin(frame)))
    }

    fn build_flare(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        source: &wgpu::TextureView,
        glow: Option<(BloomSettings, &wgpu::TextureView)>,
        settings: &FlareSettings,
        previous: Option<&DisplayFlare>,
        shared: Option<BloomOutput>,
    ) -> Option<(DisplayFlare, FlareStats)> {
        let mut work = FlareStats::default();
        let highlights = if let Some(output) = shared {
            work.highlight_passes = output.passes;
            work.highlight_tile_savings = output.tile_savings;
            work.shared_highlights = u64::from(output.shared);
            work.allocations = output.allocations;
            output.view
        } else if let Some(previous) = previous.filter(|old| old.settings.source == settings.source)
        {
            previous.highlights.clone()
        } else if let Some((_, view)) = glow.filter(|(bloom, _)| bloom.source == settings.source) {
            work.shared_highlights = 1;
            view.clone()
        } else {
            let texture = source.texture();
            let output = self
                .bloom
                .get_or_insert_with(|| Bloom::new(ctx.device, queue))
                .render(
                    ctx.device,
                    ctx.encoder,
                    source,
                    [texture.width(), texture.height()],
                    settings.source,
                    (&self.leases, glow.map(|(_, view)| view)),
                )?;
            work.highlight_passes = output.passes;
            work.highlight_tile_savings = output.tile_savings;
            output.view
        };
        let output = self
            .lens_flare
            .get_or_insert_with(|| LensFlare::new(ctx.device, queue))
            .render(
                ctx.device,
                queue,
                ctx.encoder,
                &highlights,
                ctx.size,
                settings,
                &self.leases,
            );
        work.passes = output.passes;
        work.pixels = output.pixels;
        work.uploads = output.uploads;
        work.allocations += output.allocations;
        Some((
            DisplayFlare {
                settings: settings.clone(),
                highlights,
                color: output.view,
            },
            work,
        ))
    }

    pub fn reprocess_display(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        frame: &DisplayFrame,
        settings: &PostSettings<'_>,
    ) -> (PostStats, Option<Rc<DisplayFrame>>) {
        if let Some(flare) = &settings.flare
            && let Some(previous) = &frame.flare
            && !previous.settings.same_render(flare)
            && let Some((flare, flare_work)) = self.build_flare(
                ctx,
                queue,
                &frame.color,
                settings.bloom.zip(frame.glow.as_ref()),
                flare,
                Some(previous),
                None,
            )
        {
            let frame = DisplayFrame {
                color: frame.color.clone(),
                glow: frame.glow.clone(),
                flare: Some(flare),
                hdr: frame.hdr,
                composite_alpha: frame.composite_alpha,
            };
            let mut work = self.render_display(ctx, queue, &frame, settings, None, None);
            work.flare = flare_work;
            return (work, Some(self.pin(frame)));
        }
        (
            self.render_display(ctx, queue, frame, settings, None, None),
            None,
        )
    }

    pub fn pin_direct(&mut self, color: &wgpu::TextureView) -> Rc<DisplayFrame> {
        self.pin(DisplayFrame {
            color: color.clone(),
            glow: None,
            flare: None,
            hdr: false,
            composite_alpha: false,
        })
    }

    fn pin(&mut self, frame: DisplayFrame) -> Rc<DisplayFrame> {
        self.leases.0.retain(|lease| lease.strong_count() != 0);
        let frame = Rc::new(frame);
        self.leases.0.push(Rc::downgrade(&frame));
        frame
    }

    fn render_display(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        frame: &DisplayFrame,
        settings: &PostSettings<'_>,
        owner: Option<Owner<'_>>,
        lighting: Option<&super::screen_lighting::Released<'_>>,
    ) -> PostStats {
        let Some(fxaa) = &settings.fxaa else {
            return self.tone_map(ctx, queue, frame, settings, false, owner);
        };
        let packed = ctx.format == COLOR_FORMAT;
        let dithering = packed && settings.finish.dithering;
        let texture = frame.color.texture();
        let raw_ldr = packed
            && !settings.converts_color()
            && texture.format() == wgpu::TextureFormat::Rgba8Unorm
            && [texture.width(), texture.height()] == ctx.size;
        let (work, input, allocated) = if raw_ldr {
            (
                PostStats::default(),
                texture.create_view(&Default::default()),
                false,
            )
        } else {
            let format = settings.fxaa_format(ctx.format);
            let (input, allocated) =
                match lighting.and_then(|l| l.fxaa(ctx.size, format, ctx.target, &self.leases)) {
                    Some(view) => (view, false),
                    None => self.fxaa.input_target(ctx.device, ctx.size, format),
                };
            let work = self.tone_map(
                &mut GpuPaintContext {
                    encoder: &mut *ctx.encoder,
                    target: &input,
                    format,
                    ..*ctx
                },
                queue,
                frame,
                settings,
                packed,
                owner,
            );
            (work, input, allocated)
        };
        self.fxaa.resolve(ctx, &input, fxaa, dithering);
        PostStats {
            fxaa_passes: 1,
            fxaa_pixels: ctx.size.into_iter().map(u64::from).product(),
            fxaa_input_allocations: u64::from(allocated),
            ..work
        }
    }

    fn tone_map(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        frame: &DisplayFrame,
        settings: &PostSettings<'_>,
        packed: bool,
        owner: Option<Owner<'_>>,
    ) -> PostStats {
        let texture = frame.color.texture();
        // A separate pipeline pays off in large opaque views. The general
        // pipeline handles small views and any display effects.
        #[cfg(xrg_live)]
        let use_grade = authored_grade().is_some();
        #[cfg(not(xrg_live))]
        let use_grade = false;
        if !packed
            && !use_grade
            && settings.metering.is_none()
            && ctx.format == COLOR_FORMAT
            && settings.hdr
            && matches!(
                settings.tone_map,
                SceneToneMap::Reinhard | SceneToneMap::None
            )
            && !settings.composite_alpha
            && settings.adjustments.is_none()
            && !settings.finish.active()
            && settings.lut.is_none()
            && frame.glow.is_none()
            && frame.flare.is_none()
            && texture.format() == HDR_FORMAT
            && texture.mip_level_count() == 1
            && [texture.width(), texture.height()] == ctx.size
            && u64::from(ctx.size[0]) * u64::from(ctx.size[1]) >= 512 * 512
        {
            if settings.tone_map == SceneToneMap::None {
                let builds = u64::from(self.identity.is_none());
                let resolve = self
                    .identity
                    .get_or_insert_with(|| IdentityResolve::new(ctx.device));
                resolve.draw(
                    ctx,
                    &frame.color,
                    settings.identity_region.filter(|_| settings.fxaa.is_none()),
                );
                return PostStats {
                    display_resolves: 1,
                    display_pipeline_builds: builds,
                    ..Default::default()
                };
            }
            return self.resolve_reinhard(ctx, &frame.color, settings.exposure);
        }
        let lut = settings.lut.as_ref().and_then(|lut| {
            self.luts
                .get_or_insert_with(|| LutCache::new(ctx.device))
                .bind(ctx.device, queue, lut)
        });
        let mode = usize::from(frame.glow.is_some())
            + 2 * usize::from(lut.is_some())
            + 4 * usize::from(frame.flare.is_some());
        let slot = mode + 8 * usize::from(settings.composite_alpha);
        let format_slot = match (ctx.format, packed) {
            (wgpu::TextureFormat::Rgba8Unorm, true) => 3,
            (HDR_FORMAT, true) => 4,
            (HDR_FORMAT, false) => 1,
            (wgpu::TextureFormat::Rgba32Float, false) => 2,
            _ => 0,
        };
        let pipeline = &mut self.tone_maps[format_slot][slot];
        let display_pipeline_builds = u64::from(pipeline.is_none());
        let tone_map = pipeline.get_or_insert_with(|| {
            ToneMap::new(
                ctx.device,
                ctx.format,
                Some(mode),
                settings.composite_alpha,
                packed,
            )
        });
        let sampler = self.resolve_sampler.get_or_insert_with(|| {
            ctx.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("XRack 3D tone mapping source sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        });
        let strength = settings.bloom.map_or(0.0, |bloom| bloom.strength);
        let curve = if settings.hdr {
            settings.tone_map
        } else {
            SceneToneMap::None
        };
        let mut bytes = Vec::with_capacity(96);
        append_floats(
            &mut bytes,
            [
                settings.exposure,
                strength,
                curve as u8 as f32,
                settings.white_point,
            ],
        );
        let [brightness, contrast, saturation] = settings.adjustments.unwrap_or([1.0; 3]);
        append_floats(
            &mut bytes,
            [
                brightness,
                contrast,
                saturation,
                if settings.adjustments.is_some() {
                    1.0
                } else {
                    0.0
                },
            ],
        );
        let [lut_size, lut_strength] = settings
            .lut
            .as_ref()
            .map_or([0.0; 2], |lut| [lut.size as f32, lut.strength]);
        append_floats(
            &mut bytes,
            [
                lut_size,
                lut_strength,
                ctx.size[0] as f32,
                ctx.size[1] as f32,
            ],
        );
        append_floats(&mut bytes, settings.finish.vignette);
        append_floats(
            &mut bytes,
            [
                settings.finish.radius,
                settings.finish.sharpness,
                f32::from(u8::from(settings.finish.dithering)),
                2.0 / (ctx.size[0] as f32).hypot(ctx.size[1] as f32),
            ],
        );
        append_floats(
            &mut bytes,
            [
                settings.flare.as_ref().map_or(0.0, |flare| flare.strength),
                settings.bloom.map_or(0.0, |bloom| bloom.blend as u8 as f32),
                settings
                    .bloom
                    .map_or(0.0, |bloom| f32::from(u8::from(bloom.bicubic))),
                0.0,
            ],
        );
        let key = DisplayInputs {
            slot: (format_slot, slot),
            source: frame.color.clone(),
            glow: frame.glow.clone(),
            lookup: lut.as_ref().map(|l| (l.view.clone(), l.sampler.clone())),
            flare: frame.flare.as_ref().map(|flare| flare.color.clone()),
            settings: bytes,
        };
        let result = PostStats {
            display_resolves: 1,
            display_pipeline_builds,
            lut_resolves: u64::from(lut.is_some()),
            lut_uploads: u64::from(lut.as_ref().is_some_and(|lut| lut.uploaded)),
            ..Default::default()
        };
        if settings.metering.is_none()
            && let Some((old, bindings)) = &self.display_inputs
            && *old == key
        {
            key.observe(bindings);
            tone_map.draw(
                ctx,
                bindings,
                key.images(),
                self.window_target.as_ref(),
                &mut self.window_display,
                &mut self.pending_bloom,
            );
            return result;
        }
        let uniform = settings
            .metering
            .and_then(|params| {
                self.meter
                    .record(ctx, &frame.color, owner, params, &key.settings)
            })
            .unwrap_or_else(|| {
                buffer(
                    ctx.device,
                    "XRack 3D HDR resolve settings",
                    &key.settings,
                    wgpu::BufferUsages::UNIFORM,
                )
            });
        let mut inputs = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&frame.color),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ];
        if let Some(glow) = &frame.glow {
            inputs.extend([
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(glow),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ]);
        }
        if let Some(lut) = &lut {
            inputs.extend([
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&lut.view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&lut.sampler),
                },
            ]);
        }
        if let Some(flare) = &frame.flare {
            inputs.push(wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&flare.color),
            });
        }
        let bindings = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack 3D tone mapping inputs"),
            layout: &tone_map.layout,
            entries: &inputs,
        });
        key.observe(&bindings);
        tone_map.draw(
            ctx,
            &bindings,
            key.images(),
            self.window_target.as_ref(),
            &mut self.window_display,
            &mut self.pending_bloom,
        );
        // A histogram writes a view-specific gain directly to the uniform.
        // A manual view must never inherit that gain on a cache hit.
        if settings.metering.is_none() {
            self.display_inputs = Some((key, bindings));
        }
        result
    }

    fn resolve_reinhard(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        source: &wgpu::TextureView,
        exposure: f32,
    ) -> PostStats {
        let display_pipeline_builds = u64::from(self.reinhard_map.is_none());
        let tone_map = self
            .reinhard_map
            .get_or_insert_with(|| ToneMap::new(ctx.device, COLOR_FORMAT, None, false, false));
        let exposure = exposure.to_bits();
        let previous = self
            .reinhard_bindings
            .iter()
            .position(|entry| entry.source == *source && entry.exposure == exposure)
            .and_then(|index| self.reinhard_bindings.remove(index));
        let entry = previous.unwrap_or_else(|| {
            let settings = buffer(
                ctx.device,
                "XRack Reinhard exposure",
                &exposure.to_ne_bytes(),
                wgpu::BufferUsages::UNIFORM,
            );
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("XRack Reinhard resolve inputs"),
                layout: &tone_map.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 8,
                        resource: settings.as_entire_binding(),
                    },
                ],
            });
            ReinhardBindings {
                source: source.clone(),
                exposure,
                group,
            }
        });
        crate::rdg::image_group(&entry.group, [source]);
        tone_map.draw(
            ctx,
            &entry.group,
            std::iter::once(source),
            self.window_target.as_ref(),
            &mut self.window_display,
            &mut self.pending_bloom,
        );
        self.reinhard_bindings.truncate(1);
        self.reinhard_bindings.push_front(entry);
        PostStats {
            display_resolves: 1,
            display_pipeline_builds,
            ..Default::default()
        }
    }
}

pub(super) fn color_target(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::TextureView {
    create_render_texture(device, size, format, label).create_view(&wgpu::TextureViewDescriptor {
        format: Some(format),
        ..Default::default()
    })
}

// The source is already a single-sample, linear HDR image. With no curve,
// grade, coverage or resampling, the sRGB color attachment does the encode.
pub(super) struct IdentityResolve {
    map: ToneMap,
    bindings: VecDeque<(wgpu::TextureView, wgpu::BindGroup)>,
}
impl IdentityResolve {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        if std::env::var_os("XRACK_XRG_DUMP").is_some() {
            eprintln!("xrg-display exact opaque linear resolve");
        }
        Self {
            map: ToneMap::pipeline(
                device,
                COLOR_FORMAT,
                false,
                false,
                (
                    device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("XRack 3D tone mapping"),
                        source: wgpu::ShaderSource::Wgsl(DISPLAY_LIBRARY.into()),
                    }),
                    "fragment_identity",
                ),
            ),
            bindings: VecDeque::new(),
        }
    }
    fn draw(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        source: &wgpu::TextureView,
        region: Option<(super::CaptureRegion, wgpu::Color)>,
    ) {
        if let Some(index) = self.bindings.iter().position(|(view, _)| view == source) {
            self.bindings.swap(0, index);
        } else {
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Opaque HDR resolve input"),
                layout: &self.map.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                }],
            });
            // Two alternating attachments are common for retained views.
            // Evict old extents immediately on resize.
            self.bindings
                .retain(|(view, _)| view.texture().size() == source.texture().size());
            self.bindings.truncate(1);
            self.bindings.push_front((source.clone(), group));
        }
        if let Some((_, group)) = self.bindings.front() {
            ToneMap::encode(
                &self.map.pipeline,
                ctx.encoder,
                ctx.target,
                ctx.size,
                group,
                region,
            );
        }
    }
}

struct ReinhardBindings {
    source: wgpu::TextureView,
    exposure: u32,
    group: wgpu::BindGroup,
}

const DISPLAY_FRAGMENTS: [&str; 8] = [
    "fragment",
    "fragment_bloom",
    "fragment_lut",
    "fragment_bloom_lut",
    "fragment_flare",
    "fragment_bloom_flare",
    "fragment_flare_lut",
    "fragment_bloom_flare_lut",
];

const DISPLAY_LIBRARY: &str = concat!(
    include_str!("display_color.wgsl"),
    "\n",
    include_str!("tone_map.wgsl")
);

#[cfg(xrg_live)]
fn compile_grade(source: &str, functions: &str) -> Result<wgpu::naga::Module, String> {
    use xrg_plans::graph::naga_ir::grade_library;
    let names: Vec<_> = functions
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    let build = |names: &[&str]| {
        grade_library(DISPLAY_LIBRARY, source, names, false).map(|(module, _)| module)
    };
    match build(&names) {
        Err(error) if !names.is_empty() => {
            let authored = build(&[])?;
            tracing::warn!(%error, "XRS left grade functions in WGSL");
            Ok(authored)
        }
        result => result,
    }
}

#[cfg(xrg_live)]
fn authored_grade() -> Option<&'static wgpu::naga::Module> {
    static LIBRARY: std::sync::OnceLock<Option<wgpu::naga::Module>> = std::sync::OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let path = std::path::PathBuf::from(
                std::env::var_os("XRACK_XRG_GRADE").filter(|s| !s.is_empty())?,
            );
            let functions = std::env::var("XRACK_XRG_FUNCTIONS").unwrap_or_default();
            std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|source| compile_grade(&source, &functions))
                .inspect_err(
                    |error| tracing::warn!(%error,file=%path.display(),"XRS grade disabled"),
                )
                .ok()
        })
        .as_ref()
}

#[cfg(all(test, xrg_live))]
#[test]
fn grade_keeps_unimportable_wgsl_and_rejects_invalid_hooks() {
    use xrg_plans::graph::pixels::{Pipeline, tone_map};
    let grade = "fn adjust(x:f32)->f32{if x<0.0{return 0.0;}return x*x;}
        fn xrs_grade(c:vec4f)->vec4f{return vec4f(adjust(c.r),c.gba);}";
    let module = compile_grade(grade, "adjust").unwrap();
    let program = tone_map(&module, 0, Pipeline::Fuse, true).unwrap();
    assert!(program.after.contains("xrs.grade"));
    program.validate_display(0).unwrap();
    assert!(compile_grade("fn xrs_grade(x:f32)->f32{return x;}", "").is_err());
    assert!(compile_grade("broken", "adjust").is_err());
}

fn display_shader(mode: Option<usize>) -> (wgpu::ShaderSource<'static>, &'static str) {
    let Some(mode) = mode else {
        return (
            wgpu::ShaderSource::Wgsl(DISPLAY_LIBRARY.into()),
            "fragment_reinhard",
        );
    };
    #[cfg(xrg_live)]
    if crate::optimization::setting("XRACK_XRG_POST").as_deref() == Ok("mlir") {
        use std::sync::OnceLock;
        use xrg_plans::graph::pixels::{Pipeline, tone_map};
        type Module = wgpu::naga::Module;
        static LIBRARY: OnceLock<Result<Module, String>> = OnceLock::new();
        static PROGRAMS: [OnceLock<Option<Module>>; 8] = [const { OnceLock::new() }; 8];
        let compiled = PROGRAMS[mode].get_or_init(|| {
            let library = if let Some(grade) = authored_grade() {
                Ok(grade)
            } else {
                LIBRARY
                    .get_or_init(|| xrg_plans::graph::naga_ir::parse_wgsl(DISPLAY_LIBRARY))
                    .as_ref()
                    .map_err(Clone::clone)
            };
            library
                .and_then(|library| tone_map(library, mode, Pipeline::Fuse, false))
                .and_then(|p| {
                    p.validate_display(mode)?;
                    Ok(p.module)
                })
                .inspect_err(|error| tracing::warn!(%error,"XRS display fallback"))
                .ok()
        });
        if let Some(module) = compiled {
            return (
                wgpu::ShaderSource::Naga(std::borrow::Cow::Borrowed(module)),
                "xrs_pixel_0",
            );
        }
    }
    (
        wgpu::ShaderSource::Wgsl(DISPLAY_LIBRARY.into()),
        DISPLAY_FRAGMENTS[mode],
    )
}

#[cfg(all(test, xrg_live))]
#[test]
fn display_shader_selection_reuses_only_the_same_builtin_recipe()
-> Result<(), Box<dyn std::error::Error>> {
    if crate::optimization::setting("XRACK_XRG_POST").as_deref() != Ok("mlir")
        || authored_grade().is_some()
    {
        return Ok(());
    }
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, _) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let cache = crate::compilation::cache(&device);
    if cache.active() {
        let (first, _) = ToneMap::module(&device, Some(0));
        assert_eq!(first, ToneMap::module(&device, Some(0)).0);
        assert_ne!(first, ToneMap::module(&device, Some(1)).0);
        assert_ne!(first, ToneMap::module(&device, None).0);
    }
    Ok(())
}

#[cfg(all(test, xrg_bindings))]
#[test]
fn display_shader_selection() {
    let enabled =
        cfg!(xrg_live) && crate::optimization::setting("XRACK_XRG_POST").as_deref() == Ok("mlir");
    for (mode, manual) in DISPLAY_FRAGMENTS.iter().enumerate() {
        let (source, entry) = display_shader(Some(mode));
        assert_eq!(entry, if enabled { "xrs_pixel_0" } else { *manual });
        assert_eq!(matches!(source, wgpu::ShaderSource::Naga(_)), enabled);
        if enabled {
            let (wgpu::ShaderSource::Naga(a), wgpu::ShaderSource::Naga(b)) =
                (source, display_shader(Some(mode)).0)
            else {
                panic!("missing Naga module")
            };
            assert!(std::ptr::eq(a.as_ref(), b.as_ref()));
            #[cfg(xrg_live)]
            assert_eq!(
                a.functions
                    .iter()
                    .any(|(_, f)| f.name.as_deref() == Some("xrs_grade")),
                authored_grade().is_some()
            );
        }
    }
    assert_eq!(display_shader(None).1, "fragment_reinhard");
}

/// Immutable final viewport operation. Intermediate FXAA targets and capture
/// views must remain in the original stream.
pub(crate) struct DisplayDraw {
    #[cfg(not(target_family = "wasm"))]
    inputs: Vec<wgpu::Texture>,
    #[cfg(not(target_family = "wasm"))]
    prefix: Option<crate::rdg::FrozenScene>,
    target: wgpu::TextureView,
    #[cfg(not(target_family = "wasm"))]
    direct: bool,
    pending: Option<DisplayCommand>,
}
struct DisplayCommand {
    filters: Vec<BloomDraw>,
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    size: [u32; 2],
}
impl PostProcess {
    /// An ordinary forward view can render directly to its final target
    /// or supply the first texture of the tone map. Match actual handles.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn link_forward(&mut self, source: wgpu::Texture, scene: crate::rdg::FrozenScene) {
        let Some((target, _)) = &self.window_target else {
            return;
        };
        if let Some(draw) = &mut self.window_display {
            if draw.prefix.is_none() && draw.inputs.first() == Some(&source) {
                draw.prefix = Some(scene);
            }
        } else if target.texture() == &source {
            self.window_display = Some(DisplayDraw {
                inputs: Vec::new(),
                prefix: Some(scene),
                target: target.clone(),
                direct: true,
                pending: None,
            });
        }
    }
}
impl DisplayDraw {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn bind_packets(
        &mut self,
        start: usize,
        packets: &[crate::viewport_gpu_timing::deferred::Packet],
    ) {
        if let Some(prefix) = &mut self.prefix {
            prefix.bind_packets(start, packets);
        }
    }
    pub(crate) fn pending(&self) -> bool {
        self.pending.is_some()
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn direct(&self) -> bool {
        self.direct
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn inputs(&self) -> &[wgpu::Texture] {
        &self.inputs
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn prefix(&self) -> Option<&crate::rdg::FrozenScene> {
        self.prefix.as_ref()
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn output(&self) -> &wgpu::Texture {
        self.target.texture()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn take_filters(&mut self) -> Vec<BloomDraw> {
        self.pending
            .as_mut()
            .map_or_else(Vec::new, |p| std::mem::take(&mut p.filters))
    }
    pub(crate) fn encode(self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(cmd) = self.pending {
            for filter in cmd.filters {
                filter.encode(encoder);
            }
            ToneMap::encode(
                &cmd.pipeline,
                encoder,
                &self.target,
                cmd.size,
                &cmd.bindings,
                None,
            );
        }
    }
}

struct ToneMap {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl ToneMap {
    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        mode: Option<usize>,
        composite_alpha: bool,
        packed: bool,
    ) -> Self {
        Self::pipeline(
            device,
            format,
            composite_alpha,
            packed,
            Self::module(device, mode),
        )
    }
    fn module(device: &wgpu::Device, mode: Option<usize>) -> (wgpu::ShaderModule, &'static str) {
        let (source, entry) = display_shader(mode);
        let build = || {
            device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack 3D tone mapping"),
                source: source.clone(),
            })
        };
        #[cfg(xrg_live)]
        if let Some(index) = mode
            && matches!(source, wgpu::ShaderSource::Naga(_))
            && authored_grade().is_none()
        {
            let shader = xrack_painter::renderer::programs::ProgramCache::builtin_shader(
                device,
                "xrack.display.xrs.v1",
                index as u64,
                build,
            );
            return (shader, entry);
        }
        (build(), entry)
    }
    fn pipeline(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        composite_alpha: bool,
        packed: bool,
        (shader, fragment): (wgpu::ShaderModule, &'static str),
    ) -> Self {
        let linear_output =
            !packed && matches!(format, HDR_FORMAT | wgpu::TextureFormat::Rgba32Float);
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack 3D tone mapping"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fragment),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[
                        ("COMPOSITE_ALPHA", f64::from(u8::from(composite_alpha))),
                        ("LINEAR_OUTPUT", f64::from(u8::from(linear_output))),
                        ("PACKED_SIGNAL", f64::from(u8::from(packed))),
                    ],
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout: pipeline.get_bind_group_layout(0),
            pipeline,
        }
    }
    fn draw<'a>(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        bindings: &wgpu::BindGroup,
        _images: impl Iterator<Item = &'a wgpu::TextureView>,
        window_target: Option<&(wgpu::TextureView, bool)>,
        pending: &mut Option<DisplayDraw>,
        filters: &mut Vec<BloomDraw>,
    ) {
        if let Some((target, defer)) = window_target
            && target == ctx.target
        {
            debug_assert!(pending.is_none());
            *pending = Some(DisplayDraw {
                #[cfg(not(target_family = "wasm"))]
                inputs: _images.map(|v| v.texture().clone()).collect(),
                #[cfg(not(target_family = "wasm"))]
                prefix: None,
                #[cfg(not(target_family = "wasm"))]
                direct: false,
                target: ctx.target.clone(),
                pending: defer.then(|| DisplayCommand {
                    filters: std::mem::take(filters),
                    pipeline: self.pipeline.clone(),
                    bindings: bindings.clone(),
                    size: ctx.size,
                }),
            });
            // Timed views reserve their labels, queries and command counts
            // below. The pass body can still be sealed for the window.
            if *defer {
                return;
            }
        }
        for filter in filters.drain(..) {
            filter.encode(ctx.encoder);
        }
        let _stage = window_target.filter(|(t, _)| t == ctx.target).map(|_| {
            crate::viewport_gpu_timing::deferred::group(crate::rdg::PassKind::DisplayTransform, &[])
        });
        Self::encode(
            &self.pipeline,
            ctx.encoder,
            ctx.target,
            ctx.size,
            bindings,
            None,
        );
    }
    fn encode(
        pipeline: &wgpu::RenderPipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: [u32; 2],
        bindings: &wgpu::BindGroup,
        region: Option<(super::CaptureRegion, wgpu::Color)>,
    ) {
        let (region, clear) = region.unwrap_or((super::CaptureRegion::Full, wgpu::Color::BLACK));
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack 3D HDR resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *TRACE.get_or_init(|| std::env::var("XRACK_VIEWPORT_TRACE").as_deref() == Ok("1")) {
            let [_, _, w, h] = region.pixels(size).unwrap_or([0; 4]);
            eprintln!("display width={w} height={h}");
        }
        if region.clip(&mut pass) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

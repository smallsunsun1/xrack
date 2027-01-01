//! Reuse completed viewport images across 2D frames and canvas changes.
use std::{
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, Weak},
};

use xrack_painter::{Canvas, ErrorKind, ImageId, ImageInfo, renderer::WGPURenderer};
use xrack_runtime::{
    ElementId, GeometryTarget, Node, OwnedPropertyKey, PropertyKey, PropertyRef, PropertyValue,
    RowKey, SharedNodeIdentity,
};

use crate::transient_textures::{bytes, create_render_texture, render_bytes};

use super::{
    COLOR_FORMAT, HDR_FORMAT, attachment_view,
    bloom::BloomSettings,
    environment::SKYBOX_PROPERTIES,
    extensions::ExtensionVersions,
    item_textures::ItemTextureVersions,
    lens_flare::FlareSettings,
    progressive::ProgressiveSample,
    temporal::{TemporalHistory, TemporalSample, TemporalSettings},
};

pub(crate) const INLINE_COPY: wgpu::TextureUsages =
    wgpu::TextureUsages::COPY_SRC.union(wgpu::TextureUsages::COPY_DST);

const MAX_TEXTURES: usize = 8;
const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DISPLAY_INPUT_BYTES: u64 = 16 * 1024 * 1024;
const IDLE_FRAMES: u64 = 120;

const DISPLAY_PROPERTIES: &[&str] = &[
    "bloom-blend-mode",
    "bloom-bicubic-upscale",
    "scene-exposure",
    "scene-tone-map",
    "scene-white-point",
    "scene-brightness",
    "scene-contrast",
    "scene-saturation",
    "scene-lut",
    "scene-lut-size",
    "scene-lut-strength",
    "scene-vignette-strength",
    "scene-vignette-radius",
    "scene-vignette-color",
    "scene-sharpness",
    "scene-dithering",
    "fxaa",
    "fxaa-edge-threshold",
    "fxaa-min-threshold",
    "fxaa-subpixel",
    "fxaa-strength",
    "fxaa-search-steps",
];

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ViewSize {
    pub pixels: [u32; 2],
    pub logical: [f32; 2],
    pub scissor: Option<[f64; 4]>,
    pub format: wgpu::TextureFormat,
}

impl ViewSize {
    fn reservation(self, inline: bool) -> u64 {
        if inline {
            render_bytes(self.pixels, self.format)
        } else {
            viewport_bytes(self.pixels, self.format)
        }
    }
}

#[derive(Default)]
pub(crate) struct TextureSizeObservations {
    pending: Vec<(GeometryTarget, [u32; 2], bool)>,
    exported: Vec<GeometryTarget>,
}

impl TextureSizeObservations {
    pub fn record(&mut self, node: &Node, size: [u32; 2], exported: bool) {
        for target in node.geometry_targets() {
            if !target
                .resolve()
                .is_some_and(|handle| handle.observes_scene_texture_size())
            {
                continue;
            }
            if let Some(entry) = self.pending.iter_mut().find(|entry| &entry.0 == target) {
                entry.1 = size;
                entry.2 = exported;
            } else {
                self.pending.push((target.clone(), size, exported));
            }
        }
    }

    pub fn finish_frame(&mut self, succeeded: bool) -> bool {
        if !succeeded {
            self.pending.clear();
            return false;
        }
        let mut changed = false;
        // Named output preparation runs for the whole frame, even when the
        // main paint is clipped or retained. A producer can lose its last reader.
        self.exported.retain(
            |old| match self.pending.iter().find(|entry| &entry.0 == old) {
                Some((_, _, exported)) => *exported,
                None => {
                    changed |= old
                        .resolve()
                        .is_some_and(|handle| handle.publish_scene_texture_size([0; 2]));
                    false
                }
            },
        );
        for (target, extent, exported) in self.pending.drain(..) {
            let Some(handle) = target.resolve() else {
                continue;
            };
            changed |= handle.publish_scene_texture_size(extent);
            if exported && !self.exported.contains(&target) {
                self.exported.push(target);
            }
        }
        changed
    }
}

pub(super) fn viewport_bytes(size: [u32; 2], format: wgpu::TextureFormat) -> u64 {
    // Reserve space for a display resolve, while allocating it only on demand.
    render_bytes(size, format)
        + if format == COLOR_FORMAT {
            0
        } else {
            bytes(size)
        }
}

pub(crate) fn viewport_format(device: &wgpu::Device, node: &Node) -> wgpu::TextureFormat {
    let format = match node.text("render-format") {
        Some("rgba16f") => HDR_FORMAT,
        Some("rgba32f") => wgpu::TextureFormat::Rgba32Float,
        _ => return COLOR_FORMAT,
    };
    let features = format.guaranteed_format_features(device.features());
    if features
        .allowed_usages
        .contains(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING)
        && features
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
    {
        format
    } else {
        COLOR_FORMAT
    }
}

#[derive(PartialEq)]
pub(crate) struct ViewInputs {
    /// Direct views include the target origin and window extent. An inline
    /// copy cannot be sampled as an ordinary offscreen color attachment.
    pub inline: Option<([u32; 2], [u32; 2])>,
    pub fps: u32,
    pub reflections: Vec<(super::reflection_capture::ProbeKey, u64)>,
    pub items: ItemTextureVersions,
    pub extensions: ExtensionVersions,
    /// A change of automatic camera is a cut, even when the camera string stays empty.
    pub automatic_camera: Option<(u32, Option<usize>)>,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Sampling {
    progressive: u8,
    temporal: Option<TemporalSettings>,
    feedback: bool,
    animate_feedback: bool,
}

impl Sampling {
    pub(crate) fn from_node(node: &Node) -> Self {
        if super::material_debug::MaterialDebug::from_node(node).active() {
            return Self::default();
        }
        let progressive = match node.int("progressive-aa") {
            Some(samples @ (2 | 4 | 8)) => samples as u8,
            _ => 0,
        };
        let temporal = if node.boolean("temporal-aa", false)
            && !super::multisampling::SampleCount::requested(node).multisampled()
        {
            let strength = node
                .float("temporal-aa-strength")
                .unwrap_or(0.3)
                .clamp(0.0, 1.0);
            (strength > 0.0).then(|| TemporalSettings {
                strength,
                motion_vectors: node.boolean("depth-test", true)
                    && node.text("temporal-aa-mode") == Some("motion-vectors"),
            })
        } else {
            None
        };
        Self {
            progressive: if temporal.is_some_and(|settings| settings.motion_vectors) {
                0
            } else {
                progressive
            },
            temporal,
            feedback: false,
            animate_feedback: false,
        }
    }

    pub(crate) fn with_feedback(mut self, active: bool, animate: bool) -> Self {
        self.feedback = active;
        self.animate_feedback = active && animate;
        self
    }

    pub(crate) fn is_active(self) -> bool {
        self.progressive != 0 || self.temporal.is_some()
    }

    pub(crate) fn retains_display(self, node: &Node) -> bool {
        !self.is_active()
            && !self.feedback
            && node.boolean("cache-rendering", false)
            && (node.boolean("lens-flare", false)
                || DISPLAY_PROPERTIES
                    .iter()
                    .any(|name| node.properties.contains_key(*name)))
    }
}

pub(crate) enum AaSample {
    Progressive(ProgressiveSample),
    Temporal(TemporalSample),
}

impl AaSample {
    pub(super) fn clip_offset(&self, [width, height]: [u32; 2]) -> [f32; 2] {
        let [x, y] = match self {
            Self::Progressive(sample) => sample.offset,
            Self::Temporal(sample) => sample.offset,
        };
        [2.0 * x / width as f32, -2.0 * y / height as f32]
    }
}

/// A completed color target and the lifetime used by retained GPU readers.
#[derive(Clone)]
pub(crate) struct ViewOutput {
    pub texture: wgpu::Texture,
    pub revision: u64,
    pub readers: Weak<()>,
    attachment: wgpu::TextureView,
}

impl ViewOutput {
    pub(crate) fn transfer_inline(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        window: &wgpu::Texture,
        [x, y]: [u32; 2],
        restore: bool,
    ) {
        let mut area = window.as_image_copy();
        area.origin = wgpu::Origin3d { x, y, z: 0 };
        let cache = self.texture.as_image_copy();
        let (source, destination) = if restore {
            (cache, area)
        } else {
            (area, cache)
        };
        encoder.copy_texture_to_texture(source, destination, self.texture.size());
    }

    pub fn transient(texture: wgpu::Texture) -> Self {
        let attachment = color_attachment(&texture);
        Self {
            texture,
            revision: 0,
            readers: Weak::new(),
            attachment,
        }
    }

    pub fn attachment(&self) -> &wgpu::TextureView {
        &self.attachment
    }
}

fn color_attachment(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(texture.format().add_srgb_suffix()),
        ..Default::default()
    })
}

/// The actual inputs of the final color pass. Source views are pinned until this
/// frame is evicted, so passes from other viewports may safely reuse their pools.
pub(crate) struct DisplayFrame {
    pub color: wgpu::TextureView,
    pub glow: Option<wgpu::TextureView>,
    pub(super) flare: Option<DisplayFlare>,
    pub hdr: bool,
    pub composite_alpha: bool,
}

pub(super) struct DisplayFlare {
    pub settings: FlareSettings,
    pub highlights: wgpu::TextureView,
    pub color: wgpu::TextureView,
}

impl DisplayFrame {
    fn bytes(&self) -> u64 {
        self.views()
            .map(|view| {
                let texture = view.texture();
                render_bytes([texture.width(), texture.height()], texture.format())
            })
            .sum()
    }

    pub fn views(&self) -> impl Iterator<Item = &wgpu::TextureView> {
        std::iter::once(&self.color)
            .chain(self.glow.as_ref())
            .chain(self.flare.iter().flat_map(|flare| {
                [&flare.color].into_iter().chain(
                    (self.glow.as_ref() != Some(&flare.highlights)).then_some(&flare.highlights),
                )
            }))
    }
}

pub(crate) enum ViewTexture {
    Ready(ViewOutput),
    Reprocess(ViewOutput, Rc<DisplayFrame>),
    Render {
        output: ViewOutput,
        sample: Option<AaSample>,
        needs_redraw: bool,
    },
}

struct Progress {
    next: u8,
    history: Option<wgpu::TextureView>,
}

struct Display {
    texture: wgpu::Texture,
    revision: Option<u64>,
    pending: bool,
}

struct Entry {
    path: Vec<usize>,
    generation: u64,
    size: ViewSize,
    node: SharedNodeIdentity,
    settings: Vec<(OwnedPropertyKey, PropertyValue)>,
    inputs: ViewInputs,
    attachment: wgpu::TextureView,
    display: Option<Display>,
    display_frame: Option<Rc<DisplayFrame>>,
    readers: Arc<()>,
    revision: u64,
    frame: u64,
    committed: bool,
    sampled_at: Option<web_time::Instant>,
    scope: [Option<RowKey>; 2],
    viewport_id: Option<ElementId>,
    sampling: Sampling,
    progress: Option<Progress>,
    temporal: TemporalHistory,
    needs_redraw: bool,
    temporal_samples: u8,
}

fn next_sample(
    last: web_time::Instant,
    fps: u32,
    now: web_time::Instant,
) -> Option<web_time::Instant> {
    let period = std::time::Duration::from_nanos(1_000_000_000u64.checked_div(u64::from(fps))?);
    let until = last + period;
    (now < until).then_some(until)
}

impl Entry {
    fn same_viewport(&self, node: &Node) -> bool {
        self.viewport_id.as_ref().map(ElementId::as_str) == node.element_id()
    }

    fn matches(&self, node: &Node, size: ViewSize, inputs: &ViewInputs) -> bool {
        if self.size != size
            || self.inputs != *inputs
            || (self.sampling.temporal.is_some()
                || self.sampling.feedback
                || inputs.inline.is_some()
                || inputs.fps > 0
                || !inputs.extensions.is_empty())
                && !self.same_viewport(node)
        {
            return false;
        }
        if self.node.matches(node) {
            return true;
        }
        same_settings(&self.settings, node)
    }

    fn defer_motion(&self, node: &Node, now: web_time::Instant) -> Option<web_time::Instant> {
        let until = next_sample(self.sampled_at?, self.inputs.fps, now)?;
        if self.node.matches(node) {
            return None;
        }
        // Only coalesce motion. New resources, effects, raster extents,
        // identity and camera cuts must be visible immediately.
        let mut changed = false;
        let mut current = scene_settings(node);
        for (name, old) in &self.settings {
            let (key, new) = current.next()?;
            if name.borrowed() != key {
                return None;
            }
            if !same_value(old, new) {
                if !matches!(
                    key.name(),
                    "model"
                        | "camera-yaw"
                        | "camera-pitch"
                        | "camera-distance"
                        | "camera-target-x"
                        | "camera-target-y"
                        | "camera-target-z"
                        | "particle-time"
                ) {
                    return None;
                }
                changed = true;
            }
        }
        (changed && current.next().is_none()).then_some(until)
    }

    fn output(&self) -> ViewOutput {
        ViewOutput {
            texture: self.attachment.texture().clone(),
            revision: self.revision,
            readers: Arc::downgrade(&self.readers),
            attachment: self.attachment.clone(),
        }
    }

    fn matches_display_inputs(&self, node: &Node, size: ViewSize, inputs: &ViewInputs) -> bool {
        if self.size != size
            || self.inputs != *inputs
            || !inputs.extensions.is_empty() && !self.same_viewport(node)
            // An explicit tone curve also enables the HDR raster target.
            || self.settings.iter().any(|(name, _)| name.name()=="scene-tone-map")
                != node.properties.contains_key("scene-tone-map")
        {
            return false;
        }
        let reuses_flare = self
            .display_frame
            .as_ref()
            .is_some_and(|frame| frame.flare.is_some())
            && FlareSettings::from_node(node).is_some();
        let reuses_bloom = self
            .display_frame
            .as_ref()
            .is_some_and(|frame| frame.glow.is_some())
            && BloomSettings::from_node(node).is_some();
        let upstream = |name: &str| {
            !DISPLAY_PROPERTIES.contains(&name)
                && !(reuses_flare && FlareSettings::REPROCESS_PROPERTIES.contains(&name))
                && !(reuses_bloom && name == "bloom-strength")
        };
        let mut current = scene_settings(node).filter(|(name, _)| upstream(name.name()));
        self.settings
            .iter()
            .filter(|(name, _)| upstream(name.name()))
            .all(|(name, old)| {
                current
                    .next()
                    .is_some_and(|(next, new)| name.borrowed() == next && same_value(old, new))
            })
            && current.next().is_none()
    }

    fn begin_output(
        &mut self,
        device: &wgpu::Device,
        (allocations, revision): (&mut u64, &mut u64),
        aliases_input: bool,
    ) {
        // Sliced probes and retained inputs can still read the old output.
        if aliases_input || Arc::strong_count(&self.readers) > 1 {
            *allocations = allocations.saturating_add(1);
            self.attachment = viewport_attachment(device, self.size, self.inputs.inline.is_some());
            self.readers = Arc::new(());
        }
        *revision = revision.wrapping_add(1).max(1);
        self.revision = *revision;
        self.committed = false;
    }

    fn render(
        &mut self,
        device: &wgpu::Device,
        stable: bool,
        (allocations, revision): (&mut u64, &mut u64),
    ) -> ViewTexture {
        self.display_frame = None;
        self.begin_output(device, (allocations, revision), false);
        let sample = if let Some(progress) = self.progress.as_mut().filter(|_| stable) {
            // A stationary scene can start accumulating independent jitter samples.
            self.temporal = TemporalHistory::default();
            let history = progress.history.get_or_insert_with(|| {
                attachment_view(
                    device,
                    self.size.pixels,
                    HDR_FORMAT,
                    1,
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    "XRack progressive 3D AA history",
                )
            });
            let sample =
                ProgressiveSample::new(history.clone(), progress.next, self.sampling.progressive);
            progress.next += 1;
            self.needs_redraw = progress.next < self.sampling.progressive;
            Some(AaSample::Progressive(sample))
        } else {
            let sample = self.sampling.temporal.map(|settings| {
                self.temporal_samples += 1;
                AaSample::Temporal(self.temporal.sample(device, self.size.pixels, settings))
            });
            // Reprojection converges over a balanced eight-position sequence.
            self.needs_redraw = self.sampling.temporal.is_some_and(|settings| {
                self.temporal_samples < if settings.motion_vectors { 8 } else { 2 }
            }) || !stable && self.progress.is_some();
            sample
        };
        ViewTexture::Render {
            output: self.output(),
            sample,
            needs_redraw: self.needs_redraw,
        }
    }

    fn preserves_temporal_history(
        &self,
        node: &Node,
        size: ViewSize,
        inputs: &ViewInputs,
        sampling: Sampling,
    ) -> bool {
        sampling.temporal.is_some()
            // The guide tests depth without producing depth or motion vectors.
            && !node.boolean("scene-grid", false)
            && self.sampling == sampling
            && self.size == size
            && self.same_viewport(node)
            && self.inputs == *inputs
            && [
                "camera",
                "auto-camera",
                "layer-mask",
                "environment",
                "environment-sky",
                "environment-skybox",
                "environment-yaw",
                "environment-pitch",
                "environment-roll",
                "environment-horizon",
                "environment-intensity",
                "scene-hdr",
                "scene-background",
                "render-extensions",
                "render-models",
                "render-extension-revision",
                "scene-grid",
                "scene-color-capture",
                "scene-depth-capture",
                "input-capture",
                "section-normal",
                "section-point",
                "section-planes",
                "section-cap-color",
                "particle-emitters",
                "particle-time",
                "particle-affectors",
                "particle-budget",
            ]
            .iter()
            .chain(SKYBOX_PROPERTIES.iter())
            .all(|name| {
                self.settings
                    .iter()
                    .find(|(key, _)| key.name()==*name)
                    .map(|(_, value)| value.as_ref())
                    == scene_settings(node)
                        .find(|(key, _)| key.name()==*name)
                        .map(|(_, value)| value)
            })
    }
}

// AOT and interpreted bindings can rebuild a view on every HUD edit.
// Ignore composition-only inputs for admission. Entry::matches additionally
// checks live resource versions before allowing any pixel reuse.
struct Observation {
    path: Vec<usize>,
    generation: u64,
    scope: [Option<RowKey>; 2],
    size: ViewSize,
    node: SharedNodeIdentity,
    settings: Vec<(OwnedPropertyKey, PropertyValue)>,
    frame: u64,
    repeats: u8,
    admission: Admission,
}

// Stable bindings can still miss because a capture or external texture
// changes every frame. Sample the real lookup result before allocating
// repeatedly. Explicit caching and scheduled views bypass this policy.
#[derive(Default)]
struct Admission {
    misses: u8,
    skip: u8,
    pending: Option<bool>,
}

impl Admission {
    fn finish(&mut self, submitted: bool) {
        let pending = self.pending.take();
        if !submitted {
            return;
        }
        self.skip = self.skip.saturating_sub(1);
        match pending {
            Some(true) => {
                self.misses = 0;
                self.skip = 0;
            }
            Some(false) => {
                self.misses = self.misses.saturating_add(1).min(5);
                if self.misses > 1 {
                    self.skip = 1 << (self.misses - 1);
                }
            }
            None => {}
        }
    }
}

#[derive(Default)]
pub(crate) struct ViewportTextures {
    observations: VecDeque<Observation>,
    frame_time: Option<web_time::Instant>,
    pub(crate) deadline: Option<web_time::Instant>,
    /// Optional allocations may yield to active scene resources.
    pub(crate) automatic_limit: Option<u64>,
    entries: VecDeque<Entry>,
    canvas_images: Vec<(wgpu::Texture, ImageId)>,
    frame: u64,
    pub allocations: u64,
    revision: u64,
}

impl ViewportTextures {
    #[expect(
        clippy::mutable_key_type,
        reason = "wgpu hashes texture handles by stable identity"
    )]
    pub(crate) fn cached_texture_bytes(&self) -> u64 {
        let mut textures = std::collections::HashSet::new();
        for entry in &self.entries {
            let mut visit = |texture: &wgpu::Texture| {
                textures.insert(texture.clone());
            };
            visit(entry.attachment.texture());
            if let Some(display) = &entry.display {
                visit(&display.texture);
            }
            if let Some(frame) = &entry.display_frame {
                for view in frame.views() {
                    visit(view.texture());
                }
            }
            if let Some(history) = entry
                .progress
                .as_ref()
                .and_then(|progress| progress.history.as_ref())
            {
                visit(history.texture());
            }
            entry.temporal.visit_cached_textures(visit);
        }
        textures
            .iter()
            .map(super::resource_statistics::texture_bytes)
            .sum()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn trim_idle(&mut self, limit: u64) -> u64 {
        let mut bytes = self.cached_texture_bytes();
        while bytes > limit {
            let Some(idx) = self.entries.iter().rposition(|e| {
                e.frame != self.frame
                    && e.committed
                    && !e.needs_redraw
                    && !e.sampling.is_active()
                    && !e.sampling.feedback
                    && e.progress.is_none()
                    && Arc::strong_count(&e.readers) == 1
            }) else {
                break;
            };
            self.entries.remove(idx);
            bytes = self.cached_texture_bytes();
        }
        bytes
    }
    pub(crate) fn admit_stable(
        &mut self,
        node: &Node,
        owner: super::effect_history::Owner<'_>,
        size: ViewSize,
        inline: bool,
    ) -> bool {
        if node.properties.contains_key("cache-rendering")
            || size.reservation(inline) > self.automatic_limit.unwrap_or(MAX_BYTES).min(MAX_BYTES)
            || u64::from(size.pixels[0]) * u64::from(size.pixels[1]) < 4096
        {
            return false;
        }
        let frame = self.frame;
        let history = &mut self.observations;
        if let Some(old) = history.iter_mut().find(|e| {
            e.generation == owner.generation && e.path == owner.path && e.scope == owner.scope
        }) {
            if old.frame != frame {
                let same = old.node.matches(node) || same_settings(&old.settings, node);
                let stable = old.frame.wrapping_add(1) == frame && old.size == size && same;
                if !same {
                    old.settings.clear();
                    old.settings.extend(save_settings(node));
                }
                old.repeats = if stable {
                    old.repeats.saturating_add(1)
                } else {
                    0
                };
                old.frame = frame;
                old.node = node.snapshot_identity();
                old.size = size;
            }
            if old.repeats < 2 || old.admission.skip != 0 {
                return false;
            }
            return self.automatic_limit.is_none_or(|limit| {
                let active: u64 = self
                    .entries
                    .iter()
                    .filter(|e| e.frame == frame)
                    .map(|e| e.size.reservation(e.inputs.inline.is_some()))
                    .sum();
                size.reservation(inline) <= limit.saturating_sub(active)
            });
        }
        if history.len() >= MAX_TEXTURES {
            return false;
        }
        history.push_back(Observation {
            path: owner.path.to_vec(),
            generation: owner.generation,
            scope: owner.scope,
            size,
            node: node.snapshot_identity(),
            settings: save_settings(node).collect(),
            frame,
            repeats: 0,
            admission: Admission::default(),
        });
        false
    }

    pub(crate) fn begin_frame(&mut self) {
        self.deadline = None;
        self.frame_time = None;
        self.observations.retain(|e| e.frame == self.frame);
        self.frame = self.frame.wrapping_add(1);
        self.entries
            .retain(|entry| self.frame.wrapping_sub(entry.frame) <= IDLE_FRAMES);
    }

    pub(crate) fn reset_canvas(&mut self) {
        self.canvas_images.clear();
    }

    pub(crate) fn canvas_image(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        texture: wgpu::Texture,
        info: ImageInfo,
    ) -> Result<ImageId, ErrorKind> {
        if let Some((_, image)) = self
            .canvas_images
            .iter()
            .find(|(source, _)| *source == texture)
        {
            return Ok(*image);
        }
        // Keep the image registered while its viewport is resident so the painter
        // can reuse the texture view and bind group across window frames.
        let image = canvas.create_image_from_native_texture(texture.clone(), info)?;
        self.canvas_images.push((texture, image));
        Ok(image)
    }

    pub(crate) fn finish_canvas_frame(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        self.canvas_images.retain(|(source, image)| {
            let retained = self.entries.iter().any(|entry| {
                entry.attachment.texture() == source
                    || entry
                        .display
                        .as_ref()
                        .is_some_and(|display| &display.texture == source)
            });
            if !retained {
                canvas.delete_image(*image);
            }
            retained
        });
    }

    pub(crate) fn observe_cache(
        &mut self,
        owner: super::effect_history::Owner<'_>,
        result: Option<&ViewTexture>,
    ) {
        if let Some(observation) = self.observations.iter_mut().find(|o| {
            o.path == owner.path && o.generation == owner.generation && o.scope == owner.scope
        }) {
            observation.admission.pending = Some(matches!(result, Some(ViewTexture::Ready(_))));
        }
    }

    pub(crate) fn finish_frame(&mut self, submitted: bool) {
        for o in &mut self.observations {
            o.admission.finish(submitted);
        }
        if submitted {
            for entry in &mut self.entries {
                entry.committed = true;
                if !entry.needs_redraw {
                    entry.progress = None;
                }
            }
        } else {
            self.deadline = None;
            self.entries.retain(|entry| entry.committed);
        }
        for display in self
            .entries
            .iter_mut()
            .filter_map(|entry| entry.display.as_mut())
        {
            if std::mem::take(&mut display.pending) && !submitted {
                display.revision = None;
            }
        }
    }

    pub(crate) fn display_target(
        &mut self,
        device: &wgpu::Device,
        source: &wgpu::Texture,
    ) -> Option<(wgpu::Texture, bool)> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.attachment.texture() == source)?;
        let display = entry.display.get_or_insert_with(|| Display {
            texture: create_render_texture(
                device,
                entry.size.pixels,
                wgpu::TextureFormat::Rgba8Unorm,
                "XRack viewport display",
            ),
            revision: None,
            pending: false,
        });
        let refresh = display.revision != Some(entry.revision);
        if refresh {
            display.revision = Some(entry.revision);
            display.pending = true;
        }
        Some((display.texture.clone(), refresh))
    }

    pub(crate) fn keep_display_frame(&mut self, output: &ViewOutput, frame: Rc<DisplayFrame>) {
        let bytes = frame.bytes();
        let Some(index) = self.entries.iter().position(|entry| {
            entry.revision == output.revision && entry.attachment.texture() == &output.texture
        }) else {
            return;
        };
        if bytes > MAX_DISPLAY_INPUT_BYTES {
            self.entries[index].display_frame = None;
            return;
        }
        let mut resident: u64 = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(slot, entry)| {
                (slot != index).then(|| {
                    entry
                        .display_frame
                        .as_ref()
                        .map_or(0, |frame| frame.bytes())
                })
            })
            .sum();
        for (slot, entry) in self.entries.iter_mut().enumerate().rev() {
            if resident + bytes <= MAX_DISPLAY_INPUT_BYTES {
                break;
            }
            if slot != index
                && let Some(frame) = entry.display_frame.take()
            {
                resident -= frame.bytes();
            }
        }
        self.entries[index].display_frame = Some(frame);
    }

    pub(crate) fn clear_disabled_temporal(
        &mut self,
        (path, generation, scope): (&[usize], u64, [Option<RowKey>; 2]),
        sampling: Sampling,
    ) {
        if sampling.temporal.is_none() {
            self.entries.retain(|entry| {
                entry.sampling.temporal.is_none()
                    || entry.generation != generation
                    || entry.path != path
                    || entry.scope != scope
            });
        }
    }

    pub(crate) fn get(
        &mut self,
        device: &wgpu::Device,
        node: &Node,
        (path, generation, scope): (&[usize], u64, [Option<RowKey>; 2]),
        size: ViewSize,
        inputs: ViewInputs,
        (sampling, extension_redraw): (Sampling, bool),
    ) -> Option<ViewTexture> {
        let required = size.reservation(inputs.inline.is_some());
        if required > MAX_BYTES {
            return None;
        }
        let same_owner = |entry: &Entry| {
            entry.path == path && entry.generation == generation && entry.scope == scope
        };
        // Extensions can use the viewport identity and prepare per-view resources.
        let shareable = inputs.extensions.is_empty() && inputs.fps == 0 && inputs.inline.is_none();
        let now =
            (inputs.fps > 0).then(|| *self.frame_time.get_or_insert_with(web_time::Instant::now));
        if let Some(now) = now
            && !extension_redraw
            && inputs.extensions.permits_motion_cache()
            && let Some(entry) = self.entries.iter_mut().find(|e| {
                same_owner(e)
                    && e.same_viewport(node)
                    && e.committed
                    && !e.needs_redraw
                    && e.frame != self.frame
                    && e.size == size
                    && e.inputs == inputs
                    && e.sampling == sampling
            })
            && let Some(until) = entry.defer_motion(node, now)
        {
            // Keep the published input signature. A skipped transform is
            // never acknowledged as rendered, even if this was the last edit.
            self.deadline = Some(self.deadline.map_or(until, |old| old.min(until)));
            entry.frame = self.frame;
            return Some(ViewTexture::Ready(entry.output()));
        }
        let index = self.entries.iter().position(|entry| {
            entry.sampling == sampling
                && (shareable
                    && sampling.temporal.is_none()
                    && !sampling.feedback
                    && entry.committed
                    && !entry.needs_redraw
                    || same_owner(entry) && (entry.committed || entry.frame == self.frame))
                && entry.matches(node, size, &inputs)
        });
        if let Some(mut entry) = index.and_then(|index| self.entries.remove(index)) {
            let next_frame = entry.frame != self.frame;
            let restart = extension_redraw && next_frame;
            let solve_next_sample =
                (entry.needs_redraw || sampling.animate_feedback || restart) && next_frame;
            entry.frame = self.frame;
            entry.node = node.snapshot_identity();
            let result = if solve_next_sample {
                if restart {
                    entry.temporal = TemporalHistory::default();
                    entry.temporal_samples = 0;
                    if sampling.progressive != 0 {
                        let history = entry.progress.take().and_then(|progress| progress.history);
                        entry.progress = Some(Progress { next: 0, history });
                    }
                }
                entry.render(
                    device,
                    !restart,
                    (&mut self.allocations, &mut self.revision),
                )
            } else {
                ViewTexture::Ready(entry.output())
            };
            self.entries.push_front(entry);
            return Some(result);
        }

        if !extension_redraw
            && sampling.retains_display(node)
            && let Some(index) = self.entries.iter().position(|entry| {
                entry.committed
                    && !entry.needs_redraw
                    && entry.frame != self.frame
                    && same_owner(entry)
                    && entry.sampling == sampling
                    && entry.display_frame.is_some()
                    && entry.matches_display_inputs(node, size, &inputs)
            })
            && let Some(mut entry) = self.entries.remove(index)
            && let Some(frame) = entry.display_frame.clone()
        {
            entry.frame = self.frame;
            entry.node = node.snapshot_identity();
            entry.settings = save_settings(node).collect();
            let aliases_input = frame.color.texture() == entry.attachment.texture();
            entry.begin_output(
                device,
                (&mut self.allocations, &mut self.revision),
                aliases_input,
            );
            let output = entry.output();
            self.entries.push_front(entry);
            return Some(ViewTexture::Reprocess(output, frame));
        }

        // Earlier frames are ordered on the same queue. A texture still
        // referenced in this frame must stay intact until composition.
        let index = self.entries.iter().position(|entry| {
            entry.frame != self.frame
                && same_owner(entry)
                && entry.size.pixels == size.pixels
                && entry.size.format == size.format
                && entry.inputs.inline.is_some() == inputs.inline.is_some()
        });
        let recycled = index.and_then(|index| self.entries.remove(index));
        if sampling.is_active() {
            // A resized view starts a new sequence. Release its previous
            // history before admitting the new resolution.
            self.entries.retain(|entry| {
                !entry.sampling.is_active() || entry.frame == self.frame || !same_owner(entry)
            });
        }
        // The color budget also bounds history. Each viewport holds at
        // most two RGBA16F textures and two R32Uint identity maps.
        let mut resident: u64 = self
            .entries
            .iter()
            .map(|entry| entry.size.reservation(entry.inputs.inline.is_some()))
            .sum();
        while self.entries.len() >= MAX_TEXTURES || resident + required > MAX_BYTES {
            // Keep sampling viewports painted in consecutive frames
            // resident so a busy window cannot repeatedly restart convergence.
            let index = self.entries.iter().rposition(|entry| {
                entry.frame != self.frame
                    && (!entry.sampling.is_active() || entry.frame.wrapping_add(1) != self.frame)
            })?;
            let evicted = self.entries.remove(index)?;
            resident -= evicted.size.reservation(evicted.inputs.inline.is_some());
        }
        let (attachment, display, readers, history, temporal) = if let Some(entry) = recycled {
            let keep_history = !extension_redraw
                && entry.preserves_temporal_history(node, size, &inputs, sampling);
            (
                entry.attachment,
                entry.display,
                entry.readers,
                entry
                    .progress
                    .filter(|_| sampling.temporal.is_none())
                    .and_then(|progress| progress.history),
                if keep_history {
                    entry.temporal
                } else {
                    TemporalHistory::default()
                },
            )
        } else {
            self.allocations = self.allocations.saturating_add(1);
            (
                viewport_attachment(device, size, inputs.inline.is_some()),
                None,
                Arc::new(()),
                None,
                TemporalHistory::default(),
            )
        };
        let mut entry = Entry {
            path: path.to_vec(),
            generation,
            size,
            node: node.snapshot_identity(),
            settings: save_settings(node).collect(),
            inputs,
            attachment,
            display,
            display_frame: None,
            readers,
            revision: 0,
            frame: self.frame,
            committed: false,
            sampled_at: now,
            scope,
            // Temporal samples belong to a named viewport even when the view
            // has no extensions. Keep the interpreter's owned ID as well.
            viewport_id: if sampling.temporal.is_some() || sampling.feedback || !shareable {
                ElementId::of(node)
            } else {
                None
            },
            sampling,
            progress: (sampling.progressive != 0).then_some(Progress { next: 0, history }),
            temporal,
            needs_redraw: false,
            temporal_samples: 0,
        };
        let result = entry.render(device, false, (&mut self.allocations, &mut self.revision));
        self.entries.push_front(entry);
        Some(result)
    }
}

fn viewport_attachment(device: &wgpu::Device, size: ViewSize, inline: bool) -> wgpu::TextureView {
    if inline {
        return device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("XRack retained window rectangle"),
                size: wgpu::Extent3d {
                    width: size.pixels[0],
                    height: size.pixels[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: size.format,
                usage: INLINE_COPY | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
    }
    color_attachment(&create_render_texture(
        device,
        size.pixels,
        size.format,
        "XRack retained 3D viewport",
    ))
}

pub(crate) fn automatic_camera(node: &Node) -> Option<(u32, Option<usize>)> {
    if node.boolean("auto-camera", false)
        && node.text("camera").is_none_or(str::is_empty)
        && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = node.properties.get("model")
    {
        model.automatic_camera_source()
    } else {
        None
    }
}

fn same_settings(saved: &[(OwnedPropertyKey, PropertyValue)], node: &Node) -> bool {
    let mut settings = scene_settings(node);
    saved.iter().all(|(name, value)| {
        settings.next().is_some_and(|(other_name, other_value)| {
            name.borrowed() == other_name && same_value(value, other_value)
        })
    }) && settings.next().is_none()
}

fn save_settings(node: &Node) -> impl Iterator<Item = (OwnedPropertyKey, PropertyValue)> {
    scene_settings(node).map(|(key, value)| (key.owned(), value.to_input()))
}

fn scene_settings(node: &Node) -> impl Iterator<Item = (PropertyKey<'_>, PropertyRef<'_>)> {
    let has_emitters = super::particles::has_active_emitters(node);
    node.properties.entries().filter_map(move |(key, value)| {
        let name = key.name();
        // Layout extent is part of ViewSize. Other 2D properties apply during composition.
        (!matches!(
            name,
            "cache-rendering"
                | "render-fps"
                | "render-stats-revision"
                | "scissor-rect" // Normalized bounds are part of ViewSize.
                | "preload-model"
                | "preload-meshes"
                | "preload-textures"
                | "render-mode"
                | "texture-input"
                | "texture-source"
                | "texture-only"
                | "texture-mipmaps"
                | "x"
                | "y"
                | "z"
                | "width"
                | "height"
                | "opacity"
                | "visible"
                | "enabled"
                | "clip"
                | "transform"
                | "transform-origin-x"
                | "transform-origin-y"
                | "scale-x"
                | "scale-y"
                | "rotation"
        ) && (has_emitters
            || (name != "particle-instance-models"
                && !super::particles::PARTICLE_INPUTS.contains(&name))))
        .then_some((key, value))
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

fn same_value(a: &PropertyValue, b: PropertyRef<'_>) -> bool {
    match (a.as_ref(), b) {
        // The compiler and interpreter already share immutable model projections.
        // Keep a bounded lookup even when animated scenes hold thousands of objects.
        (PropertyRef::SceneObjects(a), PropertyRef::SceneObjects(b)) => Arc::ptr_eq(a, b),
        _ => a.as_ref() == b,
    }
}

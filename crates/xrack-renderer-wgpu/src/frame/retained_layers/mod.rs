mod atlas;
mod batches;
mod capture;
mod masks;
mod opacity;
mod reuse;
mod surfaces;
mod tiles;

use capture::capture_bytes;
pub(crate) use opacity::passive_content;
use opacity::{idle_button, opacity_bounds, opacity_tile_fits};
use reuse::{can_crop_sampled_layer, sampled_clip_regions};
pub(crate) use reuse::{device_bounds, logical_bounds};
use surfaces::transient_opacity_bounds;

use crate::{
    Canvas, Color, LayoutNode, Node, Paint, PaintFrame, Palette, Path, Point, Rect, Renderer,
    WGPURenderer, append_rect, canvas_transform,
    display_list::{DisplayList, batch_order, contains_rect},
    has_device_scale, image, shadow, vector_masks,
};
use std::{
    cell::{Cell, OnceCell},
    collections::{BTreeMap, HashMap, HashSet},
    rc::{Rc, Weak},
};
use xrack_layout::item::{ButtonStyle, ContainerPaint, ItemPaint, ItemRef, paint as item_paint};
use xrack_layout::{PaintPath, RoundedClip};
use xrack_painter::{Atlas, FillRule, ImageFlags, ImageId, ImageInfo, PixelFormat, RenderTarget};
use xrack_runtime::{PaintComparison, SceneIndex, SceneNodeId};

const MAX_LAYERS: usize = 64;
const IDLE_CONTROL_LAYER_GRACE: u64 = 8;
const HINTED_LAYER_LIFETIME: u64 = 240;
const HINTED_LAYER_VARIANTS: usize = 3;
const MAX_HINTED_LAYER_HISTORY: usize = 12;

const MAX_SHADOW_MASKS: usize = 24;
const MAX_NEW_SHADOW_MASKS: usize = 4;
const SHADOW_MASK_LIFETIME: u64 = 60;
const MAX_OPACITY_ATLAS_EDGE: u32 = 1536;
pub(crate) const MAX_OPACITY_GROUP_BATCH: usize = 1024;
const MIN_OPACITY_GROUP_BATCH: usize = 16;
const OPACITY_ATLAS_LIFETIME: u64 = 60;
const MAX_SHARED_OPACITY_TILES: usize = 32;
const MIN_WINDOW_ATLAS_EDGE: u32 = 512;
const MAX_WINDOW_ATLAS_EDGE: u32 = 1024;

#[derive(Clone, Copy, Debug, Default)]
pub struct LayerStats {
    pub rasterized: u64,
    pub reused: u64,
    pub direct: u64,
}

struct Layer {
    page: Weak<(Node, LayoutNode)>,
    raster: Raster,
    bounds: Rect,
    scale: f32,
    palette: Palette,
}

struct OpacityLayer {
    node: Box<Node>,
    captured_layout: Box<LayoutNode>,
    exact_placement: Option<ExactLayerPlacement>,
    capture_clip: Rect,
    full_coverage: bool,
    image: Rc<OpacityImage>,
    raster_bounds: Rect,
    resample_origin: Option<Point>,
    sampled_clips: Option<Box<[Rect]>>,
    scale: f32,
    palette: Palette,
    in_layout: bool,
    surface_only: bool,
    idle_controls: Vec<Box<[usize]>>,
    used: bool,
    last_frame: u64,
    recaptured_at_new_phase: bool,
}

/// An exact layout comparison already made against an immutable frame.
struct ExactLayerPlacement {
    frame: Weak<LayoutNode>,
    item: *const LayoutNode,
}

impl ExactLayerPlacement {
    fn new(frame: &Rc<LayoutNode>, path: &[usize], item: &LayoutNode) -> Option<Self> {
        // A temporary layout built by a painter is not pinned by the frame.
        std::ptr::eq(frame.at_path(path)?, item).then(|| Self {
            frame: Rc::downgrade(frame),
            item,
        })
    }

    fn matches(&self, frame: &Rc<LayoutNode>, item: &LayoutNode) -> bool {
        // Both pointers are used only for identity. The weak owner prevents
        // an old frame's address from being reused for different geometry.
        std::ptr::eq(self.frame.as_ptr(), Rc::as_ptr(frame)) && std::ptr::eq(self.item, item)
    }
}

#[cfg(test)]
#[test]
fn exact_layer_placement_is_pinned_to_one_item_in_the_prepared_frame() {
    use xrack_layout::Size;

    struct Measurer;
    impl xrack_layout::TextMeasurer for Measurer {
        fn measure(&mut self, _: &str, _: f32, _: f32) -> Size {
            Size::default()
        }
    }

    let mut scene = Node::new("Window", None);
    scene.push_child(Node::new("Rectangle", None));
    scene.push_child(Node::new("Rectangle", None));
    let mut frame = Rc::new(xrack_layout::layout(
        &scene,
        Size::new(80.0, 40.0),
        &mut Measurer,
    ));
    let child = &frame.children[0];
    let placement = ExactLayerPlacement::new(&frame, &[0], child).unwrap();
    assert!(placement.matches(&frame, child));
    assert!(!placement.matches(&frame, &frame.children[1]));
    assert!(ExactLayerPlacement::new(&frame, &[0], &child.clone()).is_none());

    // Detaching a weak observer gives the edited frame a new identity.
    Rc::make_mut(&mut frame).children[0].bounds.x += 2.0;
    assert!(!placement.matches(&frame, &frame.children[0]));
}

struct OpacityImage {
    image: ImageId,
    bytes: u64,
    cached: Option<Rc<CachedLayerImage>>,
    fonts: Option<[usize; 2]>,
}

pub(crate) struct CachedLayerImage {
    pub(crate) texture: wgpu::Texture,
    pub(crate) binding: OnceCell<wgpu::BindGroup>,
}

struct WindowOpacityAtlas {
    image: Rc<CachedLayerImage>,
    packing: Atlas,
    tiles: HashMap<*const CachedLayerImage, WindowAtlasTile>,
    retained: Vec<RetainedOpacityTile>,
    last_frame: u64,
    grow_next_frame: bool,
    canvas_image: Option<ImageId>,
}

struct RetainedOpacityTile {
    capture: OpacityTile,
    slot: [u32; 2],
    last_frame: u64,
    can_crop: bool,
}

struct WindowAtlasTile {
    source: Weak<CachedLayerImage>,
    origin: [u32; 2],
    slot: [u32; 2],
    last_frame: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlphaTile {
    Panel,
    Capsule,
}

pub(crate) enum WindowLayerSource {
    Texture(Rc<CachedLayerImage>),
    TintedAlpha {
        image: Rc<CachedLayerImage>,
        tint: u32,
        tile: AlphaTile,
    },
    Solid(Color),
    CoveredSolid {
        tint: u32,
        edges: [f32; 4],
    },
}

pub(crate) struct WindowLayer {
    owner: Option<LayerOwner>,
    pub(crate) source: WindowLayerSource,
    pub(crate) bounds: Rect,
    pub(crate) uv: [f32; 4],
    pub(crate) opacity: f32,
    pub(crate) surface_only: bool,
    pub(crate) mask: Option<LayerClip>,
    pub(crate) clip_samples: [bool; 2],
    pub(crate) edge_clip: Option<Rect>,
}

#[derive(Clone)]
pub(crate) struct LayerClip {
    pub(crate) mask: Rc<WindowClipMask>,
    pub(crate) origin: [i32; 2],
    pub(crate) second: Option<LayerClipSample>,
}

#[derive(Clone)]
pub(crate) struct LayerClipSample {
    pub(crate) mask: Rc<WindowClipMask>,
    pub(crate) origin: [i32; 2],
}

pub(crate) struct WindowClipMask {
    pub(crate) texture: wgpu::Texture,
    pub(crate) binding: OnceCell<wgpu::BindGroup>,
    last_frame: Cell<u64>,
}

struct RetainedClipMask {
    shapes: Rc<[RoundedClip]>,
    raster_only: bool,
    scale: f32,
    physical: Rect,
    mask: Rc<WindowClipMask>,
    bytes: u64,
}

struct LayoutMove<'a> {
    previous: Rect,
    next: Rect,
    offset: Point,
    tolerance: f32,
    sampled_clips: Option<std::slice::Iter<'a, Rect>>,
    viewport: Rect,
    exact_crop: Option<Rect>,
}

#[derive(Clone, Copy)]
pub(crate) struct Raster {
    pub(crate) image: ImageId,
    bounds: Rect,
    pub(crate) bytes: u64,
}

struct CapturedTexture {
    texture: wgpu::Texture,
    bounds: Rect,
    bytes: u64,
}

struct ShadowMask {
    main: Raster,
    capture: ImageId,
    last_frame: u64,
}

#[derive(Clone, Copy)]
struct OpacityTilePlacement {
    image: ImageId,
    edge: u32,
    scale: f32,
    raster: Rect,
    offset: Point,
}

struct OpacityRectangle {
    tile: OpacityTilePlacement,
    rectangle: crate::rectangle::Solid,
    clip: Rect,
    opacity: f32,
}

struct ClippedOpacityGroup<'a> {
    slot: usize,
    path: PaintPath,
    node: &'a Node,
    layout: &'a LayoutNode,
    shape: RoundedClip,
    in_layout: bool,
    children: std::ops::Range<usize>,
}

struct OpacityAtlas {
    image: ImageId,
    texture: wgpu::Texture,
    slots: Atlas,
    allocations: Vec<(usize, usize)>,
    tiles: Vec<OpacityTile>,
    previous_tiles: Vec<OpacityTile>,
    composited: OnceCell<Rc<CachedLayerImage>>,
    pending: bool,
    cleared: bool,
    last_frame: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct OpacityTileStyle {
    scale: f32,
    palette: Palette,
    in_layout: bool,
}

struct OpacityTile {
    node: Node,
    layout: Box<LayoutNode>,
    clip: Rect,
    device: Rect,
    position: [u32; 2],
    style: OpacityTileStyle,
    capture: OpacityTileCapture,
}

#[derive(Clone, Copy)]
struct OpacityTileCapture {
    moving: bool,
    mask: Option<shadow::ShadowDraw>,
    fonts: [usize; 2],
}

#[derive(Clone, Copy, Default)]
struct OpacityDemand {
    groups: u64,
    pixels: u64,
    edge: u32,
}

pub(crate) struct RectangleOpacityAtlasPlan {
    edge: u32,
    pub(crate) covers_batch: bool,
}

impl OpacityDemand {
    fn record(&mut self, width: u32, height: u32) {
        self.groups += 1;
        self.pixels = self
            .pixels
            .saturating_add(u64::from(width) * u64::from(height));
        self.edge = self.edge.max(width).max(height);
    }

    fn merge(&mut self, other: Self) {
        self.groups += other.groups;
        self.pixels = self.pixels.saturating_add(other.pixels);
        self.edge = self.edge.max(other.edge);
    }

    fn atlas_edge(self, width: u32, height: u32, limit: u32) -> u32 {
        let area = self.pixels.min(u64::from(limit) * u64::from(limit));
        // Reserve some slack for rectangular slots that do not pack tightly.
        let estimated = (1.5 * area as f64).sqrt().ceil() as u32;
        estimated
            .max(self.edge)
            .max(width)
            .max(height)
            .max(256)
            .next_multiple_of(256)
            .min(limit)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OpacityAtlasStats {
    pub instanced_tiles: u64,
    pub instance_draws: u64,
    pub groups: u64,
    pub submissions: u64,
    pub reused_tiles: u64,
    pub retained_hits: u64,
}

struct ChangingGroup {
    node: Box<Node>,
    last_frame: u64,
    moving_phase: Option<LayerPlacement>,
    window_surface: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct LayerPlacement {
    bounds: Rect,
    scale: f32,
}

impl LayerPlacement {
    fn same_phase(self, other: Self) -> bool {
        self.scale == other.scale
            && ((self.bounds.x - other.bounds.x) * self.scale).fract() == 0.0
            && ((self.bounds.y - other.bounds.y) * self.scale).fract() == 0.0
    }

    fn preserves_surface_raster(self, other: Self) -> bool {
        // Both placements must be eligible for capture at the same device-pixel phase.
        if !self.same_phase(other) {
            return false;
        }
        let before = device_bounds(self.bounds, self.scale);
        let after = device_bounds(other.bounds, other.scale);
        self.bounds.width == other.bounds.width
            && self.bounds.height == other.bounds.height
            && before.width == after.width
            && before.height == after.height
    }
}

pub(crate) enum OpacitySource<'a> {
    Transient(Option<&'a (shadow::OuterShadow, Rect)>),
    ScaledLeaf(f32),
    MovingLayer,
    Composited,
}

#[derive(Default)]
struct FontDefaults {
    family: String,
    weight: u16,
    italic: bool,
    size: Option<f32>,
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
enum LayerOwner {
    Path(Vec<usize>),
    SceneNode(SceneNodeId),
}

pub(crate) struct RetainedLayers {
    layers: Vec<Layer>,
    opacity: BTreeMap<LayerOwner, OpacityLayer>,
    alternate_opacity: BTreeMap<LayerOwner, OpacityLayer>,
    // Previous paint states of explicitly cached groups. They are still
    // subject to the renderer's shared texture budget and invalidation.
    hinted_history: Vec<(LayerOwner, OpacityLayer)>,
    opacity_stats: LayerStats,
    pub(crate) vectors: vector_masks::Masks,
    shadow_masks: HashMap<shadow::ShadowMaskKey, ShadowMask>,
    window_clip_masks: Vec<RetainedClipMask>,
    changing_groups: BTreeMap<LayerOwner, ChangingGroup>,
    shadow_mask_stats: LayerStats,
    frame_number: u64,
    new_shadow_masks: usize,
    opacity_atlas: Option<OpacityAtlas>,
    window_opacity_atlas: Option<WindowOpacityAtlas>,
    opacity_atlas_stats: OpacityAtlasStats,
    opacity_atlas_disabled: bool,
    opacity_tile_sharing: bool,
    hinted_layer_sharing: bool,
    opacity_demand: OpacityDemand,
    previous_opacity_demand: OpacityDemand,
    capturing: bool,
    capture: Option<(Canvas<WGPURenderer>, image::Images)>,
    capture_rectangles: crate::rectangle::RectangleBatches,
    budget: u64,
    stats: LayerStats,
    font: FontDefaults,
}

impl Default for RetainedLayers {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            opacity: BTreeMap::new(),
            alternate_opacity: BTreeMap::new(),
            hinted_history: Vec::new(),
            opacity_stats: LayerStats::default(),
            vectors: Default::default(),
            shadow_masks: HashMap::new(),
            window_clip_masks: Vec::new(),
            changing_groups: BTreeMap::new(),
            shadow_mask_stats: LayerStats::default(),
            frame_number: 0,
            new_shadow_masks: 0,
            opacity_atlas: None,
            window_opacity_atlas: None,
            opacity_atlas_stats: OpacityAtlasStats::default(),
            opacity_atlas_disabled: false,
            opacity_tile_sharing: true,
            hinted_layer_sharing: true,
            opacity_demand: Default::default(),
            previous_opacity_demand: Default::default(),
            capturing: false,
            capture: None,
            capture_rectangles: Default::default(),
            budget: 32 * 1024 * 1024,
            stats: LayerStats::default(),
            font: FontDefaults::default(),
        }
    }
}

impl RetainedLayers {
    pub(crate) fn invalidate_feature_layers(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        feature: xrack_runtime::SceneFeature,
    ) {
        self.invalidate_layers_where(canvas, |node| node.contains_scene_feature(feature));
    }

    pub(crate) fn invalidate_layers_where(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        affected: impl Fn(&Node) -> bool,
    ) {
        for cache in [&mut self.opacity, &mut self.alternate_opacity] {
            cache.retain(|_, layer| {
                if affected(&layer.node) {
                    layer.release_image(canvas);
                    false
                } else {
                    true
                }
            });
        }
        self.hinted_history.retain(|(_, layer)| {
            if affected(&layer.node) {
                layer.release_image(canvas);
                false
            } else {
                true
            }
        });
        self.layers.retain(|layer| {
            if layer.page.upgrade().is_some_and(|page| affected(&page.0)) {
                canvas.delete_image(layer.raster.image);
                false
            } else {
                true
            }
        });
    }

    pub(crate) fn reset_canvas(&mut self) {
        self.layers.clear();
        self.opacity.clear();
        self.alternate_opacity.clear();
        self.hinted_history.clear();
        self.vectors.reset_canvas();
        self.shadow_masks.clear();
        self.window_clip_masks.clear();
        self.changing_groups.clear();
        self.opacity_atlas = None;
        self.window_opacity_atlas = None;
        self.opacity_demand = Default::default();
        self.previous_opacity_demand = Default::default();
        self.capture = None;
        self.capture_rectangles = Default::default();
    }

    pub(crate) fn begin_frame(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        self.frame_number = self.frame_number.wrapping_add(1);
        if self.window_opacity_atlas.as_ref().is_some_and(|atlas| {
            self.frame_number.wrapping_sub(atlas.last_frame) > OPACITY_ATLAS_LIFETIME
        }) {
            self.clear_window_opacity_atlas(canvas);
        }
        self.window_clip_masks.retain(|entry| {
            let idle = if entry.shapes.len() == 1
                && crate::display_list::fractional_window_composition()
            {
                4
            } else {
                2
            };
            self.frame_number.wrapping_sub(entry.mask.last_frame.get()) <= idle
        });
        self.new_shadow_masks = 0;
        self.previous_opacity_demand = std::mem::take(&mut self.opacity_demand);
        if self.opacity_atlas.as_ref().is_some_and(|atlas| {
            self.frame_number.wrapping_sub(atlas.last_frame) > OPACITY_ATLAS_LIFETIME
        }) {
            self.clear_opacity_atlas(canvas);
        }
        if let Some(atlas) = &mut self.opacity_atlas {
            let edge = atlas.texture.width() as usize;
            atlas.slots.reset(edge, edge);
            atlas.allocations.clear();
            std::mem::swap(&mut atlas.tiles, &mut atlas.previous_tiles);
            atlas.tiles.clear();
            atlas.cleared = false;
        }
        self.vectors.begin_frame();
        self.layers.retain(|layer| {
            if layer.page.strong_count() != 0 {
                return true;
            }
            canvas.delete_image(layer.raster.image);
            false
        });
        for layer in self.opacity.values_mut() {
            layer.used = false;
        }
    }

    pub(crate) fn finish_frame(&mut self, canvas: &mut Canvas<WGPURenderer>, scene: &SceneIndex) {
        self.vectors.finish_frame(canvas);
        self.changing_groups.retain(|_, group| {
            group.last_frame == self.frame_number
                || crate::display_list::fractional_window_composition()
                    && group.window_surface
                    && self.frame_number.wrapping_sub(group.last_frame) <= 2
        });
        let capture = &mut self.capture;
        self.shadow_masks.retain(|_, mask| {
            if self.frame_number.wrapping_sub(mask.last_frame) <= SHADOW_MASK_LIFETIME {
                return true;
            }
            mask.delete(canvas, capture.as_mut().map(|(canvas, _)| canvas));
            false
        });
        self.opacity.retain(|owner, layer| {
            if layer.used
                || !layer.idle_controls.is_empty()
                    && self.frame_number.wrapping_sub(layer.last_frame) <= IDLE_CONTROL_LAYER_GRACE
                || crate::display_list::fractional_window_composition()
                    && layer.surface_only
                    && self.frame_number.wrapping_sub(layer.last_frame) <= 2
                || self.frame_number.wrapping_sub(layer.last_frame) <= 120
                    && matches!(owner, LayerOwner::SceneNode(id) if scene.is_pooled(*id))
            {
                return true;
            }
            layer.release_image(canvas);
            false
        });
        self.hinted_history.retain(|(_, layer)| {
            if self.frame_number.wrapping_sub(layer.last_frame) <= HINTED_LAYER_LIFETIME {
                return true;
            }
            layer.release_image(canvas);
            false
        });
        self.alternate_opacity.retain(|owner, layer| {
            if self.opacity.contains_key(owner)
                && self.frame_number.wrapping_sub(layer.last_frame) <= OPACITY_ATLAS_LIFETIME
            {
                return true;
            }
            layer.release_image(canvas);
            false
        });
    }

    pub(crate) fn trim(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        self.clear_images(canvas);
        self.capture = None;
        self.capture_rectangles = Default::default();
    }

    pub(crate) fn clear_images(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        self.window_clip_masks.clear();
        self.clear_opacity_atlas(canvas);
        self.clear_window_opacity_atlas(canvas);
        self.opacity_demand = Default::default();
        self.previous_opacity_demand = Default::default();
        self.vectors.clear(canvas);
        self.changing_groups.clear();
        for (_, mask) in self.shadow_masks.drain() {
            mask.delete(canvas, self.capture.as_mut().map(|(canvas, _)| canvas));
        }
        for layer in self.layers.drain(..) {
            canvas.delete_image(layer.raster.image);
        }
        self.clear_hinted_history(canvas);
        for layer in std::mem::take(&mut self.opacity)
            .into_values()
            .chain(std::mem::take(&mut self.alternate_opacity).into_values())
        {
            layer.release_image(canvas);
        }
    }

    fn clear_hinted_history(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        for (_, layer) in self.hinted_history.drain(..) {
            layer.release_image(canvas);
        }
    }

    fn remember_hinted_layer(
        &mut self,
        owner: LayerOwner,
        layer: OpacityLayer,
        canvas: &mut Canvas<WGPURenderer>,
    ) {
        // Keep the history subordinate to active layers. The shared frame
        // budget also counts these textures and can discard them on demand.
        let limit = self.budget / 4;
        if layer.surface_only
            || !layer.node.boolean("cache-rendering-hint", false)
            || layer.image.bytes > limit
        {
            layer.release_image(canvas);
            return;
        }
        let oldest_for_owner = self
            .hinted_history
            .iter()
            .enumerate()
            .filter(|(_, (key, _))| key == &owner)
            .map(|(index, _)| index);
        let mut candidates = oldest_for_owner.peekable();
        let oldest = candidates.peek().copied();
        if candidates.count() >= HINTED_LAYER_VARIANTS
            && let Some(index) = oldest
        {
            self.hinted_history.remove(index).1.release_image(canvas);
        }
        let mut bytes = self
            .hinted_history
            .iter()
            .map(|(_, layer)| layer.image.bytes)
            .sum::<u64>();
        while self.hinted_history.len() >= MAX_HINTED_LAYER_HISTORY
            || bytes + layer.image.bytes > limit
        {
            let (_, older) = self.hinted_history.remove(0);
            bytes -= older.image.bytes;
            older.release_image(canvas);
        }
        self.hinted_history.push((owner, layer));
    }

    fn clear_window_opacity_atlas(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        if let Some(image) = self
            .window_opacity_atlas
            .take()
            .and_then(|atlas| atlas.canvas_image)
        {
            canvas.delete_image(image);
        }
    }

    fn clear_opacity_atlas(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        if let Some(atlas) = self.opacity_atlas.take() {
            canvas.delete_image(atlas.image);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn trim_idle(&mut self, canvas: &mut Canvas<WGPURenderer>, limit: u64) -> u64 {
        let mut bytes = self.resident_bytes();
        // Only historical, reconstructible images may be reclaimed here.
        // Never invalidate an atlas or an image used by an active draw.
        while bytes > limit {
            let victim = self
                .hinted_history
                .iter()
                .enumerate()
                .filter(|(_, (_, layer))| layer.last_frame != self.frame_number)
                .max_by_key(|(_, (_, layer))| self.frame_number.wrapping_sub(layer.last_frame))
                .map(|(i, _)| i);
            let Some(i) = victim else { break };
            let (_, layer) = self.hinted_history.remove(i);
            layer.release_image(canvas);
            drop(layer);
            bytes = self.resident_bytes();
        }
        if bytes > limit {
            let frame = self.frame_number;
            self.alternate_opacity.retain(|_, layer| {
                if layer.last_frame == frame {
                    return true;
                }
                layer.release_image(canvas);
                false
            });
            bytes = self.resident_bytes();
        }
        bytes
    }

    pub(crate) fn resident_bytes(&self) -> u64 {
        let atlas = self.opacity_atlas.as_ref().map_or(0, |atlas| {
            u64::from(atlas.texture.width()) * u64::from(atlas.texture.height()) * 4
        });
        let mut charged = HashSet::new();
        let window = self.window_opacity_atlas.as_ref().map_or(0, |atlas| {
            WindowOpacityAtlas::bytes(atlas.image.texture.width())
        });
        atlas
            + window
            + self.vectors.resident_bytes()
            + self
                .layers
                .iter()
                .map(|layer| layer.raster.bytes)
                .chain(
                    self.opacity
                        .values()
                        .chain(self.alternate_opacity.values())
                        .chain(self.hinted_history.iter().map(|(_, layer)| layer))
                        .filter(|layer| {
                            Rc::strong_count(&layer.image) == 1 || charged.insert(layer.image.image)
                        })
                        .map(|layer| layer.image.bytes),
                )
                .chain(self.shadow_masks.values().map(|mask| mask.main.bytes))
                .chain(self.window_clip_masks.iter().map(|mask| mask.bytes))
                .sum::<u64>()
    }

    pub(crate) fn sync_font_defaults(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        defaults: (&str, u16, bool, Option<f32>),
    ) {
        let (family, weight, italic, size) = defaults;
        let last = &mut self.font;
        if last.family == family
            && last.weight == weight
            && last.italic == italic
            && last.size == size
        {
            return;
        }
        last.family.clear();
        last.family.push_str(family);
        last.weight = weight;
        last.italic = italic;
        last.size = size;
        self.clear_images(canvas);
    }

    fn has_retained_opacity_paint(
        &self,
        node: &Node,
        layout: &LayoutNode,
        style: OpacityTileStyle,
        fonts: [usize; 2],
    ) -> bool {
        self.window_opacity_atlas.as_ref().is_some_and(|atlas| {
            atlas
                .retained
                .iter()
                .any(|tile| tile.capture.same_content(node, layout, style, fonts))
        })
    }

    fn admit_stable_group(
        &mut self,
        owner: &LayerOwner,
        node: &Node,
        placement: LayerPlacement,
        repeated_phase_change: bool,
        defer_new_capture: bool,
    ) -> bool {
        if let Some(group) = self.changing_groups.get_mut(owner) {
            let same_paint = group
                .node
                .same_paint_inputs(node, PaintComparison::CompositedLayer);
            if same_paint
                && group
                    .moving_phase
                    .is_none_or(|phase| phase.same_phase(placement))
            {
                self.changing_groups.remove(owner);
                return true;
            }
            if !same_paint {
                group.node.as_mut().clone_from(node);
            }
            if group.moving_phase.is_some() {
                group.moving_phase = Some(placement);
            }
            group.window_surface = false;
            group.last_frame = self.frame_number;
            return false;
        }
        if !repeated_phase_change
            && self.opacity.get(owner).map_or(!defer_new_capture, |layer| {
                layer
                    .node
                    .same_paint_inputs(node, PaintComparison::CompositedLayer)
            })
        {
            return true;
        }
        // Wait for a stable snapshot before allocating another persistent
        // texture. A changing group can use the temporary opacity atlas.
        if self.changing_groups.len() < MAX_LAYERS {
            self.changing_groups.insert(
                owner.clone(),
                ChangingGroup {
                    node: Box::new(node.clone()),
                    last_frame: self.frame_number,
                    moving_phase: repeated_phase_change.then_some(placement),
                    window_surface: false,
                },
            );
        }
        false
    }
}

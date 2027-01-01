mod batch_order;
mod collection;
mod glyph_clips;
mod glyphs;
mod labels;
mod layers;
mod window;

pub(crate) use batch_order::batch_order;
use batch_order::{edge_reach, overlaps, reorder_disjoint, sampled_bounds};
pub(crate) use labels::label_tint;
pub(crate) use layers::{contains_rect, fractional_window_composition};
use layers::{crop_cached_window_layer, inside_clip_interiors, mark_redundant_layers};

use crate::{
    CanvasTransform, Paint, PaintFrame, Palette, Point, Rect, Renderer, canvas_transform, color,
    image::{ImageQuad, QuadBounds},
    layer_compositor::{
        MAX_IMAGE_INSTANCES, MAX_INSTANCES, MIN_IMAGE_INSTANCES, MIN_INSTANCES, large_enough,
    },
    primitive::Primitive,
    rectangle::{RoundedPanel, Solid},
    retained_layers::{WindowLayer, WindowLayerSource, passive_content},
    scroll_images::{ImageCoverage, MAX_SCROLL_BATCHES, WindowImageBatch},
};
use std::{cell::OnceCell, rc::Rc};
use xrack_layout::item::{ContainerPaint, ItemPaint, PartPaint, paint as item_paint};
use xrack_layout::{LayoutNode, RoundedClip, Size, TextMeasurer};
use xrack_painter::{FontId, ImageId, PositionedGlyph, Quad};
use xrack_runtime::PropertyId as Prop;
use xrack_runtime::{Color as UiColor, LayoutDirection, Node, Orientation};

const MAX_OCCLUDERS: usize = 4;
const MIN_OCCLUDER_PIXELS: f32 = 32.0 * 32.0;
const DEFERRED_LABEL_PASSES: usize = 2;

// A stable row can move without revisiting its descendants. Keep local paint
// order, not a borrowed scene or a rendered texture. All glyphs still see the
// current atlas, and a changed row, clip, theme or scale takes the normal path.
#[derive(Default)]
pub(crate) struct RowPaintCache {
    views: Vec<PaintView>,
    slots: usize,
    frame: u64,
}

struct PaintView {
    scope: u64,
    frame: u64,
    rows: xrack_runtime::RowWindow<Box<RowPaint>>,
}

#[derive(Clone, Copy)]
pub(crate) struct RowAddress {
    view: usize,
    pinned: usize,
    first: usize,
}

struct RowPaint {
    key: xrack_runtime::RowKey,
    source: xrack_runtime::SharedNodeIdentity,
    layout: LayoutNode,
    theme: Palette,
    scale: f32,
    items: Vec<RowItem>,
}

enum RowItem {
    Fill(Rect, UiColor),
    Label {
        path: Vec<usize>,
        bounds: Rect,
        clip: Rect,
        direction: Option<LayoutDirection>,
        tint: UiColor,
    },
}

/// The canvas state is stable while this list is collected and submitted. The
/// clip is the rectangular extent; any inherited path clip remains on the canvas.
pub(crate) struct DisplayList<'a> {
    transform: CanvasTransform,
    clip: Rect,
    scale: f32,
    pub(crate) viewport_label_masks: bool,
    pub(crate) collect_surfaces: bool,
    first: Option<Primitive<'a>>,
    rest: Vec<Primitive<'a>>,
}

#[derive(Clone, Copy)]
struct LabelBatchContext<'a> {
    label: &'a Rc<crate::text::PreparedLabel>,
    placement: crate::label_glyphs::Placement,
    retain_positions: bool,
    reuse_unicode: bool,
}

struct WindowQuads {
    atlas: Option<ImageId>,
    quads: Vec<Quad>,
    leading_solids: Vec<(Rect, UiColor)>,
    image_count: usize,
    opacities: Vec<f32>,
    fractional_edges: Vec<Option<ImageCoverage>>,
    transform: CanvasTransform,
    clip: Rect,
    scale: f32,
}

pub(crate) struct PendingSurface<'a> {
    node: &'a Node,
    layout: &'a LayoutNode,
    path: Vec<usize>,
    in_layout: bool,
    mask: Option<usize>,
    live: bool,
    viewport_clip: Option<Rect>,
}

enum PendingLayer<'a> {
    Surface(PendingSurface<'a>),
    Opacity {
        node: &'a Node,
        layout: &'a LayoutNode,
        path: Vec<usize>,
        in_layout: bool,
        clip: Rect,
        mask: Option<usize>,
    },
    ScrollingImages {
        node: &'a Node,
        layout: &'a LayoutNode,
        path: Vec<usize>,
        in_layout: bool,
        clip: Rect,
    },
    Capsule {
        bounds: Rect,
        tint: xrack_painter::Color,
        clip: Rect,
        clip_y: [f32; 2],
        mask: Option<usize>,
    },
}

#[derive(Clone, Copy, Default)]
struct WindowClip {
    rect: Option<Rect>,
    mask: Option<usize>,
    fractional: bool,
}

#[derive(Default)]
struct WindowLayers<'a> {
    background: UiColor,
    layers: Vec<(WindowLayer, Option<usize>)>,
    pending: Vec<(usize, PendingLayer<'a>)>,
    capsule_layers: usize,
    animating: bool,
    path: Vec<usize>,
    scopes: Vec<Rc<[RoundedClip]>>,
    allow_scroll_batch: bool,
    scroll_batch_count: usize,
}

pub(crate) struct WindowComposition<'a> {
    pub(crate) layers: Vec<WindowLayer>,
    pub(crate) scrolls: Vec<(usize, WindowImageBatch)>,
    pub(crate) animating: bool,
    pub(crate) live_paints: Vec<PendingSurface<'a>>,
}

// An axis-aligned fill or scissor can reach half of the painter's 1/DPI
// antialiasing fringe outside its bounds. Leave room for mask phase rounding.

#[derive(Default)]
struct PaintRegions {
    bounds: Vec<Rect>,
    earlier_bottom: Option<f32>,
}

#[derive(Default)]
struct GlyphBatch {
    font: Option<FontId>,
    positions: Vec<PositionedGlyph>,
    clips: PaintRegions,
    scissors: Vec<ClippedGlyphBand>,
    // Font size and atlas scale are fixed while collecting one batch.
    glyph_extents: [Option<CachedGlyphExtents>; 32],
}

struct ClippedGlyphBand {
    axis: Orientation,
    clip: Rect,
    positions: Vec<PositionedGlyph>,
    runs: u64,
}

#[derive(Clone, Copy)]
struct CachedGlyphExtents {
    font: FontId,
    glyph: u16,
    extents: Option<crate::text::GlyphExtents>,
}

struct LineGlyphBatch {
    font: Option<FontId>,
    positions: Vec<PositionedGlyph>,
    offscreen: Option<OffscreenGlyphs>,
    bottom: f32,
}

struct OffscreenGlyphs {
    scale: f32,
    translation_y: f32,
    height: f32,
    size_range: [f32; 2],
    entries: [Option<OffscreenGlyph>; 128],
}

#[derive(Clone, Copy)]
struct OffscreenGlyph {
    font: FontId,
    id: u16,
    vertical_edges: Option<[f32; 2]>,
    empty: bool,
    emitted_phases: u32,
}

#[derive(PartialEq, Eq)]
enum GlyphVisibility {
    PossiblyVisible,
    FirstOffscreen,
    RepeatedOffscreen,
}

struct ClippedGlyphLine<'a> {
    origin: Point,
    text: &'a str,
    clip: GlyphClip,
    cell: Option<CellGlyphContext<'a>>,
    label: Option<&'a crate::text::PreparedLabel>,
    shared_scissor: bool,
}

#[derive(Clone, Copy)]
struct GlyphClip {
    logical: Rect,
    pixels: Rect,
    aligned: bool,
}

#[derive(Clone, Copy)]
struct CellGlyphContext<'a> {
    scale: f32,
    fonts: [usize; 2],
    cell_fonts: Option<&'a crate::text::CellFonts>,
    measurement_paint: &'a OnceCell<Paint>,
}

// Full recordings and one-label replacements must use identical shaping,
// device rounding, clipping and mask lookup.

/// Batches emitted by the renderer's display lists, accumulated since creation.
#[derive(Clone, Copy, Debug, Default)]
pub struct DisplayBatchStats {
    pub planned_fill_instances: u64,
    /// Small repeated rectangles replayed with the current layout clips.
    pub replayed_fill_stacks: u64,
    /// New or changed sets of layered rectangle fills.
    pub recorded_fill_stacks: u64,
    /// Pixel-aligned sprite quads retained after validating the source lease.
    pub reused_sprite_quads: u64,
    /// Contiguous image runs emitted in original sprite paint order.
    pub sprite_texture_runs: u64,
    /// Visible tile quads replayed without regenerating geometry or UVs.
    pub reused_tile_quads: u64,
    /// Already decoded map cells, including empty cells reused across a pan.
    pub reused_tile_sources: u64,
    /// Distinct visible cell edits, including inserted and removed tiles.
    pub patched_tile_cells: u64,
    /// Sprite quads rebuilt when their item or geometry changed.
    pub prepared_sprite_quads: u64,
    /// Mixed scopes in which every material run was replayed.
    pub mixed_replays: u64,
    /// Retained source-image and glyph batches drawn independently.
    pub mixed_images: u64,
    pub mixed_labels: u64,
    /// Labels reshaped independently of their neighboring glyphs.
    pub mixed_label_edits: u64,
    /// Atlas passes requested by a text-only update.
    pub mixed_mask_passes: u64,
    /// Leaves whose own inputs changed since the preceding visit.
    pub mixed_dirty_items: u64,
    pub list_rows: u64,
    pub translated_rows: u64,
    /// Labels reusing clipped coverage after validating the atlas and placement.
    pub reused_mask_lines: u64,
    /// Atlas preparation passes for incoming scroll glyphs.
    pub scroll_mask_passes: u64,
    pub placed_labels: u64,
    pub image_batches: u64,
    pub images: u64,
    pub glyph_batches: u64,
    pub text_runs: u64,
    pub clipped_text_runs: u64,
}

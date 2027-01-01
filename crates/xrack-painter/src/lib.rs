//! Path, image, and text painting in top-left logical coordinates.

#![deny(missing_docs)]
#![warn(missing_debug_implementations)]

mod canvas_images;
mod canvas_paths;
mod canvas_state;
mod canvas_text;

use std::ops::Range;
use std::{
    cell::{RefCell, RefMut},
    collections::{HashMap, HashSet},
    path::Path as FilePath,
    rc::Rc,
};

use imgref::ImgVec;
use rgb::RGBA8;

mod recorded_text;
mod text;
#[doc(hidden)]
pub use recorded_text::{TextInk, TextInkStart};

mod error;
pub use error::ErrorKind;

pub use text::{
    Align, Atlas, Baseline, DrawCommand, FontId, FontMetrics, GlyphDrawCommands, Quad, RenderMode,
    VariationAxisInfo,
};

pub use text::TextContext;
pub use text::TextMetrics;

use text::{GlyphAtlas, TextContextImpl};

mod image;
use crate::image::ImageStore;

mod budgets;
mod clip;
mod filters;
mod layers;
mod shadow;
mod transient;
pub use crate::image::{
    BlendMode, ImageFilter, ImageFlags, ImageId, ImageInfo, ImageSource, MorphologyOperator,
    PixelFormat, TurbulenceKind,
};
use crate::transient::TransientPool;
use budgets::*;
#[doc(hidden)]
pub use clip::DeviceClipPath;
use clip::*;
use filters::*;
use layers::*;
pub use layers::{LayerEffects, MaskKind};

mod turbulence;

mod color;
pub use color::{Color, ColorSpace};

pub mod renderer;
pub use renderer::{RenderTarget, Renderer};

use renderer::{Command, CommandType, Drawable, Params, ShaderType, SurfacelessRenderer, Vertex};

pub(crate) mod geometry;
pub use geometry::Transform2D;
use geometry::*;

/// An antialiased clip box positioned in device pixels.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeviceClipBox(clip::RoundedBox);

impl DeviceClipBox {
    pub fn bounds(self) -> [f32; 4] {
        let bounds = self.0.bounds();
        [
            bounds.minx,
            bounds.miny,
            bounds.maxx - bounds.minx,
            bounds.maxy - bounds.miny,
        ]
    }

    pub fn translated(mut self, offset: [f32; 2]) -> Self {
        self.0.frame.0[4] += offset[0];
        self.0.frame.0[5] += offset[1];
        self
    }
}

mod paint;
pub use paint::Paint;
pub use paint::TextDecoration;
use paint::{GlyphTexture, PaintFlavor, StrokeSettings, Transfer};
use renderer::{BlendPass, Fused};

mod path;
use path::PathCache;
#[doc(hidden)]
pub use path::{ClippedDashSegment, StrokeDot};
pub use path::{Path, PathIter, Solidity, Verb};

mod gradient_store;
use gradient_store::GradientStore;

/// Determines the fill rule used when filling paths.
///
/// The fill rule defines how the interior of a shape is determined.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Default)]
pub enum FillRule {
    /// The interior is determined using the even-odd rule.
    /// A point is considered inside the shape if it intersects the shape's outline an odd number of times.
    EvenOdd,
    /// The interior is determined using the non-zero winding rule (default).
    /// A point is considered inside the shape if it intersects the shape's outline a non-zero number of times,
    /// considering the direction of each intersection.
    #[default]
    NonZero,
}

/// Blend factors.
///
/// Non-exhaustive: this mirrors the blend factors the backends expose and is
/// currently a subset of them, so matching on it must carry a wildcard arm.
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Hash)]
#[non_exhaustive]
pub enum BlendFactor {
    /// Not all
    Zero,
    /// All use
    One,
    /// Using the source color
    SrcColor,
    /// Minus the source color
    OneMinusSrcColor,
    /// Using the target color
    DstColor,
    /// Minus the target color
    OneMinusDstColor,
    /// Using the source alpha
    SrcAlpha,
    /// Minus the source alpha
    OneMinusSrcAlpha,
    /// Using the target alpha
    DstAlpha,
    /// Minus the target alpha
    OneMinusDstAlpha,
    /// Scale color by minimum of source alpha and destination alpha
    SrcAlphaSaturate,
}

/// Predefined composite oprations.
///
/// Non-exhaustive: the separable blend modes that Canvas 2D's
/// `globalCompositeOperation` and CSS/SVG's `mix-blend-mode` also carry
/// (`multiply`, `screen`, `overlay`, `color-burn` and the rest) belong in this
/// enum and are not implemented yet, so matching on it must carry a wildcard
/// arm.
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Hash)]
#[non_exhaustive]
pub enum CompositeOperation {
    /// Displays the source over the destination.
    SourceOver,
    /// Displays the source in the destination, i.e. only the part of the source inside the destination is shown and the destination is transparent.
    SourceIn,
    /// Only displays the part of the source that is outside the destination, which is made transparent.
    SourceOut,
    /// Displays the source on top of the destination. The part of the source outside the destination is not shown.
    Atop,
    /// Displays the destination over the source.
    DestinationOver,
    /// Only displays the part of the destination that is inside the source, which is made transparent.
    DestinationIn,
    /// Only displays the part of the destination that is outside the source, which is made transparent.
    DestinationOut,
    /// Displays the destination on top of the source. The part of the destination that is outside the source is not shown.
    DestinationAtop,
    /// Displays the source together with the destination, the overlapping area is rendered lighter.
    Lighter,
    /// Ignores the destination and just displays the source.
    Copy,
    /// Only the areas that exclusively belong either to the destination or the source are displayed. Overlapping parts are ignored.
    Xor,
}

/// Determines how a new ("source") data is displayed against an existing ("destination") data.
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Hash)]
pub struct CompositeOperationState {
    src_rgb: BlendFactor,
    src_alpha: BlendFactor,
    dst_rgb: BlendFactor,
    dst_alpha: BlendFactor,
}

impl CompositeOperationState {
    /// Creates a new `CompositeOperationState` from the provided `CompositeOperation`
    pub fn new(op: CompositeOperation) -> Self {
        let (sfactor, dfactor) = match op {
            CompositeOperation::SourceOver => (BlendFactor::One, BlendFactor::OneMinusSrcAlpha),
            CompositeOperation::SourceIn => (BlendFactor::DstAlpha, BlendFactor::Zero),
            CompositeOperation::SourceOut => (BlendFactor::OneMinusDstAlpha, BlendFactor::Zero),
            CompositeOperation::Atop => (BlendFactor::DstAlpha, BlendFactor::OneMinusSrcAlpha),
            CompositeOperation::DestinationOver => {
                (BlendFactor::OneMinusDstAlpha, BlendFactor::One)
            }
            CompositeOperation::DestinationIn => (BlendFactor::Zero, BlendFactor::SrcAlpha),
            CompositeOperation::DestinationOut => {
                (BlendFactor::Zero, BlendFactor::OneMinusSrcAlpha)
            }
            CompositeOperation::DestinationAtop => {
                (BlendFactor::OneMinusDstAlpha, BlendFactor::SrcAlpha)
            }
            CompositeOperation::Lighter => (BlendFactor::One, BlendFactor::One),
            CompositeOperation::Copy => (BlendFactor::One, BlendFactor::Zero),
            CompositeOperation::Xor => {
                (BlendFactor::OneMinusDstAlpha, BlendFactor::OneMinusSrcAlpha)
            }
        };

        Self {
            src_rgb: sfactor,
            src_alpha: sfactor,
            dst_rgb: dfactor,
            dst_alpha: dfactor,
        }
    }

    /// Creates a new `CompositeOperationState` with source and destination blend factors.
    pub fn with_blend_factors(src_factor: BlendFactor, dst_factor: BlendFactor) -> Self {
        Self {
            src_rgb: src_factor,
            src_alpha: src_factor,
            dst_rgb: dst_factor,
            dst_alpha: dst_factor,
        }
    }
}

impl CompositeOperationState {
    /// Whether a source scaled by a coverage of zero leaves the destination
    /// as it was: the destination factor is then one. `Copy`, `SourceIn`,
    /// `SourceOut`, `DestinationIn` and `DestinationAtop` change it instead.
    pub(crate) fn takes_coverage(&self) -> bool {
        let kept = |factor| {
            matches!(
                factor,
                BlendFactor::One | BlendFactor::OneMinusSrcAlpha | BlendFactor::OneMinusSrcColor
            )
        };
        kept(self.dst_rgb) && kept(self.dst_alpha)
    }
}

impl Default for CompositeOperationState {
    fn default() -> Self {
        Self::new(CompositeOperation::SourceOver)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
struct Scissor {
    transform: Transform2D,
    extent: Option<[f32; 2]>,
    radius: f32,
}

impl Scissor {
    /// Returns the bounding rect if the scissor clip if it's an untransformed rectangular clip
    fn as_rect(&self, canvas_width: f32, canvas_height: f32) -> Option<Rect> {
        let Some(extent) = self.extent else {
            return Some(Rect::new(0., 0., canvas_width, canvas_height));
        };

        // Abort if the clip has rounded corners: only the fragment shader's
        // scissor mask applies the corner radius, and fast paths that treat the
        // scissor as this plain rect bypass that mask. Returning None routes
        // those draws through the normal path, which clips them correctly.
        if self.radius > 0.0 {
            return None;
        }

        let Transform2D([a, b, c, d, x, y]) = self.transform;

        // Abort if we're skewing (usually doesn't happen)
        if b != 0.0 || c != 0.0 {
            return None;
        }

        // Abort if we're scaling
        if a != 1.0 || d != 1.0 {
            return None;
        }

        let half_width = extent[0];
        let half_height = extent[1];
        Some(Rect::new(
            x - half_width,
            y - half_height,
            half_width * 2.0,
            half_height * 2.0,
        ))
    }

    /// The device rect outside which the scissor's coverage is zero: its
    /// corners under any transform, a fringe of `fringe_width` out. `None`
    /// when it clips nothing, which [`Params`] takes an extent below -0.5 for.
    fn reach(&self, fringe_width: f32) -> Option<Bounds> {
        let extent = self.extent.filter(|&[x, y]| x >= -0.5 && y >= -0.5)?;
        let [x, y] = extent.map(|v| v.max(0.0));
        let corners = Bounds::from_points(
            [[-x, -y], [x, -y], [x, y], [-x, y]].map(|[x, y]| self.transform.transform_point(x, y)),
        );
        Some(Bounds {
            minx: corners.minx - fringe_width,
            miny: corners.miny - fringe_width,
            maxx: corners.maxx + fringe_width,
            maxy: corners.maxy + fringe_width,
        })
    }

    /// The scissor's device-space rect for sizing a layer's store: like
    /// [`as_rect`](Self::as_rect) but tolerating an axis-aligned scale, which
    /// every canvas drawn under a device-pixel ratio or a zoom carries. A
    /// rotated, skewed or rounded scissor still has no rect (`None`).
    fn device_bounds(&self, canvas_width: f32, canvas_height: f32) -> Option<Rect> {
        let Some(extent) = self.extent else {
            return Some(Rect::new(0., 0., canvas_width, canvas_height));
        };
        if self.radius > 0.0 {
            return None;
        }
        let Transform2D([a, b, c, d, x, y]) = self.transform;
        if b != 0.0 || c != 0.0 {
            return None;
        }
        let half_width = extent[0] * a.abs();
        let half_height = extent[1] * d.abs();
        Some(Rect::new(
            x - half_width,
            y - half_height,
            half_width * 2.0,
            half_height * 2.0,
        ))
    }
}

/// Determines the shape used to draw the end points of lines.
///
/// The default value is `Butt`.
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Default)]
pub enum LineCap {
    /// The ends of lines are squared off at the endpoints.
    #[default]
    Butt,
    /// The ends of lines are rounded.
    Round,
    /// The ends of lines are squared off by adding a box with an equal
    /// width and half the height of the line's thickness.
    Square,
}

/// Determines the shape used to join two line segments where they meet.
///
/// The default value is `Miter`.
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Default)]
pub enum LineJoin {
    /// Connected segments are joined by extending their outside edges to
    /// connect at a single point, with the effect of filling an additional
    /// lozenge-shaped area. This setting is affected by the miterLimit property.
    #[default]
    Miter,
    /// Rounds off the corners of a shape by filling an additional sector
    /// of disc centered at the common endpoint of connected segments.
    /// The radius for these rounded corners is equal to the line width.
    Round,
    /// Fills an additional triangular area between the common endpoint
    /// of connected segments, and the separate outside rectangular
    /// corners of each segment.
    Bevel,
}

#[derive(Copy, Clone, Debug)]
struct State {
    composite_operation: CompositeOperationState,
    transform: Transform2D,
    scissor: Scissor,
    alpha: f32,
    // How many clip_path() entries this state level owns; restore() pops the
    // clip stack back to the saved depth and marks affected planes for replay.
    clip_depth: usize,
    // Canvas 2D drop-shadow attributes. Defaults match the HTML spec: a fully
    // transparent shadow color (which disables shadows entirely), zero blur and
    // zero offset. See `Canvas::set_shadow_color` and friends.
    shadow_color: Color,
    shadow_blur: f32,
    shadow_offset: [f32; 2],
}

impl Default for State {
    fn default() -> Self {
        Self {
            composite_operation: CompositeOperationState::default(),
            transform: Transform2D::identity(),
            scissor: Scissor::default(),
            alpha: 1.0,
            // rgba(0, 0, 0, 0): the spec default. A transparent shadow color
            // means no shadow is painted, so the default path adds zero work.
            shadow_color: Color::rgbaf(0.0, 0.0, 0.0, 0.0),
            shadow_blur: 0.0,
            shadow_offset: [0.0, 0.0],
            clip_depth: 0,
        }
    }
}

// The most vertices a fill's fan is drawn with.
const MAX_FAN: usize = 65_535;

// At a dpi of 1: a cubic piece is flat once its control points' distances
// from its chord sum to under the square root of TESS_TOL, in pixels, and
// points nearer each other than DIST_TOL pixels may be taken as one.
const TESS_TOL: f32 = 0.125;
const DIST_TOL: f32 = 0.01;
// Path and clip geometry has already been transformed into framebuffer
// coordinates when the rasterizer expands its coverage.
const ANTIALIAS_FRINGE: f32 = 1.0;

/// Main 2D drawing context.
#[derive(Debug)]
pub struct Canvas<T: Renderer> {
    width: u32,
    height: u32,
    renderer: T,
    text_context: Rc<RefCell<TextContextImpl>>,
    glyph_atlas: Rc<GlyphAtlas>,
    // Glyph atlas used for direct rendering of color glyphs, dropped after flush()
    ephemeral_glyph_atlas: Option<Rc<GlyphAtlas>>,
    current_render_target: RenderTarget,
    state_stack: Vec<State>,
    // Saves (false) and layers (true) taken past MAX_STATE_DEPTH, innermost
    // last, so their restores and end_layers still pair; while any exist the
    // canvas is saturated: nothing draws, and the changes made to the state
    // are discarded when the last one pops.
    overflow: Vec<bool>,
    // The deepest real state as it was when saturation began, written back
    // when the last entry past the limit pops.
    overflow_state: State,
    warned_overflow: bool,
    commands: Vec<Command>,
    batch_root: Option<std::sync::Arc<renderer::BatchRoot>>,
    verts: Vec<Vertex>,
    images: ImageStore<T::Image>,
    pending_image_deletions: HashSet<ImageId>,
    device_pixel_coverage: bool,
    gradient_dither_origin: Option<[f64; 2]>,
    device_px_ratio: f32,
    tess_tol: f32,
    dist_tol: f32,
    gradients: GradientStore,
    // Layer backing stores, filter scratches and shadow coverage, reused
    // within the frame and deleted at the flush; see `transient.rs`.
    transients: TransientPool,
    filter_work: u64,
    filter_work_budget: u64,
    // Open layers from begin_layer(), innermost last.
    layers: Vec<LayerRecord>,
    // Effect passes in progress (a backdrop placed, a mask normalised): their
    // draws are not suppressed by the depth limit or a pass-through layer.
    offscreen_passes: usize,
    // Turbulence lattice textures by seed, most recently used last. Bounded by
    // `turbulence::LATTICE_CACHE_CAPACITY`; an evicted one is deleted after
    // the next flush so a command already recorded against it still runs.
    turbulence_lattices: Vec<(i32, ImageId)>,
    // The active clip_path() stack, innermost last. Each entry lives on the
    // stencil plane of the render target it was taken on and gates only
    // draws into that target.
    clip_stack: Vec<ClipEntry>,
    clip_planes: HashMap<RenderTarget, ClipPlaneState>,
    // The coverage masks of the clips that are no box.
    clip_masks: ClipMasks,
    // The coverage masks of thin fills.
    fill_masks: FillMasks,
    // The scissor and clip shape the last draw met, as the boxes they make.
    last_clip_boxes: Option<ClipBoxes>,
    // Whether the last draw carried a clip shape: the shader variant the
    // renderer has bound.
    shape_carried: bool,
}

/// Painter font state saved while drawing with another font registry.
#[doc(hidden)]
#[must_use]
#[derive(Debug)]
pub struct CanvasTextContextState {
    text_context: Rc<RefCell<TextContextImpl>>,
    glyph_atlas: Rc<GlyphAtlas>,
    ephemeral_glyph_atlas: Option<Rc<GlyphAtlas>>,
}

impl<T> Canvas<T>
where
    T: Renderer,
{
    /// The renderer this canvas draws with, for backend-specific settings
    /// and diagnostics such as `WGPURenderer::set_submission_slicing` and
    /// `WGPURenderer::last_frame_slices`.
    pub fn renderer(&self) -> &T {
        &self.renderer
    }

    /// The renderer this canvas draws with, mutably; see [`Self::renderer`].
    pub fn renderer_mut(&mut self) -> &mut T {
        &mut self.renderer
    }

    /// Select a font registry for draws until the returned state is restored.
    #[doc(hidden)]
    pub fn use_text_context(&mut self, context: &TextContext) -> Option<CanvasTextContextState> {
        if Rc::ptr_eq(&self.text_context, &context.0) {
            return None;
        }
        let atlas = Rc::new(GlyphAtlas::new(&context.0));
        Some(CanvasTextContextState {
            text_context: std::mem::replace(&mut self.text_context, context.0.clone()),
            glyph_atlas: std::mem::replace(&mut self.glyph_atlas, atlas),
            ephemeral_glyph_atlas: self.ephemeral_glyph_atlas.take(),
        })
    }

    /// Restore the previous fonts and retire the temporary glyph textures after drawing.
    #[doc(hidden)]
    pub fn restore_text_context(&mut self, previous: CanvasTextContextState) {
        self.text_context = previous.text_context;
        let atlas = std::mem::replace(&mut self.glyph_atlas, previous.glyph_atlas);
        atlas.clear(self);
        if let Some(atlas) = std::mem::replace(
            &mut self.ephemeral_glyph_atlas,
            previous.ephemeral_glyph_atlas,
        ) {
            atlas.clear(self);
        }
    }

    /// Creates a new canvas.
    pub fn new(renderer: T) -> Result<Self, ErrorKind> {
        let text_context = Rc::new(RefCell::new(TextContextImpl::default()));
        let glyph_atlas = Rc::new(GlyphAtlas::new(&text_context));
        let mut canvas = Self {
            width: 0,
            height: 0,
            renderer,
            text_context,
            glyph_atlas,
            ephemeral_glyph_atlas: None,
            current_render_target: RenderTarget::Screen,
            state_stack: Vec::new(),
            overflow: Vec::new(),
            overflow_state: State::default(),
            warned_overflow: false,
            commands: Vec::new(),
            batch_root: None,
            verts: Vec::new(),
            images: ImageStore::new(),
            pending_image_deletions: HashSet::new(),
            device_pixel_coverage: false,
            gradient_dither_origin: None,
            device_px_ratio: 1.0,
            tess_tol: TESS_TOL,
            dist_tol: DIST_TOL,
            gradients: GradientStore::new(),
            transients: TransientPool::new(transient::DEFAULT_BUDGET),
            filter_work: 0,
            filter_work_budget: DEFAULT_FILTER_WORK_BUDGET,
            layers: Vec::new(),
            offscreen_passes: 0,
            turbulence_lattices: Vec::new(),
            clip_stack: Vec::new(),
            clip_planes: HashMap::new(),
            clip_masks: ClipMasks::default(),
            fill_masks: FillMasks::default(),
            last_clip_boxes: None,
            shape_carried: false,
        };

        canvas.save();

        Ok(canvas)
    }

    /// Creates a new canvas with the specified renderer and using the fonts registered with the
    /// provided [`TextContext`]. Note that the context is explicitly shared, so that any fonts
    /// registered with a clone of this context will also be visible to this canvas.
    pub fn new_with_text_context(
        renderer: T,
        text_context: TextContext,
    ) -> Result<Self, ErrorKind> {
        let glyph_atlas = Rc::new(GlyphAtlas::new(&text_context.0));
        let mut canvas = Self {
            width: 0,
            height: 0,
            renderer,
            text_context: text_context.0,
            glyph_atlas,
            ephemeral_glyph_atlas: None,
            current_render_target: RenderTarget::Screen,
            state_stack: Vec::new(),
            overflow: Vec::new(),
            overflow_state: State::default(),
            warned_overflow: false,
            commands: Vec::new(),
            batch_root: None,
            verts: Vec::new(),
            images: ImageStore::new(),
            pending_image_deletions: HashSet::new(),
            device_pixel_coverage: false,
            gradient_dither_origin: None,
            device_px_ratio: 1.0,
            tess_tol: TESS_TOL,
            dist_tol: DIST_TOL,
            gradients: GradientStore::new(),
            transients: TransientPool::new(transient::DEFAULT_BUDGET),
            filter_work: 0,
            filter_work_budget: DEFAULT_FILTER_WORK_BUDGET,
            layers: Vec::new(),
            offscreen_passes: 0,
            turbulence_lattices: Vec::new(),
            clip_stack: Vec::new(),
            clip_planes: HashMap::new(),
            clip_masks: ClipMasks::default(),
            fill_masks: FillMasks::default(),
            last_clip_boxes: None,
            shape_carried: false,
        };

        canvas.save();

        Ok(canvas)
    }

    /// Sets the size of the default framebuffer (screen size)
    pub fn set_size(&mut self, width: u32, height: u32, dpi: f32) {
        let resized = width != self.width || height != self.height || dpi != self.device_px_ratio;
        self.width = width;
        self.height = height;
        self.tess_tol = TESS_TOL / dpi;
        self.dist_tol = DIST_TOL / dpi;
        self.device_px_ratio = dpi;

        self.renderer.set_size(width, height, dpi);

        if resized {
            // A resize invalidates the device-space bounds of every open
            // layer: discard them, as a Canvas 2D reset discards pending layers
            // (WPT 2d.layer.reset). Their draws so far are dropped and their
            // images return to the pool.
            self.discard_open_layers();
        }
        // The renderer starts the stream on the screen; the tracked target
        // follows, or a later set_render_target(Image) is skipped as a no-op.
        self.append_cmd(Command::new(CommandType::SetRenderTarget(
            RenderTarget::Screen,
        )));
        self.current_render_target = RenderTarget::Screen;

        if resized {
            if let Some(plane) = self.clip_planes.get_mut(&RenderTarget::Screen) {
                plane.dirty = true;
            }
            // Worked out for the fringe width before.
            self.last_clip_boxes = None;
        }
        if let Some(image) = self.layers.last().and_then(|layer| layer.image) {
            // Same size at a frame boundary: the open layer keeps capturing
            // (WPT 2d.layer.flush-on-frame-presentation).
            self.set_render_target(RenderTarget::Image(image));
        }
    }

    /// The size of the current render target in device pixels.
    fn render_target_size(&self) -> (f32, f32) {
        match self.current_render_target {
            RenderTarget::Image(id) => match self.images.info(id) {
                Some(info) => (info.width() as f32, info.height() as f32),
                None => (self.width as f32, self.height as f32),
            },
            RenderTarget::Screen => (self.width as f32, self.height as f32),
        }
    }

    /// Draw Canvas 2D paths and clips with framebuffer-pixel coverage.
    /// Returns the previous setting so the caller can restore its drawing scope.
    pub fn set_device_pixel_coverage(&mut self, enabled: bool) -> bool {
        let previous = std::mem::replace(&mut self.device_pixel_coverage, enabled);
        if enabled != previous {
            self.last_clip_boxes = None;
        }
        previous
    }

    /// Whether path antialiasing uses framebuffer-pixel coverage.
    pub fn device_pixel_coverage(&self) -> bool {
        self.device_pixel_coverage
    }

    fn coverage_fringe(&self) -> f32 {
        if self.device_pixel_coverage {
            ANTIALIAS_FRINGE
        } else {
            ANTIALIAS_FRINGE / self.device_px_ratio
        }
    }

    /// Clears the rectangle area defined by left upper corner (x,y), width and height with the provided color.
    ///
    /// This is a raw clear of device pixels: the transform, the scissor and
    /// any [`clip_path`](Self::clip_path) do not apply. A Canvas 2D
    /// `clearRect`, which the transform and clip do affect, is a fill of the
    /// rect with an opaque paint under
    /// [`CompositeOperation::DestinationOut`]. The stencil under the rect is
    /// cleared with the color so nothing a fill left behind reaches the next
    /// frame; a clip armed on the target survives it (only the winding bits
    /// are cleared then, at the cost of a full-target quad on a tiler).
    pub fn clear_rect(&mut self, x: u32, y: u32, width: u32, height: u32, color: Color) {
        self.reconcile_current_clip_plane();
        // A clip armed on this target must survive the clear; without one
        // the whole stencil can go, which is a plain tile clear on a tiler
        // where a masked stencil clear is a full-target quad.
        let keep_clip = self.clip_active();
        let mut cmd = Command::new(CommandType::ClearRect { color, keep_clip });
        cmd.composite_operation = self.state().composite_operation;

        let x0 = x as f32;
        let y0 = y as f32;
        let x1 = x0 + width as f32;
        let y1 = y0 + height as f32;

        let (p0, p1) = (x0, y0);
        let (p2, p3) = (x1, y0);
        let (p4, p5) = (x1, y1);
        let (p6, p7) = (x0, y1);

        let verts = [
            Vertex::new(p0, p1, 0.0, 0.0),
            Vertex::new(p4, p5, 0.0, 0.0),
            Vertex::new(p2, p3, 0.0, 0.0),
            Vertex::new(p0, p1, 0.0, 0.0),
            Vertex::new(p6, p7, 0.0, 0.0),
            Vertex::new(p4, p5, 0.0, 0.0),
        ];

        cmd.triangles_verts = Some((self.verts.len(), verts.len()));
        self.append_cmd(cmd);

        self.verts.extend_from_slice(&verts);
    }

    /// Returns the width of the current render target.
    pub fn width(&self) -> u32 {
        match self.current_render_target {
            RenderTarget::Image(id) => self
                .image_info(id)
                .map(|info| info.width() as u32)
                .unwrap_or(0),
            RenderTarget::Screen => self.width,
        }
    }

    /// Returns the height of the current render target.
    pub fn height(&self) -> u32 {
        match self.current_render_target {
            RenderTarget::Image(id) => self
                .image_info(id)
                .map(|info| info.height() as u32)
                .unwrap_or(0),
            RenderTarget::Screen => self.height,
        }
    }

    /// Tells the renderer to execute all drawing commands and clears the current internal state
    ///
    /// Call this at the end of each frame.
    pub fn flush_to_output(&mut self, output: impl Into<T::RenderOutput>) -> T::CommandBuffer {
        self.upload_fill_masks();
        let command_buffer = self.renderer.render_frame(
            output,
            &mut self.images,
            &mut self.verts,
            &mut self.commands,
        );
        self.verts.clear();
        for image in self.clip_masks.end_frame() {
            self.images.remove(&mut self.renderer, image);
        }
        for image in self.fill_masks.end_frame() {
            self.images.remove(&mut self.renderer, image);
        }
        self.release_pending_images();
        self.gradients
            .release_old_gradients(&mut self.images, &mut self.renderer);
        self.release_transient_images();
        self.filter_work = self
            .layers
            .iter()
            .map(|layer| layer.reserved_filter_work)
            .sum();
        if let Some(atlas) = self.ephemeral_glyph_atlas.take() {
            atlas.clear(self);
        }
        self.reissue_render_target_after_flush();
        command_buffer
    }

    /// Returns a screenshot of the current canvas.
    pub fn screenshot(&mut self) -> Result<ImgVec<RGBA8>, ErrorKind> {
        self.renderer.screenshot()
    }

    fn append_cmd(&mut self, cmd: Command) {
        if self.commands_suppressed()
            && !matches!(
                &cmd.cmd_type,
                CommandType::SetRenderTarget(_) | CommandType::RenderFilteredImage { .. }
            )
        {
            return;
        }
        let mut cmd = cmd;
        if let Some(origin) = self.gradient_dither_origin {
            let origin = origin.map(|coordinate| coordinate as f32);
            match &mut cmd.cmd_type {
                CommandType::ConvexFill { params }
                | CommandType::ConcaveFill {
                    fill_params: params,
                    ..
                }
                | CommandType::Stroke { params }
                | CommandType::Triangles { params } => params.set_gradient_dither_origin(origin),
                CommandType::StencilStroke { params1, params2 } => {
                    params1.set_gradient_dither_origin(origin);
                    params2.set_gradient_dither_origin(origin);
                }
                _ => {}
            }
        }
        // Stencil bookkeeping commands and target switches carry no fragments
        // to gate; clear_rect is a raw write that neither backend clips; a
        // filter pass or a blur's first draw writes its own target image,
        // not the clipped one.
        if !matches!(
            cmd.cmd_type,
            CommandType::ClipFill
                | CommandType::ClipReset { .. }
                | CommandType::SetRenderTarget(_)
                | CommandType::ClearRect { .. }
                | CommandType::RenderFilteredImage { .. }
                | CommandType::StartBlur { .. }
        ) {
            cmd.clip_active = self.clip_active();
        }
        if cmd.batch.is_none() && self.current_render_target == RenderTarget::Screen {
            cmd.batch = self.batch_root.clone();
        }
        self.commands.push(cmd);
    }

    fn commands_suppressed(&self) -> bool {
        self.offscreen_passes == 0
            && (self.saturated()
                || self
                    .layers
                    .iter()
                    .any(|layer| layer.discard && layer.image.is_none()))
    }
}

impl<T> Canvas<T>
where
    T: SurfacelessRenderer,
{
    /// Tells the renderer to execute all drawing commands and clears the current internal state
    ///
    /// Call this at the end of each frame.
    pub fn flush(&mut self) {
        self.upload_fill_masks();
        self.renderer.render_surfaceless(
            &mut self.images,
            &self.verts,
            std::mem::take(&mut self.commands),
        );
        self.verts.clear();
        for image in self.clip_masks.end_frame() {
            self.images.remove(&mut self.renderer, image);
        }
        for image in self.fill_masks.end_frame() {
            self.images.remove(&mut self.renderer, image);
        }
        self.release_pending_images();
        self.gradients
            .release_old_gradients(&mut self.images, &mut self.renderer);
        self.release_transient_images();
        self.filter_work = self
            .layers
            .iter()
            .map(|layer| layer.reserved_filter_work)
            .sum();
        if let Some(atlas) = self.ephemeral_glyph_atlas.take() {
            atlas.clear(self);
        }
        self.reissue_render_target_after_flush();
    }
}

impl<T: Renderer> Drop for Canvas<T> {
    fn drop(&mut self) {
        self.images.clear(&mut self.renderer);
    }
}

/// This struct holds the parameter needs to draw a single glyph using the low-level `fill_glyphs`
/// and `stroke_glyphs` API.
#[derive(Clone, Debug)]
pub struct PositionedGlyph {
    /// The glyph will be drawn at the specified x position.
    pub x: f32,
    /// The glyph will be drawn at the specified x position.
    pub y: f32,
    /// The TrueType glyph id to use when rendering the glyph. This is specific
    /// to the font registered under the `font_id` field.
    pub glyph_id: u16,
}

pub use imgref;
pub use rgb;

/// An atlas run in local coordinates. The texture, alpha and clip already
/// belong to the draw command. Vertex offsets are assigned after handoff.
#[derive(Clone, Debug)]
pub(crate) struct QuadBatch {
    quads: Vec<Quad>,
    swapped: Vec<bool>,
    transform: Transform2D,
}

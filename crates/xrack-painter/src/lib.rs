//! Path, image, and text painting in top-left logical coordinates.

#![deny(missing_docs)]
#![warn(missing_debug_implementations)]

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

/// Returns the enabled text-decoration lines as `(offset, thickness)` pairs,
/// where `offset` is the line center relative to the run baseline in +y-down
/// user space. This is the single source of decoration geometry: the painter
/// builds its rects from it and the shadow pass sizes its coverage box with it,
/// so the two can never disagree.
///
/// OpenType position values measure from the baseline with +y pointing up,
/// while canvas y grows downward, so a line's center is the negated position.
/// The overline has no dedicated metric; it sits at the ascent with the
/// underline's thickness, nudged up by half that thickness so it clears the
/// glyphs. Thicknesses are clamped to one user-space unit so lines stay
/// visible for tiny fonts.
fn decoration_lines(
    decoration: TextDecoration,
    metrics: &FontMetrics,
) -> impl Iterator<Item = (f32, f32)> {
    let underline_thickness = metrics.underline_thickness().max(1.0);
    [
        decoration
            .underline
            .then(|| (-metrics.underline_position(), underline_thickness)),
        decoration.strikethrough.then(|| {
            (
                -metrics.strikeout_position(),
                metrics.strikeout_thickness().max(1.0),
            )
        }),
        decoration.overline.then(|| {
            (
                -metrics.ascender() - underline_thickness / 2.0,
                underline_thickness,
            )
        }),
    ]
    .into_iter()
    .flatten()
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

    // State Handling

    /// Pushes and saves the current render state into a state stack.
    ///
    /// A matching [`restore`](Self::restore) pops it. Layers share this
    /// stack: [`begin_layer`](Self::begin_layer) pushes an entry of its own
    /// that [`end_layer`](Self::end_layer), or a `restore()` reaching it,
    /// pops. The stack is bounded at 16,384 levels; a save past that is
    /// still paired with its restore, but nothing draws at that level and
    /// the changes made to the state there are discarded when it unwinds.
    pub fn save(&mut self) {
        if self.push_past_depth_limit(false) {
            return;
        }
        let state = self
            .state_stack
            .last()
            .map_or_else(State::default, |state| *state);

        self.state_stack.push(state);
    }

    /// Restores the previous render state.
    ///
    /// A layer opened by [`begin_layer`](Self::begin_layer) is an entry on
    /// the same stack, so a `restore()` with the layer's own entry on top
    /// closes the layer exactly as [`end_layer`](Self::end_layer) would
    /// (Skia's `saveLayer()` / `restore()` pairing). An unmatched restore at
    /// the base state is ignored.
    pub fn restore(&mut self) {
        if self.pop_past_depth_limit().is_some() {
            // A save or layer past the limit: nothing was drawn.
            return;
        }
        if self
            .layers
            .last()
            .is_some_and(|layer| layer.state_depth == self.state_stack.len())
        {
            self.end_layer();
            return;
        }
        if self.state_stack.len() == 1 {
            return;
        }
        self.pop_state();
    }

    /// Pops the state on top and the clips it owned.
    fn pop_state(&mut self) {
        self.state_stack.pop();
        let depth = self.state().clip_depth;
        self.pop_clips_to(depth);
    }

    /// Resets current state to default values. Does not affect the state stack.
    ///
    /// Clips added at this state level are dropped with the rest of the
    /// level's state; clips established by outer levels stay in force, as
    /// they would after a `restore()`.
    pub fn reset(&mut self) {
        // A reset discards pending layers along with the state (WPT
        // 2d.layer.reset); drawing continues where the outermost one began.
        // Entries past the depth limit go with them.
        self.overflow.clear();
        self.discard_open_layers();
        // The clip stack is shared across state levels: this level owns the
        // entries past the depth it inherited from its parent (none at the
        // base level). Resetting the recorded depth without dropping those
        // entries would leave the stencil plane clipping draws the state
        // says are unclipped.
        let inherited_depth = self
            .state_stack
            .len()
            .checked_sub(2)
            .map_or(0, |parent| self.state_stack[parent].clip_depth);
        *self.state_mut() = State {
            clip_depth: inherited_depth,
            ..State::default()
        };
        self.pop_clips_to(inherited_depth);
    }

    /// Saves the current state before calling the callback and restores it afterwards
    ///
    /// This is less error prone than remembering to match `save()` -> `restore()` calls
    pub fn save_with(&mut self, mut callback: impl FnMut(&mut Self)) {
        self.save();

        callback(self);

        self.restore();
    }

    // Render styles

    /// Sets the transparency applied to all rendered shapes.
    ///
    /// Already transparent paths will get proportionally more transparent as well.
    pub fn set_global_alpha(&mut self, alpha: f32) {
        self.state_mut().alpha = alpha;
    }

    /// The active axis-aligned rectangular scissor in target pixels, as x, y, width and height.
    #[doc(hidden)]
    pub fn device_scissor_bounds(&self) -> Option<[f32; 4]> {
        let scissor = self.state().scissor;
        scissor.extent?;
        let (width, height) = self.render_target_size();
        let rect = scissor.device_bounds(width, height)?;
        Some([rect.x, rect.y, rect.w, rect.h])
    }

    /// Device-space clips whose edges require coverage beyond an axis-aligned scissor.
    #[doc(hidden)]
    pub fn device_clip_boxes(&self) -> [Option<DeviceClipBox>; 3] {
        let shape = self.clip_shape().map(|(shape, _)| shape);
        let cut = self.clip_cut();
        let scissor = self.state().scissor;
        let scissor_bounds = self.device_scissor_bounds();
        let transformed_scissor = if scissor_bounds.is_none() {
            scissor.extent.map(|extent| clip::RoundedBox {
                frame: scissor.transform,
                extent,
                radii: [scissor.radius; 2],
            })
        } else {
            None
        };
        [shape, cut, transformed_scissor].map(|shape| {
            let shape = shape?;
            let Transform2D([_, b, c, ..]) = shape.frame;
            let redundant = b == 0.0
                && c == 0.0
                && shape.radii == [0.0; 2]
                && scissor_bounds.is_some_and(|[x, y, width, height]| {
                    let bounds = shape.bounds();
                    bounds.contains(x, y) && bounds.contains(x + width, y + height)
                });
            (!shape.pixel_aligned_rect() && !redundant).then_some(DeviceClipBox(shape))
        })
    }

    /// Reapply a device-space clip on the current target without changing the draw transform.
    #[doc(hidden)]
    pub fn clip_device_box(&mut self, clip: DeviceClipBox) {
        let previous = self.state().transform;
        self.state_mut().transform = clip.0.frame;
        self.clip_path(&clip.0.path(), FillRule::NonZero);
        self.state_mut().transform = previous;
    }

    /// Sets the composite operation.
    pub fn global_composite_operation(&mut self, op: CompositeOperation) {
        self.state_mut().composite_operation = CompositeOperationState::new(op);
    }

    /// Sets the composite operation with custom pixel arithmetic.
    pub fn global_composite_blend_func(
        &mut self,
        src_factor: BlendFactor,
        dst_factor: BlendFactor,
    ) {
        self.global_composite_blend_func_separate(src_factor, dst_factor, src_factor, dst_factor);
    }

    /// Sets the composite operation with custom pixel arithmetic for RGB and alpha components separately.
    pub fn global_composite_blend_func_separate(
        &mut self,
        src_rgb: BlendFactor,
        dst_rgb: BlendFactor,
        src_alpha: BlendFactor,
        dst_alpha: BlendFactor,
    ) {
        self.state_mut().composite_operation = CompositeOperationState {
            src_rgb,
            src_alpha,
            dst_rgb,
            dst_alpha,
        }
    }

    /// Sets a new render target. All drawing operations after this call will happen on the provided render target
    pub fn set_render_target(&mut self, target: RenderTarget) {
        if let RenderTarget::Image(id) = target
            && (self.pending_image_deletions.contains(&id) || self.images.info(id).is_none())
        {
            return;
        }
        if self.current_render_target != target {
            self.append_cmd(Command::new(CommandType::SetRenderTarget(target)));
            self.current_render_target = target;
        }
    }

    /// Anchor gradient dithering to the device pixel grid of a source image.
    /// The origin is that image's pixel coordinate at this render target's top left.
    #[doc(hidden)]
    pub fn set_gradient_dither_origin(&mut self, origin: Option<[f64; 2]>) -> Option<[f64; 2]> {
        let origin = origin
            .filter(|origin| origin.iter().all(|coordinate| coordinate.is_finite()))
            .map(|origin| origin.map(|coordinate| coordinate.round().rem_euclid(256.0)));
        std::mem::replace(&mut self.gradient_dither_origin, origin)
    }

    #[doc(hidden)]
    pub fn gradient_dither_origin(&self) -> Option<[f64; 2]> {
        self.gradient_dither_origin
    }

    /// Whether an ancestor is already collecting this canvas's geometry.
    #[doc(hidden)]
    pub fn has_batch_root(&self) -> bool {
        self.batch_root.is_some()
    }

    /// Install a local geometry boundary. Restore the returned root when
    /// leaving the subtree, including after a failed paint.
    #[doc(hidden)]
    pub fn replace_batch_root(
        &mut self,
        root: Option<std::sync::Arc<renderer::BatchRoot>>,
    ) -> Option<std::sync::Arc<renderer::BatchRoot>> {
        std::mem::replace(&mut self.batch_root, root)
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

    // Images

    /// Allocates an empty image with the provided domensions and format.
    pub fn create_image_empty(
        &mut self,
        width: usize,
        height: usize,
        format: PixelFormat,
        flags: ImageFlags,
    ) -> Result<ImageId, ErrorKind> {
        let info = ImageInfo::new(flags, width, height, format);

        self.images.alloc(&mut self.renderer, info)
    }

    /// Allocates an image that wraps the given backend-specific texture.
    /// Use this function to import native textures into the rendering of a scene
    /// with this painter.
    ///
    /// It is necessary to call `[Self::delete_image`] to free XRack painter specific
    /// book-keeping data structures, the underlying backend-specific texture memory
    /// will not be freed. It is the caller's responsible to delete it.
    ///
    /// With the OpenGL renderer, the texture must belong to the same OpenGL context,
    /// or in the browser, the same WebGL context as the canvas that the renderer draws into.
    pub fn create_image_from_native_texture(
        &mut self,
        texture: T::NativeTexture,
        info: ImageInfo,
    ) -> Result<ImageId, ErrorKind> {
        self.images
            .register_native_texture(&mut self.renderer, texture, info)
    }

    /// Allocates an image that wraps the given backend-specific texture.
    /// Use this function to import native textures marked as external into the
    /// rendering of a scene with this painter.
    ///
    /// It is necessary to call `[Self::delete_image`] to free XRack painter specific
    /// book-keeping data structures, the underlying backend-specific texture memory
    /// will not be freed. It is the caller's responsible to delete it.
    pub fn create_image_from_external_texture(
        &mut self,
        texture: T::ExternalTexture,
        info: ImageInfo,
    ) -> Result<ImageId, ErrorKind> {
        self.images
            .register_external_texture(&mut self.renderer, texture, info)
    }

    /// Creates image from specified image data.
    pub fn create_image<'a, S: Into<ImageSource<'a>>>(
        &mut self,
        src: S,
        flags: ImageFlags,
    ) -> Result<ImageId, ErrorKind> {
        let src = src.into();
        let size = src.dimensions();
        let id = self.create_image_empty(size.width, size.height, src.format(), flags)?;
        self.images.update(&mut self.renderer, id, src, 0, 0)?;
        Ok(id)
    }

    /// Returns the native texture of an image given its ID.
    pub fn get_native_texture(&self, id: ImageId) -> Result<T::NativeTexture, ErrorKind> {
        self.get_image(id)
            .ok_or(ErrorKind::ImageIdNotFound)
            .and_then(|image| self.renderer.get_native_texture(image))
    }

    /// Retrieves a reference to the image with the specified ID.
    pub fn get_image(&self, id: ImageId) -> Option<&T::Image> {
        if self.pending_image_deletions.contains(&id) {
            return None;
        }
        self.images.get(id)
    }

    /// Retrieves a mutable reference to the image with the specified ID.
    pub fn get_image_mut(&mut self, id: ImageId) -> Option<&mut T::Image> {
        if self.pending_image_deletions.contains(&id) {
            return None;
        }
        self.images.get_mut(id)
    }

    /// Resizes an image to the new provided dimensions.
    pub fn realloc_image(
        &mut self,
        id: ImageId,
        width: usize,
        height: usize,
        format: PixelFormat,
        flags: ImageFlags,
    ) -> Result<(), ErrorKind> {
        if self.pending_image_deletions.contains(&id) || self.transients.owns(id) {
            return Err(ErrorKind::ImageIdNotFound);
        }
        let info = ImageInfo::new(flags, width, height, format);
        self.images.realloc(&mut self.renderer, id, info)?;
        if let Some(plane) = self.clip_planes.get_mut(&RenderTarget::Image(id)) {
            plane.dirty = true;
        }
        Ok(())
    }

    /// Updates image data specified by image handle.
    pub fn update_image<'a, S: Into<ImageSource<'a>>>(
        &mut self,
        id: ImageId,
        src: S,
        x: usize,
        y: usize,
    ) -> Result<(), ErrorKind> {
        if self.pending_image_deletions.contains(&id) || self.transients.owns(id) {
            return Err(ErrorKind::ImageIdNotFound);
        }
        self.images.update(&mut self.renderer, id, src.into(), x, y)
    }

    /// Deletes an image at the next flush, after earlier commands are encoded.
    /// An open layer borrowing it as a mask or a blend backdrop keeps it
    /// through that layer's composite and the following flush. A layer's own
    /// store is the canvas's, not the caller's: it is left alone here and by
    /// [`realloc_image`](Self::realloc_image) and
    /// [`update_image`](Self::update_image).
    pub fn delete_image(&mut self, id: ImageId) {
        self.defer_image_deletion(id);
    }

    /// Returns image info
    pub fn image_info(&self, id: ImageId) -> Result<ImageInfo, ErrorKind> {
        if self.pending_image_deletions.contains(&id) {
            return Err(ErrorKind::ImageIdNotFound);
        }
        if let Some(info) = self.images.info(id) {
            Ok(info)
        } else {
            Err(ErrorKind::ImageIdNotFound)
        }
    }

    /// Returns the size in pixels of the image for the specified id.
    pub fn image_size(&self, id: ImageId) -> Result<(usize, usize), ErrorKind> {
        let info = self.image_info(id)?;
        Ok((info.width(), info.height()))
    }

    // Transforms

    /// Resets current transform to a identity matrix.
    pub fn reset_transform(&mut self) {
        self.state_mut().transform = Transform2D::identity();
    }

    #[allow(clippy::many_single_char_names)]
    /// Premultiplies current coordinate system by specified transform.
    pub fn set_transform(&mut self, transform: &Transform2D) {
        self.state_mut().transform.premultiply(transform);
    }

    /// Translates the current coordinate system.
    pub fn translate(&mut self, x: f32, y: f32) {
        let t = Transform2D::translation(x, y);
        self.state_mut().transform.premultiply(&t);
    }

    /// Rotates the current coordinate system. Angle is specified in radians.
    pub fn rotate(&mut self, angle: f32) {
        let t = Transform2D::rotation(angle);
        self.state_mut().transform.premultiply(&t);
    }

    /// Scales the current coordinate system.
    pub fn scale(&mut self, x: f32, y: f32) {
        let t = Transform2D::scaling(x, y);
        self.state_mut().transform.premultiply(&t);
    }

    /// Skews the current coordinate system along X axis. Angle is specified in radians.
    pub fn skew_x(&mut self, angle: f32) {
        let mut t = Transform2D::identity();
        t.skew_x(angle);
        self.state_mut().transform.premultiply(&t);
    }

    /// Skews the current coordinate system along Y axis. Angle is specified in radians.
    pub fn skew_y(&mut self, angle: f32) {
        let mut t = Transform2D::identity();
        t.skew_y(angle);
        self.state_mut().transform.premultiply(&t);
    }

    /// Returns the current transformation matrix
    pub fn transform(&self) -> Transform2D {
        self.state().transform
    }

    // Scissoring

    /// Sets the current scissor rectangle.
    ///
    /// The scissor rectangle is transformed by the current transform.
    pub fn scissor(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.rounded_scissor(x, y, w, h, 0.0);
    }

    /// Sets the current rounded scissor rectangle.
    ///
    /// The scissor rectangle is transformed by the current transform.
    pub fn rounded_scissor(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let state = self.state_mut();

        let w = w.max(0.0);
        let h = h.max(0.0);

        let mut transform = Transform2D::translation(x + w * 0.5, y + h * 0.5);
        transform *= state.transform;
        state.scissor.transform = transform;

        state.scissor.extent = Some([w * 0.5, h * 0.5]);
        state.scissor.radius = r.max(0.0).min(w * 0.5).min(h * 0.5);
    }

    /// Intersects current scissor rectangle with the specified rectangle.
    ///
    /// The scissor rectangle is transformed by the current transform.
    /// Note: in case the rotation of previous scissor rect differs from
    /// the current one, the intersection will be done between the specified
    /// rectangle and the previous scissor rectangle transformed in the current
    /// transform space. The resulting shape is always rectangle.
    pub fn intersect_scissor(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.intersect_rounded_scissor(x, y, w, h, 0.0);
    }

    /// Intersects current scissor rectangle with the specified rounded rectangle.
    ///
    /// The resulting rounded corners are exact when this is the first active
    /// scissor or when the previous clip is a containing rectangle with the same
    /// transform. Other intersections fall back to rectangular scissoring.
    pub fn intersect_rounded_scissor(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let tolerance = self.dist_tol;
        let state = self.state_mut();

        // If no previous scissor has been set, set the scissor as current scissor.
        let Some(extent) = state.scissor.extent else {
            self.rounded_scissor(x, y, w, h, r);
            return;
        };

        // Transform the current scissor rect into current transform space.
        // If there is difference in rotation, this will be approximation.

        let Transform2D([a, b, c, d, tx, ty]) = state.scissor.transform / state.transform;

        let ex = extent[0];
        let ey = extent[1];

        let tex = ex * a.abs() + ey * c.abs();
        let tey = ex * b.abs() + ey * d.abs();

        let rect = Rect::new(tx - tex, ty - tey, tex * 2.0, tey * 2.0);
        let res = rect.intersect(Rect::new(x, y, w, h));

        let requested = Rect::new(x, y, w, h);
        let requested_contains_existing = requested.x <= rect.x + tolerance
            && requested.y <= rect.y + tolerance
            && rect.x + rect.w <= requested.x + requested.w + tolerance
            && rect.y + rect.h <= requested.y + requested.h + tolerance;
        if r <= 0.0 && state.scissor.radius > 0.0 && requested_contains_existing {
            return;
        }

        if r <= 0.0 && state.scissor.radius > 0.0 {
            let radius = state.scissor.radius;
            let contains_point = |x: f32, y: f32| {
                let left = rect.x + radius;
                let right = rect.x + rect.w - radius;
                let top = rect.y + radius;
                let bottom = rect.y + rect.h - radius;
                let dx = if x < left {
                    left - x
                } else if x > right {
                    x - right
                } else {
                    0.0
                };
                let dy = if y < top {
                    top - y
                } else if y > bottom {
                    y - bottom
                } else {
                    0.0
                };
                dx * dx + dy * dy <= (radius + tolerance) * (radius + tolerance)
            };
            let rounded_contains_requested = contains_point(requested.x, requested.y)
                && contains_point(requested.x + requested.w, requested.y)
                && contains_point(requested.x, requested.y + requested.h)
                && contains_point(requested.x + requested.w, requested.y + requested.h);
            if rounded_contains_requested {
                self.scissor(res.x, res.y, res.w, res.h);
            } else {
                self.rounded_scissor(res.x, res.y, res.w, res.h, radius);
            }
            return;
        }

        let contains_requested = rect.x <= requested.x + tolerance
            && rect.y <= requested.y + tolerance
            && requested.x + requested.w <= rect.x + rect.w + tolerance
            && requested.y + requested.h <= rect.y + rect.h + tolerance;
        if contains_requested {
            self.rounded_scissor(requested.x, requested.y, requested.w, requested.h, r);
        } else {
            self.scissor(res.x, res.y, res.w, res.h);
        }
    }

    /// Reset and disables scissoring.
    pub fn reset_scissor(&mut self) {
        self.state_mut().scissor = Scissor::default();
    }

    // Paths

    /// Returns true if the specified point (x,y) is in the provided path, and false otherwise.
    pub fn contains_point(&self, path: &Path, x: f32, y: f32, fill_rule: FillRule) -> bool {
        let transform = self.state().transform;

        // The path cache saves a flattened and transformed version of the path.
        let path_cache = path.cache(&transform, self.tess_tol, self.dist_tol);

        // Early out if path is outside the canvas bounds
        if path_cache.bounds.maxx < 0.0
            || path_cache.bounds.minx > self.width() as f32
            || path_cache.bounds.maxy < 0.0
            || path_cache.bounds.miny > self.height() as f32
        {
            return false;
        }

        path_cache.contains_point(x, y, fill_rule)
    }

    /// Return the bounding box for a Path
    pub fn path_bbox(&self, path: &Path) -> Bounds {
        let transform = self.state().transform;

        // The path cache saves a flattened and transformed version of the path.
        let path_cache = path.cache(&transform, self.tess_tol, self.dist_tol);

        path_cache.bounds
    }

    /// Fills the provided Path with the specified Paint.
    pub fn fill_path(&mut self, path: &Path, paint: &Paint) {
        self.fill_path_internal(
            path,
            None,
            &paint.flavor,
            paint.shape_anti_alias,
            paint.fill_rule,
        );
    }

    /// Fills `path` with its points mapped through `path_transform` and then
    /// through the current transform. The paint's coordinates are mapped
    /// through the current transform only. `render_direct()` passes the
    /// transform that places a glyph's outline in its run.
    fn fill_path_internal(
        &mut self,
        path: &Path,
        path_transform: Option<&Transform2D>,
        paint_flavor: &PaintFlavor,
        anti_alias: bool,
        fill_rule: FillRule,
    ) {
        self.reconcile_current_clip_plane();
        let mut paint_flavor = paint_flavor.clone();
        let paint_transform = self.state().transform;
        let transform = path_transform.map_or(paint_transform, |t| *t * paint_transform);

        let canvas_width = self.width();
        let canvas_height = self.height();

        // Draw the drop shadow (if any) under the fill. The closure re-enters
        // fill_path_internal with the *real* paint so render_shadow can build the
        // shadow from the source's true per-pixel alpha; render_shadow temporarily
        // disables shadows in the state so this does not recurse. This runs in its
        // own scope so the path cache's RefMut borrow is released before the path
        // is cloned (cloning a Path while its cache is borrowed would panic).
        if self.shadow_enabled() {
            let bounds = {
                let cache = path.cache(&transform, self.tess_tol, self.dist_tol);
                cache.bounds
            };
            // Only skip when even the offset+blurred shadow cannot reach the
            // target; an off-screen shape may still cast an on-screen shadow.
            if self.shadow_could_be_visible(bounds) {
                let path = path.clone();
                let shadow_flavor = paint_flavor.clone();
                self.render_shadow(bounds, move |canvas| {
                    canvas.fill_path_internal(
                        &path,
                        path_transform,
                        &shadow_flavor,
                        anti_alias,
                        fill_rule,
                    );
                });
            }
        }

        // The path cache saves a flattened and transformed version of the path.
        let bounds = path.cache(&transform, self.tess_tol, self.dist_tol).bounds;

        // Early out if path is outside the canvas bounds
        if bounds.maxx < 0.0
            || bounds.minx > canvas_width as f32
            || bounds.maxy < 0.0
            || bounds.miny > canvas_height as f32
        {
            return;
        }

        // Apply global alpha
        paint_flavor.mul_alpha(self.state().alpha);

        // Coverage masks integrate device-space edges and corners. Legacy
        // drawing uses them for thin fills. Operations that affect pixels
        // outside the geometry cannot draw the mask's entire quad.
        if anti_alias && self.state().composite_operation.takes_coverage() {
            let mut path_cache = path.cache(&transform, self.tess_tol, self.dist_tol);
            if let Some(clips) = self.device_outline_clips(bounds)
                && self.fill_clipped_device_outline(
                    &mut path_cache,
                    &clips,
                    &paint_transform,
                    &paint_flavor,
                    fill_rule,
                    false,
                )
            {
                return;
            }
            if self.fill_masks.enabled()
                && !(self.device_pixel_coverage && path_cache.is_upright_rect())
            {
                let area = (bounds.maxx - bounds.minx) * (bounds.maxy - bounds.miny);
                // A compound shape has one fill. Accumulating the opacity
                // of its fringes independently produces different colors
                // when the same geometry is painted into a coverage mask.
                let compound = path_transform.is_none() && path_cache.contours.len() > 1;
                let resolve_winding = compound
                    || self.device_pixel_coverage
                        && (path_cache.contours.len() > 1
                            || !path_cache.mean_width(fill_rule).convex);
                let drawn = if area <= THIN_FILL_SPAN {
                    (self.device_pixel_coverage
                        || compound
                        || clip::is_thin(path_cache.mean_width(fill_rule)))
                        && self.fill_through_mask(
                            path,
                            &mut path_cache,
                            &transform,
                            &paint_transform,
                            &paint_flavor,
                            fill_rule,
                            resolve_winding,
                            None,
                        )
                } else if self.device_pixel_coverage {
                    let clip =
                        self.draw_clip(|| bounds, Some((&path_cache, self.coverage_fringe())));
                    self.fill_through_tiled_masks(
                        &mut path_cache,
                        &paint_transform,
                        &paint_flavor,
                        fill_rule,
                        resolve_winding,
                        Some(&clip),
                    )
                } else {
                    false
                };
                if drawn {
                    return;
                }
            }
        }

        let mut shared = None;
        let (clip, path_cache, fringe_width) =
            self.fill_outline(path, &transform, anti_alias, fill_rule, &mut shared);

        // The outline already includes any shared edge with a rectangular
        // clip. Mask its actual rectangle so corner coverage is the area of
        // the rectangle in the pixel, including when both edges are partial.
        if self.device_pixel_coverage
            && fringe_width > 0.0
            && self.fill_masks.enabled()
            && self.state().composite_operation.takes_coverage()
            && path_cache.is_upright_rect()
        {
            let b = path_cache.bounds;
            let (width, height) = (b.maxx - b.minx, b.maxy - b.miny);
            let partial_x = b.minx.fract() != 0.0 || b.maxx.fract() != 0.0;
            let partial_y = b.miny.fract() != 0.0 || b.maxy.fract() != 0.0;
            if width * height <= THIN_FILL_SPAN
                && (width.min(height) < ANTIALIAS_FRINGE || partial_x && partial_y)
            {
                let mut rect = Path::new();
                rect.rect(b.minx, b.miny, width, height);
                let device = Transform2D::identity();
                let mut cache = rect.cache(&device, self.tess_tol, self.dist_tol);
                if self.fill_through_mask(
                    &rect,
                    &mut cache,
                    &device,
                    &paint_transform,
                    &paint_flavor,
                    fill_rule,
                    false,
                    Some(&clip),
                ) {
                    return;
                }
            }
        }

        // Detect if this path fill is in fact just an unclipped image copy.
        if let (Some(path_rect), Some(scissor_rect), true, true) = (
            path_cache.path_fill_is_rect(),
            clip.scissor
                .as_rect(canvas_width as f32, canvas_height as f32),
            paint_flavor.is_straight_tinted_image(anti_alias),
            // The unclipped blit bypasses the stencil clip plane and the
            // clip shape (the #292 rounded-scissor precedent): route clipped
            // blits through the normal masked path.
            !self.clip_active() && clip.shape.is_none() && clip.mask.is_none(),
        ) {
            // Device-space scissors can be translation-only at any scale. A
            // cropped blit drops the fractional edge that the shader would
            // blend. Keep pixel-center clipping for the legacy 1x painter.
            let legacy_pixel_center_clip =
                !self.device_pixel_coverage && self.device_px_ratio <= 1.0;
            let aligned = [
                scissor_rect.x,
                scissor_rect.y,
                scissor_rect.x + scissor_rect.w,
                scissor_rect.y + scissor_rect.h,
            ]
            .into_iter()
            .all(|edge| edge.fract() == 0.0);
            if legacy_pixel_center_clip || aligned {
                if let Some(intersection) = path_rect.intersection(&scissor_rect) {
                    self.render_unclipped_image_blit(
                        &intersection,
                        &paint_transform,
                        &paint_flavor,
                    );
                }
                return;
            }
        }

        self.emit_path_fill(
            &path_cache,
            &paint_transform,
            &paint_flavor,
            fill_rule,
            &clip,
            fringe_width,
        );
    }

    fn emit_path_fill(
        &mut self,
        path_cache: &PathCache,
        paint_transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        fill_rule: FillRule,
        clip: &DrawClip,
        fringe_width: f32,
    ) {
        // GPU uniforms
        let flavor = if path_cache.is_convex() {
            let params = Params::new(
                &self.images,
                paint_transform,
                paint_flavor,
                &GlyphTexture::default(),
                &clip.scissor,
                self.coverage_fringe(),
                self.coverage_fringe(),
                -1.0,
            )
            .with_clip(clip);

            CommandType::ConvexFill { params }
        } else {
            let stencil_params = Params::stencil().with_hard_clip_mask(clip);

            let fill_params = Params::new(
                &self.images,
                paint_transform,
                paint_flavor,
                &GlyphTexture::default(),
                &clip.scissor,
                self.coverage_fringe(),
                self.coverage_fringe(),
                -1.0,
            )
            .with_clip(clip);

            CommandType::ConcaveFill {
                stencil_params,
                fill_params,
            }
        };

        // GPU command
        let mut cmd = Command::new(flavor);
        cmd.fill_rule = fill_rule;
        cmd.composite_operation = self.state().composite_operation;

        if let PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(*id);
        } else if let Some(paint::GradientColors::MultiStop { stops }) =
            paint_flavor.gradient_colors()
        {
            cmd.image = self
                .gradients
                .lookup_or_add(stops, &mut self.images, &mut self.renderer)
                .ok();
        }

        self.push_fill(&mut cmd, path_cache, fringe_width);
        self.append_cmd(cmd);
    }

    /// Expands a fill of `path` under `transform` into its fans and fringes.
    /// Returns what clips the fill, the expanded outline and the fringe's width.
    /// The outline is the path, or the rect it shares with the clip, kept in `shared`.
    fn fill_outline<'a>(
        &mut self,
        path: &'a Path,
        transform: &Transform2D,
        anti_alias: bool,
        fill_rule: FillRule,
        shared: &'a mut Option<Path>,
    ) -> (DrawClip, RefMut<'a, PathCache>, f32) {
        let mut path_cache = path.cache(transform, self.tess_tol, self.dist_tol);
        let (clip, rect) = self.fill_clip(
            || path_cache.bounds,
            Some((&path_cache, 0.0)),
            anti_alias.then_some((path, transform)),
        );
        // An upright rect under an upright clip shape is filled as the rect
        // the two share, or as the shape it covers: an edge they have in
        // common is antialiased once, by the rect's fringe or by the shape.
        let (rect, fringed) = match rect {
            Some(RectFill::Shared(rect)) => (Some(rect), anti_alias),
            Some(RectFill::Covered(rect)) => (Some(rect), false),
            None => (None, anti_alias),
        };
        if let Some(rect) = rect {
            drop(path_cache);
            path_cache =
                shared
                    .insert(rect.path())
                    .cache(&rect.frame, self.tess_tol, self.dist_tol);
        }

        // Every covered pixel of grid-aligned rectangles has full
        // coverage. Fringes of a compound path can overlap its stencil
        // edges at a one-pixel corner, even though no pixel is partial.
        let pixel_aligned = fringed
            && path_cache.pixel_aligned_rectangles()
            && !path.verbs().any(|verb| matches!(verb, Verb::BezierTo(..)));
        let fringe_width = if fringed && !pixel_aligned {
            self.coverage_fringe()
        } else {
            0.0
        };
        path_cache.expand_fill(fringe_width, LineJoin::Miter, 2.4, fill_rule);
        (clip, path_cache, fringe_width)
    }

    /// Pushes the vertices of `path_cache`'s fill, expanded with a fringe of
    /// `fringe_width`, as `cmd`'s drawables, and for a concave fill the
    /// quad covering it.
    fn push_fill(&mut self, cmd: &mut Command, path_cache: &PathCache, fringe_width: f32) {
        // All verts from all shapes are kept in a single buffer here in the canvas.
        // Drawable struct is used to describe the range of vertices each draw call will operate on
        let mut offset = self.verts.len();

        cmd.drawables.reserve(path_cache.contours.len());
        for contour in &path_cache.contours {
            let mut drawable = Drawable::default();

            // Fill commands can have both fill and stroke vertices. Fill vertices are used to fill
            // the body of the shape while stroke vertices are used to prodice antialiased edges

            if let Some((&hub, rim)) = contour.fill.split_first() {
                // A driver may split a fan longer than MAX_FAN about the wrong vertex (Mesa's
                // vc4 does), so a longer one goes as several about the same first vertex.
                let mut rim = rim;
                while rim.len() >= MAX_FAN {
                    cmd.drawables.push(Drawable {
                        fill_verts: Some((offset, MAX_FAN)),
                        ..Drawable::default()
                    });
                    self.verts.push(hub);
                    self.verts.extend_from_slice(&rim[..MAX_FAN - 1]);
                    offset += MAX_FAN;
                    // The next fan starts at this one's last vertex.
                    rim = &rim[MAX_FAN - 2..];
                }
                drawable.fill_verts = Some((offset, 1 + rim.len()));
                self.verts.push(hub);
                self.verts.extend_from_slice(rim);
                offset += 1 + rim.len();
            }

            if !contour.stroke.is_empty() {
                drawable.stroke_verts = Some((offset, contour.stroke.len()));
                self.verts.extend_from_slice(&contour.stroke);
                offset += contour.stroke.len();
            }

            cmd.drawables.push(drawable);
        }

        if !path_cache.is_convex() {
            // Concave shapes are first filled by writing to a stencil buffer and then drawing a quad
            // over the shape area with stencil test enabled to produce the final fill. These are
            // the verts needed for the covering quad
            self.verts.push(Vertex::new(
                path_cache.bounds.maxx + fringe_width,
                path_cache.bounds.maxy + fringe_width,
                0.5,
                1.0,
            ));
            self.verts.push(Vertex::new(
                path_cache.bounds.maxx + fringe_width,
                path_cache.bounds.miny - fringe_width,
                0.5,
                1.0,
            ));
            self.verts.push(Vertex::new(
                path_cache.bounds.minx - fringe_width,
                path_cache.bounds.maxy + fringe_width,
                0.5,
                1.0,
            ));
            self.verts.push(Vertex::new(
                path_cache.bounds.minx - fringe_width,
                path_cache.bounds.miny,
                0.5,
                1.0,
            ));

            cmd.triangles_verts = Some((offset, 4));
        }
    }

    /// Strokes the provided Path with the specified Paint.
    pub fn stroke_path(&mut self, path: &Path, paint: &Paint) {
        self.stroke_path_internal(
            path,
            None,
            &paint.flavor,
            paint.shape_anti_alias,
            &paint.stroke,
        );
    }

    /// Strokes `path` with its points mapped through `path_transform` and then
    /// through the current transform. The paint's coordinates are mapped
    /// through the current transform only, as in
    /// [`fill_path_internal`](Self::fill_path_internal). The line width
    /// and the dash lengths of `stroke` are in the path's own coordinates, so
    /// both transforms scale them.
    fn stroke_path_internal(
        &mut self,
        path: &Path,
        path_transform: Option<&Transform2D>,
        paint_flavor: &PaintFlavor,
        anti_alias: bool,
        stroke: &StrokeSettings,
    ) {
        self.reconcile_current_clip_plane();
        let mut paint_flavor = paint_flavor.clone();
        let paint_transform = self.state().transform;
        let transform = path_transform.map_or(paint_transform, |t| *t * paint_transform);
        let fringe_width = if anti_alias {
            ANTIALIAS_FRINGE
        } else {
            self.coverage_fringe()
        };

        if !stroke.line_dash.is_empty() {
            let dashed_path = path.dashed_with_tolerance(
                &stroke.line_dash,
                stroke.line_dash_offset,
                self.tess_tol,
            );
            if dashed_path.is_empty() {
                return;
            }

            let mut solid_stroke = stroke.clone();
            solid_stroke.line_dash.clear();
            solid_stroke.line_dash_offset = 0.0;
            self.stroke_path_internal(
                &dashed_path,
                path_transform,
                &paint_flavor,
                anti_alias,
                &solid_stroke,
            );
            return;
        }

        // Draw the drop shadow (if any) under the stroke. The path-cache bounds
        // only cover the centerline, so expand them by the device-space stroke
        // half-width before handing them to render_shadow. This runs in its own
        // scope so the cache's RefMut borrow is released before the path is cloned
        // (cloning a Path while its cache is borrowed would panic). render_shadow
        // disables shadows in the state, so re-entering stroke does not recurse.
        if self.shadow_enabled() {
            let centerline = {
                let cache = path.stroke_cache(&transform, self.tess_tol, self.dist_tol);
                cache.bounds
            };
            let half = (stroke.line_width * transform.average_scale()).max(fringe_width) * 0.5;
            let mut bounds = centerline;
            bounds.minx -= half;
            bounds.miny -= half;
            bounds.maxx += half;
            bounds.maxy += half;
            // Skip only when even the offset+blurred shadow cannot reach the
            // render target. The offset and blur spread can pull a shadow back
            // on-screen for a shape whose own bounds are off-screen, so we must
            // not cull on the shape's bounds alone.
            if self.shadow_could_be_visible(bounds) {
                let path = path.clone();
                let stroke = stroke.clone();
                let shadow_flavor = paint_flavor.clone();
                self.render_shadow(bounds, move |canvas| {
                    canvas.stroke_path_internal(
                        &path,
                        path_transform,
                        &shadow_flavor,
                        anti_alias,
                        &stroke,
                    );
                });
            }
        }

        // The path cache saves a flattened and transformed version of the path.
        let mut path_cache = path.stroke_cache(&transform, self.tess_tol, self.dist_tol);
        let mut line_width = (stroke.line_width * transform.average_scale()).max(0.0);
        let reach = if self.device_pixel_coverage {
            stroke.reach(line_width.max(fringe_width)) + fringe_width
        } else {
            0.0
        };

        // The centerline can be outside the target while a cap or join
        // still reaches it.
        if path_cache.bounds.maxx + reach < 0.0
            || path_cache.bounds.minx - reach > self.width() as f32
            || path_cache.bounds.maxy + reach < 0.0
            || path_cache.bounds.miny - reach > self.height() as f32
        {
            return;
        }

        // Compound strokes share fringe pixels. Resolve their union for
        // small paths so a translucent edge is blended only once, whether
        // painted directly or into a reusable mask.
        let bounds = path_cache.bounds;
        let compound = path_transform.is_none()
            && stroke.stencil_strokes
            && path_cache.contours.len() > 1
            && (bounds.maxx - bounds.minx) * (bounds.maxy - bounds.miny) <= THIN_FILL_SPAN
            && self.fill_masks.enabled();
        if (self.device_pixel_coverage || compound)
            && anti_alias
            && self.state().composite_operation.takes_coverage()
        {
            let centerline = path_cache.bounds;
            let reach = stroke.reach(line_width);
            let clips = self.device_outline_clips(Bounds {
                minx: centerline.minx - reach,
                miny: centerline.miny - reach,
                maxx: centerline.maxx + reach,
                maxy: centerline.maxy + reach,
            });
            let mask_stroke = line_width < fringe_width || compound;
            let outline = path_cache
                .flat_stroke_outline(
                    line_width,
                    [stroke.line_cap_start, stroke.line_cap_end],
                    stroke.stencil_strokes,
                    clips.is_some(),
                )
                .map(|(outline, mask)| (outline, mask || compound, false))
                .or_else(|| {
                    if clips.is_none() && !(mask_stroke && self.fill_masks.enabled()) {
                        return None;
                    }
                    let outline = path_cache.stroke_triangles(
                        line_width,
                        stroke,
                        self.tess_tol * clip::MASK_TESSELLATION,
                    )?;
                    Some((outline, mask_stroke, true))
                });
            if let Some((outline, needs_mask, union)) = outline
                && (clips.is_some() || self.fill_masks.enabled())
            {
                let device = Transform2D::identity();
                let mut cache = outline.cache(&device, self.tess_tol, self.dist_tol);
                let bounds = cache.bounds;
                let rule = FillRule::NonZero;
                let mut mask_paint = paint_flavor.clone();
                mask_paint.mul_alpha(self.state().alpha);
                // The miter limit only bounds how far a join could reach.
                // Keep the normal coverage if the expanded stroke fits.
                if let Some(clips) = &clips
                    && clips.cuts_bounds(bounds, self.coverage_fringe())
                    && self.fill_clipped_device_outline(
                        &mut cache,
                        clips,
                        &paint_transform,
                        &mask_paint,
                        rule,
                        union,
                    )
                {
                    return;
                }
                if needs_mask && self.fill_masks.enabled() {
                    let area = (bounds.maxx - bounds.minx) * (bounds.maxy - bounds.miny);
                    let drawn = if area <= THIN_FILL_SPAN {
                        self.fill_through_mask(
                            &outline,
                            &mut cache,
                            &device,
                            &paint_transform,
                            &mask_paint,
                            rule,
                            true,
                            None,
                        )
                    } else {
                        self.fill_through_tiled_masks(
                            &mut cache,
                            &paint_transform,
                            &mask_paint,
                            rule,
                            true,
                            None,
                        )
                    };
                    if drawn {
                        return;
                    }
                }
            }
        }

        if (anti_alias || !self.device_pixel_coverage) && line_width < fringe_width {
            // A stroke thinner than the fringe is drawn at fringe width with its
            // alpha scaled by the ratio, so it puts down the ink its area calls
            // for: a fringe-wide stroke integrates to one pixel per unit length,
            // so a w-pixel line carries w. That is the linear coverage Skia's
            // hairline path applies (SkDrawTreatAAStrokeAsHairline scales the
            // paint alpha by the device width); nanovg squared the ratio, which
            // left a 0.5 px line at a quarter of its coverage.
            let alpha = (line_width / fringe_width).clamp(0.0, 1.0);

            paint_flavor.mul_alpha(alpha);
            line_width = fringe_width;
        }

        paint_flavor.mul_alpha(self.state().alpha);

        let reach = stroke.reach(line_width);
        let clip = self.draw_clip(
            || Bounds {
                minx: path_cache.bounds.minx - reach,
                miny: path_cache.bounds.miny - reach,
                maxx: path_cache.bounds.maxx + reach,
                maxy: path_cache.bounds.maxy + reach,
            },
            Some((&path_cache, reach)),
        );

        // Calculate stroke vertices.
        // expand_stroke will fill path_cache.contours[].stroke with vertex data for the GPU
        path_cache.expand_stroke(
            line_width * 0.5,
            if anti_alias { fringe_width } else { 0.0 },
            stroke.line_cap_start,
            stroke.line_cap_end,
            stroke.line_join,
            stroke.miter_limit,
            self.tess_tol,
        );

        // Hard strokes use a constant coverage coordinate. Keep the shader
        // multiplier at least one without widening their geometry.
        let coverage_width = line_width.max(fringe_width);
        let params = Params::new(
            &self.images,
            &paint_transform,
            &paint_flavor,
            &GlyphTexture::default(),
            &clip.scissor,
            coverage_width,
            fringe_width,
            -1.0,
        )
        .with_clip(&clip);

        let flavor = if stroke.stencil_strokes {
            let params2 = Params::new(
                &self.images,
                &paint_transform,
                &paint_flavor,
                &GlyphTexture::default(),
                &clip.scissor,
                coverage_width,
                fringe_width,
                1.0 - 0.5 / 255.0,
            )
            .with_clip(&clip);

            CommandType::StencilStroke {
                params1: params,
                params2,
            }
        } else {
            CommandType::Stroke { params }
        };

        // GPU command
        let mut cmd = Command::new(flavor);
        cmd.composite_operation = self.state().composite_operation;

        if let PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(id);
        } else if let Some(paint::GradientColors::MultiStop { stops }) =
            paint_flavor.gradient_colors()
        {
            cmd.image = self
                .gradients
                .lookup_or_add(stops, &mut self.images, &mut self.renderer)
                .ok();
        }

        // All verts from all shapes are kept in a single buffer here in the canvas.
        // Drawable struct is used to describe the range of vertices each draw call will operate on
        let mut offset = self.verts.len();

        cmd.drawables.reserve_exact(path_cache.contours.len());
        for contour in &path_cache.contours {
            let mut drawable = Drawable::default();

            if !contour.stroke.is_empty() {
                drawable.stroke_verts = Some((offset, contour.stroke.len()));
                self.verts.extend_from_slice(&contour.stroke);
                offset += contour.stroke.len();
            }

            cmd.drawables.push(drawable);
        }

        self.append_cmd(cmd);
    }

    /// After a flush the renderer starts the next command stream on the
    /// screen target; if drawing is currently redirected (an open layer, or a
    /// caller-selected image target), the redirect must be re-issued so the
    /// next frame's commands keep landing where the canvas state says.
    fn reissue_render_target_after_flush(&mut self) {
        if self.current_render_target != RenderTarget::Screen {
            self.append_cmd(Command::new(CommandType::SetRenderTarget(
                self.current_render_target,
            )));
        }
    }

    fn render_unclipped_image_blit(
        &mut self,
        target_rect: &Rect,
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
    ) {
        self.reconcile_current_clip_plane();
        let scissor = self.state().scissor;

        let mut params = Params::new(
            &self.images,
            transform,
            paint_flavor,
            &GlyphTexture::default(),
            &scissor,
            0.,
            0.,
            -1.0,
        );
        params.shader_type = ShaderType::TextureCopyUnclipped;

        let mut cmd = Command::new(CommandType::Triangles { params });
        cmd.composite_operation = self.state().composite_operation;

        let x0 = target_rect.x;
        let y0 = target_rect.y;
        let x1 = x0 + target_rect.w;
        let y1 = y0 + target_rect.h;

        let (p0, p1) = (x0, y0);
        let (p2, p3) = (x1, y0);
        let (p4, p5) = (x1, y1);
        let (p6, p7) = (x0, y1);

        // Apply the same mapping from vertex coordinates to texture coordinates as in the fragment shader,
        // but now ahead of time.
        let mut to_texture_space_transform =
            Transform2D::scaling(1. / params.extent[0], 1. / params.extent[1]);
        to_texture_space_transform.premultiply(&Transform2D([
            params.paint_mat[0],
            params.paint_mat[1],
            params.paint_mat[4],
            params.paint_mat[5],
            params.paint_mat[8],
            params.paint_mat[9],
        ]));

        let (s0, t0) = to_texture_space_transform.transform_point(target_rect.x, target_rect.y);
        let (s1, t1) = to_texture_space_transform
            .transform_point(target_rect.x + target_rect.w, target_rect.y + target_rect.h);

        let verts = [
            Vertex::new(p0, p1, s0, t0),
            Vertex::new(p4, p5, s1, t1),
            Vertex::new(p2, p3, s1, t0),
            Vertex::new(p0, p1, s0, t0),
            Vertex::new(p6, p7, s0, t1),
            Vertex::new(p4, p5, s1, t1),
        ];

        if let &PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(id);
        }

        cmd.triangles_verts = Some((self.verts.len(), verts.len()));
        self.append_cmd(cmd);

        self.verts.extend_from_slice(&verts);
    }

    // Text

    /// Adds a font file to the canvas
    pub fn add_font<P: AsRef<FilePath>>(&mut self, file_path: P) -> Result<FontId, ErrorKind> {
        self.text_context.borrow_mut().add_font_file(file_path)
    }

    /// Adds a font to the canvas by reading it from the specified chunk of memory.
    pub fn add_font_mem(&mut self, data: &[u8]) -> Result<FontId, ErrorKind> {
        self.text_context.borrow_mut().add_font_mem(data)
    }

    /// Adds all .ttf files from a directory
    pub fn add_font_dir<P: AsRef<FilePath>>(
        &mut self,
        dir_path: P,
    ) -> Result<Vec<FontId>, ErrorKind> {
        self.text_context.borrow_mut().add_font_dir(dir_path)
    }

    /// Returns the variation axes available for the specified font.
    ///
    /// For variable fonts, this returns information about each axis (e.g. weight, width).
    /// For static fonts, this returns an empty vector.
    ///
    /// Axes are returned in the order they appear in the font's OpenType
    /// `fvar` table. This is the same order that [`Canvas::fill_glyph_run`]
    /// and [`Canvas::stroke_glyph_run`] expect for their normalized
    /// coordinate slices: the i-th coordinate corresponds to the i-th axis.
    pub fn font_variation_axes(
        &self,
        font_id: FontId,
    ) -> Result<Vec<VariationAxisInfo>, ErrorKind> {
        let ctx = self.text_context.borrow();
        let font = ctx.font(font_id).ok_or(ErrorKind::NoFontFound)?;
        Ok(font.variation_axes())
    }

    /// Returns information on how the provided text will be drawn with the specified paint.
    pub fn measure_text<S: AsRef<str>>(
        &self,
        x: f32,
        y: f32,
        text: S,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        let scale = self.font_scale() * self.device_px_ratio;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let scale = self.font_scale() * self.device_px_ratio;
        let invscale = 1.0 / scale;

        self.text_context
            .borrow_mut()
            .measure_text(x * scale, y * scale, text, &text_settings)
            .map(|mut metrics| {
                metrics.scale(invscale);
                metrics
            })
    }

    /// Returns font metrics for a particular Paint, in user-space units.
    ///
    /// The values scale with the paint's font size only — the canvas
    /// transform and DPI factor do not affect them, matching the space
    /// [`measure_text`](Self::measure_text) reports and
    /// [`fill_text`](Self::fill_text) consumes.
    pub fn measure_font(&self, paint: &Paint) -> Result<FontMetrics, ErrorKind> {
        // User-space units, independent of the canvas transform and DPI
        // factor: the same space `measure_text()` reports, `fill_text()`
        // consumes and `TextContext::measure_font()` already returns. The
        // result was previously multiplied by the canvas's internal
        // (quantized) glyph-rasterization scale, so metrics read from a
        // zoomed canvas came back inflated — sub/superscript runs sized from
        // `subscript_size()` grew with the zoom instead of staying anchored
        // to the run's font size.
        self.text_context.borrow_mut().measure_font(
            paint.text.font_size,
            &paint.text.font_ids,
            &paint.text.font_variations,
        )
    }

    /// Returns the maximum index-th byte of text that will fit inside `max_width`.
    ///
    /// The retuned index will always lie at the start and/or end of a UTF-8 code point sequence or at the start or end of the text
    pub fn break_text<S: AsRef<str>>(
        &self,
        max_width: f32,
        text: S,
        paint: &Paint,
    ) -> Result<usize, ErrorKind> {
        let scale = self.font_scale() * self.device_px_ratio;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let max_width = max_width * scale;

        self.text_context
            .borrow_mut()
            .break_text(max_width, text, &text_settings)
    }

    /// Returnes a list of ranges representing each line of text that will fit inside `max_width`
    pub fn break_text_vec<S: AsRef<str>>(
        &self,
        max_width: f32,
        text: S,
        paint: &Paint,
    ) -> Result<Vec<Range<usize>>, ErrorKind> {
        let scale = self.font_scale() * self.device_px_ratio;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let max_width = max_width * scale;

        self.text_context
            .borrow_mut()
            .break_text_vec(max_width, text, &text_settings)
    }

    /// Fills the provided string with the specified Paint.
    pub fn fill_text<S: AsRef<str>>(
        &mut self,
        x: f32,
        y: f32,
        text: S,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        self.draw_text(x, y, text.as_ref(), paint, RenderMode::Fill)
    }

    /// Strokes the provided string with the specified Paint.
    pub fn stroke_text<S: AsRef<str>>(
        &mut self,
        x: f32,
        y: f32,
        text: S,
        paint: &Paint,
    ) -> Result<TextMetrics, ErrorKind> {
        self.draw_text(x, y, text.as_ref(), paint, RenderMode::Stroke)
    }

    /// Fills the provided glyphs with the specified Paint.
    ///
    /// `normalized_coords` specifies variation axis positions for variable
    /// fonts as `i16` values in F2DOT14 format (the OpenType normalized
    /// coordinate representation, range \[-1.0, 1.0\] mapped to
    /// \[-16384, 16384\]), one per axis in `fvar` order. Pass an empty slice
    /// for the font's default instance. These coordinates are typically
    /// obtained from a text shaper (e.g. rustybuzz, harfbuzz, parley).
    /// See [`Canvas::font_variation_axes`] to query the available axes.
    pub fn fill_glyph_run(
        &mut self,
        font_id: FontId,
        normalized_coords: &[i16],
        glyphs: impl IntoIterator<Item = PositionedGlyph>,
        paint: &Paint,
    ) -> Result<(), ErrorKind> {
        self.draw_glyph_run(
            glyphs,
            paint,
            font_id,
            Some(normalized_coords),
            RenderMode::Fill,
        )
    }

    /// Strokes the provided glyphs with the specified Paint.
    ///
    /// `normalized_coords` specifies variation axis positions for variable
    /// fonts as `i16` values in F2DOT14 format (the OpenType normalized
    /// coordinate representation, range \[-1.0, 1.0\] mapped to
    /// \[-16384, 16384\]), one per axis in `fvar` order. Pass an empty slice
    /// for the font's default instance. These coordinates are typically
    /// obtained from a text shaper (e.g. rustybuzz, harfbuzz, parley).
    /// See [`Canvas::font_variation_axes`] to query the available axes.
    pub fn stroke_glyph_run(
        &mut self,
        font_id: FontId,
        normalized_coords: &[i16],
        glyphs: impl IntoIterator<Item = PositionedGlyph>,
        paint: &Paint,
    ) -> Result<(), ErrorKind> {
        self.draw_glyph_run(
            glyphs,
            paint,
            font_id,
            Some(normalized_coords),
            RenderMode::Stroke,
        )
    }

    /// Dispatch an explicit set of `GlyphDrawCommands` to the renderer. Use this only if you are
    /// using a custom font rasterizer/layout.
    pub fn draw_glyph_commands(&mut self, draw_commands: GlyphDrawCommands, paint: &Paint) {
        let transform = self.state().transform;

        // Apply global alpha
        let mut paint_flavor = paint.flavor.clone();
        paint_flavor.mul_alpha(self.state().alpha);

        for cmd in draw_commands.alpha_glyphs {
            self.draw_atlas_quads(
                cmd.quads,
                transform,
                &paint_flavor,
                GlyphTexture::AlphaMask(cmd.image_id),
            );
        }
        for cmd in draw_commands.color_glyphs {
            self.draw_atlas_quads(
                cmd.quads,
                transform,
                &paint_flavor,
                GlyphTexture::ColorTexture(cmd.image_id),
            );
        }
    }

    fn draw_atlas_quads(
        &mut self,
        quads: Vec<Quad>,
        transform: Transform2D,
        paint: &PaintFlavor,
        texture: GlyphTexture,
    ) {
        let [xx, xy, yx, yy, _, _] = transform.0;
        let compact = matches!(paint, PaintFlavor::Color(_))
            && quads.len() >= 64
            && matches!(texture, GlyphTexture::AlphaMask(_))
            && self.current_render_target == RenderTarget::Screen
            && xy == 0.
            && yx == 0.
            && xx > 0.
            && yy > 0.
            && self.renderer.accepts_glyph_instances();
        let batch = QuadBatch {
            quads,
            swapped: Vec::new(),
            transform,
        };
        // Resolving a rotated scissor against another clip can move the
        // entire clip stack to the stencil. An offscreen bitmap glyph must
        // not change how subsequent visible selection edges are covered.
        if self.device_pixel_coverage && !self.clip_stack.is_empty() {
            let bounds = batch.bounds();
            let (width, height) = self.render_target_size();
            if bounds.maxx <= 0.0
                || bounds.maxy <= 0.0
                || bounds.minx >= width
                || bounds.miny >= height
            {
                return;
            }
        }
        if self.renderer.accepts_quads() || compact {
            self.record_quads(batch, paint, texture, compact);
        } else {
            let vertices = Self::quad_vertices(&batch.quads, &batch.swapped, transform);
            self.render_triangles(&vertices, &transform, paint, texture);
        }
    }

    fn record_quads(
        &mut self,
        batch: QuadBatch,
        paint: &PaintFlavor,
        texture: GlyphTexture,
        compact: bool,
    ) {
        if batch.quads.is_empty() {
            return;
        }
        self.reconcile_current_clip_plane();
        // Keep clip generation and mask allocation on the recording side.
        // Most glyph runs do not need device-space bounds at all.
        let clip = self.draw_clip(|| batch.bounds(), None);
        let mut cmd = self.triangle_command(&batch.transform, paint, texture, &clip);
        if compact && let CommandType::Triangles { params } = &mut cmd.cmd_type {
            params.glyph_instances = true;
        }
        if self.renderer.accepts_quads() {
            cmd.quads = Some(Box::new(batch));
        } else {
            batch.emit(&mut cmd, &mut self.verts);
        }
        self.append_cmd(cmd);
    }

    /// Draw image quads sharing one texture. A swapped quad samples its horizontal
    /// texture coordinate along Y and its vertical coordinate along X. Missing
    /// entries in `swapped` use the ordinary texture axes. A texture with
    /// [`ImageFlags::PREMULTIPLIED`] already contains associated RGB.
    pub fn draw_image_quads(&mut self, image: ImageId, quads: &[text::Quad], swapped: &[bool]) {
        let transform = self.state().transform;
        let mut paint = Paint::color(Color::white()).flavor;
        paint.mul_alpha(self.state().alpha);
        // A pair of opposite corners fully specifies a non-transposed,
        // axis-aligned sprite. Preserve the existing diagonal and blend order.
        let [xx, xy, yx, yy, _, _] = transform.0;
        let compact = quads.len() >= 64
            && self.current_render_target == RenderTarget::Screen
            && xy == 0.
            && yx == 0.
            && xx > 0.
            && yy > 0.
            && self.renderer.accepts_color_instances()
            && !swapped.iter().any(|v| *v)
            && self
                .image_info(image)
                .is_ok_and(|info| info.is_nearest_atlas());
        if self.renderer.accepts_quads() || compact {
            return self.record_quads(
                QuadBatch {
                    quads: quads.to_vec(),
                    swapped: swapped.to_vec(),
                    transform,
                },
                &paint,
                GlyphTexture::ColorTexture(image),
                compact,
            );
        }
        let verts = Self::quad_vertices(quads, swapped, transform);
        self.render_triangles(
            &verts,
            &transform,
            &paint,
            GlyphTexture::ColorTexture(image),
        );
    }

    fn quad_vertices(
        quads: &[text::Quad],
        swapped: &[bool],
        transform: Transform2D,
    ) -> Vec<Vertex> {
        let mut verts = Vec::with_capacity(quads.len() * 6);
        QuadBatch::append(&mut verts, quads, swapped, transform);
        verts
    }

    // Private

    fn draw_text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        paint: &Paint,
        render_mode: RenderMode,
    ) -> Result<TextMetrics, ErrorKind> {
        use itertools::Itertools;

        let scale = self.font_scale() * self.device_px_ratio;
        let invscale = 1.0 / scale;

        let mut text_settings = paint.text.clone();
        text_settings.font_size *= scale;
        text_settings.letter_spacing *= scale;
        text_settings.word_spacing *= scale;

        let mut layout = text::shape(
            x * scale,
            y * scale,
            &mut self.text_context.borrow_mut(),
            &text_settings,
            text,
            None,
        )?;

        // Whether anything will actually be painted; decorations and shadows
        // hang off the run only when it has at least one drawable glyph.
        let has_drawable_glyphs = layout
            .glyphs
            .iter()
            .any(|shaped_glyph| !shaped_glyph.c.is_control());

        // Font metrics for the run in user-space units, matching the user-space
        // baseline. Fetched once (with the same variations the run was shaped
        // with) and shared by the shadow-extent computation and the decoration
        // painter below.
        let run_font_metrics = {
            let text_context = self.text_context.borrow();
            text_context
                .measure_font(
                    paint.text.font_size,
                    &paint.text.font_ids,
                    &paint.text.font_variations,
                )
                .ok()
        };

        // Draw the drop shadow (if any) under the text. The shaped layout gives a
        // user-space box; transform its corners by the CTM to obtain device-space
        // bounds and let render_shadow re-enter draw_text with the shadow tint.
        // The re-entered draw_text draws glyphs *and* decoration lines (with
        // shadows suppressed), so a single shadow covers the whole painting
        // operation, matching the drawing model — decorations are not shadowed
        // separately. (render_shadow disables shadows in the state so this does
        // not recurse.)
        if self.shadow_enabled() {
            // Layout metrics are in the scaled shaping space; bring them back to
            // user space. The horizontal extent unions the glyph ink boxes with
            // the run's advance box (layout.x .. layout.x + width): negative letter
            // spacing can collapse the advance width while ink is still painted,
            // yet the decoration lines are drawn across that advance box, so the
            // shadow must cover both.
            let (mut gx0, mut gx1) = (f32::INFINITY, f32::NEG_INFINITY);
            for glyph in &layout.glyphs {
                gx0 = gx0.min(glyph.x);
                gx1 = gx1.max(glyph.x + glyph.width);
            }
            let (ux0, uy0, ux1, uy1) = if gx0 <= gx1 {
                let rx0 = layout.x.min(layout.x + layout.width());
                let rx1 = layout.x.max(layout.x + layout.width());
                let x0 = (gx0 * invscale).min(rx0 * invscale);
                let x1 = (gx1 * invscale).max(rx1 * invscale);
                // The vertical extent starts from the font's line box (baseline -
                // ascent .. baseline - descent), not the glyph ink box: an ink-box
                // extent would clip the shadows of ascenders, descenders and
                // diacritics on short (x-height-only) runs like "www". Any enabled
                // decoration lines are unioned in through the same geometry the
                // painter uses, so a line outside the line box (the nudged
                // overline, a font with an unusual underline position) grows the
                // box with it.
                let baseline = layout.baseline() * invscale;
                let (ascent, descent) = run_font_metrics
                    .as_ref()
                    .map_or((0.0, 0.0), |m| (m.ascender(), m.descender()));
                let (mut top, mut bottom) = (baseline - ascent, baseline - descent);
                if let Some(metrics) = &run_font_metrics {
                    for (offset, thickness) in decoration_lines(paint.text.text_decoration, metrics)
                    {
                        top = top.min(baseline + offset - thickness / 2.0);
                        bottom = bottom.max(baseline + offset + thickness / 2.0);
                    }
                }
                // A little slack for antialiased edges and blur reach.
                let margin = paint.text.font_size * 0.2;
                (x0 - margin, top - margin, x1 + margin, bottom + margin)
            } else {
                // No drawable glyphs: nothing painted, nothing to shadow.
                (0.0, 0.0, 0.0, 0.0)
            };

            let transform = self.state().transform;
            let mut device = Bounds::default();
            for (cx, cy) in [(ux0, uy0), (ux1, uy0), (ux1, uy1), (ux0, uy1)] {
                let (dx, dy) = transform.transform_point(cx, cy);
                device.minx = device.minx.min(dx);
                device.miny = device.miny.min(dy);
                device.maxx = device.maxx.max(dx);
                device.maxy = device.maxy.max(dy);
            }

            // Skip only when the offset+blurred shadow cannot reach the target;
            // text just off-screen may still cast an on-screen shadow.
            if self.shadow_could_be_visible(device) {
                let text = text.to_owned();
                // Draw the text with its *real* paint so the shadow is built from
                // the glyphs' true coverage/alpha; render_shadow keeps that alpha
                // and colours it by the shadow color after the blur.
                let shadow_paint = paint.clone();
                self.render_shadow(device, move |canvas| {
                    let _ = canvas.draw_text(x, y, &text, &shadow_paint, render_mode);
                });
            }
        }

        // The run-level shadow above is the only shadow this text should cast.
        // draw_glyph_run casts its own shadow for each glyph run, which would
        // otherwise add a second shadow on top of it — so suppress shadows while the
        // actual glyphs are drawn, restoring afterwards (also on error).
        let saved_shadow_color = self.state().shadow_color;
        self.state_mut().shadow_color = Color::rgbaf(0.0, 0.0, 0.0, 0.0);

        let mut glyph_run_result = Ok(());
        for (font_id, glyph_run) in &layout
            .glyphs
            .iter()
            .filter(|shaped_glyph| !shaped_glyph.c.is_control())
            .chunk_by(|g| g.font_id)
        {
            glyph_run_result = self.draw_glyph_run(
                glyph_run.map(|shaped_glyph| PositionedGlyph {
                    x: shaped_glyph.x * invscale,
                    y: shaped_glyph.y * invscale,
                    glyph_id: shaped_glyph.glyph_id,
                }),
                paint,
                font_id,
                None,
                render_mode,
            );
            if glyph_run_result.is_err() {
                break;
            }
        }

        layout.scale(invscale);

        // Text decorations are an SVG/CSS extension (Canvas 2D has none). They are
        // emitted as plain filled rectangles in user space — the same coordinate
        // space as the `* invscale` glyph positions handed to `draw_glyph_run` —
        // so `fill_path` runs them through the identical canvas transform the
        // glyph runs use. That keeps the lines aligned with the glyphs across the
        // direct-outline, atlas, and scale-baked-atlas paths alike.
        //
        // They are drawn while shadows are still suppressed: the run-level shadow
        // pass above already rendered the decorations into its coverage (it
        // re-enters draw_text, which draws them), so glyphs and decorations share
        // a single shadow and the lines must not cast a second one.
        if glyph_run_result.is_ok() && !paint.text.text_decoration.is_none() && has_drawable_glyphs
        {
            if let Some(metrics) = &run_font_metrics {
                self.draw_text_decorations(
                    paint,
                    metrics,
                    layout.baseline(),
                    layout.x,
                    layout.width(),
                );
            }
        }

        // Restore the shadow state on the success and error paths alike.
        self.state_mut().shadow_color = saved_shadow_color;
        glyph_run_result?;

        Ok(layout)
    }

    /// Emits the enabled text-decoration lines for a run as filled rectangles in
    /// user space. `baseline` is the run baseline (user space, +y down), `x` the
    /// run's left edge, and `width` its advance width. `metrics` is the run's
    /// font metrics in the same user-space units as `baseline`.
    fn draw_text_decorations(
        &mut self,
        paint: &Paint,
        metrics: &FontMetrics,
        baseline: f32,
        x: f32,
        width: f32,
    ) {
        // NOTE: this assumes a horizontal writing mode. The lines run along the
        // advance direction (x) and are offset perpendicular to it (y), spanning
        // `[x, x + width]` at a baseline-relative y. That is correct for both LTR
        // and RTL runs, since a horizontal decoration is direction-independent.
        // A vertical writing mode (top-to-bottom) would need the lines to run
        // along y and offset along x, driven by vertical metrics; the geometry
        // below would have to be generalized to the advance axis rather than
        // hardcoding x as the run axis.
        //
        // All enabled lines share one path (a single verbs/coords allocation) and
        // one fill_path call, so a run costs one draw no matter how many lines
        // are on. The rects are disjoint horizontal bands, and the paint below
        // forces NonZero filling, so any degenerate overlap (e.g. thickness
        // clamping on tiny fonts) still paints solid.
        let mut path = Path::new();
        for (offset, thickness) in decoration_lines(paint.text.text_decoration, metrics) {
            path.rect(x, baseline + offset - thickness / 2.0, width, thickness);
        }

        if path.is_empty() {
            return;
        }

        // The decoration takes the text paint's color, matching SVG where the
        // decoration uses the text fill. The full paint flavor (gradient/image)
        // is reused as-is so a gradient-filled run gets a gradient-filled line.
        let line_paint = paint.clone().with_fill_rule(FillRule::NonZero);
        self.fill_path(&path, &line_paint);
    }

    fn draw_glyph_run(
        &mut self,
        glyphs: impl IntoIterator<Item = PositionedGlyph>,
        paint: &Paint,
        font_id: FontId,
        explicit_coords: Option<&[i16]>,
        render_mode: RenderMode,
    ) -> Result<(), ErrorKind> {
        // TODO: Early out if text is outside the canvas bounds, or maybe even check for each character in layout.

        let text_context = self.text_context.clone();
        let text_context = text_context.borrow();

        // How this glyph run is rasterized for the current canvas transform.
        #[derive(Clone, Copy)]
        enum Rasterization {
            Path,
            Atlas,
            ScaledAtlas {
                scale: f32,
                true_scale: f32,
                translation: (f32, f32),
            },
        }

        // Classify the canvas transform. 1e-3 epsilon: tight enough to catch any
        // intentional transform, loose enough to tolerate matrix-op drift.
        let rasterization = match self.state().transform.as_uniform_scale_translation(1e-3) {
            // Rotation / skew / non-uniform / negative scale: outline rendering.
            None => Rasterization::Path,
            Some((true_scale, tx, ty)) => {
                // Quantize the baked scale so small animation steps don't churn the
                // atlas; 1/16 steps (≈6%) are imperceptible at typical zoom levels.
                let scale = geometry::quantize(true_scale, 1.0 / 16.0).max(1.0 / 16.0);
                if paint.text.font_size * scale > 92.0 {
                    // Cached bitmap would be too large.
                    Rasterization::Path
                } else if scale == 1.0 {
                    // Pure translation (within a quantization step): nothing to bake.
                    Rasterization::Atlas
                } else if matches!(paint.flavor, PaintFlavor::Color(_)) {
                    Rasterization::ScaledAtlas {
                        scale,
                        true_scale,
                        translation: (tx, ty),
                    }
                } else {
                    // Gradients/images map their coordinates through the canvas
                    // transform that the atlas path swaps out for a translation,
                    // which would shift them; keep those direct.
                    Rasterization::Path
                }
            }
        };

        let need_direct_rendering = matches!(rasterization, Rasterization::Path);
        let effective_scale = match rasterization {
            Rasterization::ScaledAtlas { scale, .. } => scale,
            _ => 1.0,
        };
        let effective_font_size = paint.text.font_size * effective_scale;

        // Everything measured in user text space crosses into the rasterizer's
        // space through `effective_scale`, exactly once, right here: font size,
        // glyph positions (below), and the stroke width. Bake-space consumers
        // (the atlas) receive the scaled values; the live-transform consumer
        // (`render_direct`) has `effective_scale == 1` and receives them
        // untouched, letting the canvas transform apply the scale instead.
        // Splitting these -- scaling some quantities and not others, or scaling
        // one of them twice -- is what made stroke widths change with the zoom
        // regime rather than the zoom.
        let mut stroke = paint.stroke.clone();
        stroke.line_width *= effective_scale;

        let Some(font) = text_context.font(font_id) else {
            return Err(ErrorKind::NoFontFound);
        };

        // A fallback face has its own axes, order and design ranges. Resolve
        // tagged values on the font chosen by shaping. A pre-shaped run
        // supplies its own coordinates, including [] for its default face.
        let resolved;
        let (font_face, normalized_coords) = match explicit_coords {
            Some(coords) => (font.face_ref_with_normalized_coords(coords), coords),
            None => {
                let face = font.face_ref_with_variations(&paint.text.font_variations);
                resolved = if paint.text.font_variations.is_empty() {
                    Vec::new()
                } else {
                    face.normalized_coords()
                };
                (face, resolved.as_slice())
            }
        };

        // TODO: create on demand

        let mut color_glyphs = Vec::new();

        let glyphs_it = glyphs.into_iter();
        let non_color_glyphs = glyphs_it
            .filter(|glyph| {
                if font.is_bitmap_glyph(&font_face, glyph.glyph_id, normalized_coords) {
                    color_glyphs.push(glyph.clone());

                    false
                } else {
                    true
                }
            })
            .collect::<Vec<_>>();

        let device_bounds = |include_color, margin: f32| {
            let scale = font.scale(paint.text.font_size);
            let transform = self.state().transform;
            Bounds::from_points(
                non_color_glyphs
                    .iter()
                    .chain(color_glyphs.iter().filter(|_| include_color))
                    .filter_map(|glyph| {
                        let glyph_data =
                            font.glyph(&font_face, glyph.glyph_id, normalized_coords)?;
                        let metrics = &glyph_data.metrics;
                        let x0 = glyph.x + metrics.bearing_x * scale - margin;
                        let y0 = glyph.y - metrics.bearing_y * scale - margin;
                        let x1 = glyph.x + (metrics.bearing_x + metrics.width) * scale + margin;
                        let y1 = glyph.y + (metrics.height - metrics.bearing_y) * scale + margin;
                        Some([(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
                    })
                    .flatten()
                    .map(|(x, y)| transform.transform_point(x, y)),
            )
        };
        // An atlas texel stores the glyph's coverage over a whole pixel.
        // Multiplying it by an independently sampled clip can show ink
        // outside the intersection. Keep the shaped positions and use
        // outlines when the run reaches a clip that divides pixels.
        let stroke_reach = if render_mode == RenderMode::Stroke {
            paint.stroke.reach(paint.stroke.line_width)
        } else {
            0.0
        };
        let outline_for_clip = !need_direct_rendering
            && paint.shape_anti_alias
            && !non_color_glyphs.is_empty()
            && self.has_device_outline_clip()
            && self
                .device_outline_clips(device_bounds(false, stroke_reach))
                .is_some();

        // Cast one shadow for the whole run, as draw_text() does. Shadow
        // rendering turns shadows off before drawing the run's coverage.
        if self.shadow_enabled() {
            let margin = paint.text.font_size * 0.2
                + if render_mode == RenderMode::Stroke {
                    paint.stroke.line_width * 0.5
                } else {
                    0.0
                };
            let device = device_bounds(true, margin);
            // Bounds without a glyph are empty and cannot be visible.
            if self.shadow_could_be_visible(device) {
                self.render_shadow(device, |canvas| {
                    let glyphs = non_color_glyphs.iter().chain(&color_glyphs).cloned();
                    let _ =
                        canvas.draw_glyph_run(glyphs, paint, font_id, explicit_coords, render_mode);
                });
            }
        }

        // When baking scale into the rasterization, pre-multiply glyph positions
        // by `effective_scale` so that under a translation-only canvas transform
        // they still land at the original screen position.
        let scaled = |g: &PositionedGlyph| PositionedGlyph {
            x: g.x * effective_scale,
            y: g.y * effective_scale,
            glyph_id: g.glyph_id,
        };

        let mut draw_commands = if need_direct_rendering || outline_for_clip {
            // render_direct() draws each glyph with fill_path_internal() or stroke_path_internal(),
            // which would cast a shadow for each glyph on top of the run's shadow. The atlas path
            // casts none.
            let saved_shadow_color = self.state().shadow_color;
            self.state_mut().shadow_color = Color::rgbaf(0.0, 0.0, 0.0, 0.0);
            let result = text::render_direct(
                self,
                font,
                &font_face,
                non_color_glyphs.into_iter(),
                &paint.flavor,
                paint.shape_anti_alias,
                &paint.stroke,
                paint.text.font_size,
                render_mode,
                normalized_coords,
            );
            self.state_mut().shadow_color = saved_shadow_color;
            result?;
            GlyphDrawCommands::default()
        } else {
            let atlas = self.glyph_atlas.clone();
            let mut render = || {
                atlas.render_atlas(
                    self,
                    font_id,
                    font,
                    &font_face,
                    non_color_glyphs.iter().map(scaled),
                    effective_font_size,
                    stroke.line_width,
                    render_mode,
                    normalized_coords,
                )
            };
            if render_mode == RenderMode::Fill
                && normalized_coords.is_empty()
                && color_glyphs.is_empty()
            {
                atlas.positioned_line(
                    font_id,
                    effective_font_size,
                    effective_scale,
                    &non_color_glyphs,
                    render,
                )?
            } else {
                render()?
            }
        };

        if !color_glyphs.is_empty() {
            let color_commands = {
                let atlas = if need_direct_rendering {
                    self.ephemeral_glyph_atlas
                        .get_or_insert_with(|| Rc::new(GlyphAtlas::new(&self.text_context)))
                        .clone()
                } else {
                    self.glyph_atlas.clone()
                };

                // A bitmap glyph is drawn at a whole pixel: neither rasterizer shifts it by the
                // fraction of x. Truncating x, as render_atlas() does to place the quad, gives the
                // glyph one atlas entry instead of one for each subpixel offset.
                let whole_pixel = |g: PositionedGlyph| PositionedGlyph {
                    x: g.x.trunc(),
                    ..g
                };

                // Color glyphs on the atlas path follow the same scale baking.
                // On the direct path we leave them at the original font_size —
                // that already matches today's behavior.
                if need_direct_rendering {
                    atlas.render_atlas(
                        self,
                        font_id,
                        font,
                        &font_face,
                        color_glyphs.into_iter().map(whole_pixel),
                        paint.text.font_size,
                        stroke.line_width,
                        render_mode,
                        normalized_coords,
                    )?
                } else {
                    atlas.render_atlas(
                        self,
                        font_id,
                        font,
                        &font_face,
                        color_glyphs.iter().map(scaled).map(whole_pixel),
                        effective_font_size,
                        stroke.line_width,
                        render_mode,
                        normalized_coords,
                    )?
                }
            };

            draw_commands
                .alpha_glyphs
                .extend(color_commands.alpha_glyphs);
            draw_commands
                .color_glyphs
                .extend(color_commands.color_glyphs);
        }

        // For the scaled-atlas path, present the pre-scaled glyph quads with a
        // translation-only transform so the bitmap shows at its on-screen pixel
        // size. render_atlas already emitted quads in the scaled glyph space, so
        // only draw_glyph_commands (which applies the canvas transform) needs the
        // swap — and since it is infallible, the transform is always restored even
        // though the fallible rendering above used `?`.
        match rasterization {
            Rasterization::ScaledAtlas {
                scale,
                true_scale,
                translation: (tx, ty),
            } => {
                // Rasterize at the quantized scale (cache-stable) but position with
                // the TRUE scale: present the pre-scaled quads under the residual
                // scale true/quantized (within one 1/16 step of 1.0) plus the true
                // translation. This keeps glyphs locked to the same on-screen point
                // as vector geometry under any zoom, instead of snapping by the
                // quantization error times the glyph's distance from the origin.
                let residual = true_scale / scale;
                let saved = self.state().transform;
                self.state_mut().transform = Transform2D::new(residual, 0.0, 0.0, residual, tx, ty);
                self.draw_glyph_commands(draw_commands, paint);
                self.state_mut().transform = saved;
            }
            _ => self.draw_glyph_commands(draw_commands, paint),
        }

        Ok(())
    }

    fn render_triangles(
        &mut self,
        verts: &[Vertex],
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        glyph_texture: GlyphTexture,
    ) {
        self.reconcile_current_clip_plane();
        let clip = self.draw_clip(
            || {
                verts
                    .iter()
                    .fold(Bounds::default(), |bounds, vertex| Bounds {
                        minx: bounds.minx.min(vertex.x),
                        miny: bounds.miny.min(vertex.y),
                        maxx: bounds.maxx.max(vertex.x),
                        maxy: bounds.maxy.max(vertex.y),
                    })
            },
            None,
        );
        self.render_triangles_clipped(verts, transform, paint_flavor, glyph_texture, &clip);
    }

    /// Draw an image whose premultiplied pixels include the coverage in a rendered mask.
    /// Divide out that coverage before blending into a layer clipped at presentation.
    #[doc(hidden)]
    pub fn draw_coverage_normalized_image(
        &mut self,
        image: ImageId,
        bounds: [f32; 4],
        placement: [f32; 4],
        coverage: ImageId,
        origin: [f32; 2],
    ) {
        let Some(info) = self.images.info(coverage) else {
            return;
        };
        let size = [info.width() as f32, info.height() as f32];
        let [x, y, width, height] = bounds;
        let [px, py, pw, ph] = placement;
        let bounds = Bounds {
            minx: x,
            miny: y,
            maxx: x + width,
            maxy: y + height,
        };
        let paint = Paint::image(image, px, py, pw, ph, 0.0, 1.0);
        let verts = [
            Vertex::new(x, y, 0.5, 1.0),
            Vertex::new(x + width, y + height, 0.5, 1.0),
            Vertex::new(x + width, y, 0.5, 1.0),
            Vertex::new(x, y, 0.5, 1.0),
            Vertex::new(x, y + height, 0.5, 1.0),
            Vertex::new(x + width, y + height, 0.5, 1.0),
        ];
        let mut clip = self.draw_clip(|| bounds, None);
        clip.mask = Some(MaskCoverage {
            image: coverage,
            origin,
            size,
            texel: size.map(f32::recip),
            hard: false,
            normalize: true,
        });
        self.render_triangles_clipped(
            &verts,
            &Transform2D::identity(),
            &paint.flavor,
            GlyphTexture::None,
            &clip,
        );
    }

    fn render_triangles_clipped(
        &mut self,
        verts: &[Vertex],
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        glyph_texture: GlyphTexture,
        clip: &DrawClip,
    ) {
        let mut cmd = self.triangle_command(transform, paint_flavor, glyph_texture, clip);
        cmd.triangles_verts = Some((self.verts.len(), verts.len()));
        self.append_cmd(cmd);

        self.verts.extend_from_slice(verts);
    }

    fn triangle_command(
        &mut self,
        transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        glyph_texture: GlyphTexture,
        clip: &DrawClip,
    ) -> Command {
        let params = Params::new(
            &self.images,
            transform,
            paint_flavor,
            &glyph_texture,
            &clip.scissor,
            1.0,
            self.coverage_fringe(),
            -1.0,
        )
        .with_clip(clip);

        let mut cmd = Command::new(CommandType::Triangles { params });
        cmd.composite_operation = self.state().composite_operation;
        cmd.glyph_texture = glyph_texture;

        if let &PaintFlavor::Image { id, .. } = paint_flavor {
            cmd.image = Some(id);
        } else if let Some(paint::GradientColors::MultiStop { stops }) =
            paint_flavor.gradient_colors()
        {
            cmd.image = self
                .gradients
                .lookup_or_add(stops, &mut self.images, &mut self.renderer)
                .ok();
        }

        cmd
    }

    fn font_scale(&self) -> f32 {
        let avg_scale = self.state().transform.average_scale();

        geometry::quantize(avg_scale, 0.1).min(7.0)
    }

    //

    #[expect(
        clippy::expect_used,
        reason = "The canvas always retains its initial state."
    )]
    fn state(&self) -> &State {
        self.state_stack
            .last()
            .expect("The canvas always retains its initial state.")
    }

    #[expect(
        clippy::expect_used,
        reason = "The canvas always retains its initial state."
    )]
    fn state_mut(&mut self) -> &mut State {
        self.state_stack
            .last_mut()
            .expect("The canvas always retains its initial state.")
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
impl QuadBatch {
    fn bounds(&self) -> Bounds {
        Bounds::from_points(
            self.quads
                .iter()
                .flat_map(|q| [(q.x0, q.y0), (q.x1, q.y0), (q.x1, q.y1), (q.x0, q.y1)])
                .map(|(x, y)| self.transform.transform_point(x, y)),
        )
    }
    fn append(verts: &mut Vec<Vertex>, quads: &[Quad], swapped: &[bool], transform: Transform2D) {
        for (quad, swap) in quads
            .iter()
            .zip(swapped.iter().copied().chain(std::iter::repeat(false)))
        {
            let (tl_x, tl_y) = transform.transform_point(quad.x0, quad.y0);
            let (tr_x, tr_y) = transform.transform_point(quad.x1, quad.y0);
            let (br_x, br_y) = transform.transform_point(quad.x1, quad.y1);
            let (bl_x, bl_y) = transform.transform_point(quad.x0, quad.y1);
            let (top_right_uv, bottom_left_uv) = if swap {
                ([quad.s0, quad.t1], [quad.s1, quad.t0])
            } else {
                ([quad.s1, quad.t0], [quad.s0, quad.t1])
            };
            let tl = Vertex::new(tl_x, tl_y, quad.s0, quad.t0);
            let tr = Vertex::new(tr_x, tr_y, top_right_uv[0], top_right_uv[1]);
            let br = Vertex::new(br_x, br_y, quad.s1, quad.t1);
            let bl = Vertex::new(bl_x, bl_y, bottom_left_uv[0], bottom_left_uv[1]);
            verts.extend_from_slice(&[tl, br, tr, tl, bl, br]);
        }
    }

    fn emit(&self, cmd: &mut Command, verts: &mut Vec<Vertex>) {
        if matches!(&cmd.cmd_type,CommandType::Triangles{params} if params.glyph_instances) {
            // Two vertices form one instance. Padding belongs only to the
            // arena, so later ordinary draws retain their exact vertex ranges.
            if !verts.len().is_multiple_of(2) {
                verts.push(Vertex::default());
            }
            let first = verts.len();
            verts.reserve(self.quads.len() * 2);
            for q in &self.quads {
                let (x0, y0) = self.transform.transform_point(q.x0, q.y0);
                let (x1, y1) = self.transform.transform_point(q.x1, q.y1);
                verts.push(Vertex::new(x0, y0, q.s0, q.t0));
                verts.push(Vertex::new(x1, y1, q.s1, q.t1));
            }
            cmd.triangles_verts = Some((first, verts.len() - first));
        } else {
            let first = verts.len();
            verts.reserve(self.quads.len() * 6);
            Self::append(verts, &self.quads, &self.swapped, self.transform);
            cmd.triangles_verts = Some((first, verts.len() - first));
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn expand(commands: &mut [Command], verts: &mut Vec<Vertex>) -> usize {
        let mut total = 0;
        for cmd in commands {
            if let Some(batch) = cmd.quads.take() {
                total += batch.quads.len();
                batch.emit(cmd, verts);
            }
        }
        total
    }
}

mod brushes;
mod commands;
mod lifecycle;
mod paths;
mod readback;
mod shadows;
mod snapshot;
mod snapshot_sources;
mod text;
mod transfer;
mod viewport;

use brushes::{
    canvas_coverage, canvas_geometry_paint, canvas_pixel_source, canvas_solid_alpha,
    interpolate_canvas_gradient, opaque_canvas_blend, split_canvas_paints,
};
use paths::{
    canvas_path_paint_origin, canvas_path_paint_rect, canvas_path_paint_space,
    clip_canvas_without_antialiasing, project_canvas_path,
};
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
use readback::synchronous_canvas_export;
use readback::{
    allocate_readback, pixel_tiles, read_device_viewport, read_snapshot_tiles, snapshot_tile_side,
};
use shadows::{blend_mode, composite, solid_canvas_rectangle};
use snapshot_sources::{
    canvas_capture_direction, canvas_item_size, canvas_item_size_at, canvas_snapshot_item_geometry,
    collect_unavailable_canvases, decode_canvas_image, find_canvas_capture_value,
    inherit_canvas_fonts, request_drawing, snapshot_sources,
};
pub(crate) use snapshot_sources::{
    has_effects, immediate_canvas_drawing_start, uses_ancestor_clip,
};

mod composite;
mod projected_paint;
pub(crate) use composite::{CanvasCompositeTarget, CanvasViewportClip};

use crate::{
    PaintFrame, Palette, PixelReadback, Renderer, Snapshot, canvas_transform, color,
    image::{CanvasPattern, DevicePaintCoordinates, DevicePattern},
    scene3d::item_textures::FrozenItemTextures,
    text::{CanvasFonts, TextSystem},
};
use base64::Engine;
use projected_paint::ProjectedGradient;
use std::{
    any::Any,
    borrow::Cow,
    cell::RefCell,
    rc::{Rc, Weak},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    task::Poll,
};
use xrack_assets::{parse_canvas_path, parse_path, vector_segments};
use xrack_layout::item::ItemRef;
use xrack_layout::{ImagePresentation, ImageRegion, Interaction, LayoutNode, Rect};
use xrack_painter::{
    Align, Baseline, BlendFactor, BlendMode, CompositeOperation, FillRule, ImageFilter, ImageFlags,
    LayerEffects, Paint, Path, Solidity, Verb,
};
use xrack_runtime::{
    Brush, CanvasExportTarget, CanvasFrameRegistration, CanvasFrameResult, CanvasPaintData,
    CanvasPixelCoordinates, CanvasRenderStrategy, Font, GradientStop, ImageRendering, ItemKind,
    LayoutDirection, Length, MountedItem, Node, Point2D, SharedNodeIdentity, TextureData2D,
    Transform2D, VectorSegment,
};

#[derive(Clone, Copy)]
pub(crate) struct CanvasShadowReach {
    offset: [f32; 2],
    blur: f32,
}

impl CanvasShadowReach {
    fn for_node(node: &Node, draw_transform: xrack_painter::Transform2D) -> Option<Self> {
        let device = Transform2D::from_coefficients(draw_transform.0.map(f64::from));
        let [x, y] =
            ["__canvas-shadow-x", "__canvas-shadow-y"].map(|name| canvas_shadow_length(node, name));
        let offset = device.map_vector(xrack_runtime::Vector2D::new(Length(x), Length(y)));
        let offset = [offset.x.0 as f32, offset.y.0 as f32];
        let authored = match node.properties.get("__canvas-shadow-transform") {
            Some(xrack_runtime::PropertyRef::Transform2D(transform)) => *transform,
            _ => Transform2D::IDENTITY,
        };
        let [a, b, c, d, _, _] = authored.coefficients();
        let unit = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        let blur = canvas_shadow_length(node, "__canvas-shadow-blur");
        let blur = if blur > 0.0 && unit.is_finite() && unit > 0.0 {
            let axis_length = |x, y| {
                let axis = device.map_vector(xrack_runtime::Vector2D::new(
                    Length(x / unit),
                    Length(y / unit),
                ));
                axis.x.0.hypot(axis.y.0)
            };
            let scale = axis_length(a, b).max(axis_length(c, d));
            // Multiply the smallest and largest factors first so a tiny
            // authored radius can compensate for a large transform.
            let mut factors = [blur, unit, scale];
            factors.sort_by(f64::total_cmp);
            (factors[0] * factors[2] * factors[1]).min(1024.0) as f32
        } else {
            0.0
        };
        (offset.iter().all(|value| value.is_finite()) && (blur > 0.0 || offset != [0.0, 0.0]))
            .then_some(Self { offset, blur })
    }
}

fn canvas_shadow_length(node: &Node, name: &str) -> f64 {
    match node.properties.get(name) {
        Some(xrack_runtime::PropertyRef::Length(Length(value))) if value.is_finite() => value,
        _ => 0.0,
    }
}

enum DeviceCanvasBrush<'a> {
    Pattern {
        paint: DevicePattern,
        pixels: Arc<xrack_runtime::scene3d::MeshImage>,
    },
    Gradient(ProjectedGradient<'a>),
}

enum CanvasBrush<'a> {
    Local(Paint),
    Device(DeviceCanvasBrush<'a>),
}

impl Renderer {
    pub(crate) fn canvas_source_target(&self) -> Rect {
        let [width, height] = [self.canvas.width() as f32, self.canvas.height() as f32];
        let target = Rect::new(0.0, 0.0, width, height);
        let Some(CanvasShadowReach {
            offset: [x, y],
            blur,
        }) = self.canvas_shadow
        else {
            return target.inset(-2.0);
        };
        let margin = blur * 2.0 + 2.0;
        let left = (-x - margin).min(-2.0);
        let top = (-y - margin).min(-2.0);
        let right = (width - x + margin).max(width + 2.0);
        let bottom = (height - y + margin).max(height + 2.0);
        Rect::new(left, top, right - left, bottom - top)
    }
}

/// Services used by Canvas operations inside a window callback.
#[doc(hidden)]
pub struct CanvasCallbackScope {
    _text: xrack_runtime::CanvasTextScope,
    _pixels: xrack_runtime::CanvasPixelScope,
}

pub(super) fn canvas_image_bounds(node: &Node, bounds: Rect) -> Option<Rect> {
    canvas_image_rect(node, bounds).map(canvas_image_draw_bounds)
}

fn canvas_image_rect(node: &Node, bounds: Rect) -> Option<[f64; 4]> {
    let [x, y, w, h] = [
        "__canvas-image-rect-x",
        "__canvas-image-rect-y",
        "__canvas-image-rect-w",
        "__canvas-image-rect-h",
    ]
    .map(|name| node.number(name));
    Some([f64::from(bounds.x) + x?, f64::from(bounds.y) + y?, w?, h?])
}

fn canvas_image_draw_bounds(rect: [f64; 4]) -> Rect {
    let [x, y, w, h] = rect.map(|value| value as f32);
    Rect::new(x, y, w, h)
}

pub(crate) fn canvas_drawing_only(node: &Node) -> Cow<'_, Node> {
    if let Some(start) = xrack_runtime::canvas_drawing_start(node)
        && start != 0
    {
        let mut drawing = node.clone();
        // Texture capture reuses the original layout, so retain its indices.
        drawing.children_mut()[..start].fill_with(Node::hidden);
        Cow::Owned(drawing)
    } else {
        Cow::Borrowed(node)
    }
}

fn canvas_drawing_box(size: [f32; 2], clip: bool) -> Node {
    let mut node = Node::new(ItemKind::Rectangle, None);
    for (name, side) in ["width", "height"].into_iter().zip(size) {
        node.write_input(name, Length(f64::from(side)));
    }
    node.write_input("clip", clip);
    node
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub(crate) type CanvasPixelRenderer = Rc<RefCell<Option<CachedCanvasRenderer>>>;

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub(crate) struct CachedCanvasRenderer {
    fonts: Rc<()>,
    renderer: Renderer,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    surface: super::canvas_readback_web::ReadbackSurface,
}

/// Last submitted Canvas drawing for a mounted viewport. Synchronous reads
/// share the history with the window renderer.
#[derive(Clone, Default)]
pub(crate) struct CanvasViewportHistory(Rc<RefCell<CanvasViewports>>);

#[derive(Default)]
struct CanvasViewports {
    visible: BTreeMap<u64, CanvasViewport>,
    queued: BTreeMap<u64, QueuedCanvasViewport>,
}

struct QueuedCanvasViewport {
    // The copied command model belongs to the job, including while it waits in the queue.
    drawing: Weak<dyn Any>,
    viewport: Option<CanvasViewport>,
}

#[derive(Clone)]
struct CanvasViewport {
    owner: MountedItem,
    queued_model: Option<u64>,
    drawing: Node,
    separate_item_bounds: bool,
    scale: f32,
    typography: Option<Rc<CanvasViewportText>>,
    textures: Vec<Option<(u64, u64)>>,
    image: Rc<RefCell<Option<CanvasViewportImage>>>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    portable_sources: Option<Rc<[Node]>>,
}

struct CanvasViewportText {
    fonts: CanvasFonts,
    replay: RefCell<Option<TextSystem>>,
}

enum CanvasViewportImage {
    Raster {
        device: wgpu::Device,
        texture: wgpu::Texture,
    },
    Sources {
        device: wgpu::Device,
        textures: Rc<FrozenItemTextures>,
    },
}

impl CanvasViewport {
    fn size(&self) -> [f32; 2] {
        ["width", "height"].map(|name| self.drawing.length(name).unwrap_or_default())
    }

    fn raster_on(&self, device: &wgpu::Device) -> Option<wgpu::Texture> {
        match self.image.borrow().as_ref()? {
            CanvasViewportImage::Raster {
                device: owner,
                texture,
            } if owner == device => Some(texture.clone()),
            _ => None,
        }
    }

    fn sources_on(&self, device: &wgpu::Device) -> Option<Rc<FrozenItemTextures>> {
        match self.image.borrow().as_ref()? {
            CanvasViewportImage::Sources {
                device: owner,
                textures,
            } if owner == device => Some(textures.clone()),
            _ => None,
        }
    }

    fn typography_changed(&self, renderer: &Renderer) -> bool {
        self.fonts()
            .is_some_and(|fonts| fonts != &renderer.text.canvas_fonts())
    }

    fn fonts(&self) -> Option<&CanvasFonts> {
        self.typography.as_ref().map(|text| &text.fonts)
    }

    fn replay_key(&self) -> String {
        self.queued_model.map_or_else(
            || self.owner.id().raw().to_string(),
            |model| format!("queued:{model}"),
        )
    }

    fn image_node(&self, width: f32, height: f32, rendering: ImageRendering) -> Node {
        let mut image = Node::new(ItemKind::Rectangle, None);
        image.write_input("width", Length(f64::from(width)));
        image.write_input("height", Length(f64::from(height)));
        image.write_input("image-rendering", rendering);
        image.write_input("__canvas-effect", true);
        image.write_input("__canvas-content", true);
        image.write_input("__canvas-history-image", self.replay_key());
        image
    }
}

fn canvas_contains_text(node: &Node) -> bool {
    node.boolean("__canvas-text", false) || node.children.iter().any(canvas_contains_text)
}

fn canvas_drawing_has_text(node: &Node) -> bool {
    xrack_runtime::canvas_drawing_start(node)
        .is_some_and(|start| node.children[start..].iter().any(canvas_contains_text))
}

fn canvas_layout_viewport_size(node: &Node, viewport: Rect) -> [f64; 2] {
    let logical = xrack_runtime::canvas_logical_viewport_size(node);
    let measured = [viewport.width, viewport.height];
    std::array::from_fn(|axis| {
        // Keep the logical precision when layout only narrowed the value to f32.
        if logical[axis] as f32 == measured[axis] {
            logical[axis]
        } else {
            f64::from(measured[axis])
        }
    })
}

fn canvas_viewport_outside(node: &Node, viewport: [f64; 2]) -> bool {
    let Some(width) = xrack_runtime::canvas_logical_length(node, "canvas-content-w") else {
        return false;
    };
    let Some(height) = xrack_runtime::canvas_logical_length(node, "canvas-content-h") else {
        return false;
    };
    let origin = ["canvas-offset-x", "canvas-offset-y"]
        .map(|name| xrack_runtime::canvas_logical_length(node, name).unwrap_or_default());
    xrack_runtime::canvas_viewport_is_outside(viewport, [width, height], origin)
}

impl CanvasViewportHistory {
    fn get(&self, node: &Node, viewport: [f64; 2]) -> Option<CanvasViewport> {
        if !canvas_viewport_outside(node, viewport) {
            return None;
        }
        if node.boolean("__canvas-queued-source", false)
            && let Some(model) = node.int("__canvas-model")
            && let Some(viewport) = self.queued(model as u64)
        {
            return viewport;
        }
        let id = node
            .mounted_item()
            .map(|owner| owner.id().raw())
            .or_else(|| node.text("__canvas-viewport-id")?.parse().ok())?;
        self.by_id(id)
    }

    fn by_id(&self, id: u64) -> Option<CanvasViewport> {
        self.0
            .borrow()
            .visible
            .get(&id)
            .filter(|entry| entry.owner.is_live())
            .cloned()
    }

    fn queued(&self, model: u64) -> Option<Option<CanvasViewport>> {
        self.0
            .borrow()
            .queued
            .get(&model)
            .filter(|entry| entry.drawing.strong_count() != 0)
            .map(|entry| entry.viewport.clone())
    }

    fn pin(&self, owner: u64, model: u64, drawing: Weak<dyn Any>) {
        let viewport = self.by_id(owner).map(|mut viewport| {
            viewport.queued_model = Some(model);
            viewport
        });
        self.0
            .borrow_mut()
            .queued
            .entry(model)
            .or_insert(QueuedCanvasViewport { drawing, viewport });
    }

    fn replay(&self, key: &str) -> Option<CanvasViewport> {
        if let Some(model) = key.strip_prefix("queued:") {
            return self.queued(model.parse().ok()?)?;
        }
        self.by_id(key.parse().ok()?)
    }

    fn device_size(&self, drawing: &Node, scale: f32) -> [u32; 2] {
        let retained = self.get(
            drawing,
            xrack_runtime::canvas_logical_viewport_size(drawing),
        );
        let (drawing, scale) = retained
            .as_ref()
            .map_or((drawing, scale), |entry| (&entry.drawing, entry.scale));
        xrack_runtime::canvas_logical_viewport_size(drawing)
            .map(|extent| (extent * f64::from(scale)).round() as u32)
    }
}

pub(crate) struct CanvasReadback {
    id: i64,
    transfer: CanvasTransfer,
    owner: xrack_runtime::MountedItem,
}

pub(crate) struct HiddenCanvasPaint {
    owner: xrack_runtime::MountedItem,
    drawing: SharedNodeIdentity,
    geometry: CanvasOffscreenGeometry,
    scale: f32,
    typography: Option<(CanvasFonts, LayoutDirection)>,
    textures: Vec<Option<(u64, u64)>>,
    finished: Arc<AtomicBool>,
}

#[derive(Clone, Copy, PartialEq)]
struct CanvasOffscreenGeometry {
    item: [f32; 2],
    viewport: [f32; 2],
}

enum CanvasTransfer {
    Mapping {
        pixels: PixelReadback,
        export: Option<CanvasExport>,
    },
    Tiled {
        readback: Box<TiledCanvasReadback>,
        export: Option<CanvasExport>,
    },
    Encoding(mpsc::Receiver<Result<String, String>>),
}

struct TiledCanvasReadback {
    scene: Node,
    drawing: Node,
    region: CanvasSnapshotRegion,
    frozen: FrozenCanvasCapture,
    tiles: Box<dyn Iterator<Item = CanvasSnapshotTile>>,
    pending: Option<(CanvasSnapshotTile, PixelReadback)>,
    rgba: Vec<u8>,
}

struct FrozenCanvasCapture {
    textures: FrozenItemTextures,
    theme: Palette,
    text_settings: (xrack_layout::FontScale, bool),
}

enum CanvasCaptureSources<'a> {
    Live {
        overrides: &'a [Node],
        isolate: bool,
    },
    Pin {
        overrides: &'a [Node],
        target: &'a mut Option<FrozenCanvasCapture>,
    },
    Frozen(&'a FrozenCanvasCapture),
}

const PIXEL_READ_TILE_SIDE: u32 = 4096;
// Rasterizing a transformed clip at the render target edge can cover part of
// its last pixel. Keep the tile's crop inside the rendered target.
const SNAPSHOT_TILE_MARGIN: u32 = 2;

struct CanvasExport {
    format: super::canvas_images::CanvasImageFormat,
    path: Option<std::path::PathBuf>,
}

#[derive(Clone, Copy)]
enum CanvasResolution {
    Scale(f32),
    ExplicitScale(f64),
    DevicePixels(f32),
    Exact([u32; 2]),
}

#[derive(Clone, Copy)]
struct CanvasSnapshotRegion {
    origin: [i64; 2],
    size: [u32; 2],
    resolution: CanvasResolution,
    content_coordinates: bool,
    dither_origin: CanvasDitherOrigin,
    tile: Option<CanvasSnapshotTile>,
}

#[derive(Clone, Copy)]
enum CanvasDitherOrigin {
    Target,
    Source,
    Output,
}

#[derive(Clone, Copy)]
struct CanvasSnapshotTile {
    offset: [u32; 2],
    size: [u32; 2],
}

pub(super) use xrack_assets::unpremultiply_rgba as straight_alpha;

struct AuthoredCanvasPaint {
    transform: Transform2D,
    inverse: Transform2D,
    unit: f64,
}

impl AuthoredCanvasPaint {
    fn for_node(node: &Node, unit: f64) -> Option<Self> {
        let xrack_runtime::PropertyRef::Transform2D(transform) =
            node.properties.get("__canvas-path-authored-paint")?
        else {
            return None;
        };
        let [a, b, c, d, _, _] = transform.coefficients();
        let inverse =
            Transform2D::from_coefficients([a / unit, b / unit, c / unit, d / unit, 0.0, 0.0])
                .inverse()?;
        Some(Self {
            transform: *transform,
            inverse,
            unit,
        })
    }

    fn point(&self, x: f64, y: f64) -> [f64; 2] {
        let point = self.transform.map_point(Point2D::new(Length(x), Length(y)));
        let point = self.inverse.map_point(point);
        [point.x.0, point.y.0]
    }

    fn repeat_phase(&self, axis: usize, pixels: u32, anchor: f64, offset: f64) -> Option<f64> {
        let [a, b, c, d, tx, ty] = self.transform.coefficients();
        let determinant = a * d - b * c;
        let period = f64::from(pixels);
        let numerator_period = determinant.abs() * period;
        if !numerator_period.is_finite() || numerator_period == 0.0 {
            return None;
        }
        let [u, v] = [[d, -c], [-b, a]][axis];
        // Reduce the translated origin before combining it with the authored
        // pixel offset. The products are the numerator of the inverse map.
        let remainder = |coefficient: f64, position: f64| {
            let product = coefficient * position;
            product.rem_euclid(numerator_period)
                + coefficient
                    .mul_add(position, -product)
                    .rem_euclid(numerator_period)
        };
        let phase =
            (remainder(u, tx) + remainder(v, ty)).rem_euclid(numerator_period) / determinant;
        let pixel_phase =
            (anchor.rem_euclid(period) + phase + (offset / self.unit).rem_euclid(period))
                .rem_euclid(period);
        let position = pixel_phase * self.unit;
        position.is_finite().then_some(position)
    }
}

// Keep the command's geometry and layout, replacing only its source paint.
// Images use the same destination placement as their normal sampling path.

// Fill and stroke are successive paint operations. Each pass blends with
// the destination left by the preceding pass.

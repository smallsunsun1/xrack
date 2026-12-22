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
    Transform2D, Value, VectorSegment,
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
            Some(Value::Transform2D(transform)) => *transform,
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
        Some(Value::Length(Length(value))) if value.is_finite() => *value,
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
        drawing.children[..start].fill_with(Node::hidden);
        Cow::Owned(drawing)
    } else {
        Cow::Borrowed(node)
    }
}

fn canvas_drawing_box(size: [f32; 2], clip: bool) -> Node {
    let mut node = Node::new(ItemKind::Rectangle, None);
    for (name, side) in ["width", "height"].into_iter().zip(size) {
        node.properties.insert(name, Length(f64::from(side)).into());
    }
    node.properties.insert("clip", clip.into());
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
        image
            .properties
            .insert("width", Length(f64::from(width)).into());
        image
            .properties
            .insert("height", Length(f64::from(height)).into());
        image.properties.insert("image-rendering", rendering.into());
        image.properties.insert("__canvas-effect", true.into());
        image.properties.insert("__canvas-content", true.into());
        image
            .properties
            .insert("__canvas-history-image", self.replay_key().into());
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

impl FrozenCanvasCapture {
    fn capture(renderer: &Renderer, window: &Node, theme: Palette) -> Self {
        Self {
            textures: renderer.freeze_canvas_item_textures(window),
            theme,
            text_settings: renderer.text.canvas_text_settings(),
        }
    }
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

impl<'a> CanvasCaptureSources<'a> {
    fn readback(
        overrides: &'a [Node],
        region: CanvasSnapshotRegion,
        frozen: &'a mut Option<FrozenCanvasCapture>,
    ) -> Self {
        if region.tile.is_none() {
            return Self::Live {
                overrides,
                isolate: true,
            };
        }
        match frozen {
            Some(capture) => Self::Frozen(capture),
            None => Self::Pin {
                overrides,
                target: frozen,
            },
        }
    }
}

const PIXEL_READ_TILE_SIDE: u32 = 4096;
// Rasterizing a transformed clip at the render target edge can cover part of
// its last pixel. Keep the tile's crop inside the rendered target.
const SNAPSHOT_TILE_MARGIN: u32 = 2;

fn snapshot_tile_side(device: &wgpu::Device) -> u32 {
    device
        .limits()
        .max_texture_dimension_2d
        .saturating_sub(2 * SNAPSHOT_TILE_MARGIN)
        .clamp(1, PIXEL_READ_TILE_SIDE)
}

fn pixel_tiles(size: [u32; 2], side: u32) -> impl Iterator<Item = CanvasSnapshotTile> {
    (0..size[1]).step_by(side as usize).flat_map(move |y| {
        (0..size[0])
            .step_by(side as usize)
            .map(move |x| CanvasSnapshotTile {
                size: [(size[0] - x).min(side), (size[1] - y).min(side)],
                offset: [x, y],
            })
    })
}

fn copy_pixel_tile(rgba: &mut [u8], width: u32, pixels: &[u8], tile: CanvasSnapshotTile) {
    let stride = width as usize * 4;
    let [x, y] = tile.offset;
    let left = x as usize * 4;
    let margin = SNAPSHOT_TILE_MARGIN as usize;
    let inset = margin * 4;
    let row_pixels = tile.size[0] as usize * 4;
    let tile_stride = row_pixels + 2 * inset;
    for (row, bytes) in rgba
        .chunks_exact_mut(stride)
        .skip(y as usize)
        .zip(pixels.chunks_exact(tile_stride).skip(margin))
        .take(tile.size[1] as usize)
    {
        row[left..left + row_pixels].copy_from_slice(&bytes[inset..inset + row_pixels]);
    }
}

fn allocate_readback([width, height]: [u32; 2]) -> Result<Vec<u8>, String> {
    let len = width as usize * height as usize * 4;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(len)
        .map_err(|error| error.to_string())?;
    rgba.resize(len, 0);
    Ok(rgba)
}

fn read_snapshot_tiles(
    region: CanvasSnapshotRegion,
    side: u32,
    mut read: impl FnMut(CanvasSnapshotRegion) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let size = region.output_size();
    if size.into_iter().all(|edge| edge <= side) {
        return read(region);
    }
    let mut rgba = allocate_readback(size)?;
    for tile in pixel_tiles(size, side) {
        let pixels = read(region.for_tile(tile))?;
        copy_pixel_tile(&mut rgba, size[0], &pixels, tile);
    }
    Ok(rgba)
}

fn read_device_viewport(
    region: CanvasSnapshotRegion,
    viewport: [u32; 2],
    side: u32,
    read: impl FnMut(CanvasSnapshotRegion) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let [columns, rows] = std::array::from_fn(|axis| {
        let origin = region.origin[axis];
        let index = |pixel: u32| {
            i64::from(pixel)
                .saturating_sub(origin)
                .clamp(0, i64::from(region.size[axis]))
        };
        index(0) as usize..index(viewport[axis]) as usize
    });
    if columns.is_empty() || rows.is_empty() {
        return allocate_readback(region.size);
    }
    // A padded export must rasterize the same viewport as get-image-data.
    // Changing the target dimensions can round fractional edge coverage
    // differently even when the drawing and device scale are identical.
    if region.origin == [0, 0]
        && region.size != viewport
        && region.size[0] >= viewport[0]
        && region.size[1] >= viewport[1]
    {
        let pixels = read_snapshot_tiles(
            CanvasSnapshotRegion {
                size: viewport,
                ..region
            },
            side,
            read,
        )?;
        let mut padded = allocate_readback(region.size)?;
        for (src, dst) in pixels
            .chunks_exact(viewport[0] as usize * 4)
            .zip(padded.chunks_exact_mut(region.size[0] as usize * 4))
        {
            dst[..src.len()].copy_from_slice(src);
        }
        return Ok(padded);
    }
    // Preserve the crop and tile origins used to rasterize shadows and paths.
    // A larger target can cover the fractional edge beyond the rounded bitmap.
    let mut rgba = read_snapshot_tiles(region, side, read)?;
    let [width, height] = region.size.map(|side| side as usize);
    if columns.len() != width || rows.len() != height {
        for (y, row) in rgba.chunks_exact_mut(width * 4).enumerate() {
            if rows.contains(&y) {
                row[..columns.start * 4].fill(0);
                row[columns.end * 4..].fill(0);
            } else {
                row.fill(0);
            }
        }
    }
    Ok(rgba)
}

fn poll_pixel_readback(pixels: &PixelReadback) -> Result<Option<Vec<u8>>, String> {
    match pixels.ready.try_recv() {
        Ok(Ok(())) => pixels.pixels().map(Some),
        Ok(Err(error)) => Err(error.to_string()),
        Err(mpsc::TryRecvError::Empty) => Ok(None),
        Err(mpsc::TryRecvError::Disconnected) => Err("Canvas GPU readback stopped".into()),
    }
}

struct CanvasExport {
    format: super::canvas_images::CanvasImageFormat,
    path: Option<std::path::PathBuf>,
}

impl CanvasExport {
    fn from_request(node: &Node, kind: i64) -> Result<Option<Self>, String> {
        use super::canvas_images::CanvasImageFormat;
        let value = node.text("canvas-request-text").unwrap_or_default();
        let directory = node
            .text("canvas-request-directory")
            .or_else(|| node.text("canvas-resource-directory"))
            .unwrap_or_default();
        let png = CanvasImageFormat::Standard(::image::ImageFormat::Png);
        let (format, path) = match kind {
            2 => (png, None),
            4 => (
                png,
                Some(super::canvas_images::output_path(directory, value)),
            ),
            6 => {
                let path = super::canvas_images::output_path(directory, value);
                (CanvasImageFormat::from_path(&path)?, Some(path))
            }
            7 => (CanvasImageFormat::from_mime_type(value)?, None),
            _ => return Ok(None),
        };
        Ok(Some(Self { format, path }))
    }

    fn encode(self, size: [u32; 2], mut rgba: Vec<u8>) -> Result<String, String> {
        if !self.format.uses_premultiplied_pixels() {
            straight_alpha(&mut rgba);
        }
        if let Some(path) = self.path {
            super::canvas_images::save(self.format, size, rgba, &path)?;
            Ok(String::new())
        } else {
            let bytes = super::canvas_images::encode(self.format, size, rgba)?;
            let mut url = format!("data:{};base64,", self.format.mime_type());
            base64::engine::general_purpose::STANDARD.encode_string(bytes, &mut url);
            Ok(url)
        }
    }

    fn start(
        self,
        size: [u32; 2],
        rgba: Vec<u8>,
    ) -> Result<mpsc::Receiver<Result<String, String>>, String> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let encode = move || {
            let _ = sender.send(self.encode(size, rgba));
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::Builder::new()
            .name("xrack-canvas-export".into())
            .spawn(encode)
            .map_err(|error| error.to_string())?;
        #[cfg(target_arch = "wasm32")]
        encode();
        Ok(receiver)
    }
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn canvas_export_crop_axis(offset: f64, extent: f64, scale: f32) -> (i64, u32) {
    let scale = f64::from(scale);
    let start = offset * scale;
    let rounded_start = start.round();
    if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&rounded_start) {
        let rounded_end = ((offset + extent) * scale).round();
        return (rounded_start as i64, (rounded_end - rounded_start) as u32);
    }

    // Compute the span after cancelling the large integer part. The crop
    // coordinate is only needed later when intersecting the device buffer.
    let phase = if start.is_finite() {
        offset.mul_add(scale, -start.trunc()).fract()
    } else {
        0.0
    };
    let round_relative = |value: f64, nonnegative: bool| {
        let lower = value.floor();
        let fraction = value - lower;
        if fraction > 0.5 || (fraction == 0.5 && nonnegative) {
            lower + 1.0
        } else {
            lower
        }
    };
    let rounded_end = round_relative(phase + extent * scale, offset >= -extent);
    let rounded_phase = round_relative(phase, offset >= 0.0);
    (rounded_start as i64, (rounded_end - rounded_phase) as u32)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn synchronous_canvas_export(
    drawing: &Node,
    target: CanvasExportTarget<'_>,
    scale: f32,
) -> Result<(CanvasExport, CanvasSnapshotRegion), String> {
    use super::canvas_images::CanvasImageFormat;
    let (export, image_size) = match target {
        CanvasExportTarget::DataUrl(mime) => {
            let format = match mime.to_ascii_lowercase().as_str() {
                "" => CanvasImageFormat::Standard(::image::ImageFormat::Png),
                "image/png"
                | "image/bmp"
                | "image/jpeg"
                | "image/x-portable-pixmap"
                | "image/tiff"
                | "image/xpm" => CanvasImageFormat::from_mime_type(mime)?,
                _ => return Err("unsupported Canvas data URL MIME type".into()),
            };
            (CanvasExport { format, path: None }, [0, 0])
        }
        CanvasExportTarget::File { path, size } => {
            if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
                return Err("Canvas cannot save to a local path in a browser".into());
            }
            let path = super::canvas_images::output_path(
                drawing
                    .text("canvas-resource-directory")
                    .unwrap_or_default(),
                path,
            );
            let format = CanvasImageFormat::from_path(&path)?;
            (
                CanvasExport {
                    format,
                    path: Some(path),
                },
                size,
            )
        }
    };
    let (origin, size) = if image_size.iter().all(|&side| side > 0) {
        let [width, height] = image_size.map(u32::try_from);
        (
            [0, 0],
            [
                width.map_err(|_| "invalid Canvas export width")?,
                height.map_err(|_| "invalid Canvas export height")?,
            ],
        )
    } else {
        // Qt crops its backing viewport image in device pixels. On a virtual
        // Canvas the crop origin is canvasWindow.topLeft(), including when
        // that origin causes part of the crop to fall outside the buffer.
        let [x, y] = ["canvas-offset-x", "canvas-offset-y"]
            .map(|name| xrack_runtime::canvas_logical_length(drawing, name).unwrap_or_default());
        let [width, height] = xrack_runtime::canvas_logical_viewport_size(drawing);
        let (x, width) = canvas_export_crop_axis(x, width, scale);
        let (y, height) = canvas_export_crop_axis(y, height, scale);
        ([x, y], [width, height])
    };
    Ok((
        export,
        CanvasSnapshotRegion {
            origin,
            size,
            resolution: CanvasResolution::DevicePixels(scale),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Source,
            tile: None,
        },
    ))
}

impl TiledCanvasReadback {
    fn poll(&mut self, renderer: &mut Renderer) -> Poll<Result<Vec<u8>, String>> {
        let Some((tile, readback)) = self.pending.take() else {
            return Poll::Ready(Err("Canvas tile mapping is missing".into()));
        };
        match poll_pixel_readback(&readback)? {
            Some(pixels) => {
                copy_pixel_tile(&mut self.rgba, self.region.output_size()[0], &pixels, tile)
            }
            None => {
                self.pending = Some((tile, readback));
                return Poll::Pending;
            }
        }
        // Release the mapped buffer before asking the next frame for another.
        drop(readback);
        let Some(tile) = self.tiles.next() else {
            return Poll::Ready(Ok(std::mem::take(&mut self.rgba)));
        };
        let (readback, _) = renderer.with_canvas_snapshot_frame(
            &self.scene,
            &self.drawing,
            self.region.for_tile(tile),
            CanvasCaptureSources::Frozen(&self.frozen),
            |renderer, window, size, frame| {
                renderer.begin_snapshot_frame(window, size[0], size[1], None, frame)
            },
        )?;
        self.pending = Some((tile, readback));
        Poll::Pending
    }
}

impl CanvasTransfer {
    fn poll(
        &mut self,
        renderer: &mut Renderer,
        id: i64,
        poll_error: Option<&str>,
    ) -> Poll<Result<CanvasFrameResult, String>> {
        let mut result = CanvasFrameResult::new(id);
        match self {
            Self::Mapping { pixels, export } => {
                if let Some(error) = poll_error {
                    return Poll::Ready(Err(error.into()));
                }
                let Some(mut rgba) = poll_pixel_readback(pixels)? else {
                    return Poll::Pending;
                };
                let size = [pixels.width, pixels.height];
                if let Some(export) = export.take() {
                    *self = Self::Encoding(export.start(size, rgba)?);
                    return Poll::Pending;
                }
                straight_alpha(&mut rgba);
                result.pixels = TextureData2D::from_rgba8(size[0].into(), size[1].into(), rgba);
            }
            Self::Tiled { readback, export } => {
                if let Some(error) = poll_error {
                    return Poll::Ready(Err(error.into()));
                }
                let Poll::Ready(rgba) = readback.poll(renderer) else {
                    return Poll::Pending;
                };
                let mut rgba = rgba?;
                let [width, height] = readback.region.output_size();
                if let Some(export) = export.take() {
                    *self = Self::Encoding(export.start([width, height], rgba)?);
                    return Poll::Pending;
                }
                straight_alpha(&mut rgba);
                result.pixels = TextureData2D::from_rgba8(width.into(), height.into(), rgba);
            }
            Self::Encoding(receiver) => match receiver.try_recv() {
                Ok(url) => result.data_url = url?,
                Err(mpsc::TryRecvError::Empty) => return Poll::Pending,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Poll::Ready(Err("Canvas image encoder stopped".into()));
                }
            },
        }
        Poll::Ready(Ok(result))
    }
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

impl CanvasSnapshotRegion {
    fn output_size(self) -> [u32; 2] {
        match self.resolution {
            CanvasResolution::Scale(scale) => self.size.map(|side| {
                let pixels = f64::from(side) * f64::from(scale);
                // Match device-space coordinate precision while it still
                // distinguishes consecutive pixel indices.
                if pixels <= f64::from(1_u32 << f32::MANTISSA_DIGITS) {
                    (pixels as f32).ceil() as u32
                } else {
                    pixels.ceil() as u32
                }
            }),
            CanvasResolution::ExplicitScale(scale) => self.size.map(|side| {
                let pixels = f64::from(side) * scale;
                let nearest = pixels.round();
                // A decimal product can land one floating-point step above
                // a whole pixel, as with 50 times 0.14.
                if (pixels - nearest).abs() <= f64::EPSILON * pixels {
                    nearest as u32
                } else {
                    pixels.ceil() as u32
                }
            }),
            CanvasResolution::DevicePixels(_) => self.size,
            CanvasResolution::Exact(size) => size,
        }
    }

    fn export_size(self) -> Result<[u32; 2], String> {
        let size = self.output_size();
        if !TextureData2D::accepts_size(size) {
            return Err("invalid Canvas export size".into());
        }
        Ok(size)
    }

    fn for_tile(self, tile: CanvasSnapshotTile) -> Self {
        Self {
            tile: Some(tile),
            ..self
        }
    }
}

fn canvas_item_size(node: &Node) -> Option<[f32; 2]> {
    let side = |resolved, requested| {
        node.length(resolved)
            .filter(|side| *side >= 0.0)
            .or_else(|| node.length(requested))
            .map(|side| side.max(0.0))
    };
    Some([
        side("canvas-item-w", "width")?,
        side("canvas-item-h", "height")?,
    ])
}

fn measured_canvas_item_size(node: &Node) -> Option<[f32; 2]> {
    let size = [node.length("canvas-item-w")?, node.length("canvas-item-h")?];
    size.iter().all(|side| *side >= 0.0).then_some(size)
}

fn canvas_item_size_at(layout: &LayoutNode, path: &[usize]) -> Option<[f32; 2]> {
    let item = path
        .iter()
        .try_fold(layout, |item, &index| item.child_at(index))?;
    item.visible
        .then_some([item.bounds.width, item.bounds.height])
}

fn find_canvas_capture_value<T: PartialEq>(
    scene: &Node,
    drawing: &Node,
    mut value: impl FnMut(&Node, LayoutDirection, &[usize]) -> Option<T>,
) -> Option<T> {
    fn find<T>(
        node: &Node,
        inherited: LayoutDirection,
        path: &mut Vec<usize>,
        value: &mut impl FnMut(&Node, LayoutDirection, &[usize]) -> Option<T>,
    ) -> Option<T> {
        let direction = node.layout_direction().unwrap_or(inherited);
        value(node, direction, path).or_else(|| {
            node.materialized_children().find_map(|(index, child)| {
                path.push(index);
                let result = find(child, direction, path, value);
                path.pop();
                result
            })
        })
    }

    let fallback = scene.layout_direction().unwrap_or_default();
    let owner = drawing
        .mounted_item()
        .map(|owner| owner.id().raw())
        .or_else(|| drawing.text("__canvas-viewport-id")?.parse().ok());
    let exact = |node: &Node| {
        node.shares_storage_with(drawing)
            || owner.is_some() && node.mounted_item().map(|owner| owner.id().raw()) == owner
    };
    let mut path = Vec::new();
    if let Some(value) = find(scene, fallback, &mut path, &mut |node, direction, path| {
        exact(node).then(|| value(node, direction, path)).flatten()
    }) {
        return Some(value);
    }
    // Before availability is delivered a detached source has no mount ID.
    // Match its command model only when all matching canvases agree.
    if owner.is_none()
        && let Some(model) = drawing.int("__canvas-model")
    {
        let mut from_model = |node: &Node, direction, path: &[usize]| {
            (node.int("__canvas-model") == Some(model))
                .then(|| value(node, direction, path))
                .flatten()
        };
        let matched = find(scene, fallback, &mut path, &mut from_model)?;
        return find(scene, fallback, &mut path, &mut |node, direction, path| {
            from_model(node, direction, path).filter(|other| *other != matched)
        })
        .is_none()
        .then_some(matched);
    }
    None
}

fn canvas_capture_direction(scene: &Node, drawing: &Node) -> LayoutDirection {
    drawing
        .layout_direction()
        .or_else(|| find_canvas_capture_value(scene, drawing, |_, direction, _| Some(direction)))
        .unwrap_or_else(|| scene.layout_direction().unwrap_or_default())
}

fn canvas_snapshot_item_geometry(
    scene: &Node,
    source: &Node,
    mut measure: impl FnMut(&[usize]) -> Option<[f32; 2]>,
) -> Option<([f32; 2], bool)> {
    if let Some(size) = measured_canvas_item_size(source) {
        return Some((size, source.boolean("clip", true)));
    }
    let viewport = xrack_runtime::canvas_viewport_size(source);
    let rounded = source
        .length("border-radius")
        .is_some_and(|radius| radius > 0.0);
    find_canvas_capture_value(scene, source, |node, _, path| {
        let size = measured_canvas_item_size(node)
            .or_else(|| measure(path))
            .or_else(|| canvas_item_size(node))?;
        let explicit = xrack_runtime::canvas_viewport_override(node)
            .iter()
            .any(Option::is_some);
        let default_clip = !explicit
            || node
                .length("border-radius")
                .is_some_and(|radius| radius > 0.0);
        let clip = node.boolean("clip", true);
        // Preserve authored clipping and use the source's current radius for the default.
        let clip = if clip == default_clip {
            rounded || (!explicit && size == viewport)
        } else {
            clip
        };
        Some((size, clip))
    })
}

fn inherit_canvas_fonts(scene: &Node, window: &mut Node) {
    for name in [
        "default-font",
        "default-font-family",
        "default-font-weight",
        "default-font-size",
        "default-font-italic",
    ] {
        if let Some(value) = scene.properties.get(name) {
            window.properties.insert(name, value.clone());
        }
    }
    if let Some(fonts) = scene.fonts {
        window.set_embedded_fonts(fonts);
    }
    window.set_loaded_fonts(scene.loaded_fonts.clone());
}

fn collect_unavailable_canvases<'a>(node: &'a Node, pending: &mut Vec<&'a Node>) {
    if !node.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame) {
        return;
    }
    if node.window_registrations().is_some_and(|registrations| {
        registrations
            .canvas
            .as_ref()
            .is_some_and(CanvasFrameRegistration::awaiting_availability)
    }) {
        pending.push(node);
    }
    for (_, child) in node.materialized_children() {
        collect_unavailable_canvases(child, pending);
    }
}

fn pending_drawing(canvas: &Node) -> Option<Node> {
    canvas
        .window_registrations()?
        .canvas
        .as_ref()?
        .drawing()
        .cloned()
}

fn request_drawing(canvas: &Node) -> Result<Node, String> {
    pending_drawing(canvas).ok_or_else(|| "missing drawing for Canvas request".to_owned())
}

fn snapshot_sources(canvas: &Node) -> Vec<Node> {
    canvas
        .window_registrations()
        .and_then(|registrations| Some(registrations.canvas.as_ref()?.sources().to_vec()))
        .unwrap_or_default()
}

fn decode_canvas_image(image: &xrack_runtime::ImageAsset) -> Result<TextureData2D, String> {
    let frame = image.frame(0);
    if let Some(pixels) = frame.canvas_pixels() {
        return Ok(pixels.clone());
    }
    let Some(image) = frame.pixels() else {
        return Ok(TextureData2D::default());
    };
    let raster = match image.format {
        xrack_runtime::ImageFormat::Png | xrack_runtime::ImageFormat::Rgba8 => {
            xrack_assets::decode_bitmap(image.format, image.bytes, image.size)?
        }
        xrack_runtime::ImageFormat::Svg => {
            let mut raster = xrack_assets::rasterize_svg(image.bytes, image.size)?;
            straight_alpha(&mut raster.rgba);
            raster
        }
    };
    let [width, height] = raster.size.map(i64::from);
    Ok(TextureData2D::from_rgba8(width, height, raster.rgba))
}

pub(super) use xrack_assets::unpremultiply_rgba as straight_alpha;

pub(crate) fn has_effects(node: &Node) -> bool {
    node.boolean("__canvas-effect", false)
}

pub(crate) fn uses_ancestor_clip(node: &Node) -> bool {
    // Clipping a command to its own layout frame would apply its fractional
    // edge coverage a second time. The Canvas and its authored clips own it.
    node.boolean("__canvas-local-blend", false)
        || (node.kind == ItemKind::Rectangle
            && (node.boolean("__canvas-command-state", false)
                || node.boolean("__canvas-device-coverage", false)))
}

pub(crate) fn immediate_canvas_drawing_start(node: &Node) -> Option<usize> {
    let start = xrack_runtime::canvas_drawing_start(node)?;
    let first = node.children.get(start)?;
    // Tiled, threaded and explicitly isolated drawings own a separate paint pass.
    (!(first.boolean("__canvas-effect", false) && first.boolean("__canvas-content", false)))
        .then_some(start)
}

impl Renderer {
    pub(crate) fn layout_canvas_texture(
        &mut self,
        node: &Node,
        placed: &LayoutNode,
    ) -> (Node, LayoutNode) {
        let mut drawing = node.clone();
        let bounds = placed.bounds;
        let viewport = xrack_layout::canvas_viewport_bounds(node, bounds).unwrap_or(bounds);
        for (name, length) in [("width", bounds.width), ("height", bounds.height)] {
            drawing
                .properties
                .insert(name, Length(f64::from(length)).into());
        }
        drawing.properties.insert("texture-only", true.into());
        drawing.properties.insert(
            "layout-direction",
            placed
                .layout_direction_override()
                .unwrap_or_default()
                .into(),
        );
        self.text.canvas_fonts().apply_to_window(&mut drawing);
        let layout = self.layout_with_input(
            &drawing,
            xrack_layout::Size::new(viewport.width, viewport.height),
            &Interaction::default(),
        );
        (drawing, layout)
    }

    pub(crate) fn canvas_target_bounds(&self) -> Rect {
        let target = Rect::new(
            0.0,
            0.0,
            self.canvas.width() as f32,
            self.canvas.height() as f32,
        );
        crate::image::canvas_source_bounds(&self.canvas, target)
    }

    fn with_canvas_layer_capture<T>(&mut self, paint: impl FnOnce(&mut Self) -> T) -> T {
        let previous = std::mem::replace(&mut self.canvas_layer_capture, true);
        let result = paint(self);
        self.canvas_layer_capture = previous;
        result
    }

    pub(crate) fn fractional_canvas_drawing_range(
        &self,
        node: &Node,
        layout: &LayoutNode,
        children: std::ops::Range<usize>,
    ) -> Option<std::ops::Range<usize>> {
        let start = immediate_canvas_drawing_start(node)?;
        if self.canvas_layer_capture || self.canvas_viewport_clip().is_none() {
            return None;
        }
        // Layout orders generated Canvas drawings in one consecutive run
        // between the authored children beneath and above the drawing.
        let mut indices = layout
            .paint_entries(node)
            .enumerate()
            .take(children.end)
            .skip(children.start)
            .filter_map(|(index, (path, _, _))| {
                path.direct_index()
                    .is_some_and(|index| index >= start)
                    .then_some(index)
            });
        let first = indices.next()?;
        Some(first..indices.last().unwrap_or(first) + 1)
    }

    pub(crate) fn canvas_source_touches_fractional_edge(
        &self,
        node: &Node,
        layout: &LayoutNode,
    ) -> bool {
        self.canvas_composite_target.as_ref().is_some_and(|target| {
            target.has_fractional_viewport()
                && target.crosses_fractional_edge(
                    composite::ink_bounds(node, layout)
                        .map(|bounds| canvas_transform(&self.canvas).map_rect(bounds)),
                )
        })
    }

    /// Set the drawable scale before servicing callbacks in a new window.
    #[doc(hidden)]
    pub fn set_canvas_device_scale(&mut self, scale: f32) {
        if scale.is_finite() && scale > 0.0 {
            self.canvas_frame_scale = scale;
        }
    }

    /// Bind synchronous Canvas operations to a window without borrowing its
    /// renderer while user callbacks execute.
    #[doc(hidden)]
    pub fn canvas_callback_scope(&mut self, scene: Rc<Node>) -> CanvasCallbackScope {
        let text = self.text.canvas_text_scope(&scene);
        let viewports = self.canvas_viewports.clone();
        let pixels = xrack_runtime::CanvasPixelScope::enter(decode_canvas_image)
            .with_viewport_pinner(move |owner, model, drawing| {
                viewports.pin(owner, model, drawing)
            });
        #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
        let pixels = {
            let window_scale = self.canvas_frame_scale;
            let tile_side = snapshot_tile_side(&self.device);
            let layout = self.canvas_snapshot_layout(scene.clone());
            let read = Rc::new(self.synchronous_canvas_reader(scene));
            let export = read.clone();
            let viewports = self.canvas_viewports.clone();
            let export_viewports = viewports.clone();
            pixels
                .with_viewport_layout(layout)
                .with_reader(move |drawing, sources, mut origin, mut size, coordinates| {
                    let viewport = (coordinates == CanvasPixelCoordinates::DeviceViewport)
                        .then(|| viewports.device_size(drawing, window_scale));
                    if size == [0, 0] && coordinates != CanvasPixelCoordinates::Content {
                        origin = [0, 0];
                        size = viewport.unwrap_or_else(|| {
                            xrack_runtime::canvas_logical_viewport_size(drawing)
                                .map(|extent| extent.ceil() as u32)
                        });
                        if !TextureData2D::accepts_size(size) {
                            return Err("invalid Canvas viewport pixel size".into());
                        }
                    }
                    let resolution = if viewport.is_some() {
                        CanvasResolution::DevicePixels(window_scale)
                    } else {
                        CanvasResolution::Scale(1.0)
                    };
                    let content_coordinates = coordinates == CanvasPixelCoordinates::Content;
                    let region = CanvasSnapshotRegion {
                        origin,
                        size,
                        resolution,
                        content_coordinates,
                        dither_origin: CanvasDitherOrigin::Source,
                        tile: None,
                    };
                    let mut frozen = None;
                    let read = |part| {
                        let capture = CanvasCaptureSources::readback(sources, part, &mut frozen);
                        read(drawing, part, capture).map(|snapshot| snapshot.rgba)
                    };
                    let mut rgba = match viewport {
                        Some(viewport) => read_device_viewport(region, viewport, tile_side, read)?,
                        None => read_snapshot_tiles(region, tile_side, read)?,
                    };
                    straight_alpha(&mut rgba);
                    Ok(TextureData2D::from_rgba8(
                        size[0].into(),
                        size[1].into(),
                        rgba,
                    ))
                })
                .with_exporter(move |drawing, sources, target| {
                    let (writer, region) =
                        synchronous_canvas_export(drawing, target, window_scale)?;
                    let size = region.export_size()?;
                    let viewport = export_viewports.device_size(drawing, window_scale);
                    let mut frozen = None;
                    let pixels = read_device_viewport(region, viewport, tile_side, |part| {
                        let capture = CanvasCaptureSources::readback(sources, part, &mut frozen);
                        export(drawing, part, capture).map(|snapshot| snapshot.rgba)
                    })?;
                    writer.encode(size, pixels)
                })
        };
        CanvasCallbackScope {
            _text: text,
            _pixels: pixels,
        }
    }

    #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
    fn canvas_snapshot_layout(
        &self,
        scene: Rc<Node>,
    ) -> impl Fn(&Node, Option<[f32; 2]>) -> Option<[f32; 2]> + 'static + use<> {
        let (_, make_fonts) = self.text.canvas_capture_fonts();
        let (text_scale, bold) = self.text.canvas_text_settings();
        let layout = std::cell::OnceCell::new();
        move |drawing, submitted| {
            find_canvas_capture_value(&scene, drawing, |node, _, path| {
                if submitted.is_none()
                    && let Some(size) = measured_canvas_item_size(node)
                {
                    return Some(size);
                }
                let layout = layout.get_or_init(|| {
                    let [width, height] = xrack_runtime::canvas_viewport_size(drawing);
                    let size = xrack_layout::Size::new(
                        scene.length("width").unwrap_or(width),
                        scene.length("height").unwrap_or(height),
                    );
                    let mut text = make_fonts();
                    text.set_font_scale(text_scale.clone());
                    text.set_system_bold_text(bold);
                    xrack_layout::layout_with_input(
                        &scene,
                        size,
                        &mut text,
                        &Interaction::default(),
                    )
                });
                let measured = canvas_item_size_at(layout, path)?;
                let Some(submitted) = submitted else {
                    return Some(measured);
                };
                let before_callback = canvas_item_size(node).unwrap_or(submitted);
                // An authored resize inside the callback is newer than its scene.
                Some(std::array::from_fn(|axis| {
                    if submitted[axis] == before_callback[axis] {
                        measured[axis]
                    } else {
                        submitted[axis]
                    }
                }))
            })
        }
    }

    #[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
    fn synchronous_canvas_reader(
        &self,
        scene: Rc<Node>,
    ) -> impl Fn(&Node, CanvasSnapshotRegion, CanvasCaptureSources<'_>) -> Result<Snapshot, String>
    + 'static
    + use<> {
        let device = crate::RenderDevice {
            instance: self.instance.clone(),
            adapter: self.adapter.clone(),
            device: self.device.clone(),
            queue: self.queue.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            programs: self.programs.clone(),
            system_fonts: self.system_fonts.clone(),
        };
        let cached = self.canvas_pixel_renderer.clone();
        let viewports = self.canvas_viewports.clone();
        let window_scale = self.canvas_frame_scale;
        let (font_context, make_fonts) = self.text.canvas_capture_fonts();
        let fonts = self.text.canvas_fonts();
        let theme = self.theme;
        let color_scheme = self.system_color_scheme;
        let increased_contrast = self.system_increased_contrast;
        let switch_labels = self.system_switch_labels;
        let button_shapes = self.system_button_shapes;
        let differentiate_without_color = self.system_differentiate_without_color;
        move |drawing, region, capture| {
            let mut guard = cached
                .try_borrow_mut()
                .map_err(|_| "Canvas pixel read is already running")?;
            let needs_renderer = guard
                .as_ref()
                .is_none_or(|state| !Rc::ptr_eq(&state.fonts, &font_context));
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            let needs_renderer =
                needs_renderer || guard.as_ref().is_some_and(|state| state.surface.is_lost());
            if needs_renderer {
                #[cfg(not(target_arch = "wasm32"))]
                let capture_device = device.clone();
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                let (surface, capture_device) =
                    super::canvas_readback_web::ReadbackSurface::new(device.clone())?;
                *guard = Some(CachedCanvasRenderer {
                    fonts: font_context.clone(),
                    renderer: Renderer::with_device_and_text(capture_device, make_fonts())?,
                    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                    surface,
                });
            }
            let state = guard.as_mut().ok_or("Canvas pixel renderer unavailable")?;
            let renderer = &mut state.renderer;
            renderer.canvas_viewports = viewports.clone();
            renderer.canvas_frame_scale = window_scale;
            renderer.theme = theme;
            renderer.system_color_scheme = color_scheme;
            renderer.system_increased_contrast = increased_contrast;
            renderer.system_switch_labels = switch_labels;
            renderer.system_button_shapes = button_shapes;
            renderer.system_differentiate_without_color = differentiate_without_color;
            let mut window = scene.as_ref().clone();
            fonts.clone().apply(renderer, &mut window);
            #[cfg(not(target_arch = "wasm32"))]
            let snapshot = {
                let (pixels, layout) =
                    renderer.begin_canvas_snapshot(&window, drawing, region, capture)?;
                Snapshot {
                    width: pixels.width,
                    height: pixels.height,
                    rgba: pixels.wait(&renderer.device)?,
                    layout,
                }
            };
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            let snapshot = renderer.read_canvas_surface(
                &mut state.surface,
                &window,
                drawing,
                region,
                capture,
            )?;
            Ok(snapshot)
        }
    }

    /// Render a Canvas item by itself. The origin and size are in the item's
    /// visible logical coordinates. Outside the item, pixels stay transparent.
    /// Live captures resolve named textures at their current revisions.
    pub fn snapshot_canvas(
        &mut self,
        scene: &Node,
        id: &str,
        origin: [i32; 2],
        size: [u32; 2],
        scale: f32,
    ) -> Result<Snapshot, String> {
        let region = CanvasSnapshotRegion {
            origin: origin.map(i64::from),
            size,
            resolution: CanvasResolution::Scale(scale),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Target,
            tile: None,
        };
        let canvas = self.canvas_host_snapshot_source(scene, id, size)?;
        self.snapshot_canvas_region(
            scene,
            &canvas,
            region,
            CanvasCaptureSources::Live {
                overrides: &[],
                isolate: true,
            },
        )
    }

    fn canvas_host_snapshot_source<'a>(
        &mut self,
        scene: &'a Node,
        id: &str,
        fallback_size: [u32; 2],
    ) -> Result<Cow<'a, Node>, String> {
        let canvas = scene.find(id).ok_or("Canvas item was not found")?;
        if !canvas.properties.contains_key("canvas-content-w") {
            return Err(format!("item `{id}` is not a Canvas"));
        }
        let viewport = xrack_layout::Size::new(
            scene.length("width").unwrap_or(fallback_size[0] as f32),
            scene.length("height").unwrap_or(fallback_size[1] as f32),
        );
        // The host can capture a scene before its geometry observers run,
        // or after its parent layout changed since the last window frame.
        let layout = self.layout_with_input(scene, viewport, &Interaction::default());
        let Some(([width, height], direction)) =
            find_canvas_capture_value(scene, canvas, |_, direction, path| {
                canvas_item_size_at(&layout, path).map(|size| (size, direction))
            })
        else {
            return Ok(Cow::Borrowed(canvas));
        };
        let bounds = Rect::new(0.0, 0.0, width, height);
        let viewport = xrack_layout::canvas_viewport_bounds(canvas, bounds).unwrap_or(bounds);
        let [viewport_width, viewport_height] = canvas_layout_viewport_size(canvas, viewport);
        let mut drawing = canvas.clone();
        drawing
            .properties
            .insert("layout-direction", direction.into());
        for (name, side) in [
            ("canvas-item-w", f64::from(width)),
            ("canvas-item-h", f64::from(height)),
            ("canvas-viewport-w", viewport_width),
            ("canvas-viewport-h", viewport_height),
        ] {
            drawing.properties.insert(name, Length(side).into());
        }
        Ok(Cow::Owned(drawing))
    }

    fn snapshot_canvas_region(
        &mut self,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
    ) -> Result<Snapshot, String> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            self.text.set_window(scene);
            let mut snapshot =
                self.synchronous_canvas_reader(Rc::new(scene.clone()))(canvas, region, capture)?;
            straight_alpha(&mut snapshot.rgba);
            Ok(snapshot)
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let (readback, layout) = self.begin_canvas_snapshot(scene, canvas, region, capture)?;
            let mut rgba = readback.wait(&self.device)?;
            straight_alpha(&mut rgba);
            self.poll_viewport_gpu_timing();
            Ok(Snapshot {
                width: readback.width,
                height: readback.height,
                rgba,
                layout,
            })
        }
    }

    fn begin_canvas_snapshot(
        &mut self,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
    ) -> Result<(PixelReadback, LayoutNode), String> {
        self.with_canvas_snapshot_frame(
            scene,
            canvas,
            region,
            capture,
            |renderer, window, size, frame| {
                renderer.begin_snapshot_frame(window, size[0], size[1], None, frame)
            },
        )
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn read_canvas_surface(
        &mut self,
        surface: &mut super::canvas_readback_web::ReadbackSurface,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
    ) -> Result<Snapshot, String> {
        self.with_canvas_snapshot_frame(
            scene,
            canvas,
            region,
            capture,
            |renderer, window, size, frame| {
                let current = surface.frame(&renderer.adapter, &renderer.device, size)?;
                let layout = renderer.layout_with_input(
                    window,
                    xrack_layout::Size::new(
                        size[0] as f32 / frame.scale,
                        size[1] as f32 / frame.scale,
                    ),
                    frame.input,
                );
                renderer.paint_frame(window, &layout, &current.texture, frame)?;
                renderer.queue.present(current);
                Ok(Snapshot {
                    width: size[0],
                    height: size[1],
                    rgba: surface.rgba()?,
                    layout,
                })
            },
        )
    }

    fn with_canvas_snapshot_frame<T>(
        &mut self,
        scene: &Node,
        canvas: &Node,
        region: CanvasSnapshotRegion,
        capture: CanvasCaptureSources<'_>,
        render: impl FnOnce(&mut Self, &Node, [u32; 2], PaintFrame<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let CanvasSnapshotRegion {
            origin,
            size,
            mut resolution,
            content_coordinates,
            dither_origin,
            tile,
        } = region;
        let (sources, isolate_sources, frozen, pin) = match capture {
            CanvasCaptureSources::Live { overrides, isolate } => (overrides, isolate, None, None),
            CanvasCaptureSources::Pin { overrides, target } => {
                (overrides, true, None, Some(target))
            }
            CanvasCaptureSources::Frozen(frozen) => (&[][..], false, Some(frozen), None),
        };
        let previous = (!content_coordinates)
            .then(|| {
                self.canvas_viewports
                    .get(canvas, xrack_runtime::canvas_logical_viewport_size(canvas))
            })
            .flatten();
        let source_scale = previous
            .as_ref()
            .map_or(self.canvas_frame_scale, |viewport| viewport.scale);
        let raster = previous.as_ref().and_then(|viewport| {
            let texture = viewport.raster_on(&self.device)?;
            Some((viewport, texture))
        });
        let retained_textures = previous
            .as_ref()
            .and_then(|viewport| viewport.sources_on(&self.device));
        let fixed_textures = frozen
            .map(|capture| &capture.textures)
            .or(retained_textures.as_deref());
        let retained_fonts = if raster.is_none() {
            previous.as_ref().and_then(CanvasViewport::fonts)
        } else {
            None
        };
        let canvas = if let Some(previous) = &previous {
            if matches!(resolution, CanvasResolution::DevicePixels(_)) {
                resolution = CanvasResolution::DevicePixels(previous.scale);
            }
            &previous.drawing
        } else {
            canvas
        };
        let viewport_source = canvas;
        let drawing = canvas_drawing_only(canvas);
        let canvas = drawing.as_ref();
        let sources = if raster.is_some() || fixed_textures.is_some() {
            &[][..]
        } else {
            sources
        };
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let sources = if raster.is_none() && fixed_textures.is_none() {
            previous
                .as_ref()
                .and_then(|viewport| viewport.portable_sources.as_deref())
                .unwrap_or(sources)
        } else {
            sources
        };
        let viewport = xrack_layout::Size::new(
            scene.length("width").unwrap_or(size[0] as f32),
            scene.length("height").unwrap_or(size[1] as f32),
        );
        let input = Interaction::default();
        let mut scene_layout = None;
        let (sources, item_geometry) = {
            let mut geometry = |source: &Node| {
                canvas_snapshot_item_geometry(scene, source, |path| {
                    let root = scene_layout
                        .get_or_insert_with(|| self.layout_with_input(scene, viewport, &input));
                    canvas_item_size_at(root, path)
                })
            };
            let sources = sources
                .iter()
                .map(|source| {
                    let mut resolved = source.clone();
                    resolved.properties.insert(
                        "layout-direction",
                        canvas_capture_direction(scene, source).into(),
                    );
                    if isolate_sources
                        && previous.is_none()
                        && let Some(([width, height], clip)) = geometry(source)
                    {
                        let [viewport_width, viewport_height] =
                            xrack_runtime::canvas_viewport_size(source);
                        for (name, side) in [
                            ("width", width),
                            ("height", height),
                            ("canvas-view-w", viewport_width),
                            ("canvas-view-h", viewport_height),
                            ("canvas-viewport-w", viewport_width),
                            ("canvas-viewport-h", viewport_height),
                        ] {
                            resolved
                                .properties
                                .insert(name, Length(f64::from(side)).into());
                        }
                        resolved.properties.insert("clip", clip.into());
                    }
                    resolved
                })
                .collect::<Vec<_>>();
            let item_geometry = if previous.is_none()
                && !content_coordinates
                && (canvas.boolean("__canvas-snapshot-source", false)
                    || xrack_runtime::canvas_viewport_override(canvas)
                        .iter()
                        .any(Option::is_some))
            {
                geometry(viewport_source)
            } else {
                None
            };
            (sources, item_geometry)
        };
        let cached_scene = self
            .canvas_texture_scene
            .as_ref()
            .is_some_and(|(last, scale)| last.matches(scene) && *scale == source_scale);
        let samples_texture = |node: &Node| {
            node.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture)
        };
        if fixed_textures.is_none()
            && raster.is_none()
            && (isolate_sources || !cached_scene)
            && (samples_texture(canvas) || sources.iter().any(samples_texture))
        {
            // The Rust snapshot API may be called before the first window draw.
            self.text.set_window(scene);
            let layout =
                scene_layout.get_or_insert_with(|| self.layout_with_input(scene, viewport, &input));
            let frame = PaintFrame {
                input: &input,
                scale: source_scale,
                theme: self.palette(scene),
                transitions: None,
                indicator_phase: None,
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            };
            if isolate_sources {
                self.prepare_sync_canvas_textures(scene, layout, frame, canvas, &sources)?;
            } else {
                self.prepare_scene_item_textures(scene, layout, frame)?;
            }
        }
        let direction = canvas_capture_direction(scene, canvas);
        let mut canvas = if let Some((viewport, texture)) = raster {
            let ([width, height], rendering) = match resolution {
                CanvasResolution::DevicePixels(scale) => (
                    [
                        texture.width() as f32 / scale,
                        texture.height() as f32 / scale,
                    ],
                    ImageRendering::Pixelated,
                ),
                _ => (viewport.size(), ImageRendering::Smooth),
            };
            viewport.image_node(width, height, rendering)
        } else {
            drawing.into_owned()
        };
        // An isolated viewport has its own coordinate system and dimensions.
        // Its window anchors and transforms belong to the presentation.
        let viewport_size = xrack_runtime::canvas_viewport_size(&canvas);
        let item_size = if previous.is_some() || content_coordinates {
            viewport_size
        } else if let Some((size, clip)) = item_geometry {
            canvas.properties.insert("clip", clip.into());
            size
        } else if xrack_runtime::canvas_viewport_override(&canvas)
            .iter()
            .any(Option::is_some)
        {
            canvas_item_size(&canvas).unwrap_or(viewport_size)
        } else {
            viewport_size
        };
        canvas
            .properties
            .retain(|name, _| !name.starts_with("anchor-"));
        canvas.properties.remove("transform");
        canvas
            .properties
            .insert("layout-direction", direction.into());
        for (name, size) in ["width", "height"].into_iter().zip(item_size) {
            canvas
                .properties
                .insert(name, Length(f64::from(size)).into());
        }
        canvas.properties.insert("visible", true.into());
        canvas.properties.insert("texture-only", false.into());
        if item_size != viewport_size {
            // The isolated viewport crops the item without resizing its background or rounded clip.
            canvas.properties.insert("x", Length(0.0).into());
            canvas.properties.insert("y", Length(0.0).into());
            let mut viewport = canvas_drawing_box(viewport_size, true);
            viewport.children.push(canvas);
            canvas = viewport;
        }
        canvas.properties.remove("canvas-viewport-w");
        canvas.properties.remove("canvas-viewport-h");
        let full = region.output_size();
        let scale = match resolution {
            CanvasResolution::Scale(scale) | CanvasResolution::DevicePixels(scale) => scale,
            CanvasResolution::ExplicitScale(scale) => scale as f32,
            CanvasResolution::Exact(_) => 1.0,
        };
        let [width, height] = tile.map_or(full, |tile| {
            tile.size.map(|edge| edge + 2 * SNAPSHOT_TILE_MARGIN)
        });
        crate::validate_extent(
            width,
            height,
            scale,
            self.device.limits().max_texture_dimension_2d,
        )?;
        let divisor = match resolution {
            CanvasResolution::DevicePixels(_) => f64::from(scale),
            _ => 1.0,
        };
        let logical = if tile.is_some() {
            [width, height].map(|side| f64::from(side) / f64::from(scale))
        } else {
            let extent = match resolution {
                CanvasResolution::Scale(_) | CanvasResolution::ExplicitScale(_) => size,
                CanvasResolution::Exact(_) | CanvasResolution::DevicePixels(_) => full,
            };
            extent.map(|side| f64::from(side) / divisor)
        };
        let offset = tile.map_or([0.0; 2], |tile| {
            tile.offset
                .map(|offset| f64::from(offset) - f64::from(SNAPSHOT_TILE_MARGIN))
        });
        let mut window = Node::new(ItemKind::Window, None);
        window
            .properties
            .insert("background", xrack_runtime::Color(0).into());
        window.properties.insert("width", Length(logical[0]).into());
        window
            .properties
            .insert("height", Length(logical[1]).into());
        if let Some(fonts) = retained_fonts {
            fonts.clone().apply_to_window(&mut window);
        } else {
            inherit_canvas_fonts(scene, &mut window);
        }
        let exact = matches!(resolution, CanvasResolution::Exact(_));
        let crop = origin.map(|axis| axis as f64 / divisor);
        let device_scale = if exact {
            [
                f64::from(full[0]) / f64::from(size[0]),
                f64::from(full[1]) / f64::from(size[1]),
            ]
        } else {
            [f64::from(scale); 2]
        };
        let tile_shift: [f64; 2] = std::array::from_fn(|axis| offset[axis] / device_scale[axis]);
        let mut base = [0; 2];
        if content_coordinates {
            canvas.properties.insert("__canvas-layout", true.into());
            if canvas.boolean("__canvas-snapshot-source", false) {
                canvas.properties.insert("clip", true.into());
            }
            canvas.properties.remove("canvas-view-w");
            canvas.properties.remove("canvas-view-h");
            let tile_origin = std::array::from_fn(|axis| {
                origin[axis].saturating_add(tile_shift[axis].floor() as i64)
            });
            if let Some((origin, extent)) =
                xrack_runtime::rebase_canvas_content(&mut canvas, tile_origin)
            {
                base = origin;
                for (name, length) in [("width", extent[0]), ("height", extent[1])] {
                    canvas.properties.insert(name, Length(length).into());
                }
            } else {
                for (property, extent) in [
                    ("width", "canvas-content-w"),
                    ("height", "canvas-content-h"),
                ] {
                    if let Some(size) = xrack_runtime::canvas_logical_length(&canvas, extent) {
                        canvas.properties.insert(property, Length(size).into());
                    }
                }
                if let Some(content) = canvas
                    .children
                    .iter_mut()
                    .find(|child| child.boolean("__canvas-content", false))
                {
                    content.properties.insert("x", Length(0.0).into());
                    content.properties.insert("y", Length(0.0).into());
                }
            }
        }
        let pixel_origin =
            std::array::from_fn(|axis| (crop[axis] * device_scale[axis]).round() + offset[axis]);
        // A content export is a new image. Its tiles share that image's grid
        // even when the authored drawing and export region move together.
        let gradient_origin = match dither_origin {
            CanvasDitherOrigin::Target => None,
            // Keep the exact source phase for unit-scale content readback.
            // The painter's gradient dither repeats every 256 device pixels.
            CanvasDitherOrigin::Source if content_coordinates && device_scale == [1.0; 2] => {
                Some(std::array::from_fn(|axis| {
                    origin[axis].rem_euclid(256) as f64 + offset[axis]
                }))
            }
            CanvasDitherOrigin::Source => Some(pixel_origin),
            CanvasDitherOrigin::Output => Some(offset),
        };
        let mut text_origin = [0.0; 2];
        for (axis, name) in ["x", "y"].into_iter().enumerate() {
            // Keep integer crops on the full image's glyph grid. A
            // fractional crop still changes the sampled pixel phase.
            let local_crop = if content_coordinates {
                (i128::from(origin[axis]) - i128::from(base[axis])) as f64
            } else {
                crop[axis]
            };
            let text_offset = if content_coordinates && device_scale[axis] == 1.0 {
                local_crop + offset[axis]
            } else {
                let base_pixels = (base[axis] as f64 * device_scale[axis]).round();
                pixel_origin[axis] - base_pixels
            };
            text_origin[axis] = text_offset as f32;
            let position = if exact {
                local_crop
            } else {
                local_crop + tile_shift[axis]
            };
            canvas.properties.insert(name, Length(-position).into());
        }
        if exact {
            let mut scaled = Node::new(ItemKind::Rectangle, None);
            scaled.properties.insert("__canvas-layout", true.into());
            scaled
                .properties
                .insert("width", Length(f64::from(size[0])).into());
            scaled
                .properties
                .insert("height", Length(f64::from(size[1])).into());
            // Translate after scaling to keep the tile's pixel offset out of the
            // scale pivot and preserve precision for large output transforms.
            let scale = xrack_runtime::Transform2D::scale(
                f64::from(full[0]) / f64::from(size[0]),
                f64::from(full[1]) / f64::from(size[1]),
            );
            let shift =
                xrack_runtime::Transform2D::translation(Length(-offset[0]), Length(-offset[1]));
            scaled
                .properties
                .insert("transform", scale.then(shift).into());
            scaled.children.push(canvas);
            window.children.push(scaled);
        } else {
            window.children.push(canvas);
        }
        let synchronous = std::mem::replace(&mut self.canvas_tiles.synchronous, true);
        let theme = frozen.map_or_else(
            || self.palette(scene).with_window(xrack_runtime::Color(0)),
            |frozen| frozen.theme,
        );
        let capture = |renderer: &mut Self| {
            // Named 3D producers can record into the scene encoder before the
            // isolated Canvas frame starts and resets its recording state.
            if let Some(commands) = renderer.finish_scene_encoder() {
                crate::render_graph::Submission::one(
                    &renderer.queue,
                    crate::render_graph::Stage::Canvas,
                    Some(commands),
                );
            }
            let previous_origin = std::mem::replace(&mut renderer.canvas_text_origin, text_origin);
            let previous_gradient_origin =
                renderer.canvas.set_gradient_dither_origin(gradient_origin);
            let frame = PaintFrame {
                input: &Interaction::default(),
                scale,
                theme,
                transitions: None,
                indicator_phase: None,
                cleared_background: None,
                damage: None,
                prepared_layout: None,
            };
            if let Some(pin) = pin {
                *pin = Some(FrozenCanvasCapture::capture(renderer, &window, frame.theme));
            }
            let result = render(renderer, &window, [width, height], frame);
            renderer
                .canvas
                .set_gradient_dither_origin(previous_gradient_origin);
            renderer.canvas_text_origin = previous_origin;
            result
        };
        // Retained viewports use their last visible typography. Pending
        // tiled readbacks use the same preferences in every tile.
        let capture_settings = retained_fonts
            .map(CanvasFonts::text_settings)
            .or_else(|| frozen.map(|capture| capture.text_settings.clone()));
        let (text_scale, bold_text) = self.text.canvas_text_settings();
        if let Some((scale, bold)) = &capture_settings {
            self.set_font_scale(scale.clone());
            self.set_system_bold_text(*bold);
        }
        let snapshot = match fixed_textures {
            Some(textures) => self.with_frozen_canvas_textures(textures, capture),
            None => self.with_canvas_snapshot_sources(&window, &sources, source_scale, capture),
        };
        if capture_settings.is_some() {
            self.set_font_scale(text_scale);
            self.set_system_bold_text(bold_text);
        }
        if retained_fonts.is_some() {
            self.text.set_window(scene);
        }
        self.canvas_tiles.synchronous = synchronous;
        snapshot
    }

    /// Read Canvas pixels at scale 1 for subsequent use in `replace-image-data`.
    pub fn read_canvas_pixels(
        &mut self,
        scene: &Node,
        id: &str,
        origin: [i32; 2],
        size: [u32; 2],
    ) -> Result<TextureData2D, String> {
        if !TextureData2D::accepts_size(size) {
            return Err("invalid Canvas pixel readback size".into());
        }
        let canvas = self.canvas_host_snapshot_source(scene, id, size)?;
        let region = CanvasSnapshotRegion {
            origin: origin.map(i64::from),
            size,
            resolution: CanvasResolution::Scale(1.0),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Source,
            tile: None,
        };
        let mut frozen = None;
        let rgba = read_snapshot_tiles(region, snapshot_tile_side(&self.device), |part| {
            let capture = CanvasCaptureSources::readback(&[], part, &mut frozen);
            self.snapshot_canvas_region(scene, &canvas, part, capture)
                .map(|snapshot| snapshot.rgba)
        })?;
        Ok(TextureData2D::from_rgba8(
            size[0].into(),
            size[1].into(),
            rgba,
        ))
    }

    /// Measure text with the window's currently registered font resources.
    pub fn measure_canvas_text(
        &mut self,
        scene: &Node,
        text: &str,
        font: &Font,
    ) -> Result<f32, String> {
        self.text.set_window(scene);
        self.text
            .canvas_text_width(text, font, false, false)
            .map(|width| width.0 as f32)
    }

    /// Make mounted canvases available before dispatching the window's frame callbacks.
    #[doc(hidden)]
    pub fn prepare_canvas_frame(&mut self, scene: &Node) -> bool {
        if !scene.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame) {
            self.canvas_availability_scene = None;
            return false;
        }
        if self
            .canvas_availability_scene
            .as_ref()
            .is_some_and(|previous| previous.matches(scene))
        {
            return false;
        }
        self.canvas_availability_scene = Some(scene.snapshot_identity());
        let mut pending = Vec::new();
        collect_unavailable_canvases(scene, &mut pending);
        if pending.is_empty() {
            return false;
        }
        let _scope = self.canvas_callback_scope(Rc::new(scene.clone()));
        let mut notified = false;
        for node in pending {
            if let Some(registrations) = node.window_registrations()
                && let Some(canvas) = &registrations.canvas
            {
                notified |= canvas.notify_available(node);
            }
        }
        notified
    }

    /// Service queued Canvas operations after drawing this prepared scene.
    #[doc(hidden)]
    pub fn finish_canvas_frame(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let needs_redraw = self.needs_redraw;
        let available = self.prepare_canvas_frame(scene);
        let waiting = self.canvas_tiles.take_waiting();
        self.canvas_images.begin_frame();
        self.canvas_readbacks
            .retain(|_, pending| pending.owner.is_live());
        self.hidden_canvas_paints
            .retain(|_, pending| pending.owner.is_live());
        let poll_error = if self.canvas_readbacks.is_empty() && self.hidden_canvas_paints.is_empty()
        {
            None
        } else {
            self.device
                .poll(wgpu::PollType::Poll)
                .err()
                .map(|error| error.to_string())
        };
        let viewports = self.canvas_viewports.clone();
        let _scope = scene
            .contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame)
            .then(|| {
                xrack_runtime::CanvasPixelScope::for_viewport_pinning(
                    move |owner, model, drawing| viewports.pin(owner, model, drawing),
                )
            });
        let notified =
            self.finish_canvas_subtree(scene, scene, layout, &waiting, poll_error.as_deref(), true);
        self.canvas_tiles.clear_strategies();
        self.canvas_images.end_frame();
        self.canvas_tiles.restore_waiting(waiting);
        self.needs_redraw = needs_redraw;
        available || notified
    }

    fn finish_canvas_subtree(
        &mut self,
        scene: &Node,
        node: &Node,
        layout: &LayoutNode,
        waiting: &[SharedNodeIdentity],
        poll_error: Option<&str>,
        ancestor_shown: bool,
    ) -> bool {
        if !node.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame) {
            return false;
        }
        let (shown, children_shown) =
            self.canvas_frame_visibility(scene, node, layout, ancestor_shown);
        let mut notified = false;
        if let Some(registrations) = node.window_registrations()
            && let Some(canvas) = &registrations.canvas
        {
            if let Some(id) = canvas.pending_request() {
                if CanvasFrameRegistration::needs_drawing(node) {
                    match self.poll_canvas_transfer(
                        scene,
                        node,
                        id,
                        layout.layout_direction_override(),
                        poll_error,
                    ) {
                        Poll::Pending => notified = true,
                        Poll::Ready(transfer) => {
                            let result = transfer.unwrap_or_else(|error| {
                                let mut result = CanvasFrameResult::new(id);
                                result.error = error;
                                result
                            });
                            if canvas.take_request().is_some() {
                                notified |= canvas.deliver(result);
                            }
                        }
                    }
                } else if canvas.take_request().is_some() {
                    let mut result = CanvasFrameResult::new(id);
                    if let Err(error) = self.canvas_text_job(scene, node, &mut result) {
                        result.error = error;
                    }
                    notified |= canvas.deliver(result);
                }
            }
            if let Some(owner) = node.mounted_item() {
                for request in canvas.pending_images() {
                    match self.poll_canvas_image(owner.id(), request) {
                        Poll::Pending => notified = true,
                        Poll::Ready(loaded) => {
                            let mut result = CanvasFrameResult::new(request.id);
                            match loaded {
                                Ok(image) => result.image = image,
                                Err(error) => result.error = error,
                            }
                            notified |= canvas.finish_image(result);
                        }
                    }
                }
            }
            let idle = node.boolean("canvas-context-idle", false);
            let viewport =
                xrack_layout::canvas_viewport_bounds(node, layout.bounds).unwrap_or(layout.bounds);
            let size = if layout.visible {
                [viewport.width, viewport.height]
            } else {
                xrack_runtime::canvas_viewport_size(node)
            };
            let empty = size.iter().any(|side| !side.is_finite() || *side <= 0.0);
            if empty {
                canvas.invalidate_paint();
                if let Some(owner) = node.mounted_item() {
                    self.hidden_canvas_paints.remove(&owner.id());
                }
            }
            let presented = !empty
                && (self.canvas_texture_was_drawn(scene, node, layout)
                    || shown && {
                        let bounds = if layout.allows_overflow() {
                            viewport
                        } else {
                            viewport.intersect(layout.bounds)
                        };
                        layout.may_draw_in_clip(bounds)
                    });
            let logical_viewport = if layout.visible {
                canvas_layout_viewport_size(node, viewport)
            } else {
                xrack_runtime::canvas_logical_viewport_size(node)
            };
            let painted = if idle || empty || canvas_viewport_outside(node, logical_viewport) {
                false
            } else if presented {
                if !self.hidden_canvas_paints.is_empty()
                    && let Some(owner) = node.mounted_item()
                {
                    self.hidden_canvas_paints.remove(&owner.id());
                }
                !node
                    .children
                    .iter()
                    .any(|child| waiting.iter().any(|pending| pending.matches(child)))
                    && canvas.take_painted(
                        node,
                        self.canvas_texture_stamps(node),
                        Some(self.canvas_presentation(node, layout, logical_viewport)),
                    )
            } else {
                let item = if layout.visible {
                    [layout.bounds.width, layout.bounds.height]
                } else if xrack_runtime::canvas_viewport_override(node)
                    .iter()
                    .any(Option::is_some)
                {
                    canvas_item_size(node).unwrap_or(size)
                } else {
                    size
                };
                let geometry = CanvasOffscreenGeometry {
                    item,
                    viewport: size,
                };
                match self.poll_hidden_canvas_paint(scene, node, canvas, geometry, poll_error) {
                    Ok(Poll::Ready(painted)) => painted,
                    Ok(Poll::Pending) => {
                        notified = true;
                        false
                    }
                    Err(error) => {
                        tracing::debug!(%error, "Canvas offscreen paint failed");
                        false
                    }
                }
            };
            let strategy = self.canvas_tiles.take_strategy(node).or_else(|| {
                if !presented {
                    return painted.then_some(CanvasRenderStrategy::Immediate);
                }
                (!node.boolean("canvas-threaded", false)
                    && !node.boolean("canvas-cooperative", false))
                .then_some(CanvasRenderStrategy::Immediate)
            });
            if !idle
                && !empty
                && let Some(strategy) = strategy
            {
                notified |= canvas.notify_render_strategy(strategy);
            }
            if painted {
                notified |= canvas.deliver(CanvasFrameResult::new(0));
            }
        }
        for (_, child, item) in layout.children_in_paint_order(node) {
            notified |=
                self.finish_canvas_subtree(scene, child, item, waiting, poll_error, children_shown);
        }
        notified
    }

    pub(crate) fn prepare_canvas_viewport_scaling(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        if self.canvas_viewports.0.borrow().visible.is_empty() {
            return Ok(());
        }
        self.visit_canvas_viewports(scene, scene, layout, true, &mut |renderer, node, layout| {
            let viewport =
                xrack_layout::canvas_viewport_bounds(node, layout.bounds).unwrap_or(layout.bounds);
            if let Some(previous) = renderer
                .canvas_viewports
                .get(node, canvas_layout_viewport_size(node, viewport))
                && (previous.size() != [viewport.width, viewport.height]
                    || previous.scale != frame.scale
                    || previous.typography_changed(renderer))
                && previous.raster_on(&renderer.device).is_none()
            {
                renderer.rasterize_canvas_viewport(&previous, frame)?;
            }
            Ok(())
        })
    }

    pub(crate) fn record_canvas_viewports(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        {
            let mut history = self.canvas_viewports.0.borrow_mut();
            history.visible.retain(|_, entry| entry.owner.is_live());
            history
                .queued
                .retain(|_, entry| entry.drawing.strong_count() != 0);
        }
        self.visit_canvas_viewports(scene, scene, layout, true, &mut |renderer, node, layout| {
            let Some(owner) = node.mounted_item().filter(|owner| owner.is_live()) else {
                return Ok(());
            };
            let viewport =
                xrack_layout::canvas_viewport_bounds(node, layout.bounds).unwrap_or(layout.bounds);
            let logical_viewport = canvas_layout_viewport_size(node, viewport);
            let visible_viewport = if layout.allows_overflow() {
                viewport
            } else {
                viewport.intersect(layout.bounds)
            };
            if node.boolean("canvas-context-idle", false)
                || canvas_viewport_outside(node, logical_viewport)
                || (!layout.may_draw_in_clip(visible_viewport)
                    && !renderer.canvas_texture_was_drawn(scene, node, layout))
            {
                return Ok(());
            }
            let commands = if let Some(start) = xrack_runtime::canvas_drawing_start(node) {
                &node.children[start..]
            } else if let Some(content) = node
                .children
                .iter()
                .find(|child| child.boolean("__canvas-content", false))
            {
                std::slice::from_ref(content)
            } else {
                return Ok(());
            };
            let waiting = renderer.canvas_tiles.waiting_for_viewports();
            if !waiting.is_empty()
                && commands
                    .iter()
                    .any(|command| waiting.iter().any(|pending| pending.matches(command)))
            {
                return Ok(());
            }
            let (content, layered) = match commands {
                [layer] if layer.boolean("__canvas-content", false) => (layer.clone(), true),
                _ => {
                    // Ordinary Canvas commands are direct children. Only the saved drawing
                    // needs a layer so it can later replace a virtual viewport's content.
                    let mut layer = canvas_drawing_box([viewport.width, viewport.height], false);
                    layer.properties.insert("__canvas-content", true.into());
                    layer.children.extend_from_slice(commands);
                    (layer, false)
                }
            };
            let textures = renderer.canvas_texture_stamps(&content);
            let fonts = canvas_contains_text(&content).then(|| renderer.text.canvas_fonts());
            let separate_item_bounds =
                [viewport.width, viewport.height] != [layout.bounds.width, layout.bounds.height];
            // Keep the drawn commands and their item's clip inside the saved viewport.
            let mut drawing = canvas_drawing_box(
                [layout.bounds.width, layout.bounds.height],
                !separate_item_bounds || !layout.allows_overflow(),
            );
            for key in [
                "canvas-content-w",
                "canvas-content-h",
                "canvas-offset-x",
                "canvas-offset-y",
                "background",
                "border-radius",
                "border-top-left-radius",
                "border-top-right-radius",
                "border-bottom-right-radius",
                "border-bottom-left-radius",
                "canvas-resource-directory",
            ] {
                if let Some(value) = node.properties.get(key) {
                    drawing.properties.insert(key, value.clone());
                }
            }
            if node.boolean("clip", false)
                && let Some(width) = node.length("border-width").filter(|width| *width > 0.0)
            {
                drawing
                    .properties
                    .insert("border-width", Length(f64::from(width)).into());
                drawing
                    .properties
                    .insert("border-color", xrack_runtime::Color(0).into());
            }
            drawing.children.push(content);
            if separate_item_bounds {
                let mut frame = canvas_drawing_box([viewport.width, viewport.height], true);
                frame.children.push(drawing);
                drawing = frame;
            }
            for (name, extent) in ["canvas-viewport-w", "canvas-viewport-h"]
                .into_iter()
                .zip(logical_viewport)
            {
                drawing.properties.insert(name, Length(extent).into());
            }
            drawing.properties.insert(
                "layout-direction",
                layout
                    .layout_direction_override()
                    .unwrap_or_default()
                    .into(),
            );
            let id = owner.id().raw();
            if let Some(previous) = renderer.canvas_viewports.by_id(id)
                && previous.scale == frame.scale
                && previous.drawing == drawing
                && previous.textures == textures
                && previous.fonts() == fonts.as_ref()
            {
                return Ok(());
            }
            let viewport = CanvasViewport {
                owner: owner.clone(),
                queued_model: None,
                separate_item_bounds,
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                portable_sources: (!textures.is_empty())
                    .then(|| renderer.canvas_viewport_sources(&drawing).map(Rc::from))
                    .flatten(),
                drawing,
                scale: frame.scale,
                typography: fonts.map(|fonts| {
                    Rc::new(CanvasViewportText {
                        fonts,
                        replay: RefCell::default(),
                    })
                }),
                textures,
                image: Rc::default(),
            };
            // A texture producer can replace its pixels before the next
            // frame. Store this viewport while its inputs still match it.
            let rasterized = if viewport.textures.is_empty() {
                Ok(())
            } else {
                // Flat drawings can pin their sampled inputs and rasterize later if replay
                // needs it. Their regular frame already painted directly into the window.
                let result = if layered {
                    renderer.rasterize_canvas_viewport(&viewport, frame)
                } else {
                    Ok(())
                };
                if viewport.raster_on(&renderer.device).is_none() {
                    *viewport.image.borrow_mut() = Some(CanvasViewportImage::Sources {
                        device: renderer.device.clone(),
                        textures: Rc::new(renderer.freeze_canvas_item_textures(&viewport.drawing)),
                    });
                }
                result
            };
            renderer
                .canvas_viewports
                .0
                .borrow_mut()
                .visible
                .insert(id, viewport);
            rasterized
        })
    }

    fn visit_canvas_viewports(
        &mut self,
        scene: &Node,
        node: &Node,
        layout: &LayoutNode,
        ancestor_shown: bool,
        visit: &mut impl FnMut(&mut Self, &Node, &LayoutNode) -> Result<(), String>,
    ) -> Result<(), String> {
        if !layout.visible || !node.contains_scene_feature(xrack_runtime::SceneFeature::CanvasFrame)
        {
            return Ok(());
        }
        let (shown, children_shown) =
            self.canvas_frame_visibility(scene, node, layout, ancestor_shown);
        if node
            .window_registrations()
            .is_some_and(|registrations| registrations.canvas.is_some())
            && (shown || self.canvas_texture_was_drawn(scene, node, layout))
        {
            visit(self, node, layout)?;
        }
        for (_, child, child_layout) in layout.children_in_paint_order(node) {
            self.visit_canvas_viewports(scene, child, child_layout, children_shown, visit)?;
        }
        Ok(())
    }

    fn canvas_frame_visibility(
        &self,
        scene: &Node,
        node: &Node,
        layout: &LayoutNode,
        ancestor_shown: bool,
    ) -> (bool, bool) {
        let texture_only = node.scene_texture_only();
        let captured = texture_only && self.canvas_texture_was_drawn(scene, node, layout);
        let shown = layout.visible
            && node.opacity() != 0.0
            && (captured || (!texture_only && ancestor_shown));
        // A Canvas output captures its drawing commands. Authored children
        // only appear in the ordinary window traversal.
        let children_shown =
            shown && !(captured && xrack_runtime::canvas_drawing_start(node).is_some());
        (shown, children_shown)
    }

    fn canvas_texture_was_drawn(&self, scene: &Node, node: &Node, layout: &LayoutNode) -> bool {
        layout.visible
            && node.opacity() != 0.0
            && (layout.allows_overflow() || layout.bounds.width > 0.0 && layout.bounds.height > 0.0)
            && self.scene_item_textures.has_item_capture(node)
            && self
                .canvas_texture_scene
                .as_ref()
                .is_some_and(|(current, _)| current.matches(scene))
    }

    fn rasterize_canvas_viewport(
        &mut self,
        viewport: &CanvasViewport,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        if let Some(fonts) = viewport.fonts()
            && fonts != &self.text.canvas_fonts()
        {
            let budget = self.available_retained_capture_budget();
            if budget == 0 {
                return Ok(());
            }
            // A retained drawing may need its previous font bundle. Use
            // an offscreen renderer so the live canvas keeps its own atlas.
            let mut renderer = Renderer::with_device(crate::RenderDevice {
                instance: self.instance.clone(),
                adapter: self.adapter.clone(),
                device: self.device.clone(),
                queue: self.queue.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                programs: self.programs.clone(),
                system_fonts: self.system_fonts.clone(),
            })?;
            renderer.set_layer_budget(budget);
            let (scale, bold) = fonts.text_settings();
            renderer.set_font_scale(scale);
            renderer.set_system_bold_text(bold);
            return renderer.capture_canvas_viewport(viewport, frame);
        }
        self.capture_canvas_viewport(viewport, frame)
    }

    fn capture_canvas_viewport(
        &mut self,
        viewport: &CanvasViewport,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        let [width, height] = viewport.size();
        let bounds = Rect::new(0.0, 0.0, width, height);
        let input = Interaction::default();
        let mut drawing = viewport.drawing.clone();
        viewport
            .fonts()
            .cloned()
            .unwrap_or_else(|| self.text.canvas_fonts())
            .apply_to_window(&mut drawing);
        let layout =
            self.layout_with_input(&drawing, xrack_layout::Size::new(width, height), &input);
        let synchronous = std::mem::replace(&mut self.canvas_tiles.synchronous, true);
        let paint = |renderer: &mut Self| {
            renderer.capture_scene_item(bounds, viewport.scale, None, |renderer| {
                renderer.paint(
                    &drawing,
                    &layout,
                    &mut Vec::new(),
                    PaintFrame {
                        input: &input,
                        scale: viewport.scale,
                        damage: None,
                        prepared_layout: None,
                        transitions: None,
                        ..frame
                    },
                    false,
                )
            })
        };
        let raster = match viewport.sources_on(&self.device) {
            Some(textures) => self.with_frozen_canvas_textures(&textures, paint),
            None => paint(self),
        };
        self.canvas_tiles.synchronous = synchronous;
        if let Some(texture) = raster? {
            *viewport.image.borrow_mut() = Some(CanvasViewportImage::Raster {
                device: self.device.clone(),
                texture,
            });
        }
        Ok(())
    }

    pub(crate) fn paint_previous_canvas_viewport(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Option<Result<(), String>> {
        if !node.properties.contains_key("canvas-content-w") {
            return None;
        }
        let bounds = layout.bounds;
        let viewport = xrack_layout::canvas_viewport_bounds(node, bounds).unwrap_or(bounds);
        let previous = self
            .canvas_viewports
            .get(node, canvas_layout_viewport_size(node, viewport))?;
        let viewport_overflows = viewport.width > bounds.width || viewport.height > bounds.height;
        let mut replay = node.clone();
        let slot = replay
            .children
            .iter()
            .position(|child| child.boolean("__canvas-content", false))?;
        let layer = &mut replay.children[slot];
        let has_saved_clip = if previous.raster_on(&self.device).is_some() {
            let rendering = if node.boolean("canvas-smooth", true) {
                ImageRendering::Smooth
            } else {
                ImageRendering::Pixelated
            };
            *layer = previous.image_node(viewport.width, viewport.height, rendering);
            replay.properties.remove("background");
            true
        } else {
            let [old_width, old_height] = previous.size();
            let resized = [old_width, old_height] != [viewport.width, viewport.height];
            let saved_clip = xrack_layout::RoundedClip::content_box(
                &previous.drawing,
                Rect::new(viewport.x, viewport.y, old_width, old_height),
            );
            let current_clip = if node.boolean("clip", false) {
                xrack_layout::RoundedClip::content_box(node, bounds)
            } else {
                xrack_layout::RoundedClip {
                    bounds: viewport,
                    radii: [0.0; 4],
                }
            };
            let use_saved_frame = resized
                || previous.separate_item_bounds
                || [bounds.width, bounds.height] != [viewport.width, viewport.height]
                || saved_clip != current_clip;
            if use_saved_frame {
                // Keep the drawing and its background inside the original clip.
                let mut saved = previous.drawing.clone();
                saved.properties.remove("canvas-content-w");
                saved.properties.remove("canvas-content-h");
                saved.properties.insert("__canvas-content", true.into());
                if resized {
                    saved.properties.insert(
                        "transform",
                        xrack_runtime::Transform2D::scale(
                            f64::from(viewport.width) / f64::from(old_width),
                            f64::from(viewport.height) / f64::from(old_height),
                        )
                        .into(),
                    );
                }
                *layer = saved;
            } else {
                *layer = previous.drawing.children.first()?.clone();
            }
            if previous.sources_on(&self.device).is_some() || previous.typography_changed(self) {
                layer
                    .properties
                    .insert("__canvas-history-replay", previous.replay_key().into());
            }
            if let Some(direction) = previous.drawing.layout_direction() {
                layer
                    .properties
                    .insert("layout-direction", direction.into());
            }
            if use_saved_frame {
                replay.properties.remove("background");
            } else if let Some(background) = previous.drawing.properties.get("background") {
                replay.properties.insert("background", background.clone());
            }
            use_saved_frame
        };
        if has_saved_clip {
            replay
                .properties
                .insert("__canvas-replay-child", (slot as i64).into());
        }
        replay.properties.remove("canvas-content-w");
        replay.properties.remove("canvas-content-h");
        replay.properties.insert("x", Length(0.0).into());
        replay.properties.insert("y", Length(0.0).into());
        let extent = if layout.allows_overflow() || (has_saved_clip && viewport_overflows) {
            Rect::new(
                bounds.x,
                bounds.y,
                bounds.width.max(viewport.width),
                bounds.height.max(viewport.height),
            )
        } else {
            bounds
        };
        let size = xrack_layout::Size::new(extent.width, extent.height);
        let projected = if extent == bounds {
            self.layout_with_input(&replay, size, frame.input)
        } else {
            // Use the viewport's full presentation area while preserving the
            // item's size for its child layout and rounded border.
            replay
                .properties
                .retain(|name, _| !name.starts_with("anchor-") && *name != "transform");
            for (name, size) in [("width", bounds.width), ("height", bounds.height)] {
                replay
                    .properties
                    .insert(name, Length(f64::from(size)).into());
            }
            let mut surface = Node::new(ItemKind::Window, None);
            surface.children.push(replay.clone());
            self.layout_with_input(&surface, size, frame.input)
                .children
                .pop()?
        };
        Some(self.paint_group(layout.clip_rect(extent), 1.0, |renderer| {
            renderer.canvas.translate(bounds.x, bounds.y);
            renderer.paint_in_space(
                &replay,
                &projected,
                path,
                PaintFrame {
                    damage: None,
                    prepared_layout: None,
                    ..frame
                },
                in_layout,
            )
        }))
    }

    pub(crate) fn paint_canvas_replay_children(
        &mut self,
        item: ItemRef<'_, '_>,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        child_limit: usize,
        clip: xrack_layout::RoundedClip,
        slot: usize,
    ) -> Result<(), String> {
        let ItemRef { node, layout } = item;
        let Some(position) = layout
            .paint_entries(node)
            .take(child_limit)
            .position(|(path, _, _)| path.direct_index() == Some(slot))
        else {
            return self.with_child_clip(clip, |renderer| {
                renderer.paint_children(node, layout, path, frame, 0..child_limit)
            });
        };
        if position > 0 {
            self.with_child_clip(clip, |renderer| {
                renderer.paint_children(node, layout, path, frame, 0..position)
            })?;
        }
        self.paint_children(node, layout, path, frame, position..position + 1)?;
        self.with_child_clip(clip, |renderer| {
            renderer.paint_children(node, layout, path, frame, position + 1..child_limit)
        })
    }

    pub(crate) fn with_canvas_viewport_replay<T>(
        &mut self,
        key: &str,
        draw: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let Some(viewport) = self.canvas_viewports.replay(key) else {
            return draw(self);
        };
        let sources = viewport.sources_on(&self.device);
        let paint = |renderer: &mut Self| match &sources {
            Some(textures) => renderer.with_frozen_canvas_textures(textures, draw),
            None => draw(renderer),
        };
        let Some(typography) = &viewport.typography else {
            return paint(self);
        };
        if typography.fonts == self.text.canvas_fonts() {
            return paint(self);
        }
        let mut replay = typography
            .replay
            .try_borrow_mut()
            .map_err(|_| "Canvas replay typography is already in use")?;
        let replay = replay.get_or_insert_with(|| typography.fonts.replay_text(&self.text));
        self.text.swap_canvas_replay(replay);
        let previous_context = self.canvas.use_text_context(self.text.context());
        let result = paint(self);
        if let Some(context) = previous_context {
            self.canvas.restore_text_context(context);
        }
        self.text.swap_canvas_replay(replay);
        result
    }

    fn canvas_presentation(
        &self,
        node: &Node,
        layout: &LayoutNode,
        viewport_size: [f64; 2],
    ) -> xrack_runtime::CanvasPresentation {
        xrack_runtime::CanvasPresentation {
            scale: self.canvas_frame_scale,
            item_size: [layout.bounds.width, layout.bounds.height],
            viewport_size,
            text: canvas_drawing_has_text(node).then(|| {
                (
                    self.text.canvas_typography(),
                    layout.layout_direction_override().unwrap_or_default(),
                )
            }),
        }
    }

    fn canvas_texture_stamps(&self, node: &Node) -> Vec<Option<(u64, u64)>> {
        let mut names = BTreeSet::new();
        if let Some(start) = xrack_runtime::canvas_drawing_start(node) {
            for child in &node.children[start..] {
                super::canvas_tiles::canvas_texture_names(child, &mut names);
            }
        } else {
            super::canvas_tiles::canvas_texture_names(node, &mut names);
        }
        names
            .into_iter()
            .map(|name| self.scene3d.item_color_stamp(name))
            .collect()
    }

    fn poll_hidden_canvas_paint(
        &mut self,
        scene: &Node,
        node: &Node,
        canvas: &CanvasFrameRegistration,
        geometry: CanvasOffscreenGeometry,
        poll_error: Option<&str>,
    ) -> Result<Poll<bool>, String> {
        let Some(owner) = node.mounted_item().filter(|owner| owner.is_live()) else {
            return Ok(Poll::Ready(false));
        };
        let id = owner.id();
        if !canvas.pending_paint() || poll_error.is_some() {
            self.hidden_canvas_paints.remove(&id);
            return Ok(Poll::Ready(false));
        }
        if self
            .hidden_canvas_paints
            .get(&id)
            .is_some_and(|pending| !pending.finished.load(Ordering::Acquire))
        {
            return Ok(Poll::Pending);
        }
        let scale = self.canvas_frame_scale;
        let typography = canvas_drawing_has_text(node).then(|| {
            self.text.set_window(scene);
            (
                self.text.canvas_fonts(),
                canvas_capture_direction(scene, node),
            )
        });
        if let Some(pending) = self.hidden_canvas_paints.remove(&id)
            && pending.drawing.matches(node)
            && pending.geometry == geometry
            && pending.scale == scale
            && pending.typography == typography
            && pending.textures == self.canvas_texture_stamps(node)
        {
            return Ok(Poll::Ready(canvas.take_painted(
                node,
                pending.textures,
                None,
            )));
        }
        if self
            .hidden_canvas_paints
            .values()
            .filter(|pending| !pending.finished.load(Ordering::Acquire))
            .take(4)
            .count()
            == 4
        {
            return Ok(Poll::Pending);
        }
        let size = geometry.viewport.map(|side| side.ceil() as u32);
        if size.contains(&0) {
            return Ok(Poll::Ready(false));
        }
        let region = CanvasSnapshotRegion {
            origin: [0, 0],
            size,
            resolution: CanvasResolution::Scale(scale),
            content_coordinates: false,
            dither_origin: CanvasDitherOrigin::Target,
            tile: None,
        };
        let mut drawing = node.clone();
        if node.opacity() == 0.0 {
            drawing.properties.remove("opacity");
        }
        for (name, side) in [
            ("canvas-item-w", geometry.item[0]),
            ("canvas-item-h", geometry.item[1]),
            ("canvas-viewport-w", geometry.viewport[0]),
            ("canvas-viewport-h", geometry.viewport[1]),
        ] {
            drawing
                .properties
                .insert(name, Length(f64::from(side)).into());
        }
        let rendered = self.with_canvas_snapshot_frame(
            scene,
            &drawing,
            region,
            CanvasCaptureSources::Live {
                overrides: &[],
                isolate: false,
            },
            |renderer, drawing, size, frame| {
                let bounds = Rect::new(
                    0.0,
                    0.0,
                    size[0] as f32 / frame.scale,
                    size[1] as f32 / frame.scale,
                );
                let layout = renderer.layout_with_input(
                    drawing,
                    xrack_layout::Size::new(bounds.width, bounds.height),
                    frame.input,
                );
                let (target, _) = renderer
                    .scene3d
                    .transient_textures
                    .acquire(&renderer.device, size);
                let result =
                    renderer.paint_capture_target(&target, bounds, frame.scale, |renderer| {
                        renderer.paint_subtree(drawing, &layout, &mut Vec::new(), frame, false)
                    });
                renderer
                    .scene3d
                    .transient_textures
                    .finish_frame(&renderer.queue);
                result
            },
        )?;
        if rendered.is_none() {
            return Err("Canvas offscreen render target is unavailable".into());
        }
        let finished = Arc::new(AtomicBool::new(false));
        let signal = finished.clone();
        self.queue
            .on_submitted_work_done(move || signal.store(true, Ordering::Release));
        self.hidden_canvas_paints.insert(
            id,
            HiddenCanvasPaint {
                owner: owner.clone(),
                drawing: node.snapshot_identity(),
                geometry,
                scale,
                typography,
                textures: self.canvas_texture_stamps(node),
                finished,
            },
        );
        Ok(Poll::Pending)
    }

    fn poll_canvas_transfer(
        &mut self,
        scene: &Node,
        node: &Node,
        id: i64,
        direction: Option<LayoutDirection>,
        poll_error: Option<&str>,
    ) -> Poll<Result<CanvasFrameResult, String>> {
        let Some(owner) = node.mounted_item().filter(|owner| owner.is_live()) else {
            return Poll::Ready(Err("Canvas is no longer mounted".into()));
        };
        if let Some(mut pending) = self.canvas_readbacks.remove(&owner.id())
            && pending.id == id
        {
            let result = pending.transfer.poll(self, id, poll_error);
            if result.is_pending() {
                self.canvas_readbacks.insert(owner.id(), pending);
            }
            return result;
        }
        if self.canvas_readbacks.len() >= 4 {
            return Poll::Pending;
        }
        if let Some(error) = poll_error {
            return Poll::Ready(Err(error.into()));
        }
        let kind = node.int("canvas-request-kind").unwrap_or_default();
        let mut drawing = request_drawing(node)?;
        let direction = direction.unwrap_or_else(|| canvas_capture_direction(scene, node));
        drawing
            .properties
            .insert("layout-direction", direction.into());
        if kind == 9 && drawing.children.is_empty() {
            return Poll::Ready(Ok(CanvasFrameResult::new(id)));
        }
        let export = CanvasExport::from_request(node, kind)?;
        let (origin, size) = Self::canvas_region(node)?;
        let resolution = self.canvas_resolution(node, kind)?;
        let region = CanvasSnapshotRegion {
            origin,
            size,
            resolution,
            content_coordinates: true,
            dither_origin: if export.is_some() {
                CanvasDitherOrigin::Output
            } else {
                CanvasDitherOrigin::Source
            },
            tile: None,
        };
        let size = if export.is_some() {
            region.export_size()?
        } else {
            if !TextureData2D::accepts_size(size) {
                return Poll::Ready(Err("invalid Canvas pixel readback size".into()));
            }
            size
        };
        let side = snapshot_tile_side(&self.device);
        let sources = snapshot_sources(node);
        let transfer = if size.into_iter().any(|edge| edge > side) {
            let rgba = allocate_readback(size)?;
            let mut tiles = Box::new(pixel_tiles(size, side));
            let Some(tile) = tiles.next() else {
                return Poll::Ready(Err("Canvas readback has no tiles".into()));
            };
            let (frozen, first) = self.with_canvas_snapshot_frame(
                scene,
                &drawing,
                region.for_tile(tile),
                CanvasCaptureSources::Live {
                    overrides: &sources,
                    isolate: false,
                },
                |renderer, window, size, frame| {
                    let frozen = FrozenCanvasCapture::capture(renderer, window, frame.theme);
                    let (readback, _) =
                        renderer.begin_snapshot_frame(window, size[0], size[1], None, frame)?;
                    Ok((frozen, readback))
                },
            )?;
            let mut window = Node::new(ItemKind::Window, None);
            inherit_canvas_fonts(scene, &mut window);
            CanvasTransfer::Tiled {
                readback: Box::new(TiledCanvasReadback {
                    scene: window,
                    drawing,
                    region,
                    frozen,
                    tiles,
                    pending: Some((tile, first)),
                    rgba,
                }),
                export,
            }
        } else {
            CanvasTransfer::Mapping {
                pixels: self
                    .begin_canvas_snapshot(
                        scene,
                        &drawing,
                        region,
                        CanvasCaptureSources::Live {
                            overrides: &sources,
                            isolate: false,
                        },
                    )?
                    .0,
                export,
            }
        };
        self.canvas_readbacks.insert(
            owner.id(),
            CanvasReadback {
                id,
                owner: owner.clone(),
                transfer,
            },
        );
        Poll::Pending
    }

    fn canvas_region(node: &Node) -> Result<([i64; 2], [u32; 2]), String> {
        let extent = |key| {
            u32::try_from(node.int(key).unwrap_or_default())
                .ok()
                .filter(|side| *side > 0)
                .ok_or("invalid Canvas pixel extent")
        };
        Ok((
            ["canvas-request-x", "canvas-request-y"].map(|key| node.int(key).unwrap_or_default()),
            [extent("canvas-request-w")?, extent("canvas-request-h")?],
        ))
    }

    fn poll_canvas_image(
        &mut self,
        owner: xrack_runtime::MountedItemId,
        request: &xrack_runtime::CanvasImageRequest,
    ) -> Poll<Result<xrack_runtime::Image, String>> {
        let [Ok(width), Ok(height)] = request.size.map(u32::try_from) else {
            return Poll::Ready(Err("invalid Canvas image dimensions".into()));
        };
        self.canvas_images
            .poll(owner, request.id, &request.source, [width, height])
    }

    fn canvas_text_job(
        &mut self,
        scene: &Node,
        node: &Node,
        result: &mut CanvasFrameResult,
    ) -> Result<(), String> {
        let font = node
            .font("canvas-request-font")
            .ok_or("missing Canvas font")?;
        let text = node.text("canvas-request-text").unwrap_or_default();
        let small_caps = node.boolean("canvas-request-small-caps", false);
        let oblique = node.boolean("canvas-request-oblique", false);
        self.text.set_window(scene);
        match node.int("canvas-request-kind") {
            Some(3) => {
                result.width = self
                    .text
                    .canvas_text_width(text, font, small_caps, oblique)?;
            }
            Some(8) => {
                result.data_url = self
                    .text
                    .canvas_text_path(text, font, small_caps, oblique)?;
            }
            _ => return Err("unknown Canvas request".into()),
        }
        Ok(())
    }

    fn canvas_resolution(&self, node: &Node, kind: i64) -> Result<CanvasResolution, String> {
        let resolution = if node.boolean("canvas-request-exact-size", false) {
            let extent = |key| {
                node.int(key)
                    .and_then(|value| u32::try_from(value).ok())
                    .filter(|value| *value > 0)
                    .ok_or("invalid Canvas output size")
            };
            CanvasResolution::Exact([
                extent("canvas-request-output-w")?,
                extent("canvas-request-output-h")?,
            ])
        } else if node.boolean("canvas-request-window-scale", false) {
            CanvasResolution::Scale(self.canvas_frame_scale)
        } else if matches!(kind, 6 | 7) {
            CanvasResolution::ExplicitScale(
                node.number("canvas-request-scale")
                    .filter(|&scale| {
                        let raster_scale = scale as f32;
                        raster_scale.is_finite() && raster_scale > 0.0
                    })
                    .ok_or("invalid Canvas export scale")?,
            )
        } else {
            CanvasResolution::Scale(1.0)
        };
        Ok(resolution)
    }

    pub(super) fn paint_canvas_surface_viewport(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        viewport: CanvasViewportClip,
    ) -> Result<(), String> {
        // The cache stores coverage within the visible part of each pixel.
        // The window applies the viewport when it composites this texture.
        self.paint_canvas_composite_group_with_viewport(Some(viewport), |renderer| {
            renderer.paint_canvas_element(node, layout, path, frame, in_layout)
        })
    }

    pub(crate) fn paint_canvas_effects(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let previous = self.canvas.set_device_pixel_coverage(true);
        let result = self.paint_canvas_command(node, layout, path, frame, in_layout);
        self.canvas.set_device_pixel_coverage(previous);
        result
    }

    fn paint_canvas_command(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let pixel_replacement = node.properties.contains_key("__canvas-pixels");
        let blend = if pixel_replacement {
            10
        } else {
            node.int("__canvas-blend").unwrap_or_default()
        };
        let shadow = node.color("__canvas-shadow-color");
        let shadow_reach =
            shadow.and_then(|_| CanvasShadowReach::for_node(node, self.canvas.transform()));
        let shadow = shadow_reach.and(shadow);
        let sharp_shadow = shadow_reach.is_some_and(|reach| reach.blur == 0.0);
        let sharp_source_over = blend <= 1 && sharp_shadow;
        let viewport_blend =
            blend <= 11 && self.canvas_source_touches_fractional_edge(node, layout);
        if ((2..23).contains(&blend)
            || blend <= 1
                && (viewport_blend || node.properties.contains_key("__canvas-paint-alpha")))
            && let Some([fill, stroke]) = split_canvas_paints(node)
        {
            self.paint_canvas_effects(&fill, layout, path, frame, in_layout)?;
            return self.paint_canvas_effects(&stroke, layout, path, frame, in_layout);
        }
        if let Some(key) = node.text("__canvas-history-image") {
            if let Some(texture) = self
                .canvas_viewports
                .replay(key)
                .and_then(|viewport| viewport.raster_on(&self.device))
            {
                let bounds = layout.bounds;
                let mut presentation =
                    ImagePresentation::for_node(node, [texture.width(), texture.height()], false);
                presentation.antialiasing = false;
                return self.paint_group(layout.clip_rect(bounds), 1.0, |renderer| {
                    crate::image::draw_live_texture(
                        &mut renderer.canvas,
                        texture,
                        bounds,
                        presentation,
                        crate::image::Colorize::Original,
                    )
                });
            }
            return Ok(());
        }
        if node.boolean("__canvas-content", false)
            && let Some(viewport) = self.canvas_surface_viewport.take()
        {
            return self
                .paint_canvas_surface_viewport(node, layout, path, frame, in_layout, viewport);
        }
        if let Some((width, height)) = node
            .length("__canvas-tile-width")
            .zip(node.length("__canvas-tile-height"))
            && self.paint_canvas_tiles(node, layout, path, frame, [width, height])?
        {
            return Ok(());
        }
        if (node.boolean("__canvas-threaded", false) || node.boolean("__canvas-cooperative", false))
            && self.paint_canvas_surface(node, layout, path, frame, in_layout)?
        {
            return Ok(());
        }
        self.record_canvas_strategy(node, CanvasRenderStrategy::Immediate);
        let bounds = layout.bounds;
        // A draw wholly outside the viewport must not alter the visible
        // fraction of a pixel when the layer is clipped at composition.
        if self.canvas_layer_capture
            && shadow.is_none()
            && composite::blend_cuts_destination(blend)
            && composite::ink_bounds(node, layout).is_some_and(|ink| {
                let visible = ink.intersect(layout.clip);
                visible.width <= 0.0 || visible.height <= 0.0
            })
        {
            return Ok(());
        }
        let image_rect = canvas_image_rect(node, bounds);
        let text = node.boolean("__canvas-text", false);
        let mut content = if self.canvas_layer_capture
            || text
            || image_rect.is_some()
            || node.boolean("__canvas-path", false)
        {
            // The GPU carries the Canvas and authored path clips. The
            // viewport clip of an isolated Canvas applies at composition.
            self.canvas_target_bounds()
        } else if uses_ancestor_clip(node) {
            layout.clip
        } else {
            layout.clip.intersect(bounds)
        };
        let command_clip = node.length("__canvas-clip-w").map(|width| {
            Rect::new(
                bounds.x + node.length("__canvas-clip-x").unwrap_or_default(),
                bounds.y + node.length("__canvas-clip-y").unwrap_or_default(),
                width,
                node.length("__canvas-clip-h").unwrap_or_default(),
            )
        });
        let opacity = node
            .float("__canvas-paint-alpha")
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if self.canvas_composite_target.as_ref().is_some_and(|target| {
            viewport_blend
                || !pixel_replacement
                    && (composite::needs_target(node)
                        || target.has_fractional_viewport()
                            && composite::blend_cuts_destination(blend))
        }) {
            return self.paint_group(content, 1.0, |renderer| {
                renderer.paint_canvas_local_composite(
                    node,
                    layout,
                    path,
                    frame,
                    in_layout,
                    opacity,
                    blend,
                    command_clip,
                )
            });
        }
        // The command's clip belongs to the displaced caster. For a tinted
        // SourceOver shadow, capture it with the ink instead of applying it
        // to the layer quad at composition time.
        let shadow = if sharp_source_over {
            if let Some(tint) = shadow {
                self.paint_group(content, 1.0, |renderer| {
                    renderer.paint_canvas_blended_shadow(
                        node,
                        layout,
                        path,
                        frame,
                        in_layout,
                        tint,
                        opacity,
                        None,
                        Some(composite::CommandClip {
                            node,
                            bounds,
                            rectangle: command_clip,
                        }),
                    )
                })?;
            }
            None
        } else {
            shadow
        };
        if let Some(clip) = command_clip {
            content = content.intersect(clip);
        }
        self.paint_group(content, 1.0, |renderer| {
            if let Some(result) =
                renderer.paint_canvas_primitive(node, layout, frame, in_layout, content)
            {
                return result;
            }
            if !renderer.clip_canvas_paths(node, bounds)? {
                return Ok(());
            }

            if (!renderer.canvas_layer_capture
                && node.boolean("__canvas-content", false)
                && renderer.canvas_viewport_clip().is_some())
                || (node.boolean("__canvas-layer", false)
                    && node.children.iter().any(composite::needs_target))
            {
                return renderer.paint_canvas_composite_group(|renderer| {
                    renderer.paint_canvas_element(node, layout, path, frame, in_layout)
                });
            }
            let local_blend = node.boolean("__canvas-local-blend", false);
            let advanced_blend = blend_mode(blend);
            if local_blend
                && shadow.is_none()
                && let Some((bounds, fill)) = solid_canvas_rectangle(node, layout)
            {
                let mut tint = color(fill);
                tint.a *= opacity;
                let anti_alias = !node.boolean("__canvas-no-antialias", false);
                if renderer.paint_local_canvas_rectangle(blend, bounds, tint, anti_alias) {
                    return Ok(());
                }
            }
            if shadow.is_none()
                && matches!(blend, 2 | 3 | 6 | 8)
                && let Some(alpha) = canvas_solid_alpha(node)
            {
                let alpha = alpha * opacity;
                if blend == 6 {
                    // DestinationIn keeps D * (1 - coverage + source_alpha * coverage).
                    if alpha < 1.0 {
                        renderer.canvas.set_global_alpha(1.0 - alpha);
                        renderer
                            .canvas
                            .global_composite_operation(CompositeOperation::DestinationOut);
                        renderer.paint_canvas_element(
                            &canvas_coverage(node),
                            layout,
                            path,
                            frame,
                            in_layout,
                        )?;
                    }
                    return Ok(());
                }
                if alpha == 1.0 {
                    // For an opaque paint the fragment alpha is precisely geometry coverage.
                    let (source, destination) = opaque_canvas_blend(blend);
                    renderer.canvas.set_global_alpha(1.0);
                    renderer
                        .canvas
                        .global_composite_blend_func(source, destination);
                    return renderer.paint_canvas_element(node, layout, path, frame, in_layout);
                }
            }
            if blend == 10 {
                let sharp_shadow_alpha = if sharp_shadow {
                    canvas_solid_alpha(node)
                } else {
                    None
                };
                if shadow.is_none() || sharp_shadow_alpha.is_some() {
                    if let Some(((shadow, reach), alpha)) =
                        shadow.zip(shadow_reach).zip(sharp_shadow_alpha)
                    {
                        if alpha > 0.0 && opacity > 0.0 {
                            let shadow_node = canvas_geometry_paint(node, shadow);
                            renderer.canvas.save();
                            renderer.offset_canvas_shadow(reach.offset);
                            let coverage = canvas_coverage(&shadow_node);
                            let result = renderer.paint_canvas_copy(
                                opacity * alpha,
                                opacity * alpha,
                                |renderer, mask| {
                                    renderer.paint_canvas_shadow_caster(
                                        if mask { &coverage } else { &shadow_node },
                                        layout,
                                        path,
                                        frame,
                                        in_layout,
                                    )
                                },
                            );
                            renderer.canvas.restore();
                            result?;
                        }
                    }
                    let coverage = canvas_coverage(node);
                    return renderer.paint_canvas_copy(opacity, 1.0, |renderer, mask| {
                        renderer.paint_canvas_element(
                            if mask { &coverage } else { node },
                            layout,
                            path,
                            frame,
                            in_layout,
                        )
                    });
                }
            }
            if blend == 23 {
                renderer.canvas.set_global_alpha(1.0);
            } else if node.properties.contains_key("__canvas-paint-alpha") {
                renderer.canvas.set_global_alpha(opacity);
            }
            renderer.canvas.global_composite_operation(if blend == 23 {
                CompositeOperation::DestinationOut
            } else {
                composite(blend)
            });
            let shadow = if let Some((tint, blend)) = shadow.zip(advanced_blend) {
                // The shadow and the foreground each blend against the target.
                // The foreground must see the destination after the shadow.
                renderer.paint_canvas_blended_shadow(
                    node,
                    layout,
                    path,
                    frame,
                    in_layout,
                    tint,
                    opacity,
                    Some(blend),
                    None,
                )?;
                None
            } else {
                shadow
            };
            // The direct Porter-Duff operators retain the destination
            // when coverage is zero. Use the same coverage path with or
            // without a shadow, including at fractional rectangular clips.
            let canvas_layer = node.boolean("__canvas-layer", false);
            let isolated = advanced_blend.is_some() || canvas_layer;
            let mut draw_source = |renderer: &mut Self| {
                let previous_shadow = renderer.canvas_shadow;
                if let Some((shadow, active)) = shadow.zip(shadow_reach) {
                    let painted = if active.blur > 0.0 && blend <= 1 {
                        let authored_blur =
                            canvas_shadow_length(node, "__canvas-shadow-blur") as f32;
                        authored_blur > 0.0
                            && authored_blur.is_finite()
                            && renderer.paint_canvas_box_shadow(
                                node,
                                layout,
                                authored_blur,
                                shadow,
                            )?
                    } else if local_blend && active.blur == 0.0 {
                        let offset = ["__canvas-shadow-x", "__canvas-shadow-y"]
                            .map(|name| canvas_shadow_length(node, name) as f32);
                        offset.iter().all(|value| value.is_finite())
                            && renderer.paint_sharp_rectangle_shadow(node, layout, offset, shadow)
                    } else {
                        false
                    };
                    if !painted {
                        renderer.canvas.set_shadow_color(color(shadow));
                        renderer.canvas.set_shadow_blur(active.blur);
                        renderer
                            .canvas
                            .set_shadow_offset(active.offset[0], active.offset[1]);
                        renderer.canvas_shadow = Some(active);
                    }
                }
                let coverage;
                let source = if blend == 23 {
                    coverage = canvas_coverage(node);
                    &coverage
                } else {
                    node
                };
                let result = renderer.paint_canvas_element(source, layout, path, frame, in_layout);
                renderer.canvas_shadow = previous_shadow;
                result
            };
            if isolated {
                let mut effects = LayerEffects::new();
                if let Some(mode) = advanced_blend {
                    effects = effects.with_blend(mode);
                }
                renderer.with_paint_layer(&effects, |renderer, captured| {
                    if captured && canvas_layer {
                        renderer.with_canvas_layer_capture(draw_source)
                    } else if captured {
                        draw_source(renderer)
                    } else {
                        Err("Canvas composition exceeds the offscreen layer budget".into())
                    }
                })
            } else {
                draw_source(renderer)
            }
        })
    }

    fn paint_canvas_primitive(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        in_layout: bool,
        content: Rect,
    ) -> Option<Result<(), String>> {
        let bounds = layout.bounds;
        let image_rect = canvas_image_rect(node, bounds);
        if let Some(Value::TextureData2D(data)) = node.properties.get("__canvas-bitmap")
            && let Some(pixels) = data.pixel_image()
        {
            let target = self.canvas_source_target();
            let presentation = ImagePresentation::for_node(node, pixels.size(), in_layout);
            let (bounds, presentation) = if let Some(rect) = image_rect {
                let clip = crate::image::canvas_source_bounds(&self.canvas, target);
                (
                    canvas_image_draw_bounds(rect),
                    presentation.with_canvas_sampling(rect, clip),
                )
            } else {
                (bounds, presentation)
            };
            if node.boolean("__canvas-image-coverage", false) {
                crate::image::draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
                return Some(Ok(()));
            }
            let texture_limit = self.device.limits().max_texture_dimension_2d;
            return Some(self.images.draw_canvas_bitmap(
                &mut self.canvas,
                pixels,
                bounds,
                presentation,
                texture_limit,
                target,
            ));
        }
        if let Some(rect) = image_rect {
            return Some(self.paint_canvas_projected_image(
                node,
                rect,
                frame.scale * layout.world_transform().max_scale(),
            ));
        }
        if let Some((pixels, source)) = canvas_pixel_source(node) {
            return Some(self.replace_canvas_pixels(pixels, source, bounds, content, false));
        }
        if node.boolean("__canvas-text", false) {
            return Some(self.paint_canvas_text(node, layout, content));
        }
        if node.properties.contains_key("__canvas-fill-paint")
            || node.properties.contains_key("__canvas-stroke-paint")
            || node.properties.contains_key("__canvas-path-paint-space")
            || node.properties.contains_key("__canvas-projected-fill")
            || node.properties.contains_key("__canvas-projected-stroke")
            || node
                .properties
                .contains_key("__canvas-path-projected-paint")
        {
            return Some(self.paint_canvas_path(node, bounds, content));
        }
        None
    }

    fn paint_canvas_projected_image(
        &mut self,
        node: &Node,
        rect: [f64; 4],
        scale: f32,
    ) -> Result<(), String> {
        use crate::image::{
            Colorize, canvas_source_bounds, draw_canvas_image_coverage, draw_live_texture,
        };

        let bounds = canvas_image_draw_bounds(rect);
        let clip = canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let coverage = node.boolean("__canvas-image-coverage", false);
        if let Some(texture) = node
            .image_texture_input()
            .and_then(|name| self.scene3d.item_color_texture(name))
        {
            let texture = self.viewport_display_texture(texture);
            let size = [texture.width(), texture.height()];
            let presentation =
                ImagePresentation::for_node(node, size, false).with_canvas_sampling(rect, clip);
            if coverage {
                draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
                return Ok(());
            }
            return draw_live_texture(
                &mut self.canvas,
                texture,
                bounds,
                presentation,
                Colorize::Original,
            );
        }
        if let Some(asset) = node.image_asset("source") {
            let size = asset.size();
            let mut presentation = ImagePresentation::for_node(node, size, false);
            if let Some(window) = asset.sampling_region() {
                presentation = presentation.with_sampling_window(size, window);
            }
            let presentation = if asset.pixels().is_some_and(|pixels| pixels.edges.is_some()) {
                presentation.with_visible_clip(clip)
            } else {
                presentation.with_canvas_sampling(rect, clip)
            };
            if coverage {
                draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
                return Ok(());
            }
            return self.images.draw(
                &mut self.canvas,
                &asset,
                bounds,
                scale,
                presentation,
                Colorize::Original,
            );
        }
        Ok(())
    }

    fn clip_canvas_paths(&mut self, node: &Node, bounds: Rect) -> Result<bool, String> {
        for clip in node.strings("__canvas-clips") {
            let rule = if clip.starts_with('1') {
                FillRule::EvenOdd
            } else {
                FillRule::NonZero
            };
            let commands = clip.get(1..).unwrap_or_default();
            let transform = self.canvas.transform();
            let source = parse_path(commands)
                .and_then(|source| {
                    if source.as_ref().is_some_and(|path| {
                        path.points().iter().any(|p| {
                            super::vector::projected_canvas_coordinate_is_wide(
                                transform,
                                bounds.x + p.x,
                                bounds.y + p.y,
                            )
                        })
                    }) {
                        Err("Canvas clip requires clipping in drawing space".to_owned())
                    } else {
                        Ok(source)
                    }
                })
                .or_else(|_| {
                    let transform = self.canvas.transform();
                    let target = self.canvas_source_target();
                    let placement = xrack_runtime::Transform2D::translation(
                        Length(f64::from(bounds.x)),
                        Length(f64::from(bounds.y)),
                    );
                    let fill_clip = super::vector::canvas_fill_clip(target, placement, transform);
                    let source = parse_canvas_path(
                        commands,
                        |contour| {
                            super::vector::canvas_contour_may_touch(
                                contour,
                                target,
                                transform,
                                |x, y| [f64::from(bounds.x) + x, f64::from(bounds.y) + y],
                            )
                        },
                        Some(fill_clip),
                    )?;
                    let limit = super::vector::DRAWABLE_COORDINATE_LIMIT;
                    if source.as_ref().is_some_and(|path| {
                        path.points().iter().any(|p| {
                            let (x, y) = transform.transform_point(bounds.x + p.x, bounds.y + p.y);
                            !(x.abs() <= limit && y.abs() <= limit)
                        })
                    }) {
                        return Err("Canvas clip coordinates exceed the drawable range".to_owned());
                    }
                    Ok(source)
                })?;
            let Some(source) = source else {
                return Ok(false);
            };
            if node.boolean("__canvas-no-antialias", false) {
                if !clip_canvas_without_antialiasing(&mut self.canvas, source, bounds, rule)? {
                    return Ok(false);
                }
                continue;
            }
            let mut path = Path::new();
            for segment in vector_segments(&source) {
                match segment {
                    VectorSegment::MoveTo([x, y]) => path.move_to(bounds.x + x, bounds.y + y),
                    VectorSegment::LineTo([x, y]) => path.line_to(bounds.x + x, bounds.y + y),
                    VectorSegment::QuadTo([x1, y1], [x, y]) => {
                        path.quad_to(bounds.x + x1, bounds.y + y1, bounds.x + x, bounds.y + y);
                    }
                    VectorSegment::CubicTo([x1, y1], [x2, y2], [x, y]) => path.bezier_to(
                        bounds.x + x1,
                        bounds.y + y1,
                        bounds.x + x2,
                        bounds.y + y2,
                        bounds.x + x,
                        bounds.y + y,
                    ),
                    VectorSegment::Close => path.close(),
                }
            }
            self.canvas.clip_path(&path, rule);
        }

        Ok(true)
    }

    fn paint_canvas_blended_shadow(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        tint: xrack_runtime::Color,
        opacity: f32,
        blend: Option<BlendMode>,
        clip: Option<composite::CommandClip<'_>>,
    ) -> Result<(), String> {
        let Some(reach) = CanvasShadowReach::for_node(node, self.canvas.transform()) else {
            return Ok(());
        };
        if opacity == 0.0 {
            return Ok(());
        }
        let sigma = reach.blur * 0.5;
        let device_shift = (sigma > 0.0).then(|| {
            let pixels = reach.offset.map(f32::floor);
            let remainder = [reach.offset[0] - pixels[0], reach.offset[1] - pixels[1]];
            (pixels, remainder)
        });
        let mut draw_at_offset = |renderer: &mut Renderer, source: &Node, alpha| {
            renderer.canvas.save();
            let mut draw = |renderer: &mut Renderer| {
                // Shift the caster by whole pixels before blurring. The
                // filter below handles the fractional part of the offset.
                let offset = device_shift.map_or(reach.offset, |(pixels, _)| pixels);
                renderer.offset_canvas_shadow(offset);
                renderer.canvas.set_global_alpha(alpha);
                renderer.paint_canvas_shadow_caster(source, layout, path, frame, in_layout)
            };
            let result = if let Some(clip) = clip {
                clip.paint(renderer, draw)
            } else {
                draw(renderer)
            };
            renderer.canvas.restore();
            result
        };
        if reach.blur == 0.0
            && blend.is_none()
            && let Some(alpha) = canvas_solid_alpha(node)
        {
            if alpha == 0.0 {
                return Ok(());
            }
            return draw_at_offset(self, &canvas_geometry_paint(node, tint), opacity * alpha);
        }

        let tint = color(tint);
        let mut filters = Vec::with_capacity(3);
        if let Some((_, [dx, dy])) = device_shift {
            filters.push(ImageFilter::gaussian_blur(sigma));
            if dx != 0.0 || dy != 0.0 {
                filters.push(ImageFilter::Offset { dx, dy });
            }
        }
        filters.push(ImageFilter::ColorMatrix {
            matrix: [
                0.0, 0.0, 0.0, 0.0, tint.r, 0.0, 0.0, 0.0, 0.0, tint.g, 0.0, 0.0, 0.0, 0.0, tint.b,
                0.0, 0.0, 0.0, tint.a, 0.0,
            ],
        });
        let mut effects = LayerEffects::new().with_filters(&filters);
        if let Some(blend) = blend {
            effects = effects.with_blend(blend);
        }
        let mut draw = |renderer: &mut Renderer| {
            // The layer uses the authored opacity. A blurred caster draws
            // into the padded layer, so the clip applies after the filter.
            renderer.canvas.set_global_alpha(opacity);
            renderer.with_paint_layer(&effects, |renderer, captured| {
                if captured {
                    draw_at_offset(renderer, node, 1.0)
                } else {
                    Err("Canvas shadow exceeds the offscreen layer budget".into())
                }
            })
        };
        if blend.is_some() && sigma == 0.0 {
            return draw(self);
        }
        let Some(ink) = composite::ink_bounds(node, layout) else {
            return draw(self);
        };
        let mut ink = crate::canvas_transform(&self.canvas).map_rect(ink);
        ink.x += reach.offset[0];
        ink.y += reach.offset[1];
        // Bound filtered stores by the displaced ink and enough margin for
        // the blur pyramid, even on a large Canvas with no authored clip.
        let reach = if sigma > 0.0 { 4.0 * sigma + 4.0 } else { 2.0 };
        let target = ink.inset(-reach).intersect(Rect::new(
            0.0,
            0.0,
            self.canvas.width() as f32,
            self.canvas.height() as f32,
        ));
        // A crop or retained tile can miss the entire shadow. An empty
        // filter store in that case does not require an allocation.
        if target.width <= 0.0 || target.height <= 0.0 {
            return Ok(());
        }
        let bounds = crate::image::canvas_source_bounds(&self.canvas, target);
        self.paint_group(bounds, 1.0, draw)
    }

    fn offset_canvas_shadow(&mut self, [x, y]: [f32; 2]) {
        let mut transform = self.canvas.transform();
        transform.0[4] += x;
        transform.0[5] += y;
        self.canvas.reset_transform();
        self.canvas.set_transform(&transform);
    }

    fn paint_canvas_shadow_caster(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let Some((source, leaf, local_transform)) = canvas_shadow_primitive(node, layout) else {
            return self.paint_canvas_element(node, layout, path, frame, in_layout);
        };
        self.canvas.save();
        let transform = local_transform.then(crate::canvas_transform(&self.canvas));
        crate::transform::set_canvas_transform(&mut self.canvas, transform);
        // Use the prepared primitive's geometry with the displaced target's
        // bounds. The source's layout clip can be empty even if its shadow
        // lands on the canvas. The active GPU clip still caps actual writes.
        let mut leaf = leaf.clone();
        leaf.visible = true;
        leaf.clip = crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let depth = path.len();
        path.push(0);
        if node.children[0].boolean("__canvas-command-state", false) {
            path.push(0);
        }
        let result = if has_effects(source) {
            self.paint_canvas_effects(source, &leaf, path, frame, in_layout)
        } else {
            self.paint_canvas_element(source, &leaf, path, frame, in_layout)
        };
        path.truncate(depth);
        self.canvas.restore();
        result
    }

    fn paint_canvas_copy(
        &mut self,
        opacity: f32,
        coverage_opacity: f32,
        mut draw: impl FnMut(&mut Self, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        // Copy computes D * (1 - coverage) + source * coverage.
        self.canvas.set_global_alpha(coverage_opacity);
        self.canvas
            .global_composite_operation(CompositeOperation::DestinationOut);
        draw(self, true)?;
        self.canvas.set_global_alpha(opacity);
        self.canvas
            .global_composite_operation(CompositeOperation::Lighter);
        draw(self, false)
    }

    fn paint_canvas_element(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let previous_batching = std::mem::replace(&mut self.display_batching, false);
        let inline = self.inline_target.take();
        let result = self.paint_element(
            node,
            layout,
            path,
            PaintFrame {
                damage: None,
                ..frame
            },
            in_layout,
        );
        self.inline_target = inline;
        self.display_batching = previous_batching;
        result
    }

    fn paint_local_canvas_rectangle(
        &mut self,
        blend: i64,
        bounds: Rect,
        tint: xrack_painter::Color,
        antialias: bool,
    ) -> bool {
        if !matches!(blend, 6 | 10 | 23) && !(matches!(blend, 2 | 3 | 8) && tint.a == 1.0) {
            return false;
        }
        self.canvas.set_global_alpha(1.0);
        let mut path = Path::new();
        path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        let draw = |canvas: &mut xrack_painter::Canvas<_>, color| {
            canvas.fill_path(&path, &Paint::color(color).with_anti_alias(antialias));
        };
        match blend {
            6 | 10 | 23 => {
                // Erase by coverage independently of the source alpha before
                // adding the source for Copy. DestinationIn erases C * (1-Sa).
                let alpha = if blend == 6 { 1.0 - tint.a } else { 1.0 };
                self.canvas
                    .global_composite_operation(CompositeOperation::DestinationOut);
                draw(
                    &mut self.canvas,
                    xrack_painter::Color::rgbaf(0.0, 0.0, 0.0, alpha),
                );
                if blend == 10 && tint.a > 0.0 {
                    self.canvas
                        .global_composite_operation(CompositeOperation::Lighter);
                    draw(&mut self.canvas, tint);
                }
            }
            _ => {
                // With an opaque source, the sampled source alpha is coverage.
                let (source, destination) = opaque_canvas_blend(blend);
                self.canvas.global_composite_blend_func(source, destination);
                draw(&mut self.canvas, tint);
            }
        }
        true
    }

    fn paint_canvas_box_shadow(
        &mut self,
        effect: &Node,
        layout: &LayoutNode,
        blur: f32,
        tint: xrack_runtime::Color,
    ) -> Result<bool, String> {
        let Some((primitive, layout, transform)) = canvas_shadow_primitive(effect, layout) else {
            return Ok(false);
        };
        let offset = ["__canvas-shadow-local-x", "__canvas-shadow-local-y"]
            .map(|name| effect.length(name).unwrap_or_default());
        let shadow = if let Some(fill) = solid_rectangle_color(primitive, layout) {
            super::canvas_shadow::box_shadow(layout.bounds, offset, blur, |_, _| fill.0 as u8)
        } else if !primitive.properties.contains_key("__canvas-image-rect-w")
            && let Some(Value::TextureData2D(data)) = primitive.properties.get("__canvas-bitmap")
            && let Some(pixels) = data.pixel_image()
            && !pixels.size().contains(&0)
        {
            let presentation = ImagePresentation::for_node(primitive, pixels.size(), false);
            let placement = presentation.placement(layout.bounds);
            if presentation.region != ImageRegion::full(pixels.size())
                || placement.repeat != [false; 2]
            {
                return Ok(false);
            }
            super::canvas_shadow::image_box_shadow(placement.pattern, &pixels, offset, blur)
        } else {
            None
        };
        let Some((bounds, rgba)) = shadow else {
            return Ok(false);
        };
        let [w, h] = [bounds.width as u32, bounds.height as u32];
        if u32::max(w, h) > self.device.limits().max_texture_dimension_2d {
            return Ok(false);
        }
        let pixels = TextureData2D::from_rgba8(i64::from(w), i64::from(h), rgba)
            .pixel_image()
            .ok_or("invalid Canvas shadow mask")?;
        let texture = self.images.canvas_bitmap_texture(
            &mut self.canvas,
            pixels,
            ImageRegion::full([w, h]),
            ImageFlags::empty(),
        )?;
        self.canvas.save();
        let transform = transform.then(crate::canvas_transform(&self.canvas));
        crate::transform::set_canvas_transform(&mut self.canvas, transform);
        let mut path = Path::new();
        path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        self.canvas.fill_path(
            &path,
            &Paint::image_tint(
                texture,
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                0.0,
                color(tint),
            )
            .with_anti_alias(false),
        );
        self.canvas.restore();
        Ok(true)
    }

    fn paint_sharp_rectangle_shadow(
        &mut self,
        effect: &Node,
        layout: &LayoutNode,
        [x, y]: [f32; 2],
        tint: xrack_runtime::Color,
    ) -> bool {
        let Some((bounds, fill)) = solid_canvas_rectangle(effect, layout) else {
            return false;
        };
        let mut tint = color(tint);
        tint.a *= color(fill).a;
        let mut path = Path::new();
        path.rect(bounds.x + x, bounds.y + y, bounds.width, bounds.height);
        // Composite only the rectangle. A padded shadow texture affects
        // unrelated destination pixels for operators such as Copy.
        self.canvas.fill_path(
            &path,
            &Paint::color(tint).with_anti_alias(!effect.boolean("__canvas-no-antialias", false)),
        );
        true
    }

    fn replace_canvas_pixels(
        &mut self,
        pixels: Arc<xrack_runtime::scene3d::MeshImage>,
        source: [u32; 2],
        bounds: Rect,
        visible: Rect,
        extend_edge_texels: bool,
    ) -> Result<(), String> {
        let area = bounds.intersect(visible);
        if area.width <= 0.0 || area.height <= 0.0 {
            return Ok(());
        }
        let [width, height] = pixels.size();
        let start = [
            (area.x - bounds.x).floor() as u32,
            (area.y - bounds.y).floor() as u32,
        ];
        let end = [
            ((area.x - bounds.x) + area.width).ceil() as u32,
            ((area.y - bounds.y) + area.height).ceil() as u32,
        ];
        let available = [
            width.saturating_sub(source[0]).min(bounds.width as u32),
            height.saturating_sub(source[1]).min(bounds.height as u32),
        ];
        let size = [
            end[0].min(available[0]).saturating_sub(start[0]),
            end[1].min(available[1]).saturating_sub(start[1]),
        ];
        let limit = self.device.limits().max_texture_dimension_2d;
        let side = limit.min(PIXEL_READ_TILE_SIDE);
        let split = size.into_iter().any(|edge| edge > side);
        let padding = u32::from(split && limit > 2);
        let side = limit.saturating_sub(2 * padding).min(side);
        // The separate coverage mask will trim this extension. Sampling
        // beyond just the outside edges keeps their texels available even
        // where the device pixel's center is outside the replaced rectangle.
        let footprint = if extend_edge_texels {
            crate::image::canvas_source_bounds(&self.canvas, Rect::new(0.0, 0.0, 2.0, 2.0))
        } else {
            Rect::default()
        };
        self.canvas
            .global_composite_operation(CompositeOperation::Copy);
        for CanvasSnapshotTile {
            size: [width, height],
            offset: [x, y],
        } in pixel_tiles(size, side)
        {
            let x = start[0] + x;
            let y = start[1] + y;
            // A pixel center can land exactly on a tile edge after a
            // reflection. Let either tile sample both neighbors there.
            let upload_x = x.saturating_sub(padding);
            let upload_y = y.saturating_sub(padding);
            let region = ImageRegion {
                x: source[0] + upload_x,
                y: source[1] + upload_y,
                width: (x + width + padding).min(available[0]) - upload_x,
                height: (y + height + padding).min(available[1]) - upload_y,
            };
            let image = self.images.canvas_bitmap_texture(
                &mut self.canvas,
                pixels.clone(),
                region,
                ImageFlags::NEAREST,
            )?;
            let left = if x == 0 { footprint.width } else { 0.0 };
            let top = if y == 0 { footprint.height } else { 0.0 };
            let right = if x + width == available[0] {
                footprint.width
            } else {
                0.0
            };
            let bottom = if y + height == available[1] {
                footprint.height
            } else {
                0.0
            };
            let [x, y] = [bounds.x + x as f32, bounds.y + y as f32];
            let paint = Paint::image(
                image,
                bounds.x + upload_x as f32,
                bounds.y + upload_y as f32,
                region.width as f32,
                region.height as f32,
                0.0,
                1.0,
            )
            .with_anti_alias(false);
            let mut path = Path::new();
            path.rect(
                x - left,
                y - top,
                width as f32 + left + right,
                height as f32 + top + bottom,
            );
            self.canvas.fill_path(&path, &paint);
        }
        Ok(())
    }

    fn paint_canvas_text(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        content: Rect,
    ) -> Result<(), String> {
        let bounds = layout.bounds;
        let rtl = layout.layout_direction_override() == Some(LayoutDirection::RightToLeft);
        if node.boolean("__canvas-no-antialias", false) {
            return self.paint_canvas_text_in_space(node, bounds, content, rtl);
        }
        let transform = self.canvas.transform();
        let [a, b, c, d, tx, ty] = transform.0;
        let average_scale = transform.average_scale();
        // Match the painter's atlas classification, including its allowance
        // for drift from a uniform matrix.
        let atlas =
            a > 0.0 && b.abs() < 1e-3 && c.abs() < 1e-3 && (a - d).abs() < 1e-3 * a.max(1.0);
        let exact_uniform = a == d && b == 0.0 && c == 0.0;
        // the painter rounds the shaping scale to steps of 0.1. Use a
        // smaller local coordinate space before it can round to zero.
        // Close-to-uniform matrices use an unscaled atlas (or outlines)
        // so the backend retains their full linear transform.
        let scale = if 0.0 < average_scale && (average_scale < 0.05 || atlas && !exact_uniform) {
            average_scale
        } else {
            1.0
        };
        let unit = f64::from(scale);
        let origin = self.canvas_text_origin;
        let offset = if atlas && (tx != 0.0 || ty != 0.0 || origin != [0.0; 2]) {
            let [a, b, c, d, tx, ty] = transform.0.map(f64::from);
            let tx = tx + f64::from(origin[0]);
            let ty = ty + f64::from(origin[1]);
            let determinant = a * d - b * c;
            let offset = [
                (d * tx - c * ty) * unit / determinant,
                (a * ty - b * tx) * unit / determinant,
            ];
            offset
                .into_iter()
                .all(|coordinate| (coordinate as f32).is_finite())
                .then_some(offset)
        } else {
            None
        };
        if scale == 1.0 && offset.is_none() {
            return self.paint_canvas_text_in_space(node, bounds, content, rtl);
        }
        let text = if scale == 1.0 {
            Cow::Borrowed(node)
        } else {
            Cow::Owned(scale_canvas_text(node, bounds, unit))
        };
        // The atlas uses the window's pixel grid. Apply any capture or tile
        // offset after rasterizing the glyphs, like an integer texture crop.
        let (offset, translation) = offset.map_or(([0.0; 2], [tx, ty]), |offset| {
            (offset, [-origin[0], -origin[1]])
        });
        let scaled_rect = |rect: Rect| {
            Rect::new(
                f64::from(rect.x).mul_add(unit, offset[0]) as f32,
                f64::from(rect.y).mul_add(unit, offset[1]) as f32,
                rect.width * scale,
                rect.height * scale,
            )
        };
        self.canvas.save();
        self.canvas.reset_transform();
        self.canvas.set_transform(&xrack_painter::Transform2D([
            a / scale,
            b / scale,
            c / scale,
            d / scale,
            translation[0],
            translation[1],
        ]));
        let result =
            self.paint_canvas_text_in_space(&text, scaled_rect(bounds), scaled_rect(content), rtl);
        self.canvas.restore();
        result
    }

    fn paint_canvas_text_in_space(
        &mut self,
        node: &Node,
        bounds: Rect,
        content: Rect,
        rtl: bool,
    ) -> Result<(), String> {
        let text = node.text("text").unwrap_or_default();
        let logical_length = |name| match node.properties.get(name) {
            Some(Value::Length(Length(value))) if value.is_finite() => *value,
            _ => 0.0,
        };
        let anchor = [
            f64::from(bounds.x) + logical_length("__canvas-text-x"),
            f64::from(bounds.y) + logical_length("__canvas-text-y"),
        ];
        let alignment = match node.int("__canvas-text-align") {
            Some(1) => Align::Center,
            Some(2) => Align::Right,
            Some(3) if rtl => Align::Right,
            Some(4) if !rtl => Align::Right,
            _ => Align::Left,
        };
        let baseline = match node.int("__canvas-text-baseline") {
            Some(1) => Baseline::Middle,
            Some(2) => Baseline::Alphabetic,
            Some(3) => Baseline::Bottom,
            _ => Baseline::Top,
        };
        let device_scale = self.canvas.transform().average_scale();
        let styled = self.text.canvas_text_paint(
            node,
            Paint::color(xrack_painter::Color::white()),
            device_scale,
        );
        let geometry_scale = styled.geometry_scale;
        let rebase = geometry_scale != 1.0;
        let [x, y] = if rebase {
            [0.0; 2]
        } else {
            anchor.map(|coordinate| coordinate as f32)
        };
        let line = if let Some(line) = self.text.canvas_text_line(
            text,
            &styled,
            node.boolean("__canvas-text-small-caps", false),
        )? {
            let font = self
                .text
                .context()
                .measure_font(&styled.paint)
                .map_err(|error| format!("cannot measure Canvas text baseline: {error}"))?;
            let start = match alignment {
                Align::Left => x,
                Align::Center => x - line.width * 0.5,
                Align::Right => x - line.width,
            };
            let baseline_y = y + match baseline {
                Baseline::Alphabetic => 0.0,
                Baseline::Top => font.ascender(),
                Baseline::Middle => font.ascender().midpoint(font.descender()),
                Baseline::Bottom => font.descender(),
            };
            Some((line, start, baseline_y))
        } else {
            None
        };
        let outline = logical_length("__canvas-text-outline-width") as f32;
        let synthetic_slant = line
            .as_ref()
            .is_some_and(|(line, _, _)| line.runs.iter().any(|run| run.shear_angle != 0.0));
        let (positioned, origin) = line
            .as_ref()
            .map_or((None, [x, y]), |(line, x, y)| (Some(line), [*x, *y]));
        let mut glyph_path = None;
        for (key, color_name, stroke) in [
            ("__canvas-fill-paint", "color", false),
            ("__canvas-stroke-paint", "__canvas-text-outline", true),
        ] {
            if stroke && outline <= 0.0 {
                continue;
            }
            let spec = match node.properties.get(key) {
                Some(Value::CanvasPaint(spec)) => Some(spec),
                _ => None,
            };
            let resolved = if let Some(spec) = spec {
                self.canvas_brush(node, bounds, content, spec)?
            } else {
                node.color(color_name)
                    .filter(|tint| tint.0 & 0xff != 0)
                    .map(|tint| (CanvasBrush::Local(Paint::color(color(tint))), content))
            };
            let Some((brush, clip)) = resolved else {
                continue;
            };
            let (paint, device) = match brush {
                CanvasBrush::Local(paint) => (paint, None),
                CanvasBrush::Device(brush) => {
                    (Paint::color(xrack_painter::Color::white()), Some(brush))
                }
            };
            let mut paint = self.text.canvas_text_paint(node, paint, device_scale).paint;
            paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
            paint.set_text_align(alignment);
            paint.set_text_baseline(baseline);
            if stroke {
                paint = super::vector::stroke_paint(node, outline, paint);
            }
            let positioned_brush = spec.is_some_and(|spec| {
                matches!(spec.mode, 2..=5) || !matches!(spec.brush, Brush::Solid(_))
            });
            if rebase
                || device.is_some()
                || node.boolean("__canvas-no-antialias", false)
                || (stroke && !paint.line_dash().is_empty())
                || (synthetic_slant && positioned_brush)
            {
                // Glyph atlas sampling smooths edges. Contours support hard
                // coverage, dashes, and brushes unaffected by synthetic slant.
                if glyph_path.is_none() {
                    let outline = self
                        .text
                        .canvas_text_positioned_path(text, &paint, origin, positioned)?;
                    glyph_path = Some(if rebase {
                        project_canvas_path(
                            &outline,
                            [
                                geometry_scale,
                                0.0,
                                0.0,
                                geometry_scale,
                                anchor[0],
                                anchor[1],
                            ],
                        )
                    } else {
                        outline
                    });
                }
                if let Some(path) = &glyph_path {
                    self.paint_group(clip, 1.0, |renderer| {
                        if let Some(brush) = &device {
                            return renderer.paint_device_canvas_path(
                                node,
                                path,
                                brush,
                                stroke.then_some((outline, false)),
                                false,
                            );
                        }
                        if stroke {
                            renderer.canvas.stroke_path(path, &paint);
                        } else {
                            renderer.canvas.fill_path(path, &paint);
                        }
                        Ok(())
                    })?;
                }
                continue;
            }
            if stroke {
                self.paint_group(clip, 1.0, |renderer| {
                    renderer.text.stroke_canvas_text(
                        &mut renderer.canvas,
                        text,
                        &paint,
                        origin,
                        positioned,
                    )
                })?;
                continue;
            }
            self.paint_group(clip, 1.0, |renderer| {
                let draw = |renderer: &mut Self, x, y, text: &str, paint: &Paint| {
                    renderer
                        .text
                        .fill_text(&mut renderer.canvas, x, y, text, paint)
                        .map_err(|error| format!("cannot paint Canvas text: {error}"))
                };
                if let Some((line, start, baseline_y)) = &line {
                    paint.set_text_align(Align::Left);
                    paint.set_text_baseline(Baseline::Alphabetic);
                    for run in &line.runs {
                        styled.apply_run(&mut paint, run);
                        if run.shear_angle != 0.0 {
                            renderer.canvas.save();
                            renderer.canvas.translate(*start + run.offset, *baseline_y);
                            renderer.canvas.skew_x(run.shear_angle);
                            let result = draw(renderer, 0.0, 0.0, &run.text, &paint);
                            renderer.canvas.restore();
                            result?;
                        } else {
                            draw(
                                renderer,
                                *start + run.offset,
                                *baseline_y,
                                &run.text,
                                &paint,
                            )?;
                        }
                    }
                } else {
                    draw(renderer, x, y, text, &paint)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn paint_canvas_path(
        &mut self,
        node: &Node,
        bounds: Rect,
        content: Rect,
    ) -> Result<(), String> {
        let Some(geometry) = super::vector::Geometry::for_node(node) else {
            return Ok(());
        };
        let project = |outline: &xrack_runtime::ProjectedCanvasDash| {
            let view =
                crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
            if view.width <= 0.0 || view.height <= 0.0 {
                return Ok(String::new());
            }
            let x = f64::from(view.x) - f64::from(bounds.x);
            let y = f64::from(view.y) - f64::from(bounds.y);
            outline.outline([x, y, x + f64::from(view.width), y + f64::from(view.height)])
        };
        let projected = if let Some(Value::ProjectedCanvasDash(outline)) =
            node.properties.get("__canvas-projected-fill")
        {
            Some(project(outline)?)
        } else {
            None
        };
        let stroke_outline = match node.properties.get("__canvas-projected-stroke") {
            Some(Value::ProjectedCanvasDash(outline)) => Some(Cow::Owned(project(outline)?)),
            _ => node.text("__canvas-projected-stroke").map(Cow::Borrowed),
        };
        let override_geometry = projected
            .as_deref()
            .map(|path| geometry.with_commands(path));
        let geometry = override_geometry.as_ref().unwrap_or(&geometry);
        let ink = self.resolve_canvas_path(geometry, bounds)?;
        let outline = stroke_outline
            .as_deref()
            .map(|commands| self.resolve_canvas_path(&geometry.with_commands(commands), bounds))
            .transpose()?;
        for (channel, key) in [
            ("fill", "__canvas-fill-paint"),
            ("stroke", "__canvas-stroke-paint"),
        ] {
            let is_fill = channel == "fill";
            let use_outline = !is_fill && outline.is_some();
            let path = if is_fill {
                ink.fill()
            } else if let Some(outline) = &outline {
                outline.fill()
            } else if geometry.stroke > 0.0 {
                ink.stroke()
            } else {
                None
            };
            let Some(path) = path else { continue };
            let paint = if let Some(Value::CanvasPaint(spec)) = node.properties.get(key) {
                self.canvas_brush(node, bounds, content, spec)?
            } else {
                self.canvas_path_brush(node, channel, bounds)
                    .map(|paint| (paint, content))
            };
            let Some((brush, clip)) = paint else {
                continue;
            };
            self.paint_group(clip, 1.0, |renderer| {
                let mut paint = match brush {
                    CanvasBrush::Local(paint) => paint,
                    CanvasBrush::Device(brush) => {
                        let stroke = (!is_fill && !use_outline)
                            .then_some((geometry.stroke, ink.has_prepared_dashes()));
                        return renderer.paint_device_canvas_path(
                            node,
                            path,
                            &brush,
                            stroke,
                            is_fill && node.boolean("fill-even-odd", false),
                        );
                    }
                };
                paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
                if is_fill || use_outline {
                    if is_fill && node.boolean("fill-even-odd", false) {
                        paint.set_fill_rule(FillRule::EvenOdd);
                    }
                    renderer.canvas.fill_path(path, &paint);
                } else {
                    super::vector::paint_stroke_with(
                        &mut renderer.canvas,
                        node,
                        geometry.stroke,
                        path,
                        paint,
                        ink.has_prepared_dashes(),
                    );
                }
                Ok(())
            })?;
        }
        if let Some(commands) = node.text("__canvas-rect-border-path")
            && let Some(brush) = self.canvas_path_brush(node, "__canvas-rect-border", bounds)
        {
            // The original rectangle paints the border as an inset ring,
            // with the same brush bounds as its background.
            let mut border = node.clone();
            border
                .properties
                .insert("commands", commands.to_owned().into());
            if let Some(geometry) = super::vector::Geometry::for_node(&border) {
                let ink = self.resolve_canvas_path(&geometry, bounds)?;
                if let Some(path) = ink.fill() {
                    self.paint_group(content, 1.0, |renderer| {
                        let mut paint = match brush {
                            CanvasBrush::Local(paint) => paint,
                            CanvasBrush::Device(brush) => {
                                return renderer
                                    .paint_device_canvas_path(node, path, &brush, None, true);
                            }
                        };
                        paint.set_fill_rule(FillRule::EvenOdd);
                        paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
                        renderer.canvas.fill_path(path, &paint);
                        Ok(())
                    })?;
                }
            }
        }
        Ok(())
    }

    fn resolve_canvas_path(
        &mut self,
        geometry: &super::vector::Geometry<'_>,
        bounds: Rect,
    ) -> Result<super::vector::CanvasPathInk, String> {
        self.vector_paths
            .build(geometry, bounds)
            .and_then(|path| geometry.checked_canvas_path(path, self.canvas.transform()))
            .map(super::vector::CanvasPathInk::Shared)
            .or_else(|error| {
                geometry.rebased_canvas_path(
                    bounds,
                    self.canvas.transform(),
                    self.canvas_source_target(),
                    error,
                )
            })
    }

    fn paint_device_canvas_path(
        &mut self,
        node: &Node,
        path: &Path,
        brush: &DeviceCanvasBrush<'_>,
        stroke: Option<(f32, bool)>,
        even_odd: bool,
    ) -> Result<(), String> {
        let transform = self.canvas.transform();
        let stroke_style = stroke.map(|(width, prepared)| {
            let mut style = super::vector::stroke_paint(node, width, Paint::default());
            if prepared {
                style.set_line_dash(&[]);
            }
            style
        });
        let mut affine_outline = false;
        let prepared = if let Some(style) = &stroke_style {
            if super::vector::canvas_needs_affine_stroke(transform) {
                affine_outline = true;
                let Some(outline) = super::vector::canvas_stroke_outline(path, style, transform)
                else {
                    return Ok(());
                };
                Some(outline)
            } else {
                (!style.line_dash().is_empty())
                    .then(|| path.dashed(style.line_dash(), style.line_dash_offset()))
            }
        } else {
            None
        };
        let projected_width = stroke_style
            .as_ref()
            .filter(|_| !affine_outline)
            .map(|style| (style.line_width() * transform.average_scale()).min(1_000_000.0));
        let path = prepared.as_ref().unwrap_or(path);
        if path.is_empty() {
            return Ok(());
        }
        let ink = self.canvas.path_bbox(path);
        let miter = node.float("stroke-miter-limit").unwrap_or(10.0).max(1.0);
        let margin = 2.0 + projected_width.unwrap_or(0.0) * miter;
        let bounds = self.canvas_source_target().intersect(
            Rect::new(ink.minx, ink.miny, ink.maxx - ink.minx, ink.maxy - ink.miny).inset(-margin),
        );
        let limit = self.device.limits().max_texture_dimension_2d;
        let sampled = match brush {
            DeviceCanvasBrush::Pattern { paint, pixels } => {
                self.images
                    .device_pattern_paint(&mut self.canvas, pixels, paint, bounds, limit)?
            }
            DeviceCanvasBrush::Gradient(gradient) => {
                gradient.device_paint(&mut self.canvas, bounds, limit)?
            }
        };
        let Some((mut paint, texture)) = sampled else {
            return Ok(());
        };
        let device_path = project_canvas_path(path, transform.0.map(f64::from));
        paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
        self.canvas.save();
        self.canvas.reset_transform();
        // Project the shape independently of the pixel-aligned pattern.
        // The clip, opacity, shadow and blend still belong to the draw.
        if let Some(width) = projected_width {
            let mut paint = super::vector::stroke_paint(node, width, paint);
            paint.set_line_dash(&[]);
            self.canvas.stroke_path(&device_path, &paint);
        } else {
            if !affine_outline && even_odd {
                paint.set_fill_rule(FillRule::EvenOdd);
            }
            self.canvas.fill_path(&device_path, &paint);
        }
        self.canvas.restore();
        self.canvas.delete_image(texture);
        Ok(())
    }

    fn canvas_path_brush<'p>(
        &self,
        node: &'p Node,
        channel: &str,
        bounds: Rect,
    ) -> Option<CanvasBrush<'p>> {
        match node.properties.get(channel)? {
            Value::Color(value) => Some(CanvasBrush::Local(Paint::color(color(*value)))),
            Value::Brush(brush) => self.canvas_relative_brush(node, brush, bounds, false),
            _ => None,
        }
    }

    fn canvas_relative_brush<'p>(
        &self,
        node: &Node,
        brush: &'p Brush,
        bounds: Rect,
        premultiplied: bool,
    ) -> Option<CanvasBrush<'p>> {
        let projected = canvas_projected_paint_transform(node);
        let Some(transform) = projected.filter(|_| !matches!(brush, Brush::Solid(_))) else {
            return Some(CanvasBrush::Local(
                self.canvas_box_brush(node, brush, bounds)
                    .with_premultiplied_interpolation(premultiplied),
            ));
        };

        // The shape has moved into canvas space. Its brush is still
        // evaluated in the original rectangle before that projection.
        let width = node
            .number("__canvas-projected-box-width")
            .unwrap_or(f64::from(bounds.width));
        let height = node
            .number("__canvas-projected-box-height")
            .unwrap_or(f64::from(bounds.height));
        let center = [width * 0.5, height * 0.5];
        match brush {
            Brush::Linear {
                angle_degrees,
                stops,
            } => {
                let [up, dx, _, _, _, _] = Transform2D::rotation(if angle_degrees.is_finite() {
                    *angle_degrees
                } else {
                    0.0
                })
                .coefficients();
                let dy = -up;
                let half = dx.abs() * center[0] + dy.abs() * center[1];
                let start = [
                    (-dx).mul_add(half, center[0]),
                    (-dy).mul_add(half, center[1]),
                ];
                let end = [dx.mul_add(half, center[0]), dy.mul_add(half, center[1])];
                self.canvas_projected_linear_brush(
                    transform,
                    bounds,
                    [start, end],
                    crate::gradient_stops(stops),
                    premultiplied,
                )
            }
            Brush::Radial { stops } => {
                let coordinates = DevicePaintCoordinates::new(
                    transform,
                    self.canvas.transform().0.map(f64::from),
                    bounds,
                    center,
                )?;
                let gradient = ProjectedGradient::centered_radial(
                    coordinates,
                    center[0].hypot(center[1]),
                    crate::gradient_stops(stops),
                    premultiplied,
                );
                Some(CanvasBrush::Device(DeviceCanvasBrush::Gradient(gradient)))
            }
            Brush::Solid(tint) => Some(CanvasBrush::Local(Paint::color(color(*tint)))),
        }
    }

    fn canvas_box_brush(&self, node: &Node, brush: &Brush, bounds: Rect) -> Paint {
        let rect = canvas_path_paint_rect(node, bounds);
        let local = || {
            let [x, y, w, h] = rect.map(|value| value as f32);
            crate::paint_brush(brush, Rect::new(x, y, w, h), 0.0)
        };
        let [x, y, w, h] = rect;
        if matches!(brush, Brush::Solid(_))
            || x.abs().max(y.abs()) < 1_000_000.0
            || !rect.into_iter().all(f64::is_finite)
        {
            return local();
        }

        match brush {
            Brush::Linear {
                angle_degrees,
                stops,
            } => {
                let angle = if angle_degrees.is_finite() {
                    *angle_degrees
                } else {
                    0.0
                };
                let [up, dx, _, _, _, _] =
                    xrack_runtime::Transform2D::rotation(angle).coefficients();
                let dy = -up;
                let span = dx.abs() * w + dy.abs() * h;
                let start_offset = dx.min(0.0) * w + dy.min(0.0) * h;
                self.canvas_distant_linear_gradient([x, y], [dx, dy], start_offset, span, stops)
            }
            Brush::Radial { stops } => {
                let view =
                    crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
                let [vw, vh] = [f64::from(view.width), f64::from(view.height)];
                let [vx, vy] = [f64::from(view.x) + vw * 0.5, f64::from(view.y) + vh * 0.5];
                let [cx, cy] = [x - vx + w * 0.5, y - vy + h * 0.5];
                let radius = w.hypot(h) * 0.5;
                let nearest = (cx.abs() - vw * 0.5)
                    .max(0.0)
                    .hypot((cy.abs() - vh * 0.5).max(0.0));
                if nearest > radius {
                    let stops = crate::gradient_stops(stops);
                    Paint::color(color(stops[stops.len() - 1].color))
                } else {
                    local()
                }
            }
            Brush::Solid(_) => local(),
        }
    }

    fn canvas_distant_linear_gradient(
        &self,
        [x, y]: [f64; 2],
        [dx, dy]: [f64; 2],
        start_offset: f64,
        span: f64,
        stops: &[GradientStop],
    ) -> Paint {
        let view = crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let [vw, vh] = [f64::from(view.width), f64::from(view.height)];
        let [vx, vy] = [f64::from(view.x) + vw * 0.5, f64::from(view.y) + vh * 0.5];
        let view_span = (dx.abs() * vw + dy.abs() * vh) * 0.5;
        let projection = Transform2D::from_coefficients([
            dx,
            0.0,
            dy,
            0.0,
            start_offset - dx.mul_add(vx, dy * vy),
            0.0,
        ]);
        let start = projection.map_point(Point2D::new(Length(x), Length(y))).x.0;
        let end = start + span;
        let stops = crate::gradient_stops(stops);
        // Clamp outside the view in f64. When the gradient overlaps the
        // view, move its line perpendicular to the gradient direction.
        if start > view_span {
            return Paint::color(color(stops[0].color));
        }
        if end < -view_span {
            return Paint::color(color(stops[stops.len() - 1].color));
        }
        Paint::linear_gradient_stops(
            dx.mul_add(start, vx) as f32,
            dy.mul_add(start, vy) as f32,
            dx.mul_add(end, vx) as f32,
            dy.mul_add(end, vy) as f32,
            stops
                .iter()
                .map(|stop| (stop.offset as f32, color(stop.color))),
        )
    }

    fn canvas_projected_linear_brush<'p>(
        &self,
        transform: Transform2D,
        bounds: Rect,
        endpoints: [[f64; 2]; 2],
        stops: &'p [GradientStop],
        premultiplied: bool,
    ) -> Option<CanvasBrush<'p>> {
        if let Some(paint) = self.canvas_projected_linear_gradient(
            transform,
            bounds,
            endpoints,
            stops,
            premultiplied,
        ) {
            return Some(CanvasBrush::Local(
                paint.with_premultiplied_interpolation(premultiplied),
            ));
        }

        // The geometry can be visible even when the forward projection
        // of an endpoint or the entire ramp is larger than f64.
        let coordinates = DevicePaintCoordinates::new(
            transform,
            self.canvas.transform().0.map(f64::from),
            bounds,
            [0.0; 2],
        )?;
        let gradient =
            ProjectedGradient::linear(coordinates, transform, endpoints, stops, premultiplied)?;
        Some(CanvasBrush::Device(DeviceCanvasBrush::Gradient(gradient)))
    }

    fn canvas_projected_linear_gradient(
        &self,
        transform: Transform2D,
        bounds: Rect,
        [[x, y], [end_x, end_y]]: [[f64; 2]; 2],
        stops: &[GradientStop],
        premultiplied: bool,
    ) -> Option<Paint> {
        let [delta_x, delta_y] = [end_x - x, end_y - y];
        let length = delta_x.hypot(delta_y);
        if !length.is_finite() || length == 0.0 {
            return None;
        }
        let [ux, uy] = [delta_x / length, delta_y / length];
        let [a, b, c, d, tx, ty] = transform.coefficients();
        let [sx, sy] = [a.abs().max(c.abs()), b.abs().max(d.abs())];
        if sx == 0.0 || sy == 0.0 {
            return None;
        }
        let [a, b, c, d] = [a / sx, b / sy, c / sx, d / sy];
        let determinant = a * d - b * c;
        if !determinant.is_finite() || determinant == 0.0 {
            return None;
        }
        // The gradient axis is a normal to its color bands. Transform it
        // by the inverse transpose. Row scaling keeps the determinant in
        // range when the magnifications of the two axes are very different.
        let [cofactor_x, cofactor_y] = [d * ux - b * uy, a * uy - c * ux];
        let [mut nx, mut ny] = [cofactor_x / sx, cofactor_y / sy];
        let mut normal_length = nx.hypot(ny);
        let mut normal_scale = 1.0;
        if !normal_length.is_finite() || normal_length == 0.0 {
            // A subnormal row scale can make the inverse-transpose
            // unrepresentable even though its direction still fits.
            normal_scale = match (cofactor_x == 0.0, cofactor_y == 0.0) {
                (false, false) => sx.min(sy),
                (false, true) => sx,
                (true, false) => sy,
                (true, true) => return None,
            };
            nx = if cofactor_x == 0.0 {
                0.0
            } else {
                cofactor_x * (normal_scale / sx)
            };
            ny = if cofactor_y == 0.0 {
                0.0
            } else {
                cofactor_y * (normal_scale / sy)
            };
            normal_length = nx.hypot(ny);
            if normal_length == 0.0 {
                return None;
            }
        }
        let dx = (nx / normal_length) * determinant.signum();
        let dy = (ny / normal_length) * determinant.signum();
        let gain = if normal_scale == 1.0 {
            determinant.abs() / normal_length
        } else {
            let ratio = normal_scale / normal_length;
            if ratio.is_finite() {
                determinant.abs() * ratio
            } else {
                (determinant.abs() * normal_scale) / normal_length
            }
        };
        let span = length * gain;

        let view = crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let [vw, vh] = [f64::from(view.width), f64::from(view.height)];
        let [cx, cy] = [f64::from(view.x) + vw * 0.5, f64::from(view.y) + vh * 0.5];
        let [bx, by] = [f64::from(bounds.x) - cx, f64::from(bounds.y) - cy];
        let view_shift = dx.mul_add(bx, dy * by);
        let axis = Transform2D::from_coefficients([dx, 0.0, dy, 0.0, view_shift, 0.0]);
        let normal = Transform2D::from_coefficients([dx, 0.0, dy, 0.0, 0.0, 0.0]);
        let translation = normal.map_point(Point2D::new(Length(tx), Length(ty))).x.0;
        let authored_axis =
            Transform2D::from_coefficients([ux * gain, 0.0, uy * gain, 0.0, translation, 0.0]);
        let position = |offset: f64| {
            let point = Point2D::new(
                Length(delta_x.mul_add(offset, x)),
                Length(delta_y.mul_add(offset, y)),
            );
            let mapped = transform.map_point(point);
            let direct = axis.map_point(mapped).x.0;
            let roundoff = (dx * mapped.x.0).abs().max((dy * mapped.y.0).abs()) * f64::EPSILON;
            if direct.is_finite() && roundoff <= 1e-4 {
                return direct;
            }

            // A distant anchor along a color band can erase part of the
            // normal coordinate during its affine map. Project in the
            // authored space when cancellation can affect visible pixels.
            let authored = authored_axis.map_point(point).x.0 + view_shift;
            if authored.is_finite() {
                authored
            } else {
                direct
            }
        };
        let [start, end] = [position(0.0), position(1.0)];
        if !start.is_finite() || !end.is_finite() || !span.is_finite() {
            return None;
        }
        let first = stops.first()?;
        let last = stops.last()?;
        let visible = (dx.abs() * vw + dy.abs() * vh) * 0.5;
        if start > visible {
            return Some(Paint::color(color(first.color)));
        }
        if end < -visible {
            return Some(Paint::color(color(last.color)));
        }
        let center = [cx, cy];
        let direction = [dx, dy];
        if span >= 1.0 && start.abs().max(end.abs()) <= 1_000_000.0 {
            return Some(canvas_linear_paint_on_axis(
                center,
                direction,
                [start, end],
                stops
                    .iter()
                    .map(|stop| (stop.offset as f32, color(stop.color))),
            ));
        }

        // Use an interval the shader can represent. Very wide gradients only
        // need stops near the view. Very short ramps occupy part of a unit
        // interval because the shader clamps its feather to at least one.
        let [from, to] = if span < 1.0 {
            [start - 0.5, end + 0.5]
        } else {
            [-visible.max(1.0), visible.max(1.0)]
        };
        // Project each stop directly. Adding a huge span to a huge start
        // can erase the original translation when an internal stop lies
        // near the viewport.
        let stops: Vec<_> = stops
            .iter()
            .map(|stop| (position(stop.offset), color(stop.color)))
            .collect();
        let color_at = |sample: f64, from_left: bool| {
            // Keep the limit on the visible side of an edge when two stops
            // at that edge introduce a discontinuity.
            let after = stops.partition_point(|&(at, _)| at < sample || !from_left && at == sample);
            match (
                after.checked_sub(1).and_then(|i| stops.get(i)),
                stops.get(after),
            ) {
                (Some(&(left, left_color)), Some(&(right, right_color))) => {
                    let t = (sample - left) / (right - left);
                    interpolate_canvas_gradient(left_color, right_color, t, premultiplied)
                }
                (Some(&(_, color)), None) => color,
                _ => color(first.color),
            }
        };
        let interior = stops
            .iter()
            .filter(|&&(at, _)| from < at && at < to)
            .map(|&(at, color)| (((at - from) / (to - from)) as f32, color));
        let colors = std::iter::once((0.0, color_at(from, false)))
            .chain(interior)
            .chain(std::iter::once((1.0, color_at(to, true))));
        Some(canvas_linear_paint_on_axis(
            center,
            direction,
            [from, to],
            colors,
        ))
    }

    fn canvas_brush<'p>(
        &mut self,
        node: &Node,
        bounds: Rect,
        content: Rect,
        spec: &'p CanvasPaintData,
    ) -> Result<Option<(CanvasBrush<'p>, Rect)>, String> {
        if spec.mode == 8 {
            return Ok(self
                .canvas_relative_brush(node, &spec.brush, bounds, true)
                .map(|brush| (brush, content)));
        }
        let [unit, dx, dy] = canvas_path_paint_space(node);
        let authored = AuthoredCanvasPaint::for_node(node, unit);
        let paint_origin = canvas_path_paint_origin(node);
        let offset = [f64::from(bounds.x), f64::from(bounds.y)];
        let map = |[x, y]: [f64; 2]| {
            let [x, y] = authored.as_ref().map_or_else(
                || {
                    [
                        (x - paint_origin[0]).mul_add(unit, dx),
                        (y - paint_origin[1]).mul_add(unit, dy),
                    ]
                },
                |authored| authored.point(x, y),
            );
            [x + offset[0], y + offset[1]]
        };
        let anchor = [spec.x.0, spec.y.0];
        let projected = canvas_projected_paint_transform(node);
        let projected_coordinates = |transform| {
            DevicePaintCoordinates::new(
                transform,
                self.canvas.transform().0.map(f64::from),
                bounds,
                anchor,
            )
        };
        let mut origin = map(anchor);
        let [x, y] = origin.map(|position| position as f32);
        let [end_x, end_y] = map([spec.end_x.0, spec.end_y.0]).map(|position| position as f32);
        if matches!(spec.mode, 2..=5) {
            let repeat = [
                spec.mode == 3 || spec.mode == 5,
                spec.mode == 4 || spec.mode == 5,
            ];
            let nearest = spec.hatch != 0
                || matches!(
                    node.properties.get("image-rendering"),
                    Some(Value::ImageRendering(ImageRendering::Pixelated))
                );
            let source = xrack_runtime::ImageAsset::from(spec.source.clone());
            let bitmap = spec
                .pixels
                .pixel_image()
                .or_else(|| source.canvas_pixels().and_then(TextureData2D::pixel_image));
            let size = bitmap
                .as_ref()
                .map_or_else(|| source.frame(0).size(), |pixels| pixels.size());
            if size.contains(&0) {
                return Ok(None);
            }
            if let Some(transform) = projected {
                let Some(coordinates) = projected_coordinates(transform) else {
                    return Ok(None);
                };
                let pixels = match bitmap {
                    Some(pixels) => pixels,
                    None => {
                        let Some(pixels) = decode_canvas_image(&source)?.pixel_image() else {
                            return Ok(None);
                        };
                        pixels
                    }
                };
                let paint = DevicePattern::projected(coordinates, repeat, nearest);
                return Ok(Some((
                    CanvasBrush::Device(DeviceCanvasBrush::Pattern { paint, pixels }),
                    content,
                )));
            }
            if let Some(authored) = authored {
                for axis in 0..2 {
                    if repeat[axis]
                        && origin[axis].abs() / unit >= 1_000_000.0
                        && let Some(phase) =
                            authored.repeat_phase(axis, size[axis], anchor[axis], offset[axis])
                    {
                        origin[axis] = phase;
                    }
                }
            }
            if paint_origin != [0.0; 2] {
                for axis in 0..2 {
                    if repeat[axis] && origin[axis].abs() / unit >= 1_000_000.0 {
                        let period = f64::from(size[axis]);
                        // Keep the subpixel phase when subtracting a distant
                        // authoring origin from the repeating tile's anchor.
                        let phase = (anchor[axis].rem_euclid(period)
                            - paint_origin[axis].rem_euclid(period)
                            + (offset[axis] / unit).rem_euclid(period))
                        .rem_euclid(period);
                        origin[axis] = phase * unit;
                    }
                }
            }
            let view =
                crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
            let mut pattern = CanvasPattern {
                origin,
                unit,
                repeat,
                nearest,
            };
            let clip = pattern.clip(size, content);
            if clip.width <= 0.0 || clip.height <= 0.0 {
                return Ok(None);
            }
            let limit = self.device.limits().max_texture_dimension_2d;
            let device = pattern.device_sampling(self.canvas.transform());
            if device.is_none() {
                pattern.align_repeats(size, view);
            }
            if device.is_some()
                || size.into_iter().any(|side| side > limit)
                || pattern.magnified(view).contains(&true)
            {
                let pixels = match bitmap {
                    Some(pixels) => pixels,
                    None => {
                        let Some(pixels) = decode_canvas_image(&source)?.pixel_image() else {
                            return Ok(None);
                        };
                        pixels
                    }
                };
                if let Some(paint) = device {
                    return Ok(Some((
                        CanvasBrush::Device(DeviceCanvasBrush::Pattern { paint, pixels }),
                        clip,
                    )));
                }
                return self
                    .images
                    .canvas_pattern_window(&mut self.canvas, pixels, pattern, view, limit)
                    .map(|paint| paint.map(|paint| (CanvasBrush::Local(paint), clip)));
            }
            let image = if let Some(pixels) = bitmap {
                let mut flags = ImageFlags::empty();
                flags.set(ImageFlags::NEAREST, nearest);
                flags.set(ImageFlags::REPEAT_X, repeat[0]);
                flags.set(ImageFlags::REPEAT_Y, repeat[1]);
                self.images.canvas_bitmap_texture(
                    &mut self.canvas,
                    pixels,
                    xrack_layout::ImageRegion::full(size),
                    flags,
                )?
            } else {
                let Some(source) =
                    self.images
                        .canvas_pattern(&mut self.canvas, &source, repeat, nearest)?
                else {
                    return Ok(None);
                };
                source
            };
            let [x, y] = pattern.origin.map(|position| position as f32);
            let [width, height] = size.map(|edge| (f64::from(edge) * unit) as f32);
            return Ok(Some((
                CanvasBrush::Local(Paint::image(image, x, y, width, height, 0.0, 1.0)),
                clip,
            )));
        }
        let stops = match &spec.brush {
            Brush::Linear { stops, .. } | Brush::Radial { stops } => stops,
            Brush::Solid(tint) => {
                return Ok(Some((
                    CanvasBrush::Local(Paint::color(color(*tint))),
                    content,
                )));
            }
        };
        let stops = crate::gradient_stops(stops);
        if let Some(transform) = projected
            && matches!(spec.mode, 1 | 7)
        {
            let Some(coordinates) = projected_coordinates(transform) else {
                return Ok(None);
            };
            let gradient = ProjectedGradient::new(coordinates, spec, stops);
            return Ok(Some((
                CanvasBrush::Device(DeviceCanvasBrush::Gradient(gradient)),
                content,
            )));
        }
        let colors = stops
            .iter()
            .map(|stop| (stop.offset as f32, color(stop.color)));
        let paint = match spec.mode {
            1 => Paint::conic_gradient_stops_with_angle(
                x,
                y,
                (-spec.angle).rem_euclid(360.0).to_radians() as f32,
                stops
                    .iter()
                    .rev()
                    .map(|stop| ((1.0 - stop.offset) as f32, color(stop.color))),
            ),
            6 if let Some(transform) = projected => {
                return Ok(self
                    .canvas_projected_linear_brush(
                        transform,
                        bounds,
                        [anchor, [spec.end_x.0, spec.end_y.0]],
                        stops,
                        true,
                    )
                    .map(|brush| (brush, content)));
            }
            6 if (authored.is_some() || paint_origin != [0.0; 2])
                && origin[0].abs().max(origin[1].abs()) >= 1_000_000.0 =>
            {
                let dx = (spec.end_x.0 - spec.x.0) * unit;
                let dy = (spec.end_y.0 - spec.y.0) * unit;
                let span = dx.hypot(dy);
                if span.is_finite() && span > 0.0 {
                    self.canvas_distant_linear_gradient(
                        origin,
                        [dx / span, dy / span],
                        0.0,
                        span,
                        stops,
                    )
                } else {
                    Paint::linear_gradient_stops(x, y, end_x, end_y, colors)
                }
            }
            6 => Paint::linear_gradient_stops(x, y, end_x, end_y, colors),
            7 => Paint::two_point_radial_gradient_stops(
                x,
                y,
                (spec.inner_radius.0.max(0.0) * unit) as f32,
                end_x,
                end_y,
                (spec.outer_radius.0.max(0.0) * unit) as f32,
                colors,
            ),
            _ => return Ok(None),
        };
        Ok(Some((
            CanvasBrush::Local(paint.with_premultiplied_interpolation(true)),
            content,
        )))
    }
}

fn scale_canvas_text(node: &Node, bounds: Rect, unit: f64) -> Node {
    let mut text = node.clone();
    for name in [
        "font-size",
        "__canvas-text-x",
        "__canvas-text-y",
        "__canvas-text-outline-width",
        "stroke-dash-offset",
    ] {
        if let Some(Value::Length(Length(length))) = text.properties.get_mut(name) {
            *length *= unit;
        }
    }
    let dashes = match node.properties.get("stroke-dashes") {
        Some(Value::CanvasDashPattern(dashes)) => Some(
            dashes
                .iter()
                .map(|&length| (f64::from(length) * unit) as f32)
                .collect(),
        ),
        Some(Value::IntList(dashes)) => Some(
            dashes
                .iter()
                .map(|&length| (length as f64 * unit) as f32)
                .collect(),
        ),
        Some(Value::IntModel(dashes)) => Some(
            dashes
                .snapshot()
                .into_iter()
                .map(|length| (length as f64 * unit) as f32)
                .collect(),
        ),
        _ => None,
    };
    if let Some(dashes) = dashes {
        text.properties
            .insert("stroke-dashes", Value::CanvasDashPattern(dashes));
    }
    let [paint_unit, x, y] = canvas_path_paint_space(node).map(|value| value * unit);
    text.properties.insert(
        "__canvas-path-paint-space",
        xrack_runtime::Transform2D::from_coefficients([paint_unit, 0.0, 0.0, paint_unit, x, y])
            .into(),
    );
    for (name, extent) in [
        ("__canvas-brush-rect-w", bounds.width),
        ("__canvas-brush-rect-h", bounds.height),
    ] {
        text.properties
            .entry(name)
            .or_insert_with(|| f64::from(extent).into());
    }
    text
}

fn project_canvas_path(path: &Path, [a, b, c, d, tx, ty]: [f64; 6]) -> Path {
    let map = |x: f32, y: f32| {
        let [x, y] = [f64::from(x), f64::from(y)];
        (
            a.mul_add(x, c.mul_add(y, tx)) as f32,
            b.mul_add(x, d.mul_add(y, ty)) as f32,
        )
    };
    let mut projected = Path::new();
    for verb in path.verbs() {
        match verb {
            Verb::MoveTo(x, y) => {
                let (x, y) = map(x, y);
                projected.move_to(x, y);
            }
            Verb::LineTo(x, y) => {
                let (x, y) = map(x, y);
                projected.line_to(x, y);
            }
            Verb::BezierTo(x1, y1, x2, y2, x, y) => {
                let (x1, y1) = map(x1, y1);
                let (x2, y2) = map(x2, y2);
                let (x, y) = map(x, y);
                projected.bezier_to(x1, y1, x2, y2, x, y);
            }
            Verb::Close => projected.close(),
            Verb::Solid => projected.solidity(Solidity::Solid),
            Verb::Hole => projected.solidity(Solidity::Hole),
        }
    }
    for dot in path.stroke_dots() {
        let (x, y) = map(dot.position[0], dot.position[1]);
        let [dx, dy] = dot.tangent.map(f64::from);
        let tx = a.mul_add(dx, c * dy);
        let ty = b.mul_add(dx, d * dy);
        let length = tx.hypot(ty);
        if length.is_finite() && length > 0.0 {
            projected.add_stroke_dot(xrack_painter::StrokeDot {
                position: [x, y],
                tangent: [(tx / length) as f32, (ty / length) as f32],
            });
        }
    }
    projected
}

fn canvas_linear_paint_on_axis(
    [cx, cy]: [f64; 2],
    [dx, dy]: [f64; 2],
    [from, to]: [f64; 2],
    colors: impl IntoIterator<Item = (f32, xrack_painter::Color)>,
) -> Paint {
    Paint::linear_gradient_stops(
        dx.mul_add(from, cx) as f32,
        dy.mul_add(from, cy) as f32,
        dx.mul_add(to, cx) as f32,
        dy.mul_add(to, cy) as f32,
        colors,
    )
}

fn canvas_projected_paint_transform(node: &Node) -> Option<Transform2D> {
    match node.properties.get("__canvas-path-projected-paint") {
        Some(Value::Transform2D(transform)) => Some(*transform),
        _ => None,
    }
}

fn interpolate_canvas_gradient(
    left: xrack_painter::Color,
    right: xrack_painter::Color,
    fraction: f64,
    premultiplied: bool,
) -> xrack_painter::Color {
    let t = fraction as f32;
    let mix = |a: f32, b: f32| (b - a).mul_add(t, a);
    let a = mix(left.a, right.a);
    let channel = |l: f32, r: f32| {
        if !premultiplied {
            mix(l, r)
        } else if a > 0.0 {
            mix(l * left.a, r * right.a) / a
        } else {
            0.0
        }
    };
    xrack_painter::Color {
        r: channel(left.r, right.r),
        g: channel(left.g, right.g),
        b: channel(left.b, right.b),
        a,
    }
}

struct AuthoredCanvasPaint {
    transform: Transform2D,
    inverse: Transform2D,
    unit: f64,
}

impl AuthoredCanvasPaint {
    fn for_node(node: &Node, unit: f64) -> Option<Self> {
        let Value::Transform2D(transform) = node.properties.get("__canvas-path-authored-paint")?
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

fn canvas_path_paint_space(node: &Node) -> [f64; 3] {
    if let Some(Value::Transform2D(transform)) = node.properties.get("__canvas-path-paint-space") {
        let [unit, _, _, _, x, y] = transform.coefficients();
        [unit, x, y]
    } else {
        [1.0, 0.0, 0.0]
    }
}

fn canvas_path_paint_origin(node: &Node) -> [f64; 2] {
    if let Some(Value::Point2D(point)) = node.properties.get("__canvas-path-paint-origin") {
        [point.x.0, point.y.0]
    } else {
        [0.0; 2]
    }
}

fn canvas_path_paint_rect(node: &Node, bounds: Rect) -> [f64; 4] {
    let [unit, x, y] = canvas_path_paint_space(node);
    let [origin_x, origin_y] = canvas_path_paint_origin(node);
    let left = node.number("__canvas-brush-rect-x").unwrap_or(-origin_x);
    let top = node.number("__canvas-brush-rect-y").unwrap_or(-origin_y);
    let width = node
        .number("__canvas-brush-rect-w")
        .unwrap_or(f64::from(bounds.width));
    let height = node
        .number("__canvas-brush-rect-h")
        .unwrap_or(f64::from(bounds.height));
    [
        f64::from(bounds.x) + left.mul_add(unit, x),
        f64::from(bounds.y) + top.mul_add(unit, y),
        width * unit,
        height * unit,
    ]
}

fn clip_canvas_without_antialiasing(
    canvas: &mut xrack_painter::Canvas<xrack_painter::renderer::WGPURenderer>,
    path: xrack_assets::VectorPath,
    bounds: Rect,
    rule: FillRule,
) -> Result<bool, String> {
    use resvg::tiny_skia;

    let transform = canvas.transform();
    let [a, b, c, d, _, _] = transform.0;
    let (x, y) = transform.transform_point(bounds.x, bounds.y);
    let Some(path) = path.transform(tiny_skia::Transform::from_row(a, b, c, d, x, y)) else {
        return Ok(false);
    };
    let area = path.bounds();
    let left = area.left().floor().max(0.0);
    let top = area.top().floor().max(0.0);
    let width = (area.right().ceil().min(canvas.width() as f32) - left) as u32;
    let height = (area.bottom().ceil().min(canvas.height() as f32) - top) as u32;
    if width == 0 || height == 0 {
        return Ok(false);
    }
    if u64::from(width) * u64::from(height) > crate::MAX_RENDER_PIXELS {
        return Err("Canvas clip exceeds the raster budget".into());
    }
    let mut mask = tiny_skia::Mask::new(width, height).ok_or("cannot allocate Canvas clip")?;
    mask.fill_path(
        &path,
        if rule == FillRule::EvenOdd {
            tiny_skia::FillRule::EvenOdd
        } else {
            tiny_skia::FillRule::Winding
        },
        false,
        tiny_skia::Transform::from_translate(-left, -top),
    );

    // The upstream clip API smooths arbitrary paths. Represent the hard mask
    // with pixel-aligned spans, which have no fractional boundary coverage.
    let mut clip = Path::new();
    let mut nonempty = false;
    for (y, row) in mask.data().chunks_exact(width as usize).enumerate() {
        let mut start = 0;
        for (x, alpha) in row.iter().copied().chain([0]).enumerate() {
            if alpha == 0 {
                if x > start {
                    clip.rect(left + start as f32, top + y as f32, (x - start) as f32, 1.0);
                    nonempty = true;
                }
                start = x + 1;
            }
        }
    }
    if nonempty {
        canvas.reset_transform();
        canvas.clip_path(&clip, FillRule::NonZero);
        canvas.set_transform(&transform);
    }
    Ok(nonempty)
}

fn canvas_pixel_source(node: &Node) -> Option<(Arc<xrack_runtime::scene3d::MeshImage>, [u32; 2])> {
    let Value::TextureData2D(data) = node.properties.get("__canvas-pixels")? else {
        return None;
    };
    let source = ["__canvas-pixels-x", "__canvas-pixels-y"]
        .map(|name| node.int(name).unwrap_or_default() as u32);
    Some((data.pixel_image()?, source))
}

// Keep the command's geometry and layout, replacing only its source paint.
// Images use the same destination placement as their normal sampling path.
fn canvas_coverage(node: &Node) -> Node {
    canvas_geometry_paint(node, xrack_runtime::Color(0xffff_ffff))
}

fn canvas_geometry_paint(node: &Node, tint: xrack_runtime::Color) -> Node {
    let mut coverage = node.clone();
    for child in &mut coverage.children {
        *child = canvas_geometry_paint(child, tint);
    }
    if node.kind == ItemKind::Image {
        coverage
            .properties
            .insert("__canvas-image-coverage", true.into());
        return coverage;
    }
    for property in [
        "background",
        "border-color",
        "__canvas-rect-border",
        "color",
        "fill",
        "stroke",
        "__canvas-text-outline",
        "__canvas-rect-border",
    ] {
        if node.properties.contains_key(property) {
            coverage.properties.insert(property, tint.into());
        }
    }
    for (brush, solid) in [
        (
            "__canvas-fill-paint",
            if node.boolean("__canvas-text", false) {
                "color"
            } else {
                "fill"
            },
        ),
        (
            "__canvas-stroke-paint",
            if node.boolean("__canvas-text", false) {
                "__canvas-text-outline"
            } else {
                "stroke"
            },
        ),
    ] {
        if coverage.properties.remove(brush).is_some() {
            coverage.properties.insert(solid, tint.into());
        }
    }
    if node.kind == ItemKind::Path
        && !node.properties.contains_key("__canvas-rect-border-path")
        && !node.properties.contains_key("__canvas-projected-fill")
        && !node.properties.contains_key("__canvas-projected-stroke")
    {
        // The paint data was the reason for the leaf effect. Let the solid
        // mask use the caller's blend instead of opening another effect.
        coverage.properties.remove("__canvas-effect");
    }
    coverage
}

fn canvas_solid_alpha(node: &Node) -> Option<f32> {
    if let [child] = node.children.as_slice() {
        if node.opacity() != 1.0 {
            return None;
        }
        return canvas_solid_alpha(child);
    }
    if node.boolean("__canvas-text", false) {
        let (paint, color_name) = if node
            .length("__canvas-text-outline-width")
            .is_some_and(|width| width > 0.0)
        {
            if node.properties.contains_key("color")
                || node.properties.contains_key("__canvas-fill-paint")
            {
                return None;
            }
            ("__canvas-stroke-paint", "__canvas-text-outline")
        } else {
            ("__canvas-fill-paint", "color")
        };
        let tint = match node.properties.get(paint) {
            Some(Value::CanvasPaint(spec)) if spec.mode == 8 => match spec.brush {
                Brush::Solid(tint) => tint,
                _ => return None,
            },
            Some(_) => return None,
            None => node.color(color_name)?,
        };
        return Some(color(tint).a);
    }
    if node.properties.contains_key("__canvas-fill-paint")
        || node.properties.contains_key("__canvas-stroke-paint")
        || node.properties.contains_key("__canvas-rect-border-path")
        || node.properties.contains_key("__canvas-projected-stroke")
    {
        return None;
    }
    let property = match node.kind {
        ItemKind::Path if node.boolean("__canvas-path", false) => {
            if node
                .length("stroke-width")
                .is_some_and(|stroke| stroke > 0.0)
            {
                if node.properties.contains_key("fill") {
                    return None;
                }
                "stroke"
            } else {
                "fill"
            }
        }
        ItemKind::Rectangle if node.length("border-width").unwrap_or_default() == 0.0 => {
            "background"
        }
        _ => return None,
    };
    node.color(property).map(|tint| color(tint).a)
}

fn opaque_canvas_blend(blend: i64) -> (BlendFactor, BlendFactor) {
    match blend {
        2 => (BlendFactor::DstAlpha, BlendFactor::OneMinusSrcAlpha),
        3 => (BlendFactor::OneMinusDstAlpha, BlendFactor::OneMinusSrcAlpha),
        _ => (BlendFactor::OneMinusDstAlpha, BlendFactor::One),
    }
}

// Fill and stroke are successive paint operations. Each pass blends with
// the destination left by the preceding pass.
fn split_canvas_paints(node: &Node) -> Option<[Node; 2]> {
    let paints = if node.boolean("__canvas-text", false) {
        Some((
            "color",
            "__canvas-text-outline",
            "__canvas-text-outline-width",
        ))
    } else if node.kind == ItemKind::Path && node.boolean("__canvas-path", false) {
        if node.properties.contains_key("__canvas-rect-border-path") {
            Some(("fill", "__canvas-rect-border", "__canvas-rect-border-path"))
        } else if node.properties.contains_key("__canvas-projected-stroke") {
            Some(("fill", "stroke", "__canvas-projected-stroke"))
        } else {
            Some(("fill", "stroke", "stroke-width"))
        }
    } else if node.kind == ItemKind::Rectangle && node.children.is_empty() {
        Some(("background", "border-color", "border-width"))
    } else {
        None
    };
    if let Some((fill_color, stroke_color, stroke_geometry)) = paints
        && (node.properties.contains_key(fill_color)
            || node.properties.contains_key("__canvas-fill-paint"))
        && node.properties.contains_key(stroke_geometry)
    {
        let mut fill = node.clone();
        fill.properties.remove(stroke_color);
        fill.properties.remove(stroke_geometry);
        fill.properties.remove("__canvas-stroke-paint");
        let mut stroke = node.clone();
        stroke.properties.remove(fill_color);
        stroke.properties.remove("__canvas-fill-paint");
        return Some([fill, stroke]);
    }
    let [child] = node.children.as_slice() else {
        return None;
    };
    let children = split_canvas_paints(child)?;
    Some(children.map(|child| {
        let mut pass = node.clone();
        pass.children[0] = child;
        pass
    }))
}

fn canvas_shadow_primitive<'a>(
    effect: &'a Node,
    layout: &'a LayoutNode,
) -> Option<(
    &'a Node,
    &'a LayoutNode,
    xrack_layout::Transform2D<xrack_layout::LayoutSpace, xrack_layout::LayoutSpace>,
)> {
    let ([first], [layout]) = (effect.children.as_slice(), layout.children.as_slice()) else {
        return None;
    };
    if !first.boolean("__canvas-command-state", false) {
        return Some((first, layout, xrack_layout::Transform2D::IDENTITY));
    }
    let ([primitive], [child]) = (first.children.as_slice(), layout.children.as_slice()) else {
        return None;
    };
    Some((primitive, child, layout.local_transform()))
}

fn solid_canvas_rectangle(
    effect: &Node,
    layout: &LayoutNode,
) -> Option<(Rect, xrack_runtime::Color)> {
    let ([node], [layout]) = (effect.children.as_slice(), layout.children.as_slice()) else {
        return None;
    };
    solid_rectangle_color(node, layout).map(|fill| (layout.bounds, fill))
}

fn solid_rectangle_color(node: &Node, layout: &LayoutNode) -> Option<xrack_runtime::Color> {
    if node.kind != ItemKind::Rectangle
        || !node.children.is_empty()
        || !layout.local_transform().is_identity()
        || node.length("border-width").unwrap_or_default() != 0.0
        || node.length("border-radius").unwrap_or_default() != 0.0
    {
        return None;
    }
    node.color("background")
}

fn composite(blend: i64) -> CompositeOperation {
    match blend {
        2 => CompositeOperation::SourceIn,
        3 => CompositeOperation::SourceOut,
        4 => CompositeOperation::Atop,
        5 => CompositeOperation::DestinationOver,
        6 => CompositeOperation::DestinationIn,
        7 => CompositeOperation::DestinationOut,
        8 => CompositeOperation::DestinationAtop,
        9 => CompositeOperation::Lighter,
        10 => CompositeOperation::Copy,
        11 => CompositeOperation::Xor,
        _ => CompositeOperation::SourceOver,
    }
}

fn blend_mode(blend: i64) -> Option<BlendMode> {
    Some(match blend {
        12 => BlendMode::Multiply,
        13 => BlendMode::Screen,
        14 => BlendMode::Overlay,
        15 => BlendMode::Darken,
        16 => BlendMode::Lighten,
        17 => BlendMode::ColorDodge,
        18 => BlendMode::ColorBurn,
        19 => BlendMode::HardLight,
        20 => BlendMode::SoftLight,
        21 => BlendMode::Difference,
        22 => BlendMode::Exclusion,
        _ => return None,
    })
}

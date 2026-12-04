//! Materialize Canvas commands without constructing a DSL repeat scope per primitive.

use super::canvas_path::{
    CanvasRectangle, ProjectedCanvasDash, ProjectedCanvasLine, ProjectedCanvasPath,
    ProjectedCanvasPen, canvas_line_origin, canvas_line_path, canvas_path_for_drawing,
    canvas_path_origin, canvas_rebased_path_for_drawing, canvas_straight_path,
    projected_inset_border,
};
use crate::{
    Brush, Color, ImageFit, ImageRendering, ItemKind, LayoutDirection, Length, Node, Point2D,
    Transform2D, Value, VecModel,
};

use std::{
    any::Any,
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    rc::{Rc, Weak},
};

#[doc(hidden)]
pub fn canvas_next_frame_handle() -> i64 {
    crate::component::dynamic_children::new_component_handle()
}

thread_local! {
    static CANVAS_FRAME_CUTOFF: Cell<i64> = const { Cell::new(i64::MAX) };
}

#[doc(hidden)]
pub fn canvas_frame_delivery_cutoff() -> i64 {
    CANVAS_FRAME_CUTOFF.get()
}

pub(crate) struct CanvasFrameDeliveryScope(i64);

impl CanvasFrameDeliveryScope {
    pub(crate) fn enter(cutoff: i64) -> Self {
        Self(CANVAS_FRAME_CUTOFF.replace(cutoff))
    }
}

impl Drop for CanvasFrameDeliveryScope {
    fn drop(&mut self) {
        CANVAS_FRAME_CUTOFF.set(self.0);
    }
}

#[doc(hidden)]
pub fn canvas_frame_timestamp_millis() -> i64 {
    let elapsed = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

/// Canvas text is laid out on a single line, including text with line breaks.
#[doc(hidden)]
pub fn canvas_text_single_line(text: &str) -> Cow<'_, str> {
    if !text.contains(['\n', '\r', '\u{0085}', '\u{2028}', '\u{2029}']) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .filter_map(|character| match character {
                '\n' | '\r' | '\u{2028}' | '\u{2029}' => None,
                '\u{0085}' => Some(' '),
                other => Some(other),
            })
            .collect(),
    )
}

/// The font configuration of the window dispatching a Canvas callback.
#[doc(hidden)]
pub trait CanvasTextProvider {
    fn text_width(
        &self,
        text: &str,
        font: &crate::Font,
        small_caps: bool,
        oblique: bool,
    ) -> Result<Length, String>;
    fn text_outline(
        &self,
        text: &str,
        font: &crate::Font,
        small_caps: bool,
        oblique: bool,
    ) -> Result<String, String>;
}

thread_local! {
    static CANVAS_TEXT: RefCell<Option<Rc<dyn CanvasTextProvider>>> = const { RefCell::new(None) };
}

#[doc(hidden)]
pub struct CanvasTextScope(Option<Rc<dyn CanvasTextProvider>>);

impl CanvasTextScope {
    pub fn enter(provider: impl CanvasTextProvider + 'static) -> Self {
        Self(CANVAS_TEXT.replace(Some(Rc::new(provider))))
    }
}

impl Drop for CanvasTextScope {
    fn drop(&mut self) {
        CANVAS_TEXT.replace(self.0.take());
    }
}

#[doc(hidden)]
pub fn canvas_text_width(text: &str, font: &crate::Font) -> Length {
    canvas_text_width_with_small_caps(text, font, false)
}

#[doc(hidden)]
pub fn canvas_text_width_with_small_caps(
    text: &str,
    font: &crate::Font,
    small_caps: bool,
) -> Length {
    canvas_text_width_styled(text, font, small_caps, false)
}

#[doc(hidden)]
pub fn canvas_text_width_styled(
    text: &str,
    font: &crate::Font,
    small_caps: bool,
    oblique: bool,
) -> Length {
    CANVAS_TEXT
        .with_borrow(|provider| provider.clone())
        .and_then(|provider| provider.text_width(text, font, small_caps, oblique).ok())
        .unwrap_or_default()
}

#[doc(hidden)]
pub fn canvas_text_outline(text: &str, font: &crate::Font) -> String {
    canvas_text_outline_with_small_caps(text, font, false)
}

#[doc(hidden)]
pub fn canvas_text_outline_with_small_caps(
    text: &str,
    font: &crate::Font,
    small_caps: bool,
) -> String {
    canvas_text_outline_styled(text, font, small_caps, false)
}

#[doc(hidden)]
pub fn canvas_text_outline_styled(
    text: &str,
    font: &crate::Font,
    small_caps: bool,
    oblique: bool,
) -> String {
    CANVAS_TEXT
        .with_borrow(|provider| provider.clone())
        .and_then(|provider| provider.text_outline(text, font, small_caps, oblique).ok())
        .unwrap_or_default()
}

#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CanvasPixelCoordinates {
    Content,
    Viewport,
    DeviceViewport,
}

type CanvasPixelReader = dyn Fn(
    &Node,
    &[Node],
    [i64; 2],
    [u32; 2],
    CanvasPixelCoordinates,
) -> Result<crate::TextureData2D, String>;

#[doc(hidden)]
pub enum CanvasExportTarget<'a> {
    DataUrl(&'a str),
    File { path: &'a str, size: [i64; 2] },
}

type CanvasExporter = dyn Fn(&Node, &[Node], CanvasExportTarget<'_>) -> Result<String, String>;
type CanvasImageDecoder = fn(&crate::ImageAsset) -> Result<crate::TextureData2D, String>;
type CanvasViewportPinner = dyn Fn(u64, u64, Weak<dyn Any>);
type CanvasViewportLayout = dyn Fn(&Node, Option<[f32; 2]>) -> Option<[f32; 2]>;

#[derive(Clone, Default)]
struct CanvasPixelContext {
    read: Option<Rc<CanvasPixelReader>>,
    export: Option<Rc<CanvasExporter>>,
    decode: Option<CanvasImageDecoder>,
    pin_viewport: Option<Rc<CanvasViewportPinner>>,
    layout: Option<Rc<CanvasViewportLayout>>,
}

thread_local! {
    static CANVAS_PIXELS: RefCell<CanvasPixelContext> = const {
        RefCell::new(CanvasPixelContext { read: None, export: None, decode: None, pin_viewport: None, layout: None })
    };
}

/// Provides synchronous Canvas pixel operations within a window callback.
#[doc(hidden)]
pub struct CanvasPixelScope(CanvasPixelContext);

impl CanvasPixelScope {
    pub fn enter(decode: CanvasImageDecoder) -> Self {
        Self(CANVAS_PIXELS.replace(CanvasPixelContext {
            read: None,
            export: None,
            decode: Some(decode),
            pin_viewport: None,
            layout: None,
        }))
    }

    pub fn with_reader(
        self,
        read: impl Fn(
            &Node,
            &[Node],
            [i64; 2],
            [u32; 2],
            CanvasPixelCoordinates,
        ) -> Result<crate::TextureData2D, String>
        + 'static,
    ) -> Self {
        CANVAS_PIXELS.with_borrow_mut(|context| context.read = Some(Rc::new(read)));
        self
    }

    pub fn with_exporter(
        self,
        export: impl Fn(&Node, &[Node], CanvasExportTarget<'_>) -> Result<String, String> + 'static,
    ) -> Self {
        CANVAS_PIXELS.with_borrow_mut(|context| context.export = Some(Rc::new(export)));
        self
    }

    pub fn with_viewport_pinner(self, pin: impl Fn(u64, u64, Weak<dyn Any>) + 'static) -> Self {
        CANVAS_PIXELS.with_borrow_mut(|context| context.pin_viewport = Some(Rc::new(pin)));
        self
    }

    pub fn with_viewport_layout(
        self,
        layout: impl Fn(&Node, Option<[f32; 2]>) -> Option<[f32; 2]> + 'static,
    ) -> Self {
        CANVAS_PIXELS.with_borrow_mut(|context| context.layout = Some(Rc::new(layout)));
        self
    }

    pub fn for_viewport_pinning(pin: impl Fn(u64, u64, Weak<dyn Any>) + 'static) -> Self {
        Self(CANVAS_PIXELS.with_borrow_mut(|context| {
            let previous = context.clone();
            context.pin_viewport = Some(Rc::new(pin));
            previous
        }))
    }
}

impl Drop for CanvasPixelScope {
    fn drop(&mut self) {
        CANVAS_PIXELS.replace(std::mem::take(&mut self.0));
    }
}

#[doc(hidden)]
pub fn canvas_image_data(image: crate::ImageAsset) -> crate::TextureData2D {
    let Some(decode) = CANVAS_PIXELS.with_borrow(|context| context.decode) else {
        return crate::TextureData2D::default();
    };
    decode(&image).unwrap_or_else(|error| {
        tracing::debug!(%error, "Canvas image data decoding failed");
        crate::TextureData2D::default()
    })
}

// QImage::copy truncates the normalized floating-point source rectangle.
fn put_image_axis(mut origin: f64, mut extent: f64, limit: i64) -> Option<[usize; 2]> {
    if !origin.is_finite() || !extent.is_finite() {
        return None;
    }
    if extent < 0.0 {
        origin += extent;
        extent = -extent;
    }
    if origin < 0.0 {
        extent += origin;
        origin = 0.0;
    }
    extent = extent.min(limit as f64 - origin);
    (extent > 0.0).then(|| [origin as usize, extent as usize])
}

#[doc(hidden)]
pub fn canvas_put_image_region(
    source: &crate::TextureData2D,
    [x, y, width, height]: [f64; 4],
) -> crate::TextureData2D {
    use crate::TextureData2D;
    let Some([x, width]) = put_image_axis(x, width, source.width()) else {
        return TextureData2D::default();
    };
    let Some([y, height]) = put_image_axis(y, height, source.height()) else {
        return TextureData2D::default();
    };
    if (width == 0 && height == 0)
        || (x == 0 && y == 0 && [width as i64, height as i64] == [source.width(), source.height()])
    {
        return source.clone();
    }
    if width == 0 || height == 0 {
        return TextureData2D::default();
    }

    // Qt crops the pixel array before enqueueing the image, then reuses the
    // same source rectangle when replaying the draw. Keep transparent padding
    // from the second crop so compositing modes such as Copy can clear it.
    let len = width * height * 4;
    let mut rgba = Vec::new();
    if rgba.try_reserve_exact(len).is_err() {
        return TextureData2D::default();
    }
    rgba.resize(len, 0);
    let copied_width = width.saturating_sub(x) * 4;
    let copied_height = height.saturating_sub(y);
    if copied_width > 0 && copied_height > 0 {
        let start = x * 2 * 4;
        let rows = source
            .rgba()
            .chunks_exact(source.width() as usize * 4)
            .skip(y * 2);
        for (source, destination) in rows
            .zip(rgba.chunks_exact_mut(width * 4))
            .take(copied_height)
        {
            destination[..copied_width].copy_from_slice(&source[start..start + copied_width]);
        }
    }
    TextureData2D::from_rgba8(width as i64, height as i64, rgba)
}

#[doc(hidden)]
pub fn canvas_read_pixels<T: Clone + 'static>(
    source: CanvasSnapshotSource<T>,
    sources: impl IntoIterator<Item = CanvasSnapshotSource<T>>,
    rect: [i64; 4],
    content_coordinates: bool,
    read: impl Fn(&T) -> Option<CanvasCommandData>,
) -> crate::TextureData2D {
    let coordinates = if content_coordinates {
        CanvasPixelCoordinates::Content
    } else {
        CanvasPixelCoordinates::Viewport
    };
    canvas_read_region(source, sources, rect, coordinates, read)
}

#[doc(hidden)]
pub fn canvas_read_viewport_pixels<T: Clone + 'static>(
    source: CanvasSnapshotSource<T>,
    sources: impl IntoIterator<Item = CanvasSnapshotSource<T>>,
    rect: [i64; 4],
    read: impl Fn(&T) -> Option<CanvasCommandData>,
) -> crate::TextureData2D {
    canvas_read_region(
        source,
        sources,
        rect,
        CanvasPixelCoordinates::DeviceViewport,
        read,
    )
}

fn canvas_read_region<T: Clone + 'static>(
    source: CanvasSnapshotSource<T>,
    sources: impl IntoIterator<Item = CanvasSnapshotSource<T>>,
    [x, y, width, height]: [i64; 4],
    coordinates: CanvasPixelCoordinates,
    read: impl Fn(&T) -> Option<CanvasCommandData>,
) -> crate::TextureData2D {
    let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
        return crate::TextureData2D::default();
    };
    let size = [width, height];
    let whole_viewport = coordinates != CanvasPixelCoordinates::Content && size == [0, 0];
    if !whole_viewport && !crate::TextureData2D::accepts_size(size) {
        return crate::TextureData2D::default();
    }
    let (Some(provider), layout) =
        CANVAS_PIXELS.with_borrow(|context| (context.read.clone(), context.layout.clone()))
    else {
        return crate::TextureData2D::default();
    };
    let drawing = source.into_node(false, &read, layout.as_deref());
    let sources = sources
        .into_iter()
        .map(|source| source.into_node(true, &read, layout.as_deref()))
        .collect::<Vec<_>>();
    provider(&drawing, &sources, [x, y], size, coordinates).unwrap_or_else(|error| {
        tracing::debug!(%error, "Canvas pixel readback failed");
        crate::TextureData2D::default()
    })
}

#[doc(hidden)]
pub fn canvas_export<T: Clone + 'static>(
    source: CanvasSnapshotSource<T>,
    sources: impl IntoIterator<Item = CanvasSnapshotSource<T>>,
    target: CanvasExportTarget<'_>,
    read: impl Fn(&T) -> Option<CanvasCommandData>,
) -> Option<String> {
    let (exporter, layout) =
        CANVAS_PIXELS.with_borrow(|context| (context.export.clone(), context.layout.clone()));
    let exporter = exporter?;
    let drawing = source.into_node(false, &read, layout.as_deref());
    let sources = sources
        .into_iter()
        .map(|source| source.into_node(true, &read, layout.as_deref()))
        .collect::<Vec<_>>();
    exporter(&drawing, &sources, target)
        .map_err(|error| {
            tracing::debug!(%error, "Canvas export failed");
        })
        .ok()
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CanvasRenderStrategy {
    #[default]
    Immediate,
    Threaded,
    Cooperative,
}

/// Resolve an image URL for both Canvas model lookup and the image loader.
#[doc(hidden)]
pub fn canvas_image_url(directory: &str, source: &str) -> String {
    if source.is_empty()
        || source
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
    {
        return source.to_owned();
    }
    let supplied_base = url::Url::parse(directory)
        .ok()
        .filter(|base| !base.cannot_be_a_base());
    #[cfg(not(target_arch = "wasm32"))]
    if std::path::Path::new(source).is_absolute()
        && supplied_base
            .as_ref()
            .is_none_or(|base| base.scheme() == "file")
        && let Ok(file) = url::Url::from_file_path(source)
    {
        return url::Url::parse(file.as_str()).unwrap_or(file).into();
    }
    let resolved = url::Url::parse(source).ok().or_else(|| {
        let mut base = supplied_base.or_else(|| canvas_image_base(directory))?;
        if !base.path().ends_with('/') {
            base.path_segments_mut().ok()?.push("");
        }
        base.join(source).ok()
    });
    resolved.map_or_else(
        || source.to_owned(),
        |mut url| {
            if url.scheme() == "image"
                && let Some(host) = url.host_str()
                && host.bytes().any(|byte| byte.is_ascii_uppercase())
            {
                let host = host.to_ascii_lowercase();
                let _ = url.set_host(Some(&host));
            }
            normalize_url_escapes(url.as_str())
        },
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn canvas_image_base(directory: &str) -> Option<url::Url> {
    let directory = if directory.is_empty() { "." } else { directory };
    let path = std::path::absolute(directory).ok()?;
    url::Url::from_directory_path(path).ok()
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn canvas_image_base(directory: &str) -> Option<url::Url> {
    let location = js_sys::Reflect::get(&js_sys::global(), &"location".into()).ok()?;
    let href = js_sys::Reflect::get(&location, &"href".into())
        .ok()?
        .as_string()?;
    let parent = url::Url::parse(&href).ok()?.join("./").ok()?;
    parent.join(directory).ok()
}

#[cfg(all(target_arch = "wasm32", not(target_os = "unknown")))]
fn canvas_image_base(_: &str) -> Option<url::Url> {
    None
}

fn normalize_url_escapes(mut value: &str) -> String {
    use std::fmt::Write as _;
    let mut normalized = String::with_capacity(value.len());
    while let Some(index) = value.find('%') {
        normalized.push_str(&value[..index]);
        let escape = value
            .get(index + 1..index + 3)
            .filter(|hex| hex.as_bytes().iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escape {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                normalized.push(char::from(byte));
            } else {
                let _ = write!(normalized, "%{byte:02X}");
            }
            value = &value[index + 3..];
        } else {
            normalized.push('%');
            value = &value[index + 1..];
        }
    }
    normalized.push_str(value);
    normalized
}

#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub fn canvas_image_file_path(source: &str) -> Result<std::path::PathBuf, String> {
    url::Url::parse(source)
        .map_err(|error| error.to_string())?
        .to_file_path()
        .map_err(|()| "expected a local file URL".into())
}

/// Restore the source directory from a bundled runfile or a source path.
#[doc(hidden)]
pub fn canvas_source_directory(source: &str, absolute: &str) -> String {
    let source = std::path::Path::new(source);
    if source.is_relative()
        && let Some(directory) = std::env::var_os("RUNFILES_DIR")
    {
        let candidate = std::path::Path::new(&directory).join("_main").join(source);
        if candidate.exists()
            && let Some(parent) = candidate.parent()
        {
            return parent.to_string_lossy().into_owned();
        }
    }
    std::path::Path::new(absolute)
        .parent()
        .and_then(std::path::Path::to_str)
        .unwrap_or_default()
        .to_owned()
}

/// Delivers render results to the component that published the current Canvas scene.
#[doc(hidden)]
#[derive(Clone)]
pub struct CanvasFrameRegistration {
    painted: i64,
    request: i64,
    availability_delivered: std::cell::Cell<bool>,
    render_strategy: std::cell::Cell<CanvasRenderStrategy>,
    consumed_paint: std::cell::Cell<bool>,
    last_paint: RefCell<Option<CanvasPaintStamp>>,
    consumed_request: std::cell::Cell<bool>,
    image_requests: Vec<CanvasImageRequest>,
    consumed_images: RefCell<BTreeSet<i64>>,
    notify: Rc<dyn Fn(CanvasFrameResult) -> bool>,
    drawing: Option<Node>,
    sources: Vec<Node>,
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanvasImageRequest {
    pub id: i64,
    pub source: String,
    pub size: [i64; 2],
}

#[doc(hidden)]
#[derive(Clone)]
pub struct CanvasPresentation {
    pub scale: f32,
    pub item_size: [f32; 2],
    pub viewport_size: [f64; 2],
    pub text: Option<(Rc<()>, LayoutDirection)>,
}

impl PartialEq for CanvasPresentation {
    fn eq(&self, other: &Self) -> bool {
        self.scale == other.scale
            && self.item_size == other.item_size
            && self.viewport_size == other.viewport_size
            && match (&self.text, &other.text) {
                (Some((font, direction)), Some((other_font, other_direction))) => {
                    Rc::ptr_eq(font, other_font) && direction == other_direction
                }
                (None, None) => true,
                _ => false,
            }
    }
}

#[derive(Clone, PartialEq)]
struct CanvasPaintStamp {
    presentation: Option<CanvasPresentation>,
    model: i64,
    revision: i64,
    viewport: [u64; 7],
    no_antialias: bool,
    background: Option<Value>,
    textures: Vec<Option<(u64, u64)>>,
}

#[doc(hidden)]
pub struct CanvasFrameResult {
    pub id: i64,
    pub pixels: crate::TextureData2D,
    pub data_url: String,
    pub width: Length,
    pub error: String,
    pub image: crate::Image,
}

impl CanvasFrameResult {
    pub fn new(id: i64) -> Self {
        Self {
            id,
            pixels: Default::default(),
            data_url: String::new(),
            width: Length(0.0),
            error: String::new(),
            image: Default::default(),
        }
    }
}

impl CanvasFrameRegistration {
    pub fn new(node: &Node, notify: impl Fn(CanvasFrameResult) -> bool + 'static) -> Option<Self> {
        let painted = node.int("canvas-paint-serial").unwrap_or_default();
        let request = node.int("canvas-request-id").unwrap_or_default();
        Some(Self {
            painted,
            request,
            availability_delivered: Default::default(),
            render_strategy: Default::default(),
            consumed_paint: Default::default(),
            last_paint: Default::default(),
            consumed_request: Default::default(),
            image_requests: Vec::new(),
            consumed_images: Default::default(),
            notify: Rc::new(notify),
            drawing: None,
            sources: Vec::new(),
        })
    }

    pub fn awaiting_availability(&self) -> bool {
        !self.availability_delivered.get()
    }

    pub fn notify_available(&self, node: &Node) -> bool {
        // Zero is the painted signal and positive IDs are jobs and image loads.
        let mut ready = CanvasFrameResult::new(-1);
        // The DSL carries this identity with detached viewport readbacks.
        if let Some(owner) = node.mounted_item() {
            ready.data_url = owner.id().raw().to_string();
        }
        !self.availability_delivered.replace(true) && self.deliver(ready)
    }

    pub fn notify_render_strategy(&self, strategy: CanvasRenderStrategy) -> bool {
        if self.render_strategy.replace(strategy) == strategy {
            return false;
        }
        let event = match strategy {
            CanvasRenderStrategy::Immediate => -2,
            CanvasRenderStrategy::Threaded => -3,
            CanvasRenderStrategy::Cooperative => -4,
        };
        self.deliver(CanvasFrameResult::new(event))
    }

    pub fn pending_paint(&self) -> bool {
        self.painted != 0 && !self.consumed_paint.get()
    }

    #[doc(hidden)]
    pub fn invalidate_paint(&self) {
        // Rendering a restored viewport is a new presentation even when the
        // commands and dimensions match the last nonempty frame.
        self.last_paint.replace(None);
    }

    pub fn take_painted(
        &self,
        node: &Node,
        textures: Vec<Option<(u64, u64)>>,
        presentation: Option<CanvasPresentation>,
    ) -> bool {
        let explicit = self.painted != 0 && !self.consumed_paint.replace(true);
        let [width, height] = presentation.as_ref().map_or_else(
            || canvas_logical_viewport_size(node),
            |presentation| presentation.viewport_size,
        );
        let length = |key| canvas_logical_length(node, key).unwrap_or_default();
        let stamp = CanvasPaintStamp {
            presentation,
            model: node.int("__canvas-model").unwrap_or_default(),
            revision: node.int("__canvas-version").unwrap_or_default(),
            viewport: [
                width,
                height,
                length("canvas-content-w"),
                length("canvas-content-h"),
                length("canvas-offset-x"),
                length("canvas-offset-y"),
                length("border-radius"),
            ]
            .map(f64::to_bits),
            no_antialias: node.boolean("canvas-no-antialias", false),
            background: node.properties.get("background").cloned(),
            textures,
        };
        let mut previous = self.last_paint.borrow_mut();
        let changed = previous.as_ref() != Some(&stamp);
        if changed {
            *previous = Some(stamp);
        }
        explicit || changed
    }

    pub fn take_request(&self) -> Option<i64> {
        (self.request != 0 && !self.consumed_request.replace(true)).then_some(self.request)
    }

    pub fn pending_request(&self) -> Option<i64> {
        (self.request != 0 && !self.consumed_request.get()).then_some(self.request)
    }

    pub fn add_image_request(&mut self, request: CanvasImageRequest) {
        if request.id != 0 {
            self.image_requests.push(request);
        }
    }

    pub fn pending_images(&self) -> impl Iterator<Item = &CanvasImageRequest> {
        self.image_requests
            .iter()
            .filter(|request| !self.consumed_images.borrow().contains(&request.id))
    }

    pub fn finish_image(&self, result: CanvasFrameResult) -> bool {
        self.consumed_images.borrow_mut().insert(result.id);
        self.deliver(result)
    }

    pub fn deliver(&self, result: CanvasFrameResult) -> bool {
        (self.notify)(result)
    }

    pub fn needs_drawing(node: &Node) -> bool {
        matches!(node.int("canvas-request-kind"), Some(1 | 2 | 4 | 6 | 7 | 9))
    }

    pub fn set_drawing<T: Clone + 'static>(
        &mut self,
        node: &Node,
        commands: &VecModel<T>,
        read: impl Fn(&T) -> Option<CanvasCommandData>,
    ) {
        let mut drawing = Node::new(ItemKind::Rectangle, None);
        let [width, height] = ["canvas-request-content-w", "canvas-request-content-h"]
            .map(|name| canvas_logical_length(node, name).unwrap_or_default());
        size(&mut drawing, 0.0, 0.0, width, height);
        drawing
            .properties
            .insert("canvas-content-w", Length(width).into());
        drawing
            .properties
            .insert("canvas-content-h", Length(height).into());
        drawing.properties.insert("clip", true.into());
        for (source, target) in [
            ("canvas-request-background", "background"),
            ("canvas-request-radius", "border-radius"),
            ("canvas-request-no-antialias", "canvas-no-antialias"),
        ] {
            if let Some(value) = node.properties.get(source) {
                drawing.properties.insert(target, value.clone());
            }
        }
        append_canvas_commands(&mut drawing, commands, read);
        self.drawing = Some(drawing);
    }

    pub fn drawing(&self) -> Option<&Node> {
        self.drawing.as_ref()
    }

    pub fn add_source<T: Clone + 'static>(
        &mut self,
        source: CanvasSnapshotSource<T>,
        read: impl Fn(&T) -> Option<CanvasCommandData>,
    ) {
        self.sources.push(source.into_frozen_texture(read));
    }

    pub fn sources(&self) -> &[Node] {
        &self.sources
    }

    pub(crate) fn retain_progress(&self, before: &Self) {
        self.availability_delivered
            .set(before.availability_delivered.get());
        self.render_strategy.set(before.render_strategy.get());
        self.last_paint.replace(before.last_paint.borrow().clone());
        if self.painted == before.painted {
            self.consumed_paint.set(before.consumed_paint.get());
        }
        if self.request == before.request {
            self.consumed_request.set(before.consumed_request.get());
        }
        let consumed = before.consumed_images.borrow();
        self.consumed_images.replace(
            self.image_requests
                .iter()
                .filter_map(|request| consumed.contains(&request.id).then_some(request.id))
                .collect(),
        );
    }
}

#[doc(hidden)]
pub struct CanvasSnapshotSource<T> {
    pub name: String,
    pub resource_directory: String,
    pub viewport_id: String,
    pub width: Length,
    pub height: Length,
    pub item_bounds: Option<([Length; 2], bool)>,
    pub viewport_follows_layout: [bool; 2],
    pub content_follows_layout: [bool; 2],
    pub content_width: Length,
    pub content_height: Length,
    pub view_x: Length,
    pub view_y: Length,
    pub background: Brush,
    pub border_radius: Length,
    pub no_antialias: bool,
    pub commands: VecModel<T>,
}

#[doc(hidden)]
pub fn canvas_viewport_is_outside(viewport: [f64; 2], content: [f64; 2], origin: [f64; 2]) -> bool {
    let [w, h] = viewport;
    let [width, height] = content;
    let [x, y] = origin;
    w > 0.0
        && h > 0.0
        && viewport != content
        && (x >= width || y >= height || x + w <= 0.0 || y + h <= 0.0)
}

#[doc(hidden)]
pub fn canvas_snapshot_source_item_size<T: 'static>(source: CanvasSnapshotSource<T>) -> Point2D {
    let Some(([width, height], _)) = source.item_bounds else {
        return Point2D::new(source.width, source.height);
    };
    let Some(layout) = CANVAS_PIXELS.with_borrow(|context| context.layout.clone()) else {
        return Point2D::new(width, height);
    };
    let mut drawing = Node::new(ItemKind::Rectangle, None);
    size(&mut drawing, 0.0, 0.0, source.width.0, source.height.0);
    drawing
        .properties
        .insert("__canvas-viewport-id", source.viewport_id.into());
    drawing.properties.insert(
        "__canvas-model",
        (source.commands.edit_stamp().0 as i64).into(),
    );
    layout(&drawing, Some([width.0 as f32, height.0 as f32]))
        .map(|[w, h]| {
            Point2D::new(
                canvas_measured_length(width, w),
                canvas_measured_length(height, h),
            )
        })
        .unwrap_or(Point2D::new(width, height))
}

fn canvas_measured_length(authored: Length, measured: f32) -> Length {
    // Preserve the original precision for device-pixel rounding.
    if authored.0 as f32 == measured {
        authored
    } else {
        Length(f64::from(measured))
    }
}

#[doc(hidden)]
pub fn canvas_pin_source_viewport<T: 'static>(source: CanvasSnapshotSource<T>) -> bool {
    let Ok(owner) = source.viewport_id.parse() else {
        return false;
    };
    if !canvas_viewport_is_outside(
        [source.width.0, source.height.0],
        [source.content_width.0, source.content_height.0],
        [source.view_x.0, source.view_y.0],
    ) {
        return false;
    }
    let Some(pin) = CANVAS_PIXELS.with_borrow(|context| context.pin_viewport.clone()) else {
        return false;
    };
    pin(
        owner,
        source.commands.edit_stamp().0,
        source.commands.weak_storage(),
    );
    true
}

impl<T: Clone + 'static> CanvasSnapshotSource<T> {
    fn into_frozen_texture(self, read: impl Fn(&T) -> Option<CanvasCommandData>) -> Node {
        let mut node = self.into_node(true, read, None);
        node.properties
            .insert("__canvas-queued-source", true.into());
        node
    }

    fn into_node(
        mut self,
        as_texture: bool,
        read: impl Fn(&T) -> Option<CanvasCommandData>,
        layout: Option<&CanvasViewportLayout>,
    ) -> Node {
        let mut node = Node::new(ItemKind::Rectangle, None);
        size(&mut node, 0.0, 0.0, self.width.0, self.height.0);
        node.properties
            .insert("canvas-resource-directory", self.resource_directory.into());
        if !self.viewport_id.is_empty() {
            node.properties
                .insert("__canvas-viewport-id", self.viewport_id.into());
        }
        if (self.viewport_follows_layout.contains(&true)
            || self.content_follows_layout.contains(&true))
            && let Some(layout) = layout
        {
            node.properties.insert(
                "__canvas-model",
                (self.commands.edit_stamp().0 as i64).into(),
            );
            if let Some(item) = layout(&node, None) {
                let resolved =
                    |axis: usize, authored: Length| canvas_measured_length(authored, item[axis]);
                let (size_before_layout, clip) = self
                    .item_bounds
                    .unwrap_or(([self.width, self.height], true));
                for (axis, side) in [&mut self.width, &mut self.height].into_iter().enumerate() {
                    if self.viewport_follows_layout[axis] {
                        *side = resolved(axis, *side);
                    }
                }
                for (axis, side) in [&mut self.content_width, &mut self.content_height]
                    .into_iter()
                    .enumerate()
                {
                    if self.content_follows_layout[axis] {
                        *side = resolved(axis, *side);
                    }
                }
                let item = std::array::from_fn(|axis| resolved(axis, size_before_layout[axis]));
                self.item_bounds = Some((item, clip));
                node.properties.insert("canvas-item-w", item[0].into());
                node.properties.insert("canvas-item-h", item[1].into());
                size(&mut node, 0.0, 0.0, self.width.0, self.height.0);
            }
        }
        if as_texture {
            node.properties.insert("texture-source", self.name.into());
            node.properties.insert("texture-only", true.into());
        } else {
            node.properties
                .insert("__canvas-snapshot-source", true.into());
        }
        node.properties.insert("background", self.background.into());
        node.properties
            .insert("border-radius", self.border_radius.into());
        node.properties.insert("clip", true.into());
        if self.no_antialias {
            node.properties.insert("canvas-no-antialias", true.into());
        }
        for (name, value) in [
            ("canvas-content-w", self.content_width),
            ("canvas-content-h", self.content_height),
            ("canvas-offset-x", self.view_x),
            ("canvas-offset-y", self.view_y),
        ] {
            node.properties.insert(name, value.into());
        }
        append_canvas_commands(&mut node, &self.commands, read);
        if let Some(([width, height], clip)) = self
            .item_bounds
            .filter(|(size, _)| size.iter().all(|side| side.0.is_finite() && side.0 >= 0.0))
        {
            if [width, height] != [self.width, self.height] {
                for (name, value) in [
                    ("width", width),
                    ("height", height),
                    ("canvas-view-w", self.width),
                    ("canvas-view-h", self.height),
                    ("canvas-viewport-w", self.width),
                    ("canvas-viewport-h", self.height),
                ] {
                    node.properties.insert(name, value.into());
                }
            }
            node.properties.insert("clip", clip.into());
        }
        node
    }
}

impl std::fmt::Debug for CanvasFrameRegistration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanvasFrameRegistration")
            .field("painted", &self.painted)
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

impl PartialEq for CanvasFrameRegistration {
    fn eq(&self, other: &Self) -> bool {
        self.painted == other.painted
            && self.request == other.request
            && self.image_requests == other.image_requests
    }
}

const RETAINED_CANVASES: usize = 8;
const RETAINED_ROWS: usize = 4096;

struct CachedRow {
    key: crate::RowKey,
    snapshot: Weak<dyn Any>,
    inputs: CanvasCommandInputs,
    node: Node,
    command: Option<Rc<CanvasCommandData>>,
}

struct CachedCanvas {
    key: ((u64, Option<u64>), [u64; 2], [u64; 2], bool),
    rows: Vec<Option<CachedRow>>,
}

thread_local! {
    static CANVAS_ROWS: RefCell<VecDeque<CachedCanvas>> = const { RefCell::new(VecDeque::new()) };
}

#[derive(Clone)]
struct CanvasModelRead {
    stamp: (u64, u64),
    current: Rc<dyn Fn() -> bool>,
}

/// The nested lists read to construct an immutable Canvas command.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct CanvasCommandInputs(Vec<CanvasModelRead>);

impl CanvasCommandInputs {
    pub fn track<T: 'static>(&mut self, model: &VecModel<T>) {
        let stamp = model.contents_stamp();
        self.0.push(CanvasModelRead {
            stamp,
            current: Rc::from(model.remember_revision(stamp.1)),
        });
    }

    fn current(&self) -> bool {
        self.0.iter().all(|input| (input.current)())
    }

    fn add_edits_to(&self, version: &mut DefaultHasher) {
        for input in &self.0 {
            // An unedited nested list is already covered by the row snapshot.
            if input.stamp.1 != 0 {
                input.stamp.hash(version);
            }
        }
    }
}

/// A fully styled command from a verified Canvas model.
#[doc(hidden)]
#[derive(Clone)]
pub struct CanvasCommandData {
    pub inputs: CanvasCommandInputs,
    pub shape: usize,
    pub x: Length,
    pub y: Length,
    pub width: Length,
    pub height: Length,
    pub end_x: Length,
    pub end_y: Length,
    pub radius: Length,
    pub fill: Brush,
    pub fill_paint: Option<Box<CanvasPaintData>>,
    pub stroke_paint: Option<Box<CanvasPaintData>>,
    pub stroke: Brush,
    pub stroke_width: Length,
    pub line_cap: usize,
    pub line_join: usize,
    pub miter_limit: f64,
    pub dashes: VecModel<i64>,
    pub dash_lengths: Vec<f64>,
    pub dash_offset: Length,
    pub even_odd: bool,
    pub path: String,
    pub path_in_canvas_space: bool,
    pub text: String,
    pub text_color: Color,
    pub font_size: Length,
    pub font_family: String,
    pub font_weight: i64,
    pub font_italic: bool,
    pub font_small_caps: bool,
    pub font_oblique: bool,
    pub text_outline_color: Color,
    pub text_align: usize,
    pub text_baseline: usize,
    pub source: Value,
    pub natural_image_size: bool,
    pub texture_input: String,
    pub pixel_data: crate::TextureData2D,
    pub pixel_region: bool,
    pub source_region: [i64; 4],
    pub source_sample: Option<[f64; 4]>,
    pub sampling: ImageRendering,
    pub transform: Transform2D,
    pub opacity: f64,
    pub clip: Option<[Length; 4]>,
    pub clip_paths: VecModel<String>,
    pub blend: usize,
    pub shadow_color: Color,
    pub shadow_blur: Length,
    pub shadow_x: Length,
    pub shadow_y: Length,
}

#[doc(hidden)]
pub fn canvas_viewport_size(node: &Node) -> [f32; 2] {
    [
        ("canvas-viewport-w", "width"),
        ("canvas-viewport-h", "height"),
    ]
    .map(|(resolved, requested)| {
        node.length(resolved)
            .or_else(|| node.length(requested))
            .unwrap_or_default()
    })
}

#[doc(hidden)]
pub fn canvas_viewport_override(node: &Node) -> [Option<f32>; 2] {
    ["canvas-view-w", "canvas-view-h"].map(|axis| {
        node.length(axis)
            .filter(|&size| size.is_finite() && size >= 0.0)
    })
}

#[doc(hidden)]
pub fn canvas_drawing_start(node: &Node) -> Option<usize> {
    let index = usize::try_from(node.int("__canvas-drawing-start")?).ok()?;
    Some(index.min(node.children.len()))
}

/// Canvas content lengths are intentionally read before they enter layout's f32 coordinates.
#[doc(hidden)]
pub fn canvas_logical_length(node: &Node, name: &str) -> Option<f64> {
    match node.properties.get(name) {
        Some(Value::Length(Length(value))) if value.is_finite() => Some(*value),
        _ => None,
    }
}

/// The requested viewport size in logical coordinates, before layout narrowing.
#[doc(hidden)]
pub fn canvas_logical_viewport_size(node: &Node) -> [f64; 2] {
    [
        ("canvas-viewport-w", "width"),
        ("canvas-viewport-h", "height"),
    ]
    .map(|(resolved, requested)| {
        canvas_logical_length(node, resolved)
            .or_else(|| canvas_logical_length(node, requested))
            .unwrap_or_default()
    })
}

const CANVAS_REBASE_THRESHOLD: i64 = 1_000_000;
const CANVAS_ORIGIN_STEP: i64 = 65_536;

fn canvas_raster_origin(view: [f64; 2]) -> [f64; 2] {
    view.map(|axis| {
        if axis > CANVAS_REBASE_THRESHOLD as f64 {
            let step = CANVAS_ORIGIN_STEP as f64;
            (axis / step).floor() * step
        } else {
            0.0
        }
    })
}

#[derive(Clone, Copy)]
struct CanvasPlacement {
    viewport: [f64; 2],
    content: [f64; 2],
    view: [f64; 2],
    origin: [f64; 2],
}

impl CanvasPlacement {
    fn for_node(node: &Node) -> Self {
        let viewport = canvas_logical_viewport_size(node);
        let [width, height] = viewport;
        let content = [
            canvas_logical_length(node, "canvas-content-w")
                .unwrap_or(width)
                .max(0.0),
            canvas_logical_length(node, "canvas-content-h")
                .unwrap_or(height)
                .max(0.0),
        ];
        let view = if content != viewport {
            ["canvas-offset-x", "canvas-offset-y"]
                .map(|name| canvas_logical_length(node, name).unwrap_or_default())
        } else {
            [0.0; 2]
        };
        Self {
            viewport,
            content,
            view,
            origin: canvas_raster_origin(view),
        }
    }

    fn extent(self) -> [f64; 2] {
        [
            (self.content[0] - self.origin[0]).max(0.0),
            (self.content[1] - self.origin[1]).max(0.0),
        ]
    }

    fn render(
        self,
        key: crate::RowKey,
        mut command: CanvasCommandData,
        no_antialias: bool,
    ) -> Node {
        let rebased = self.origin != [0.0; 2];
        if rebased {
            command.rebase(self.origin);
        }
        // Relative brushes still use the full authored content size.
        let [width, height] = self.content;
        let mut node = command.render(width, height, no_antialias, rebased);
        node.row_key = Some(key);
        node.into_shared()
    }
}

#[derive(Clone)]
pub(crate) struct CanvasReplay(Rc<[(crate::RowKey, Rc<CanvasCommandData>)]>);

impl std::fmt::Debug for CanvasReplay {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CanvasReplay")
            .field("commands", &self.0.len())
            .finish()
    }
}

impl PartialEq for CanvasReplay {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
            || self.0.len() == other.0.len()
                && self
                    .0
                    .iter()
                    .zip(other.0.iter())
                    .all(|((key, command), (other_key, other))| {
                        key == other_key && Rc::ptr_eq(command, other)
                    })
    }
}

/// Rebuild a detached content crop near the requested logical position.
/// The recorded rows are immutable even if live Canvas models have changed.
#[doc(hidden)]
pub fn rebase_canvas_content(node: &mut Node, crop: [i64; 2]) -> Option<([i64; 2], [f64; 2])> {
    let replay = node.metadata.canvas_replay.clone()?;
    let mut placement = CanvasPlacement::for_node(node);
    let base = crop.map(|axis| {
        if axis >= CANVAS_REBASE_THRESHOLD {
            axis / CANVAS_ORIGIN_STEP * CANVAS_ORIGIN_STEP
        } else {
            0
        }
    });
    let origin = base.map(|axis| axis as f64);
    let extent = [
        (placement.content[0] - origin[0]).max(0.0),
        (placement.content[1] - origin[1]).max(0.0),
    ];
    let start = canvas_drawing_start(node)?;
    if placement.origin == origin
        && let [content] = &mut node.children[start..]
        && content.boolean("__canvas-content", false)
    {
        content.properties.insert("x", Length(0.0).into());
        content.properties.insert("y", Length(0.0).into());
        return Some((base, extent));
    }
    placement.origin = origin;
    placement.view = origin;
    let no_antialias = node.boolean("canvas-no-antialias", false);
    let children = replay
        .0
        .iter()
        .map(|(key, command)| placement.render(*key, command.as_ref().clone(), no_antialias))
        .collect();
    node.children.truncate(start);
    append_canvas_drawing(node, placement, children);
    Some((base, extent))
}

#[doc(hidden)]
pub fn append_canvas_commands<T: Clone + 'static>(
    destination: &mut Node,
    commands: &VecModel<T>,
    read: impl Fn(&T) -> Option<CanvasCommandData>,
) {
    let (model, revision) = commands.edit_stamp();
    destination
        .properties
        .insert("__canvas-model", (model as i64).into());
    let mut paint_version = DefaultHasher::new();
    revision.hash(&mut paint_version);
    let placement = CanvasPlacement::for_node(destination);
    let keep_replay = placement
        .content
        .iter()
        .any(|size| *size > CANVAS_REBASE_THRESHOLD as f64);
    let no_antialias = destination.boolean("canvas-no-antialias", false);
    let count = commands.len();
    let mut children = Vec::with_capacity(count);
    let mut replay = keep_replay.then(|| Vec::with_capacity(count));
    let build = |key, row: &T| {
        let mut command = read(row)?;
        let inputs = std::mem::take(&mut command.inputs);
        let replay = keep_replay.then(|| {
            // Retain sampled lists, rather than live handles into the component.
            command.dashes = VecModel::from(command.dashes.snapshot());
            command.clip_paths = VecModel::from(command.clip_paths.snapshot());
            Rc::new(command.clone())
        });
        let node = placement.render(key, command, no_antialias);
        Some((node, inputs, replay))
    };
    if count > RETAINED_ROWS {
        commands.visit_row_data(count, |_, key, row| {
            if let Some((node, inputs, command)) = build(key, row) {
                inputs.add_edits_to(&mut paint_version);
                children.push(node);
                if let Some((replay, command)) = replay.as_mut().zip(command) {
                    replay.push((key, command));
                }
            }
        });
    } else {
        let key = (
            commands.row_cache_identity(),
            placement.content.map(f64::to_bits),
            placement.origin.map(f64::to_bits),
            no_antialias,
        );
        CANVAS_ROWS.with_borrow_mut(|cache| {
            let mut canvas = cache
                .iter()
                .position(|canvas| canvas.key == key)
                .and_then(|index| cache.remove(index))
                .unwrap_or_else(|| CachedCanvas {
                    key,
                    rows: Vec::new(),
                });
            canvas.rows.resize_with(count, || None);
            commands.visit_row_snapshots(|index, key, snapshot| {
                let source: Rc<dyn Any> = snapshot.clone();
                let snapshot_ref = Rc::downgrade(&source);
                let slot = &mut canvas.rows[index];
                if let Some(previous) = slot
                    && previous.key == key
                    && previous.snapshot.ptr_eq(&snapshot_ref)
                    && previous.inputs.current()
                {
                    previous.inputs.add_edits_to(&mut paint_version);
                    children.push(previous.node.clone());
                    if let Some((replay, command)) = replay.as_mut().zip(previous.command.as_ref())
                    {
                        replay.push((key, command.clone()));
                    }
                    return;
                }
                *slot = build(key, &snapshot).map(|(node, inputs, command)| {
                    inputs.add_edits_to(&mut paint_version);
                    children.push(node.clone());
                    if let Some((replay, command)) = replay.as_mut().zip(command.as_ref()) {
                        replay.push((key, command.clone()));
                    }
                    CachedRow {
                        key,
                        snapshot: snapshot_ref,
                        inputs,
                        node,
                        command,
                    }
                });
            });
            cache.truncate(RETAINED_CANVASES - 1);
            cache.push_front(canvas);
        });
    }
    destination
        .properties
        .insert("__canvas-version", (paint_version.finish() as i64).into());
    if keep_replay || destination.metadata.canvas_replay.is_some() {
        Rc::make_mut(&mut destination.data_mut().metadata).canvas_replay =
            replay.map(|commands| CanvasReplay(commands.into()));
    }
    append_canvas_drawing(destination, placement, children);
}

fn append_canvas_drawing(destination: &mut Node, placement: CanvasPlacement, children: Vec<Node>) {
    let [x, y] = placement.view;
    let [origin_x, origin_y] = placement.origin;
    let [width, height] = placement.content;
    let [viewport_width, viewport_height] = placement.viewport;
    let viewport_extends_outside_content =
        x < 0.0 || y < 0.0 || x + viewport_width > width || y + viewport_height > height;
    let square_tile = destination.length("canvas-tile-size").unwrap_or_default();
    let tile = ["canvas-tile-width", "canvas-tile-height"]
        .map(|axis| destination.length(axis).unwrap_or(square_tile));
    let tiled = tile.iter().all(|edge| edge.is_finite() && *edge >= 1.0);
    let threaded = destination.boolean("canvas-threaded", false);
    let cooperative = destination.boolean("canvas-cooperative", false);
    let isolate = children.iter().any(|node| {
        node.int("__canvas-blend").is_some() || node.properties.contains_key("__canvas-pixels")
    });
    // Authored children keep the indices used by compiled input routes.
    let drawing_start = destination.children.len();
    if isolate
        || threaded
        || cooperative
        || tiled
        || x != 0.0
        || y != 0.0
        || placement.content != placement.viewport
        || canvas_viewport_override(destination)
            .iter()
            .any(Option::is_some)
    {
        let mut layer = Node::new(ItemKind::Rectangle, None);
        let [width, height] = placement.extent();
        size(&mut layer, origin_x - x, origin_y - y, width, height);
        layer.properties.insert("__canvas-content", true.into());
        if placement.origin != [0.0; 2] {
            layer
                .properties
                .insert("__canvas-origin-x", Length(origin_x).into());
            layer
                .properties
                .insert("__canvas-origin-y", Length(origin_y).into());
        }
        if viewport_extends_outside_content {
            layer.properties.insert("clip", true.into());
        }
        if isolate {
            layer.properties.insert("__canvas-effect", true.into());
            layer.properties.insert("__canvas-layer", true.into());
        }
        if tiled {
            layer.properties.insert("__canvas-effect", true.into());
            for (axis, edge) in ["__canvas-tile-width", "__canvas-tile-height"]
                .into_iter()
                .zip(tile)
            {
                layer
                    .properties
                    .insert(axis, Length(f64::from(edge)).into());
            }
        }
        if threaded || cooperative {
            layer.properties.insert("__canvas-effect", true.into());
            let strategy = if threaded {
                "__canvas-threaded"
            } else {
                "__canvas-cooperative"
            };
            layer.properties.insert(strategy, true.into());
            if let Some(owner) = destination.mounted_item() {
                layer
                    .properties
                    .insert("__canvas-owner", (owner.id().raw() as i64).into());
            }
        }
        layer.children = children;
        destination.children.push(layer);
    } else {
        destination.children.extend(children);
    }
    destination
        .properties
        .insert("__canvas-drawing-start", (drawing_start as i64).into());
}

fn size(node: &mut Node, x: f64, y: f64, width: f64, height: f64) {
    if [x, y, width, height]
        .into_iter()
        .any(|value| value.abs() > 1_000_000.0)
    {
        node.properties.insert("__canvas-layout", true.into());
    }
    for (property, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
        node.properties.insert(property, Length(value).into());
    }
}

#[derive(Default)]
struct CanvasPathSpace {
    paint: Transform2D,
    authored_paint: Option<Transform2D>,
    paint_origin: Option<Point2D>,
    rectangle_brush: Option<[f64; 4]>,
    inset_border: Option<(String, Brush)>,
}

#[derive(Clone, Copy)]
enum CanvasCommandOutline {
    Rectangle(CanvasRectangle),
    Ellipse(CanvasRectangle),
    Line([Point2D; 2]),
}

impl CanvasCommandOutline {
    fn path(self, origin: Point2D, unit: f64, radius: f64, inset: bool) -> String {
        match self {
            Self::Rectangle(bounds) => bounds.path(origin, unit, radius, inset),
            Self::Ellipse(bounds) => bounds.inscribed_ellipse_path(origin, unit),
            Self::Line(endpoints) => canvas_line_path(endpoints, origin, unit),
        }
    }

    fn path_for_drawing(self, origin: Point2D, unit: f64, draw_transform: Transform2D) -> String {
        let path = self.path(origin, unit, 0.0, false);
        if matches!(self, Self::Ellipse(_)) && draw_transform != Transform2D::IDENTITY {
            canvas_path_for_drawing(&path, draw_transform)
        } else {
            path
        }
    }

    fn raster_origin(self, transform: Transform2D) -> Option<Point2D> {
        match self {
            Self::Rectangle(bounds) | Self::Ellipse(bounds) => bounds.raster_origin(transform),
            Self::Line(endpoints) => canvas_line_origin(endpoints, transform),
        }
    }
}

enum CanvasStrokeProjection {
    Solid(String),
    Deferred(Box<ProjectedCanvasDash>),
    Outline(Value),
    InsetBorder(String),
}

impl CanvasCommandData {
    fn rebase(&mut self, [x, y]: [f64; 2]) {
        let shift = Transform2D::translation(Length(-x), Length(-y));
        if self.shape == 6 {
            // Pixel writes ignore the current transform.
            self.x.0 -= x;
            self.y.0 -= y;
        } else {
            self.transform = self.transform.then(shift);
            if self.path_in_canvas_space {
                self.path = crate::canvas_transform_path(&self.path, shift);
            }
        }
        if let Some(clip) = &mut self.clip {
            clip[0].0 -= x;
            clip[1].0 -= y;
        }
        if !self.clip_paths.is_empty() {
            self.clip_paths = VecModel::from(
                self.clip_paths
                    .snapshot()
                    .into_iter()
                    .filter_map(|path| {
                        let flag = path.get(..1)?;
                        let commands = crate::canvas_transform_path(path.get(1..)?, shift);
                        Some(format!("{flag}{commands}"))
                    })
                    .collect::<Vec<_>>(),
            );
        }
    }

    fn render(mut self, width: f64, height: f64, no_antialias: bool, rebased: bool) -> Node {
        if self.shape == 5 && self.natural_image_size {
            let [width, height] = match &self.source {
                Value::Image(image) => image.size(),
                Value::ImageAsset(image) => image.size(),
                _ => [0, 0],
            };
            if width == 0 || height == 0 {
                return Node::hidden();
            }
            self.width = Length(f64::from(width));
            self.height = Length(f64::from(height));
        }
        if self.blend == 23 && !matches!(self.shape, 5..=7) {
            // Clear erases the coverage of the geometry. Use opaque ink for
            // both fill and stroke, preserving their original shape and clip.
            let coverage = Color(0xffffffff);
            self.fill = Brush::Solid(coverage);
            self.stroke = Brush::Solid(coverage);
            self.text_color = coverage;
            self.text_outline_color = coverage;
            self.fill_paint = None;
            self.stroke_paint = None;
            self.opacity = 1.0;
        }
        for paint in self.fill_paint.iter_mut().chain(&mut self.stroke_paint) {
            paint.prepare_hatch();
        }
        if self.shape == 6 {
            let mut node = Node::new(ItemKind::Rectangle, None);
            if let Some(pixels) = self.pixel_data.pixel_image() {
                let [w, h] = pixels.size();
                let [x, y, width, height] = if self.pixel_region {
                    self.source_region
                } else {
                    [0, 0, i64::from(w), i64::from(h)]
                };
                let x2 = x.saturating_add(width);
                let y2 = y.saturating_add(height);
                let left = x.min(x2).clamp(0, i64::from(w));
                let top = y.min(y2).clamp(0, i64::from(h));
                let right = x.max(x2).clamp(0, i64::from(w));
                let bottom = y.max(y2).clamp(0, i64::from(h));
                if left < right && top < bottom {
                    size(
                        &mut node,
                        self.x.0 + left as f64,
                        self.y.0 + top as f64,
                        (right - left) as f64,
                        (bottom - top) as f64,
                    );
                    node.properties.insert("__canvas-effect", true.into());
                    node.properties
                        .insert("__canvas-pixels", self.pixel_data.into());
                    node.properties.insert("__canvas-pixels-x", left.into());
                    node.properties.insert("__canvas-pixels-y", top.into());
                    if let Some([x, y, width, height]) = self.clip {
                        for (name, value) in [
                            ("__canvas-clip-x", Length(x.0 - self.x.0 - left as f64)),
                            ("__canvas-clip-y", Length(y.0 - self.y.0 - top as f64)),
                            ("__canvas-clip-w", width),
                            ("__canvas-clip-h", height),
                        ] {
                            node.properties.insert(name, value.into());
                        }
                    }
                }
            }
            return node;
        }
        let blend = self.blend;
        if blend == 24 {
            return Node::hidden();
        }
        let mut clips = self.clip_paths.snapshot();
        if (no_antialias || matches!(self.shape, 4 | 9))
            && let Some([x, y, w, h]) = self.clip.take()
        {
            // Keep a text command's authored clip distinct from a tile's
            // scissor. Hard clips also use the same geometry as path clips.
            let rectangle = CanvasRectangle::new(x.0, y.0, w.0.max(0.0), h.0.max(0.0));
            clips.push(format!(
                "0{}",
                rectangle.path(Point2D::default(), 1.0, 0.0, false)
            ));
        }
        let shadow_offset = (self.shadow_color.0 & 0xff != 0)
            .then(|| {
                self.transform
                    .map_vector(crate::Vector2D::new(self.shadow_x, self.shadow_y))
            })
            .filter(|offset| self.shadow_blur.0 != 0.0 || offset.x.0 != 0.0 || offset.y.0 != 0.0);
        // Apply global opacity on each paint pass, including in a
        // combined command whose fill and stroke overlap.
        let paint_opacity = blend <= 1 && matches!(self.shape, 0..=4 | 8 | 9) && self.opacity < 1.0;
        if blend <= 1 && clips.is_empty() && shadow_offset.is_none() && !paint_opacity {
            return self.render_with_state(width, height, false, no_antialias, rebased);
        }
        let local_blend = matches!(blend, 2 | 3 | 6 | 8 | 10 | 23);
        let primitive_blend = (12..=22).contains(&blend);
        let mut effect = Node::new(ItemKind::Rectangle, None);
        size(&mut effect, 0.0, 0.0, width, height);
        effect.properties.insert("__canvas-effect", true.into());
        if no_antialias {
            effect
                .properties
                .insert("__canvas-no-antialias", true.into());
        }
        if let Some(rect) = self.clip.take() {
            for (name, value) in [
                "__canvas-clip-x",
                "__canvas-clip-y",
                "__canvas-clip-w",
                "__canvas-clip-h",
            ]
            .into_iter()
            .zip(rect)
            {
                effect.properties.insert(name, value.into());
            }
        }
        if blend > 1 {
            effect
                .properties
                .insert("__canvas-blend", (blend as i64).into());
            if local_blend {
                // These operators change the destination even where source alpha is
                // zero. Draw the geometry directly to keep pixels outside it intact.
                effect
                    .properties
                    .insert("__canvas-local-blend", true.into());
            }
        }
        if local_blend || primitive_blend || shadow_offset.is_some() || paint_opacity {
            effect
                .properties
                .insert("__canvas-paint-alpha", self.opacity.into());
            self.opacity = 1.0;
        }
        if !clips.is_empty() {
            effect
                .properties
                .insert("__canvas-clips", Value::StringList(clips));
        }
        if let Some(offset) = shadow_offset {
            let blur = self.shadow_blur;
            let [a, b, c, d, _, _] = self.transform.coefficients();
            let [x0, y0, x1, y1] = [a, b, c, d].map(|axis| axis.abs() * blur.0.max(0.0));
            let blur_extent = (x0 + x1).max(y0 + y1).min(f64::MAX);
            if blur.0 > 0.0 {
                // Geometry can be rebased or projected into canvas space.
                // Keep the transform that still defines the authored blur.
                effect.properties.insert(
                    "__canvas-shadow-transform",
                    Transform2D::from_coefficients([a, b, c, d, 0.0, 0.0]).into(),
                );
            }
            effect
                .properties
                .insert("__canvas-shadow-color", self.shadow_color.into());
            effect
                .properties
                .insert("__canvas-shadow-blur", blur.into());
            effect
                .properties
                .insert("__canvas-shadow-padding", Length(blur_extent).into());
            effect
                .properties
                .insert("__canvas-shadow-local-x", self.shadow_x.into());
            effect
                .properties
                .insert("__canvas-shadow-local-y", self.shadow_y.into());
            effect
                .properties
                .insert("__canvas-shadow-x", offset.x.into());
            effect
                .properties
                .insert("__canvas-shadow-y", offset.y.into());
        }
        effect.children.push(self.render_with_state(
            width,
            height,
            local_blend || primitive_blend || shadow_offset.is_some(),
            no_antialias,
            rebased,
        ));
        effect
    }

    fn rectangle(&self) -> CanvasRectangle {
        CanvasRectangle::new(self.x.0, self.y.0, self.width.0, self.height.0)
    }

    fn command_outline(&self) -> Option<CanvasCommandOutline> {
        match self.shape {
            0 => Some(CanvasCommandOutline::Rectangle(self.rectangle())),
            1 if self.width.0 > 0.0 && self.height.0 > 0.0 => {
                Some(CanvasCommandOutline::Ellipse(self.rectangle()))
            }
            2 => Some(CanvasCommandOutline::Line([
                Point2D::new(self.x, self.y),
                Point2D::new(self.end_x, self.end_y),
            ])),
            _ => None,
        }
    }

    fn uses_inset_rectangle(&self) -> bool {
        self.shape == 0
            && self.dashes.is_empty()
            && self.dash_lengths.is_empty()
            && self.line_join == 0
            && self.miter_limit == 10.0
            && self.fill_paint.is_none()
            && self.stroke_paint.is_none()
    }

    fn path_raster_unit(&self) -> f64 {
        let [a, b, c, d, _, _] = self.transform.coefficients();
        let determinant = (a * d - b * c).abs();
        let largest_axis = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        let paints = self.fill_paint.iter().chain(&self.stroke_paint);
        let has_pattern = paints.clone().any(|paint| matches!(paint.mode, 2..=5));
        let has_gradient = paints
            .clone()
            .any(|paint| !matches!(paint.brush, Brush::Solid(_)))
            || !matches!(self.fill, Brush::Solid(_))
            || !matches!(self.stroke, Brush::Solid(_));
        if largest_axis > 1024.0 {
            // Large scales amplify the rounding incurred when adding local
            // path coordinates to the layout origin. Use larger local units.
            if has_pattern || has_gradient {
                // Leave the renderer an invertible paint matrix, including
                // when only one axis is strongly magnified.
                largest_axis.min(determinant.sqrt() * 256.0).max(1.0)
            } else {
                largest_axis
            }
        } else if (has_gradient || has_pattern) && 0.0 < determinant && determinant < 1e-6 {
            determinant.sqrt()
        } else {
            1.0
        }
    }

    fn has_usable_path_transform(&self, unit: f64) -> bool {
        let [a, b, c, d, _, _] = self.transform.coefficients();
        let [a, b, c, d] = [a, b, c, d].map(|value| f64::from((value / unit) as f32));
        let determinant = a * d - b * c;
        let largest_axis = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        // A common raster unit can make the determinant finite while one
        // axis still loses the pen width at the precision of the other.
        determinant.is_finite()
            && determinant.abs() >= 1e-6 * (largest_axis * largest_axis).max(1.0)
    }

    fn project_stroke_with_unusable_transform(&mut self) -> Option<CanvasStrokeProjection> {
        if !matches!(self.shape, 0..=3 | 8)
            || self.stroke_width.0 <= 0.0
            || !self.stroke_width.0.is_finite()
            || !can_project_path_paint(self.stroke_paint.as_deref())
            || self.has_usable_path_transform(self.path_raster_unit())
        {
            return None;
        }
        let primitive = self.command_outline();
        let points = match primitive {
            Some(CanvasCommandOutline::Line(points)) => Some(points),
            None if matches!(self.shape, 3 | 8) => canvas_straight_path(&self.path),
            _ => None,
        };
        let dash = if self.dash_lengths.is_empty() {
            self.dashes
                .snapshot()
                .into_iter()
                .map(|length| length as f64)
                .collect()
        } else {
            self.dash_lengths.clone()
        };
        let dashed = dash
            .iter()
            .all(|length| length.is_finite() && *length >= 0.0)
            && dash.iter().any(|&length| length > 0.0);
        let projected = if let Some(points) = points {
            let line = ProjectedCanvasLine::new(
                points,
                self.stroke_width.0,
                self.line_cap,
                self.transform,
                self.path_in_canvas_space,
            )?;
            if dashed {
                CanvasStrokeProjection::Deferred(Box::new(line.dashed(dash, self.dash_offset.0)))
            } else {
                CanvasStrokeProjection::Solid(line.solid_outline())
            }
        } else {
            let has_fill = self.shape != 8;
            if self.has_usable_path_transform(self.stabilized_path_unit())
                || (has_fill && !can_project_path_paint(self.fill_paint.as_deref()))
            {
                return None;
            }
            if let Some(CanvasCommandOutline::Rectangle(rectangle)) = primitive
                && self.uses_inset_rectangle()
            {
                return self.project_inset_rectangle(rectangle);
            }
            let (source, transform, path_in_canvas_space) = if let Some(primitive) = primitive {
                // Build relative to the primitive's origin so a remote
                // authored position cannot swallow a small edge or radius.
                let origin = Point2D::new(self.x, self.y);
                let source = primitive.path(origin, 1.0, self.radius.0, false);
                let transform = Transform2D::translation(origin.x, origin.y).then(self.transform);
                (Cow::Owned(source), transform, false)
            } else if matches!(self.shape, 3 | 8) {
                (
                    Cow::Borrowed(self.path.as_str()),
                    self.transform,
                    self.path_in_canvas_space,
                )
            } else {
                return None;
            };
            let pen = ProjectedCanvasPen::new(
                self.stroke_width.0,
                self.line_cap,
                transform,
                path_in_canvas_space,
            )?;
            let path = ProjectedCanvasPath::new(&source, pen, self.line_join, self.miter_limit)?;
            let pattern = if dashed { dash } else { Vec::new() };
            let outline = Box::new(path.deferred(pattern, self.dash_offset.0));
            if has_fill {
                let fill = if path_in_canvas_space {
                    source.into_owned()
                } else {
                    crate::canvas_transform_path(&source, transform)
                };
                self.keep_projected_fill(fill);
                return Some(CanvasStrokeProjection::Outline(Value::ProjectedCanvasDash(
                    outline,
                )));
            }
            CanvasStrokeProjection::Deferred(outline)
        };
        self.shape = 3;
        self.even_odd = false;
        self.transform = Transform2D::IDENTITY;
        self.stroke_width = Length(0.0);
        std::mem::swap(&mut self.fill, &mut self.stroke);
        self.fill_paint = self.stroke_paint.take();
        Some(projected)
    }

    fn project_inset_rectangle(
        &mut self,
        rectangle: CanvasRectangle,
    ) -> Option<CanvasStrokeProjection> {
        let outer = rectangle.transformed_path(self.transform, self.radius.0, true);
        if outer.is_empty() {
            return None;
        }
        let mut ring = outer.clone();
        if let Some((inner, radius)) = rectangle.border_inner(self.stroke_width.0, self.radius.0) {
            let inner = inner.transformed_path(self.transform, radius, true);
            if inner.is_empty() {
                return None;
            }
            ring.push_str(&inner);
            ring = projected_inset_border(ring);
        }
        self.keep_projected_fill(outer);
        Some(CanvasStrokeProjection::InsetBorder(ring))
    }

    fn keep_projected_fill(&mut self, fill: String) {
        self.path = fill;
        self.shape = 3;
        self.transform = Transform2D::IDENTITY;
        self.stroke_width = Length(0.0);
    }

    fn project_fill_with_unusable_transform(&mut self) -> bool {
        if !matches!(self.shape, 0 | 1 | 3)
            || self.stroke_width.0 > 0.0
            || !can_project_path_paint(self.fill_paint.as_deref())
        {
            return false;
        }
        if self.has_usable_path_transform(self.path_raster_unit()) {
            return false;
        }
        // Project the fill outline in f64. Keep the authored transform for
        // any positioned paint, whose coordinate system belongs to the command.
        match self.command_outline() {
            Some(CanvasCommandOutline::Rectangle(bounds)) => {
                self.path = bounds.transformed_path(
                    self.transform,
                    self.radius.0,
                    self.uses_inset_rectangle(),
                );
                self.shape = 3;
            }
            Some(CanvasCommandOutline::Ellipse(bounds)) => {
                let source = bounds.inscribed_ellipse_path(Point2D::default(), 1.0);
                self.path = crate::canvas_transform_path(&source, self.transform);
                self.shape = 3;
            }
            _ if self.shape == 3 && !self.path_in_canvas_space => {
                self.path = crate::canvas_transform_path(&self.path, self.transform);
            }
            _ => {}
        }
        self.transform = Transform2D::IDENTITY;
        true
    }

    fn stabilized_path_unit(&self) -> f64 {
        let [a, b, c, d, _, _] = self.transform.coefficients();
        let axis = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        if self.stroke_width.0 > 0.0 && axis > 0.0 && axis < 1e-3 {
            // Change units before inverting a tiny transform or narrowing
            // the path, stroke width and dash lengths for rasterization.
            axis
        } else {
            self.path_raster_unit()
        }
    }

    fn stabilize_current_path_space(&mut self, width: f64, height: f64) -> Option<CanvasPathSpace> {
        let unit = self.stabilized_path_unit();
        let [a, b, c, d, tx, ty] = self.transform.coefficients();
        // The path already lives in canvas coordinates. Apply the inverse
        // linear map without taking a round trip through the drawing origin.
        // The raster space still needs that linear map for the stroke and dash.
        let transform =
            Transform2D::from_coefficients([a / unit, b / unit, c / unit, d / unit, 0.0, 0.0]);
        let inverse = transform.inverse()?;
        if inverse != Transform2D::IDENTITY {
            self.path = crate::canvas_transform_path(&self.path, inverse);
            if self.path.is_empty() {
                return None;
            }
        }

        let has_translation = tx != 0.0 || ty != 0.0;
        let uses_box_brush = [
            (&self.fill, &self.fill_paint),
            (&self.stroke, &self.stroke_paint),
        ]
        .into_iter()
        .any(|(brush, paint)| match paint {
            None => !matches!(brush, Brush::Solid(_)),
            Some(paint) => paint.mode == 8 && !matches!(paint.brush, Brush::Solid(_)),
        });
        let rectangle_brush = (has_translation && uses_box_brush).then(|| {
            let shift = inverse.map_vector(crate::Vector2D::new(Length(tx), Length(ty)));
            [shift.x.0 / unit, shift.y.0 / unit, width, height]
        });
        let authored_paint = (has_translation
            && self
                .fill_paint
                .iter()
                .chain(&self.stroke_paint)
                .any(|paint| paint.mode != 8))
        .then_some(self.transform);
        self.transform = transform;
        self.scale_stroke(unit);
        Some(CanvasPathSpace {
            paint: Transform2D::scale(unit, unit),
            authored_paint,
            paint_origin: None,
            rectangle_brush,
            inset_border: None,
        })
    }

    fn stabilize_path_space(
        &mut self,
        no_antialias: bool,
        rebased: bool,
    ) -> Option<CanvasPathSpace> {
        if !matches!(self.shape, 0..=3 | 8) {
            return None;
        }
        let unit = self.stabilized_path_unit();
        let [a, b, c, d, tx, ty] = self.transform.coefficients();
        let outline = self.command_outline();
        let [x, y, w, h] = [self.x.0, self.y.0, self.width.0, self.height.0];
        let far_translation = rebased || tx.abs().max(ty.abs()) >= 1_000_000.0;
        let wide_outline = match outline {
            Some(CanvasCommandOutline::Rectangle(_) | CanvasCommandOutline::Ellipse(_)) => {
                [x, y, x + w, y + h, w, h]
                    .into_iter()
                    .any(|value| value.abs() > 1_000_000.0)
            }
            Some(CanvasCommandOutline::Line(_)) => [x, y, self.end_x.0, self.end_y.0]
                .into_iter()
                .any(|value| value.abs() > 1_000_000.0),
            None => false,
        };
        if self.shape == 0 && (w == 0.0 || h == 0.0) || self.shape == 1 && outline.is_none() {
            return None;
        }
        let inset_rectangle = self.uses_inset_rectangle();
        // Hard coverage uses paths. Preserve the native rectangle's inset
        // border and corners when changing the rasterization mode.
        let hard_rectangle =
            no_antialias && inset_rectangle && (self.stroke_width.0 > 0.0 || self.radius.0 > 0.0);
        if unit == 1.0 && !far_translation && !wide_outline && !hard_rectangle {
            return None;
        }
        let origin = if far_translation {
            outline
                .map_or_else(
                    || canvas_path_origin(&self.path, self.transform),
                    |outline| outline.raster_origin(self.transform),
                )
                .unwrap_or_default()
        } else {
            Point2D::default()
        };
        if unit == 1.0 && origin == Point2D::default() && !wide_outline && !hard_rectangle {
            return None;
        }
        let mapped = self.transform.map_point(origin);
        let transform = Transform2D::from_coefficients([
            a / unit,
            b / unit,
            c / unit,
            d / unit,
            mapped.x.0,
            mapped.y.0,
        ]);
        if !transform
            .coefficients()
            .into_iter()
            .all(|value| (value as f32).is_finite())
        {
            return None;
        }

        let (path, paint, paint_origin, rectangle_brush, inset_border) =
            if let Some(CanvasCommandOutline::Rectangle(rectangle)) = outline {
                // Subtract the origin before scaling. Precomputing -origin*unit
                // can round off several pixels at a distant source origin.
                let bounds = rectangle.relative_bounds(origin);
                let [_, _, width, height] = bounds;
                let radius = self.radius.0.max(0.0).min(width.min(height) * 0.5);
                let path = rectangle.path(origin, unit, radius, inset_rectangle);
                let inset_border = if inset_rectangle
                    && self.stroke_width.0.is_finite()
                    && self.stroke_width.0 > 0.0
                {
                    let mut ring = path.clone();
                    if let Some((inside, radius)) =
                        rectangle.border_inner(self.stroke_width.0, radius)
                    {
                        let inside = inside.path(origin, unit, radius, true);
                        if inside.is_empty() {
                            return None;
                        }
                        ring.push_str(&inside);
                    }
                    Some((ring, self.stroke.clone()))
                } else {
                    None
                };
                (
                    path,
                    Transform2D::scale(unit, unit),
                    (origin != Point2D::default()).then_some(origin),
                    inset_rectangle.then_some(bounds),
                    inset_border,
                )
            } else if let Some(outline) = outline {
                (
                    outline.path_for_drawing(origin, unit, transform),
                    Transform2D::scale(unit, unit),
                    (origin != Point2D::default()).then_some(origin),
                    None,
                    None,
                )
            } else {
                (
                    canvas_rebased_path_for_drawing(&self.path, origin, unit, transform),
                    Transform2D::scale(unit, unit),
                    (origin != Point2D::default()).then_some(origin),
                    None,
                    None,
                )
            };
        if path.is_empty() {
            return None;
        }
        self.path = path;
        self.transform = transform;
        if outline.is_some() {
            self.shape = if self.shape == 2 { 8 } else { 3 };
        }
        if inset_rectangle {
            self.stroke_width = Length(0.0);
        }
        self.scale_stroke(unit);
        Some(CanvasPathSpace {
            paint,
            authored_paint: None,
            paint_origin,
            rectangle_brush,
            inset_border,
        })
    }

    fn scale_stroke(&mut self, unit: f64) {
        if unit == 1.0 {
            return;
        }
        self.stroke_width.0 *= unit;
        self.dash_offset.0 *= unit;
        if self.dash_lengths.is_empty() {
            self.dash_lengths = self
                .dashes
                .snapshot()
                .into_iter()
                .map(|value| value as f64 * unit)
                .collect();
        } else {
            for dash in &mut self.dash_lengths {
                *dash *= unit;
            }
        }
    }

    fn stabilize_text_space(&mut self) -> Option<CanvasPathSpace> {
        if !matches!(self.shape, 4 | 9) {
            return None;
        }
        let [a, b, c, d, tx, ty] = self.transform.coefficients();
        let unit = canvas_raster_unit([a, b, c, d]);
        let far_anchor = self
            .x
            .0
            .abs()
            .max(self.y.0.abs())
            .max(tx.abs())
            .max(ty.abs())
            > 1_000_000.0;
        if unit == 1.0 && !far_anchor {
            return None;
        }
        // Keep the paint in the same authored space while moving a large
        // anchor and the font geometry into usable local coordinates.
        let origin = if far_anchor {
            crate::Point2D::new(self.x, self.y)
        } else {
            crate::Point2D::default()
        };
        let mapped = self.transform.map_point(origin);
        let transform = Transform2D::from_coefficients([
            a / unit,
            b / unit,
            c / unit,
            d / unit,
            mapped.x.0,
            mapped.y.0,
        ]);
        let x = (self.x.0 - origin.x.0) * unit;
        let y = (self.y.0 - origin.y.0) * unit;
        let font_size = canvas_font_size(self.font_size.0) * unit;
        if !transform
            .coefficients()
            .into_iter()
            .chain([x, y, font_size])
            .all(|value| (value as f32).is_finite())
        {
            return None;
        }
        self.x = Length(x);
        self.y = Length(y);
        self.font_size = Length(font_size);
        self.scale_stroke(unit);
        self.transform = transform;
        Some(CanvasPathSpace {
            paint: Transform2D::from_coefficients([
                unit,
                0.0,
                0.0,
                unit,
                -origin.x.0 * unit,
                -origin.y.0 * unit,
            ]),
            authored_paint: None,
            paint_origin: None,
            rectangle_brush: None,
            inset_border: None,
        })
    }

    fn stabilize_image_space(&mut self, width: f64, height: f64) -> Option<[f64; 4]> {
        if !matches!(self.shape, 5 | 7) {
            return None;
        }
        let [x, y, w, h] = [self.x.0, self.y.0, self.width.0, self.height.0];
        if w <= 0.0 || h <= 0.0 || ![x, y, w, h].into_iter().all(f64::is_finite) {
            return None;
        }
        let [a, b, c, d, tx, ty] = self.transform.coefficients();
        let unit = canvas_raster_unit([a, b, c, d]);
        if unit == 1.0
            && tx.abs().max(ty.abs()) < 1_000_000.0
            && [x, y, w, h, x + w, y + h]
                .into_iter()
                .all(|v| v.abs() <= 1_000_000.0)
        {
            return None;
        }
        let origin = self
            .transform
            .inverse()?
            .map_point(crate::Point2D::default());
        let mapped = self.transform.map_point(origin);
        let rect = [
            (x - origin.x.0) * unit,
            (y - origin.y.0) * unit,
            w * unit,
            h * unit,
        ];
        let transform = Transform2D::from_coefficients([
            a / unit,
            b / unit,
            c / unit,
            d / unit,
            mapped.x.0,
            mapped.y.0,
        ]);
        if !transform
            .coefficients()
            .into_iter()
            .chain(rect)
            .all(|v| (v as f32).is_finite())
        {
            return None;
        }
        self.transform = transform;
        // The layout is a carrier for the Canvas origin. Keep the actual
        // destination separate from ordinary layout length limits.
        self.x = Length(0.0);
        self.y = Length(0.0);
        self.width = Length(width.max(1.0));
        self.height = Length(height.max(1.0));
        Some(rect)
    }

    fn render_with_state(
        mut self,
        width: f64,
        height: f64,
        local_blend: bool,
        no_antialias: bool,
        rebased: bool,
    ) -> Node {
        let image_rect = self.stabilize_image_space(width, height);
        let authored_transform = self.transform;
        let brush_box = self.uses_inset_rectangle().then(|| self.rectangle());
        let mut projected_border = None;
        let (projected, projected_fill, projected_outline) =
            match self.project_stroke_with_unusable_transform() {
                Some(CanvasStrokeProjection::Solid(path)) => {
                    self.path = path;
                    (true, None, None)
                }
                Some(CanvasStrokeProjection::Deferred(outline)) => {
                    self.path.clear();
                    (true, Some(outline), None)
                }
                Some(CanvasStrokeProjection::Outline(outline)) => (
                    true,
                    None,
                    Some((outline, self.stroke.clone(), self.stroke_paint.take())),
                ),
                Some(CanvasStrokeProjection::InsetBorder(ring)) => {
                    projected_border = Some((ring, self.stroke.clone()));
                    (true, None, None)
                }
                None => (self.project_fill_with_unusable_transform(), None, None),
            };
        let projected_paint = projected
            && (needs_projected_canvas_paint(&self.fill, self.fill_paint.as_deref())
                || projected_outline.as_ref().is_some_and(|(_, brush, paint)| {
                    needs_projected_canvas_paint(brush, paint.as_deref())
                })
                || projected_border
                    .as_ref()
                    .is_some_and(|(_, brush)| needs_projected_canvas_paint(brush, None)));
        let paint_space = if projected {
            projected_border.map(|border| CanvasPathSpace {
                inset_border: Some(border),
                ..Default::default()
            })
        } else if self.path_in_canvas_space && matches!(self.shape, 3 | 8) {
            if self.transform == Transform2D::IDENTITY {
                None
            } else {
                let Some(space) = self.stabilize_current_path_space(width, height) else {
                    return Node::hidden();
                };
                (space.paint != Transform2D::IDENTITY
                    || space.authored_paint.is_some()
                    || space.rectangle_brush.is_some())
                .then_some(space)
            }
        } else {
            self.stabilize_path_space(no_antialias, rebased)
                .or_else(|| self.stabilize_text_space())
        };
        let clip = self.clip;
        let transform = self.transform;
        let opacity = if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let sampling = self.sampling;
        let mut item = self.primitive(width, height, no_antialias);
        item.properties
            .insert("__canvas-device-coverage", true.into());
        if let Some(outline) = projected_fill {
            item.properties.insert("__canvas-effect", true.into());
            item.properties.insert(
                "__canvas-projected-fill",
                Value::ProjectedCanvasDash(outline),
            );
        }
        if let Some((path, stroke, paint)) = projected_outline {
            item.properties.insert("__canvas-effect", true.into());
            item.properties.insert("__canvas-projected-stroke", path);
            item.properties.insert("stroke", stroke.into());
            if let Some(paint) = paint {
                item.properties.insert("image-rendering", sampling.into());
                item.properties
                    .insert("__canvas-stroke-paint", Value::CanvasPaint(paint));
            }
        }
        if projected_paint {
            let paint_transform = if let Some(rectangle) = brush_box {
                let (transform, [width, height]) =
                    rectangle.projected_brush_box(authored_transform);
                item.properties
                    .insert("__canvas-projected-box-width", width.into());
                item.properties
                    .insert("__canvas-projected-box-height", height.into());
                transform
            } else {
                authored_transform
            };
            item.properties.insert("__canvas-effect", true.into());
            item.properties
                .insert("__canvas-path-projected-paint", paint_transform.into());
        }
        if let Some(rect) = image_rect {
            item.properties.insert("__canvas-effect", true.into());
            for (name, value) in [
                "__canvas-image-rect-x",
                "__canvas-image-rect-y",
                "__canvas-image-rect-w",
                "__canvas-image-rect-h",
            ]
            .into_iter()
            .zip(rect)
            {
                item.properties.insert(name, value.into());
            }
        }
        if let Some(paint_space) = paint_space {
            item.properties.insert("__canvas-effect", true.into());
            item.properties
                .insert("__canvas-path-paint-space", paint_space.paint.into());
            if let Some(authored) = paint_space.authored_paint {
                item.properties
                    .insert("__canvas-path-authored-paint", authored.into());
            }
            if let Some(origin) = paint_space.paint_origin {
                item.properties
                    .insert("__canvas-path-paint-origin", origin.into());
            }
            if let Some(rectangle) = paint_space.rectangle_brush {
                for (name, value) in [
                    "__canvas-brush-rect-x",
                    "__canvas-brush-rect-y",
                    "__canvas-brush-rect-w",
                    "__canvas-brush-rect-h",
                ]
                .into_iter()
                .zip(rectangle)
                {
                    item.properties.insert(name, value.into());
                }
            }
            if let Some((path, brush)) = paint_space.inset_border {
                item.properties
                    .insert("__canvas-rect-border-path", path.into());
                item.properties.insert("__canvas-rect-border", brush.into());
            }
        }
        if no_antialias {
            item.properties.insert("__canvas-no-antialias", true.into());
        }
        if local_blend {
            item.properties.insert("__canvas-local-blend", true.into());
        }
        if clip.is_none() && transform == Transform2D::IDENTITY && opacity == 1.0 {
            return item;
        }
        // State applies in canvas coordinates to the whole painted command.
        let mut group = Node::new(ItemKind::Rectangle, None);
        group
            .properties
            .insert("__canvas-command-state", true.into());
        // The transform wrapper defines a coordinate system. Its children
        // remain clipped to the surrounding Canvas and any authored clip.
        group.properties.insert("clip", false.into());
        let (x, y) = clip.map_or((0.0, 0.0), |[x, y, _, _]| (-x.0, -y.0));
        size(&mut group, x, y, width, height);
        if transform != Transform2D::IDENTITY {
            group.properties.insert("transform", transform.into());
        }
        if opacity != 1.0 {
            group.properties.insert("opacity", opacity.into());
        }
        group.children.push(item);
        if let Some([x, y, w, h]) = clip {
            let mut clipped = Node::new(ItemKind::Rectangle, None);
            size(&mut clipped, x.0, y.0, w.0.max(0.0), h.0.max(0.0));
            clipped.properties.insert("clip", true.into());
            clipped
                .properties
                .insert("visible", (w.0 > 0.0 && h.0 > 0.0).into());
            clipped.children.push(group);
            clipped
        } else {
            group
        }
    }

    fn primitive(mut self, width: f64, height: f64, no_antialias: bool) -> Node {
        let Self {
            x: Length(x),
            y: Length(y),
            width: Length(w),
            height: Length(h),
            ..
        } = self;
        match self.shape {
            0 if !no_antialias && self.uses_inset_rectangle() => {
                let mut node = Node::new(ItemKind::Rectangle, None);
                size(&mut node, x + w.min(0.0), y + h.min(0.0), w.abs(), h.abs());
                node.properties.insert("background", self.fill.into());
                if self.stroke_width.0 > 0.0 {
                    node.properties.insert("border-color", self.stroke.into());
                    node.properties
                        .insert("border-width", self.stroke_width.into());
                }
                if self.radius.0 > 0.0 {
                    node.properties.insert("border-radius", self.radius.into());
                }
                node
            }
            4 | 9 => {
                let fill = self.shape == 4;
                let font_size = canvas_font_size(self.font_size.0);
                let outlined = self.stroke_width.0 > 0.0;
                let mut node = Node::new(ItemKind::Rectangle, None);
                size(&mut node, 0.0, 0.0, width, height);
                node.properties.insert("__canvas-effect", true.into());
                node.properties.insert("__canvas-text", true.into());
                if self.font_small_caps {
                    node.properties
                        .insert("__canvas-text-small-caps", true.into());
                }
                if self.font_oblique {
                    node.properties.insert("__canvas-text-oblique", true.into());
                }
                node.properties.insert("__canvas-text-x", self.x.into());
                node.properties.insert("__canvas-text-y", self.y.into());
                node.properties
                    .insert("__canvas-text-align", (self.text_align as i64).into());
                node.properties
                    .insert("__canvas-text-baseline", (self.text_baseline as i64).into());
                if outlined {
                    self.apply_stroke_style(&mut node);
                    node.properties
                        .insert("__canvas-text-outline", self.text_outline_color.into());
                    node.properties
                        .insert("__canvas-text-outline-width", self.stroke_width.into());
                }
                if fill {
                    node.properties.insert("color", self.text_color.into());
                    if let Some(paint) = self.fill_paint {
                        node.properties
                            .insert("__canvas-fill-paint", Value::CanvasPaint(paint));
                    }
                }
                if let Some(stroke) = self.stroke_paint.filter(|_| outlined) {
                    node.properties
                        .insert("__canvas-stroke-paint", Value::CanvasPaint(stroke));
                }
                node.properties
                    .insert("image-rendering", self.sampling.into());
                let text = match canvas_text_single_line(&self.text) {
                    Cow::Borrowed(_) => self.text,
                    Cow::Owned(text) => text,
                };
                node.properties.insert("text", text.into());
                node.properties
                    .insert("font-size", Length(font_size).into());
                if self.font_italic || self.font_weight > 0 || !self.font_family.is_empty() {
                    node.properties
                        .insert("font-italic", self.font_italic.into());
                }
                if !self.font_family.is_empty() {
                    node.properties
                        .insert("font-family", self.font_family.into());
                }
                if self.font_weight > 0 {
                    node.properties
                        .insert("font-weight", self.font_weight.into());
                }
                node
            }
            5 | 7 => {
                let mut node = Node::new(ItemKind::Image, None);
                size(&mut node, x, y, w.max(0.0), h.max(0.0));
                node.properties.insert("__canvas-image", true.into());
                let bitmap = if self.shape == 7 {
                    Some(self.pixel_data)
                } else {
                    match &self.source {
                        Value::Image(crate::Image::Loaded(image)) => image.canvas_pixels().cloned(),
                        Value::ImageAsset(image) => image.canvas_pixels().cloned(),
                        _ => None,
                    }
                };
                node.properties.insert("source", self.source);
                if no_antialias {
                    node.properties.insert("__canvas-effect", true.into());
                }
                if !self.texture_input.is_empty() {
                    node.properties
                        .insert("texture-input", self.texture_input.into());
                }
                if let Some(bitmap) = bitmap {
                    node.properties.insert("__canvas-effect", true.into());
                    node.properties.insert("__canvas-bitmap", bitmap.into());
                }
                node.properties.insert("image-fit", ImageFit::Fill.into());
                if let Some(sample) = self.source_sample {
                    for (name, value) in [
                        "__canvas-source-x",
                        "__canvas-source-y",
                        "__canvas-source-w",
                        "__canvas-source-h",
                    ]
                    .into_iter()
                    .zip(sample)
                    {
                        node.properties.insert(name, value.into());
                    }
                }
                node.properties
                    .insert("image-rendering", self.sampling.into());
                for (name, value) in [
                    "source-clip-x",
                    "source-clip-y",
                    "source-clip-width",
                    "source-clip-height",
                ]
                .into_iter()
                .zip(self.source_region)
                {
                    node.properties.insert(name, value.into());
                }
                node
            }
            _ => {
                let mut node = Node::new(ItemKind::Path, None);
                size(&mut node, 0.0, 0.0, width, height);
                if self.stroke_width.0 > 0.0 {
                    self.apply_stroke_style(&mut node);
                }
                let commands = match self.shape {
                    0 => self
                        .rectangle()
                        .path(Point2D::default(), 1.0, self.radius.0, false),
                    1 | 2 => self.command_outline().map_or_else(String::new, |outline| {
                        outline.path_for_drawing(Point2D::default(), 1.0, self.transform)
                    }),
                    _ if transform_needs_arc_subdivision(&self.path, self.transform) => {
                        canvas_path_for_drawing(&self.path, self.transform)
                    }
                    _ => self.path,
                };
                node.properties.insert("commands", commands.into());
                node.properties.insert("__canvas-path", true.into());
                let has_fill = !matches!(self.shape, 2 | 8);
                let fill = self.fill_paint.filter(|_| has_fill);
                let stroke = self.stroke_paint.filter(|_| self.stroke_width.0 > 0.0);
                if fill.is_some() || stroke.is_some() {
                    node.properties.insert("__canvas-effect", true.into());
                    node.properties
                        .insert("image-rendering", self.sampling.into());
                }
                if let Some(fill) = fill {
                    node.properties
                        .insert("__canvas-fill-paint", Value::CanvasPaint(fill));
                }
                if let Some(stroke) = stroke {
                    node.properties
                        .insert("__canvas-stroke-paint", Value::CanvasPaint(stroke));
                }
                node.properties
                    .insert("viewbox-width", width.max(1.0).into());
                node.properties
                    .insert("viewbox-height", height.max(1.0).into());
                if has_fill {
                    node.properties.insert("fill", self.fill.into());
                }
                if self.even_odd {
                    node.properties.insert("fill-even-odd", true.into());
                }
                if self.stroke_width.0 > 0.0 {
                    node.properties.insert("stroke", self.stroke.into());
                    node.properties
                        .insert("stroke-width", self.stroke_width.into());
                }
                node
            }
        }
    }

    fn apply_stroke_style(&mut self, node: &mut Node) {
        if let Some(cap) = ["butt", "round", "square"]
            .get(self.line_cap)
            .filter(|cap| **cap != "butt")
        {
            node.properties
                .insert("stroke-line-cap", (*cap).to_owned().into());
        }
        if let Some(join) = ["miter", "round", "bevel"]
            .get(self.line_join)
            .filter(|join| **join != "miter")
        {
            node.properties
                .insert("stroke-line-join", (*join).to_owned().into());
        }
        if self.miter_limit != 10.0 {
            node.properties
                .insert("stroke-miter-limit", self.miter_limit.into());
        }
        if !self.dash_lengths.is_empty() || !self.dashes.is_empty() {
            let dashes = if self.dash_lengths.is_empty() {
                Value::IntList(self.dashes.snapshot())
            } else {
                Value::CanvasDashPattern(
                    std::mem::take(&mut self.dash_lengths)
                        .into_iter()
                        .map(|length| length as f32)
                        .collect(),
                )
            };
            node.properties.insert("stroke-dashes", dashes);
            node.properties
                .insert("stroke-dash-offset", self.dash_offset.into());
        }
    }
}

fn can_project_path_paint(paint: Option<&CanvasPaintData>) -> bool {
    paint.is_none_or(|paint| matches!(paint.mode, 1..=8))
}

fn needs_projected_canvas_paint(brush: &Brush, paint: Option<&CanvasPaintData>) -> bool {
    match paint {
        Some(paint) => paint.mode != 8 || !matches!(paint.brush, Brush::Solid(_)),
        None => !matches!(brush, Brush::Solid(_)),
    }
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasPaintData {
    pub mode: usize,
    pub brush: Brush,
    pub source: crate::Image,
    pub pixels: crate::TextureData2D,
    pub hatch: usize,
    pub x: Length,
    pub y: Length,
    pub end_x: Length,
    pub end_y: Length,
    pub inner_radius: Length,
    pub outer_radius: Length,
    pub angle: f64,
}

impl CanvasPaintData {
    fn prepare_hatch(&mut self) {
        if self.hatch == 0 {
            return;
        }
        let Brush::Solid(tint) = self.brush else {
            return;
        };
        let color = tint.0.to_be_bytes();
        // Dense hatches repeat these four rows twice over the eight-pixel tile.
        const DENSE_ROWS: [[u8; 4]; 7] = [
            [0xff, 0xbb, 0xff, 0xff],
            [0x77, 0xff, 0xdd, 0xff],
            [0x55, 0xbb, 0x55, 0xee],
            [0xaa, 0x55, 0xaa, 0x55],
            [0xaa, 0x44, 0xaa, 0x11],
            [0x88, 0x00, 0x22, 0x00],
            [0x00, 0x44, 0x00, 0x00],
        ];
        let bytes = (0..64)
            .flat_map(|index| {
                let (x, y) = (index % 8, index / 8);
                let ink = match self.hatch {
                    1 => true,
                    2 => y == 3,
                    3 => x == 4,
                    4 => x == 4 || y == 3,
                    5 => x == y,
                    6 => x + y == 7,
                    7 => x == y || x + y == 7,
                    8..=14 => DENSE_ROWS[self.hatch - 8][y % 4] & (1 << x) != 0,
                    _ => false,
                };
                if ink { color } else { [0; 4] }
            })
            .collect();
        self.pixels = crate::TextureData2D::from_rgba8(8, 8, bytes);
    }
}

fn canvas_font_size(size: f64) -> f64 {
    if size > 0.0 && size.is_finite() {
        size
    } else {
        1.0
    }
}

fn transform_needs_arc_subdivision(path: &str, transform: Transform2D) -> bool {
    transform != Transform2D::IDENTITY
        && path
            .as_bytes()
            .iter()
            .any(|command| matches!(command, b'a' | b'A'))
}

fn canvas_raster_unit([a, b, c, d]: [f64; 4]) -> f64 {
    let determinant = (a * d - b * c).abs();
    let axis = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
    // Keep the normalized transform invertible for raster paint.
    if axis > 1024.0 {
        axis.min(determinant.sqrt() * 256.0).max(1.0)
    } else if 0.0 < determinant && determinant < 1e-6 {
        determinant.sqrt()
    } else {
        1.0
    }
}

#[cfg(test)]
mod image_url_tests {
    use super::canvas_image_url;

    #[test]
    fn canvas_image_urls_use_resolved_paths_and_preserve_url_boundaries() {
        let base = "https://EXAMPLE.test:443/canvas";
        let url = canvas_image_url(base, "./icons/../sample image.png");
        assert_eq!(url, "https://example.test/canvas/sample%20image.png");
        assert_eq!(canvas_image_url(base, "%73ample%20image.png"), url);
        assert_eq!(
            canvas_image_url(base, "https://example.test/canvas/sample%20image.png"),
            url
        );
        assert_ne!(canvas_image_url(base, "sample%20image.png?variant=1"), url);
        assert_ne!(canvas_image_url(base, "sample%20image.png#part"), url);
        assert_eq!(
            canvas_image_url(base, "a%2fb.png"),
            "https://example.test/canvas/a%2Fb.png"
        );
        assert_ne!(
            canvas_image_url(base, "a%2fb.png"),
            canvas_image_url(base, "a/b.png")
        );
        let data = "data:image/png;base64,AAAA";
        assert_eq!(canvas_image_url(base, data), data);
        assert_eq!(
            canvas_image_url(base, "image://Canvas/Boat%2f%E8%89%B2?Theme=Light#View"),
            "image://canvas/Boat%2F%E8%89%B2?Theme=Light#View"
        );
    }
}

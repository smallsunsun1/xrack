//! Canvas image I/O. Only immutable image data comes back to the UI thread.
use ::image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    io::{BufWriter, Cursor, Read, Seek, Write},
    path::Path,
    rc::{Rc, Weak},
    sync::{Arc, mpsc},
    task::Poll,
};
#[cfg(not(target_arch = "wasm32"))]
use web_time::Instant;
use xrack_assets::MAX_IMAGE_DIMENSION;
use xrack_runtime::{Image, LoadedImage, MountedItemId, TextureData2D, WeakLoadedImage};

use super::canvas_bitmaps::BitmapFormat;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(not(target_arch = "wasm32"))]
mod fresh_cache;
mod host;
#[cfg(any(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "web-formats"
))]
mod icns;
#[cfg(any(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "web-formats"
))]
mod jpeg2000;
#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
#[cfg(any(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    feature = "web-formats"
))]
mod pdf;
use host::Cancellation;
pub use host::{CanvasImageRegistration, CanvasImageRequest, register_canvas_image_provider};
#[cfg(not(target_arch = "wasm32"))]
mod native_http;

pub(super) fn output_path(directory: &str, file: &str) -> std::path::PathBuf {
    Path::new(directory).join(file)
}

const QUEUE_SIZE: usize = 8;
const CACHED_IMAGES: usize = 64;
const MAX_CACHED_URL_BYTES: usize = 4096;
#[cfg(not(target_arch = "wasm32"))]
const IMAGE_SUFFIXES: &[&str] = &[
    "bmp",
    "cur",
    "gif",
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    "heic",
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    "heif",
    "icns",
    "ico",
    "j2c",
    "j2k",
    "jfif",
    "jp2",
    "jpc",
    "jpeg",
    "jpg",
    "pam",
    "pbm",
    "pdf",
    "pgm",
    "png",
    "ppm",
    "svg",
    "svgz",
    "tga",
    "tif",
    "tiff",
    "wbmp",
    "webp",
    "xbm",
    "xpm",
];
type Loaded = Result<Image, String>;
type LoadedWithPolicy = Result<(Image, ImageReuse), String>;

#[derive(Clone, Copy)]
enum ImageReuse {
    WhileReferenced,
    #[cfg(not(target_arch = "wasm32"))]
    Until(Instant),
    Never,
}

enum ImageSource {
    Url(Arc<str>),
    Host(host::HostRequest),
}

impl ImageSource {
    fn resolve(url: Arc<str>) -> Result<Self, String> {
        match host::resolve(&url)? {
            Some(source) => Ok(Self::Host(source)),
            None => Ok(Self::Url(url)),
        }
    }

    fn provider_generation(&self) -> Option<u64> {
        match self {
            Self::Url(_) => None,
            Self::Host(provider) => Some(provider.generation),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct LoadKey {
    url: Arc<str>,
    size: [u32; 2],
    provider_generation: Option<u64>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Request {
    source: ImageSource,
    size: [u32; 2],
    cancellation: Cancellation,
    complete: mpsc::SyncSender<LoadedWithPolicy>,
}

struct Pending {
    cancellation: Option<Cancellation>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    abort: web_sys::AbortController,
    complete: mpsc::Receiver<LoadedWithPolicy>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(cancellation) = self.cancellation.take() {
            cancellation.cancel();
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            self.abort.abort();
        }
    }
}

impl Pending {
    fn poll(&mut self) -> Poll<LoadedWithPolicy> {
        let result = match self.complete.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Poll::Pending,
            Err(mpsc::TryRecvError::Disconnected) => Err("Canvas image loader stopped".into()),
        };
        self.cancellation = None;
        Poll::Ready(result)
    }
}

enum LoadState {
    Pending(Pending),
    Finished(Loaded),
}

struct Load {
    key: Rc<LoadKey>,
    state: RefCell<LoadState>,
}

impl Load {
    fn poll(&self) -> Poll<Loaded> {
        let mut state = self.state.borrow_mut();
        match &mut *state {
            LoadState::Pending(pending) => {
                let Poll::Ready(result) = pending.poll() else {
                    return Poll::Pending;
                };
                SHARED_IMAGES.with(|images| images.borrow_mut().finished(&self.key, &result));
                let result = result.map(|(image, _)| image);
                *state = LoadState::Finished(result.clone());
                Poll::Ready(result)
            }
            LoadState::Finished(result) => Poll::Ready(result.clone()),
        }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        if matches!(self.state.get_mut(), LoadState::Pending(_)) {
            let _ = SHARED_IMAGES.try_with(|images| images.borrow_mut().active.remove(&self.key));
        }
    }
}

struct Subscription {
    load: Rc<Load>,
    seen: bool,
}

#[derive(Default)]
pub(crate) struct CanvasImageLoader {
    subscriptions: HashMap<(MountedItemId, i64), Subscription>,
}

pub(crate) fn trim_retained_images() {
    #[cfg(not(target_arch = "wasm32"))]
    SHARED_IMAGES.with(|images| images.borrow_mut().fresh.clear());
}

impl CanvasImageLoader {
    pub(crate) fn begin_frame(&mut self) {
        for subscription in self.subscriptions.values_mut() {
            subscription.seen = false;
        }
    }

    pub(crate) fn end_frame(&mut self) {
        self.subscriptions
            .retain(|_, subscription| subscription.seen);
    }

    pub(crate) fn poll(
        &mut self,
        owner: MountedItemId,
        id: i64,
        source: &str,
        size: [u32; 2],
    ) -> Poll<Loaded> {
        use std::collections::hash_map::Entry;

        let subscriber = (owner, id);
        let subscription = match self.subscriptions.entry(subscriber) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let request =
                    SHARED_IMAGES.with(|images| images.borrow_mut().subscribe(source, size));
                let (load, started) = match request {
                    Ok(SharedRequest::Started(load)) => (load, true),
                    Ok(SharedRequest::Active(load)) => (load, false),
                    Ok(SharedRequest::Cached(image)) => {
                        return Poll::Ready(Ok(Image::Loaded(image)));
                    }
                    Ok(SharedRequest::AtCapacity) => return Poll::Pending,
                    Err(error) => return Poll::Ready(Err(error)),
                };
                let subscription = entry.insert(Subscription { load, seen: true });
                if started {
                    return Poll::Pending;
                }
                subscription
            }
        };
        subscription.seen = true;
        let ready = subscription.load.poll();
        if ready.is_ready() {
            self.subscriptions.remove(&subscriber);
        }
        ready
    }
}

// The UI thread shares CPU images and outstanding jobs across independent
// renderers. Only subscriptions keep a pending job alive.
thread_local! {
    static SHARED_IMAGES: RefCell<SharedImages> = RefCell::default();
}

enum SharedRequest {
    Started(Rc<Load>),
    Active(Rc<Load>),
    Cached(LoadedImage),
    AtCapacity,
}

#[derive(Default)]
struct SharedImages {
    active: HashMap<Rc<LoadKey>, Weak<Load>>,
    cache: VecDeque<(Rc<LoadKey>, WeakLoadedImage)>,
    #[cfg(not(target_arch = "wasm32"))]
    fresh: fresh_cache::FreshCache,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<mpsc::SyncSender<Request>>,
}

impl SharedImages {
    fn subscribe(&mut self, source: &str, size: [u32; 2]) -> Result<SharedRequest, String> {
        let url: Arc<str> = Arc::from(source);
        let source = ImageSource::resolve(url.clone())?;
        let key = Rc::new(LoadKey {
            url,
            size,
            provider_generation: source.provider_generation(),
        });
        if let Some(load) = self.active.get(&key).and_then(Weak::upgrade) {
            return Ok(SharedRequest::Active(load));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(image) = self.fresh.get(&key, Instant::now()) {
            return Ok(SharedRequest::Cached(image));
        }
        if let Some(position) = self.cache.iter().position(|(cached, _)| cached == &key) {
            if let Some(image) = self.cache[position].1.upgrade() {
                return Ok(SharedRequest::Cached(image));
            }
            self.cache.remove(position);
        }
        if self.active.len() >= QUEUE_SIZE {
            return Ok(SharedRequest::AtCapacity);
        }
        let Some(pending) = self.start_request(source, size)? else {
            return Ok(SharedRequest::AtCapacity);
        };
        let load = Rc::new(Load {
            key: key.clone(),
            state: RefCell::new(LoadState::Pending(pending)),
        });
        self.active.insert(key, Rc::downgrade(&load));
        Ok(SharedRequest::Started(load))
    }

    fn finished(&mut self, key: &Rc<LoadKey>, result: &LoadedWithPolicy) {
        self.active.remove(key);
        let Ok((Image::Loaded(image), reuse)) = result else {
            return;
        };
        if key.url.len() > MAX_CACHED_URL_BYTES {
            return;
        }
        match reuse {
            ImageReuse::WhileReferenced => {
                if self.cache.len() == CACHED_IMAGES {
                    self.cache.pop_front();
                }
                self.cache.push_back((key.clone(), image.downgrade()));
            }
            #[cfg(not(target_arch = "wasm32"))]
            ImageReuse::Until(expires) => {
                self.fresh
                    .insert(key.clone(), image.clone(), *expires, Instant::now());
            }
            ImageReuse::Never => {}
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_request(
        &mut self,
        source: ImageSource,
        size: [u32; 2],
    ) -> Result<Option<Pending>, String> {
        if self.worker.is_none() {
            self.worker = Some(start_worker()?);
        }
        let Some(worker) = &self.worker else {
            return Err("Canvas image loader is unavailable".into());
        };
        let (complete, receiver) = mpsc::sync_channel(1);
        let cancellation = Cancellation::default();
        let job = Request {
            source,
            size,
            cancellation: cancellation.clone(),
            complete,
        };
        match worker.try_send(job) {
            Ok(()) => Ok(Some(Pending {
                cancellation: Some(cancellation),
                complete: receiver,
            })),
            Err(mpsc::TrySendError::Full(_)) => Ok(None),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.worker = None;
                Err("Canvas image loader stopped".into())
            }
        }
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    fn start_request(
        &mut self,
        source: ImageSource,
        size: [u32; 2],
    ) -> Result<Option<Pending>, String> {
        let abort = web_sys::AbortController::new().map_err(browser::error_message)?;
        let fetch = abort.clone();
        let cancellation = Cancellation::default();
        let browser_cancellation = cancellation.clone();
        let (complete, receiver) = mpsc::sync_channel(1);
        wasm_bindgen_futures::spawn_local(async move {
            let result = match source {
                ImageSource::Url(url) => match browser::read_source(&url, &fetch.signal()).await {
                    Ok(bytes) => {
                        // The browser manages HTTP freshness when fetching a URL.
                        let reuse = if is_http_url(&url) {
                            ImageReuse::Never
                        } else {
                            ImageReuse::WhileReferenced
                        };
                        load_image(bytes, size).map(|image| (image, reuse))
                    }
                    Err(error) => {
                        fetch.abort();
                        Err(error)
                    }
                },
                ImageSource::Host(source) => source
                    .load(size, browser_cancellation)
                    .await
                    .map(|image| (image, ImageReuse::WhileReferenced)),
            };
            let _ = complete.try_send(result);
        });
        Ok(Some(Pending {
            cancellation: Some(cancellation),
            abort,
            complete: receiver,
        }))
    }

    #[cfg(all(target_arch = "wasm32", not(target_os = "unknown")))]
    fn start_request(&mut self, _: ImageSource, _: [u32; 2]) -> Result<Option<Pending>, String> {
        Err("Canvas image loading requires a native host or browser".into())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn start_worker() -> Result<mpsc::SyncSender<Request>, String> {
    const WORKER_COUNT: usize = 4;
    let (sender, jobs) = mpsc::sync_channel::<Request>(QUEUE_SIZE);
    let jobs = Arc::new(std::sync::Mutex::new(jobs));
    let http = Arc::new(native_http::Http::default());
    for worker in 0..WORKER_COUNT {
        let jobs = jobs.clone();
        let http = http.clone();
        std::thread::Builder::new()
            .name(format!("xrack-canvas-image-{worker}"))
            .spawn(move || {
                loop {
                    // The receiver lock is released before fetching or decoding.
                    let Some(job) = jobs.lock().ok().and_then(|jobs| jobs.recv().ok()) else {
                        return;
                    };
                    if !job.cancellation.is_cancelled() {
                        let result = match job.source {
                            ImageSource::Url(url) => {
                                read_image_source(&http, &url, &job.cancellation).and_then(
                                    |(bytes, reuse)| {
                                        load_image(bytes, job.size).map(|image| (image, reuse))
                                    },
                                )
                            }
                            ImageSource::Host(source) => {
                                pollster::block_on(source.load(job.size, job.cancellation))
                                    .map(|image| (image, ImageReuse::WhileReferenced))
                            }
                        };
                        let _ = job.complete.send(result);
                    }
                }
            })
            .map_err(|error| error.to_string())?;
    }
    Ok(sender)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn is_http_url(source: &str) -> bool {
    source.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn read_image_source(
    http: &native_http::Http,
    source: &str,
    cancellation: &Cancellation,
) -> Result<(Vec<u8>, ImageReuse), String> {
    let locally_reusable = |bytes| (bytes, ImageReuse::WhileReferenced);
    if let Some(data) = data_url_payload(source) {
        return decode_data_url(data, || cancellation.is_cancelled()).map(locally_reusable);
    }
    if is_http_url(source) {
        let request = source.split_once('#').map_or(source, |(url, _)| url);
        return http.read(request, cancellation);
    }
    if let Some((scheme, _)) = source.split_once("://") {
        if !scheme.eq_ignore_ascii_case("file") {
            return Err("unsupported Canvas image URL scheme".into());
        }
        let path = xrack_runtime::canvas_image_file_path(source)?;
        return read_local_image(&path, cancellation).map(locally_reusable);
    }
    read_local_image(Path::new(source), cancellation).map(locally_reusable)
}

#[cfg(not(target_arch = "wasm32"))]
fn read_local_image(path: &Path, cancellation: &Cancellation) -> Result<Vec<u8>, String> {
    let read_file = |path: &Path| {
        if !std::fs::metadata(path)
            .map_err(|error| error.to_string())?
            .is_file()
        {
            return Err("Canvas image must be a regular file".into());
        }
        let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        read_source_bytes(file, || cancellation.is_cancelled())
    };
    let extensionless = path.file_name().is_some_and(|name| {
        let name = name.as_encoded_bytes();
        name.iter()
            .rposition(|&byte| byte == b'.')
            .is_none_or(|dot| dot + 1 == name.len())
    });
    if extensionless
        && std::fs::metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    {
        for &suffix in IMAGE_SUFFIXES {
            let mut name = path.as_os_str().to_os_string();
            name.push(".");
            name.push(suffix);
            let candidate = Path::new(&name);
            if candidate.exists() {
                return read_file(candidate);
            }
        }
    }
    read_file(path)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn read_source_bytes(
    mut reader: impl Read,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 16 * 1024];
    loop {
        if cancelled() {
            return Err("Canvas image request cancelled".into());
        }
        let count = match reader.read(&mut chunk) {
            Ok(0) => return Ok(bytes),
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.to_string()),
        };
        bytes
            .try_reserve(count)
            .map_err(|error| error.to_string())?;
        bytes.extend_from_slice(&chunk[..count]);
    }
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn data_url_payload(source: &str) -> Option<&str> {
    let (scheme, data) = source.split_once(':')?;
    scheme.eq_ignore_ascii_case("data").then_some(data)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn decode_data_url(data: &str, cancelled: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    let (header, data) = data
        .split_once(',')
        .ok_or("invalid Canvas image data URL")?;
    let data = data.split_once('#').map_or(data, |(body, _)| body);
    let base64 = header
        .rsplit_once(';')
        .is_some_and(|(_, flag)| flag.eq_ignore_ascii_case("base64"));
    let reader = PercentDecoded(percent_encoding::percent_decode_str(data));
    if base64 {
        let engine = &base64::engine::general_purpose::STANDARD;
        read_source_bytes(base64::read::DecoderReader::new(reader, engine), cancelled)
    } else {
        read_source_bytes(reader, cancelled)
    }
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
struct PercentDecoded<'a>(percent_encoding::PercentDecode<'a>);

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
impl Read for PercentDecoded<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let mut count = 0;
        for (slot, byte) in out.iter_mut().zip(&mut self.0) {
            *slot = byte;
            count += 1;
        }
        Ok(count)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NativeImageFormat {
    Icns,
    Jpeg2000,
    Heic,
}

impl NativeImageFormat {
    fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"icns") {
            return Some(Self::Icns);
        }
        if bytes.starts_with(b"\0\0\0\x0cjP  \r\n\x87\n") || bytes.starts_with(b"\xff\x4f\xff\x51")
        {
            return Some(Self::Jpeg2000);
        }
        if bytes.get(4..8)? != b"ftyp" {
            return None;
        }
        let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
        let (header, size) = if size == 1 {
            (
                16,
                usize::try_from(u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?)).ok()?,
            )
        } else {
            (8, size as usize)
        };
        let ftyp = bytes.get(header..size)?;
        let major = ftyp.get(..4)?;
        let compatible = ftyp.get(8..)?.chunks_exact(4);
        std::iter::once(major)
            .chain(compatible)
            .any(|brand| {
                matches!(
                    brand,
                    b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"hevm" | b"hevs"
                )
            })
            .then_some(Self::Heic)
    }

    fn mime_type(self) -> &'static str {
        match self {
            Self::Icns => "image/x-icns",
            Self::Jpeg2000 => "image/jp2",
            Self::Heic => "image/heic",
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn unsupported(self) -> String {
        format!("Canvas {} requires Apple Image I/O", self.mime_type())
    }
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn load_image(mut bytes: Vec<u8>, requested: [u32; 2]) -> Loaded {
    if bytes.starts_with(b"%PDF-") {
        #[cfg(all(
            all(target_arch = "wasm32", target_os = "unknown"),
            not(feature = "web-formats")
        ))]
        return Err("this image format requires the web-formats feature".into());
        #[cfg(any(
            not(all(target_arch = "wasm32", target_os = "unknown")),
            feature = "web-formats"
        ))]
        return pdf::load(bytes, requested);
    }
    if bytes.starts_with(b"\x1f\x8b") {
        const MAX_SVGZ_DOCUMENT_BYTES: u64 = 256 * 1024 * 1024;
        let mut svg = Vec::new();
        flate2::read::MultiGzDecoder::new(bytes.as_slice())
            .take(MAX_SVGZ_DOCUMENT_BYTES + 1)
            .read_to_end(&mut svg)
            .map_err(|error| format!("Invalid Canvas SVGZ: {error}"))?;
        if svg.len() as u64 > MAX_SVGZ_DOCUMENT_BYTES {
            return Err("Canvas SVGZ document exceeds the decode budget".into());
        }
        drop(bytes);
        return load_svg(svg, requested);
    }
    if bytes.starts_with(b"icns") {
        #[cfg(all(
            all(target_arch = "wasm32", target_os = "unknown"),
            not(feature = "web-formats")
        ))]
        return Err("this image format requires the web-formats feature".into());
        #[cfg(any(
            not(all(target_arch = "wasm32", target_os = "unknown")),
            feature = "web-formats"
        ))]
        match icns::read_icon(&bytes)? {
            Some(icns::IconImage::Compressed(payload)) => {
                let len = payload.len();
                bytes.copy_within(payload, 0);
                bytes.truncate(len);
                return load_image(bytes, requested);
            }
            Some(icns::IconImage::Legacy(image)) => {
                return normalize_image(DynamicImage::ImageRgba8(image), requested);
            }
            None => {}
        }
    }
    let format = NativeImageFormat::sniff(&bytes);
    if format == Some(NativeImageFormat::Jpeg2000) {
        // Keep the platform's color-profile handling on Apple. The same
        // portable decoder also covers files unavailable to Image I/O.
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Ok(decoded) = apple::decode(NativeImageFormat::Jpeg2000, &bytes) {
            return normalize_image(DynamicImage::ImageRgba8(decoded), requested);
        }
        #[cfg(all(
            all(target_arch = "wasm32", target_os = "unknown"),
            not(feature = "web-formats")
        ))]
        return Err("JPEG 2000 requires the web-formats feature".into());
        #[cfg(any(
            not(all(target_arch = "wasm32", target_os = "unknown")),
            feature = "web-formats"
        ))]
        {
            let decoded = jpeg2000::decode(bytes)?;
            return normalize_image(DynamicImage::ImageRgba8(decoded), requested);
        }
    }
    if let Some(format) = format {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            let decoded = apple::decode(format, &bytes)?;
            return normalize_image(DynamicImage::ImageRgba8(decoded), requested);
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        return Err(format.unsupported());
    }
    if bytes.starts_with(b"/* XPM") {
        let decoded = super::canvas_pixmaps::read_xpm(&bytes)?;
        return normalize_image(DynamicImage::ImageRgba8(decoded), requested);
    }
    // A TGA true-color header can start with the same bytes as a CUR.
    let tga = bytes.ends_with(b"TRUEVISION-XFILE.\0");
    let icon = bytes.starts_with(&[0, 0, 1, 0]) || (!tga && bytes.starts_with(&[0, 0, 2, 0]));
    if icon {
        let Some(count) = bytes.get(4..6) else {
            return Err("missing Canvas icon directory".into());
        };
        let count = usize::from(u16::from_le_bytes([count[0], count[1]]));
        if count == 0 || bytes.len() < 6 + count * 16 {
            return Err("invalid Canvas icon directory".into());
        }
        // Canvas reads the first entry. Its offset stays relative to the full file.
        bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    }
    let mut source = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    if source.format().is_none() {
        if tga {
            source.set_format(ImageFormat::Tga);
        } else if icon {
            source.set_format(ImageFormat::Ico);
        }
    }
    if source.format().is_none() {
        let bytes = source.into_inner().into_inner();
        if let Some(decoded) = super::canvas_bitmaps::read_xbm(&bytes) {
            return normalize_image(DynamicImage::ImageLuma8(decoded?), requested);
        }
        if bytes.starts_with(&[0, 0]) {
            let decoded = super::canvas_bitmaps::read_wbmp(&bytes)?;
            return normalize_image(DynamicImage::ImageLuma8(decoded), requested);
        }
        return load_svg(bytes, requested);
    }
    let mut decoder = source.into_decoder().map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    let natural = xrack_assets::validate_canvas_image_size([width, height])?;
    let size = raster_output_size(natural, requested)?;
    let mut limits = Limits::default();
    limits
        .reserve(decoder.total_bytes())
        .map_err(|error| error.to_string())?;
    decoder
        .set_limits(limits)
        .map_err(|error| error.to_string())?;
    let decoded = DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    encode_raster(decoded, size)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn load_svg(bytes: Vec<u8>, requested: [u32; 2]) -> Loaded {
    let format = xrack_runtime::ImageFormat::Svg;
    let natural = xrack_assets::svg_intrinsic_size(&bytes)?;
    let size = xrack_assets::validate_canvas_image_size(if requested.contains(&0) {
        scaled_size(natural, requested)
    } else {
        requested
    })?;
    if size == natural && size.into_iter().all(|side| side <= MAX_IMAGE_DIMENSION) {
        return Ok(Image::Loaded(LoadedImage::new(format, bytes, size)));
    }
    let mut raster = xrack_assets::rasterize_canvas_svg(&bytes, size)?;
    super::canvas::straight_alpha(&mut raster.rgba);
    if size == natural {
        let [width, height] = size.map(i64::from);
        let pixels = TextureData2D::from_rgba8(width, height, raster.rgba);
        return Ok(Image::Loaded(LoadedImage::from_canvas_raster(
            format, bytes, pixels,
        )));
    }
    loaded_png(size, raster.rgba)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn normalize_image(decoded: DynamicImage, requested: [u32; 2]) -> Loaded {
    let size = raster_output_size([decoded.width(), decoded.height()], requested)?;
    encode_raster(decoded, size)
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn raster_output_size(natural: [u32; 2], requested: [u32; 2]) -> Result<[u32; 2], String> {
    let limits = [requested[0].min(natural[0]), requested[1].min(natural[1])];
    xrack_assets::validate_canvas_image_size(scaled_size(natural, limits))
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn encode_raster(decoded: DynamicImage, size: [u32; 2]) -> Loaded {
    let decoded = if [decoded.width(), decoded.height()] == size {
        decoded
    } else {
        decoded.resize_exact(size[0], size[1], ::image::imageops::FilterType::Triangle)
    };
    loaded_png(size, decoded.into_rgba8().into_raw())
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn loaded_png(size: [u32; 2], rgba: Vec<u8>) -> Loaded {
    if size.into_iter().any(|side| side > MAX_IMAGE_DIMENSION) {
        let mut bytes = Vec::new();
        xrack_assets::write_rgba_png(&mut bytes, size, &rgba)?;
        let [width, height] = size.map(i64::from);
        let pixels = TextureData2D::from_rgba8(width, height, rgba);
        return Ok(Image::Loaded(LoadedImage::from_canvas_raster(
            xrack_runtime::ImageFormat::Png,
            bytes,
            pixels,
        )));
    }
    let bytes = encode(CanvasImageFormat::Standard(ImageFormat::Png), size, rgba)?;
    Ok(Image::Loaded(LoadedImage::new(
        xrack_runtime::ImageFormat::Png,
        bytes,
        size,
    )))
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
fn scaled_size(natural: [u32; 2], requested: [u32; 2]) -> [u32; 2] {
    let scale = requested
        .into_iter()
        .zip(natural)
        .filter(|(limit, _)| *limit != 0)
        .map(|(limit, natural)| f64::from(limit) / f64::from(natural))
        .reduce(f64::min)
        .unwrap_or(1.0);
    natural.map(|dimension| (f64::from(dimension) * scale).round().max(1.0) as u32)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CanvasImageFormat {
    Standard(ImageFormat),
    Native(NativeImageFormat),
    Jpeg2000,
    Jpeg2000Codestream,
    Icns,
    Bitmap(BitmapFormat),
    Pgm,
    Ppm,
    Xpm,
}

impl CanvasImageFormat {
    pub(super) fn from_path(path: &Path) -> Result<Self, String> {
        let suffix = path.extension().and_then(std::ffi::OsStr::to_str);
        if let Some(suffix) = suffix {
            match suffix.to_ascii_lowercase().as_str() {
                "icns" => return Ok(Self::Icns),
                "cur" => return Self::standard(ImageFormat::Ico),
                "jp2" => return Ok(Self::Jpeg2000),
                "j2k" | "j2c" | "jpc" => return Ok(Self::Jpeg2000Codestream),
                "heic" | "heif" => return Self::native(NativeImageFormat::Heic),
                "pbm" => return Ok(Self::Bitmap(BitmapFormat::Pbm)),
                "pgm" => return Ok(Self::Pgm),
                "ppm" => return Ok(Self::Ppm),
                "wbmp" => return Ok(Self::Bitmap(BitmapFormat::Wbmp)),
                "xbm" => return Ok(Self::Bitmap(BitmapFormat::Xbm)),
                "xpm" => return Ok(Self::Xpm),
                _ => {}
            }
        }
        let format = ImageFormat::from_path(path).map_err(|error| error.to_string())?;
        Self::standard(format)
    }

    pub(super) fn from_mime_type(mime: &str) -> Result<Self, String> {
        match mime.to_ascii_lowercase().as_str() {
            "image/x-icns" | "image/icns" | "image/vnd.apple.icns" => Ok(Self::Icns),
            "image/jp2" => Ok(Self::Jpeg2000),
            "image/j2c" | "image/j2k" | "image/x-j2c" => Ok(Self::Jpeg2000Codestream),
            "image/heic" | "image/heif" => Self::native(NativeImageFormat::Heic),
            "image/x-portable-bitmap" => Ok(Self::Bitmap(BitmapFormat::Pbm)),
            "image/x-portable-graymap" => Ok(Self::Pgm),
            "image/x-portable-pixmap" => Ok(Self::Ppm),
            "image/vnd.wap.wbmp" => Ok(Self::Bitmap(BitmapFormat::Wbmp)),
            "image/x-xbitmap" => Ok(Self::Bitmap(BitmapFormat::Xbm)),
            "image/xpm" => Ok(Self::Xpm),
            mime => ImageFormat::from_mime_type(mime)
                .ok_or_else(|| "unsupported Canvas image MIME type".to_owned())
                .and_then(Self::standard),
        }
    }

    fn native(format: NativeImageFormat) -> Result<Self, String> {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            Ok(Self::Native(format))
        } else {
            Err(format!(
                "Canvas {} requires Apple Image I/O",
                format.mime_type()
            ))
        }
    }

    fn standard(format: ImageFormat) -> Result<Self, String> {
        // The Netpbm writers are selected by subtype before this fallback.
        if format != ImageFormat::Pnm && format.writing_enabled() {
            Ok(Self::Standard(format))
        } else {
            Err("unsupported Canvas export format".into())
        }
    }

    pub(super) fn uses_premultiplied_pixels(self) -> bool {
        matches!(self, Self::Pgm | Self::Xpm)
    }

    pub(super) fn mime_type(self) -> &'static str {
        match self {
            Self::Standard(format) => format.to_mime_type(),
            Self::Native(format) => format.mime_type(),
            Self::Jpeg2000 => NativeImageFormat::Jpeg2000.mime_type(),
            Self::Jpeg2000Codestream => "image/j2c",
            Self::Icns => NativeImageFormat::Icns.mime_type(),
            Self::Bitmap(BitmapFormat::Pbm) => "image/x-portable-bitmap",
            Self::Bitmap(BitmapFormat::Wbmp) => "image/vnd.wap.wbmp",
            Self::Bitmap(BitmapFormat::Xbm) => "image/x-xbitmap",
            Self::Pgm => "image/x-portable-graymap",
            Self::Ppm => "image/x-portable-pixmap",
            Self::Xpm => "image/xpm",
        }
    }
}

pub(super) fn encode(
    format: CanvasImageFormat,
    size: [u32; 2],
    rgba: Vec<u8>,
) -> Result<Vec<u8>, String> {
    let mut output = Cursor::new(Vec::new());
    write_image(format, size, rgba, &mut output)?;
    Ok(output.into_inner())
}

pub(super) fn save(
    format: CanvasImageFormat,
    size: [u32; 2],
    rgba: Vec<u8>,
    path: &Path,
) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut output = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    write_image(format, size, rgba, output.as_file_mut())?;
    output.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}

fn write_image(
    format: CanvasImageFormat,
    size: [u32; 2],
    rgba: Vec<u8>,
    mut output: impl Write + Seek,
) -> Result<(), String> {
    if format == CanvasImageFormat::Icns {
        #[cfg(all(
            all(target_arch = "wasm32", target_os = "unknown"),
            not(feature = "web-formats")
        ))]
        return Err("this image format requires the web-formats feature".into());
        #[cfg(any(
            not(all(target_arch = "wasm32", target_os = "unknown")),
            feature = "web-formats"
        ))]
        return icns::encode(size, rgba, output);
    }
    if format == CanvasImageFormat::Jpeg2000 {
        #[cfg(all(
            all(target_arch = "wasm32", target_os = "unknown"),
            not(feature = "web-formats")
        ))]
        return Err("this image format requires the web-formats feature".into());
        #[cfg(any(
            not(all(target_arch = "wasm32", target_os = "unknown")),
            feature = "web-formats"
        ))]
        return jpeg2000::encode(openjp2::J2KFormat::JP2, size, rgba, output);
    }
    if format == CanvasImageFormat::Jpeg2000Codestream {
        #[cfg(all(
            all(target_arch = "wasm32", target_os = "unknown"),
            not(feature = "web-formats")
        ))]
        return Err("this image format requires the web-formats feature".into());
        #[cfg(any(
            not(all(target_arch = "wasm32", target_os = "unknown")),
            feature = "web-formats"
        ))]
        return jpeg2000::encode(openjp2::J2KFormat::J2K, size, rgba, output);
    }
    if let CanvasImageFormat::Native(format) = format {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        return apple::encode(format, size, rgba, output);
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        return Err(format.unsupported());
    }
    if matches!(
        format,
        CanvasImageFormat::Bitmap(_) | CanvasImageFormat::Pgm | CanvasImageFormat::Xpm
    ) {
        let mut output = BufWriter::new(output);
        let result = match format {
            CanvasImageFormat::Bitmap(format) => format.write(size, &rgba, &mut output),
            CanvasImageFormat::Pgm => super::canvas_bitmaps::write_pgm(size, &rgba, &mut output),
            CanvasImageFormat::Xpm => super::canvas_pixmaps::write_xpm(size, &rgba, &mut output),
            _ => return Err("unsupported Canvas export format".into()),
        };
        return result
            .and_then(|()| output.flush())
            .map_err(|error| error.to_string());
    }
    let [width, height] = size;
    let pixels =
        RgbaImage::from_raw(width, height, rgba).ok_or("invalid Canvas image dimensions")?;
    let image = DynamicImage::ImageRgba8(pixels);
    if format == CanvasImageFormat::Ppm {
        use ::image::codecs::pnm::{PnmEncoder, PnmSubtype, SampleEncoding};
        let rgb = image.into_rgb8();
        return PnmEncoder::new(&mut output)
            .with_subtype(PnmSubtype::Pixmap(SampleEncoding::Binary))
            .encode(
                rgb.as_raw().as_slice(),
                width,
                height,
                ::image::ExtendedColorType::Rgb8,
            )
            .map_err(|error| error.to_string());
    }
    let CanvasImageFormat::Standard(format) = format else {
        return Err("unsupported Canvas export format".into());
    };
    let image = if format == ImageFormat::Jpeg {
        DynamicImage::ImageRgb8(image.into_rgb8())
    } else {
        image
    };
    image
        .write_to(&mut output, format)
        .map_err(|error| error.to_string())
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod browser {
    use super::{data_url_payload, decode_data_url};
    use js_sys::{Reflect, Uint8Array};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{AbortSignal, ReadableStreamDefaultReader, RequestInit, Response};

    pub(super) async fn read_source(source: &str, signal: &AbortSignal) -> Result<Vec<u8>, String> {
        if signal.aborted() {
            return Err("Canvas image request cancelled".into());
        }
        if let Some(data) = data_url_payload(source) {
            return decode_data_url(data, || signal.aborted());
        }
        let settings = RequestInit::new();
        settings.set_signal(Some(signal));
        let global = js_sys::global();
        let fetch = if let Some(window) = global.dyn_ref::<web_sys::Window>() {
            window.fetch_with_str_and_init(source, &settings)
        } else if let Some(worker) = global.dyn_ref::<web_sys::WorkerGlobalScope>() {
            worker.fetch_with_str_and_init(source, &settings)
        } else {
            return Err("Canvas image loading requires a browser window or worker".into());
        };
        let response: Response = JsFuture::from(fetch)
            .await
            .and_then(JsCast::dyn_into)
            .map_err(error_message)?;
        if !response.ok() {
            return Err(format!(
                "Canvas image request returned HTTP {}",
                response.status()
            ));
        }
        let body = response.body().ok_or("Canvas image response has no body")?;
        let reader: ReadableStreamDefaultReader = body
            .get_reader()
            .dyn_into()
            .map_err(|_| "Canvas image response has no byte stream reader")?;
        let mut bytes = Vec::new();
        let done = JsValue::from_str("done");
        let value = JsValue::from_str("value");
        loop {
            let chunk = JsFuture::from(reader.read()).await.map_err(error_message)?;
            if Reflect::get(&chunk, &done)
                .map_err(error_message)?
                .as_bool()
                == Some(true)
            {
                return Ok(bytes);
            }
            let chunk: Uint8Array = Reflect::get(&chunk, &value)
                .and_then(JsCast::dyn_into)
                .map_err(error_message)?;
            let offset = bytes.len();
            let size = chunk.length() as usize;
            bytes.try_reserve(size).map_err(|error| error.to_string())?;
            bytes.resize(offset + size, 0);
            chunk.copy_to(&mut bytes[offset..]);
        }
    }

    pub(super) fn error_message(error: JsValue) -> String {
        error
            .as_string()
            .or_else(|| {
                Reflect::get(&error, &JsValue::from_str("message"))
                    .ok()
                    .and_then(|message| message.as_string())
            })
            .unwrap_or_else(|| "Canvas browser image loading failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_svg_preserves_renderable_source_and_supports_raster_size() -> Result<(), String> {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8" fill="red"/></svg>"#;
        let mut compressor = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        compressor
            .write_all(svg)
            .map_err(|error| error.to_string())?;
        let compressed = compressor.finish().map_err(|error| error.to_string())?;
        let image = xrack_runtime::ImageAsset::from(load_image(compressed.clone(), [0, 0])?);
        assert_eq!(image.size(), [16, 8]);
        let source = image.pixels().ok_or("missing SVGZ image")?;
        assert_eq!(source.format, xrack_runtime::ImageFormat::Svg);
        assert_eq!(source.bytes, svg);
        let image = xrack_runtime::ImageAsset::from(load_image(compressed.clone(), [16, 4])?);
        assert_eq!(image.size(), [16, 4]);
        let scaled = image.pixels().ok_or("missing scaled SVGZ pixels")?;
        assert_eq!(
            &xrack_assets::decode_png(scaled.bytes)?.rgba[..4],
            &[255, 0, 0, 255]
        );
        assert!(load_image(compressed[..compressed.len() - 1].to_vec(), [0, 0]).is_err());
        Ok(())
    }

    #[test]
    fn cur_save_suffix_uses_the_ico_writer() -> Result<(), String> {
        let format = CanvasImageFormat::from_path(Path::new("pointer.CUR"))?;
        let encoded = encode(format, [16, 8], [12, 35, 82, 255].repeat(16 * 8))?;
        assert!(encoded.starts_with(b"\0\0\x01\0"));
        assert_eq!(load_image(encoded, [0, 0])?.size(), [16, 8]);
        Ok(())
    }
}

use crate::{Image, ImageFormat, InvalidNineSlice, NineSlice, TextureData2D};
use std::{
    fmt,
    rc::Rc,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

/// The image value accepted by layout, rendering, and playback.
#[derive(Clone, Debug)]
pub enum ImageAsset {
    Embedded(Image),
    Loaded(LoadedImage),
    Animated(Rc<LoadedAnimation>),
}

impl PartialEq for ImageAsset {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Embedded(left), Self::Embedded(right)) => left == right,
            (Self::Loaded(left), Self::Loaded(right)) => left == right,
            (Self::Animated(left), Self::Animated(right)) => {
                Rc::ptr_eq(left, right) || left == right
            }
            (Self::Embedded(Image::Animated(embedded)), Self::Animated(loaded))
            | (Self::Animated(loaded), Self::Embedded(Image::Animated(embedded))) => {
                embedded.matches_loaded(loaded)
            }
            (Self::Embedded(Image::LoadedAnimation(embedded)), Self::Animated(loaded))
            | (Self::Animated(loaded), Self::Embedded(Image::LoadedAnimation(embedded))) => {
                embedded == loaded.as_ref()
            }
            (Self::Loaded(_), Self::Embedded(_)) | (Self::Embedded(_), Self::Loaded(_)) => {
                let (Some(left), Some(right)) = (self.pixels(), other.pixels()) else {
                    return false;
                };
                self.sampling_region() == other.sampling_region()
                    && self.keeps_recent_texture() == other.keeps_recent_texture()
                    && left.format == right.format
                    && left.size == right.size
                    && left.edges == right.edges
                    && left.bytes == right.bytes
            }
            _ => false,
        }
    }
}

impl Eq for ImageAsset {}

impl Default for ImageAsset {
    fn default() -> Self {
        Self::Embedded(Image::Empty)
    }
}

impl From<Image> for ImageAsset {
    fn from(image: Image) -> Self {
        match image {
            Image::Loaded(image) => Self::Loaded(image),
            Image::LoadedAnimation(animation) => Self::Animated(Rc::new(animation)),
            embedded => Self::Embedded(embedded),
        }
    }
}

impl From<ImageAsset> for Image {
    fn from(asset: ImageAsset) -> Self {
        match asset {
            ImageAsset::Embedded(image) => image,
            ImageAsset::Loaded(image) => Self::Loaded(image),
            ImageAsset::Animated(animation) => {
                Self::LoadedAnimation(Rc::unwrap_or_clone(animation))
            }
        }
    }
}

impl crate::Value {
    /// Return a typed Rust image for host inputs and file-backed UI assets.
    /// A loaded animation retains its complete timeline across the boundary.
    #[doc(hidden)]
    pub fn host_image(&self) -> Option<Image> {
        match self {
            Self::Image(image) => Some(image.clone()),
            Self::ImageAsset(asset) => Some(asset.clone().into()),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct LoadedImage {
    source: Arc<LoadedImageSource>,
    edges: Option<NineSlice>,
    keep_recent_texture: bool,
    sampling_clip: Option<[f32; 4]>,
}

#[doc(hidden)]
pub struct WeakLoadedImage {
    source: Weak<LoadedImageSource>,
    edges: Option<NineSlice>,
    keep_recent_texture: bool,
    sampling_clip: Option<[f32; 4]>,
}

impl WeakLoadedImage {
    pub fn upgrade(&self) -> Option<LoadedImage> {
        Some(LoadedImage {
            source: self.source.upgrade()?,
            edges: self.edges,
            keep_recent_texture: self.keep_recent_texture,
            sampling_clip: self.sampling_clip,
        })
    }
}

struct LoadedImageSource {
    id: u64,
    format: ImageFormat,
    data: ImageStorage,
    size: [u32; 2],
    sampling_window: Option<[u32; 4]>,
}

enum ImageStorage {
    Bytes(Vec<u8>, Option<TextureData2D>),
    Texture(TextureData2D),
}

impl LoadedImage {
    pub fn new(format: ImageFormat, bytes: Vec<u8>, size: [u32; 2]) -> Self {
        Self::from_parts(format, ImageStorage::Bytes(bytes, None), size, None)
    }

    /// View immutable texture pixels directly, retaining their allocation for
    /// image, sprite, tile map and canvas consumers.
    pub fn from_texture(pixels: TextureData2D) -> Option<Self> {
        if !pixels.is_valid() {
            return None;
        }
        let size = [pixels.width() as u32, pixels.height() as u32];
        Some(Self::from_parts(
            ImageFormat::Rgba8,
            ImageStorage::Texture(pixels),
            size,
            None,
        ))
    }

    /// Create an image from tightly packed, straight-alpha RGBA8 pixels.
    pub fn from_rgba8(size: [u32; 2], rgba: Vec<u8>) -> Option<Self> {
        Self::rgba8(size, rgba, None)
    }

    /// Display a pixel window within RGBA8 data. The surrounding pixels remain
    /// available to the texture sampler. Adjacent windows share hard edges.
    pub fn from_rgba8_window(size: [u32; 2], rgba: Vec<u8>, window: [u32; 4]) -> Option<Self> {
        let [x, y, width, height] = window;
        if width == 0
            || height == 0
            || x.checked_add(width).is_none_or(|end| end > size[0])
            || y.checked_add(height).is_none_or(|end| end > size[1])
        {
            return None;
        }
        Self::rgba8(size, rgba, Some(window))
    }

    fn rgba8(size: [u32; 2], rgba: Vec<u8>, window: Option<[u32; 4]>) -> Option<Self> {
        let [width, height] = size;
        (TextureData2D::accepts_size(size)
            && rgba.len() as u64 == u64::from(width) * u64::from(height) * 4)
            .then(|| {
                Self::from_parts(
                    ImageFormat::Rgba8,
                    ImageStorage::Bytes(rgba, None),
                    size,
                    window,
                )
            })
    }

    #[doc(hidden)]
    pub fn sampling_window(&self) -> Option<[u32; 4]> {
        self.source.sampling_window
    }

    #[doc(hidden)]
    pub fn from_canvas_raster(format: ImageFormat, bytes: Vec<u8>, pixels: TextureData2D) -> Self {
        let size = [pixels.width() as u32, pixels.height() as u32];
        Self::from_parts(format, ImageStorage::Bytes(bytes, Some(pixels)), size, None)
    }

    #[expect(
        clippy::expect_used,
        reason = "loaded image IDs must stay unique even if the counter reaches its limit"
    )]
    fn from_parts(
        format: ImageFormat,
        data: ImageStorage,
        size: [u32; 2],
        sampling_window: Option<[u32; 4]>,
    ) -> Self {
        static NEXT_IMAGE: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_IMAGE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("loaded image identity exhausted");
        Self {
            source: Arc::new(LoadedImageSource {
                id,
                format,
                data,
                size,
                sampling_window,
            }),
            edges: None,
            keep_recent_texture: false,
            sampling_clip: None,
        }
    }

    /// Allow a renderer to retain this texture briefly after it leaves the frame.
    pub fn with_recent_texture(mut self) -> Self {
        self.keep_recent_texture = true;
        self
    }

    /// Display a normalized subrectangle of this image's current sampling
    /// region. The new view shares its backing texture and uses hard edges.
    pub fn with_sampling_clip(mut self, [left, top, right, bottom]: [f64; 4]) -> Option<Self> {
        let [width, height] = self.size();
        if self.source.format != ImageFormat::Rgba8
            || self.edges.is_some()
            || ![left, top, right, bottom]
                .iter()
                .all(|v| (0.0..=1.0).contains(v))
            || left >= right
            || top >= bottom
        {
            return None;
        }
        let [x, y, w, h] = self
            .sampling_region()
            .unwrap_or([0.0, 0.0, width as f32, height as f32])
            .map(f64::from);
        let region = [
            (x + w * left) as f32,
            (y + h * top) as f32,
            (w * (right - left)) as f32,
            (h * (bottom - top)) as f32,
        ];
        if region[2] <= 0.0 || region[3] <= 0.0 {
            return None;
        }
        self.sampling_clip = Some(region);
        Some(self)
    }

    #[doc(hidden)]
    pub fn sampling_region(&self) -> Option<[f32; 4]> {
        self.sampling_clip
            .or_else(|| self.sampling_window().map(|rect| rect.map(|v| v as f32)))
    }

    pub fn size(&self) -> [u32; 2] {
        self.source.size
    }

    #[doc(hidden)]
    pub fn downgrade(&self) -> WeakLoadedImage {
        WeakLoadedImage {
            source: Arc::downgrade(&self.source),
            edges: self.edges,
            keep_recent_texture: self.keep_recent_texture,
            sampling_clip: self.sampling_clip,
        }
    }

    #[doc(hidden)]
    pub fn canvas_pixels(&self) -> Option<&TextureData2D> {
        match &self.source.data {
            ImageStorage::Bytes(_, canvas) => canvas.as_ref(),
            ImageStorage::Texture(pixels) => Some(pixels),
        }
    }

    pub(crate) fn with_nine_slice(mut self, edges: NineSlice) -> Result<Self, InvalidNineSlice> {
        if self.sampling_region().is_some() || !edges.fits(self.source.size) {
            return Err(InvalidNineSlice);
        }
        self.edges = Some(edges);
        Ok(self)
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        match &self.source.data {
            ImageStorage::Bytes(bytes, _) => bytes,
            ImageStorage::Texture(pixels) => pixels.rgba(),
        }
    }
}

impl PartialEq for LoadedImage {
    fn eq(&self, other: &Self) -> bool {
        self.edges == other.edges
            && self.keep_recent_texture == other.keep_recent_texture
            && self.sampling_clip == other.sampling_clip
            && (Arc::ptr_eq(&self.source, &other.source)
                || (self.source.size == other.source.size
                    && self.source.format == other.source.format
                    && self.sampling_window() == other.sampling_window()
                    && self.bytes() == other.bytes()))
    }
}

impl Eq for LoadedImage {}

impl fmt::Debug for LoadedImage {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("LoadedImage")
            .field("format", &self.source.format)
            .field("size", &self.source.size)
            .field("edges", &self.edges)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedAnimation {
    pub(crate) size: [u32; 2],
    pub(crate) frames: Arc<[(u32, LoadedImage)]>,
    pub(crate) plays: u32,
}

impl LoadedAnimation {
    pub fn new(size: [u32; 2], frames: Vec<(u32, Vec<u8>)>, plays: u32) -> Self {
        Self {
            size,
            frames: frames
                .into_iter()
                .map(|(end, bytes)| (end, LoadedImage::new(ImageFormat::Png, bytes, size)))
                .collect(),
            plays,
        }
    }

    #[doc(hidden)]
    pub fn frames(&self) -> impl ExactSizeIterator<Item = (u32, &[u8])> {
        self.frames.iter().map(|(end, frame)| (*end, frame.bytes()))
    }
}

/// Identity for a cache entry. Loaded assets can outlive their original scene
/// without making a later allocation at the same address hit an old texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageIdentity {
    Embedded(usize),
    Loaded(u64),
}

pub struct ImagePixels<'a> {
    pub identity: ImageIdentity,
    pub format: ImageFormat,
    pub bytes: &'a [u8],
    pub size: [u32; 2],
    pub edges: Option<NineSlice>,
}

impl ImageAsset {
    #[doc(hidden)]
    pub fn canvas_pixels(&self) -> Option<&TextureData2D> {
        match self {
            Self::Loaded(image) | Self::Embedded(Image::Loaded(image)) => image.canvas_pixels(),
            _ => None,
        }
    }

    pub fn size(&self) -> [u32; 2] {
        match self {
            Self::Embedded(image) => image.size(),
            Self::Loaded(image) => image.source.size,
            Self::Animated(animation) => animation.size,
        }
    }

    pub fn frame_count(&self) -> usize {
        match self {
            Self::Embedded(image) => image.frame_count(),
            Self::Loaded(_) => 1,
            Self::Animated(animation) => animation.frames.len(),
        }
    }

    pub fn frame(&self, index: usize) -> Self {
        match self {
            Self::Embedded(image) => image.clone().frame(index).into(),
            Self::Loaded(_) => self.clone(),
            Self::Animated(animation) => animation
                .frames
                .get(index)
                .or_else(|| animation.frames.first())
                .map_or_else(Self::default, |(_, image)| Self::Loaded(image.clone())),
        }
    }

    pub fn with_nine_slice(self, edges: NineSlice) -> Result<Self, InvalidNineSlice> {
        match self {
            Self::Embedded(image) => image.with_nine_slice(edges).map(Self::Embedded),
            Self::Loaded(image) => image.with_nine_slice(edges).map(Self::Loaded),
            _ => Err(InvalidNineSlice),
        }
    }

    #[doc(hidden)]
    pub fn sampling_window(&self) -> Option<[u32; 4]> {
        match self {
            Self::Loaded(image) => image.sampling_window(),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn sampling_region(&self) -> Option<[f32; 4]> {
        match self {
            Self::Loaded(image) => image.sampling_region(),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn keeps_recent_texture(&self) -> bool {
        matches!(self, Self::Loaded(image) if image.keep_recent_texture)
    }

    pub fn pixels(&self) -> Option<ImagePixels<'_>> {
        let (identity, format, bytes, size, edges) = match self {
            Self::Embedded(Image::Embedded {
                format,
                bytes,
                size,
            }) => (
                ImageIdentity::Embedded(bytes.as_ptr() as usize),
                *format,
                *bytes,
                *size,
                None,
            ),
            Self::Embedded(Image::NineSliced {
                format,
                bytes,
                size,
                edges,
            }) => (
                ImageIdentity::Embedded(bytes.as_ptr() as usize),
                *format,
                *bytes,
                *size,
                Some(*edges),
            ),
            Self::Loaded(image) => (
                ImageIdentity::Loaded(image.source.id),
                image.source.format,
                image.bytes(),
                image.source.size,
                image.edges,
            ),
            _ => return None,
        };
        Some(ImagePixels {
            identity,
            format,
            bytes,
            size,
            edges,
        })
    }
}

#[test]
fn texture_views_share_storage_and_compare_by_content() {
    let t = TextureData2D::from_rgba8(2, 1, vec![2; 8]);
    let view = LoadedImage::from_texture(t.clone()).unwrap();
    assert!(std::ptr::eq(view.bytes(), t.rgba()));
    assert_eq!(view.canvas_pixels(), Some(&t));
    assert_eq!(view, LoadedImage::from_rgba8([2, 1], vec![2; 8]).unwrap());
    assert_ne!(
        view,
        LoadedImage::from_texture(TextureData2D::from_rgba8(2, 1, vec![3; 8])).unwrap()
    );
    drop(t);
    assert_eq!(view.bytes(), &[2; 8]);
    assert!(LoadedImage::from_texture(Default::default()).is_none());
}

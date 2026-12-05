//! Immutable RGBA8 images prepared from reactive pixel models.

use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, OnceLock, Weak},
};

use super::material::{
    MAX_MESH_TEXTURE_DIMENSION, MeshImage, MeshTexture, SceneTexture, TextureColorSpace,
    TextureFilter, TextureSampling, TextureTransform, mip_color_decode, mip_encode, mip_extents,
};
use crate::{Transform2D, VecModel};

type SnapshotCache<const D: usize, T> = RefCell<VecDeque<(((u64, u64), [u32; D]), Weak<T>)>>;

thread_local! {
    static TEXTURES: SnapshotCache<2, MeshImage> =
        const { RefCell::new(VecDeque::new()) };
    static VOLUMES: SnapshotCache<3, VolumeImage3D> =
        const { RefCell::new(VecDeque::new()) };
}

fn snapshot<const D: usize, T: 'static>(
    cache: &'static std::thread::LocalKey<SnapshotCache<D, T>>,
    size: [u32; D],
    count: usize,
    pixels: &VecModel<i64>,
    image: impl FnOnce(&VecModel<i64>) -> Option<T>,
) -> Option<Arc<T>> {
    if pixels.len() != count {
        return None;
    }
    let key = (pixels.contents_stamp(), size);
    if let Some(cached) = cache.with_borrow(|textures| {
        textures
            .iter()
            .find(|(id, _)| *id == key)
            .and_then(|(_, image)| image.upgrade())
    }) {
        return Some(cached);
    }
    let image = Arc::new(image(pixels)?);
    cache.with_borrow_mut(|textures| {
        textures.retain(|(id, value)| *id != key && value.strong_count() != 0);
        textures.truncate(31);
        textures.push_front((key, Arc::downgrade(&image)));
    });
    Some(image)
}

fn copy_model_bytes(pixels: &VecModel<i64>, count: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(count).ok()?;
    pixels.visit_rows_untracked(count, |_, _, value| {
        if let Ok(byte) = u8::try_from(*value) {
            bytes.push(byte);
        }
    });
    (bytes.len() == count).then_some(bytes)
}

/// A snapshot of top-to-bottom RGBA8 pixels with straight alpha.
#[derive(Clone, Default)]
pub struct TextureData2D(Option<Arc<MeshImage>>, Option<Arc<TextureSourceSettings>>);

#[derive(Debug, PartialEq)]
pub(super) struct TextureSourceSettings {
    pub sampling: TextureSampling,
    pub uv_slot: u8,
    pub transform: TextureTransform,
}

impl TextureData2D {
    pub(super) fn from_mesh_texture(texture: &MeshTexture) -> Self {
        Self(
            Some(Arc::clone(&texture.image)),
            Some(Arc::new(TextureSourceSettings {
                sampling: texture.sampling,
                uv_slot: texture.uv_slot,
                transform: texture.transform,
            })),
        )
    }

    pub(super) fn source_settings(&self) -> Option<&TextureSourceSettings> {
        self.1.as_deref()
    }

    fn sampling(&self) -> TextureSampling {
        self.source_settings().map_or_else(
            || SceneTexture::default().sampling(),
            |source| source.sampling,
        )
    }

    pub fn wrap_u(&self) -> String {
        self.sampling().wrap[0].name().into()
    }

    pub fn wrap_v(&self) -> String {
        self.sampling().wrap[1].name().into()
    }

    pub fn min_filter(&self) -> String {
        self.sampling().min_filter.name().into()
    }

    pub fn mag_filter(&self) -> String {
        self.sampling().mag_filter.name().into()
    }

    pub fn mip_filter(&self) -> String {
        self.sampling()
            .mip_filter
            .map_or("none", TextureFilter::name)
            .into()
    }

    pub fn max_anisotropy(&self) -> i64 {
        i64::from(self.sampling().max_anisotropy)
    }

    /// The prepared mesh UV slot. Imported assets may repack the original glTF sets.
    pub fn uv_set(&self) -> i64 {
        self.source_settings()
            .map_or(0, |source| i64::from(source.uv_slot))
    }

    /// The transform applied to the texture's normalized UV coordinates.
    pub fn uv_transform(&self) -> Transform2D {
        let [[a, c, x], [b, d, y]] = self
            .source_settings()
            .map_or(TextureTransform::IDENTITY, |source| source.transform)
            .rows;
        Transform2D::from_coefficients([a, b, c, d, x, y].map(f64::from))
    }

    /// RGBA8 snapshots must fit within a signed 32-bit byte length.
    pub const MAX_PIXELS: u32 = i32::MAX as u32 / 4;

    /// The largest possible side of a one-row or one-column image.
    pub const MAX_DIMENSION: u32 = Self::MAX_PIXELS;

    pub fn accepts_size([width, height]: [u32; 2]) -> bool {
        width != 0
            && height != 0
            && u64::from(width) * u64::from(height) <= u64::from(Self::MAX_PIXELS)
    }

    /// Create a straight-alpha RGBA8 snapshot filled with transparent black.
    pub fn transparent(width: i64, height: i64) -> Self {
        let Some(size) = Self::dimensions(width, height) else {
            return Self::default();
        };
        let len = Self::byte_len(size);
        let mut pixels = Vec::new();
        if pixels.try_reserve_exact(len).is_err() {
            return Self::default();
        }
        pixels.resize(len, 0);
        Self(Some(Arc::new(MeshImage::from_rgba(size, pixels))), None)
    }

    pub fn from_rgba8(width: i64, height: i64, pixels: Vec<u8>) -> Self {
        Self(
            Self::dimensions(width, height)
                .filter(|size| Self::byte_len(*size) == pixels.len())
                .map(|size| MeshImage::from_rgba(size, pixels))
                .map(Arc::new),
            None,
        )
    }

    pub fn from_ints(width: i64, height: i64, pixels: &[i64]) -> Self {
        let Some(size) = Self::dimensions(width, height) else {
            return Self::default();
        };
        if pixels.len() != Self::byte_len(size) {
            return Self::default();
        }
        let pixels = pixels
            .iter()
            .copied()
            .map(u8::try_from)
            .collect::<Result<Vec<_>, _>>();
        Self(
            pixels
                .ok()
                .map(|pixels| MeshImage::from_rgba(size, pixels))
                .map(Arc::new),
            None,
        )
    }

    pub fn from_model(width: i64, height: i64, pixels: &VecModel<i64>) -> Self {
        let Some(size) = Self::dimensions(width, height) else {
            return Self::default();
        };
        let count = Self::byte_len(size);
        Self(
            snapshot(&TEXTURES, size, count, pixels, |pixels| {
                let bytes = match pixels.packed_bytes() {
                    Some(bytes) => bytes?,
                    None => Arc::new(copy_model_bytes(pixels, count)?),
                };
                Some(MeshImage::from_shared_rgba(size, bytes))
            }),
            None,
        )
    }

    fn dimensions(width: i64, height: i64) -> Option<[u32; 2]> {
        let size = [u32::try_from(width).ok()?, u32::try_from(height).ok()?];
        Self::accepts_size(size).then_some(size)
    }

    fn byte_len([width, height]: [u32; 2]) -> usize {
        width as usize * height as usize * 4
    }

    pub fn is_valid(&self) -> bool {
        self.0.is_some()
    }

    pub fn width(&self) -> i64 {
        self.0
            .as_ref()
            .map_or(0, |image| i64::from(image.size()[0]))
    }

    pub fn height(&self) -> i64 {
        self.0
            .as_ref()
            .map_or(0, |image| i64::from(image.size()[1]))
    }

    /// The GPU material image when both dimensions are within the mesh texture limit.
    pub fn image(&self) -> Option<Arc<MeshImage>> {
        self.0
            .as_ref()
            .filter(|image| {
                image
                    .size()
                    .into_iter()
                    .all(|side| side <= MAX_MESH_TEXTURE_DIMENSION)
            })
            .cloned()
    }

    /// The backing pixels, including CPU images larger than a material texture.
    #[doc(hidden)]
    pub fn pixel_image(&self) -> Option<Arc<MeshImage>> {
        self.0.clone()
    }

    /// Row-major RGBA8 bytes, including for snapshots wider than a texture.
    pub fn rgba(&self) -> &[u8] {
        self.0.as_ref().map_or(&[], |image| image.rgba())
    }

    pub fn pixel(&self, x: i64, y: i64) -> crate::Color {
        let Some(image) = &self.0 else {
            return crate::Color(0);
        };
        let [width, height] = image.size();
        if !(0..i64::from(width)).contains(&x) || !(0..i64::from(height)).contains(&y) {
            return crate::Color(0);
        }
        let offset = (y as usize * width as usize + x as usize) * 4;
        image
            .rgba()
            .get(offset..offset + 4)
            .and_then(|pixel| pixel.try_into().ok())
            .map_or(crate::Color(0), |pixel| {
                crate::Color(u32::from_be_bytes(pixel))
            })
    }

    /// Share packed row-major RGBA bytes with an editable model. A write
    /// detaches the model's bytes if an immutable texture still owns them.
    pub fn rgba_bytes(&self) -> crate::VecModel<i64> {
        self.0
            .as_ref()
            .and_then(|image| image.shared_rgba())
            .map_or_else(crate::VecModel::default, crate::VecModel::from_packed_bytes)
    }
}

impl PartialEq for TextureData2D {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right) && self.1 == other.1,
            (None, None) => true,
            _ => false,
        }
    }
}

impl std::fmt::Debug for TextureData2D {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TextureData2D")
            .field("width", &self.width())
            .field("height", &self.height())
            .finish()
    }
}

/// An immutable stack of RGBA8 slices, with X changing fastest and Z slowest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextureData3D(Option<Arc<VolumeImage3D>>);

impl TextureData3D {
    pub const MAX_DIMENSION: u32 = 256;
    pub const MAX_BYTES: usize = 16 * 1024 * 1024;

    fn dimensions(width: i64, height: i64, depth: i64) -> Option<([u32; 3], usize)> {
        let size = [
            u32::try_from(width).ok()?,
            u32::try_from(height).ok()?,
            u32::try_from(depth).ok()?,
        ];
        if size
            .iter()
            .any(|side| !(1..=Self::MAX_DIMENSION).contains(side))
        {
            return None;
        }
        let count = size
            .into_iter()
            .map(|side| side as usize)
            .product::<usize>()
            * 4;
        (count <= Self::MAX_BYTES).then_some((size, count))
    }

    pub fn from_rgba8(width: i64, height: i64, depth: i64, voxels: Vec<u8>) -> Self {
        let Some((size, count)) = Self::dimensions(width, height, depth) else {
            return Self::default();
        };
        Self(VolumeImage3D::new(size, count, voxels).map(Arc::new))
    }

    pub fn from_ints(width: i64, height: i64, depth: i64, voxels: &[i64]) -> Self {
        let Some((size, count)) = Self::dimensions(width, height, depth) else {
            return Self::default();
        };
        if voxels.len() != count {
            return Self::default();
        }
        let voxels = voxels
            .iter()
            .copied()
            .map(u8::try_from)
            .collect::<Result<Vec<_>, _>>();
        Self(
            voxels
                .ok()
                .and_then(|bytes| VolumeImage3D::new(size, count, bytes))
                .map(Arc::new),
        )
    }

    pub fn from_model(width: i64, height: i64, depth: i64, voxels: &VecModel<i64>) -> Self {
        let Some((size, count)) = Self::dimensions(width, height, depth) else {
            return Self::default();
        };
        Self(snapshot(&VOLUMES, size, count, voxels, |voxels| {
            VolumeImage3D::new(size, count, copy_model_bytes(voxels, count)?)
        }))
    }

    pub fn is_valid(&self) -> bool {
        self.0.is_some()
    }
    pub fn width(&self) -> i64 {
        self.0
            .as_ref()
            .map_or(0, |image| i64::from(image.size()[0]))
    }
    pub fn height(&self) -> i64 {
        self.0
            .as_ref()
            .map_or(0, |image| i64::from(image.size()[1]))
    }
    pub fn depth(&self) -> i64 {
        self.0
            .as_ref()
            .map_or(0, |image| i64::from(image.size()[2]))
    }
    pub fn image(&self) -> Option<Arc<VolumeImage3D>> {
        self.0.clone()
    }
}

#[doc(hidden)]
pub struct VolumeImage3D {
    size: [u32; 3],
    rgba: Box<[u8]>,
    mips: [OnceLock<Box<[u8]>>; 2],
}

impl VolumeImage3D {
    fn new(size: [u32; 3], count: usize, bytes: Vec<u8>) -> Option<Self> {
        (bytes.len() == count).then(|| Self {
            size,
            rgba: bytes.into_boxed_slice(),
            mips: Default::default(),
        })
    }

    pub fn size(&self) -> [u32; 3] {
        self.size
    }
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn mip_extents(&self) -> impl Iterator<Item = [u32; 3]> + use<> {
        mip_extents(self.size)
    }

    pub fn prepare_mips(&self, color: TextureColorSpace) -> &[u8] {
        self.mips[color.slot()].get_or_init(|| {
            let decode = mip_color_decode(color);
            let mut chain = Vec::with_capacity(self.mip_extents().map(volume_bytes).sum());
            let mut previous = self.size;
            let mut previous_start = 0;
            for size in self.mip_extents() {
                let start = chain.len();
                chain.resize(start + volume_bytes(size), 0);
                let (levels, output) = chain.split_at_mut(start);
                let pixels = if levels.is_empty() {
                    self.rgba()
                } else {
                    &levels[previous_start..]
                };
                reduce_volume(pixels, previous, output, size, decode.as_ref());
                previous = size;
                previous_start = start;
            }
            chain.into_boxed_slice()
        })
    }
}

fn volume_bytes(size: [u32; 3]) -> usize {
    size.into_iter()
        .map(|side| side as usize)
        .product::<usize>()
        * 4
}

fn weighted_voxels(index: u32, source: u32, target: u32) -> impl Iterator<Item = (u32, u32)> {
    let start = index * source;
    let end = start + source;
    (start / target..end.div_ceil(target)).map(move |voxel| {
        let weight = end.min((voxel + 1) * target) - start.max(voxel * target);
        (voxel, weight)
    })
}

fn reduce_volume(
    pixels: &[u8],
    [width, height, depth]: [u32; 3],
    output: &mut [u8],
    [next_width, next_height, next_depth]: [u32; 3],
    decode: Option<&[f32; 256]>,
) {
    let area = (width * height * depth) as f32;
    let plane = next_width * next_height;
    let (pixels, _) = pixels.as_chunks::<4>();
    let (output, _) = output.as_chunks_mut::<4>();
    for (index, voxel) in (0u32..).zip(output) {
        let x = index % next_width;
        let y = index % plane / next_width;
        let z = index / plane;
        let mut sum = [0.0; 4];
        for (z, z_weight) in weighted_voxels(z, depth, next_depth) {
            for (y, y_weight) in weighted_voxels(y, height, next_height) {
                for (x, x_weight) in weighted_voxels(x, width, next_width) {
                    let weight = (x_weight * y_weight * z_weight) as f32;
                    let [r, g, b, a] = pixels[(x + width * (y + height * z)) as usize];
                    let rgb = [r, g, b].map(|v| decode.map_or(f32::from(v), |lut| lut[v as usize]));
                    for (sum, value) in sum.iter_mut().zip([rgb[0], rgb[1], rgb[2], f32::from(a)]) {
                        *sum += value * weight;
                    }
                }
            }
        }
        for (channel, (out, value)) in voxel.iter_mut().zip(sum).enumerate() {
            *out = mip_encode(value / area, decode.is_some() && channel < 3);
        }
    }
}

impl PartialEq for VolumeImage3D {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
impl Eq for VolumeImage3D {}
impl std::fmt::Debug for VolumeImage3D {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VolumeImage3D")
            .field("size", &self.size)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_mips_include_the_last_slice_and_filter_color_in_linear_light() {
        let texture = TextureData3D::from_rgba8(
            1,
            1,
            3,
            vec![0, 0, 0, 0, 255, 255, 255, 128, 255, 255, 255, 255],
        );
        let volume = texture.image().unwrap();
        assert_eq!(volume.mip_extents().collect::<Vec<_>>(), [[1, 1, 1]]);
        assert_eq!(
            volume.prepare_mips(TextureColorSpace::Linear),
            [170, 170, 170, 128]
        );
        assert_eq!(
            volume.prepare_mips(TextureColorSpace::Srgb),
            [213, 213, 213, 128]
        );
    }

    #[test]
    fn volume_snapshots_keep_slice_order_and_apply_bounds() {
        let voxels = VecModel::from(vec![17, 34, 68, 85, 102, 119, 136, 153]);
        let before = TextureData3D::from_model(1, 1, 2, &voxels);
        assert_eq!(before.depth(), 2);
        assert_eq!(before, TextureData3D::from_model(1, 1, 2, &voxels));
        assert!(voxels.set_row(4, 255));
        let after = TextureData3D::from_model(1, 1, 2, &voxels);
        assert_eq!(before.image().unwrap().rgba()[4], 102);
        assert_eq!(after.image().unwrap().rgba()[4], 255);
        assert!(!TextureData3D::from_model(1, 1, 0, &voxels).is_valid());
        assert!(!TextureData3D::from_model(256, 256, 256, &voxels).is_valid());
    }

    #[test]
    fn pixel_snapshots_follow_model_revisions_and_validate_all_channels() {
        let pixels = VecModel::from(vec![18, 42, 70, 255]);
        let before = TextureData2D::from_model(1, 1, &pixels);
        assert!(before.is_valid());
        assert_eq!(TextureData2D::from_model(1, 1, &pixels), before);
        assert!(pixels.set_row(0, 128));
        let after = TextureData2D::from_model(1, 1, &pixels);
        assert_ne!(before, after);
        assert_eq!(before.image().unwrap().rgba(), &[18, 42, 70, 255]);
        assert_eq!(after.image().unwrap().rgba(), &[128, 42, 70, 255]);
        assert!(pixels.set_row(3, 256));
        assert!(!TextureData2D::from_model(1, 1, &pixels).is_valid());
        assert!(!TextureData2D::from_model(0, 1, &pixels).is_valid());
        assert!(!TextureData2D::from_model(2, 1, &pixels).is_valid());
    }
    #[test]
    fn editing_packed_channels_preserves_texture_snapshots_and_model_identity() {
        let original = TextureData2D::from_rgba8(1, 1, vec![0, 0, 0, 0]);
        let pixels = original.rgba_bytes();
        let key = pixels.row_key(0).unwrap();
        let binding = crate::Property::default();
        let read = || binding.get(|| TextureData2D::from_model(1, 1, &pixels));
        let before = read();
        assert_eq!(before.rgba().as_ptr(), original.rgba().as_ptr());
        assert!(pixels.set_row(0, 18));
        assert!(binding.is_dirty());
        let edited = read();
        assert_eq!(edited.rgba(), &[18, 0, 0, 0]);
        assert_eq!(before.rgba(), &[0, 0, 0, 0]);
        assert_eq!(
            edited.rgba().as_ptr(),
            pixels.packed_bytes().unwrap().unwrap().as_ptr()
        );
        assert!(pixels.set_row(1, 256));
        assert_eq!(pixels.row(1), Some(256));
        assert!(!read().is_valid());
        assert!(pixels.set_row(1, 143));
        assert_eq!(read().rgba(), &[18, 143, 0, 0]);
        assert_eq!(edited.rgba(), &[18, 0, 0, 0]);

        assert!(pixels.insert(0, 300));
        assert_eq!(pixels.row_key(1), Some(key));
        assert!(pixels.move_row(1, 4));
        assert_eq!(pixels.row_index(key), Some(4));
        assert_eq!(pixels.remove(0), Some(300));
        assert_eq!(pixels.snapshot(), [143, 0, 0, 18]);
        assert_eq!(read().rgba(), &[143, 0, 0, 18]);
    }
}

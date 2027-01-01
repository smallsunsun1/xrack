//! Read compressed and raw pixel data and generate mip levels in linear color.

use super::*;

impl MeshImage {
    pub fn new(size: [u32; 2], rgba: Vec<u8>) -> Option<Self> {
        (Self::byte_len(size)? == rgba.len()).then(|| Self::from_rgba(size, rgba))
    }

    pub(in crate::scene3d::mesh) fn from_rgba(size: [u32; 2], rgba: Vec<u8>) -> Self {
        Self::from_shared_rgba(size, Arc::new(rgba))
    }

    pub(in crate::scene3d::mesh) fn from_shared_rgba(size: [u32; 2], rgba: Arc<Vec<u8>>) -> Self {
        Self {
            size,
            pixels: MeshPixels::Rgba {
                base: rgba,
                authored_levels: None,
            },
            mips: Default::default(),
        }
    }

    /// A canonical top-down RGBA8 base image followed by authored mip levels.
    #[doc(hidden)]
    pub fn from_rgba_levels(size: [u32; 2], count: u32, mut pixels: Vec<u8>) -> Option<Self> {
        let base_len = Self::byte_len(size)?;
        if pixels.len() != Self::rgba_levels_len(size, count)? {
            return None;
        }
        let mips = pixels.split_off(base_len).into_boxed_slice();
        Some(Self {
            size,
            pixels: MeshPixels::Rgba {
                base: Arc::new(pixels),
                authored_levels: Some(count),
            },
            mips: [OnceLock::from(mips), OnceLock::new()],
        })
    }

    fn rgba_levels_len(size: [u32; 2], count: u32) -> Option<usize> {
        let base = Self::byte_len(size)?;
        if !(1..=size[0].max(size[1]).ilog2() + 1).contains(&count) {
            return None;
        }
        Some(
            base + mip_extents(size)
                .take((count - 1) as usize)
                .map(rgba_len)
                .sum::<usize>(),
        )
    }

    pub(in crate::scene3d::mesh) fn shared_rgba(&self) -> Option<Arc<Vec<u8>>> {
        match &self.pixels {
            MeshPixels::Rgba { base, .. } => Some(Arc::clone(base)),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn from_blocks(
        size: [u32; 2],
        vulkan_format: u32,
        levels: u32,
        bytes: Vec<u8>,
    ) -> Option<Self> {
        Self::byte_len(size)?;
        let blocks = MeshTextureBlocks::new(size, vulkan_format, levels, bytes)?;
        Some(Self::with_blocks(size, blocks))
    }

    fn with_blocks(size: [u32; 2], blocks: MeshTextureBlocks) -> Self {
        Self {
            size,
            pixels: MeshPixels::Compressed(Encoded {
                data: Box::new(CompressedPixels {
                    blocks,
                    rgba: OnceLock::new(),
                }),
                read: |image, size| {
                    image.rgba.get_or_init(|| {
                        image
                            .blocks
                            .rgba_levels(image.blocks.levels().take(1), rgba_len(size))
                    })
                },
            }),
            mips: Default::default(),
        }
    }

    pub fn blocks(&self) -> Option<&MeshTextureBlocks> {
        match &self.pixels {
            MeshPixels::Compressed(image) => Some(&image.data.blocks),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn from_basis_ktx2(bytes: &[u8]) -> Result<Self, String> {
        let image = Self::from_standalone_basis_ktx2(bytes)?;
        if image
            .basis()
            .is_some_and(|texture| !texture.orientation().is_top_left())
        {
            return Err("glTF Basis KTX2 requires rd orientation".into());
        }
        Ok(image)
    }

    #[doc(hidden)]
    pub fn from_standalone_basis_ktx2(bytes: &[u8]) -> Result<Self, String> {
        let texture = MeshBasisTexture::parse(bytes)?;
        Ok(Self {
            size: texture.size(),
            pixels: MeshPixels::Basis(Encoded {
                data: Box::new(texture),
                read: |image, _| image.base_rgba(),
            }),
            mips: Default::default(),
        })
    }

    pub fn basis(&self) -> Option<&MeshBasisTexture> {
        match &self.pixels {
            MeshPixels::Basis(texture) => Some(&texture.data),
            _ => None,
        }
    }

    pub fn authored_level_count(&self) -> Option<u32> {
        match &self.pixels {
            MeshPixels::Rgba {
                authored_levels, ..
            } => *authored_levels,
            MeshPixels::Compressed(image) => Some(image.data.blocks.level_count()),
            MeshPixels::Basis(image) => Some(image.data.level_count()),
        }
    }

    fn byte_len([width, height]: [u32; 2]) -> Option<usize> {
        if !(1..=MAX_MESH_TEXTURE_DIMENSION).contains(&width)
            || !(1..=MAX_MESH_TEXTURE_DIMENSION).contains(&height)
        {
            return None;
        }
        Some(rgba_len([width, height]))
    }

    /// Decode prepared pixels and mip chains embedded in generated Rust.
    #[doc(hidden)]
    pub fn from_packed(size: [u32; 2], bytes: &[u8]) -> Option<Self> {
        let len = Self::byte_len(size)?;
        if bytes.starts_with(MeshTextureBlocks::PACKED_TAG) {
            return Some(Self::with_blocks(
                size,
                MeshTextureBlocks::unpack(size, bytes)?,
            ));
        }
        if MeshBasisTexture::is_container(bytes) {
            let image = Self::from_standalone_basis_ktx2(bytes).ok()?;
            return (image.size() == size).then_some(image);
        }
        let mut decoder = flate2::read::ZlibDecoder::new(bytes);
        let mut flags = [0];
        decoder.read_exact(&mut flags).ok()?;
        let [flags] = flags;
        if flags == 4 {
            let mut count = [0];
            decoder.read_exact(&mut count).ok()?;
            let count = u32::from(count[0]);
            let pixels = read_pixels(&mut decoder, Self::rgba_levels_len(size, count)?)?;
            return (decoder.read(&mut [0]).ok()? == 0)
                .then(|| Self::from_rgba_levels(size, count, pixels))
                .flatten();
        }
        if flags > 3 {
            return None;
        }
        let rgba = read_pixels(&mut decoder, len)?;
        let image = Self::new(size, rgba)?;
        let mip_len = image.mip_byte_len();
        for color in TextureColorSpace::ALL {
            if flags & (1 << color.slot()) != 0 {
                image.mips[color.slot()]
                    .set(read_pixels(&mut decoder, mip_len)?.into_boxed_slice())
                    .ok()?;
            }
        }
        (decoder.read(&mut [0]).ok()? == 0).then_some(image)
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// RGBA bytes in top-to-bottom row order. The texture slot determines RGB's encoding.
    pub fn rgba(&self) -> &[u8] {
        match &self.pixels {
            MeshPixels::Rgba { base, .. } => base,
            MeshPixels::Compressed(image) => (image.read)(&image.data, self.size),
            MeshPixels::Basis(image) => (image.read)(&image.data, self.size),
        }
    }

    pub fn mip_extents(&self) -> impl Iterator<Item = [u32; 2]> + use<> {
        let count = self
            .authored_level_count()
            .map_or(usize::MAX, |levels| (levels - 1) as usize);
        mip_extents(self.size).take(count)
    }

    pub fn mip_byte_len(&self) -> usize {
        self.mip_extents().map(rgba_len).sum()
    }

    pub fn prepared_mips(&self, color: TextureColorSpace) -> Option<&[u8]> {
        let slot = if self.authored_level_count().is_some() {
            0
        } else {
            color.slot()
        };
        self.mips[slot].get().map(Box::as_ref)
    }

    /// Build each requested interpretation once. Color channels of sRGB maps are
    /// filtered in linear light. Data maps and alpha are averaged as linear values.
    pub fn prepare_mips(&self, color: TextureColorSpace) -> &[u8] {
        if self.authored_level_count().is_some()
            && let Some(mips) = self.prepared_mips(color)
        {
            return mips;
        }
        if let Some(blocks) = self.blocks() {
            return self.mips[0]
                .get_or_init(|| blocks.rgba_levels(blocks.levels().skip(1), self.mip_byte_len()));
        }
        if let Some(basis) = self.basis() {
            return self.mips[0].get_or_init(|| basis.rgba(1..basis.level_count()));
        }
        self.mips[color.slot()].get_or_init(|| {
            let decode = mip_color_decode(color);
            let mut chain = Vec::with_capacity(self.mip_byte_len());
            let mut previous_size = self.size;
            let mut previous_start = 0;
            for size in self.mip_extents() {
                let start = chain.len();
                chain.resize(start + rgba_len(size), 0);
                let (previous, output) = chain.split_at_mut(start);
                let source = if previous.is_empty() {
                    self.rgba()
                } else {
                    &previous[previous_start..]
                };
                reduce_mip(source, previous_size, output, size, decode.as_ref());
                previous_size = size;
                previous_start = start;
            }
            chain.into_boxed_slice()
        })
    }
}

fn read_pixels(decoder: &mut impl Read, len: usize) -> Option<Vec<u8>> {
    let mut pixels = Vec::with_capacity(len);
    decoder.take(len as u64).read_to_end(&mut pixels).ok()?;
    (pixels.len() == len).then_some(pixels)
}

fn rgba_len([width, height]: [u32; 2]) -> usize {
    width as usize * height as usize * 4
}

pub(in crate::scene3d::mesh) fn mip_extents<const N: usize>(
    size: [u32; N],
) -> impl Iterator<Item = [u32; N]> {
    std::iter::successors(Some(size), |&size| {
        (size != [1; N]).then(|| size.map(|side| (side / 2).max(1)))
    })
    .skip(1)
}

pub(in crate::scene3d::mesh) fn mip_color_decode(color: TextureColorSpace) -> Option<[f32; 256]> {
    (color == TextureColorSpace::Srgb).then(|| {
        std::array::from_fn(|index| {
            let value = index as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

pub(in crate::scene3d::mesh) fn mip_encode(value: f32, srgb: bool) -> u8 {
    let encoded = if srgb {
        if value <= 0.0031308 {
            value * 12.92 * 255.0
        } else {
            (1.055 * value.powf(1.0 / 2.4) - 0.055) * 255.0
        }
    } else {
        value
    };
    encoded.round() as u8
}

fn reduce_mip(
    pixels: &[u8],
    [width, height]: [u32; 2],
    output: &mut [u8],
    [next_width, next_height]: [u32; 2],
    decode: Option<&[f32; 256]>,
) {
    let area = (width * height) as f32;
    let (pixels, _) = pixels.as_chunks::<4>();
    let (output, _) = output.as_chunks_mut::<4>();
    for (index, pixel) in output.iter_mut().enumerate() {
        // Integer extents include the last texels of odd-sized levels.
        let x0 = index as u32 % next_width * width;
        let y0 = index as u32 / next_width * height;
        let mut sum = [0.0; 4];
        for y in y0 / next_height..(y0 + height).div_ceil(next_height) {
            let y_weight = (y0 + height).min((y + 1) * next_height) - y0.max(y * next_height);
            for x in x0 / next_width..(x0 + width).div_ceil(next_width) {
                let x_weight = (x0 + width).min((x + 1) * next_width) - x0.max(x * next_width);
                let weight = (x_weight * y_weight) as f32;
                let [r, g, b, a] = pixels[(y * width + x) as usize];
                let rgb = [r, g, b].map(|v| decode.map_or(f32::from(v), |lut| lut[v as usize]));
                for (sum, value) in sum.iter_mut().zip([rgb[0], rgb[1], rgb[2], f32::from(a)]) {
                    *sum += value * weight;
                }
            }
        }
        for (channel, (out, value)) in pixel.iter_mut().zip(sum).enumerate() {
            *out = mip_encode(value / area, decode.is_some() && channel < 3);
        }
    }
}

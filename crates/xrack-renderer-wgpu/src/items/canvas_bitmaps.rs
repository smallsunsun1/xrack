//! Canvas monochrome and grayscale file formats.

use std::{
    io::{self, Write},
    sync::OnceLock,
};

use super::canvas_pixmaps::pixels;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BitmapFormat {
    Pbm,
    Wbmp,
    Xbm,
}

impl BitmapFormat {
    pub(super) fn write(
        self,
        size: [u32; 2],
        rgba: &[u8],
        mut output: impl Write,
    ) -> io::Result<()> {
        let rgba = pixels(size, rgba)?;
        let [width, height] = size;
        match self {
            Self::Pbm => writeln!(output, "P4\n{width} {height}")?,
            Self::Wbmp => {
                output.write_all(&[0, 0])?;
                write_wbmp_dimension(width, &mut output)?;
                write_wbmp_dimension(height, &mut output)?;
            }
            Self::Xbm => writeln!(
                output,
                "#define xrack_canvas_width {width}\n#define xrack_canvas_height {height}\n\
                 static unsigned char xrack_canvas_bits[] = {{"
            )?,
        }

        let width = width as usize;
        let mut scanlines = rgba.chunks_exact(width);
        let mut current = vec![0; width];
        let mut next = vec![0; width];
        if let Some(row) = scanlines.next() {
            gray_scanline(row, &mut current);
        }
        let mut packed = vec![0; width.div_ceil(8)];
        for _ in 0..height {
            let below = scanlines.next();
            if let Some(below) = below {
                gray_scanline(below, &mut next);
            }
            dither_scanline(
                &mut current,
                below.map(|_| next.as_mut_slice()),
                &mut packed,
            );
            match self {
                Self::Pbm => output.write_all(&packed)?,
                Self::Wbmp => {
                    for byte in &mut packed {
                        *byte = !*byte;
                    }
                    output.write_all(&packed)?;
                }
                Self::Xbm => {
                    for line in packed.chunks(12) {
                        output.write_all(b" ")?;
                        for &byte in line {
                            write!(output, "0x{:02x},", byte.reverse_bits())?;
                        }
                        writeln!(output)?;
                    }
                }
            }
            std::mem::swap(&mut current, &mut next);
        }
        if self == Self::Xbm {
            writeln!(output, "}};")?;
        }
        Ok(())
    }
}

fn gray_scanline(source: &[[u8; 4]], output: &mut [i32]) {
    for (&[r, g, b, _], gray) in source.iter().zip(output) {
        // The monochrome Qt converters use this integer RGB brightness.
        *gray = (i32::from(r) * 11 + i32::from(g) * 16 + i32::from(b) * 5) / 32;
    }
}

fn dither_scanline(current: &mut [i32], mut below: Option<&mut [i32]>, bits: &mut [u8]) {
    bits.fill(0);
    for x in 0..current.len() {
        let shade = current[x];
        let black = shade < 128;
        if black {
            bits[x / 8] |= 0x80 >> (x % 8);
        }
        let error = if black { shade } else { shade - 255 };
        // Floyd–Steinberg diffusion, rounding to whole grayscale levels.
        let right = (error * 7 + 8) >> 4;
        if let Some(next) = current.get_mut(x + 1) {
            *next += right;
        }
        if let Some(below) = below.as_deref_mut() {
            let down = (error * 5 + 8) >> 4;
            let down_left = (error * 3 + 8) >> 4;
            below[x] += down;
            if x > 0 {
                below[x - 1] += down_left;
            }
            if let Some(next) = below.get_mut(x + 1) {
                *next += error - right - down - down_left;
            }
        }
    }
}

fn write_wbmp_dimension(mut dimension: u32, mut output: impl Write) -> io::Result<()> {
    // WBMP dimensions use big-endian groups of seven bits.
    let mut groups = [0; 5];
    let mut first = groups.len() - 1;
    groups[first] = (dimension & 0x7f) as u8;
    dimension >>= 7;
    while dimension != 0 {
        first -= 1;
        groups[first] = (dimension & 0x7f) as u8 | 0x80;
        dimension >>= 7;
    }
    output.write_all(&groups[first..])
}

pub(super) fn write_pgm(
    size: [u32; 2],
    premultiplied: &[u8],
    mut output: impl Write,
) -> io::Result<()> {
    let pixels = pixels(size, premultiplied)?;
    let [width, height] = size;
    writeln!(output, "P5\n{width} {height}\n65535")?;
    let transfer = GrayTransfer::srgb();
    let mut row = Vec::with_capacity(width as usize * 2);
    for pixels in pixels.chunks_exact(width as usize) {
        row.clear();
        for &pixel in pixels {
            row.extend_from_slice(&transfer.luminance(pixel).to_be_bytes());
        }
        output.write_all(&row)?;
    }
    Ok(())
}

struct GrayTransfer {
    linear: Vec<f32>,
    encoded: Vec<u16>,
}

impl GrayTransfer {
    // Quantization used for the sRGB transfer tables in Qt's grayscale export.
    const STEPS: usize = 255 * 16;
    const FIXED_SCALE: f32 = (255 * 256) as f32;

    fn srgb() -> &'static Self {
        static TABLES: OnceLock<GrayTransfer> = OnceLock::new();
        TABLES.get_or_init(|| {
            let scale = 1.0 / Self::STEPS as f32;
            let linear = (0..=Self::STEPS)
                .map(|index| {
                    let value = index as f32 * scale;
                    let level = if value <= 0.04045 {
                        value / 12.92
                    } else {
                        ((value + 0.055) / 1.055).powf(2.4)
                    };
                    (level * Self::FIXED_SCALE).round() / Self::FIXED_SCALE
                })
                .collect();
            let encoded = (0..=Self::STEPS)
                .map(|index| {
                    let value = index as f32 * scale;
                    let level = if value <= 0.0031308 {
                        value * 12.92
                    } else {
                        1.055 * value.powf(1.0 / 2.4) - 0.055
                    };
                    let fixed = (level * Self::FIXED_SCALE).round() as u16;
                    fixed + (fixed >> 8)
                })
                .collect();
            Self { linear, encoded }
        })
    }

    fn luminance(&self, [r, g, b, alpha]: [u8; 4]) -> u16 {
        if alpha == 0 {
            return 0;
        }
        let scale = Self::STEPS as f32 / f32::from(alpha);
        let [r, g, b] = [r, g, b].map(|channel| {
            let index = (f32::from(channel.min(alpha)) * scale).round() as usize;
            self.linear[index]
        });
        // Y coefficients for the sRGB primaries and the D65 white point.
        let luminance = (0.212_636_83 * r + 0.715_183 * g + 0.072_180_2 * b).clamp(0.0, 1.0);
        self.encoded[(luminance * Self::STEPS as f32).round() as usize]
    }
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub(super) use read::{read_wbmp, read_xbm};

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
mod read {
    use ::image::GrayImage;
    use xrack_assets::validate_canvas_image_size;

    pub(in crate::items) fn read_xbm(bytes: &[u8]) -> Option<Result<GrayImage, String>> {
        let text = std::str::from_utf8(bytes).ok()?;
        let mut tokens = xbm_tokens(text).peekable();
        if tokens.peek() != Some(&"#define") {
            return None;
        }
        Some(decode_xbm(tokens))
    }

    fn xbm_tokens(mut text: &str) -> impl Iterator<Item = &str> {
        std::iter::from_fn(move || {
            loop {
                text = text.trim_ascii_start();
                if text.is_empty() {
                    return None;
                }
                if let Some(comment) = text.strip_prefix("/*") {
                    text = comment.split_once("*/")?.1;
                } else if let Some(comment) = text.strip_prefix("//") {
                    text = comment.split_once('\n')?.1;
                } else {
                    let length = text
                        .find(|ch: char| ch.is_ascii_whitespace() || "{}[],/;".contains(ch))
                        .unwrap_or(text.len())
                        .max(1);
                    let word;
                    (word, text) = text.split_at(length);
                    return Some(word);
                }
            }
        })
    }

    fn decode_xbm<'a>(mut tokens: impl Iterator<Item = &'a str>) -> Result<GrayImage, String> {
        let mut size = [None; 2];
        loop {
            match tokens.next().ok_or("missing XBM pixel array")? {
                "{" => break,
                "#define" => {
                    let name = tokens.next().ok_or("invalid XBM dimension")?;
                    let value = tokens.next().ok_or("invalid XBM dimension")?;
                    if name.ends_with("_width") {
                        size[0] = value.parse().ok();
                    } else if name.ends_with("_height") {
                        size[1] = value.parse().ok();
                    }
                }
                _ => {}
            }
        }
        let [Some(width), Some(height)] = size else {
            return Err("missing XBM dimensions".into());
        };
        let size = validate_canvas_image_size([width, height])?;
        let length = bitmap_length(size);
        let mut packed = Vec::with_capacity(length);
        let data = tokens
            .take_while(|&token| token != "}")
            .filter(|&token| token != ",");
        for value in data.take(length) {
            let byte = match value.get(..2) {
                Some(prefix) if prefix.eq_ignore_ascii_case("0x") => {
                    u8::from_str_radix(&value[2..], 16)
                }
                _ => value.parse(),
            }
            .map_err(|_| "invalid XBM pixel byte")?;
            packed.push(byte.reverse_bits());
        }
        unpack_bitmap(size, &packed, false)
    }

    pub(in crate::items) fn read_wbmp(bytes: &[u8]) -> Result<GrayImage, String> {
        let mut bytes = bytes.strip_prefix(&[0, 0]).ok_or("invalid WBMP header")?;
        let width = read_wbmp_dimension(&mut bytes)?;
        let height = read_wbmp_dimension(&mut bytes)?;
        let size = validate_canvas_image_size([width, height])?;
        unpack_bitmap(size, bytes, true)
    }

    fn read_wbmp_dimension(bytes: &mut &[u8]) -> Result<u32, &'static str> {
        let mut dimension = 0u32;
        for _ in 0..5 {
            let (&group, rest) = bytes.split_first().ok_or("truncated WBMP dimensions")?;
            *bytes = rest;
            dimension = dimension.checked_mul(128).ok_or("invalid WBMP dimension")?
                | u32::from(group & 0x7f);
            if group & 0x80 == 0 {
                return Ok(dimension);
            }
        }
        Err("invalid WBMP dimension")
    }

    fn bitmap_length([width, height]: [u32; 2]) -> usize {
        width.div_ceil(8) as usize * height as usize
    }

    fn unpack_bitmap(
        size: [u32; 2],
        bytes: &[u8],
        one_is_white: bool,
    ) -> Result<GrayImage, String> {
        let data = bytes
            .get(..bitmap_length(size))
            .ok_or("truncated bitmap pixels")?;
        let [width, height] = size;
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        for row in data.chunks_exact(width.div_ceil(8) as usize) {
            for x in 0..width as usize {
                let set = row[x / 8] & (0x80 >> (x % 8)) != 0;
                pixels.push(if set == one_is_white { 255 } else { 0 });
            }
        }
        GrayImage::from_raw(width, height, pixels)
            .ok_or_else(|| "invalid bitmap pixel count".into())
    }
}

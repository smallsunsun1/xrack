use std::collections::HashMap;
use std::io::{self, Write};

pub(super) fn pixels([width, height]: [u32; 2], rgba: &[u8]) -> io::Result<&[[u8; 4]]> {
    let (pixels, tail) = rgba.as_chunks();
    let size = (width as usize).checked_mul(height as usize);
    if width == 0 || height == 0 || size != Some(pixels.len()) || !tail.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Canvas image dimensions",
        ));
    }
    Ok(pixels)
}

const SYMBOLS: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_+";
const MAX_XPM_COLORS: usize = 64usize.pow(4);

fn xpm_symbol(mut index: usize, output: &mut [u8]) {
    for byte in output.iter_mut().rev() {
        *byte = SYMBOLS[index % SYMBOLS.len()];
        index /= SYMBOLS.len();
    }
}

fn xpm_color([r, g, b, alpha]: [u8; 4]) -> Option<[u8; 3]> {
    (alpha != 0).then_some([r, g, b])
}

// The Canvas texture already has premultiplied pixels. Preserve that RGB
// when discarding partial alpha, as Qt Quick does when writing a Canvas XPM.
pub(super) fn write_xpm(
    size: [u32; 2],
    premultiplied: &[u8],
    mut output: impl Write,
) -> io::Result<()> {
    let pixels = pixels(size, premultiplied)?;
    let [width, height] = size;
    let mut palette = Vec::new();
    let mut indices = HashMap::new();
    for &pixel in pixels {
        let color = xpm_color(pixel);
        if let std::collections::hash_map::Entry::Vacant(entry) = indices.entry(color) {
            if palette.len() == MAX_XPM_COLORS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Canvas XPM palette exceeds four characters per pixel",
                ));
            }
            entry.insert(palette.len());
            palette.push(color);
        }
    }
    let mut characters = 1;
    while palette.len() > SYMBOLS.len().pow(characters) {
        characters += 1;
    }
    let characters = characters as usize;
    writeln!(output, "/* XPM */\nstatic char *xrack_canvas[] = {{")?;
    writeln!(
        output,
        "\"{width} {height} {} {characters}\",",
        palette.len()
    )?;
    let mut symbol = [0; 4];
    for (index, color) in palette.into_iter().enumerate() {
        xpm_symbol(index, &mut symbol[..characters]);
        output.write_all(b"\"")?;
        output.write_all(&symbol[..characters])?;
        match color {
            Some([r, g, b]) => writeln!(output, " c #{r:02x}{g:02x}{b:02x}\",")?,
            None => writeln!(output, " c None\",")?,
        }
    }
    let mut row_symbols = vec![0; width as usize * characters];
    for row in pixels.chunks_exact(width as usize) {
        for (&pixel, symbol) in row.iter().zip(row_symbols.chunks_exact_mut(characters)) {
            let index = indices.get(&xpm_color(pixel)).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "missing Canvas XPM palette entry",
                )
            })?;
            xpm_symbol(*index, symbol);
        }
        output.write_all(b"\"")?;
        output.write_all(&row_symbols)?;
        output.write_all(b"\",\n")?;
    }
    writeln!(output, "}};")
}

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
pub(super) use xpm_decoder::read_xpm;

#[cfg(any(not(target_arch = "wasm32"), target_os = "unknown"))]
mod xpm_decoder {
    use super::{HashMap, MAX_XPM_COLORS};
    use image::RgbaImage;
    use std::{str, sync::OnceLock};
    use xrack_assets::validate_canvas_image_size;

    pub(in crate::items) fn read_xpm(bytes: &[u8]) -> Result<RgbaImage, String> {
        let mut strings = XpmStrings(bytes);
        let mut header = str::from_utf8(strings.next()?)
            .map_err(|_| "invalid XPM header")?
            .split_ascii_whitespace();
        let mut fields = [0u32; 4];
        for field in &mut fields {
            *field = header
                .next()
                .and_then(|field| field.parse().ok())
                .ok_or("invalid XPM header")?;
        }
        let [width, height, colors, characters] = fields;
        validate_canvas_image_size([width, height])?;
        if !(1..=MAX_XPM_COLORS).contains(&(colors as usize)) || !(1..=15).contains(&characters) {
            return Err("invalid XPM palette size or symbol length".into());
        }
        let characters = characters as usize;
        let mut palette = HashMap::new();
        for _ in 0..colors {
            let entry = strings.next()?;
            let (symbol, attributes) = entry
                .split_at_checked(characters)
                .ok_or("invalid XPM palette entry")?;
            palette.insert(symbol, parse_color(attributes)?);
        }

        let row_bytes = width as usize * characters;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(width as usize * height as usize * 4)
            .map_err(|_| "XPM image allocation failed")?;
        for _ in 0..height {
            let row = strings.next()?.get(..row_bytes).ok_or("short XPM row")?;
            for symbol in row.chunks_exact(characters) {
                rgba.extend_from_slice(palette.get(symbol).ok_or("unknown XPM pixel symbol")?);
            }
        }
        RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "invalid XPM pixel count".into())
    }

    struct XpmStrings<'a>(&'a [u8]);

    impl<'a> XpmStrings<'a> {
        fn next(&mut self) -> Result<&'a [u8], &'static str> {
            while let Some(index) = self.0.iter().position(|byte| matches!(byte, b'"' | b'/')) {
                self.0 = &self.0[index..];
                if let Some(comment) = self.0.strip_prefix(b"/*") {
                    let end = comment
                        .windows(2)
                        .position(|pair| pair == b"*/")
                        .ok_or("unterminated XPM comment")?;
                    self.0 = &comment[end + 2..];
                } else if let Some(comment) = self.0.strip_prefix(b"//") {
                    let end = comment
                        .iter()
                        .position(|&byte| byte == b'\n')
                        .ok_or("missing XPM string")?;
                    self.0 = &comment[end + 1..];
                } else if let Some(string) = self.0.strip_prefix(b"\"") {
                    let end = string
                        .iter()
                        .position(|&byte| byte == b'"')
                        .ok_or("unterminated XPM string")?;
                    self.0 = &string[end + 1..];
                    return Ok(&string[..end]);
                } else {
                    self.0 = &self.0[1..];
                }
            }
            Err("missing XPM string")
        }
    }

    const COLOR_KEYS: [&str; 5] = ["c", "g", "g4", "m", "s"];

    fn parse_color(bytes: &[u8]) -> Result<[u8; 4], &'static str> {
        let mut values = [const { None }; COLOR_KEYS.len()];
        let mut words = str::from_utf8(bytes)
            .map_err(|_| "invalid XPM color")?
            .split_ascii_whitespace()
            .peekable();
        while let Some(key) = words.next() {
            let Some(index) = COLOR_KEYS.iter().position(|&candidate| candidate == key) else {
                continue;
            };
            let mut value = String::new();
            while let Some(word) = words.next_if(|word| !COLOR_KEYS.contains(word)) {
                value.push_str(word);
            }
            values[index].get_or_insert(value);
        }

        let mut value = values[..4]
            .iter_mut()
            .find_map(Option::take)
            .filter(|value| !value.is_empty())
            .ok_or("missing XPM color")?;
        value.make_ascii_lowercase();
        if value == "none" {
            return Ok([0; 4]);
        }

        let [r, g, b] = if let Some(hex) = value.strip_prefix('#') {
            hex_color(hex)
        } else {
            x11_colors().get(value.as_str()).copied()
        }
        .unwrap_or([0; 3]);
        Ok([r, g, b, 255])
    }

    fn hex_color(hex: &str) -> Option<[u8; 3]> {
        let digits = match hex.len() {
            3 | 6 | 9 | 12 => hex.len() / 3,
            // Some ImageMagick XPMs append an alpha channel.
            4 | 8 | 16 => hex.len() / 4,
            _ => return None,
        };
        let max = (1 << (digits * 4)) - 1;
        let mut rgb = [0; 3];
        for (index, channel) in rgb.iter_mut().enumerate() {
            let value = hex.get(index * digits..(index + 1) * digits)?;
            let value = u32::from_str_radix(value, 16).ok()?;
            *channel = ((value * 255 + max / 2) / max) as u8;
        }
        Some(rgb)
    }

    fn x11_colors() -> &'static HashMap<String, [u8; 3]> {
        static COLORS: OnceLock<HashMap<String, [u8; 3]>> = OnceLock::new();
        COLORS.get_or_init(|| {
            include_str!("canvas_x11_colors.txt")
                .lines()
                .filter(|line| !line.starts_with('!'))
                .filter_map(|line| {
                    let mut fields = line.split_ascii_whitespace();
                    let rgb = [
                        fields.next()?.parse().ok()?,
                        fields.next()?.parse().ok()?,
                        fields.next()?.parse().ok()?,
                    ];
                    let mut name: String = fields.collect();
                    name.make_ascii_lowercase();
                    Some((name, rgb))
                })
                .collect()
        })
    }
}

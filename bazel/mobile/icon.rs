//! Convert a single launcher foreground to the native app icon resources.
use clap::{Parser, ValueEnum};
use std::{fs, path::PathBuf};
use xrack_assets::{ImageFormat, MAX_ASSET_BYTES, image_size, rasterize_icon_asset};
use xrack_runtime::{ImageAsset, LoadedImage};

#[derive(Clone, Copy, ValueEnum)]
enum Platform {
    Android,
    Ios,
}

#[derive(Parser)]
struct Options {
    #[arg(long)]
    source: PathBuf,
    #[arg(long)]
    output: PathBuf,
    #[arg(long, value_enum)]
    platform: Platform,
    #[arg(long, value_parser = parse_background)]
    background: [u8; 3],
}

fn parse_background(text: &str) -> Result<[u8; 3], String> {
    let invalid = "app_icon_background must be #RRGGBB";
    let hex = text.strip_prefix('#').ok_or(invalid)?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid.into());
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16)
        .map_err(|_| invalid)?
        .to_be_bytes();
    Ok([r, g, b])
}

fn render(
    bytes: Vec<u8>,
    format: ImageFormat,
    platform: Platform,
    background: [u8; 3],
) -> Result<Vec<u8>, String> {
    let size = image_size(format, &bytes)?;
    let image = ImageAsset::Loaded(LoadedImage::new(format, bytes, size));
    // Android's 108 dp adaptive layer has a central 66 dp safe zone at xxxhdpi.
    let (canvas, mark) = match platform {
        Platform::Android => (432u32, 264u32),
        Platform::Ios => (1024, 1024),
    };
    let mut raster = rasterize_icon_asset(&image, [mark; 2])?.ok_or("empty app icon")?;
    if raster
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 0)
    {
        return Err("app icon has no visible pixels".into());
    }

    let mut output = Vec::new();
    match platform {
        Platform::Android => {
            xrack_assets::unpremultiply_rgba(&mut raster.rgba);
            let mut rgba = vec![0; (canvas * canvas * 4) as usize];
            let inset = ((canvas - mark) / 2) as usize;
            for (row, pixels) in raster.rgba.chunks_exact(mark as usize * 4).enumerate() {
                let offset = ((row + inset) * canvas as usize + inset) * 4;
                rgba[offset..offset + pixels.len()].copy_from_slice(pixels);
            }
            xrack_assets::write_rgba_png(&mut output, [canvas; 2], &rgba)?;
        }
        Platform::Ios => {
            // Raster colors are already premultiplied. Apple expects an opaque RGB file.
            let mut rgb = Vec::with_capacity((canvas * canvas * 3) as usize);
            for pixel in raster.rgba.as_chunks::<4>().0 {
                let inverse = u16::from(255 - pixel[3]);
                for (&fg, bg) in pixel.iter().zip(background) {
                    rgb.push(fg.saturating_add(((u16::from(bg) * inverse + 127) / 255) as u8));
                }
            }
            let mut encoder = png::Encoder::new(&mut output, canvas, canvas);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())?;
        }
    }
    Ok(output)
}

fn main() -> Result<(), String> {
    let options = Options::parse();
    let path = &options.source;
    let format = match path.extension().and_then(|s| s.to_str()) {
        Some("svg") => ImageFormat::Svg,
        Some("png") => ImageFormat::Png,
        _ => return Err("app_icon must be a PNG or SVG file".into()),
    };
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_ASSET_BYTES {
        return Err(format!(
            "{} exceeds the app icon size limit",
            path.display()
        ));
    }
    let data = fs::read(path).map_err(|e| e.to_string())?;
    let encoded = render(data, format, options.platform, options.background)
        .map_err(|e| format!("invalid app icon {}: {e}", path.display()))?;
    fs::write(options.output, encoded).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_assets::decode_png;

    #[test]
    fn android_centers_the_mark_without_stretching_it() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#;
        let png = render(svg.to_vec(), ImageFormat::Svg, Platform::Android, [0; 3]).unwrap();
        let icon = decode_png(&png).unwrap();
        assert_eq!(icon.size, [432, 432]);
        let pixel = |x: usize, y: usize| &icon.rgba[(y * 432 + x) * 4..][..4];
        assert_eq!(pixel(216, 216), [255, 0, 0, 255]);
        assert_eq!(pixel(83, 216)[3], 0);
        assert_eq!(pixel(84, 216)[3], 255);
        assert_eq!(pixel(216, 149)[3], 0);
        assert_eq!(pixel(216, 150)[3], 255);
    }

    #[test]
    fn ios_composites_png_alpha_once_and_removes_the_channel() {
        let mut source = Vec::new();
        xrack_assets::write_rgba_png(&mut source, [1, 1], &[255, 0, 0, 128]).unwrap();
        let png = render(source, ImageFormat::Png, Platform::Ios, [0, 0, 255]).unwrap();
        assert_eq!(png[25], 2, "PNG IHDR color type must be RGB");
        let icon = decode_png(&png).unwrap();
        assert_eq!(icon.size, [1024, 1024]);
        let center = 4 * (512 * 1024 + 512);
        assert_eq!(icon.rgba[center..center + 4], [128, 0, 127, 255]);
    }

    #[test]
    fn rejects_invalid_colors_corrupt_files_and_empty_foregrounds() {
        assert_eq!(parse_background("#ABcd01").unwrap(), [171, 205, 1]);
        for value in ["fff", "#12345", "#00ffgg", "#12345678", "#红色"] {
            assert!(parse_background(value).is_err());
        }
        assert!(render(vec![0], ImageFormat::Png, Platform::Ios, [0; 3]).is_err());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#;
        assert!(render(svg.to_vec(), ImageFormat::Svg, Platform::Android, [0; 3]).is_err());
    }
}

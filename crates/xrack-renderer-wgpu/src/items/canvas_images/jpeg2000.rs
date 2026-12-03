//! Portable JPEG 2000 input and lossless output.

use ::image::RgbaImage;
use moxcms::{ColorProfile, DataColorSpace, Layout, Transform16BitExecutor};
use openjp2::{
    ColorSpace, CoreImage, CoreImageComp, Decoder, EncodeParameters, Image, J2KFormat, Stream,
    detect_format,
};
use std::io::{Cursor, Write};

pub(super) fn decode(bytes: Vec<u8>) -> Result<RgbaImage, String> {
    let format = detect_format(&bytes)?;
    let length = bytes.len() as u64;
    let mut stream = Stream::new_input(16 * 1024, Cursor::new(bytes), length);
    let mut decoder = Decoder::new(format).map_err(|error| error.to_string())?;
    decoder
        .set_strict(true)
        .map_err(|error| error.to_string())?;
    let header = decoder
        .read_header(&mut stream)
        .map_err(|error| error.to_string())?;
    let size = xrack_assets::validate_canvas_image_size([header.width(), header.height()])?;
    let metadata = header.into_core_image();
    validate_components(&metadata, size)?;
    let image = decoder
        .decode(&mut stream)
        .map_err(|error| error.to_string())?;
    decoder
        .end_decompress(&mut stream)
        .map_err(|error| error.to_string())?;
    if [
        image.x1.checked_sub(image.x0),
        image.y1.checked_sub(image.y0),
    ] != size.map(Some)
    {
        return Err("Canvas JPEG 2000 geometry changed during decode".into());
    }
    validate_components(&image, size)?;
    rgba_image(image, size)
}

fn validate_components(image: &CoreImage, [width, height]: [u32; 2]) -> Result<(), String> {
    if image.comps.is_empty() || image.comps.len() > 5 {
        return Err("Unsupported Canvas JPEG 2000 channel layout".into());
    }
    for component in &image.comps {
        if component.dx == 0
            || component.dy == 0
            || !(1..=width).contains(&component.w)
            || !(1..=height).contains(&component.h)
            || !(1..=31).contains(&component.prec)
        {
            return Err("Invalid Canvas JPEG 2000 component geometry or precision".into());
        }
    }
    Ok(())
}

fn sample(component: &CoreImageComp, x: u32, y: u32) -> u8 {
    sample_scaled(component, x, y, 255) as u8
}

fn sample_scaled(component: &CoreImageComp, x: u32, y: u32, range: u16) -> u16 {
    let x = (x / component.dx)
        .saturating_sub(component.x0)
        .min(component.w - 1);
    let y = (y / component.dy)
        .saturating_sub(component.y0)
        .min(component.h - 1);
    let value = i64::from(component.data[y as usize * component.w as usize + x as usize]);
    let bound = (1_i64 << component.prec) - 1;
    let signed_offset = if component.sgnd == 0 {
        0
    } else {
        1_i64 << (component.prec - 1)
    };
    let unsigned = (value + signed_offset).clamp(0, bound);
    ((unsigned * i64::from(range) + bound / 2) / bound) as u16
}

fn rgba_image(image: CoreImage, [width, height]: [u32; 2]) -> Result<RgbaImage, String> {
    if image
        .comps
        .iter()
        .any(|component| component.data.len() != component.w as usize * component.h as usize)
    {
        return Err("Incomplete Canvas JPEG 2000 pixels".into());
    }
    let profile = (!image.icc_profile_is_cielab && !image.icc_profile_buf.is_empty())
        .then(|| ColorProfile::new_from_slice(&image.icc_profile_buf).ok())
        .flatten();
    let cmyk = image.color_space == ColorSpace::Cmyk
        || profile
            .as_ref()
            .is_some_and(|profile| profile.color_space == DataColorSpace::Cmyk);
    let alpha_index = image
        .comps
        .iter()
        .position(|component| component.alpha != 0)
        .or_else(|| match (cmyk, image.comps.len()) {
            (true, 5) | (false, 2 | 4) => Some(image.comps.len() - 1),
            _ => None,
        });
    let alpha = alpha_index.and_then(|index| image.comps.get(index));
    let colors = image
        .comps
        .iter()
        .enumerate()
        .filter_map(|(index, component)| (Some(index) != alpha_index).then_some(component))
        .collect::<Vec<_>>();
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(width as usize * height as usize * 4)
        .map_err(|error| error.to_string())?;
    if let Some(profile) = profile {
        let layout = match (profile.color_space, colors.len()) {
            (DataColorSpace::Gray, 1) => Layout::Gray,
            (DataColorSpace::Rgb | DataColorSpace::Lab, 3) => Layout::Rgb,
            (DataColorSpace::Cmyk, 4) => Layout::Rgba,
            _ => return Err("Unsupported Canvas JPEG 2000 ICC profile layout".into()),
        };
        let transform = profile
            .create_transform_16bit(
                layout,
                &ColorProfile::new_srgb(),
                Layout::Rgb,
                Default::default(),
            )
            .map_err(|error| error.to_string())?;
        append_profiled_pixels(&image, &colors, alpha, transform.as_ref(), &mut rgba)?;
        return RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| "Invalid Canvas JPEG 2000 image size".into());
    }
    let sample_rgb: &dyn Fn(u32, u32) -> [u8; 3] = match (colors.as_slice(), image.color_space) {
        ([gray], _) => &move |x, y| [sample(gray, x, y); 3],
        ([luma, cb, cr], ColorSpace::Sycc | ColorSpace::Eycc) => &move |x, y| {
            let y_value = f32::from(sample(luma, x, y));
            let cb = f32::from(sample(cb, x, y)) - 128.0;
            let cr = f32::from(sample(cr, x, y)) - 128.0;
            [
                y_value + 1.402 * cr,
                y_value - 0.344_136 * cb - 0.714_136 * cr,
                y_value + 1.772 * cb,
            ]
            .map(|value| value.round().clamp(0.0, 255.0) as u8)
        },
        ([r, g, b], _) => &move |x, y| [sample(r, x, y), sample(g, x, y), sample(b, x, y)],
        ([c, m, y_plane, k], ColorSpace::Cmyk) => &move |x, y| {
            let black = u16::from(255 - sample(k, x, y));
            [c, m, y_plane]
                .map(|plane| ((u16::from(255 - sample(plane, x, y)) * black + 127) / 255) as u8)
        },
        _ => return Err("Unsupported Canvas JPEG 2000 color space".into()),
    };
    for y in image.y0..image.y1 {
        for x in image.x0..image.x1 {
            let [r, g, b] = sample_rgb(x, y);
            rgba.extend_from_slice(&[r, g, b, alpha.map_or(255, |channel| sample(channel, x, y))]);
        }
    }
    if alpha.is_some_and(|channel| channel.alpha == 2) {
        crate::items::canvas::straight_alpha(&mut rgba);
    }
    RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Invalid Canvas JPEG 2000 image size".into())
}

fn append_profiled_pixels(
    image: &CoreImage,
    colors: &[&CoreImageComp],
    alpha: Option<&CoreImageComp>,
    transform: &Transform16BitExecutor,
    rgba: &mut Vec<u8>,
) -> Result<(), String> {
    const CHUNK: u32 = 256;
    let mut src = [0u16; CHUNK as usize * 4];
    let mut rgb = [0u16; CHUNK as usize * 3];
    let mut opacity = [255; CHUNK as usize];
    let channels = colors.len();
    let premultiplied = alpha.is_some_and(|channel| channel.alpha == 2);
    let to_byte = |sample| ((u32::from(sample) + 128) / 257) as u8;
    for y in image.y0..image.y1 {
        for start in (image.x0..image.x1).step_by(CHUNK as usize) {
            let count = (image.x1 - start).min(CHUNK) as usize;
            for (index, sample) in src[..count * channels]
                .chunks_exact_mut(channels)
                .enumerate()
            {
                let x = start + index as u32;
                let a = alpha.map_or(u16::MAX, |channel| sample_scaled(channel, x, y, u16::MAX));
                opacity[index] = to_byte(a);
                for (value, component) in sample.iter_mut().zip(colors) {
                    let raw = sample_scaled(component, x, y, u16::MAX);
                    // ICC transforms take straight, normalized component samples.
                    *value = if premultiplied {
                        (u32::from(raw) * u32::from(u16::MAX) + u32::from(a) / 2)
                            .checked_div(u32::from(a))
                            .unwrap_or(0)
                            .min(u32::from(u16::MAX)) as u16
                    } else {
                        raw
                    };
                }
            }
            transform
                .transform(&src[..count * channels], &mut rgb[..count * 3])
                .map_err(|error| error.to_string())?;
            for (pixel, &a) in rgb[..count * 3].chunks_exact(3).zip(&opacity) {
                rgba.extend_from_slice(&[
                    to_byte(pixel[0]),
                    to_byte(pixel[1]),
                    to_byte(pixel[2]),
                    a,
                ]);
            }
        }
    }
    Ok(())
}

pub(super) fn encode(
    format: J2KFormat,
    size: [u32; 2],
    rgba: Vec<u8>,
    mut output: impl Write,
) -> Result<(), String> {
    let [width, height] = size;
    if !xrack_runtime::TextureData2D::accepts_size(size)
        || rgba.len() != width as usize * height as usize * 4
    {
        return Err("Invalid Canvas export dimensions".into());
    }
    let channels = if rgba.chunks_exact(4).all(|pixel| pixel[3] == 255) {
        3
    } else {
        4
    };
    let mut comps = Vec::with_capacity(channels);
    for channel in 0..channels {
        let mut data = Vec::new();
        data.try_reserve_exact(width as usize * height as usize)
            .map_err(|error| error.to_string())?;
        data.extend(rgba.chunks_exact(4).map(|pixel| i32::from(pixel[channel])));
        comps.push(CoreImageComp {
            dx: 1,
            dy: 1,
            w: width,
            h: height,
            prec: 8,
            bpp: 8,
            alpha: u16::from(channel == 3),
            data,
            ..Default::default()
        });
    }
    drop(rgba);
    let image = Image::from_core_image(CoreImage {
        x1: width,
        y1: height,
        numcomps: channels as u32,
        color_space: ColorSpace::Srgb,
        comps,
        ..Default::default()
    });
    let resolutions = (width.min(height).ilog2() + 1).min(6);
    let params = EncodeParameters::new().num_resolutions(resolutions);
    let encoded = match format {
        J2KFormat::JP2 => image.encode_jp2(params),
        J2KFormat::J2K => image.encode(params),
        J2KFormat::JPT => return Err("Unsupported Canvas JPEG 2000 output format".into()),
    }
    .map_err(|error| error.to_string())?;
    output
        .write_all(&encoded)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::canvas_images::{CanvasImageFormat, encode as encode_canvas, load_image};

    #[test]
    fn portable_jp2_preserves_alpha_and_resizes_through_canvas_loader() -> Result<(), String> {
        let size = [17, 23];
        let pixels = [22, 79, 234, 127].repeat(17 * 23);
        let format = CanvasImageFormat::from_mime_type("image/jp2")?;
        let encoded = encode_canvas(format, size, pixels.clone())?;
        let image = decode(encoded.clone())?;
        assert_eq!(image.dimensions(), (17, 23));
        assert_eq!(image.into_raw(), pixels);
        assert_eq!(load_image(encoded, [0, 8])?.size(), [6, 8]);
        Ok(())
    }

    #[test]
    fn jpeg2000_codestream_file_suffixes_reopen_as_lossless_image() -> Result<(), String> {
        let size = [17, 23];
        let pixels = [22, 79, 234, 127].repeat(17 * 23);
        for path in ["canvas.j2k", "canvas.J2C", "canvas.jpc"] {
            let format = CanvasImageFormat::from_path(std::path::Path::new(path))?;
            let encoded = encode_canvas(format, size, pixels.clone())?;
            assert!(encoded.starts_with(b"\xff\x4f\xff\x51"));
            assert_eq!(decode(encoded.clone())?.into_raw(), pixels);
            assert_eq!(load_image(encoded, [0, 0])?.size(), size);
        }
        Ok(())
    }

    #[test]
    fn portable_jp2_applies_embedded_icc_before_quantizing() -> Result<(), String> {
        let profile = ColorProfile::new_gray_with_gamma(1.0)
            .encode()
            .map_err(|error| error.to_string())?;
        let image = Image::from_core_image(CoreImage {
            x1: 273,
            y1: 2,
            numcomps: 2,
            color_space: ColorSpace::Gray,
            icc_profile_buf: profile,
            comps: [(32768, 0), (21845, 1)]
                .into_iter()
                .map(|(value, alpha)| CoreImageComp {
                    dx: 1,
                    dy: 1,
                    w: 273,
                    h: 2,
                    prec: 16,
                    bpp: 16,
                    alpha,
                    data: vec![value; 273 * 2],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        let jp2 = image
            .encode_jp2(EncodeParameters::new().num_resolutions(1))
            .map_err(|error| error.to_string())?;
        let decoded = decode(jp2)?;
        assert_eq!(decoded.dimensions(), (273, 2));
        assert!(
            decoded.pixels().all(|pixel| pixel.0 == [188, 188, 188, 85]),
            "linear gray 0.5 should convert to sRGB 188; first pixel is {:?}",
            decoded.get_pixel(0, 0)
        );
        Ok(())
    }
}

//! Image I/O for Cocoa formats outside the portable Canvas codecs.

use super::NativeImageFormat;
use ::image::RgbaImage;
use objc2_core_foundation::{
    CFData, CFDictionary, CFMutableData, CFNumber, CFNumberType, CFRetained, CFString, CFType,
    CGPoint, CGRect, CGSize, kCFAllocatorNull,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGContext,
    CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
};
use std::io::Write;
use std::ptr;

const RGBA_BITMAP: u32 = CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0;

fn color_space() -> Result<CFRetained<CGColorSpace>, String> {
    // SAFETY: The standard color space name is an immutable system constant.
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .ok_or_else(|| "Cannot allocate a Canvas sRGB color space".into())
}

fn read_dimension(properties: &CFDictionary, key: &CFString) -> Option<u32> {
    // SAFETY: Image I/O properties use CFString keys and retained CFType values.
    let properties = unsafe { properties.cast_unchecked::<CFString, CFType>() };
    let number = properties.get(key)?;
    let number = number.downcast_ref::<CFNumber>()?;
    let mut value = 0i64;
    // SAFETY: The output pointer references an initialized signed 64-bit value.
    if unsafe { number.value(CFNumberType::SInt64Type, ptr::from_mut(&mut value).cast()) } {
        u32::try_from(value).ok()
    } else {
        None
    }
}

pub(super) fn decode(format: NativeImageFormat, bytes: &[u8]) -> Result<RgbaImage, String> {
    // SAFETY: The source and image are used synchronously and dropped before
    // returning. Neither owns nor changes the borrowed bytes.
    let data = unsafe {
        CFData::with_bytes_no_copy(None, bytes.as_ptr(), bytes.len() as isize, kCFAllocatorNull)
    }
    .ok_or("Cannot allocate Canvas image input")?;
    // SAFETY: Image I/O retains data and no options are provided.
    let source = unsafe { CGImageSource::with_data(&data, None) }.ok_or_else(|| {
        format!(
            "Image I/O cannot open the Canvas {} image",
            format.mime_type()
        )
    })?;
    // SAFETY: This is a live source. HEIC containers can identify a primary image.
    let index = if format == NativeImageFormat::Heic {
        unsafe { source.primary_image_index() }
    } else {
        0
    };
    // SAFETY: Image I/O checks the index. There are no options to interpret.
    let properties = unsafe { source.properties_at_index(index, None) }
        .ok_or("Missing Canvas image dimensions")?;
    // SAFETY: Image I/O provides immutable property keys.
    let width = read_dimension(&properties, unsafe { kCGImagePropertyPixelWidth })
        .ok_or("Missing Canvas image width")?;
    let height = read_dimension(&properties, unsafe { kCGImagePropertyPixelHeight })
        .ok_or("Missing Canvas image height")?;
    xrack_assets::validate_canvas_image_size([width, height])?;
    // SAFETY: Dimensions are checked before asking Image I/O to decode this frame.
    let image = unsafe { source.image_at_index(index, None) }.ok_or_else(|| {
        format!(
            "Image I/O cannot decode the Canvas {} image",
            format.mime_type()
        )
    })?;
    let width = u32::try_from(CGImage::width(Some(&image))).map_err(|err| err.to_string())?;
    let height = u32::try_from(CGImage::height(Some(&image))).map_err(|err| err.to_string())?;
    xrack_assets::validate_canvas_image_size([width, height])?;
    let stride = width as usize * 4;
    let len = stride * height as usize;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(len).map_err(|err| err.to_string())?;
    rgba.resize(len, 0u8);
    let space = color_space()?;
    // SAFETY: The buffer matches the declared dimensions and stride. It stays
    // exclusively borrowed by the context until the synchronous draw finishes.
    let context = unsafe {
        CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            width as usize,
            height as usize,
            8,
            stride,
            Some(&space),
            RGBA_BITMAP,
        )
    }
    .ok_or("Cannot allocate a Canvas image bitmap")?;
    CGContext::draw_image(
        Some(&context),
        CGRect::new(CGPoint::ZERO, CGSize::new(width.into(), height.into())),
        Some(&image),
    );
    drop(context);
    crate::items::canvas::straight_alpha(&mut rgba);
    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "Invalid Canvas image dimensions".into())
}

pub(super) fn encode(
    format: NativeImageFormat,
    size: [u32; 2],
    mut rgba: Vec<u8>,
    mut output: impl Write,
) -> Result<(), String> {
    let [width, height] = size;
    if !xrack_runtime::TextureData2D::accepts_size(size)
        || rgba.len() != width as usize * height as usize * 4
    {
        return Err("Invalid Canvas export dimensions".into());
    }
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    let space = color_space()?;
    // SAFETY: The bytes remain alive and immutable through image encoding.
    let data = unsafe {
        CFData::with_bytes_no_copy(None, rgba.as_ptr(), rgba.len() as isize, kCFAllocatorNull)
    }
    .ok_or("Cannot allocate Canvas export input")?;
    let provider = CGDataProvider::with_cf_data(Some(&data))
        .ok_or("Cannot create a Canvas export data provider")?;
    // SAFETY: The provider's byte length and alpha layout match the bitmap.
    let image = unsafe {
        CGImage::new(
            width as usize,
            height as usize,
            8,
            32,
            width as usize * 4,
            Some(&space),
            CGBitmapInfo(RGBA_BITMAP),
            Some(&provider),
            ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .ok_or("Cannot create a Canvas export image")?;
    let data = CFMutableData::new(None, 0).ok_or("Cannot allocate encoded Canvas data")?;
    let identifier = CFString::from_str(match format {
        NativeImageFormat::Icns => "com.apple.icns",
        NativeImageFormat::Jpeg2000 => "public.jpeg-2000",
        NativeImageFormat::Heic => "public.heic",
    });
    // SAFETY: This destination has its own data and no options.
    let destination = unsafe { CGImageDestination::with_data(&data, &identifier, 1, None) }
        .ok_or_else(|| format!("Image I/O cannot encode Canvas {}", format.mime_type()))?;
    // SAFETY: The single image is retained through finalization, with no options supplied.
    unsafe { destination.add_image(&image, None) };
    if !unsafe { destination.finalize() } {
        return Err(format!(
            "Image I/O failed to encode Canvas {}",
            format.mime_type()
        ));
    }
    drop(destination);
    // SAFETY: The encoding has completed and data remains immutable for this write.
    output
        .write_all(unsafe { data.as_bytes_unchecked() })
        .map_err(|err| err.to_string())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::items::canvas_images::{CanvasImageFormat, encode as encode_canvas, load_image};
    use xrack_runtime::Image;

    #[test]
    fn native_canvas_formats_round_trip_top_to_bottom_and_resize() -> Result<(), String> {
        let mut rgba = vec![0; 32 * 32 * 4];
        for (row, pixels) in rgba.chunks_exact_mut(32 * 4).enumerate() {
            let color = if row < 16 {
                [230, 33, 19, 255]
            } else {
                [18, 64, 210, 255]
            };
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.copy_from_slice(&color);
            }
        }
        for format in [
            NativeImageFormat::Icns,
            NativeImageFormat::Jpeg2000,
            NativeImageFormat::Heic,
        ] {
            let codec = CanvasImageFormat::from_mime_type(format.mime_type())?;
            let encoded = encode_canvas(codec, [32, 32], rgba.clone())?;
            assert_eq!(
                NativeImageFormat::sniff(&encoded),
                Some(format),
                "{format:?}"
            );
            let decoded = decode(format, &encoded)?;
            assert_eq!(decoded.dimensions(), (32, 32));
            let top = decoded.get_pixel(16, 4).0;
            let bottom = decoded.get_pixel(16, 27).0;
            assert!(top[0] > 200 && top[2] < 40, "{format:?} top: {top:?}");
            assert!(
                bottom[0] < 40 && bottom[2] > 180,
                "{format:?} bottom: {bottom:?}"
            );
            let resized = load_image(encoded, [8, 0])?;
            assert!(matches!(resized, Image::Loaded(_)));
            assert_eq!(resized.size(), [8, 8]);
        }
        Ok(())
    }
}

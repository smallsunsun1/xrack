//! Portable HTML and alternative text for a rich clipboard. The decoder
//! consumes only a bounded, self-contained PNG supplied by the sender.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::ops::Range;
use xrack_runtime::{ImageAsset, ImageFormat, InlineImage, LoadedImage, StyledText};

const MAX_HTML: usize = 1024 * 1024;
const MAX_PIXELS: u64 = 4 * 1024 * 1024;
const MAX_PICTURES: usize = 128;

fn encode(image: &InlineImage, pixels: &mut u64) -> Option<String> {
    let asset = ImageAsset::from(image.source().clone());
    let data = asset.pixels()?;
    let size = if data.format == ImageFormat::Svg {
        [image.width().ceil() as u32, image.height().ceil() as u32]
    } else {
        data.size
    };
    if size.iter().any(|&v| !(1..=4096).contains(&v)) {
        return None;
    }
    let mut png = Vec::new();
    if data.format == ImageFormat::Png {
        let raster = crate::image::decode_png_with_limit(data.bytes, Some(pixels)).ok()?;
        crate::write_rgba_png(&mut png, raster.size, &raster.rgba).ok()?;
    } else {
        *pixels = pixels.checked_sub(u64::from(size[0]) * u64::from(size[1]))?;
        if data.format == ImageFormat::Rgba8 {
            crate::write_rgba_png(&mut png, size, crate::rgba8_pixels(data.bytes, size).ok()?)
                .ok()?;
        } else {
            let mut raster = crate::rasterize_svg(data.bytes, size).ok()?;
            crate::unpremultiply_rgba(&mut raster.rgba);
            crate::write_rgba_png(&mut png, size, &raster.rgba).ok()?;
        }
    }
    (png.len() <= MAX_HTML * 3 / 4).then(|| STANDARD.encode(png))
}

/// Pair with StyledText::clipboard_text for the same selection. A large
/// or unavailable asset retains its description or object character and
/// surrounding marks. All other pictures travel as PNG.
pub fn html(doc: &StyledText, range: Range<usize>) -> Option<String> {
    doc.text().get(range.clone())?;
    let images = doc.images_in(range.clone());
    let mut budget = MAX_PIXELS;
    let mut bytes = MAX_HTML;
    let mut payloads = Vec::new();
    if images.len() <= MAX_PICTURES && range.len() <= MAX_HTML {
        for entry in images {
            let Some(payload) = encode(&entry.image, &mut budget) else {
                continue;
            };
            let Some(left) = bytes.checked_sub(payload.len()) else {
                break;
            };
            bytes = left;
            payloads.push((entry.start, payload));
        }
    }
    let fragment = doc.html_fragment_with_png(range.clone(), &payloads)?;
    if fragment.len() <= MAX_HTML {
        return Some(fragment);
    }
    if payloads.is_empty() {
        return None;
    }
    doc.html_fragment_with_png(range, &[])
        .filter(|s| s.len() <= MAX_HTML)
}

/// Apply the runtime's plain-text and link checks before decoding any PNG.
/// No URLs or file paths reach the asset loader. Invalid input lets the host
/// fall back to its plain clipboard flavor.
pub fn paste(plain: &str, html: &str) -> Option<StyledText> {
    let mut budget = MAX_PIXELS;
    StyledText::from_clipboard_html_with_png(plain, html, |data| {
        let bytes = STANDARD.decode(data).map_err(|error| error.to_string())?;
        let picture = crate::image::decode_png_with_limit(&bytes, Some(&mut budget))?;
        LoadedImage::from_rgba8(picture.size, picture.rgba)
            .map(ImageAsset::Loaded)
            .ok_or_else(|| "Invalid clipboard image dimensions".to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relays_pixels_size_description_and_link_but_no_file_name() {
        let pixel = vec![13, 110, 85, 193, 240, 100, 19, 100];
        let doc=StyledText::from_html_with_inline_images(
            "<p>A<a href='#map'><img src='local.png' alt='Map &amp; tile' width='10.5' height='25'></a>B</p>",
            |_|Ok(ImageAsset::Loaded(LoadedImage::from_rgba8([2,1],pixel.clone()).unwrap()))
        ).unwrap();
        let wire = html(&doc, 0..doc.text().len()).unwrap();
        assert!(wire.contains("data:image/png;base64,"));
        assert!(!wire.contains("local.png"));
        for text in [doc.text(), "AMap & tileB"] {
            let decoded = paste(text, &wire).unwrap();
            let image = decoded.inline_image_at(1).unwrap();
            assert_eq!(decoded.links()[0].href, "#map");
            assert_eq!(image.alt(), "Map & tile");
            assert_eq!((image.width(), image.height()), (10.5, 25.));
            let asset = ImageAsset::from(image.source().clone());
            assert_eq!(asset.pixels().unwrap().bytes, pixel);
        }
        assert!(paste("AMapB", &wire).is_none());
        assert!(
            paste(
                "AMap & tileB",
                &wire.replace("data:image/png;base64,", "https://example.org/")
            )
            .is_none()
        );
    }

    #[test]
    fn unlabelled_and_named_images_require_matching_evidence_in_the_plain_flavor() {
        let pixel =
            ImageAsset::Loaded(LoadedImage::from_rgba8([1, 1], vec![10, 20, 30, 255]).unwrap());
        let doc = StyledText::from_html_with_inline_images(
            "<b>a<img src='A'>b<img src='B' alt='West'>c<img src='C' alt=''></b>",
            |_| Ok(pixel.clone()),
        )
        .unwrap();
        let range = 0..doc.text().len();
        let plain = doc.clipboard_text(range.clone()).unwrap();
        assert_eq!(plain, "a\u{fffc}bWestc\u{fffc}");
        assert_eq!(doc.plain_text_with_alternatives(), "abWestc");
        assert!(!doc.to_html().contains('\u{fffc}'));
        let wire = html(&doc, range.clone()).unwrap();
        assert_eq!(wire.matches("data:image/png;base64,").count(), 3);
        assert_eq!(paste(&plain, &wire).unwrap(), doc);
        assert_eq!(paste(doc.text(), &wire).unwrap(), doc);
        for wrong in ["abWestc", "a\u{fffc}bWestc", "a\u{fffc}bEastc\u{fffc}"] {
            assert!(paste(wrong, &wire).is_none());
        }
        // If a picture exceeds the PNG budget, preserve the plain pair
        // and character marks without manufacturing any image resource.
        let limited = doc.html_fragment_with_png(range, &[]).unwrap();
        let received = paste(&plain, &limited).unwrap();
        assert_eq!(received.text(), plain);
        assert!(received.inline_images().is_empty());
        assert!(received.runs()[0].style.bold);
    }

    #[test]
    fn rejects_untrusted_sources_invalid_bytes_and_oversized_decodes() {
        for path in [
            "file:///tmp/n.png",
            "data:image/svg+xml;base64,AA==",
            "data:image/png;base64,AA==",
            "../a.png",
            "https://example.org/x.png",
        ] {
            for text in ["alt", "\u{fffc}"] {
                assert!(paste(text, &format!("<img src='{path}' alt='alt'>")).is_none());
            }
        }
        let mut bytes = Vec::new();
        crate::write_rgba_png(&mut bytes, [2, 2], &[128; 16]).unwrap();
        let mut remaining = 7;
        assert!(crate::image::decode_png_with_limit(&bytes, Some(&mut remaining)).is_ok());
        assert_eq!(remaining, 3);
        assert!(crate::image::decode_png_with_limit(&bytes, Some(&mut remaining)).is_err());
    }
}

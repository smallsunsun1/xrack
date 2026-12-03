//! ICNS containers with PNG image blocks, plus compressed payload discovery.

use ::image::{RgbaImage, imageops::FilterType};
use std::{io::Write, ops::Range};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const JP2_SIGNATURE: &[u8] = b"\0\0\0\x0cjP  \r\n\x87\n";
const HEADER: usize = 8;

pub(super) enum IconImage {
    Compressed(Range<usize>),
    Legacy(RgbaImage),
}

struct Block {
    kind: ::icns::OSType,
    payload: Range<usize>,
}

fn read_header(bytes: &[u8], offset: usize) -> Option<([u8; 4], usize)> {
    let header = bytes.get(offset..)?.get(..HEADER)?;
    let kind = header[..4].try_into().ok()?;
    let size = u32::from_be_bytes(header[4..].try_into().ok()?) as usize;
    (size >= HEADER).then_some((kind, size))
}

fn icon_blocks(
    bytes: &[u8],
    range: Range<usize>,
) -> impl Iterator<Item = Result<Block, String>> + '_ {
    let mut offset = range.start;
    std::iter::from_fn(move || {
        if offset >= range.end {
            return None;
        }
        let result = read_header(bytes, offset).and_then(|(kind, size)| {
            let next = offset.checked_add(size)?;
            (next <= range.end).then_some(Block {
                kind: ::icns::OSType(kind),
                payload: offset + HEADER..next,
            })
        });
        offset = result.as_ref().map_or(range.end, |block| block.payload.end);
        Some(result.ok_or_else(|| "Truncated Canvas ICNS block".into()))
    })
}

/// Select the first image in the container. A separate legacy mask is
/// searched only in the image's own family or variant.
pub(super) fn read_icon(bytes: &[u8]) -> Result<Option<IconImage>, String> {
    let (_, limit) = read_header(bytes, 0)
        .filter(|(kind, limit)| kind == b"icns" && *limit <= bytes.len())
        .ok_or("Truncated Canvas ICNS container")?;
    for block in icon_blocks(bytes, HEADER..limit) {
        let block = block?;
        let icon = if matches!(
            &block.kind.0,
            b"tile" | b"over" | b"open" | b"drop" | b"odrp"
        ) {
            let mut icon = None;
            for candidate in icon_blocks(bytes, block.payload.clone()) {
                icon = read_block(bytes, candidate?, block.payload.clone())?;
                if icon.is_some() {
                    break;
                }
            }
            icon
        } else {
            read_block(bytes, block, HEADER..limit)?
        };
        if icon.is_some() {
            return Ok(icon);
        }
    }
    Ok(None)
}

fn read_block(
    bytes: &[u8],
    block: Block,
    family: Range<usize>,
) -> Result<Option<IconImage>, String> {
    let data = &bytes[block.payload.clone()];
    if data.starts_with(PNG_SIGNATURE) || data.starts_with(JP2_SIGNATURE) {
        return Ok(Some(IconImage::Compressed(block.payload)));
    }
    let Some(kind) = ::icns::IconType::from_ostype(block.kind) else {
        return Ok(None);
    };
    if matches!(
        kind.encoding(),
        ::icns::Encoding::Mask8 | ::icns::Encoding::JP2PNG
    ) {
        return Ok(None);
    }
    let element = ::icns::IconElement::new(block.kind, clone_payload(data)?);
    let mut mask = None;
    if let Some(mask_kind) = kind.mask_type() {
        for other in icon_blocks(bytes, family) {
            let other = other?;
            if other.kind == mask_kind.ostype() {
                mask = Some(::icns::IconElement::new(
                    other.kind,
                    clone_payload(&bytes[other.payload])?,
                ));
                break;
            }
        }
    }
    let image = mask
        .as_ref()
        .and_then(|mask| element.decode_image_with_mask(mask).ok())
        .map_or_else(|| element.decode_image(), Ok)
        .map_err(|error| error.to_string())?
        .convert_to(::icns::PixelFormat::RGBA);
    let rgba = RgbaImage::from_raw(image.width(), image.height(), image.into_data().into_vec())
        .ok_or("Invalid Canvas ICNS bitmap")?;
    Ok(Some(IconImage::Legacy(rgba)))
}

fn clone_payload(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut payload = Vec::new();
    payload
        .try_reserve_exact(bytes.len())
        .map_err(|error| error.to_string())?;
    payload.extend_from_slice(bytes);
    Ok(payload)
}

/// Encode a single PNG image in an ICNS container.
pub(super) fn encode(size: [u32; 2], rgba: Vec<u8>, mut output: impl Write) -> Result<(), String> {
    let [width, height] = size;
    if !xrack_runtime::TextureData2D::accepts_size(size) {
        return Err("Invalid Canvas export dimensions".into());
    }
    let image = RgbaImage::from_raw(width, height, rgba).ok_or("Invalid Canvas pixel buffer")?;
    let shorter = width.min(height);
    let nominal = shorter.clamp(16, 1024);
    let side = 1 << nominal.ilog2();
    let kind = match side {
        16 => b"icp4",
        32 => b"icp5",
        64 => b"icp6",
        128 => b"ic07",
        256 => b"ic08",
        512 => b"ic09",
        _ => b"ic10",
    };
    // A non-square image is resized to the selected square. A square
    // payload below 16 pixels keeps its encoded dimensions, as in Qt.
    let image = if width != height || side != shorter.max(16) {
        ::image::imageops::resize(&image, side, side, FilterType::Triangle)
    } else {
        image
    };
    let mut png = Vec::new();
    xrack_assets::write_rgba_png(&mut png, [image.width(), image.height()], image.as_raw())?;
    let block_size = u32::try_from(HEADER + png.len()).map_err(|err| err.to_string())?;
    let total = block_size + HEADER as u32;
    output
        .write_all(b"icns")
        .and_then(|()| output.write_all(&total.to_be_bytes()))
        .and_then(|()| output.write_all(kind))
        .and_then(|()| output.write_all(&block_size.to_be_bytes()))
        .and_then(|()| output.write_all(&png))
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::canvas_images::{CanvasImageFormat, encode as encode_canvas, load_image};

    #[test]
    fn icns_png_container_matches_icon_size_selection() -> Result<(), String> {
        let codec = CanvasImageFormat::from_path(std::path::Path::new("sample.icns"))?;
        for (input, output) in [
            ([8, 8], [8, 8]),
            ([24, 24], [16, 16]),
            ([32, 24], [16, 16]),
            ([64, 64], [64, 64]),
            ([1100, 1024], [1024, 1024]),
        ] {
            let pixels = [230, 33, 19, 255].repeat(input[0] as usize * input[1] as usize);
            let encoded = encode_canvas(codec, input, pixels)?;
            assert!(matches!(
                read_icon(&encoded)?,
                Some(IconImage::Compressed(_))
            ));
            assert_eq!(load_image(encoded, [0, 0])?.size(), output);
        }
        Ok(())
    }

    #[test]
    fn rejects_a_chunk_outside_the_declared_container() {
        let data = b"icns\0\0\0\x10icp4\0\0\0\x18";
        assert!(read_icon(data).is_err());
    }
    #[test]
    fn legacy_monochrome_icon_keeps_its_embedded_mask() -> Result<(), String> {
        let mut encoded = b"icns\0\0\x01\x10ICN#\0\0\x01\x08".to_vec();
        encoded.extend([255; 128]);
        encoded.extend([0xaa; 128]);
        let Some(IconImage::Legacy(image)) = read_icon(&encoded)? else {
            return Err("Missing Canvas legacy ICNS icon".into());
        };
        assert_eq!(image.dimensions(), (32, 32));
        assert_eq!(image.get_pixel(0, 0).0, [0, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [0, 0, 0, 0]);
        Ok(())
    }
}

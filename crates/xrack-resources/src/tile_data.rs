//! Bounded binary Tiled layer decoding for both TMX and JSON chunks.
use std::io::Read;
type Result<T> = std::result::Result<T, String>;
const MAX_BYTES: usize = 16 * 1024 * 1024;

fn bytes(text: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut bits = 0;
    let mut buffer = 0u16;
    let mut end = 0;
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            end += 1;
            if end > 2 {
                return Err("Invalid base64 padding".into());
            }
            continue;
        }
        if end != 0 {
            return Err("Data after base64 padding".into());
        }
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("Invalid base64 tile data".into()),
        };
        buffer = (buffer << 6) | u16::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            data.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
            if data.len() > MAX_BYTES + 65536 {
                return Err("Encoded tile data exceeds 16 MiB".into());
            }
        }
    }
    if buffer != 0 || bits != end * 2 {
        return Err("Invalid base64 tail".into());
    }
    Ok(data)
}
fn bounded(source: impl Read, n: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    source
        .take(n as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

pub fn decode_tiled_layer(text: &str, compression: &str, cells: usize) -> Result<Vec<u32>> {
    let n = cells
        .checked_mul(4)
        .filter(|&v| v > 0 && v <= MAX_BYTES)
        .ok_or("Invalid tile grid size")?;
    let packed = bytes(text)?;
    let raw = match compression {
        "" => packed,
        "zlib" => crate::layered::inflate(&packed, n).map_err(|e| e.to_string())?,
        "gzip" => bounded(flate2::read::GzDecoder::new(&packed[..]), n)?,
        "zstd" => {
            let (frame, _) =
                ruzstd::frame::read_frame_header(&mut &packed[..]).map_err(|e| e.to_string())?;
            if frame.header.window_size().map_err(|e| e.to_string())? > MAX_BYTES as u64
                || frame.header.frame_content_size() > n as u64
            {
                return Err("Oversized Tiled Zstandard window or content".into());
            }
            bounded(
                ruzstd::StreamingDecoder::new(&packed[..]).map_err(|e| e.to_string())?,
                n,
            )?
        }
        _ => return Err("Expected zlib, gzip, zstd or uncompressed tile bytes".into()),
    };
    if raw.len() != n {
        return Err("Tiled chunk data has the wrong length".into());
    }
    Ok(raw
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiled_bytes_are_little_endian_and_exact() {
        for (name, data) in [
            ("", "AQAAAAIAAKA="),
            ("zlib", "eJxjZGBgYGJgWAAAALgApA=="),
            ("gzip", "H4sIAAAAAAAC/2NkYGBgYmBYAACUtFfVCAAAAA=="),
        ] {
            assert_eq!(decode_tiled_layer(data, name, 2).unwrap(), [1, 0xa0000002]);
            assert!(decode_tiled_layer(data, name, 1).is_err());
        }
        for data in ["AAA?", "=AAA", "=AAAAAA", "AQAAAB==", "AQAAA", "AAAA===="] {
            assert!(decode_tiled_layer(data, "", 1).is_err());
        }
    }
}

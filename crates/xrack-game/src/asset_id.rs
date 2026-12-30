//! Content-addressed files share the same identity in native and browser
//! builds. The initial trusted manifest supplies the expected filenames.
use sha2::{Digest, Sha256};

/// Stable fingerprint for comparing content or decoded frame buffers.
pub fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|&v| {
            [
                DIGITS[(v >> 4) as usize] as char,
                DIGITS[(v & 15) as usize] as char,
            ]
        })
        .collect()
}

/// Files named by the author rely on their containing package for integrity.
/// The cooker names immutable payloads with a 64-digit content address.
pub fn matches(name: &str, bytes: &[u8]) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(base, _)| base);
    stem.len() != 64 || !stem.bytes().all(|v| v.is_ascii_hexdigit()) || digest(bytes) == stem
}

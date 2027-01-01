//! The Cargo workspace type-checks against the native declarations from Bazel.
//! Release staging replaces this file with package-local bindings and payload.
#![allow(nonstandard_style, dead_code, unnecessary_transmutes)]

include!(env!(
    "XRACK_MEDIA_BINDINGS",
    "Set XRACK_MEDIA_BINDINGS to the ffmpeg_bindings.rs from //crates/xrack-media:ffmpeg_bindings"
));

pub const LIBRARY: &[u8] = &[];
pub const LIBRARY_SHA256: &str = "";

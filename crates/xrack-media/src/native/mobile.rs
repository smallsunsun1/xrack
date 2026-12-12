use super::HdrToSrgb;
use crate::ff::XrackMediaApi;
use std::sync::OnceLock;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::set_android_tls_vm;
#[cfg(target_os = "android")]
pub(crate) mod android_focus;

fn table() -> Option<&'static XrackMediaApi> {
    static API: OnceLock<Option<&'static XrackMediaApi>> = OnceLock::new();
    // SAFETY: Bazel links the C function and its immutable static table into the
    // application. These bindings are generated from the same target headers.
    *API.get_or_init(|| unsafe {
        crate::ff::xrack_media_install_mobile_tls();
        crate::ff::xrack_media_api_v3().as_ref()
    })
}

pub fn load() -> Result<(), &'static str> {
    table().map(|_| ()).ok_or("mobile media API table is empty")
}

pub(crate) fn hdr_to_srgb() -> Option<HdrToSrgb> {
    Some(crate::ff::xrack_hdr_to_srgb_v1)
}

#[expect(
    clippy::expect_used,
    reason = "decoder constructors load the media API before requesting its function pointers"
)]
pub(crate) fn api() -> &'static XrackMediaApi {
    table().expect("loaded mobile media API")
}

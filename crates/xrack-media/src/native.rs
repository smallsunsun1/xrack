//! Load the same versioned FFmpeg API from a desktop library or a mobile archive.

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod mobile;

pub(crate) use crate::audio_device::AudioDevice;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use desktop::load;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) use desktop::{api, hdr_to_srgb, voice_open};
#[cfg(target_os = "android")]
pub(crate) use mobile::android_focus;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use mobile::load;
#[cfg(target_os = "android")]
pub use mobile::set_android_tls_vm;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) use mobile::{api, hdr_to_srgb};

type HdrToSrgb = unsafe extern "C" fn(
    *mut *mut crate::ff::SwsContext,
    *const crate::ff::AVFrame,
    *mut u8,
    i32,
) -> i32;

#[expect(
    clippy::expect_used,
    reason = "the desktop loader checks the API table and the mobile archive supplies every entry"
)]
pub(crate) fn required_function<F>(function: Option<F>, name: &str) -> F {
    function.expect(name)
}

macro_rules! media_function {
    ($name:ident) => {
        $crate::native::required_function($crate::native::api().$name, stringify!($name))
    };
}
pub(crate) use media_function;

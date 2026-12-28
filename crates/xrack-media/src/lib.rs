//! FFmpeg-backed media playback and desktop and mobile voice I/O.
#[cfg(all(
    target_os = "android",
    any(feature = "bazel_bindings", feature = "ffmpeg")
))]
mod android_focus;
#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
mod audio_device;
#[cfg(feature = "ffmpeg")]
mod decoder;
#[cfg(feature = "ffmpeg")]
mod native;
#[cfg(feature = "ffmpeg")]
mod player;
#[cfg(feature = "ffmpeg")]
mod playout;
#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
mod sound;
#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
pub use sound::{StereoPreview, StereoStream, StreamStats, decode_effect, decode_effect_blocks};
#[cfg(feature = "ffmpeg")]
mod subtitles;
#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
pub mod voice;

#[cfg(all(
    target_os = "android",
    any(feature = "bazel_bindings", feature = "ffmpeg")
))]
#[doc(hidden)]
pub use android_focus::register_android_focus;
#[cfg(feature = "ffmpeg")]
pub use decoder::{VideoDecoder, VideoFrame};
#[cfg(feature = "ffmpeg")]
pub use native::load as check_native_backend;
#[cfg(all(target_os = "android", feature = "ffmpeg"))]
#[doc(hidden)]
pub use native::set_android_tls_vm;
#[cfg(feature = "ffmpeg")]
pub use player::install;

#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
pub fn install_sound_effects() {
    xrack_runtime::register_sound_backend(sound::open);
}

#[cfg(all(feature = "bazel_bindings", feature = "ffmpeg"))]
use xrack_ffmpeg_sys as ff;

#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
#[derive(Debug)]
pub struct MediaError(pub(crate) String);

#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
impl std::fmt::Display for MediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(any(feature = "ffmpeg", feature = "bazel_bindings"))]
impl std::error::Error for MediaError {}

#[cfg(all(
    feature = "ffmpeg",
    not(feature = "bazel_bindings"),
    target_os = "macos",
    target_arch = "aarch64"
))]
use xrack_media_bin_aarch64_apple_darwin as ff;
#[cfg(all(
    feature = "ffmpeg",
    not(feature = "bazel_bindings"),
    target_os = "windows",
    target_arch = "aarch64",
    target_env = "msvc"
))]
use xrack_media_bin_aarch64_pc_windows_msvc as ff;
#[cfg(all(
    feature = "ffmpeg",
    not(feature = "bazel_bindings"),
    target_os = "linux",
    target_arch = "aarch64",
    target_env = "gnu"
))]
use xrack_media_bin_aarch64_unknown_linux_gnu as ff;
#[cfg(all(
    feature = "ffmpeg",
    not(feature = "bazel_bindings"),
    target_os = "windows",
    target_arch = "x86_64",
    target_env = "msvc"
))]
use xrack_media_bin_x86_64_pc_windows_msvc as ff;
#[cfg(all(
    feature = "ffmpeg",
    not(feature = "bazel_bindings"),
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
))]
use xrack_media_bin_x86_64_unknown_linux_gnu as ff;

//! Offline asset readers and the native pack writer used by the Bazel driver.
mod project {
    pub(crate) mod format;
}
pub mod files;
pub use files::MAX_ASSET_BYTES;
mod image;
pub mod scene_effect;
pub mod shader2d;
pub mod shader_uniforms;
pub use image::*;

// Serialization and deserialization intentionally share one wire definition.
// The compiler only writes packs, so decoder methods have no callers here.
#[allow(dead_code)]
pub mod native;

//! Image decoding and SVG path parsing shared by the compiler and renderer.
#[cfg(feature = "render")]
mod canvas_stroke;
#[doc(hidden)]
#[cfg(feature = "render")]
pub use canvas_stroke::{CanvasStrokeContour, CanvasStrokeRun, clip_canvas_stroke};
#[doc(hidden)]
pub mod files;
#[doc(hidden)]
#[cfg(feature = "shader")]
pub mod scene_effect;
#[doc(hidden)]
#[cfg(feature = "render")]
pub mod shader2d;
#[doc(hidden)]
#[cfg(feature = "shader")]
pub mod shader_uniforms;

#[cfg(feature = "project")]
pub mod project;

pub use files::MAX_ASSET_BYTES;

#[cfg(feature = "render")]
pub mod rich_clipboard;

#[cfg(feature = "render")]
mod image;
#[cfg(feature = "render")]
pub use image::*;

#[cfg(feature = "render")]
mod svg_sequence;
#[cfg(all(feature = "render", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub use svg_sequence::prepare_svg_draws;
#[cfg(feature = "render")]
pub use svg_sequence::{prepared_svg, register_svg_sequence};

#[cfg(feature = "render")]
mod pool;
#[cfg(feature = "render")]
mod terrain;
#[cfg(feature = "render")]
pub use pool::{AssetPool, AssetUsage, Preload};
#[cfg(feature = "render")]
pub use terrain::{TerrainCell, TerrainStream};
#[cfg(feature = "render")]
mod live;
#[cfg(feature = "render")]
pub use live::{AssetGraph, GpuLease, GpuOutcome, GpuSubmission, LiveAsset};
#[cfg(feature = "render")]
mod notifications;
#[cfg(feature = "render")]
pub use notifications::{AssetEvent, AssetEvents};
#[cfg(feature = "render")]
mod database;
#[cfg(feature = "render")]
pub use database::{AssetDatabase, AssetHandle, AssetKey, AssetServer, AssetSource, AssetStatus};

#[cfg(feature = "render")]
pub mod cook;

#[cfg(feature = "render")]
pub mod native;

#[cfg(feature = "render")]
pub mod pages;

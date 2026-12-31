pub(crate) mod canvas;
mod canvas_bitmaps;
pub(crate) mod canvas_images;
mod canvas_pixmaps;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod canvas_readback_web;
mod canvas_shadow;
pub(crate) mod canvas_tiles;
// The native tile worker transfers GPU objects between Rust threads. On
// the web a dedicated worker owns the complete surface and renderer.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod canvas_worker;
pub(crate) mod controls;
pub(crate) mod custom_item;
mod editor_lens;
pub(crate) mod entry;
mod light_table;
pub(crate) mod primitive;
pub(crate) mod range;
pub(crate) mod rectangle;
pub(crate) mod shader_effect;
pub(crate) mod shadow;
pub(crate) mod vector;
pub(crate) mod vector_masks;
mod visual;

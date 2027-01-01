//! Scene input for import, serialization, and generated code. None of these
//! types borrow a live component, model, window or mutable scene.

pub(crate) mod camera;
pub mod effect;
pub(crate) mod environment;
pub(crate) mod instances;
pub(crate) mod lighting;
pub(crate) mod model_blend;
pub(crate) mod rotation;
pub(crate) mod sky;
mod vector;

pub use vector::Vector3D;

/// The default content layer for an authored model, light or camera.
pub const MAIN_LAYER: u64 = 1;

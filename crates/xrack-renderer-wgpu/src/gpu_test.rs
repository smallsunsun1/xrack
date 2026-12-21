//! Standalone GPU probe using the renderer's selection and query modules.
mod gpu;
pub use gpu::{GpuCapabilities, GpuRequirement, GpuSelection};
mod scene3d {
    pub(crate) mod ray {
        pub(crate) mod native;
    }
}

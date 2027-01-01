use crate::shader_uniforms::uniform_interface;
pub use crate::shader_uniforms::{
    ShaderUniformField as SkyUniformField, ShaderUniformType as SkyUniformType,
};
use std::sync::Arc;

#[doc(hidden)]
pub const MAX_SKY_UNIFORM_SLOTS: usize = 1024;

/// Shader source plus the uniform schema validated by the asset compiler.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkyShader {
    pub source: Arc<str>,
    pub fields: Box<[SkyUniformField]>,
    pub uniform_interface: String,
}

impl SkyShader {
    pub fn new(source: Arc<str>, fields: Vec<SkyUniformField>) -> Self {
        let uniform_interface =
            uniform_interface(&fields, 2, "xr_sky_uniforms", "sky_uniforms", "SkyUniforms");
        Self {
            source,
            fields: fields.into_boxed_slice(),
            uniform_interface,
        }
    }
}
/// Raw shader entrypoint shared by compile-time WGSL validation and the GPU.
#[doc(hidden)]
pub const SKY_PROGRAM_ENTRY: &str = include_str!("../sky_program.wgsl");

#[doc(hidden)]
pub const SKY_RAY_WGSL: &str = include_str!("../sky_ray.wgsl");

#[doc(hidden)]
pub const SKY_SCREEN_ENTRY: &str = include_str!("../sky_screen.wgsl");

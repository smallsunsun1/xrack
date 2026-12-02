use std::sync::Arc;

use crate::shader_uniforms::{pack_uniforms, uniform_interface};
use crate::{Color, RecordValue};

use super::lighting::linear_color;

pub use crate::shader_uniforms::{
    ShaderUniformField as SkyUniformField, ShaderUniformType as SkyUniformType,
};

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

    pub(super) fn pack_uniforms(&self, values: Option<&RecordValue>) -> Arc<[[u32; 4]]> {
        pack_uniforms(&self.fields, values, linear_rgba, false)
            .unwrap_or_default()
            .into()
    }
}

fn linear_rgba(color: Color) -> [f32; 4] {
    let [r, g, b] = linear_color(color);
    [r, g, b, f32::from(color.0.to_be_bytes()[3]) / 255.0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Length, Point2D, Quaternion3D, Transform2D, Value, Vector3D};

    #[test]
    fn named_uniforms_pack_booleans_colors_and_padded_matrix_columns() {
        use SkyUniformType::*;
        let shader = SkyShader::new(
            "".into(),
            [
                ("enabled", Bool),
                ("signed", Int),
                ("unsigned", Uint),
                ("sun_gain", Float),
                ("offset", Vec2),
                ("direction", Vec3),
                ("tint", Vec4),
                ("rotation", Vec4),
                ("transform", Mat3),
                ("absent", Float),
            ]
            .into_iter()
            .map(|(name, kind)| SkyUniformField {
                name: name.into(),
                kind,
            })
            .collect(),
        );
        let inputs = RecordValue::new(
            "SkySettings",
            [
                ("enabled", Value::Bool(true)),
                ("signed", Value::Int(-29)),
                ("unsigned", Value::Int(i64::MAX)),
                ("sun-gain", Value::Float(1.25)),
                (
                    "offset",
                    Value::Point2D(Point2D::new(Length(2.0), Length(4.0))),
                ),
                ("direction", Value::Vector3D(Vector3D::new(1.0, -2.0, 3.0))),
                ("tint", Value::Color(Color(0x80808080))),
                ("rotation", Value::Quaternion3D(Quaternion3D::default())),
                (
                    "transform",
                    Value::Transform2D(Transform2D::from_coefficients([
                        2.0, 3.0, 4.0, 5.0, 6.0, 7.0,
                    ])),
                ),
            ]
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect(),
        );
        let words = shader.pack_uniforms(Some(&inputs));
        let floats = |index: usize| words[index].map(f32::from_bits);
        assert_eq!(words.len(), 12);
        assert_eq!(words[0], [1, 0, 0, 0]);
        assert_eq!(words[1][0] as i32, -29);
        assert_eq!(words[2][0], u32::MAX);
        assert_eq!(floats(3), [1.25, 0.0, 0.0, 0.0]);
        assert_eq!(floats(4), [2.0, 4.0, 0.0, 0.0]);
        assert_eq!(floats(5), [1.0, -2.0, 3.0, 0.0]);
        assert!((floats(6)[0] - 0.21586).abs() < 0.0001);
        assert_eq!(floats(6)[3], 128.0 / 255.0);
        assert_eq!(floats(7), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(floats(8), [2.0, 3.0, 0.0, 0.0]);
        assert_eq!(floats(9), [4.0, 5.0, 0.0, 0.0]);
        assert_eq!(floats(10), [6.0, 7.0, 1.0, 0.0]);
        assert_eq!(words[11], [0; 4]);
        assert!(shader.uniform_interface.contains("array<vec4<u32>, 12>"));
    }
}

pub use xrack_runtime::shader_uniforms::ShaderUniformField;
use xrack_runtime::shader_uniforms::ShaderUniformType;

pub fn uniform_fields(
    module: &naga::Module,
    name: &str,
    limit: usize,
) -> Result<Vec<ShaderUniformField>, String> {
    use naga::{Scalar, ScalarKind, TypeInner, VectorSize};

    let Some((_, layout)) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some(name))
    else {
        return Ok(Vec::new());
    };
    let TypeInner::Struct { members, .. } = &layout.inner else {
        return Err(format!("{name} must be a WGSL struct"));
    };
    const F32: Scalar = Scalar {
        kind: ScalarKind::Float,
        width: 4,
    };
    let mut fields = Vec::with_capacity(members.len());
    for member in members {
        let name = member
            .name
            .clone()
            .ok_or("shader uniform members require names")?;
        let kind = match module.types[member.ty].inner {
            TypeInner::Scalar(Scalar {
                kind: ScalarKind::Bool,
                ..
            }) => ShaderUniformType::Bool,
            TypeInner::Scalar(Scalar {
                kind: ScalarKind::Sint,
                width: 4,
            }) => ShaderUniformType::Int,
            TypeInner::Scalar(Scalar {
                kind: ScalarKind::Uint,
                width: 4,
            }) => ShaderUniformType::Uint,
            TypeInner::Scalar(F32) => ShaderUniformType::Float,
            TypeInner::Vector {
                size: VectorSize::Bi,
                scalar: F32,
            } => ShaderUniformType::Vec2,
            TypeInner::Vector {
                size: VectorSize::Tri,
                scalar: F32,
            } => ShaderUniformType::Vec3,
            TypeInner::Vector {
                size: VectorSize::Quad,
                scalar: F32,
            } => ShaderUniformType::Vec4,
            TypeInner::Matrix {
                columns: VectorSize::Tri,
                rows: VectorSize::Tri,
                scalar: F32,
            } => ShaderUniformType::Mat3,
            _ => {
                return Err(format!(
                    "shader uniform {name:?} requires bool, i32, u32, f32, an f32 vector, or mat3x3<f32>"
                ));
            }
        };
        fields.push(ShaderUniformField { name, kind });
    }
    let slots: usize = fields.iter().map(|field| field.kind.slots()).sum();
    if slots > limit {
        return Err(format!(
            "{name} exceeds the {} byte uniform buffer limit",
            limit * 16
        ));
    }
    Ok(fields)
}

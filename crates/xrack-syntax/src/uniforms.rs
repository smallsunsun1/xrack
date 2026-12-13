//! Adapts source types to the shader interface. Core owns the GPU layout.
use crate::ast::Type;
use xrack_core::shader_uniforms::{ShaderUniformField, ShaderUniformType};

pub fn accepts_type(kind: ShaderUniformType, ty: &Type) -> bool {
    use ShaderUniformType as Kind;
    match kind {
        Kind::Bool => ty == &Type::Bool,
        Kind::Int | Kind::Uint => ty == &Type::Int,
        Kind::Float => matches!(ty, Type::Int | Type::Float | Type::Length | Type::Percent),
        Kind::Vec2 => matches!(ty, Type::Point2D | Type::Vector2D),
        Kind::Vec3 => matches!(ty, Type::Point3D | Type::Vector3D),
        Kind::Vec4 => matches!(ty, Type::Color | Type::Quaternion3D),
        Kind::Mat3 => ty == &Type::Transform2D,
    }
}

/// Report incompatible record fields using the same name and type rules as GPU packing.
pub fn type_mismatch(field: &ShaderUniformField, name: &str, ty: &str) -> Option<String> {
    (name.replace('-', "_") == field.name
        && !Type::parse(ty).is_some_and(|ty| accepts_type(field.kind, &ty)))
    .then(|| format!("shader uniform {name:?} expects {:?}, got {ty}", field.kind))
}

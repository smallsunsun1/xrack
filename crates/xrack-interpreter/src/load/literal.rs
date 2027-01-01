//! Instantiate the payload once during loading. The compiler never links
//! the interpreter's value constructors or field readers.
use super::{
    Op, invalid,
    values::{kind, runtime_default},
};
use crate::{Result, Value};
use xrack_mlir::literal::{self, Literal};
use xrack_runtime as runtime;
use xrack_syntax::ast::Type;

macro_rules! enum_values {
    ($($kind:ident { $($name:literal => $variant:ident,)* })*) => {
        fn enum_value(ty: &Type, spelling: &str) -> Option<Value> {
            match (ty, spelling) {
                $($((Type::$kind, $name) => Some(Value::$kind(runtime::$kind::$variant)),)*)*
                _ => None,
            }
        }
    }
}
xrack_syntax::builtin_enum_literals!(enum_values);

pub(super) fn materialize(op: Op<'_>, ty: &Type, spelling: &str) -> Result<Value> {
    let literal =
        literal::decode_with(ty, spelling, enum_value).map_err(|error| invalid(op, error))?;
    Ok(match literal {
        Literal::Int(value) => Value::Int(value),
        Literal::Bool(value) => Value::Bool(value),
        Literal::Float(value) => Value::Float(value),
        Literal::Length(value) => Value::Length(value),
        Literal::Point2D([x, y]) => Value::Point2D(runtime::Point2D::new(
            runtime::Length(x),
            runtime::Length(y),
        )),
        Literal::Point3D([x, y, z]) => Value::Point3D(runtime::Point3D::new(x, y, z)),
        Literal::Vector3D([x, y, z]) => Value::Vector3D(runtime::Vector3D::new(x, y, z)),
        Literal::Quaternion3D([x, y, z, w]) => {
            Value::Quaternion3D(runtime::Quaternion3D::new(x, y, z, w))
        }
        Literal::RotationTrack3D(keys) => Value::RotationTrack3D(runtime::RotationTrack3D::new(
            keys.into_iter()
                .map(|[time, x, y, z, w]| (time, runtime::Quaternion3D::new(x, y, z, w)))
                .collect(),
        )),
        Literal::TextureData2D(width, height, pixels) => {
            runtime::TextureData2D::from_rgba8(width, height, pixels).into()
        }
        Literal::TextureData3D([w, h, d], voxels) => {
            runtime::TextureData3D::from_rgba8(w, h, d, voxels).into()
        }
        Literal::Vector2D([x, y]) => Value::Vector2D(runtime::Vector2D::new(
            runtime::Length(x),
            runtime::Length(y),
        )),
        Literal::Transform2D(value) => {
            Value::Transform2D(runtime::Transform2D::from_coefficients(value))
        }
        Literal::Transform3D(value) => runtime::Transform3D::from_coefficients(value).into(),
        Literal::Percent(value) => Value::Percent(value),
        Literal::String(value) => Value::String(value),
        Literal::Color(value) => Value::Color(value),
        Literal::Enum(value) => value,
        Literal::Default => runtime_default(&kind(op, ty)?)
            .ok_or_else(|| invalid(op, format!("missing default for {}", ty.name())))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_enum_has_one_name_and_a_typed_interpreter_value() {
        macro_rules! cases {
            ($($kind:ident { $($name:literal => $variant:ident,)* })*) => {
                [$($((Type::$kind, $name, stringify!($variant), Value::$kind(runtime::$kind::$variant)),)*)*]
            }
        }
        for (kind, spelling, expected_name, expected_value) in
            xrack_syntax::builtin_enum_literals!(cases)
        {
            assert_eq!(
                kind.enum_variants()
                    .iter()
                    .filter(|&&s| s == spelling)
                    .count(),
                1
            );
            assert!(matches!(literal::decode(&kind, spelling),
                Ok(Literal::Enum(name)) if name == expected_name));
            assert!(matches!(literal::decode_with(&kind, spelling, enum_value),
                Ok(Literal::Enum(value)) if value == expected_value));
            assert!(literal::decode(&kind, "not-a-variant").is_err());
            assert!(literal::decode_with(&kind, "not-a-variant", enum_value).is_err());
        }
    }
}

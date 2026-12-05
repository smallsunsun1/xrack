//! Uniform packing shared by 2D effects and the scene sky shaders.

use std::{borrow::Cow, collections::BTreeMap, fmt::Write};

use crate::{Color, RecordValue, Value};

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderUniformType {
    Bool,
    Int,
    Uint,
    Float,
    Vec2,
    Vec3,
    Vec4,
    Mat3,
}

impl ShaderUniformType {
    #[doc(hidden)]
    pub const fn slots(self) -> usize {
        match self {
            Self::Mat3 => 3,
            _ => 1,
        }
    }

    pub fn accepts_type(self, ty: &xrack_syntax::ast::Type) -> bool {
        use xrack_syntax::ast::Type;
        match self {
            Self::Bool => ty == &Type::Bool,
            Self::Int | Self::Uint => ty == &Type::Int,
            Self::Float => matches!(ty, Type::Int | Type::Float | Type::Length | Type::Percent),
            Self::Vec2 => matches!(ty, Type::Point2D | Type::Vector2D),
            Self::Vec3 => matches!(ty, Type::Point3D | Type::Vector3D),
            Self::Vec4 => matches!(ty, Type::Color | Type::Quaternion3D),
            Self::Mat3 => ty == &Type::Transform2D,
        }
    }
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderUniformField {
    pub name: String,
    pub kind: ShaderUniformType,
}

const UNIFORM_TYPES: [(&str, ShaderUniformType); 8] = {
    use ShaderUniformType::*;
    [
        ("bool", Bool),
        ("i32", Int),
        ("u32", Uint),
        ("f32", Float),
        ("vec2", Vec2),
        ("vec3", Vec3),
        ("vec4", Vec4),
        ("mat3", Mat3),
    ]
};

pub(crate) fn write_uniform_schema(result: &mut String, fields: &[ShaderUniformField]) {
    for field in fields {
        if let Some((kind, _)) = UNIFORM_TYPES.iter().find(|(_, kind)| *kind == field.kind) {
            let _ = write!(result, "{}:{kind} ", field.name);
        }
    }
    result.push('\n');
}

pub(crate) fn read_uniform_schema(schema: &str, limit: usize) -> Vec<ShaderUniformField> {
    let mut slots = 0;
    schema
        .split_whitespace()
        .map(|field| {
            let (name, kind) = field.split_once(':')?;
            let (_, kind) = UNIFORM_TYPES.iter().find(|(tag, _)| tag == &kind)?;
            slots += kind.slots();
            (slots <= limit).then(|| ShaderUniformField {
                name: name.into(),
                kind: *kind,
            })
        })
        .collect::<Option<_>>()
        .unwrap_or_default()
}

impl ShaderUniformField {
    /// Report incompatible record fields using the same name and type rules as GPU packing.
    pub fn type_mismatch(&self, name: &str, ty: &str) -> Option<String> {
        (name.replace('-', "_") == self.name
            && !xrack_syntax::ast::Type::parse(ty).is_some_and(|ty| self.kind.accepts_type(&ty)))
        .then(|| format!("shader uniform {name:?} expects {:?}, got {ty}", self.kind))
    }
}

pub fn pack_uniforms(
    fields: &[ShaderUniformField],
    values: Option<&RecordValue>,
    color: fn(Color) -> [f32; 4],
    strict_types: bool,
) -> Result<Vec<[u32; 4]>, String> {
    pack_uniforms_over(fields, values, color, strict_types, &[])
}

pub(crate) fn pack_uniforms_over(
    fields: &[ShaderUniformField],
    values: Option<&RecordValue>,
    color: fn(Color) -> [f32; 4],
    strict_types: bool,
    defaults: &[[u32; 4]],
) -> Result<Vec<[u32; 4]>, String> {
    if fields.is_empty() {
        return Ok(Vec::new());
    }
    let values: BTreeMap<_, _> = values
        .into_iter()
        .flat_map(RecordValue::fields)
        .map(|(name, value)| {
            let name = if name.contains('-') {
                Cow::Owned(name.replace('-', "_"))
            } else {
                Cow::Borrowed(name)
            };
            (name, value)
        })
        .collect();
    let mut words = Vec::with_capacity(fields.iter().map(|field| field.kind.slots()).sum());
    for field in fields {
        let value = values.get(field.name.as_str()).copied();
        if value.is_none()
            && let Some(fallback) = defaults.get(words.len()..words.len() + field.kind.slots())
        {
            words.extend_from_slice(fallback);
            continue;
        }
        if strict_types && let Some(value) = value {
            let actual = uniform_value_type(value);
            if !actual
                .as_ref()
                .is_some_and(|ty| field.kind.accepts_type(ty))
            {
                let actual = actual
                    .as_ref()
                    .map_or(Cow::Borrowed("unsupported value"), |ty| ty.name());
                return Err(format!(
                    "shader uniform {:?} expects {:?}, got {actual}",
                    field.name, field.kind,
                ));
            }
        }
        if field.kind == ShaderUniformType::Mat3 {
            if let Some(Value::Transform2D(transform)) = value {
                let [a, b, c, d, x, y] = transform.coefficients();
                words.extend([
                    float_words([a, b, 0.0, 0.0]),
                    float_words([c, d, 0.0, 0.0]),
                    float_words([x, y, 1.0, 0.0]),
                ]);
            } else {
                words.extend([[0; 4]; 3]);
            }
        } else {
            words.push(pack_scalar_or_vector(field.kind, value, color));
        }
    }
    Ok(words)
}

fn uniform_value_type(value: &Value) -> Option<xrack_syntax::ast::Type> {
    use xrack_syntax::ast::Type;
    Some(match value {
        Value::Bool(_) => Type::Bool,
        Value::Int(_) => Type::Int,
        Value::Float(_) => Type::Float,
        Value::Length(_) => Type::Length,
        Value::Percent(_) => Type::Percent,
        Value::Point2D(_) => Type::Point2D,
        Value::Vector2D(_) => Type::Vector2D,
        Value::Point3D(_) => Type::Point3D,
        Value::Vector3D(_) => Type::Vector3D,
        Value::Color(_) => Type::Color,
        Value::Quaternion3D(_) => Type::Quaternion3D,
        Value::Transform2D(_) => Type::Transform2D,
        _ => return None,
    })
}

fn float_words(values: [f64; 4]) -> [u32; 4] {
    values.map(|value| {
        let value = value as f32;
        if value.is_finite() {
            value.to_bits()
        } else {
            0
        }
    })
}

fn pack_scalar_or_vector(
    kind: ShaderUniformType,
    value: Option<&Value>,
    color: fn(Color) -> [f32; 4],
) -> [u32; 4] {
    use ShaderUniformType::*;
    match (kind, value) {
        (Bool, Some(Value::Bool(value))) => [u32::from(*value), 0, 0, 0],
        (Int, Some(Value::Int(value))) => {
            let value = (*value).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            [value as u32, 0, 0, 0]
        }
        (Uint, Some(Value::Int(value))) => [(*value).clamp(0, i64::from(u32::MAX)) as u32, 0, 0, 0],
        (Float, Some(Value::Float(value))) => float_words([*value, 0.0, 0.0, 0.0]),
        (Float, Some(Value::Int(value))) => float_words([*value as f64, 0.0, 0.0, 0.0]),
        (Float, Some(Value::Length(value))) => float_words([value.0, 0.0, 0.0, 0.0]),
        (Float, Some(Value::Percent(value))) => float_words([value.0, 0.0, 0.0, 0.0]),
        (Vec2, Some(Value::Point2D(value))) => float_words([value.x.0, value.y.0, 0.0, 0.0]),
        (Vec2, Some(Value::Vector2D(value))) => float_words([value.x.0, value.y.0, 0.0, 0.0]),
        (Vec3, Some(Value::Point3D(value))) => float_words([value.x, value.y, value.z, 0.0]),
        (Vec3, Some(Value::Vector3D(value))) => float_words([value.x, value.y, value.z, 0.0]),
        (Vec4, Some(Value::Color(value))) => color(*value).map(f32::to_bits),
        (Vec4, Some(Value::Quaternion3D(value))) => float_words(value.components()),
        _ => [0; 4],
    }
}

pub fn uniform_interface(
    fields: &[ShaderUniformField],
    binding: u32,
    buffer: &str,
    accessor: &str,
    uniform_type: &str,
) -> String {
    if fields.is_empty() {
        return String::new();
    }
    let size: usize = fields.iter().map(|field| field.kind.slots()).sum();
    let mut source =
        format!("@group(0) @binding({binding}) var<uniform> {buffer}: array<vec4<u32>, {size}>;\n");
    source.push_str(&uniform_accessor(fields, buffer, accessor, uniform_type));
    source
}

pub fn uniform_accessor(
    fields: &[ShaderUniformField],
    buffer: &str,
    accessor: &str,
    uniform_type: &str,
) -> String {
    if fields.is_empty() {
        return String::new();
    }
    let mut source = format!("fn {accessor}() -> {uniform_type} {{ return {uniform_type}(\n");
    let mut slot = 0;
    for field in fields {
        use ShaderUniformType::*;
        let field_source = match field.kind {
            Bool => format!("{buffer}[{slot}].x != 0u"),
            Int => format!("bitcast<i32>({buffer}[{slot}].x)"),
            Uint => format!("{buffer}[{slot}].x"),
            Float => format!("bitcast<f32>({buffer}[{slot}].x)"),
            Vec2 => format!("bitcast<vec2<f32>>({buffer}[{slot}].xy)"),
            Vec3 => format!("bitcast<vec3<f32>>({buffer}[{slot}].xyz)"),
            Vec4 => format!("bitcast<vec4<f32>>({buffer}[{slot}])"),
            Mat3 => {
                let columns = (slot..slot + 3)
                    .map(|index| format!("bitcast<vec3<f32>>({buffer}[{index}].xyz)"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("mat3x3<f32>({columns})")
            }
        };
        let _ = writeln!(source, "    {field_source},");
        slot += field.kind.slots();
    }
    source.push_str("); }\n");
    source
}

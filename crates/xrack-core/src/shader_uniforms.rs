//! Shader data layout shared by the editor and runtime.
use std::fmt::Write;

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

pub fn write_uniform_schema(result: &mut String, fields: &[ShaderUniformField]) {
    for field in fields {
        if let Some((kind, _)) = UNIFORM_TYPES.iter().find(|(_, kind)| *kind == field.kind) {
            let _ = write!(result, "{}:{kind} ", field.name);
        }
    }
    result.push('\n');
}

pub fn read_uniform_schema(schema: &str, limit: usize) -> Vec<ShaderUniformField> {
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

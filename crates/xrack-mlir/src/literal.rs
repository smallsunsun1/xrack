//! Decode the literal values consumed by both XR backends.
use xrack_core::{Color, Length, Percent, texture_limits};
use xrack_syntax::ast::Type;

pub enum Literal<E = &'static str> {
    Int(i64),
    Bool(bool),
    Float(f64),
    Length(Length),
    Point2D([f64; 2]),
    Point3D([f64; 3]),
    Vector3D([f64; 3]),
    Quaternion3D([f64; 4]),
    RotationTrack3D(Vec<[f64; 5]>),
    TextureData2D(i64, i64, Vec<u8>),
    TextureData3D([i64; 3], Vec<u8>),
    Vector2D([f64; 2]),
    Transform2D([f64; 6]),
    Transform3D([f64; 12]),
    Percent(Percent),
    String(String),
    Color(Color),
    Enum(E),
    /// Materialize a default of the operation's verified result type in
    /// the selected backend. Decoding never creates a live object.
    Default,
}

fn numbers(spelling: &str, invalid: impl Fn() -> String) -> Result<Vec<f64>, String> {
    spelling
        .split(' ')
        .filter(|part| !part.is_empty())
        .map(|part| crate::parse_float_literal(part).ok_or_else(&invalid))
        .collect()
}

fn coordinates<const N: usize>(spelling: &str) -> Result<[f64; N], String> {
    let invalid = || format!("invalid geometry literal `{spelling}`");
    numbers(spelling, invalid)?
        .try_into()
        .map_err(|_| invalid())
}

fn rotation_track<E>(spelling: &str) -> Result<Literal<E>, String> {
    let invalid = || String::from("invalid rotation track literal");
    let components = numbers(spelling, invalid)?;
    let (keys, remainder) = components.as_chunks::<5>();
    if !remainder.is_empty()
        || keys.first().is_some_and(|first| first[0] < 0.0)
        || keys.windows(2).any(|pair| pair[0][0] >= pair[1][0])
    {
        return Err(invalid());
    }
    if keys.is_empty() {
        Ok(Literal::Default)
    } else {
        Ok(Literal::RotationTrack3D(keys.to_vec()))
    }
}

fn texture_bytes<const D: usize>(
    spelling: &str,
    limit: u32,
) -> Result<([i64; D], Vec<u8>), String> {
    let invalid = || "invalid RGBA8 texture data literal".to_owned();
    let (dimensions, hex) = spelling.split_once(':').ok_or_else(invalid)?;
    let fields = dimensions
        .split('x')
        .take(D + 1)
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid())?;
    let size: [u32; D] = fields.try_into().map_err(|_| invalid())?;
    if size.iter().any(|side| !(1..=limit).contains(side)) {
        return Err(invalid());
    }
    let count = size
        .iter()
        .try_fold(4usize, |bytes, &side| bytes.checked_mul(side as usize))
        .ok_or_else(invalid)?;
    if count > texture_limits::VOLUME_BYTES || hex.len() != count * 2 {
        return Err(invalid());
    }
    let pixels = hex
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let nibble = |byte| char::from(byte).to_digit(16).map(|digit| digit as u8);
            Ok(nibble(pair[0]).ok_or_else(invalid)? << 4 | nibble(pair[1]).ok_or_else(invalid)?)
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((size.map(i64::from), pixels))
}

pub fn decode(ty: &Type, spelling: &str) -> Result<Literal, String> {
    decode_with(ty, spelling, Type::enum_rust_variant)
}

/// Scalar parsing, validation and diagnostics are the same in both backends.
/// Only enum construction depends on the consumer's representation.
pub fn decode_with<E>(
    ty: &Type,
    spelling: &str,
    enumeration: impl FnOnce(&Type, &str) -> Option<E>,
) -> Result<Literal<E>, String> {
    use Literal::Default;
    let number = || {
        crate::parse_float_literal(spelling)
            .ok_or_else(|| format!("invalid {} literal `{spelling}`", ty.name()))
    };
    Ok(match ty {
        Type::Int => Literal::Int(spelling.parse::<i64>().map_err(|error| error.to_string())?),
        Type::Bool => Literal::Bool(
            spelling
                .parse::<bool>()
                .map_err(|error| error.to_string())?,
        ),
        Type::Float => Literal::Float(number()?),
        Type::Length => Literal::Length(Length(number()?)),
        Type::Point2D => Literal::Point2D(coordinates(spelling)?),
        Type::Point3D => Literal::Point3D(coordinates(spelling)?),
        Type::Vector3D => Literal::Vector3D(coordinates(spelling)?),
        Type::Quaternion3D => {
            let [x, y, z, w] = coordinates(spelling)?;
            Literal::Quaternion3D([x, y, z, w])
        }
        Type::PhysicsContact3D => {
            if !spelling.is_empty() {
                return Err("physics contact literals only support the default value".into());
            }
            Default
        }
        Type::PhysicsHit3D => {
            if !spelling.is_empty() {
                return Err("physics hit literals only support the default value".into());
            }
            Default
        }
        Type::Hit3D => {
            if !spelling.is_empty() {
                return Err("invalid scene hit literal".into());
            }
            Default
        }
        Type::SceneModel3D => {
            if !spelling.is_empty() {
                return Err("invalid scene model literal".into());
            }
            Default
        }
        Type::PhysicsWorld3D => {
            if !spelling.is_empty() {
                return Err("invalid physics world literal".into());
            }
            Default
        }
        Type::WalkResult3D => {
            if !spelling.is_empty() {
                return Err("invalid walk result literal".into());
            }
            Default
        }
        Type::RotationTrack3D => rotation_track(spelling)?,
        Type::TextureData2D if spelling.is_empty() => Default,
        Type::TextureData3D if spelling.is_empty() => Default,
        Type::TextureData2D => {
            let ([w, h], pixels) = texture_bytes(spelling, texture_limits::IMAGE_PIXELS)?;
            Literal::TextureData2D(w, h, pixels)
        }
        Type::TextureData3D => {
            let (size, voxels) = texture_bytes(spelling, texture_limits::VOLUME_SIDE)?;
            Literal::TextureData3D(size, voxels)
        }
        Type::Bounds3D => {
            if !spelling.is_empty() {
                return Err("invalid 3D bounds literal".into());
            }
            Default
        }
        Type::MeshNode3D => {
            if !spelling.is_empty() {
                return Err("invalid mesh node literal".into());
            }
            Default
        }
        Type::MeshMaterial3D => {
            if !spelling.is_empty() {
                return Err("invalid mesh material literal".into());
            }
            Default
        }
        Type::MeshAsset3D => {
            if !spelling.is_empty() {
                return Err("invalid mesh asset literal".into());
            }
            Default
        }
        Type::InstanceTable3D => {
            if !spelling.is_empty() {
                return Err("invalid instance table literal".into());
            }
            Default
        }
        Type::Instance3D => {
            if !spelling.is_empty() {
                return Err("invalid 3D instance literal".into());
            }
            Default
        }
        Type::Bounds2D => {
            if !spelling.is_empty() {
                return Err("invalid bounds2d literal".into());
            }
            Default
        }
        Type::ViewRay3D => {
            if !spelling.is_empty() {
                return Err("invalid viewray3d literal".into());
            }
            Default
        }
        Type::ProjectedPoint3D => {
            if !spelling.is_empty() {
                return Err("invalid projected point literal".into());
            }
            Default
        }
        Type::SurfaceAnchor3D => {
            if !spelling.is_empty() {
                return Err("invalid surface anchor literal".into());
            }
            Default
        }
        Type::RenderStats3D => {
            if !spelling.is_empty() {
                return Err("invalid render statistics literal".into());
            }
            Default
        }
        Type::Vector2D => Literal::Vector2D(coordinates(spelling)?),
        Type::Transform2D => Literal::Transform2D(coordinates(spelling)?),
        Type::Transform3D => Literal::Transform3D(coordinates(spelling)?),
        Type::Percent => Literal::Percent(Percent(number()? / 100.0)),
        Type::String => {
            Literal::String(serde_json::from_str(spelling).map_err(|error| error.to_string())?)
        }
        Type::Color => Literal::Color(
            Color::parse_hex_literal(spelling)
                .ok_or_else(|| format!("invalid color literal `{spelling}`"))?,
        ),
        Type::KeyEvent if spelling.is_empty() => Default,
        Type::KeyModifiers if spelling.is_empty() => Default,
        Type::WheelEvent if spelling.is_empty() => Default,
        Type::PointerEvent if spelling.is_empty() => Default,
        Type::TouchPoint if spelling.is_empty() => Default,
        Type::TouchPoints if spelling.is_empty() => Default,
        Type::KeyEvent
        | Type::KeyModifiers
        | Type::WheelEvent
        | Type::PointerEvent
        | Type::TouchPoint
        | Type::TouchPoints => {
            return Err(format!("{} requires an empty literal spelling", ty.name()));
        }
        Type::Brush
        | Type::GradientStop
        | Type::Image
        | Type::Date
        | Type::Time
        | Type::Font
        | Type::StringList
        | Type::IntList
        | Type::DateList
        | Type::Hit3DList
        | Type::PhysicsContact3DList
        | Type::PhysicsHit3DList
        | Type::PointerButtons
        | Type::StyledText
        | Type::Record(_)
        | Type::RecordList(_) => return Err(format!("{} does not have literal syntax", ty.name())),
        _ => Literal::Enum(
            enumeration(ty, spelling)
                .ok_or_else(|| format!("unknown {} value {spelling}", ty.name()))?,
        ),
    })
}

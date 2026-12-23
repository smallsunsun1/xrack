use super::*;
use xrack_syntax::builtins::GeometryFunction::*;

pub(super) fn image(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (TextureTransparent, [Value::Int(width), Value::Int(height)]) => {
            xrack_runtime::TextureData2D::transparent(*width, *height).into()
        }
        (TextureRgbaBytes, [Value::TextureData2D(data)]) => Value::IntModel(data.rgba_bytes()),
        (TexturePixel, [Value::TextureData2D(data), Value::Int(x), Value::Int(y)]) => {
            data.pixel(*x, *y).into()
        }
        (
            TextureRgba8,
            [
                Value::Int(width),
                Value::Int(height),
                Value::IntModel(pixels),
            ],
        ) => xrack_runtime::TextureData2D::from_model(*width, *height, pixels).into(),
        (
            TextureRgba8,
            [
                Value::Int(width),
                Value::Int(height),
                Value::IntList(pixels),
            ],
        ) => xrack_runtime::TextureData2D::from_ints(*width, *height, pixels).into(),
        (
            VolumeRgba8,
            [
                Value::Int(w),
                Value::Int(h),
                Value::Int(d),
                Value::IntModel(voxels),
            ],
        ) => xrack_runtime::TextureData3D::from_model(*w, *h, *d, voxels).into(),
        (
            VolumeRgba8,
            [
                Value::Int(w),
                Value::Int(h),
                Value::Int(d),
                Value::IntList(voxels),
            ],
        ) => xrack_runtime::TextureData3D::from_ints(*w, *h, *d, voxels).into(),
        _ => return Err(invalid_operands()),
    })
}

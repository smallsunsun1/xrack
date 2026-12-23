use super::*;
use xrack_syntax::builtins::GeometryFunction::*;

pub(super) fn path(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            PathContains,
            [
                Value::String(path),
                Value::Point2D(point),
                Value::Bool(rule),
            ],
        ) => xrack_runtime::canvas_path_contains(path, *point, *rule).into(),
        (PathTransform, [Value::String(path), Value::Transform2D(transform)])
        | (
            PathTransform,
            [
                Value::String(path),
                Value::Transform2D(transform),
                Value::Bool(false),
            ],
        ) => xrack_runtime::canvas_transform_path(path, *transform).into(),
        (
            PathTransform,
            [
                Value::String(path),
                Value::Transform2D(transform),
                Value::Bool(true),
            ],
        ) => xrack_runtime::canvas_transform_path_continuation(path, *transform).into(),
        (
            PathArc,
            [
                Value::Point2D(center),
                Value::Length(radius),
                Value::Float(start),
                Value::Float(end),
                Value::Bool(clockwise),
                Value::Bool(join),
            ],
        ) => xrack_runtime::canvas_arc(*center, *radius, *start, *end, *clockwise, *join).into(),
        (
            PathTangentArc,
            [
                Value::Point2D(current),
                Value::Point2D(corner),
                Value::Point2D(next),
                Value::Length(radius),
            ],
        ) => xrack_runtime::canvas_tangent_arc(*current, *corner, *next, *radius).into(),
        (PathLastPoint, [Value::String(path)]) => {
            xrack_runtime::canvas_path_last_point(path).into()
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn readback(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (
            kind @ (CanvasReadPixels | CanvasReadViewportPixels),
            [
                Value::Record(drawing),
                Value::RecordList(sources),
                Value::Int(x),
                Value::Int(y),
                Value::Int(width),
                Value::Int(height),
                extra @ ..,
            ],
        ) => {
            let drawing = read_canvas_source(drawing)
                .ok_or_else(|| evaluation("invalid Canvas pixel source"))?;
            let sources = sources
                .model()
                .snapshot()
                .iter()
                .map(read_canvas_source)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid Canvas pixel source model"))?;
            let region = [*x, *y, *width, *height];
            match (kind, extra) {
                (CanvasReadPixels, [Value::Bool(content)]) => xrack_runtime::canvas_read_pixels(
                    drawing,
                    sources,
                    region,
                    *content,
                    read_canvas_command,
                ),
                (CanvasReadViewportPixels, []) => xrack_runtime::canvas_read_viewport_pixels(
                    drawing,
                    sources,
                    region,
                    read_canvas_command,
                ),
                _ => return Err(evaluation("invalid Canvas pixel coordinates")),
            }
            .into()
        }
        (
            kind @ (CanvasDataUrl | CanvasSave),
            [
                Value::Record(drawing),
                Value::RecordList(sources),
                Value::String(destination),
                extra @ ..,
            ],
        ) => {
            let drawing = read_canvas_source(drawing)
                .ok_or_else(|| evaluation("invalid Canvas export source"))?;
            let sources = sources
                .model()
                .snapshot()
                .iter()
                .map(read_canvas_source)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| evaluation("invalid Canvas export source model"))?;
            let target = match (kind, extra) {
                (CanvasDataUrl, []) => xrack_runtime::CanvasExportTarget::DataUrl(destination),
                (CanvasSave, [Value::Int(width), Value::Int(height)]) => {
                    xrack_runtime::CanvasExportTarget::File {
                        path: destination,
                        size: [*width, *height],
                    }
                }
                _ => return Err(evaluation("invalid Canvas export arguments")),
            };
            let result =
                xrack_runtime::canvas_export(drawing, sources, target, read_canvas_command);
            if kind == CanvasSave {
                result.is_some().into()
            } else {
                result.unwrap_or_else(|| "data:,".into()).into()
            }
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn drawing(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (CanvasGradientEmpty, []) => Brush::canvas_gradient().into(),
        (
            CanvasGradientStop,
            [
                Value::Brush(gradient),
                Value::Float(offset),
                Value::Color(color),
            ],
        ) => gradient.clone().with_canvas_stop(*offset, *color).into(),
        (
            Matrix2D,
            [
                Value::Float(a),
                Value::Float(b),
                Value::Float(c),
                Value::Float(d),
                Value::Length(x),
                Value::Length(y),
            ],
        ) => xrack_runtime::Transform2D::from_coefficients([*a, *b, *c, *d, x.0, y.0]).into(),
        (
            CanvasPutImageRegion,
            [
                Value::TextureData2D(pixels),
                Value::Float(x),
                Value::Float(y),
                Value::Float(width),
                Value::Float(height),
            ],
        ) => xrack_runtime::canvas_put_image_region(pixels, [*x, *y, *width, *height]).into(),
        (CanvasImageUrl, [Value::String(directory), Value::String(source)]) => {
            xrack_runtime::canvas_image_url(directory, source).into()
        }
        (CanvasFrameHandle, []) => xrack_runtime::canvas_next_frame_handle().into(),
        (CanvasFrameTimestamp, []) => xrack_runtime::canvas_frame_timestamp_millis().into(),
        (CanvasFrameCutoff, []) => xrack_runtime::canvas_frame_delivery_cutoff().into(),
        (CanvasSourceItemSize, [Value::Record(source)]) => read_canvas_source(source)
            .map(xrack_runtime::canvas_snapshot_source_item_size)
            .unwrap_or_default()
            .into(),
        (CanvasPinSource, [Value::Record(source)]) => read_canvas_source(source)
            .is_some_and(xrack_runtime::canvas_pin_source_viewport)
            .into(),
        (CanvasImageData, [Value::Image(image)]) => {
            xrack_runtime::canvas_image_data(image.clone().into()).into()
        }
        (CanvasImageData, [Value::ImageAsset(image)]) => {
            xrack_runtime::canvas_image_data(image.clone()).into()
        }
        _ => return Err(invalid_operands()),
    })
}

pub(super) fn text(kind: GeometryFunction, inputs: &[Value]) -> Result<Value> {
    Ok(match (kind, inputs) {
        (CanvasTextWidth, [Value::String(text), Value::Font(font)]) => {
            xrack_runtime::canvas_text_width(text, font).into()
        }
        (
            CanvasTextWidth,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
            ],
        ) => xrack_runtime::canvas_text_width_with_small_caps(text, font, *small_caps).into(),
        (
            CanvasTextWidth,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
                Value::Bool(oblique),
            ],
        ) => xrack_runtime::canvas_text_width_styled(text, font, *small_caps, *oblique).into(),
        (CanvasTextOutline, [Value::String(text), Value::Font(font)]) => {
            xrack_runtime::canvas_text_outline(text, font).into()
        }
        (
            CanvasTextOutline,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
            ],
        ) => xrack_runtime::canvas_text_outline_with_small_caps(text, font, *small_caps).into(),
        (
            CanvasTextOutline,
            [
                Value::String(text),
                Value::Font(font),
                Value::Bool(small_caps),
                Value::Bool(oblique),
            ],
        ) => xrack_runtime::canvas_text_outline_styled(text, font, *small_caps, *oblique).into(),
        _ => return Err(invalid_operands()),
    })
}

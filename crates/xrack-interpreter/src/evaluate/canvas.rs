use super::*;

pub(super) fn read_canvas_source(
    row: &RecordValue,
) -> Option<xrack_runtime::CanvasSnapshotSource<RecordValue>> {
    let length = |name| match row.field(name)? {
        Value::Length(value) => Some(*value),
        _ => None,
    };
    let (Value::String(name), Value::Brush(background), Value::RecordList(commands)) = (
        row.field("name")?,
        row.field("background")?,
        row.field("commands")?,
    ) else {
        return None;
    };
    let item_bounds = match row.field("item-bounds") {
        Some(Value::Record(bounds)) => match (
            bounds.field("valid"),
            bounds.field("width"),
            bounds.field("height"),
            bounds.field("clip"),
        ) {
            (
                Some(Value::Bool(true)),
                Some(Value::Length(width)),
                Some(Value::Length(height)),
                Some(Value::Bool(clip)),
            ) => Some(([*width, *height], *clip)),
            _ => None,
        },
        _ => None,
    };
    let follows_layout = |name| {
        matches!(row.field("layout-axes"), Some(Value::Record(axes))
            if matches!(axes.field(name), Some(Value::Bool(true))))
    };
    Some(xrack_runtime::CanvasSnapshotSource {
        name: name.clone(),
        width: length("width")?,
        height: length("height")?,
        item_bounds,
        viewport_follows_layout: ["viewport-width", "viewport-height"].map(follows_layout),
        content_follows_layout: ["content-width", "content-height"].map(follows_layout),
        resource_directory: match row.field("resource-directory") {
            Some(Value::String(value)) => value.clone(),
            _ => String::new(),
        },
        viewport_id: match row.field("viewport-id") {
            Some(Value::String(value)) => value.clone(),
            _ => String::new(),
        },
        content_width: length("content-width")?,
        content_height: length("content-height")?,
        view_x: length("view-x")?,
        view_y: length("view-y")?,
        background: background.clone(),
        border_radius: length("border-radius")?,
        no_antialias: matches!(row.field("no-antialias"), Some(Value::Bool(true))),
        commands: commands.model().clone(),
    })
}

pub(super) fn read_canvas_command(row: &RecordValue) -> Option<xrack_runtime::CanvasCommandData> {
    macro_rules! field {
        ($row:expr, $name:literal, $variant:ident) => {
            match $row.field($name)? {
                Value::$variant(value) => value.clone(),
                _ => return None,
            }
        };
    }
    let tag = |name| {
        let Value::Record(value) = row.field(name)? else {
            return None;
        };
        usize::try_from(crate::host::enum_index(value)?).ok()
    };
    let paint = |name| {
        let Value::Record(paint) = row.field(name)? else {
            return None;
        };
        let tag = field!(paint, "mode", Record);
        let mode = usize::try_from(crate::host::enum_index(&tag)?).ok()?;
        if mode == 0 {
            return Some(None);
        }
        let source = match paint.field("source")? {
            Value::Image(source) => source.clone(),
            Value::ImageAsset(source) => match source.frame(0) {
                xrack_runtime::ImageAsset::Embedded(image) => image,
                xrack_runtime::ImageAsset::Loaded(image) => xrack_runtime::Image::Loaded(image),
                xrack_runtime::ImageAsset::Animated(_) => return None,
            },
            _ => return None,
        };
        Some(Some(Box::new(xrack_runtime::CanvasPaintData {
            mode,
            brush: field!(paint, "brush", Brush),
            source,
            pixels: field!(paint, "pixels", TextureData2D),
            hatch: usize::try_from(crate::host::enum_index(&field!(paint, "hatch", Record))?)
                .ok()?,
            x: field!(paint, "x", Length),
            y: field!(paint, "y", Length),
            end_x: field!(paint, "end-x", Length),
            end_y: field!(paint, "end-y", Length),
            inner_radius: field!(paint, "inner-radius", Length),
            outer_radius: field!(paint, "outer-radius", Length),
            angle: field!(paint, "angle", Float),
        })))
    };
    let clip = field!(row, "clip", Record);
    let source = field!(row, "source-region", Record);
    let sample = field!(row, "source-sample", Record);
    let source_sample = if field!(sample, "enabled", Bool) {
        Some([
            field!(sample, "x", Float),
            field!(sample, "y", Float),
            field!(sample, "width", Float),
            field!(sample, "height", Float),
        ])
    } else {
        None
    };
    let mut inputs = xrack_runtime::CanvasCommandInputs::default();
    let dashes = match row.field("dashes")? {
        Value::IntList(values) => xrack_runtime::VecModel::from(values.clone()),
        Value::IntModel(model) => {
            inputs.track(model);
            model.clone()
        }
        _ => return None,
    };
    let clip_paths = match row.field("clip-paths")? {
        Value::StringList(values) => values.clone().into(),
        Value::StringModel(model) => {
            inputs.track(model);
            model.clone()
        }
        _ => return None,
    };
    let Value::RecordList(dash_lengths) = row.field("dash-lengths")? else {
        return None;
    };
    inputs.track(dash_lengths.model());
    let dash_lengths = dash_lengths
        .model()
        .snapshot()
        .iter()
        .map(|dash| match dash.field("length")? {
            Value::Length(length) => Some(length.0),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(xrack_runtime::CanvasCommandData {
        inputs,
        shape: tag("shape")?,
        source_sample,
        x: field!(row, "x", Length),
        y: field!(row, "y", Length),
        width: field!(row, "width", Length),
        height: field!(row, "height", Length),
        end_x: field!(row, "end-x", Length),
        end_y: field!(row, "end-y", Length),
        radius: field!(row, "radius", Length),
        fill: field!(row, "fill", Brush),
        fill_paint: paint("fill-paint")?,
        stroke_paint: paint("stroke-paint")?,
        stroke: field!(row, "stroke", Brush),
        stroke_width: field!(row, "stroke-width", Length),
        line_cap: tag("line-cap")?,
        line_join: tag("line-join")?,
        blend: tag("blend")?,
        miter_limit: field!(row, "miter-limit", Float),
        dashes,
        dash_lengths,
        dash_offset: field!(row, "dash-offset", Length),
        even_odd: field!(row, "even-odd", Bool),
        path: field!(row, "path", String),
        path_in_canvas_space: matches!(row.field("path-in-canvas-space"), Some(Value::Bool(true))),
        text: field!(row, "text", String),
        text_color: field!(row, "text-color", Color),
        font_size: field!(row, "font-size", Length),
        font_family: field!(row, "font-family", String),
        font_weight: field!(row, "font-weight", Int),
        font_italic: field!(row, "font-italic", Bool),
        font_small_caps: matches!(row.field("font-small-caps"), Some(Value::Bool(true))),
        font_oblique: matches!(row.field("font-oblique"), Some(Value::Bool(true))),
        text_outline_color: field!(row, "text-outline-color", Color),
        text_align: tag("text-align")?,
        text_baseline: tag("text-baseline")?,
        source: match row.field("source")? {
            Value::Image(image) => image.clone().into(),
            Value::ImageAsset(asset) => asset.clone(),
            _ => return None,
        },
        natural_image_size: field!(row, "natural-image-size", Bool),
        pixel_data: field!(row, "pixel-data", TextureData2D),
        pixel_region: field!(row, "pixel-region", Bool),
        texture_input: field!(row, "texture-input", String),
        source_region: [
            field!(source, "x", Int),
            field!(source, "y", Int),
            field!(source, "width", Int),
            field!(source, "height", Int),
        ],
        sampling: field!(row, "sampling", ImageRendering),
        transform: field!(row, "transform", Transform2D),
        opacity: field!(row, "opacity", Float),
        clip_paths,
        shadow_color: field!(row, "shadow-color", Color),
        shadow_blur: field!(row, "shadow-blur", Length),
        shadow_x: field!(row, "shadow-x", Length),
        shadow_y: field!(row, "shadow-y", Length),
        clip: field!(clip, "enabled", Bool).then_some([
            field!(clip, "x", Length),
            field!(clip, "y", Length),
            field!(clip, "width", Length),
            field!(clip, "height", Length),
        ]),
    })
}

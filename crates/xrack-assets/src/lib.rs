//! Image decoding and SVG path parsing shared by the compiler and renderer.
mod canvas_stroke;
#[doc(hidden)]
pub use canvas_stroke::{CanvasStrokeRun, clip_canvas_stroke};
#[doc(hidden)]
pub mod files;
#[doc(hidden)]
pub mod shader2d;
#[doc(hidden)]
pub mod shader_uniforms;

use resvg::{tiny_skia, usvg};
use std::io::{Cursor, Write};
use svgtypes::SimplePathSegment;
pub use tiny_skia::{Path as VectorPath, PathSegment};
pub use xrack_runtime::ImageFormat;
use xrack_runtime::{Image, ImageAsset, Length, Point2D, Transform2D, VectorSegment};

pub const MAX_IMAGE_DIMENSION: u32 = 4096;
pub const MAX_ASSET_BYTES: u64 = 16 * 1024 * 1024;

// File decoding has its own allocation budget, independent of Canvas snapshots.
const MAX_CANVAS_DECODED_PIXELS: u64 = 256 * 1024 * 1024 / 4;

/// Validate a horizontal PNG LUT strip, with red along each tile's width,
/// green along its height, and blue selecting a tile.
pub fn color_lut_size([width, height]: [u32; 2], requested: i64) -> Option<u32> {
    ((2..=64).contains(&height)
        && width == height * height
        && (requested == 0 || requested == i64::from(height)))
    .then_some(height)
}

pub fn vector_bounds(path: &VectorPath) -> [f32; 4] {
    let bounds = path.compute_tight_bounds().unwrap_or_else(|| path.bounds());
    [bounds.x(), bounds.y(), bounds.width(), bounds.height()]
}

pub fn vector_segments(path: &VectorPath) -> impl Iterator<Item = VectorSegment> + '_ {
    let point = |p: tiny_skia::Point| [p.x, p.y];
    path.segments().map(move |segment| match segment {
        PathSegment::MoveTo(p) => VectorSegment::MoveTo(point(p)),
        PathSegment::LineTo(p) => VectorSegment::LineTo(point(p)),
        PathSegment::QuadTo(c, p) => VectorSegment::QuadTo(point(c), point(p)),
        PathSegment::CubicTo(c1, c2, p) => VectorSegment::CubicTo(point(c1), point(c2), point(p)),
        PathSegment::Close => VectorSegment::Close,
    })
}

pub struct Raster {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

/// Convert premultiplied RGBA8 pixels to straight alpha in place.
pub fn unpremultiply_rgba(rgba: &mut [u8]) {
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        match alpha {
            0 => pixel[..3].fill(0),
            255 => {}
            _ => {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
    }
}

pub fn validate_image_size(size: [u32; 2]) -> Result<[u32; 2], String> {
    if size
        .into_iter()
        .all(|n| (1..=MAX_IMAGE_DIMENSION).contains(&n))
    {
        Ok(size)
    } else {
        Err(format!(
            "image dimensions must be between 1 and {MAX_IMAGE_DIMENSION} pixels"
        ))
    }
}

pub fn image_size(format: ImageFormat, bytes: &[u8]) -> Result<[u32; 2], String> {
    match format {
        ImageFormat::Png => Ok(decode_png(bytes)?.size),
        ImageFormat::Svg => validate_image_size(svg_intrinsic_size(bytes)?),
        ImageFormat::Rgba8 => Err("raw RGBA8 images require explicit dimensions".into()),
    }
}

/// Validate and borrow straight-alpha RGBA8 pixels with explicit dimensions.
pub fn rgba8_pixels(bytes: &[u8], size: [u32; 2]) -> Result<&[u8], String> {
    let [width, height] = size;
    if !xrack_runtime::TextureData2D::accepts_size(size)
        || bytes.len() as u64 != u64::from(width) * u64::from(height) * 4
    {
        return Err("invalid RGBA8 image stride or dimensions".into());
    }
    Ok(bytes)
}

/// Decode a bitmap asset to straight-alpha RGBA8.
pub fn decode_bitmap(format: ImageFormat, bytes: &[u8], size: [u32; 2]) -> Result<Raster, String> {
    match format {
        ImageFormat::Png => decode_png(bytes),
        ImageFormat::Rgba8 => Ok(Raster {
            size,
            rgba: rgba8_pixels(bytes, size)?.to_vec(),
        }),
        ImageFormat::Svg => Err("SVG requires vector rasterization".into()),
    }
}

/// Read an SVG's intrinsic dimensions before choosing a raster output size.
pub fn svg_intrinsic_size(bytes: &[u8]) -> Result<[u32; 2], String> {
    let size = parse_svg(bytes)?.size().to_int_size();
    Ok([size.width(), size.height()])
}

/// Write straight-alpha RGBA8 pixels as PNG.
pub fn write_rgba_png(
    writer: impl Write,
    [width, height]: [u32; 2],
    rgba: &[u8],
) -> Result<(), String> {
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .map_err(|error| error.to_string())?
        .write_image_data(rgba)
        .map_err(|error| error.to_string())
}

pub fn decode_png(bytes: &[u8]) -> Result<Raster, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    validate_image_size([reader.info().width, reader.info().height])?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("invalid PNG size")?];
    let frame = reader
        .next_frame(&mut data)
        .map_err(|error| error.to_string())?;
    data.truncate(frame.buffer_size());

    let expand = |channels: usize, rgba: fn(&[u8]) -> [u8; 4]| {
        data.chunks_exact(channels).flat_map(rgba).collect()
    };
    let rgba = match frame.color_type {
        png::ColorType::Rgba => data,
        png::ColorType::Rgb => expand(3, |p| [p[0], p[1], p[2], 255]),
        png::ColorType::Grayscale => expand(1, |p| [p[0], p[0], p[0], 255]),
        png::ColorType::GrayscaleAlpha => expand(2, |p| [p[0], p[0], p[0], p[1]]),
        png::ColorType::Indexed => return Err("PNG palette expansion failed".into()),
    };
    Ok(Raster {
        size: [frame.width, frame.height],
        rgba,
    })
}

fn parse_svg(bytes: &[u8]) -> Result<usvg::Tree, String> {
    let options = usvg::Options {
        // Embedded resources are reproducible; external URLs and files are not.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    usvg::Tree::from_data(bytes, &options).map_err(|error| error.to_string())
}

/// Rasterize at the requested device pixel size. The result has premultiplied alpha.
pub fn rasterize_svg(bytes: &[u8], size: [u32; 2]) -> Result<Raster, String> {
    rasterize_svg_region(bytes, size, None)
}

/// Fit an embedded image into an icon canvas with transparent padding and premultiplied RGBA.
pub fn rasterize_icon(image: Image, size: [u32; 2]) -> Result<Option<Raster>, String> {
    rasterize_icon_asset(&image.into(), size)
}

pub fn rasterize_icon_asset(image: &ImageAsset, size: [u32; 2]) -> Result<Option<Raster>, String> {
    let frame = image.frame(0);
    let Some(pixels) = frame.pixels() else {
        return Ok(None);
    };
    let (format, bytes, intrinsic) = (pixels.format, pixels.bytes, pixels.size);
    let [width, height] = validate_image_size(size)?;
    let fit = |[source_width, source_height]: [u32; 2]| {
        let scale = (f64::from(width) / f64::from(source_width))
            .min(f64::from(height) / f64::from(source_height));
        [
            (f64::from(source_width) * scale)
                .round()
                .clamp(1.0, f64::from(width)) as u32,
            (f64::from(source_height) * scale)
                .round()
                .clamp(1.0, f64::from(height)) as u32,
        ]
    };
    let (source, fitted) = match format {
        ImageFormat::Svg => {
            let fitted = fit(validate_image_size(intrinsic)?);
            (rasterize_svg(bytes, fitted)?, fitted)
        }
        ImageFormat::Png | ImageFormat::Rgba8 => {
            let mut source = decode_bitmap(format, bytes, intrinsic)?;
            for pixel in source.rgba.chunks_exact_mut(4) {
                let alpha = u16::from(pixel[3]);
                for channel in &mut pixel[..3] {
                    *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
            let fitted = fit(source.size);
            (source, fitted)
        }
    };
    let [source_width, source_height] = source.size;
    let source_size = tiny_skia::IntSize::from_wh(source_width, source_height)
        .ok_or("invalid icon source size")?;
    let source =
        tiny_skia::Pixmap::from_vec(source.rgba, source_size).ok_or("invalid icon pixel buffer")?;
    let mut canvas = tiny_skia::Pixmap::new(width, height).ok_or("invalid icon canvas size")?;
    let transform = tiny_skia::Transform::from_row(
        fitted[0] as f32 / source_width as f32,
        0.0,
        0.0,
        fitted[1] as f32 / source_height as f32,
        ((width - fitted[0]) / 2) as f32,
        ((height - fitted[1]) / 2) as f32,
    );
    let paint = tiny_skia::PixmapPaint {
        quality: tiny_skia::FilterQuality::Bicubic,
        ..Default::default()
    };
    canvas.draw_pixmap(0, 0, source.as_ref(), &paint, transform, None);
    Ok(Some(Raster {
        size,
        rgba: canvas.take(),
    }))
}

/// Encode a fitted icon for native menus that accept PNG data.
pub fn rasterize_icon_png(image: Image, size: [u32; 2]) -> Result<Vec<u8>, String> {
    rasterize_icon_asset_png(&image.into(), size)
}

pub fn rasterize_icon_asset_png(image: &ImageAsset, size: [u32; 2]) -> Result<Vec<u8>, String> {
    let Some(raster) = rasterize_icon_asset(image, size)? else {
        return Ok(Vec::new());
    };
    let size =
        tiny_skia::IntSize::from_wh(raster.size[0], raster.size[1]).ok_or("invalid icon size")?;
    tiny_skia::Pixmap::from_vec(raster.rgba, size)
        .ok_or("invalid icon pixel buffer")?
        .encode_png()
        .map_err(|error| error.to_string())
}

/// Rasterize a clipped SVG view in the same integer source coordinates as
/// `image_size`. Only the selected region is allocated at the requested density.
pub fn rasterize_svg_region(
    bytes: &[u8],
    size: [u32; 2],
    region: Option<[u32; 4]>,
) -> Result<Raster, String> {
    rasterize_svg_pixels(bytes, validate_image_size(size)?, region)
}

/// Check the decoded RGBA8 size of a Canvas image independently of pixel readback.
#[doc(hidden)]
pub fn validate_canvas_image_size([width, height]: [u32; 2]) -> Result<[u32; 2], String> {
    let pixels = u64::from(width) * u64::from(height);
    if (1..=MAX_CANVAS_DECODED_PIXELS).contains(&pixels) {
        return Ok([width, height]);
    }
    Err(format!(
        "decoded Canvas image must have between 1 and {MAX_CANVAS_DECODED_PIXELS} pixels"
    ))
}

/// Rasterize an SVG within the decoded Canvas pixel budget.
pub fn rasterize_canvas_svg(bytes: &[u8], size: [u32; 2]) -> Result<Raster, String> {
    rasterize_svg_pixels(bytes, validate_canvas_image_size(size)?, None)
}

fn rasterize_svg_pixels(
    bytes: &[u8],
    size: [u32; 2],
    region: Option<[u32; 4]>,
) -> Result<Raster, String> {
    let [width, height] = size;
    let tree = parse_svg(bytes)?;
    let source = tree.size();
    let transform = if let Some([x, y, w, h]) = region {
        let natural = source.to_int_size();
        if w == 0
            || h == 0
            || x.saturating_add(w) > natural.width()
            || y.saturating_add(h) > natural.height()
        {
            return Err("SVG source clip is outside its intrinsic size".into());
        }
        let sx = width as f32 / w as f32;
        let sy = height as f32 / h as f32;
        tiny_skia::Transform::from_row(
            sx * natural.width() as f32 / source.width(),
            0.0,
            0.0,
            sy * natural.height() as f32 / source.height(),
            -(x as f32) * sx,
            -(y as f32) * sy,
        )
    } else {
        tiny_skia::Transform::from_scale(
            width as f32 / source.width(),
            height as f32 / source.height(),
        )
    };
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("invalid SVG raster size")?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Ok(Raster {
        size,
        rgba: pixmap.take(),
    })
}

/// Normalize relative commands, arcs and shorthand curves into simple segments.
pub fn parse_path(commands: &str) -> Result<Option<VectorPath>, String> {
    parse_path_with_coordinates(commands, |value| {
        if value.abs() <= 1_000_000.0 {
            Ok(value as f32)
        } else {
            Err("path coordinate must be finite and within ±1000000".to_owned())
        }
    })
}

/// Device-space bounds for clipping filled Canvas contours before the GPU
/// consumes them. Padding is supplied by the caller, outside the drawn region.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct CanvasFillClip {
    pub local_to_device: Transform2D,
    pub device_bounds: [f64; 4],
    pub clip_threshold: f64,
}

/// Parse the Canvas contours that can affect the target. Test conservative local
/// bounds in f64 before any of their coordinates need to fit in f32.
#[doc(hidden)]
pub fn parse_canvas_path(
    commands: &str,
    retain: impl Fn([f64; 4]) -> bool,
    fill_clip: Option<CanvasFillClip>,
) -> Result<Option<VectorPath>, String> {
    let mut path = tiny_skia::PathBuilder::new();
    let mut contour = Vec::new();
    let empty_bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut bounds = empty_bounds;
    let coordinate = |value: f64| {
        let value = value as f32;
        if value.is_finite() {
            Ok(value)
        } else {
            Err("Canvas path coordinate is outside the floating-point range".to_owned())
        }
    };
    let append =
        |path: &mut tiny_skia::PathBuilder, contour: &mut Vec<SimplePathSegment>, bounds| {
            if !contour.is_empty() && retain(bounds) {
                if let Some(clip) = fill_clip
                    && contour.iter().any(|&segment| {
                        let (points, count) = path_segment_points(segment);
                        points.into_iter().take(count).any(|point| {
                            let device = map_canvas_point(clip.local_to_device, point);
                            device
                                .into_iter()
                                .any(|axis| !(axis.abs() <= clip.clip_threshold))
                        })
                    })
                {
                    append_clipped_fill(path, contour, clip)?;
                } else {
                    for segment in contour.drain(..) {
                        push_path_segment(path, segment, &coordinate)?;
                    }
                }
            }
            contour.clear();
            Ok::<(), String>(())
        };
    for segment in xrack_runtime::canvas_path_segments(commands, Transform2D::IDENTITY) {
        let segment = segment.map_err(|error| error.to_string())?;
        if matches!(segment, SimplePathSegment::MoveTo { .. }) {
            append(&mut path, &mut contour, bounds)?;
            bounds = empty_bounds;
        }
        let (points, count) = path_segment_points(segment);
        for [x, y] in points.into_iter().take(count) {
            if !x.is_finite() || !y.is_finite() {
                return Err("Canvas path coordinate must be finite".to_owned());
            }
            bounds[0] = bounds[0].min(x);
            bounds[1] = bounds[1].min(y);
            bounds[2] = bounds[2].max(x);
            bounds[3] = bounds[3].max(y);
        }
        contour.push(segment);
    }
    append(&mut path, &mut contour, bounds)?;
    Ok(path.finish())
}

fn path_segment_points(segment: SimplePathSegment) -> ([[f64; 2]; 3], usize) {
    match segment {
        SimplePathSegment::MoveTo { x, y } | SimplePathSegment::LineTo { x, y } => {
            ([[x, y], [0.0; 2], [0.0; 2]], 1)
        }
        SimplePathSegment::Quadratic { x1, y1, x, y } => ([[x1, y1], [x, y], [0.0; 2]], 2),
        SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        } => ([[x1, y1], [x2, y2], [x, y]], 3),
        SimplePathSegment::ClosePath => ([[0.0; 2]; 3], 0),
    }
}

fn map_canvas_point(transform: Transform2D, [x, y]: [f64; 2]) -> [f64; 2] {
    let mapped = transform.map_point(Point2D::new(Length(x), Length(y)));
    [mapped.x.0, mapped.y.0]
}

fn append_clipped_fill(
    path: &mut tiny_skia::PathBuilder,
    contour: &[SimplePathSegment],
    clip: CanvasFillClip,
) -> Result<(), String> {
    let inverse = clip
        .local_to_device
        .inverse()
        .ok_or("cannot invert the Canvas fill transform")?;
    let mut polygon = Vec::new();
    let mut start = [0.0; 2];
    let mut last = start;
    for &segment in contour {
        let (points, count) = path_segment_points(segment);
        let points = points.map(|point| map_canvas_point(clip.local_to_device, point));
        if !points[..count]
            .iter()
            .flatten()
            .all(|value| value.is_finite())
        {
            return Err("Canvas fill coordinates must be finite in drawing space".to_owned());
        }
        match segment {
            SimplePathSegment::MoveTo { .. } => {
                start = points[0];
                last = start;
                polygon.push(start);
            }
            SimplePathSegment::LineTo { .. } => {
                last = points[0];
                polygon.push(last);
            }
            SimplePathSegment::Quadratic { .. } => {
                flatten_canvas_curve(
                    [last, points[0], points[1]],
                    clip.device_bounds,
                    &mut polygon,
                )?;
                last = points[1];
            }
            SimplePathSegment::CurveTo { .. } => {
                flatten_canvas_curve(
                    [last, points[0], points[1], points[2]],
                    clip.device_bounds,
                    &mut polygon,
                )?;
                last = points[2];
            }
            SimplePathSegment::ClosePath => {
                last = start;
                polygon.push(start);
            }
        }
    }
    clip_canvas_polygon(&mut polygon, clip.device_bounds)?;
    let mut points = polygon.into_iter();
    if let Some(first) = points.next() {
        let local = |point| -> Result<[f32; 2], String> {
            let point = map_canvas_point(inverse, point).map(|value| value as f32);
            if point.into_iter().all(f32::is_finite) {
                Ok(point)
            } else {
                Err("Canvas clipped fill is outside the floating-point range".to_owned())
            }
        };
        let [x, y] = local(first)?;
        path.move_to(x, y);
        for point in points {
            let [x, y] = local(point)?;
            path.line_to(x, y);
        }
        path.close();
    }
    Ok(())
}

fn flatten_canvas_curve<const N: usize>(
    points: [[f64; 2]; N],
    bounds: [f64; 4],
    polygon: &mut Vec<[f64; 2]>,
) -> Result<(), String> {
    let mut stack = vec![points];
    while let Some(points) = stack.pop() {
        let first = points[0];
        let last = points[N - 1];
        let outside = (0..2).any(|axis| {
            points.iter().all(|p| p[axis] < bounds[axis])
                || points.iter().all(|p| p[axis] > bounds[axis + 2])
        });
        // A chord outside the same clipping plane contributes the same
        // winding on the target. Curves near the target use pixel units.
        if outside
            || points[1..N - 1]
                .iter()
                .all(|&p| canvas_point_near_chord(p, first, last))
        {
            polygon.push(last);
            continue;
        }
        let (left, right) = split_canvas_curve(points);
        if left == points || right == points {
            return Err("Canvas curve cannot be subdivided in drawing space".to_owned());
        }
        stack.push(right);
        stack.push(left);
    }
    Ok(())
}

fn split_canvas_curve<const N: usize>(points: [[f64; 2]; N]) -> ([[f64; 2]; N], [[f64; 2]; N]) {
    let mut left = points;
    let mut right = points;
    let mut work = points;
    for level in 1..N {
        for i in 0..N - level {
            work[i] = [
                work[i][0].midpoint(work[i + 1][0]),
                work[i][1].midpoint(work[i + 1][1]),
            ];
        }
        left[level] = work[0];
        right[N - 1 - level] = work[N - 1 - level];
    }
    (left, right)
}

fn canvas_point_near_chord(p: [f64; 2], first: [f64; 2], last: [f64; 2]) -> bool {
    let [dx, dy] = [last[0] - first[0], last[1] - first[1]];
    let length = dx.hypot(dy);
    let [x, y] = [p[0] - first[0], p[1] - first[1]];
    if length == 0.0 {
        return x.hypot(y) <= 0.03125;
    }
    if !length.is_finite() {
        return false;
    }
    let [ux, uy] = [dx / length, dy / length];
    let projection = x.mul_add(ux, y * uy).clamp(0.0, length);
    (-projection)
        .mul_add(ux, x)
        .hypot((-projection).mul_add(uy, y))
        <= 0.03125
}

fn clip_canvas_polygon(polygon: &mut Vec<[f64; 2]>, bounds: [f64; 4]) -> Result<(), String> {
    let mut input = Vec::new();
    for (axis, boundary, minimum) in [
        (0, bounds[0], true),
        (0, bounds[2], false),
        (1, bounds[1], true),
        (1, bounds[3], false),
    ] {
        std::mem::swap(polygon, &mut input);
        let Some(mut previous) = input.last().copied() else {
            return Ok(());
        };
        let inside = |p: [f64; 2]| {
            if minimum {
                p[axis] >= boundary
            } else {
                p[axis] <= boundary
            }
        };
        for current in input.drain(..) {
            if inside(previous) != inside(current) {
                polygon.push(canvas_clip_intersection(previous, current, axis, boundary)?);
            }
            if inside(current) {
                polygon.push(current);
            }
            previous = current;
        }
    }
    Ok(())
}

fn canvas_clip_intersection(
    a: [f64; 2],
    b: [f64; 2],
    axis: usize,
    boundary: f64,
) -> Result<[f64; 2], String> {
    let other = 1 - axis;
    let scale = a[axis].abs().max(b[axis].abs()).max(1.0);
    let delta = b[axis] / scale - a[axis] / scale;
    let slope = (b[other] / scale - a[other] / scale) / delta;
    let intercept = (-slope).mul_add(a[axis], a[other]);
    let crossing = slope.mul_add(boundary, intercept);
    let crossing = if crossing.is_finite() {
        crossing.clamp(a[other].min(b[other]), a[other].max(b[other]))
    } else {
        let t = ((boundary / scale - a[axis] / scale) / delta).clamp(0.0, 1.0);
        a[other] * (1.0 - t) + b[other] * t
    };
    if !crossing.is_finite() {
        return Err("Canvas fill intersection is outside the floating-point range".to_owned());
    }
    let mut point = [0.0; 2];
    point[axis] = boundary;
    point[other] = crossing;
    Ok(point)
}

fn parse_path_with_coordinates(
    commands: &str,
    coordinate: impl Fn(f64) -> Result<f32, String>,
) -> Result<Option<VectorPath>, String> {
    let mut path = tiny_skia::PathBuilder::new();
    for segment in xrack_runtime::canvas_path_segments(commands, Transform2D::IDENTITY) {
        push_path_segment(
            &mut path,
            segment.map_err(|error| error.to_string())?,
            &coordinate,
        )?;
    }
    Ok(path.finish())
}

fn push_path_segment(
    path: &mut tiny_skia::PathBuilder,
    segment: SimplePathSegment,
    coordinate: &impl Fn(f64) -> Result<f32, String>,
) -> Result<(), String> {
    match segment {
        SimplePathSegment::MoveTo { x, y } => path.move_to(coordinate(x)?, coordinate(y)?),
        SimplePathSegment::LineTo { x, y } => path.line_to(coordinate(x)?, coordinate(y)?),
        SimplePathSegment::Quadratic { x1, y1, x, y } => {
            path.quad_to(
                coordinate(x1)?,
                coordinate(y1)?,
                coordinate(x)?,
                coordinate(y)?,
            );
        }
        SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        } => {
            path.cubic_to(
                coordinate(x1)?,
                coordinate(y1)?,
                coordinate(x2)?,
                coordinate(y2)?,
                coordinate(x)?,
                coordinate(y)?,
            );
        }
        SimplePathSegment::ClosePath => path.close(),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_path_can_drop_a_contour_before_converting_to_f32() {
        let commands = "M 1e100 0 L 1e100 4 L 1e100 8 Z M 8 6 L 16 6 L 16 12 L 8 12 Z";
        let path = parse_canvas_path(commands, |[left, _, _, _]| left < 100.0, None)
            .unwrap()
            .unwrap();
        assert_eq!(vector_bounds(&path), [8.0, 6.0, 8.0, 6.0]);
        assert!(parse_canvas_path(commands, |_| true, None).is_err());
    }

    #[test]
    fn straight_alpha_conversion_preserves_opaque_and_fractional_pixels() {
        let mut rgba = [19, 108, 63, 255, 4, 9, 81, 0, 128, 64, 32, 128, 12];
        unpremultiply_rgba(&mut rgba);
        assert_eq!(rgba, [19, 108, 63, 255, 0, 0, 0, 0, 255, 128, 64, 128, 12]);
    }

    #[test]
    fn png_icon_premultiplies_pixels_and_preserves_padding() {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[255, 0, 0, 128, 23, 142, 255, 0])
            .unwrap();
        let image = Image::Embedded {
            format: ImageFormat::Png,
            bytes: bytes.leak(),
            size: [2, 1],
        };
        let icon = rasterize_icon(image, [2, 3]).unwrap().unwrap();
        assert_eq!(icon.size, [2, 3]);
        assert_eq!(&icon.rgba[..8], &[0; 8]);
        assert_eq!(&icon.rgba[8..16], &[128, 0, 0, 128, 0, 0, 0, 0]);
        assert_eq!(&icon.rgba[16..], &[0; 8]);
    }

    #[test]
    fn svg_icon_preserves_aspect_ratio_and_premultiplied_alpha() {
        let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4">
            <rect width="8" height="4" fill="red" fill-opacity="0.5"/>
        </svg>"#;
        let image = Image::Embedded {
            format: ImageFormat::Svg,
            bytes,
            size: [8, 4],
        };
        let loaded = ImageAsset::Loaded(xrack_runtime::LoadedImage::new(
            ImageFormat::Svg,
            bytes.to_vec(),
            [8, 4],
        ));
        let icon = rasterize_icon(image, [16, 16]).unwrap().unwrap();
        let loaded_icon = rasterize_icon_asset(&loaded, [16, 16]).unwrap().unwrap();
        assert_eq!(icon.rgba, loaded_icon.rgba);
        assert_eq!(icon.size, [16, 16]);
        let rows = icon.rgba.chunks_exact(64).collect::<Vec<_>>();
        assert_eq!(rows[3], &[0; 64]);
        assert_eq!(rows[12], &[0; 64]);
        assert_eq!(&rows[4][..4], &[128, 0, 0, 128]);
        assert_eq!(&rows[11][60..], &[128, 0, 0, 128]);
    }
}

pub(crate) mod image_colorize;
pub(crate) mod image_coverage;
pub(crate) mod nine_slice;
pub(crate) mod scroll_images;
mod tile_map;
pub(crate) use crate::image_colorize::Colorize;
use crate::{
    CanvasTransform,
    image_colorize::{ColorizeGeometry, GradientTexture},
    image_coverage::{Coverage, CoverageAtlas},
};
use rgb::{FromSlice, Gray, RGBA8};
use std::{
    cell::OnceCell,
    collections::{HashMap, hash_map::Entry},
    rc::Rc,
    sync::{Arc, Weak},
};
use xrack_assets::{MAX_IMAGE_DIMENSION, Raster, decode_png, rasterize_svg_region, rgba8_pixels};
use xrack_layout::{
    ImagePlacement, ImagePresentation, ImageRegion, LayoutNode, Point, Rect, RoundedClip, Size,
    Transform2D,
};
use xrack_painter::{
    Atlas as PackingAtlas, Canvas, Color, CompositeOperation, ImageFlags, ImageId, ImageInfo,
    ImageSource, Paint, Path, PixelFormat, Quad,
    renderer::{RenderTarget, WGPURenderer},
};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    Color as UiColor, Image, ImageAsset, ImageFit, ImageFormat, ImageHorizontalAlignment,
    ImageIdentity, ImagePixels, ImageRendering, ImageVerticalAlignment, MediaFrame, Node,
    PropertyRef,
};

struct CanvasBitmapPlacement {
    region: ImageRegion,
    placement: ImagePlacement,
    flags: ImageFlags,
    antialiasing: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct CanvasPattern {
    pub(crate) origin: [f64; 2],
    pub(crate) unit: f64,
    pub(crate) repeat: [bool; 2],
    pub(crate) nearest: bool,
}

impl CanvasPattern {
    pub(crate) fn align_repeats(&mut self, size: [u32; 2], view: Rect) {
        let starts = [view.x, view.y].map(f64::from);
        for (axis, origin) in self.origin.iter_mut().enumerate() {
            let period = f64::from(size[axis]) * self.unit;
            let start = starts[axis];
            if self.repeat[axis]
                && period.is_finite()
                && period > 0.0
                && (*origin - start).abs() > period * 8.0
            {
                let phase =
                    (start.rem_euclid(period) - origin.rem_euclid(period)).rem_euclid(period);
                *origin = start - phase;
            }
        }
    }

    pub(crate) fn clip(self, size: [u32; 2], bounds: Rect) -> Rect {
        let starts = [bounds.x, bounds.y].map(f64::from);
        let lengths = [bounds.width, bounds.height].map(f64::from);
        let [[left, width], [top, height]] = [0, 1].map(|axis| {
            if self.repeat[axis] {
                return [starts[axis], lengths[axis]];
            }
            let start = self.origin[axis];
            let end = f64::from(size[axis]).mul_add(self.unit, start);
            let left = start.max(starts[axis]);
            let right = end.min(starts[axis] + lengths[axis]);
            [left, (right - left).max(0.0)]
        });
        Rect::new(left as f32, top as f32, width as f32, height as f32)
    }

    pub(crate) fn magnified(self, view: Rect) -> [bool; 2] {
        [view.width, view.height]
            .map(|span| self.nearest && span > 0.0 && self.unit > f64::from(span) * 256.0)
    }

    pub(crate) fn device_sampling(
        self,
        transform: xrack_painter::Transform2D,
    ) -> Option<DevicePattern> {
        let [a, b, c, d, x, y] = transform.0.map(f64::from);
        let determinant = a * d - b * c;
        if !determinant.is_finite() || determinant == 0.0 {
            return None;
        }
        let inverse = [d, -c, -b, a].map(|value| value / determinant / self.unit);
        if !inverse.into_iter().all(f64::is_finite)
            || determinant.abs() >= 1e-6 && inverse.into_iter().all(|value| value.abs() <= 256.0)
        {
            return None;
        }
        let [a, b, c, d] = inverse;
        Some(DevicePattern {
            coordinates: PatternCoordinates::Local {
                rows: [[a, b], [c, d]],
                translation: [x, y],
                origin: self.origin.map(|coordinate| coordinate / self.unit),
            },
            repeat: self.repeat,
            nearest: self.nearest,
        })
    }
}

pub(crate) struct DevicePattern {
    coordinates: PatternCoordinates,
    repeat: [bool; 2],
    nearest: bool,
}

enum PatternCoordinates {
    Local {
        rows: [[f64; 2]; 2],
        translation: [f64; 2],
        origin: [f64; 2],
    },
    Projected(DevicePaintCoordinates),
}

impl DevicePattern {
    pub(crate) fn projected(
        coordinates: DevicePaintCoordinates,
        repeat: [bool; 2],
        nearest: bool,
    ) -> Self {
        Self {
            coordinates: PatternCoordinates::Projected(coordinates),
            repeat,
            nearest,
        }
    }

    fn source_at(&self, [x, y]: [f64; 2], size: [u32; 2]) -> Option<[f64; 2]> {
        match &self.coordinates {
            PatternCoordinates::Local {
                rows,
                translation,
                origin,
            } => {
                let x = x - translation[0];
                let y = y - translation[1];
                Some([0, 1].map(|axis| {
                    let [a, b] = rows[axis];
                    let origin = origin[axis];
                    if self.repeat[axis] {
                        let period = f64::from(size[axis]);
                        // Reduce the linear terms before adding the tile offset.
                        ((a * x).rem_euclid(period) + (b * y).rem_euclid(period)
                            - origin.rem_euclid(period))
                        .rem_euclid(period)
                    } else {
                        a.mul_add(x, b.mul_add(y, -origin))
                    }
                }))
            }
            PatternCoordinates::Projected(map) => map.pattern_sample([x, y], size, self.repeat),
        }
    }
}

/// Coordinates for a brush whose path is already in canvas space. Keep the
/// draw transform and the authored paint origin in f64 through sampling.
pub(crate) struct DevicePaintCoordinates {
    target_to_canvas: xrack_runtime::Transform2D,
    inverse_linear: xrack_runtime::Transform2D,
    row_divisors: [f64; 2],
    translation: [f64; 2],
    anchor: DevicePaintAnchor,
}

#[derive(Clone, Copy)]
pub(crate) struct DevicePaintAnchor {
    authored: [f64; 2],
    projected: [f64; 2],
}

impl DevicePaintAnchor {
    pub(crate) fn new(transform: xrack_runtime::Transform2D, [x, y]: [f64; 2]) -> Self {
        let point = transform.map_point(xrack_runtime::Point2D::new(
            xrack_runtime::Length(x),
            xrack_runtime::Length(y),
        ));
        Self {
            authored: [x, y],
            projected: [point.x.0, point.y.0],
        }
    }
}

impl DevicePaintCoordinates {
    pub(crate) fn new(
        authored: xrack_runtime::Transform2D,
        target: [f64; 6],
        bounds: Rect,
        anchor: [f64; 2],
    ) -> Option<Self> {
        use xrack_runtime::{Length, Transform2D};

        let target_to_canvas =
            Transform2D::from_coefficients(target)
                .inverse()?
                .then(Transform2D::translation(
                    Length(-f64::from(bounds.x)),
                    Length(-f64::from(bounds.y)),
                ));
        let [a, b, c, d, tx, ty] = authored.coefficients();
        // Scale each row before inversion so a product such as 1e200 * 1e200
        // does not overflow even when the inverse coefficients are finite.
        let [sx, sy] = [a.abs().max(c.abs()), b.abs().max(d.abs())];
        if sx == 0.0 || sy == 0.0 {
            return None;
        }
        let normalized = Transform2D::from_coefficients([a / sx, b / sy, c / sx, d / sy, 0.0, 0.0]);
        let inverse_normalized = normalized.inverse()?;
        let [rx, ry] = [sx.recip(), sy.recip()];
        let packed = (rx.is_finite() && ry.is_finite())
            .then(|| Transform2D::scale(rx, ry).then(inverse_normalized))
            .filter(|matrix| matrix.coefficients().into_iter().all(f64::is_finite));
        // Dividing a small displacement by a subnormal scale can be
        // representable even when the inverse coefficient is too large.
        let (inverse_linear, row_divisors) = packed
            .map_or((inverse_normalized, [sx, sy]), |matrix| {
                (matrix, [1.0, 1.0])
            });
        Some(Self {
            target_to_canvas,
            inverse_linear,
            row_divisors,
            translation: [tx, ty],
            anchor: DevicePaintAnchor::new(authored, anchor),
        })
    }

    pub(crate) fn relative_point(&self, target: [f64; 2]) -> [f64; 2] {
        self.scaled_relative_point(target, 1.0)
    }

    pub(crate) fn scaled_relative_point(&self, target: [f64; 2], scale: f64) -> [f64; 2] {
        self.relative_to(self.canvas_point(target), self.anchor, scale)
    }

    pub(crate) fn canvas_point(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let point = self.target_to_canvas.map_point(xrack_runtime::Point2D::new(
            xrack_runtime::Length(x),
            xrack_runtime::Length(y),
        ));
        [point.x.0, point.y.0]
    }

    fn relative_canvas(&self, point: [f64; 2]) -> [f64; 2] {
        self.relative_to(point, self.anchor, 1.0)
    }

    /// Recover a point relative to a particular paint anchor. A common
    /// scale can keep distances to very distant anchors representable.
    pub(crate) fn relative_to(
        &self,
        point: [f64; 2],
        anchor: DevicePaintAnchor,
        scale: f64,
    ) -> [f64; 2] {
        let use_anchor = anchor.projected.into_iter().all(f64::is_finite);
        let projected = if use_anchor {
            anchor.projected
        } else {
            self.translation
        };
        let [dx, dy] = [
            point[0] * scale - projected[0] * scale,
            point[1] * scale - projected[1] * scale,
        ];
        let [sx, sy] = self.row_divisors;
        let [x, y] = [dx / sx, dy / sy];
        let [x, y] = if x.is_finite() && y.is_finite() {
            let point = self.inverse_linear.map_point(xrack_runtime::Point2D::new(
                xrack_runtime::Length(x),
                xrack_runtime::Length(y),
            ));
            [point.x.0, point.y.0]
        } else {
            let [a, b, c, d, _, _] = self.inverse_linear.coefficients();
            // An unrepresentable author coordinate need not affect the
            // other axis. Apply small coefficients before dividing.
            let term = |coefficient: f64, displacement: f64, divisor: f64, quotient: f64| {
                if coefficient == 0.0 {
                    0.0
                } else if quotient.is_finite() {
                    coefficient * quotient
                } else {
                    let packed = coefficient / divisor;
                    if packed.is_finite() {
                        packed * displacement
                    } else {
                        (coefficient * displacement) / divisor
                    }
                }
            };
            [
                term(a, dx, sx, x) + term(c, dy, sy, y),
                term(b, dx, sx, x) + term(d, dy, sy, y),
            ]
        };
        if use_anchor {
            [x, y]
        } else {
            [
                x - anchor.authored[0] * scale,
                y - anchor.authored[1] * scale,
            ]
        }
    }

    fn pattern_sample(
        &self,
        target: [f64; 2],
        size: [u32; 2],
        repeat: [bool; 2],
    ) -> Option<[f64; 2]> {
        let canvas = self.canvas_point(target);
        let mut relative = self.relative_canvas(canvas);
        let [a, b, c, d, _, _] = self.inverse_linear.coefficients();
        for (axis, row) in [[a, c], [b, d]].into_iter().enumerate() {
            let period = f64::from(size[axis]);
            let coordinate = relative[axis];
            relative[axis] = if repeat[axis] {
                let phase = if coordinate.is_finite() && coordinate.abs() < period {
                    coordinate
                } else {
                    // Reduce the products separately when a visible sample
                    // is many periods from the authored tile origin.
                    let phase = |[x, y]: [f64; 2]| {
                        paint_coordinate_phase(row[0], x, self.row_divisors[0], period)
                            + paint_coordinate_phase(row[1], y, self.row_divisors[1], period)
                    };
                    phase(canvas) - (phase(self.translation) + self.anchor.authored[axis] % period)
                };
                // Euclidean remainder can round a tiny negative phase to a
                // whole period. Keep its sample on the preceding texel.
                let wrapped = phase.rem_euclid(period);
                if wrapped == period {
                    period.next_down()
                } else {
                    wrapped
                }
            } else if (0.0..period).contains(&coordinate) {
                coordinate
            } else {
                return None;
            };
            if !relative[axis].is_finite() {
                return None;
            }
        }
        Some(relative)
    }
}

fn paint_coordinate_phase(coefficient: f64, value: f64, divisor: f64, period: f64) -> f64 {
    if coefficient == 0.0 {
        return 0.0;
    }
    let packed = coefficient / divisor;
    let product = packed * value;
    if packed.is_finite() && product.is_finite() {
        return product % period + packed.mul_add(value, -product) % period;
    }

    // Reduce in canvas units before dividing by the tiny source scale.
    // The absolute source coordinate can exceed f64 while its phase fits.
    let cycle = divisor * period;
    let product = coefficient * value;
    (product % cycle + coefficient.mul_add(value, -product) % cycle) / divisor
}

struct CanvasPatternAxis {
    first: f64,
    count: f64,
    position: f64,
    extent: f64,
    repeat: bool,
    magnified: bool,
}

impl CanvasPatternAxis {
    fn window(
        pattern: CanvasPattern,
        axis: usize,
        count: u32,
        view: [f64; 2],
        magnified: bool,
        texture_limit: u32,
    ) -> Self {
        let [left, width] = view;
        let origin = pattern.origin[axis];
        let unit = pattern.unit;
        let repeat = pattern.repeat[axis];
        let source_count = f64::from(count);
        let first = (left - origin) / unit;
        let last = (left + width - origin) / unit;
        if magnified {
            let sample = |position: f64| {
                let index = position.floor();
                if repeat {
                    index
                } else {
                    index.clamp(0.0, source_count - 1.0)
                }
            };
            let first = sample(first);
            let last = sample(last);
            let count = last - first + 1.0;
            let spacing = width * 2.0;
            // The sample window contains at most one boundary. Reposition
            // the two texels around it before rounding into the GPU paint.
            let position = if count == 1.0 {
                left + width * 0.5 - spacing * 0.5
            } else {
                last.mul_add(unit, origin) - spacing
            };
            return Self {
                first,
                count,
                position,
                extent: spacing * count,
                repeat: false,
                magnified: true,
            };
        }
        let (first, last) = if repeat {
            (first, last)
        } else {
            (first.max(0.0), last.min(source_count))
        };
        // Preserve neighboring texels for filtering the visible window.
        let first = first.floor() - 1.0;
        let window_count = last.ceil() + 1.0 - first;
        if count <= texture_limit && source_count <= window_count {
            return Self {
                first: 0.0,
                count: source_count,
                position: origin,
                extent: source_count * unit,
                repeat,
                magnified: false,
            };
        }
        Self {
            first,
            count: window_count,
            position: first.mul_add(unit, origin),
            extent: window_count * unit,
            repeat: false,
            magnified: false,
        }
    }
}

pub(super) fn has_sampling_window(value: PropertyRef<'_>) -> bool {
    match value {
        PropertyRef::Image(Image::Loaded(image)) => image.sampling_region().is_some(),
        PropertyRef::ImageAsset(asset) => asset.sampling_region().is_some(),
        _ => false,
    }
}

pub(super) struct PlainImage<'a> {
    source: Option<PropertyRef<'a>>,
    sprite: Option<&'a Node>,
    fit: Option<ImageFit>,
    rendering: ImageRendering,
    horizontal: Option<ImageHorizontalAlignment>,
    vertical: Option<ImageVerticalAlignment>,
}

pub(super) fn faded_mask(node: &Node, layout: &LayoutNode) -> Option<(ImageAsset, Color)> {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if node.kind != ItemKind::Image
        || !node.children.is_empty()
        || layout.table_pane_clip().is_some()
        || !layout.local_transform().is_identity()
        || layout.bounds.width.min(layout.bounds.height) < 32.
        || !*ENABLED.get_or_init(|| std::env::var_os("XRACK_FX_IMAGES").is_none_or(|v| v != "0"))
        || !matches!(
            node.properties.get("image-fit"),
            Some(xrack_runtime::PropertyRef::ImageFit(ImageFit::Fill))
        )
        || !node.properties.keys().all(|k| {
            matches!(
                k,
                "x" | "y"
                    | "z"
                    | "width"
                    | "height"
                    | "visible"
                    | "enabled"
                    | "source"
                    | "colorize"
                    | "opacity"
                    | "image-fit"
            )
        })
    {
        return None;
    }
    let Colorize::Solid(color) = Colorize::from_value(node.properties.get("colorize")) else {
        return None;
    };
    let image = node.image_asset("source")?;
    let pixels = image.pixels()?;
    if pixels.format != ImageFormat::Svg
        || pixels.edges.is_some()
        || image.sampling_region().is_some()
    {
        return None;
    }
    Some((image, color))
}

impl<'a> PlainImage<'a> {
    pub(super) fn from_node(
        node: &'a Node,
        layout: &LayoutNode,
        allow_opacity: bool,
    ) -> Option<Self> {
        let sprite = (node.kind == ItemKind::Sprite2D).then_some(node);
        if (node.kind != ItemKind::Image && sprite.is_none())
            || !allow_opacity && node.opacity() != 1.0
            || !node.children.is_empty()
            || !layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || layout.allows_overflow()
        {
            return None;
        }
        let mut image = Self {
            source: None,
            sprite,
            fit: None,
            rendering: ImageRendering::Smooth,
            horizontal: None,
            vertical: None,
        };
        // Collect presentation while checking the properties that are safe
        // in an ordinary quad. The full painter handles everything else.
        for (name, value) in &node.properties {
            match (name, value) {
                ("source", value) if sprite.is_none() && has_sampling_window(value) => return None,
                ("source", value) => image.source = Some(value),
                ("image-fit", xrack_runtime::PropertyRef::ImageFit(fit)) => image.fit = Some(*fit),
                ("image-rendering", xrack_runtime::PropertyRef::ImageRendering(rendering)) => {
                    image.rendering = *rendering
                }
                (
                    "horizontal-alignment",
                    xrack_runtime::PropertyRef::ImageHorizontalAlignment(alignment),
                ) => {
                    image.horizontal = Some(*alignment);
                }
                (
                    "vertical-alignment",
                    xrack_runtime::PropertyRef::ImageVerticalAlignment(alignment),
                ) => {
                    image.vertical = Some(*alignment);
                }
                (
                    "x"
                    | "y"
                    | "width"
                    | "height"
                    | "visible"
                    | "enabled"
                    | "z"
                    | "opacity"
                    | "image-fit"
                    | "image-rendering"
                    | "horizontal-alignment"
                    | "vertical-alignment"
                    | "preferred-width"
                    | "preferred-height"
                    | "min-width"
                    | "min-height"
                    | "max-width"
                    | "max-height"
                    | "horizontal-stretch"
                    | "vertical-stretch",
                    _,
                ) => {}
                (name, _)
                    if sprite.is_some()
                        && (name.starts_with("frame-")
                            || name.starts_with("source-clip-")
                            || matches!(name, "flip-x" | "flip-y")) => {}
                _ => return None,
            }
        }
        Some(image)
    }

    pub(super) fn asset(&self) -> Option<ImageAsset> {
        match self.source? {
            PropertyRef::Image(image) => Some(image.clone().into()),
            PropertyRef::ImageAsset(asset) => Some(asset.clone()),
            _ => None,
        }
    }

    pub(super) fn presentation(&self, size: [u32; 2], in_layout: bool) -> ImagePresentation {
        if let Some(sprite) = self.sprite {
            return ImagePresentation::for_node(sprite, size, in_layout);
        }
        let default_fit = if in_layout {
            ImageFit::Contain
        } else {
            ImageFit::Fill
        };
        ImagePresentation::whole_with_style(
            size,
            self.fit.unwrap_or(default_fit),
            self.rendering,
            self.horizontal,
            self.vertical,
        )
    }
}

pub(super) fn supports_quad_transform(transform: CanvasTransform) -> bool {
    let Some([sx, sy]) = transform.axis_scales() else {
        return false;
    };
    let [x, y] = transform.translation();
    sx > 0.0 && sy > 0.0 && [sx, sy, x, y].into_iter().all(f32::is_finite)
}

pub(super) fn quad_edges_are_pixel_aligned(bounds: Rect, transform: CanvasTransform) -> bool {
    let start = transform.map_point(Point {
        x: bounds.x,
        y: bounds.y,
    });
    let end = transform.map_point(Point {
        x: bounds.x + bounds.width,
        y: bounds.y + bounds.height,
    });
    [start.x, start.y, end.x, end.y]
        .into_iter()
        .all(|pixel| pixel.is_finite() && pixel.fract() == 0.0)
}

pub(crate) const ISOLATED_IMAGE_SHADER: &str = r#"
fn isolated_image_color(premultiplied: vec4f) -> vec4f {
    // The isolated image path rounds the premultiplied pixels into RGBA8
    // before applying the element opacity. Match that storage conversion.
    let encoded = premultiplied * 255.0;
    let low = floor(encoded);
    let fraction = encoded - low;
    let odd = (vec4u(low) & vec4u(1u)) != vec4u(0u);
    let up = select(vec4f(0.0), vec4f(1.0), fraction > vec4f(0.5));
    let tie = select(vec4f(0.0), vec4f(1.0), odd);
    return (low + select(up, tie, fraction == vec4f(0.5))) / 255.0;
}

 "#;

#[derive(Clone, Copy)]
pub(super) enum QuadBounds {
    Aligned(Option<Rect>),
    Snapped(Rect),
    Antialiased { clip: Rect, dpi: f32, opacity: f32 },
}

pub(super) struct ImageQuad<'a> {
    pub(super) asset: &'a ImageAsset,
    pub(super) bounds: Rect,
    pub(super) clip: Rect,
    pub(super) coverage: QuadBounds,
    pub(super) rounded_clip: Option<RoundedClip>,
    pub(super) presentation: ImagePresentation,
    pub(super) transform: CanvasTransform,
}

pub(super) type RoundedImageTile = Quad;

impl ImageQuad<'_> {
    fn rounded_coverage(&self, placement: ImagePlacement) -> Option<Coverage> {
        let shape = self.rounded_clip?;
        let QuadBounds::Antialiased {
            dpi, opacity: 1.0, ..
        } = self.coverage
        else {
            return None;
        };
        if !crate::display_list::contains_rect(placement.visible, shape.bounds) {
            return None;
        }
        Coverage::rounded(self.transform, shape, placement.pattern, self.clip, dpi)
    }
}

pub(super) fn quad_pixel_coverage(
    bounds: Rect,
    transform: CanvasTransform,
    dpi: f32,
) -> Option<Rect> {
    if quad_edges_are_pixel_aligned(bounds, transform) {
        return Some(bounds);
    }
    let [sx, sy] = transform.axis_scales()?;
    if dpi <= 1.0 || bounds.width * sx <= 1.0 || bounds.height * sy <= 1.0 {
        return None;
    }
    let [tx, ty] = transform.translation();
    let device = transform.map_rect(bounds);
    let edges = [
        device.x,
        device.y,
        device.x + device.width,
        device.y + device.height,
    ];
    let snapped = edges.map(f32::round);
    // A rectangular fill and its scissor both reach full coverage half a
    // fringe inside the edge. If no pixel center intersects the fringe, a
    // snapped quad covers exactly the same samples. Keep the original UVs.
    let slack = 0.5 - 0.5 / dpi;
    if !edges
        .iter()
        .zip(snapped)
        .all(|(edge, pixel)| (*edge - pixel).abs() <= slack)
    {
        return None;
    }
    let [left, top, right, bottom] = snapped;
    Some(Rect::new(
        (left - tx) / sx,
        (top - ty) / sy,
        (right - left) / sx,
        (bottom - top) / sy,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RasterKey {
    identity: ImageIdentity,
    len: usize,
    format: ImageFormat,
    size: [u32; 2],
    svg_region: Option<[u32; 4]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    raster: RasterKey,
    region: Option<[u32; 4]>,
    repeat: [bool; 2],
    nearest: bool,
    premultiply_alpha: bool,
    alpha_mask: bool,
    keep_recent: bool,
}

fn batch_source(
    image: &ImageAsset,
    bounds: Rect,
    presentation: ImagePresentation,
) -> Option<(Key, &[u8], ImagePlacement)> {
    let ImagePixels {
        identity,
        format,
        bytes,
        size,
        edges,
    } = image.pixels()?;
    if format == ImageFormat::Svg
        || presentation.premultiply_alpha
        || edges.is_some() && !presentation.sprite
    {
        return None;
    }
    let placement = presentation.placement(bounds);
    let shared_sprite_atlas = sprite_shares_atlas(presentation, size);
    if (presentation.region != ImageRegion::full(size) && !shared_sprite_atlas)
        || (presentation.sprite && !shared_sprite_atlas)
        || presentation.region.size().contains(&0)
        || placement.repeat != [false; 2]
        || placement.pattern.width <= 0.0
        || placement.pattern.height <= 0.0
    {
        return None;
    }
    let key = Key {
        raster: RasterKey {
            identity,
            len: bytes.len(),
            format,
            size,
            svg_region: None,
        },
        region: None,
        repeat: [false; 2],
        nearest: presentation.rendering == ImageRendering::Pixelated,
        premultiply_alpha: false,
        alpha_mask: false,
        keep_recent: image.keeps_recent_texture(),
    };
    Some((key, bytes, placement))
}

fn sprite_shares_atlas(presentation: ImagePresentation, size: [u32; 2]) -> bool {
    presentation.sprite
        && presentation.rendering == ImageRendering::Pixelated
        && size.iter().all(|&side| side <= MAX_IMAGE_DIMENSION)
}

impl Key {
    fn sampling(self) -> ImageFlags {
        let mut flags = ImageFlags::empty();
        flags.set(ImageFlags::NEAREST, self.nearest);
        flags.set(ImageFlags::REPEAT_X, self.repeat[0]);
        flags.set(ImageFlags::REPEAT_Y, self.repeat[1]);
        flags
    }

    fn colorize_geometry(self, source: [u32; 2]) -> ColorizeGeometry {
        let [source_x, source_y, source_w, source_h] = self
            .raster
            .svg_region
            .unwrap_or([0, 0, source[0], source[1]]);
        let [raster_w, raster_h] = self.raster.size;
        let [region_x, region_y, _, _] = self.region.unwrap_or([0, 0, raster_w, raster_h]);
        let sx = raster_w as f32 / source_w as f32;
        let sy = raster_h as f32 / source_h as f32;
        ColorizeGeometry {
            source,
            transform: Transform2D::from_coefficients([
                sx,
                0.0,
                0.0,
                sy,
                -(source_x as f32 * sx + region_x as f32),
                -(source_y as f32 * sy + region_y as f32),
            ]),
        }
    }
}

// The nearest nonzero texel in Manhattan distance to *any* corner
// bounds all four cuts. Inspect only the remaining candidate triangles.
fn transparent_corners(alpha: &[Gray<u8>], [width, height]: [u32; 2]) -> u32 {
    let mut cut = width.min(height) / 2;
    for (y, row) in alpha.chunks_exact(width as usize).enumerate() {
        let y = y as u32;
        let edge = y.min(height - 1 - y);
        if edge >= cut {
            continue;
        }
        for x in 0..(cut - edge) {
            if row[x as usize] != Gray(0) || row[(width - 1 - x) as usize] != Gray(0) {
                cut = x + edge;
                break;
            }
        }
        if cut <= 6 {
            return 0;
        }
    }
    let safe = cut.saturating_sub(6);
    if safe < width.min(height) / 8 {
        0
    } else {
        safe
    }
}

#[test]
fn mask_corners_preserve_nonzero_alpha_and_filter_guard() {
    let mut a = vec![Gray(0); 256 * 128];
    for (x, y) in [(42, 5), (213, 5), (42, 122), (213, 122)] {
        a.fill(Gray(0));
        a[y * 256 + x] = Gray(1);
        assert_eq!(transparent_corners(&a, [256, 128]), 41);
    }
    a[0] = Gray(255);
    assert_eq!(transparent_corners(&a, [256, 128]), 0);
}

struct Texture {
    id: ImageId,
    size: [u32; 2],
    used: bool,
    last_frame: u64,
    gradient: Option<GradientTexture>,
    mask_cut: u32,
}

struct Atlas {
    raster: Raster,
    last_used: u64,
}

/// Keep source pixels for changing PNG atlas cells. GPU textures still retain
/// only the regions used this frame, and large sources use a draw-local raster.
#[derive(Default)]
struct AtlasCache {
    entries: HashMap<RasterKey, Atlas>,
    bytes: usize,
    clock: u64,
}

impl AtlasCache {
    fn raster<'a>(
        &'a mut self,
        key: RasterKey,
        bytes: &[u8],
        scratch: &'a mut Option<Raster>,
    ) -> Result<&'a Raster, String> {
        const MAX_BYTES: usize = 16 * 1024 * 1024;
        const MAX_ATLASES: usize = 128;
        if let Some(raster) = scratch {
            return Ok(raster);
        }
        self.clock = self.clock.wrapping_add(1);
        if !self.entries.contains_key(&key) {
            let raster = decode_png(bytes)?;
            if raster.rgba.len() > MAX_BYTES {
                return Ok(scratch.insert(raster));
            }
            while self.bytes + raster.rgba.len() > MAX_BYTES || self.entries.len() >= MAX_ATLASES {
                let oldest = *self
                    .entries
                    .iter()
                    .min_by_key(|(_, atlas)| atlas.last_used)
                    .ok_or("image atlas cache accounting is inconsistent")?
                    .0;
                self.bytes -= self
                    .entries
                    .remove(&oldest)
                    .ok_or("missing image atlas")?
                    .raster
                    .rgba
                    .len();
            }
            self.bytes += raster.rgba.len();
            self.entries.insert(
                key,
                Atlas {
                    raster,
                    last_used: self.clock,
                },
            );
        }
        let atlas = self.entries.get_mut(&key).ok_or("missing image atlas")?;
        atlas.last_used = self.clock;
        Ok(&atlas.raster)
    }
}

struct VideoTexture {
    id: ImageId,
    frame: MediaFrame,
    used: bool,
}

const BATCH_ATLAS_SIZE: usize = 1024;
const BATCH_TILE_LIMIT: u32 = 64;

/// A bounded, straight-RGBA atlas for linear-sampled PNGs and solid fills.
struct BatchAtlas {
    image: ImageId,
    texture: wgpu::Texture,
    compositor_binding: OnceCell<wgpu::BindGroup>,
    packing: PackingAtlas,
    tiles: HashMap<BatchTile, usize>,
    slots: Vec<BatchSlot>,
    retired: Option<HashMap<[u32; 2], RetiredSlots>>,
    uploads: Vec<BatchUpload>,
    frame: u64,
    used: bool,
    key: Rc<()>,
    pinned: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum BatchTile {
    Raster(RasterKey),
    Solid(UiColor),
}

impl BatchTile {
    fn size(self) -> [u32; 2] {
        match self {
            Self::Raster(key) => key.size,
            Self::Solid(_) => [1, 1],
        }
    }
}

struct BatchSlot {
    key: BatchTile,
    position: [usize; 2],
    last_frame: u64,
}

#[derive(Default)]
struct RetiredSlots {
    stale: Vec<usize>,
    previous_frame: Vec<usize>,
}

struct BatchUpload {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    pixels: Vec<RGBA8>,
}

impl BatchAtlas {
    fn lookup(&mut self, key: BatchTile) -> Option<[usize; 2]> {
        let tile = &mut self.slots[*self.tiles.get(&key)?];
        tile.last_frame = self.frame;
        self.used = true;
        Some(tile.position)
    }

    fn store(
        &mut self,
        key: BatchTile,
        position: [usize; 2],
        replaced: Option<usize>,
        pixels: Vec<RGBA8>,
    ) {
        let [x, y] = position;
        let [width, height] = key.size().map(|n| n as usize);
        self.uploads.push(BatchUpload {
            x: x - 1,
            y: y - 1,
            width: width + 2,
            height: height + 2,
            pixels,
        });
        let slot = BatchSlot {
            key,
            position,
            last_frame: self.frame,
        };
        let index = if let Some(index) = replaced {
            self.key = Rc::new(());
            let old = std::mem::replace(&mut self.slots[index], slot);
            self.tiles.remove(&old.key);
            index
        } else {
            let index = self.slots.len();
            self.slots.push(slot);
            index
        };
        self.tiles.insert(key, index);
        self.used = true;
    }

    fn reserve(&mut self, size: [u32; 2]) -> Option<([usize; 2], Option<usize>)> {
        let [width, height] = size.map(|n| n as usize);
        if let Some((x, y)) = self.packing.add_rect(width + 2, height + 2) {
            return Some(([x + 1, y + 1], None));
        }
        if self.pinned {
            return None;
        }

        // Build the list only when fresh space runs out. Prefer slots that
        // were already absent last frame over slots that could still be visible.
        // Within each age group, the original packing order keeps neighbors
        // together for uploads when the tile sizes are uniform.
        let retired = self.retired.get_or_insert_with(|| {
            let mut by_size = HashMap::<_, RetiredSlots>::new();
            for (index, tile) in self.slots.iter().enumerate().rev() {
                if tile.last_frame == self.frame {
                    continue;
                }
                let slots = by_size.entry(tile.key.size()).or_default();
                if tile.last_frame == self.frame.wrapping_sub(1) {
                    slots.previous_frame.push(index);
                } else {
                    slots.stale.push(index);
                }
            }
            by_size
        });
        let slots = retired.get_mut(&size)?;
        while let Some(index) = slots.stale.pop().or_else(|| slots.previous_frame.pop()) {
            // A quad can claim a tile after the list was built. Keep it intact
            // until the canvas has submitted all draws for this frame.
            let tile = &self.slots[index];
            if tile.last_frame != self.frame {
                return Some((tile.position, Some(index)));
            }
        }
        None
    }
}

struct CanvasBitmapTexture {
    // Keep the allocation addressed by the cache key alive.
    _pixels: Arc<xrack_runtime::scene3d::MeshImage>,
    image: ImageId,
    used: bool,
}

struct CanvasPatternTile {
    source: Weak<xrack_runtime::scene3d::MeshImage>,
    tile: Option<Arc<xrack_runtime::scene3d::MeshImage>>,
}

#[derive(Default)]
pub(crate) struct Images {
    tiles: tile_map::Cache,
    textures: HashMap<Key, Texture>,
    image_frame: u64,
    atlases: AtlasCache,
    video: HashMap<usize, VideoTexture>,
    canvas_bitmaps: HashMap<(usize, ImageRegion, u32), CanvasBitmapTexture>,
    canvas_pattern_tile: Option<CanvasPatternTile>,
    batch_atlas: Option<BatchAtlas>,
    coverage_atlas: Option<CoverageAtlas>,
}

impl Images {
    pub(crate) fn trim(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        self.tiles = tile_map::Cache::default();
        for texture in self.textures.drain().map(|(_, texture)| texture) {
            if let Some(gradient) = texture.gradient {
                canvas.delete_image(gradient.id);
            }
            canvas.delete_image(texture.id);
        }
        for (_, texture) in self.video.drain() {
            canvas.delete_image(texture.id);
        }
        for (_, bitmap) in self.canvas_bitmaps.drain() {
            canvas.delete_image(bitmap.image);
        }
        if let Some(atlas) = self.batch_atlas.take() {
            canvas.delete_image(atlas.image);
        }
        if let Some(atlas) = self.coverage_atlas.take() {
            canvas.delete_image(atlas.image);
        }
        self.atlases = Default::default();
        self.canvas_pattern_tile = None;
    }

    pub(super) fn source_atlas_key(&self, image: ImageId) -> Option<Rc<()>> {
        let atlas = self
            .batch_atlas
            .as_ref()
            .filter(|atlas| atlas.image == image)?;
        Some(atlas.key.clone())
    }

    pub(super) fn retain_source_atlas(&mut self, key: &Rc<()>) -> Option<ImageId> {
        let atlas = self
            .batch_atlas
            .as_mut()
            .filter(|atlas| Rc::ptr_eq(&atlas.key, key))?;
        atlas.used = true;
        // The cached instance buffer refers to tiles the collector did not
        // look up on this frame. Keep them intact through overlay painting.
        atlas.pinned = true;
        Some(atlas.image)
    }

    pub(super) fn source_atlas(
        &self,
        image: ImageId,
    ) -> Option<(&wgpu::Texture, &OnceCell<wgpu::BindGroup>)> {
        let atlas = self
            .batch_atlas
            .as_ref()
            .filter(|atlas| atlas.image == image)?;
        Some((&atlas.texture, &atlas.compositor_binding))
    }

    pub(crate) fn draw_icon(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        image: &ImageAsset,
        bounds: Rect,
        scale: f32,
        enabled: bool,
        tint: Option<xrack_painter::Color>,
    ) -> Result<(), String> {
        canvas.save();
        if !enabled && tint.is_none() {
            canvas.set_global_alpha(0.45);
        }
        let result = self.draw(
            canvas,
            image,
            bounds,
            scale,
            ImagePresentation::whole(image.size(), ImageFit::Contain),
            tint.map_or(Colorize::Original, Colorize::Solid),
        );
        canvas.restore();
        result
    }

    pub(crate) fn begin_frame(&mut self) {
        self.tiles.begin_frame(self.image_frame);
        self.image_frame = self.image_frame.wrapping_add(1);
        for bitmap in self.canvas_bitmaps.values_mut() {
            bitmap.used = false;
        }
        if let Some(atlas) = &mut self.coverage_atlas {
            atlas.begin_frame();
        }
        if let Some(atlas) = &mut self.batch_atlas {
            atlas.frame = atlas.frame.wrapping_add(1);
            atlas.retired = None;
            atlas.used = false;
            atlas.pinned = false;
        }
        for texture in self.video.values_mut() {
            texture.used = false;
        }
        for texture in self.textures.values_mut() {
            texture.used = false;
            if let Some(gradient) = &mut texture.gradient {
                gradient.used = false;
            }
        }
    }

    pub(crate) fn end_frame(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        self.canvas_bitmaps.retain(|_, bitmap| {
            if !bitmap.used {
                canvas.delete_image(bitmap.image);
            }
            bitmap.used
        });
        if let Some(atlas) = self.coverage_atlas.take_if(CoverageAtlas::idle) {
            canvas.delete_image(atlas.image);
        }
        // A failed display-list recording can leave pending writes in the page.
        if let Some(atlas) = self
            .batch_atlas
            .take_if(|atlas| !atlas.used || !atlas.uploads.is_empty())
        {
            canvas.delete_image(atlas.image);
        }
        self.video.retain(|_, texture| {
            if !texture.used {
                canvas.delete_image(texture.id);
            }
            texture.used
        });
        const RECENT_FRAMES: u64 = 24;
        const RECENT_BYTES: u64 = 32 * 1024 * 1024;
        let mut recent = Vec::new();
        let mut recent_bytes = 0;
        self.textures.retain(|&key, texture| {
            if let Some(gradient) = texture.gradient.take_if(|gradient| !gradient.used) {
                canvas.delete_image(gradient.id);
            }
            if texture.used {
                return true;
            }
            let age = self.image_frame.wrapping_sub(texture.last_frame);
            // Immutable sprite-sheet regions are reused when a HUD card
            // returns. Keep small crops under the same aggregate byte cap.
            let sprite = matches!(key.raster.identity, ImageIdentity::Embedded(_))
                && key.region.is_some()
                && !key.alpha_mask
                && key.repeat == [false; 2]
                && texture.size.iter().all(|&n| n <= 512);
            if key.keep_recent && age <= RECENT_FRAMES || sprite && age <= 240 {
                let [width, height] = texture.size.map(u64::from);
                let bytes = width * height * 4;
                recent.push((key, age, bytes));
                recent_bytes += bytes;
                return true;
            }
            canvas.delete_image(texture.id);
            false
        });
        if recent_bytes > RECENT_BYTES {
            recent.sort_unstable_by_key(|(_, age, _)| std::cmp::Reverse(*age));
            for (key, _, bytes) in recent {
                if let Some(texture) = self.textures.remove(&key) {
                    canvas.delete_image(texture.id);
                    recent_bytes -= bytes;
                    if recent_bytes <= RECENT_BYTES {
                        break;
                    }
                }
            }
        }
    }

    pub(crate) fn draw_video(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        key: usize,
        frame: &MediaFrame,
        bounds: Rect,
        presentation: ImagePresentation,
    ) -> Result<(), String> {
        let placement = presentation.placement(bounds);
        if placement.visible.width <= 0.0 || placement.visible.height <= 0.0 {
            return Ok(());
        }
        let [width, height] = frame.size();
        let pixels = ImageSource::Rgba(imgref::Img::new(
            frame.rgba().as_rgba(),
            width as usize,
            height as usize,
        ));
        if self
            .video
            .get(&key)
            .is_some_and(|texture| texture.frame.size() != frame.size())
            && let Some(texture) = self.video.remove(&key)
        {
            canvas.delete_image(texture.id);
        }
        let texture = match self.video.entry(key) {
            Entry::Occupied(entry) => {
                let texture = entry.into_mut();
                if &texture.frame != frame {
                    canvas
                        .update_image(texture.id, pixels, 0, 0)
                        .map_err(|error| error.to_string())?;
                    texture.frame = frame.clone();
                }
                texture
            }
            Entry::Vacant(entry) => entry.insert(VideoTexture {
                id: canvas
                    .create_image(pixels, ImageFlags::empty())
                    .map_err(|error| error.to_string())?,
                frame: frame.clone(),
                used: true,
            }),
        };
        texture.used = true;
        let paint = Colorize::Original.paint(texture.id, placement.pattern);
        fill(canvas, placement.visible, &paint);
        Ok(())
    }

    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        image: &ImageAsset,
        bounds: Rect,
        scale: f32,
        presentation: ImagePresentation,
        colorize: Colorize<'_>,
    ) -> Result<(), String> {
        let image = image.frame(0);
        let Some(ImagePixels {
            identity,
            format,
            bytes,
            size: source,
            edges,
        }) = image.pixels()
        else {
            return Ok(());
        };
        // A sprite always presents a whole animation frame, independent of any image border metadata.
        let edges = if presentation.sprite { None } else { edges };
        if edges.is_some_and(|edges| !edges.fits(source)) {
            return Err(xrack_runtime::InvalidNineSlice.to_string());
        }
        let clip = presentation.region;
        if clip.width == 0 || clip.height == 0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
            return Ok(());
        }
        let placement = presentation.placement(bounds);
        if edges.is_none() && (placement.visible.width <= 0.0 || placement.visible.height <= 0.0) {
            return Ok(());
        }
        let shared_sprite_atlas = sprite_shares_atlas(presentation, source)
            && format != ImageFormat::Svg
            && !colorize.uses_alpha();
        let region = (clip != ImageRegion::full(source) && !shared_sprite_atlas).then_some([
            clip.x,
            clip.y,
            clip.width,
            clip.height,
        ]);
        let nearest = presentation.rendering == ImageRendering::Pixelated;
        let raster_size = match format {
            ImageFormat::Png | ImageFormat::Rgba8 => source,
            ImageFormat::Svg => {
                // Nine-slice SVGs keep their source density across resizes. The
                // rest rasterize just the selected region at the pattern scale.
                let (size, scale) = if nearest {
                    (clip.logical_size(), 1.0)
                } else if edges.is_some() {
                    (clip.logical_size(), scale.max(1.0))
                } else {
                    (
                        Size::new(placement.pattern.width, placement.pattern.height),
                        scale,
                    )
                };
                let raster_scale =
                    scale.min(MAX_IMAGE_DIMENSION as f32 / size.width.max(size.height));
                [size.width, size.height].map(|n| {
                    (n * raster_scale)
                        .ceil()
                        .clamp(1.0, MAX_IMAGE_DIMENSION as f32) as u32
                })
            }
        };
        let is_bitmap = format != ImageFormat::Svg;
        let key = Key {
            raster: RasterKey {
                identity,
                len: bytes.len(),
                format,
                size: raster_size,
                svg_region: if is_bitmap { None } else { region },
            },
            region: if is_bitmap { region } else { None },
            repeat: placement.repeat,
            nearest,
            premultiply_alpha: presentation.premultiply_alpha,
            alpha_mask: colorize.uses_alpha(),
            keep_recent: image.keeps_recent_texture()
                && !colorize.uses_alpha()
                && edges.is_none()
                && region.is_none()
                && placement.repeat == [false; 2],
        };
        let mut scratch = None;
        if let Some(edges) = edges {
            let edges = clip.clipped_edges(source, edges);
            let grid_size = if is_bitmap { clip.size() } else { raster_size };
            for patch in
                nine_slice::patches(bounds, clip.size(), grid_size, edges, presentation.modes)
            {
                let [x, y, width, height] = patch.source;
                let region = if is_bitmap {
                    [clip.x + x, clip.y + y, width, height]
                } else {
                    patch.source
                };
                let key = Key {
                    region: Some(region),
                    repeat: patch.repeat,
                    ..key
                };
                let texture = self.texture(canvas, key, bytes, &mut scratch, source, colorize)?;
                let mut paint = colorize.paint(
                    texture,
                    Rect::new(
                        patch.destination.x,
                        patch.destination.y,
                        patch.tile.width,
                        patch.tile.height,
                    ),
                );
                // Independent anti-aliased edges would blend at shared cuts.
                paint.set_anti_alias(false);
                let visible = presentation.clip_visible(patch.destination);
                if visible.width > 0.0 && visible.height > 0.0 {
                    fill(canvas, visible, &paint);
                }
            }
        } else {
            // Only a full scalable SVG has the size sequence supplied by its owner.
            if format == ImageFormat::Svg
                && !nearest
                && region.is_none()
                && !self.textures.contains_key(&key)
                && let Some(frame) = xrack_assets::prepared_svg(identity, raster_size, scale)
            {
                scratch = Some(Raster {
                    size: frame.size,
                    rgba: frame.rgba.clone(),
                });
            }
            let texture = self.texture(canvas, key, bytes, &mut scratch, source, colorize)?;
            let pattern = if shared_sprite_atlas {
                atlas_pattern(placement.pattern, clip, source)
            } else {
                placement.pattern
            };
            let paint = colorize
                .paint(texture, pattern)
                .with_anti_alias(presentation.antialiasing);
            if let Colorize::MaskLayer(_, opacity) = colorize {
                let bounds = placement.visible;
                let mut path = Path::new();
                let cut = self.textures.get(&key).map_or(0, |t| t.mask_cut);
                let [w, h] = raster_size;
                let [sx, b, c, sy, _, _] = canvas.transform().0;
                if cut > 0
                    // Intersecting the full image with itself can change the
                    // last bits of the extent. Only admit sub-texel drift.
                    && bounds.x == pattern.x
                    && bounds.y == pattern.y
                    && (bounds.width - pattern.width).abs() * sx <= 0.25
                    && (bounds.height - pattern.height).abs() * sy <= 0.25
                    && !nearest
                    && placement.repeat == [false; 2]
                    && b == 0.
                    && c == 0.
                    && (sx * pattern.width - w as f32).abs() <= 1.001
                    && (sy * pattern.height - h as f32).abs() <= 1.001
                {
                    // Geometry only. Preserve the original image transform, filtering
                    // and outer scissor, leaving at least a texel plus the AA fringe.
                    let dx = pattern.width * cut as f32 / w as f32;
                    let dy = pattern.height * cut as f32 / h as f32;
                    let (l, t) = (bounds.x, bounds.y);
                    let (r, bottom) = (l + bounds.width, t + bounds.height);
                    path.move_to(l, t + dy);
                    path.line_to(l, bottom - dy);
                    path.line_to(l + dx, bottom);
                    path.line_to(r - dx, bottom);
                    path.line_to(r, bottom - dy);
                    path.line_to(r, t + dy);
                    path.line_to(r - dx, t);
                    path.line_to(l + dx, t);
                    path.close();
                    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if *TRACE
                        .get_or_init(|| std::env::var("XRACK_VIEWPORT_TRACE").as_deref() == Ok("1"))
                    {
                        eprintln!("mask width={w} height={h} skipped={}", 2 * cut * cut);
                    }
                } else {
                    path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
                }
                canvas.fill_mask_layer(&path, &paint, opacity);
            } else {
                fill_sprite(canvas, placement, &paint, presentation.flip);
            }
        }
        Ok(())
    }

    /// Prepare a straight-RGBA image for a quad batch. Small linear-sampled
    /// PNGs can share a texture even when they come from different sources.
    pub(super) fn batch_quad(
        &mut self,
        device: &wgpu::Device,
        canvas: &mut Canvas<WGPURenderer>,
        image: ImageQuad<'_>,
    ) -> Result<Option<(ImageId, Quad)>, String> {
        let frame = image.asset.frame(0);
        let Some((key, bytes, placement)) = batch_source(&frame, image.bounds, image.presentation)
        else {
            return Ok(None);
        };
        let transform = image.transform;
        let clip = image.clip;
        let pattern = placement.pattern;
        let size = key.raster.size;
        let mut decoded = None;
        let rect = match image.coverage {
            QuadBounds::Aligned(clip) => {
                let visible = placement.visible;
                let rect = clip.map_or(visible, |clip| visible.intersect(clip));
                if !quad_edges_are_pixel_aligned(rect, transform) {
                    return Ok(None);
                }
                rect
            }
            QuadBounds::Snapped(rect) => rect,
            QuadBounds::Antialiased {
                clip: leaf_clip,
                dpi,
                opacity,
            } => {
                let coverage = if image.rounded_clip.is_some() {
                    image.rounded_coverage(placement)
                } else {
                    Coverage::new(
                        transform,
                        placement.visible,
                        leaf_clip,
                        pattern,
                        clip,
                        dpi,
                        opacity,
                    )
                };
                let Some(coverage) = coverage.filter(Coverage::fits_atlas_tile) else {
                    return Ok(None);
                };
                let Some((_, source)) =
                    self.batch_atlas_tile(device, canvas, key, bytes, &mut decoded)?
                else {
                    return Ok(None);
                };
                if self.coverage_atlas.is_none() {
                    self.coverage_atlas = CoverageAtlas::new(device, canvas);
                }
                return Ok(self.coverage_atlas.as_mut().and_then(|atlas| {
                    atlas
                        .push(canvas, coverage, source, size, BATCH_ATLAS_SIZE)
                        .map(|quad| (atlas.image, quad))
                }));
            }
        };
        // Keep sampling in the uncut pattern after adjusting the quad's
        // coverage for clipping and antialiasing.
        if rect != rect.intersect(clip) || rect.width <= 0.0 || rect.height <= 0.0 {
            return Ok(None);
        }

        let mut quad = Quad {
            x0: rect.x,
            y0: rect.y,
            x1: rect.x + rect.width,
            y1: rect.y + rect.height,
            s0: (rect.x - pattern.x) / pattern.width,
            t0: (rect.y - pattern.y) / pattern.height,
            s1: (rect.x + rect.width - pattern.x) / pattern.width,
            t1: (rect.y + rect.height - pattern.y) / pattern.height,
        };
        if image.presentation.sprite {
            let region = image.presentation.region;
            let [flip_x, flip_y] = image.presentation.flip;
            let axis = |t: f32, flipped: bool, start: u32, len: u32, full: u32| {
                let t = if flipped { 1.0 - t } else { t };
                (start as f32 + t * len as f32) / full as f32
            };
            quad.s0 = axis(quad.s0, flip_x, region.x, region.width, size[0]);
            quad.s1 = axis(quad.s1, flip_x, region.x, region.width, size[0]);
            quad.t0 = axis(quad.t0, flip_y, region.y, region.height, size[1]);
            quad.t1 = axis(quad.t1, flip_y, region.y, region.height, size[1]);
        }
        if let Some((image, [x, y])) =
            self.batch_atlas_tile(device, canvas, key, bytes, &mut decoded)?
        {
            let horizontal = |u: f32| (x as f32 + u * size[0] as f32) / BATCH_ATLAS_SIZE as f32;
            let vertical = |v: f32| (y as f32 + v * size[1] as f32) / BATCH_ATLAS_SIZE as f32;
            quad.s0 = horizontal(quad.s0);
            quad.s1 = horizontal(quad.s1);
            quad.t0 = vertical(quad.t0);
            quad.t1 = vertical(quad.t1);
            return Ok(Some((image, quad)));
        }
        let texture = self.texture(canvas, key, bytes, &mut decoded, size, Colorize::Original)?;
        Ok(Some((texture, quad)))
    }

    pub(super) fn batch_rounded_image(
        &mut self,
        device: &wgpu::Device,
        canvas: &mut Canvas<WGPURenderer>,
        image: ImageQuad<'_>,
    ) -> Result<Option<(ImageId, RoundedImageTile)>, String> {
        self.batch_quad(device, canvas, image)
    }

    fn batch_atlas_tile(
        &mut self,
        device: &wgpu::Device,
        canvas: &mut Canvas<WGPURenderer>,
        key: Key,
        bytes: &[u8],
        decoded: &mut Option<Raster>,
    ) -> Result<Option<(ImageId, [usize; 2])>, String> {
        let size = key.raster.size;
        if key.keep_recent
            || key.nearest
            || !size
                .into_iter()
                .all(|n| (1..=BATCH_TILE_LIMIT).contains(&n))
        {
            return Ok(None);
        }
        let format = key.raster.format;
        let key = BatchTile::Raster(key.raster);
        let atlas = self.batch_atlas(device, canvas)?;
        if let Some(tile) = atlas.lookup(key) {
            return Ok(Some((atlas.image, tile)));
        }
        let Some((tile, replaced)) = atlas.reserve(size) else {
            return Ok(None);
        };
        let rgba = if format == ImageFormat::Rgba8 {
            rgba8_pixels(bytes, size)?
        } else {
            let raster = decoded.insert(decode_png(bytes)?);
            if raster.size != size {
                return Ok(None);
            }
            &raster.rgba
        };
        let [width, height] = size.map(|n| n as usize);
        // A one-texel gutter reproduces the edge clamp of the original texture.
        let pixels = rgba.as_rgba();
        let mut padded = Vec::with_capacity((width + 2) * (height + 2));
        for row in 0..height + 2 {
            let from = row.saturating_sub(1).min(height - 1) * width;
            padded.push(pixels[from]);
            padded.extend_from_slice(&pixels[from..from + width]);
            padded.push(pixels[from + width - 1]);
        }
        atlas.store(key, tile, replaced, padded);
        Ok(Some((atlas.image, tile)))
    }

    pub(super) fn batch_solid_quad(
        &mut self,
        device: &wgpu::Device,
        canvas: &mut Canvas<WGPURenderer>,
        bounds: Rect,
        tint: UiColor,
    ) -> Result<Option<(ImageId, Quad)>, String> {
        let atlas = self.batch_atlas(device, canvas)?;
        let key = BatchTile::Solid(tint);
        let [x, y] = if let Some(tile) = atlas.lookup(key) {
            tile
        } else {
            let Some((tile, replaced)) = atlas.reserve(key.size()) else {
                return Ok(None);
            };
            let [r, g, b, a] = tint.0.to_be_bytes();
            atlas.store(key, tile, replaced, vec![RGBA8::new(r, g, b, a); 9]);
            tile
        };
        // Sample the same texel at all four corners, with the usual atlas
        // gutters isolating its color from the neighbouring PNGs.
        let s = (x as f32 + 0.5) / BATCH_ATLAS_SIZE as f32;
        let t = (y as f32 + 0.5) / BATCH_ATLAS_SIZE as f32;
        Ok(Some((
            atlas.image,
            Quad {
                x0: bounds.x,
                y0: bounds.y,
                x1: bounds.x + bounds.width,
                y1: bounds.y + bounds.height,
                s0: s,
                t0: t,
                s1: s,
                t1: t,
            },
        )))
    }

    fn batch_atlas(
        &mut self,
        device: &wgpu::Device,
        canvas: &mut Canvas<WGPURenderer>,
    ) -> Result<&mut BatchAtlas, String> {
        Ok(match &mut self.batch_atlas {
            Some(atlas) => atlas,
            slot => {
                // The coverage pass runs before the canvas command buffer.
                // A native texture's updates are queued before both passes.
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("XRack source image atlas"),
                    size: wgpu::Extent3d {
                        width: BATCH_ATLAS_SIZE as u32,
                        height: BATCH_ATLAS_SIZE as u32,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let image = canvas
                    .create_image_from_native_texture(
                        texture.clone(),
                        ImageInfo::new(
                            ImageFlags::empty(),
                            BATCH_ATLAS_SIZE,
                            BATCH_ATLAS_SIZE,
                            PixelFormat::Rgba8,
                        ),
                    )
                    .map_err(|error| format!("image atlas allocation failed: {error}"))?;
                slot.insert(BatchAtlas {
                    image,
                    texture,
                    compositor_binding: OnceCell::new(),
                    packing: PackingAtlas::new(BATCH_ATLAS_SIZE, BATCH_ATLAS_SIZE),
                    tiles: HashMap::new(),
                    slots: Vec::new(),
                    retired: None,
                    uploads: Vec::new(),
                    frame: 0,
                    used: false,
                    key: Rc::new(()),
                    pinned: false,
                })
            }
        })
    }

    /// Upload adjacent tiles as one strip before submitting their first draw.
    pub(super) fn flush_batch_uploads(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
    ) -> Result<(), String> {
        let Some(atlas) = &mut self.batch_atlas else {
            return Ok(());
        };
        let mut remaining = atlas.uploads.as_slice();
        let mut packed = Vec::new();
        while let Some((first, tail)) = remaining.split_first() {
            let mut count = 1;
            let mut width = first.width;
            for next in tail {
                if next.y != first.y || next.height != first.height || next.x != first.x + width {
                    break;
                }
                width += next.width;
                count += 1;
            }
            let (run, rest) = remaining.split_at(count);
            let pixels = if count == 1 {
                first.pixels.as_slice()
            } else {
                packed.clear();
                packed.reserve(width * first.height);
                for row in 0..first.height {
                    for tile in run {
                        let start = row * tile.width;
                        packed.extend_from_slice(&tile.pixels[start..start + tile.width]);
                    }
                }
                packed.as_slice()
            };
            canvas
                .update_image(
                    atlas.image,
                    ImageSource::Rgba(imgref::Img::new(pixels, width, first.height)),
                    first.x,
                    first.y,
                )
                .map_err(|error| format!("image atlas upload failed: {error}"))?;
            xrack_runtime::update_profile::texture_upload(pixels.len() * 4);
            remaining = rest;
        }
        atlas.uploads.clear();
        Ok(())
    }

    pub(super) fn encode_coverage(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<wgpu::CommandBuffer> {
        self.prepare_coverage()
            .map(|draw| draw.encode(device, queue))
    }

    pub(crate) fn prepare_coverage(&mut self) -> Option<image_coverage::CoverageDraw> {
        let source = self.batch_atlas.as_ref()?;
        self.coverage_atlas
            .as_mut()?
            .prepare(&source.texture, &source.key)
    }

    pub(crate) fn canvas_bitmap_texture(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        pixels: Arc<xrack_runtime::scene3d::MeshImage>,
        region: ImageRegion,
        flags: ImageFlags,
    ) -> Result<ImageId, String> {
        let key = (Arc::as_ptr(&pixels) as usize, region, flags.bits());
        let cached = match self.canvas_bitmaps.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let [width, height] = pixels.size();
                let data =
                    imgref::Img::new(pixels.rgba().as_rgba(), width as usize, height as usize);
                let clipped = data.sub_image(
                    region.x as usize,
                    region.y as usize,
                    region.width as usize,
                    region.height as usize,
                );
                // Hardware linear filtering interpolates stored channels.
                // Associate RGB with alpha before filtering, including
                // colors carried by completely transparent source texels.
                let associate = !flags.intersects(ImageFlags::NEAREST | ImageFlags::PREMULTIPLIED);
                let packed;
                let clipped = if associate && clipped.pixels().any(|pixel| pixel.a != 255) {
                    packed = clipped.pixels().map(premultiply_rgba8).collect::<Vec<_>>();
                    imgref::Img::new(packed.as_slice(), clipped.width(), clipped.height())
                } else if clipped.stride() == clipped.width() {
                    clipped
                } else {
                    packed = clipped.pixels().collect::<Vec<_>>();
                    imgref::Img::new(packed.as_slice(), clipped.width(), clipped.height())
                };
                let mut flags = flags;
                if associate {
                    flags.insert(ImageFlags::PREMULTIPLIED);
                }
                let image = canvas
                    .create_image(clipped, flags)
                    .map_err(|error| error.to_string())?;
                entry.insert(CanvasBitmapTexture {
                    _pixels: pixels,
                    image,
                    used: true,
                })
            }
        };
        cached.used = true;
        Ok(cached.image)
    }

    pub(crate) fn draw_canvas_bitmap(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        pixels: Arc<xrack_runtime::scene3d::MeshImage>,
        bounds: Rect,
        presentation: ImagePresentation,
        texture_limit: u32,
        target: Rect,
    ) -> Result<(), String> {
        let region = presentation.region;
        let placement = presentation.placement(bounds);
        if region.width == 0
            || region.height == 0
            || placement.visible.width <= 0.0
            || placement.visible.height <= 0.0
        {
            return Ok(());
        }
        let mut flags = ImageFlags::empty();
        flags.set(
            ImageFlags::NEAREST,
            presentation.rendering == ImageRendering::Pixelated,
        );
        if region.size().into_iter().any(|edge| edge > texture_limit) {
            return self.draw_tiled_canvas_bitmap(
                canvas,
                pixels,
                CanvasBitmapPlacement {
                    region,
                    placement,
                    flags,
                    antialiasing: presentation.antialiasing,
                },
                texture_limit,
                target,
            );
        }
        flags.set(ImageFlags::REPEAT_X, placement.repeat[0]);
        flags.set(ImageFlags::REPEAT_Y, placement.repeat[1]);
        let image = self.canvas_bitmap_texture(canvas, pixels, region, flags)?;
        let paint = Colorize::Original
            .paint(image, placement.pattern)
            .with_anti_alias(presentation.antialiasing);
        fill(canvas, placement.visible, &paint);
        Ok(())
    }

    fn draw_tiled_canvas_bitmap(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        pixels: Arc<xrack_runtime::scene3d::MeshImage>,
        bitmap: CanvasBitmapPlacement,
        texture_limit: u32,
        target: Rect,
    ) -> Result<(), String> {
        let CanvasBitmapPlacement {
            region,
            placement,
            flags,
            antialiasing,
        } = bitmap;
        // Reserve a neighboring texel on each side of a tile. The hardware
        // sampler then sees the same neighbors as it would in a whole texture.
        let step = texture_limit.min(4096).saturating_sub(2);
        if step == 0 {
            return Err("Canvas image tile cannot fit the device texture limit".into());
        }
        let source_bounds = canvas_source_bounds(canvas, target);
        let visible = placement.visible.intersect(source_bounds);
        if visible.width <= 0.0 || visible.height <= 0.0 {
            return Ok(());
        }
        let pattern = placement.pattern;
        let sx = f64::from(pattern.width) / f64::from(region.width);
        let sy = f64::from(pattern.height) / f64::from(region.height);
        if sx <= 0.0 || sy <= 0.0 || !sx.is_finite() || !sy.is_finite() {
            return Ok(());
        }
        let first = |position: f32, origin: f32, scale: f64| {
            ((f64::from(position) - f64::from(origin)) / scale).floor() as u32
        };
        let end = |position: f32, origin: f32, scale: f64, extent: u32| {
            (((f64::from(position) - f64::from(origin)) / scale).ceil() as u32).min(extent)
        };
        let x0 = first(visible.x, pattern.x, sx);
        let y0 = first(visible.y, pattern.y, sy);
        let x1 = end(visible.x + visible.width, pattern.x, sx, region.width);
        let y1 = end(visible.y + visible.height, pattern.y, sy, region.height);
        let map_x = |x: u32| (f64::from(pattern.x) + f64::from(x) * sx) as f32;
        let map_y = |y: u32| (f64::from(pattern.y) + f64::from(y) * sy) as f32;

        // Choose tiles from the visible source rather than a fixed origin.
        // Common transformed views fit one upload and keep the outer shape's AA.
        let single_tile = x1.saturating_sub(x0) <= step && y1.saturating_sub(y0) <= step;
        for y in (y0..y1).step_by(step as usize) {
            let bottom_tile = (y + step).min(y1);
            for x in (x0..x1).step_by(step as usize) {
                let right_tile = (x + step).min(x1);
                let upload_x = x.saturating_sub(1);
                let upload_y = y.saturating_sub(1);
                let upload = ImageRegion {
                    x: region.x + upload_x,
                    y: region.y + upload_y,
                    width: (right_tile + 1).min(region.width) - upload_x,
                    height: (bottom_tile + 1).min(region.height) - upload_y,
                };
                let image = self.canvas_bitmap_texture(canvas, pixels.clone(), upload, flags)?;
                let sample = Rect::new(
                    map_x(upload_x),
                    map_y(upload_y),
                    (f64::from(upload.width) * sx) as f32,
                    (f64::from(upload.height) * sy) as f32,
                );
                let tile = Rect::new(
                    map_x(x),
                    map_y(y),
                    map_x(right_tile) - map_x(x),
                    map_y(bottom_tile) - map_y(y),
                )
                .intersect(visible);
                let paint = Colorize::Original
                    .paint(image, sample)
                    .with_anti_alias(antialiasing && single_tile);
                fill(canvas, tile, &paint);
            }
        }
        Ok(())
    }

    /// Prepare the source texels needed by the active viewport. This handles
    /// both oversized bitmaps and nearest sampling at extreme magnification.
    pub(crate) fn canvas_pattern_window(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        pixels: Arc<xrack_runtime::scene3d::MeshImage>,
        pattern: CanvasPattern,
        view: Rect,
        limit: u32,
    ) -> Result<Option<Paint>, String> {
        let CanvasPattern {
            origin,
            unit,
            repeat,
            nearest,
        } = pattern;
        let magnified = pattern.magnified(view);
        if repeat == [true; 2] && !magnified.contains(&true) {
            let source = Arc::downgrade(&pixels);
            if !self
                .canvas_pattern_tile
                .as_ref()
                .is_some_and(|entry| entry.source.ptr_eq(&source))
            {
                self.canvas_pattern_tile = Some(CanvasPatternTile {
                    source,
                    tile: exact_repeating_tile(&pixels),
                });
            }
            if let Some(tile) = self
                .canvas_pattern_tile
                .as_ref()
                .and_then(|entry| entry.tile.clone())
            {
                let size = tile.size();
                let mut flags = ImageFlags::REPEAT_X | ImageFlags::REPEAT_Y;
                flags.set(ImageFlags::NEAREST, nearest);
                let texture =
                    self.canvas_bitmap_texture(canvas, tile, ImageRegion::full(size), flags)?;
                return Ok(Some(Paint::image(
                    texture,
                    origin[0] as f32,
                    origin[1] as f32,
                    (f64::from(size[0]) * unit) as f32,
                    (f64::from(size[1]) * unit) as f32,
                    0.0,
                    1.0,
                )));
            }
        }
        let size = pixels.size();
        let view = pattern.clip(size, view);
        if view.width <= 0.0 || view.height <= 0.0 {
            return Ok(None);
        }
        let views = [[view.x, view.width], [view.y, view.height]];
        let axes = [0, 1].map(|axis| {
            CanvasPatternAxis::window(
                pattern,
                axis,
                size[axis],
                views[axis].map(f64::from),
                magnified[axis],
                limit,
            )
        });
        let span = axes.each_ref().map(|axis| axis.count);
        if span.iter().any(|&span| !span.is_finite() || span < 1.0) {
            return Ok(None);
        }
        let limit = f64::from(limit);
        let scale = 1.0_f64
            .min(limit / span[0])
            .min(limit / span[1])
            .min((crate::MAX_RENDER_PIXELS as f64 / (span[0] * span[1])).sqrt());
        let size = axes.each_ref().map(|axis| {
            let count = if axis.magnified {
                axis.count
            } else {
                axis.count * scale
            };
            count.floor().max(1.0) as u32
        });
        let map = |pixel: [u32; 2]| {
            [0, 1].map(|index| {
                let axis = &axes[index];
                (f64::from(pixel[index]) + 0.5)
                    .mul_add(axis.count / f64::from(size[index]), axis.first)
            })
        };
        let Some(sampled) =
            sample_canvas_pattern(&pixels, size, repeat, nearest, |point| Some(map(point)))
        else {
            return Err("cannot allocate Canvas pattern window".into());
        };
        let sampled = sampled
            .into_iter()
            .flat_map(|p| [p.r, p.g, p.b, p.a])
            .collect();
        let pixel_data = xrack_runtime::TextureData2D::from_rgba8(
            i64::from(size[0]),
            i64::from(size[1]),
            sampled,
        );
        let Some(image) = pixel_data.pixel_image() else {
            return Err("invalid Canvas pattern window".into());
        };
        let mut flags = ImageFlags::empty();
        flags.set(ImageFlags::NEAREST, nearest);
        flags.set(ImageFlags::PREMULTIPLIED, !nearest);
        flags.set(ImageFlags::REPEAT_X, axes[0].repeat);
        flags.set(ImageFlags::REPEAT_Y, axes[1].repeat);
        let texture = self.canvas_bitmap_texture(canvas, image, ImageRegion::full(size), flags)?;
        Ok(Some(Paint::image(
            texture,
            axes[0].position as f32,
            axes[1].position as f32,
            axes[0].extent as f32,
            axes[1].extent as f32,
            0.0,
            1.0,
        )))
    }

    pub(crate) fn device_pattern_paint(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        pixels: &xrack_runtime::scene3d::MeshImage,
        pattern: &DevicePattern,
        bounds: Rect,
        limit: u32,
    ) -> Result<Option<(Paint, ImageId)>, String> {
        let Some(raster) = DevicePaintRaster::new(bounds, limit)? else {
            return Ok(None);
        };
        let source_size = pixels.size();
        let rgba =
            sample_canvas_pattern(pixels, raster.size, pattern.repeat, pattern.nearest, |at| {
                pattern.source_at(raster.pixel_center(at), source_size)
            })
            .ok_or("cannot allocate Canvas device pattern")?;
        raster.upload(canvas, &rgba, !pattern.nearest).map(Some)
    }

    pub(crate) fn canvas_pattern(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        image: &ImageAsset,
        repeat: [bool; 2],
        nearest: bool,
    ) -> Result<Option<ImageId>, String> {
        let frame = image.frame(0);
        let Some(ImagePixels {
            identity,
            format,
            bytes,
            size,
            ..
        }) = frame.pixels()
        else {
            return Ok(None);
        };
        let key = Key {
            raster: RasterKey {
                identity,
                len: bytes.len(),
                format,
                size,
                svg_region: None,
            },
            region: None,
            repeat,
            nearest,
            premultiply_alpha: !nearest,
            alpha_mask: false,
            keep_recent: false,
        };
        self.texture(canvas, key, bytes, &mut None, size, Colorize::Original)
            .map(Some)
    }

    fn texture(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        key: Key,
        bytes: &[u8],
        scratch: &mut Option<Raster>,
        source: [u32; 2],
        colorize: Colorize<'_>,
    ) -> Result<ImageId, String> {
        let texture = match self.textures.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let RasterKey {
                    format,
                    size,
                    svg_region,
                    ..
                } = key.raster;
                let ([width, height], rgba) = if format == ImageFormat::Rgba8 {
                    (size, rgba8_pixels(bytes, size)?)
                } else {
                    let raster = if format == ImageFormat::Png && key.region.is_some() {
                        self.atlases.raster(key.raster, bytes, scratch)?
                    } else {
                        match scratch {
                            Some(raster) => raster,
                            empty => empty.insert(if format == ImageFormat::Png {
                                decode_png(bytes)?
                            } else {
                                rasterize_svg_region(bytes, size, svg_region)?
                            }),
                        }
                    };
                    (raster.size, raster.rgba.as_slice())
                };
                let mut pixels = imgref::Img::new(rgba.as_rgba(), width as usize, height as usize);
                if let Some([x, y, w, h]) = key.region {
                    if x.saturating_add(w) > width || y.saturating_add(h) > height {
                        return Err("image clip is outside the decoded raster".into());
                    }
                    pixels = pixels.sub_image(x as usize, y as usize, w as usize, h as usize);
                }
                let size = [pixels.width() as u32, pixels.height() as u32];
                let mut flags = key.sampling();
                let associate =
                    !key.alpha_mask && format != ImageFormat::Svg && key.premultiply_alpha;
                flags.set(
                    ImageFlags::PREMULTIPLIED,
                    associate || !key.alpha_mask && format == ImageFormat::Svg,
                );
                let alpha;
                let packed;
                let mut mask_cut = 0;
                let image = if key.alpha_mask {
                    // Gray8 samples as (a, a, a, a) in the painter's image shader.
                    alpha = pixels
                        .pixels()
                        .map(|pixel| Gray(pixel.a))
                        .collect::<Vec<_>>();
                    static CROP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if format == ImageFormat::Svg
                        && key.region.is_none()
                        && size[0].min(size[1]) >= 128
                        && *CROP.get_or_init(|| {
                            std::env::var_os("XRACK_ALPHA_CROP").is_none_or(|v| v != "0")
                        })
                    {
                        mask_cut = transparent_corners(&alpha, size);
                    }
                    ImageSource::Gray(imgref::Img::new(
                        alpha.as_slice(),
                        pixels.width(),
                        pixels.height(),
                    ))
                } else {
                    if associate && pixels.pixels().any(|pixel| pixel.a != 255) {
                        packed = pixels.pixels().map(premultiply_rgba8).collect::<Vec<_>>();
                        pixels =
                            imgref::Img::new(packed.as_slice(), pixels.width(), pixels.height());
                    } else if pixels.stride() != pixels.width() {
                        // WGPU's upload reads tightly packed rows.
                        packed = pixels.pixels().collect::<Vec<_>>();
                        pixels =
                            imgref::Img::new(packed.as_slice(), pixels.width(), pixels.height());
                    }
                    ImageSource::Rgba(pixels)
                };
                #[cfg(any(
                    not(all(target_arch = "wasm32", target_os = "unknown")),
                    feature = "web-formats"
                ))]
                let upload_start = (key.keep_recent && xrack_pdf::profile::enabled())
                    .then(xrack_pdf::profile::micros);
                let id = canvas
                    .create_image(image, flags)
                    .map_err(|error| format!("image texture upload failed: {error}"))?;
                let channels = if key.alpha_mask { 1 } else { 4 };
                let bytes = size[0] as usize * size[1] as usize * channels;
                xrack_runtime::update_profile::texture_upload(bytes);
                #[cfg(any(
                    not(all(target_arch = "wasm32", target_os = "unknown")),
                    feature = "web-formats"
                ))]
                if let Some(started) = upload_start {
                    xrack_pdf::profile::record(format_args!(
                        "event=upload start_us={started} end_us={} bytes={bytes}",
                        xrack_pdf::profile::micros(),
                    ));
                }
                entry.insert(Texture {
                    id,
                    size,
                    used: true,
                    last_frame: self.image_frame,
                    gradient: None,
                    mask_cut,
                })
            }
        };
        texture.used = true;
        texture.last_frame = self.image_frame;
        if let Colorize::Gradient(brush) = colorize {
            let gradient = match &mut texture.gradient {
                Some(gradient) => gradient,
                slot => slot.insert(GradientTexture::new(canvas, texture.size, key.sampling())?),
            };
            return Ok(gradient.paint(
                canvas,
                texture.id,
                texture.size,
                key.colorize_geometry(source),
                brush,
            ));
        }
        Ok(texture.id)
    }
}

/// Reduce an oversized, already periodic bitmap without resampling it.
fn exact_repeating_tile(
    pixels: &xrack_runtime::scene3d::MeshImage,
) -> Option<Arc<xrack_runtime::scene3d::MeshImage>> {
    const MAX_TILE_SIDE: usize = 256;
    let [width, height] = pixels.size().map(|side| side as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let rgba = pixels.rgba();
    let stride = width * 4;
    let first = &rgba[..stride];
    let tile_width = (1..=width.min(MAX_TILE_SIDE)).find(|&period| {
        width.is_multiple_of(period) && first[..stride - 4 * period] == first[4 * period..]
    })?;
    let tile_height = (1..=height.min(MAX_TILE_SIDE)).find(|&period| {
        height.is_multiple_of(period)
            && (period == height || rgba[..stride] == rgba[stride * period..stride * (period + 1)])
    })?;
    let tile_bytes = stride * tile_height;
    if rgba[..rgba.len() - tile_bytes] != rgba[tile_bytes..]
        || rgba[..tile_bytes]
            .chunks_exact(stride)
            .any(|row| row[..stride - 4 * tile_width] != row[4 * tile_width..])
    {
        return None;
    }
    let tile = rgba[..tile_bytes]
        .chunks_exact(stride)
        .flat_map(|row| row[..4 * tile_width].iter().copied())
        .collect();
    xrack_runtime::TextureData2D::from_rgba8(tile_width as i64, tile_height as i64, tile)
        .pixel_image()
}

pub(crate) struct DevicePaintRaster {
    origin: [f32; 2],
    pub(crate) size: [u32; 2],
}

impl DevicePaintRaster {
    pub(crate) fn new(bounds: Rect, texture_limit: u32) -> Result<Option<Self>, String> {
        let origin = [bounds.x.floor(), bounds.y.floor()];
        let size = [
            ((bounds.x + bounds.width).ceil() - origin[0]) as u32,
            ((bounds.y + bounds.height).ceil() - origin[1]) as u32,
        ];
        if size.contains(&0) {
            return Ok(None);
        }
        if size[0].max(size[1]) > texture_limit
            || u64::from(size[0]) * u64::from(size[1]) > crate::MAX_RENDER_PIXELS
        {
            return Err("Canvas paint exceeds the device raster budget".into());
        }
        Ok(Some(Self { origin, size }))
    }

    pub(crate) fn pixel_center(&self, [x, y]: [u32; 2]) -> [f64; 2] {
        [
            f64::from(self.origin[0]) + f64::from(x) + 0.5,
            f64::from(self.origin[1]) + f64::from(y) + 0.5,
        ]
    }

    pub(crate) fn upload(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        pixels: &[RGBA8],
        premultiplied: bool,
    ) -> Result<(Paint, ImageId), String> {
        // Every pixel already has its final brush sample.
        let mut flags = ImageFlags::NEAREST;
        flags.set(ImageFlags::PREMULTIPLIED, premultiplied);
        let [width, height] = self.size;
        let image = canvas
            .create_image(
                imgref::Img::new(pixels, width as usize, height as usize),
                flags,
            )
            .map_err(|error| error.to_string())?;
        let [left, top] = self.origin;
        Ok((
            Paint::image(image, left, top, width as f32, height as f32, 0.0, 1.0),
            image,
        ))
    }
}

fn sample_canvas_pattern(
    pixels: &xrack_runtime::scene3d::MeshImage,
    size: [u32; 2],
    repeat: [bool; 2],
    nearest: bool,
    map: impl Fn([u32; 2]) -> Option<[f64; 2]>,
) -> Option<Vec<RGBA8>> {
    let [width, height] = pixels.size();
    let rgba = pixels.rgba().as_rgba();
    let coord = |value: f64, extent: u32, repeat: bool| {
        let extent = f64::from(extent);
        if repeat {
            value.rem_euclid(extent) as usize
        } else {
            value.clamp(0.0, extent - 1.0) as usize
        }
    };
    let sample = |x, y| {
        let x = coord(x, width, repeat[0]);
        let y = coord(y, height, repeat[1]);
        rgba[y * width as usize + x]
    };
    let mut output = Vec::new();
    output
        .try_reserve_exact(size[0] as usize * size[1] as usize)
        .ok()?;
    for y in 0..size[1] {
        for x in 0..size[0] {
            let Some([x, y]) = map([x, y]) else {
                output.push(RGBA8::new(0, 0, 0, 0));
                continue;
            };
            if nearest {
                output.push(sample(x.floor(), y.floor()));
            } else {
                let (x, y) = (x - 0.5, y - 0.5);
                let (left, top) = (x.floor(), y.floor());
                let [a, b, c, d] = [
                    sample(left, top),
                    sample(left + 1.0, top),
                    sample(left, top + 1.0),
                    sample(left + 1.0, top + 1.0),
                ]
                .map(premultiply_rgba8);
                let mix = |a: u8, b: u8, c: u8, d: u8| {
                    let upper = f64::from(a) + (f64::from(b) - f64::from(a)) * (x - left);
                    let lower = f64::from(c) + (f64::from(d) - f64::from(c)) * (x - left);
                    (upper + (lower - upper) * (y - top)).round() as u8
                };
                output.push(RGBA8::new(
                    mix(a.r, b.r, c.r, d.r),
                    mix(a.g, b.g, c.g, d.g),
                    mix(a.b, b.b, c.b, d.b),
                    mix(a.a, b.a, c.a, d.a),
                ));
            }
        }
    }
    Some(output)
}

fn premultiply_rgba8(pixel: RGBA8) -> RGBA8 {
    let alpha = u16::from(pixel.a);
    let channel = |value| ((u16::from(value) * alpha + 127) / 255) as u8;
    RGBA8::new(
        channel(pixel.r),
        channel(pixel.g),
        channel(pixel.b),
        pixel.a,
    )
}

pub(crate) fn canvas_source_bounds(canvas: &Canvas<WGPURenderer>, target: Rect) -> Rect {
    let [a, b, c, d, x, y] = canvas.transform().0.map(f64::from);
    let determinant = a * d - b * c;
    if determinant == 0.0 || !determinant.is_finite() {
        return Rect::default();
    }
    // Canvas samples even under strong minification, below the ordinary
    // layout inverse's determinant threshold.
    let inverse =
        [d, -b, -c, a, c * y - d * x, b * x - a * y].map(|value| (value / determinant) as f32);
    if inverse.iter().any(|value| !value.is_finite()) {
        return Rect::default();
    }
    xrack_layout::Transform2D::<crate::transform::TargetPixels, xrack_layout::LayoutSpace>
        ::from_coefficients(inverse)
        .map_rect(target)
}

pub(crate) fn draw_canvas_image_coverage(
    canvas: &mut Canvas<WGPURenderer>,
    bounds: Rect,
    presentation: ImagePresentation,
) {
    if presentation.region.width == 0 || presentation.region.height == 0 {
        return;
    }
    let visible = presentation.placement(bounds).visible;
    if visible.width > 0.0 && visible.height > 0.0 {
        fill(
            canvas,
            visible,
            &Paint::color(Color::white()).with_anti_alias(presentation.antialiasing),
        );
    }
}

fn fill(canvas: &mut Canvas<WGPURenderer>, bounds: Rect, paint: &Paint) {
    let mut path = Path::new();
    path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
    canvas.fill_path(&path, paint);
}

fn atlas_pattern(pattern: Rect, region: ImageRegion, size: [u32; 2]) -> Rect {
    let sx = pattern.width / region.width as f32;
    let sy = pattern.height / region.height as f32;
    Rect::new(
        pattern.x - region.x as f32 * sx,
        pattern.y - region.y as f32 * sy,
        size[0] as f32 * sx,
        size[1] as f32 * sy,
    )
}

fn fill_sprite(
    canvas: &mut Canvas<WGPURenderer>,
    placement: ImagePlacement,
    paint: &Paint,
    [flip_x, flip_y]: [bool; 2],
) {
    if !flip_x && !flip_y {
        fill(canvas, placement.visible, paint);
        return;
    }
    let image = placement.pattern;
    let mut visible = placement.visible;
    let [shift_x, shift_y] = [
        if flip_x {
            2.0 * image.x + image.width
        } else {
            0.0
        },
        if flip_y {
            2.0 * image.y + image.height
        } else {
            0.0
        },
    ];
    if flip_x {
        visible.x = shift_x - visible.x - visible.width;
    }
    if flip_y {
        visible.y = shift_y - visible.y - visible.height;
    }
    canvas.save();
    canvas.translate(shift_x, shift_y);
    canvas.scale(
        if flip_x { -1.0 } else { 1.0 },
        if flip_y { -1.0 } else { 1.0 },
    );
    fill(canvas, visible, paint);
    canvas.restore();
}

pub(super) fn draw_live_texture(
    canvas: &mut Canvas<WGPURenderer>,
    texture: wgpu::Texture,
    bounds: Rect,
    presentation: ImagePresentation,
    colorize: Colorize<'_>,
) -> Result<(), String> {
    let size = [texture.width(), texture.height()];
    let region = presentation.region;
    if region.width == 0 || region.height == 0 {
        return Ok(());
    }
    let placement = presentation.placement(bounds);
    if placement.visible.width <= 0.0 || placement.visible.height <= 0.0 {
        return Ok(());
    }
    let cropped = region != ImageRegion::full(size);
    // Crop edges must clamp to the selected texels. Colorize also needs a
    // separate GPU target for the source alpha mask.
    let render_region = colorize.uses_alpha() || cropped;
    let mut flags = ImageFlags::PREMULTIPLIED;
    if presentation.rendering == ImageRendering::Pixelated {
        flags |= ImageFlags::NEAREST;
    }
    let mut repeat = ImageFlags::empty();
    repeat.set(ImageFlags::REPEAT_X, placement.repeat[0]);
    repeat.set(ImageFlags::REPEAT_Y, placement.repeat[1]);
    let source = canvas
        .create_image_from_native_texture(
            texture,
            ImageInfo::new(
                if render_region { flags } else { flags | repeat },
                size[0] as usize,
                size[1] as usize,
                PixelFormat::Rgba8,
            ),
        )
        .map_err(|error| error.to_string())?;
    let result = if render_region {
        raster_live_region(canvas, source, size, region, flags | repeat, colorize).map(|image| {
            let paint = Colorize::Original
                .paint(image, placement.pattern)
                .with_anti_alias(presentation.antialiasing);
            fill(canvas, placement.visible, &paint);
            canvas.delete_image(image);
        })
    } else {
        let paint = Colorize::Original
            .paint(source, placement.pattern)
            .with_anti_alias(presentation.antialiasing);
        fill(canvas, placement.visible, &paint);
        Ok(())
    };
    canvas.delete_image(source);
    result
}

fn raster_live_region(
    canvas: &mut Canvas<WGPURenderer>,
    source: ImageId,
    size: [u32; 2],
    region: ImageRegion,
    flags: ImageFlags,
    colorize: Colorize<'_>,
) -> Result<ImageId, String> {
    let target = canvas
        .create_image_empty(
            region.width as usize,
            region.height as usize,
            PixelFormat::Rgba8,
            flags | ImageFlags::FLIP_Y,
        )
        .map_err(|error| error.to_string())?;
    let source_bounds = Rect::new(
        -(region.x as f32),
        -(region.y as f32),
        size[0] as f32,
        size[1] as f32,
    );
    let bounds = Rect::new(0.0, 0.0, region.width as f32, region.height as f32);
    let mut copy = Colorize::Original.paint(source, source_bounds);
    copy.set_anti_alias(false);
    let tint = match colorize {
        Colorize::Original => None,
        Colorize::Solid(color) => Some(Paint::color(color)),
        Colorize::MaskLayer(mut color, opacity) => {
            color.a *= opacity;
            Some(Paint::color(color))
        }
        Colorize::Gradient(brush) => Some(crate::paint_brush(brush, source_bounds, 0.0)),
    };
    canvas.save();
    canvas.reset_transform();
    canvas.reset_scissor();
    canvas.set_global_alpha(1.0);
    canvas.with_render_target(RenderTarget::Image(target), |canvas| {
        canvas.clear_rect(0, 0, region.width, region.height, Color::rgba(0, 0, 0, 0));
        canvas.global_composite_operation(CompositeOperation::SourceOver);
        fill(canvas, bounds, &copy);
        if let Some(mut tint) = tint {
            tint.set_anti_alias(false);
            canvas.global_composite_operation(CompositeOperation::SourceIn);
            fill(canvas, bounds, &tint);
        }
    });
    canvas.restore();
    Ok(target)
}

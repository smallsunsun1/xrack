//! Resolve repeated paints, projected gradients, coverage, and alpha.

use super::*;

impl Renderer {
    pub(super) fn canvas_relative_brush<'p>(
        &self,
        node: &Node,
        brush: &'p Brush,
        bounds: Rect,
        premultiplied: bool,
    ) -> Option<CanvasBrush<'p>> {
        let projected = canvas_projected_paint_transform(node);
        let Some(transform) = projected.filter(|_| !matches!(brush, Brush::Solid(_))) else {
            return Some(CanvasBrush::Local(
                self.canvas_box_brush(node, brush, bounds)
                    .with_premultiplied_interpolation(premultiplied),
            ));
        };

        // The shape has moved into canvas space. Its brush is still
        // evaluated in the original rectangle before that projection.
        let width = node
            .number("__canvas-projected-box-width")
            .unwrap_or(f64::from(bounds.width));
        let height = node
            .number("__canvas-projected-box-height")
            .unwrap_or(f64::from(bounds.height));
        let center = [width * 0.5, height * 0.5];
        match brush {
            Brush::Linear {
                angle_degrees,
                stops,
            } => {
                let [up, dx, _, _, _, _] = Transform2D::rotation(if angle_degrees.is_finite() {
                    *angle_degrees
                } else {
                    0.0
                })
                .coefficients();
                let dy = -up;
                let half = dx.abs() * center[0] + dy.abs() * center[1];
                let start = [
                    (-dx).mul_add(half, center[0]),
                    (-dy).mul_add(half, center[1]),
                ];
                let end = [dx.mul_add(half, center[0]), dy.mul_add(half, center[1])];
                self.canvas_projected_linear_brush(
                    transform,
                    bounds,
                    [start, end],
                    crate::gradient_stops(stops),
                    premultiplied,
                )
            }
            Brush::Radial { stops } => {
                let coordinates = DevicePaintCoordinates::new(
                    transform,
                    self.canvas.transform().0.map(f64::from),
                    bounds,
                    center,
                )?;
                let gradient = ProjectedGradient::centered_radial(
                    coordinates,
                    center[0].hypot(center[1]),
                    crate::gradient_stops(stops),
                    premultiplied,
                );
                Some(CanvasBrush::Device(DeviceCanvasBrush::Gradient(gradient)))
            }
            Brush::Solid(tint) => Some(CanvasBrush::Local(Paint::color(color(*tint)))),
        }
    }

    fn canvas_box_brush(&self, node: &Node, brush: &Brush, bounds: Rect) -> Paint {
        let rect = canvas_path_paint_rect(node, bounds);
        let local = || {
            let [x, y, w, h] = rect.map(|value| value as f32);
            crate::paint_brush(brush, Rect::new(x, y, w, h), 0.0)
        };
        let [x, y, w, h] = rect;
        if matches!(brush, Brush::Solid(_))
            || x.abs().max(y.abs()) < 1_000_000.0
            || !rect.into_iter().all(f64::is_finite)
        {
            return local();
        }

        match brush {
            Brush::Linear {
                angle_degrees,
                stops,
            } => {
                let angle = if angle_degrees.is_finite() {
                    *angle_degrees
                } else {
                    0.0
                };
                let [up, dx, _, _, _, _] =
                    xrack_runtime::Transform2D::rotation(angle).coefficients();
                let dy = -up;
                let span = dx.abs() * w + dy.abs() * h;
                let start_offset = dx.min(0.0) * w + dy.min(0.0) * h;
                self.canvas_distant_linear_gradient([x, y], [dx, dy], start_offset, span, stops)
            }
            Brush::Radial { stops } => {
                let view =
                    crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
                let [vw, vh] = [f64::from(view.width), f64::from(view.height)];
                let [vx, vy] = [f64::from(view.x) + vw * 0.5, f64::from(view.y) + vh * 0.5];
                let [cx, cy] = [x - vx + w * 0.5, y - vy + h * 0.5];
                let radius = w.hypot(h) * 0.5;
                let nearest = (cx.abs() - vw * 0.5)
                    .max(0.0)
                    .hypot((cy.abs() - vh * 0.5).max(0.0));
                if nearest > radius {
                    let stops = crate::gradient_stops(stops);
                    Paint::color(color(stops[stops.len() - 1].color))
                } else {
                    local()
                }
            }
            Brush::Solid(_) => local(),
        }
    }

    fn canvas_distant_linear_gradient(
        &self,
        [x, y]: [f64; 2],
        [dx, dy]: [f64; 2],
        start_offset: f64,
        span: f64,
        stops: &[GradientStop],
    ) -> Paint {
        let view = crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let [vw, vh] = [f64::from(view.width), f64::from(view.height)];
        let [vx, vy] = [f64::from(view.x) + vw * 0.5, f64::from(view.y) + vh * 0.5];
        let view_span = (dx.abs() * vw + dy.abs() * vh) * 0.5;
        let projection = Transform2D::from_coefficients([
            dx,
            0.0,
            dy,
            0.0,
            start_offset - dx.mul_add(vx, dy * vy),
            0.0,
        ]);
        let start = projection.map_point(Point2D::new(Length(x), Length(y))).x.0;
        let end = start + span;
        let stops = crate::gradient_stops(stops);
        // Clamp outside the view in f64. When the gradient overlaps the
        // view, move its line perpendicular to the gradient direction.
        if start > view_span {
            return Paint::color(color(stops[0].color));
        }
        if end < -view_span {
            return Paint::color(color(stops[stops.len() - 1].color));
        }
        Paint::linear_gradient_stops(
            dx.mul_add(start, vx) as f32,
            dy.mul_add(start, vy) as f32,
            dx.mul_add(end, vx) as f32,
            dy.mul_add(end, vy) as f32,
            stops
                .iter()
                .map(|stop| (stop.offset as f32, color(stop.color))),
        )
    }

    fn canvas_projected_linear_brush<'p>(
        &self,
        transform: Transform2D,
        bounds: Rect,
        endpoints: [[f64; 2]; 2],
        stops: &'p [GradientStop],
        premultiplied: bool,
    ) -> Option<CanvasBrush<'p>> {
        if let Some(paint) = self.canvas_projected_linear_gradient(
            transform,
            bounds,
            endpoints,
            stops,
            premultiplied,
        ) {
            return Some(CanvasBrush::Local(
                paint.with_premultiplied_interpolation(premultiplied),
            ));
        }

        // The geometry can be visible even when the forward projection
        // of an endpoint or the entire ramp is larger than f64.
        let coordinates = DevicePaintCoordinates::new(
            transform,
            self.canvas.transform().0.map(f64::from),
            bounds,
            [0.0; 2],
        )?;
        let gradient =
            ProjectedGradient::linear(coordinates, transform, endpoints, stops, premultiplied)?;
        Some(CanvasBrush::Device(DeviceCanvasBrush::Gradient(gradient)))
    }

    fn canvas_projected_linear_gradient(
        &self,
        transform: Transform2D,
        bounds: Rect,
        [[x, y], [end_x, end_y]]: [[f64; 2]; 2],
        stops: &[GradientStop],
        premultiplied: bool,
    ) -> Option<Paint> {
        let [delta_x, delta_y] = [end_x - x, end_y - y];
        let length = delta_x.hypot(delta_y);
        if !length.is_finite() || length == 0.0 {
            return None;
        }
        let [ux, uy] = [delta_x / length, delta_y / length];
        let [a, b, c, d, tx, ty] = transform.coefficients();
        let [sx, sy] = [a.abs().max(c.abs()), b.abs().max(d.abs())];
        if sx == 0.0 || sy == 0.0 {
            return None;
        }
        let [a, b, c, d] = [a / sx, b / sy, c / sx, d / sy];
        let determinant = a * d - b * c;
        if !determinant.is_finite() || determinant == 0.0 {
            return None;
        }
        // The gradient axis is a normal to its color bands. Transform it
        // by the inverse transpose. Row scaling keeps the determinant in
        // range when the magnifications of the two axes are very different.
        let [cofactor_x, cofactor_y] = [d * ux - b * uy, a * uy - c * ux];
        let [mut nx, mut ny] = [cofactor_x / sx, cofactor_y / sy];
        let mut normal_length = nx.hypot(ny);
        let mut normal_scale = 1.0;
        if !normal_length.is_finite() || normal_length == 0.0 {
            // A subnormal row scale can make the inverse-transpose
            // unrepresentable even though its direction still fits.
            normal_scale = match (cofactor_x == 0.0, cofactor_y == 0.0) {
                (false, false) => sx.min(sy),
                (false, true) => sx,
                (true, false) => sy,
                (true, true) => return None,
            };
            nx = if cofactor_x == 0.0 {
                0.0
            } else {
                cofactor_x * (normal_scale / sx)
            };
            ny = if cofactor_y == 0.0 {
                0.0
            } else {
                cofactor_y * (normal_scale / sy)
            };
            normal_length = nx.hypot(ny);
            if normal_length == 0.0 {
                return None;
            }
        }
        let dx = (nx / normal_length) * determinant.signum();
        let dy = (ny / normal_length) * determinant.signum();
        let gain = if normal_scale == 1.0 {
            determinant.abs() / normal_length
        } else {
            let ratio = normal_scale / normal_length;
            if ratio.is_finite() {
                determinant.abs() * ratio
            } else {
                (determinant.abs() * normal_scale) / normal_length
            }
        };
        let span = length * gain;

        let view = crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let [vw, vh] = [f64::from(view.width), f64::from(view.height)];
        let [cx, cy] = [f64::from(view.x) + vw * 0.5, f64::from(view.y) + vh * 0.5];
        let [bx, by] = [f64::from(bounds.x) - cx, f64::from(bounds.y) - cy];
        let view_shift = dx.mul_add(bx, dy * by);
        let axis = Transform2D::from_coefficients([dx, 0.0, dy, 0.0, view_shift, 0.0]);
        let normal = Transform2D::from_coefficients([dx, 0.0, dy, 0.0, 0.0, 0.0]);
        let translation = normal.map_point(Point2D::new(Length(tx), Length(ty))).x.0;
        let authored_axis =
            Transform2D::from_coefficients([ux * gain, 0.0, uy * gain, 0.0, translation, 0.0]);
        let position = |offset: f64| {
            let point = Point2D::new(
                Length(delta_x.mul_add(offset, x)),
                Length(delta_y.mul_add(offset, y)),
            );
            let mapped = transform.map_point(point);
            let direct = axis.map_point(mapped).x.0;
            let roundoff = (dx * mapped.x.0).abs().max((dy * mapped.y.0).abs()) * f64::EPSILON;
            if direct.is_finite() && roundoff <= 1e-4 {
                return direct;
            }

            // A distant anchor along a color band can erase part of the
            // normal coordinate during its affine map. Project in the
            // authored space when cancellation can affect visible pixels.
            let authored = authored_axis.map_point(point).x.0 + view_shift;
            if authored.is_finite() {
                authored
            } else {
                direct
            }
        };
        let [start, end] = [position(0.0), position(1.0)];
        if !start.is_finite() || !end.is_finite() || !span.is_finite() {
            return None;
        }
        let first = stops.first()?;
        let last = stops.last()?;
        let visible = (dx.abs() * vw + dy.abs() * vh) * 0.5;
        if start > visible {
            return Some(Paint::color(color(first.color)));
        }
        if end < -visible {
            return Some(Paint::color(color(last.color)));
        }
        let center = [cx, cy];
        let direction = [dx, dy];
        if span >= 1.0 && start.abs().max(end.abs()) <= 1_000_000.0 {
            return Some(canvas_linear_paint_on_axis(
                center,
                direction,
                [start, end],
                stops
                    .iter()
                    .map(|stop| (stop.offset as f32, color(stop.color))),
            ));
        }

        // Use an interval the shader can represent. Very wide gradients only
        // need stops near the view. Very short ramps occupy part of a unit
        // interval because the shader clamps its feather to at least one.
        let [from, to] = if span < 1.0 {
            [start - 0.5, end + 0.5]
        } else {
            [-visible.max(1.0), visible.max(1.0)]
        };
        // Project each stop directly. Adding a huge span to a huge start
        // can erase the original translation when an internal stop lies
        // near the viewport.
        let stops: Vec<_> = stops
            .iter()
            .map(|stop| (position(stop.offset), color(stop.color)))
            .collect();
        let color_at = |sample: f64, from_left: bool| {
            // Keep the limit on the visible side of an edge when two stops
            // at that edge introduce a discontinuity.
            let after = stops.partition_point(|&(at, _)| at < sample || !from_left && at == sample);
            match (
                after.checked_sub(1).and_then(|i| stops.get(i)),
                stops.get(after),
            ) {
                (Some(&(left, left_color)), Some(&(right, right_color))) => {
                    let t = (sample - left) / (right - left);
                    interpolate_canvas_gradient(left_color, right_color, t, premultiplied)
                }
                (Some(&(_, color)), None) => color,
                _ => color(first.color),
            }
        };
        let interior = stops
            .iter()
            .filter(|&&(at, _)| from < at && at < to)
            .map(|&(at, color)| (((at - from) / (to - from)) as f32, color));
        let colors = std::iter::once((0.0, color_at(from, false)))
            .chain(interior)
            .chain(std::iter::once((1.0, color_at(to, true))));
        Some(canvas_linear_paint_on_axis(
            center,
            direction,
            [from, to],
            colors,
        ))
    }

    pub(super) fn canvas_brush<'p>(
        &mut self,
        node: &Node,
        bounds: Rect,
        content: Rect,
        spec: &'p CanvasPaintData,
    ) -> Result<Option<(CanvasBrush<'p>, Rect)>, String> {
        if spec.mode == 8 {
            return Ok(self
                .canvas_relative_brush(node, &spec.brush, bounds, true)
                .map(|brush| (brush, content)));
        }
        let [unit, dx, dy] = canvas_path_paint_space(node);
        let authored = AuthoredCanvasPaint::for_node(node, unit);
        let paint_origin = canvas_path_paint_origin(node);
        let offset = [f64::from(bounds.x), f64::from(bounds.y)];
        let map = |[x, y]: [f64; 2]| {
            let [x, y] = authored.as_ref().map_or_else(
                || {
                    [
                        (x - paint_origin[0]).mul_add(unit, dx),
                        (y - paint_origin[1]).mul_add(unit, dy),
                    ]
                },
                |authored| authored.point(x, y),
            );
            [x + offset[0], y + offset[1]]
        };
        let anchor = [spec.x.0, spec.y.0];
        let projected = canvas_projected_paint_transform(node);
        let projected_coordinates = |transform| {
            DevicePaintCoordinates::new(
                transform,
                self.canvas.transform().0.map(f64::from),
                bounds,
                anchor,
            )
        };
        let mut origin = map(anchor);
        let [x, y] = origin.map(|position| position as f32);
        let [end_x, end_y] = map([spec.end_x.0, spec.end_y.0]).map(|position| position as f32);
        if matches!(spec.mode, 2..=5) {
            let repeat = [
                spec.mode == 3 || spec.mode == 5,
                spec.mode == 4 || spec.mode == 5,
            ];
            let nearest = spec.hatch != 0
                || matches!(
                    node.properties.get("image-rendering"),
                    Some(xrack_runtime::PropertyRef::ImageRendering(
                        ImageRendering::Pixelated
                    ))
                );
            let source = xrack_runtime::ImageAsset::from(spec.source.clone());
            let bitmap = spec
                .pixels
                .pixel_image()
                .or_else(|| source.canvas_pixels().and_then(TextureData2D::pixel_image));
            let size = bitmap
                .as_ref()
                .map_or_else(|| source.frame(0).size(), |pixels| pixels.size());
            if size.contains(&0) {
                return Ok(None);
            }
            if let Some(transform) = projected {
                let Some(coordinates) = projected_coordinates(transform) else {
                    return Ok(None);
                };
                let pixels = match bitmap {
                    Some(pixels) => pixels,
                    None => {
                        let Some(pixels) = decode_canvas_image(&source)?.pixel_image() else {
                            return Ok(None);
                        };
                        pixels
                    }
                };
                let paint = DevicePattern::projected(coordinates, repeat, nearest);
                return Ok(Some((
                    CanvasBrush::Device(DeviceCanvasBrush::Pattern { paint, pixels }),
                    content,
                )));
            }
            if let Some(authored) = authored {
                for axis in 0..2 {
                    if repeat[axis]
                        && origin[axis].abs() / unit >= 1_000_000.0
                        && let Some(phase) =
                            authored.repeat_phase(axis, size[axis], anchor[axis], offset[axis])
                    {
                        origin[axis] = phase;
                    }
                }
            }
            if paint_origin != [0.0; 2] {
                for axis in 0..2 {
                    if repeat[axis] && origin[axis].abs() / unit >= 1_000_000.0 {
                        let period = f64::from(size[axis]);
                        // Keep the subpixel phase when subtracting a distant
                        // authoring origin from the repeating tile's anchor.
                        let phase = (anchor[axis].rem_euclid(period)
                            - paint_origin[axis].rem_euclid(period)
                            + (offset[axis] / unit).rem_euclid(period))
                        .rem_euclid(period);
                        origin[axis] = phase * unit;
                    }
                }
            }
            let view =
                crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
            let mut pattern = CanvasPattern {
                origin,
                unit,
                repeat,
                nearest,
            };
            let clip = pattern.clip(size, content);
            if clip.width <= 0.0 || clip.height <= 0.0 {
                return Ok(None);
            }
            let limit = self.device.limits().max_texture_dimension_2d;
            let device = pattern.device_sampling(self.canvas.transform());
            if device.is_none() {
                pattern.align_repeats(size, view);
            }
            if device.is_some()
                || size.into_iter().any(|side| side > limit)
                || pattern.magnified(view).contains(&true)
            {
                let pixels = match bitmap {
                    Some(pixels) => pixels,
                    None => {
                        let Some(pixels) = decode_canvas_image(&source)?.pixel_image() else {
                            return Ok(None);
                        };
                        pixels
                    }
                };
                if let Some(paint) = device {
                    return Ok(Some((
                        CanvasBrush::Device(DeviceCanvasBrush::Pattern { paint, pixels }),
                        clip,
                    )));
                }
                return self
                    .images
                    .canvas_pattern_window(&mut self.canvas, pixels, pattern, view, limit)
                    .map(|paint| paint.map(|paint| (CanvasBrush::Local(paint), clip)));
            }
            let image = if let Some(pixels) = bitmap {
                let mut flags = ImageFlags::empty();
                flags.set(ImageFlags::NEAREST, nearest);
                flags.set(ImageFlags::REPEAT_X, repeat[0]);
                flags.set(ImageFlags::REPEAT_Y, repeat[1]);
                self.images.canvas_bitmap_texture(
                    &mut self.canvas,
                    pixels,
                    xrack_layout::ImageRegion::full(size),
                    flags,
                )?
            } else {
                let Some(source) =
                    self.images
                        .canvas_pattern(&mut self.canvas, &source, repeat, nearest)?
                else {
                    return Ok(None);
                };
                source
            };
            let [x, y] = pattern.origin.map(|position| position as f32);
            let [width, height] = size.map(|edge| (f64::from(edge) * unit) as f32);
            return Ok(Some((
                CanvasBrush::Local(Paint::image(image, x, y, width, height, 0.0, 1.0)),
                clip,
            )));
        }
        let stops = match &spec.brush {
            Brush::Linear { stops, .. } | Brush::Radial { stops } => stops,
            Brush::Solid(tint) => {
                return Ok(Some((
                    CanvasBrush::Local(Paint::color(color(*tint))),
                    content,
                )));
            }
        };
        let stops = crate::gradient_stops(stops);
        if let Some(transform) = projected
            && matches!(spec.mode, 1 | 7)
        {
            let Some(coordinates) = projected_coordinates(transform) else {
                return Ok(None);
            };
            let gradient = ProjectedGradient::new(coordinates, spec, stops);
            return Ok(Some((
                CanvasBrush::Device(DeviceCanvasBrush::Gradient(gradient)),
                content,
            )));
        }
        let colors = stops
            .iter()
            .map(|stop| (stop.offset as f32, color(stop.color)));
        let paint = match spec.mode {
            1 => Paint::conic_gradient_stops_with_angle(
                x,
                y,
                (-spec.angle).rem_euclid(360.0).to_radians() as f32,
                stops
                    .iter()
                    .rev()
                    .map(|stop| ((1.0 - stop.offset) as f32, color(stop.color))),
            ),
            6 if let Some(transform) = projected => {
                return Ok(self
                    .canvas_projected_linear_brush(
                        transform,
                        bounds,
                        [anchor, [spec.end_x.0, spec.end_y.0]],
                        stops,
                        true,
                    )
                    .map(|brush| (brush, content)));
            }
            6 if (authored.is_some() || paint_origin != [0.0; 2])
                && origin[0].abs().max(origin[1].abs()) >= 1_000_000.0 =>
            {
                let dx = (spec.end_x.0 - spec.x.0) * unit;
                let dy = (spec.end_y.0 - spec.y.0) * unit;
                let span = dx.hypot(dy);
                if span.is_finite() && span > 0.0 {
                    self.canvas_distant_linear_gradient(
                        origin,
                        [dx / span, dy / span],
                        0.0,
                        span,
                        stops,
                    )
                } else {
                    Paint::linear_gradient_stops(x, y, end_x, end_y, colors)
                }
            }
            6 => Paint::linear_gradient_stops(x, y, end_x, end_y, colors),
            7 => Paint::two_point_radial_gradient_stops(
                x,
                y,
                (spec.inner_radius.0.max(0.0) * unit) as f32,
                end_x,
                end_y,
                (spec.outer_radius.0.max(0.0) * unit) as f32,
                colors,
            ),
            _ => return Ok(None),
        };
        Ok(Some((
            CanvasBrush::Local(paint.with_premultiplied_interpolation(true)),
            content,
        )))
    }
}

fn canvas_linear_paint_on_axis(
    [cx, cy]: [f64; 2],
    [dx, dy]: [f64; 2],
    [from, to]: [f64; 2],
    colors: impl IntoIterator<Item = (f32, xrack_painter::Color)>,
) -> Paint {
    Paint::linear_gradient_stops(
        dx.mul_add(from, cx) as f32,
        dy.mul_add(from, cy) as f32,
        dx.mul_add(to, cx) as f32,
        dy.mul_add(to, cy) as f32,
        colors,
    )
}

fn canvas_projected_paint_transform(node: &Node) -> Option<Transform2D> {
    match node.properties.get("__canvas-path-projected-paint") {
        Some(xrack_runtime::PropertyRef::Transform2D(transform)) => Some(*transform),
        _ => None,
    }
}

pub(super) fn interpolate_canvas_gradient(
    left: xrack_painter::Color,
    right: xrack_painter::Color,
    fraction: f64,
    premultiplied: bool,
) -> xrack_painter::Color {
    let t = fraction as f32;
    let mix = |a: f32, b: f32| (b - a).mul_add(t, a);
    let a = mix(left.a, right.a);
    let channel = |l: f32, r: f32| {
        if !premultiplied {
            mix(l, r)
        } else if a > 0.0 {
            mix(l * left.a, r * right.a) / a
        } else {
            0.0
        }
    };
    xrack_painter::Color {
        r: channel(left.r, right.r),
        g: channel(left.g, right.g),
        b: channel(left.b, right.b),
        a,
    }
}

pub(super) fn canvas_pixel_source(
    node: &Node,
) -> Option<(Arc<xrack_runtime::scene3d::MeshImage>, [u32; 2])> {
    let xrack_runtime::PropertyRef::TextureData2D(data) = node.properties.get("__canvas-pixels")?
    else {
        return None;
    };
    let source = ["__canvas-pixels-x", "__canvas-pixels-y"]
        .map(|name| node.int(name).unwrap_or_default() as u32);
    Some((data.pixel_image()?, source))
}

pub(super) fn canvas_coverage(node: &Node) -> Node {
    canvas_geometry_paint(node, xrack_runtime::Color(0xffff_ffff))
}

pub(super) fn canvas_geometry_paint(node: &Node, tint: xrack_runtime::Color) -> Node {
    let mut coverage = node.clone();
    for child in coverage.children_mut() {
        *child = canvas_geometry_paint(child, tint);
    }
    if node.kind == ItemKind::Image {
        coverage.write_input("__canvas-image-coverage", true);
        return coverage;
    }
    for property in [
        "background",
        "border-color",
        "__canvas-rect-border",
        "color",
        "fill",
        "stroke",
        "__canvas-text-outline",
        "__canvas-rect-border",
    ] {
        if node.properties.contains_key(property) {
            coverage.write_input(property, tint);
        }
    }
    for (brush, solid) in [
        (
            "__canvas-fill-paint",
            if node.boolean("__canvas-text", false) {
                "color"
            } else {
                "fill"
            },
        ),
        (
            "__canvas-stroke-paint",
            if node.boolean("__canvas-text", false) {
                "__canvas-text-outline"
            } else {
                "stroke"
            },
        ),
    ] {
        if coverage.remove_input(brush).is_some() {
            coverage.write_input(solid, tint);
        }
    }
    if node.kind == ItemKind::Path
        && !node.properties.contains_key("__canvas-rect-border-path")
        && !node.properties.contains_key("__canvas-projected-fill")
        && !node.properties.contains_key("__canvas-projected-stroke")
    {
        // The paint data was the reason for the leaf effect. Let the solid
        // mask use the caller's blend instead of opening another effect.
        coverage.remove_input("__canvas-effect");
    }
    coverage
}

pub(super) fn canvas_solid_alpha(node: &Node) -> Option<f32> {
    if let [child] = node.children.as_slice() {
        if node.opacity() != 1.0 {
            return None;
        }
        return canvas_solid_alpha(child);
    }
    if node.boolean("__canvas-text", false) {
        let (paint, color_name) = if node
            .length("__canvas-text-outline-width")
            .is_some_and(|width| width > 0.0)
        {
            if node.properties.contains_key("color")
                || node.properties.contains_key("__canvas-fill-paint")
            {
                return None;
            }
            ("__canvas-stroke-paint", "__canvas-text-outline")
        } else {
            ("__canvas-fill-paint", "color")
        };
        let tint = match node.properties.get(paint) {
            Some(xrack_runtime::PropertyRef::CanvasPaint(spec)) if spec.mode == 8 => {
                match spec.brush {
                    Brush::Solid(tint) => tint,
                    _ => return None,
                }
            }
            Some(_) => return None,
            None => node.color(color_name)?,
        };
        return Some(color(tint).a);
    }
    if node.properties.contains_key("__canvas-fill-paint")
        || node.properties.contains_key("__canvas-stroke-paint")
        || node.properties.contains_key("__canvas-rect-border-path")
        || node.properties.contains_key("__canvas-projected-stroke")
    {
        return None;
    }
    let property = match node.kind {
        ItemKind::Path if node.boolean("__canvas-path", false) => {
            if node
                .length("stroke-width")
                .is_some_and(|stroke| stroke > 0.0)
            {
                if node.properties.contains_key("fill") {
                    return None;
                }
                "stroke"
            } else {
                "fill"
            }
        }
        ItemKind::Rectangle if node.length("border-width").unwrap_or_default() == 0.0 => {
            "background"
        }
        _ => return None,
    };
    node.color(property).map(|tint| color(tint).a)
}

pub(super) fn opaque_canvas_blend(blend: i64) -> (BlendFactor, BlendFactor) {
    match blend {
        2 => (BlendFactor::DstAlpha, BlendFactor::OneMinusSrcAlpha),
        3 => (BlendFactor::OneMinusDstAlpha, BlendFactor::OneMinusSrcAlpha),
        _ => (BlendFactor::OneMinusDstAlpha, BlendFactor::One),
    }
}

pub(super) fn split_canvas_paints(node: &Node) -> Option<[Node; 2]> {
    let paints = if node.boolean("__canvas-text", false) {
        Some((
            "color",
            "__canvas-text-outline",
            "__canvas-text-outline-width",
        ))
    } else if node.kind == ItemKind::Path && node.boolean("__canvas-path", false) {
        if node.properties.contains_key("__canvas-rect-border-path") {
            Some(("fill", "__canvas-rect-border", "__canvas-rect-border-path"))
        } else if node.properties.contains_key("__canvas-projected-stroke") {
            Some(("fill", "stroke", "__canvas-projected-stroke"))
        } else {
            Some(("fill", "stroke", "stroke-width"))
        }
    } else if node.kind == ItemKind::Rectangle && node.children.is_empty() {
        Some(("background", "border-color", "border-width"))
    } else {
        None
    };
    if let Some((fill_color, stroke_color, stroke_geometry)) = paints
        && (node.properties.contains_key(fill_color)
            || node.properties.contains_key("__canvas-fill-paint"))
        && node.properties.contains_key(stroke_geometry)
    {
        let mut fill = node.clone();
        fill.remove_input(stroke_color);
        fill.remove_input(stroke_geometry);
        fill.remove_input("__canvas-stroke-paint");
        let mut stroke = node.clone();
        stroke.remove_input(fill_color);
        stroke.remove_input("__canvas-fill-paint");
        return Some([fill, stroke]);
    }
    let [child] = node.children.as_slice() else {
        return None;
    };
    let children = split_canvas_paints(child)?;
    Some(children.map(|child| {
        let mut pass = node.clone();
        pass.children_mut()[0] = child;
        pass
    }))
}

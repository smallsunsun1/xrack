//! Resolve canvas paths and paint clipped geometry in device space.

use super::*;

impl Renderer {
    pub(super) fn paint_canvas_path(
        &mut self,
        node: &Node,
        bounds: Rect,
        content: Rect,
    ) -> Result<(), String> {
        let Some(geometry) = crate::items::vector::Geometry::for_node(node) else {
            return Ok(());
        };
        let project = |outline: &xrack_runtime::ProjectedCanvasDash| {
            let view =
                crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
            if view.width <= 0.0 || view.height <= 0.0 {
                return Ok(String::new());
            }
            let x = f64::from(view.x) - f64::from(bounds.x);
            let y = f64::from(view.y) - f64::from(bounds.y);
            outline.outline([x, y, x + f64::from(view.width), y + f64::from(view.height)])
        };
        let projected = if let Some(xrack_runtime::PropertyRef::ProjectedCanvasDash(outline)) =
            node.properties.get("__canvas-projected-fill")
        {
            Some(project(outline)?)
        } else {
            None
        };
        let stroke_outline = match node.properties.get("__canvas-projected-stroke") {
            Some(xrack_runtime::PropertyRef::ProjectedCanvasDash(outline)) => {
                Some(Cow::Owned(project(outline)?))
            }
            _ => node.text("__canvas-projected-stroke").map(Cow::Borrowed),
        };
        let override_geometry = projected
            .as_deref()
            .map(|path| geometry.with_commands(path));
        let geometry = override_geometry.as_ref().unwrap_or(&geometry);
        let ink = self.resolve_canvas_path(geometry, bounds)?;
        let outline = stroke_outline
            .as_deref()
            .map(|commands| self.resolve_canvas_path(&geometry.with_commands(commands), bounds))
            .transpose()?;
        for (channel, key) in [
            ("fill", "__canvas-fill-paint"),
            ("stroke", "__canvas-stroke-paint"),
        ] {
            let is_fill = channel == "fill";
            let use_outline = !is_fill && outline.is_some();
            let path = if is_fill {
                ink.fill()
            } else if let Some(outline) = &outline {
                outline.fill()
            } else if geometry.stroke > 0.0 {
                ink.stroke()
            } else {
                None
            };
            let Some(path) = path else { continue };
            let paint = if let Some(xrack_runtime::PropertyRef::CanvasPaint(spec)) =
                node.properties.get(key)
            {
                self.canvas_brush(node, bounds, content, spec)?
            } else {
                self.canvas_path_brush(node, channel, bounds)
                    .map(|paint| (paint, content))
            };
            let Some((brush, clip)) = paint else {
                continue;
            };
            self.paint_group(clip, 1.0, |renderer| {
                let mut paint = match brush {
                    CanvasBrush::Local(paint) => paint,
                    CanvasBrush::Device(brush) => {
                        let stroke = (!is_fill && !use_outline)
                            .then_some((geometry.stroke, ink.has_prepared_dashes()));
                        return renderer.paint_device_canvas_path(
                            node,
                            path,
                            &brush,
                            stroke,
                            is_fill && node.boolean("fill-even-odd", false),
                        );
                    }
                };
                paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
                if is_fill || use_outline {
                    if is_fill && node.boolean("fill-even-odd", false) {
                        paint.set_fill_rule(FillRule::EvenOdd);
                    }
                    renderer.canvas.fill_path(path, &paint);
                } else {
                    crate::items::vector::paint_stroke_with(
                        &mut renderer.canvas,
                        node,
                        geometry.stroke,
                        path,
                        paint,
                        ink.has_prepared_dashes(),
                    );
                }
                Ok(())
            })?;
        }
        if let Some(commands) = node.text("__canvas-rect-border-path")
            && let Some(brush) = self.canvas_path_brush(node, "__canvas-rect-border", bounds)
        {
            // The original rectangle paints the border as an inset ring,
            // with the same brush bounds as its background.
            let mut border = node.clone();
            border.write_input("commands", commands.to_owned());
            if let Some(geometry) = crate::items::vector::Geometry::for_node(&border) {
                let ink = self.resolve_canvas_path(&geometry, bounds)?;
                if let Some(path) = ink.fill() {
                    self.paint_group(content, 1.0, |renderer| {
                        let mut paint = match brush {
                            CanvasBrush::Local(paint) => paint,
                            CanvasBrush::Device(brush) => {
                                return renderer
                                    .paint_device_canvas_path(node, path, &brush, None, true);
                            }
                        };
                        paint.set_fill_rule(FillRule::EvenOdd);
                        paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
                        renderer.canvas.fill_path(path, &paint);
                        Ok(())
                    })?;
                }
            }
        }
        Ok(())
    }

    fn resolve_canvas_path(
        &mut self,
        geometry: &crate::items::vector::Geometry<'_>,
        bounds: Rect,
    ) -> Result<crate::items::vector::CanvasPathInk, String> {
        self.vector_paths
            .build(geometry, bounds)
            .and_then(|path| geometry.checked_canvas_path(path, self.canvas.transform()))
            .map(crate::items::vector::CanvasPathInk::Shared)
            .or_else(|error| {
                geometry.rebased_canvas_path(
                    bounds,
                    self.canvas.transform(),
                    self.canvas_source_target(),
                    error,
                )
            })
    }

    pub(super) fn paint_device_canvas_path(
        &mut self,
        node: &Node,
        path: &Path,
        brush: &DeviceCanvasBrush<'_>,
        stroke: Option<(f32, bool)>,
        even_odd: bool,
    ) -> Result<(), String> {
        let transform = self.canvas.transform();
        let stroke_style = stroke.map(|(width, prepared)| {
            let mut style = crate::items::vector::stroke_paint(node, width, Paint::default());
            if prepared {
                style.set_line_dash(&[]);
            }
            style
        });
        let mut affine_outline = false;
        let prepared = if let Some(style) = &stroke_style {
            if crate::items::vector::canvas_needs_affine_stroke(transform) {
                affine_outline = true;
                let Some(outline) =
                    crate::items::vector::canvas_stroke_outline(path, style, transform)
                else {
                    return Ok(());
                };
                Some(outline)
            } else {
                (!style.line_dash().is_empty())
                    .then(|| path.dashed(style.line_dash(), style.line_dash_offset()))
            }
        } else {
            None
        };
        let projected_width = stroke_style
            .as_ref()
            .filter(|_| !affine_outline)
            .map(|style| (style.line_width() * transform.average_scale()).min(1_000_000.0));
        let path = prepared.as_ref().unwrap_or(path);
        if path.is_empty() {
            return Ok(());
        }
        let ink = self.canvas.path_bbox(path);
        let miter = node.float("stroke-miter-limit").unwrap_or(10.0).max(1.0);
        let margin = 2.0 + projected_width.unwrap_or(0.0) * miter;
        let bounds = self.canvas_source_target().intersect(
            Rect::new(ink.minx, ink.miny, ink.maxx - ink.minx, ink.maxy - ink.miny).inset(-margin),
        );
        let limit = self.device.limits().max_texture_dimension_2d;
        let sampled = match brush {
            DeviceCanvasBrush::Pattern { paint, pixels } => {
                self.images
                    .device_pattern_paint(&mut self.canvas, pixels, paint, bounds, limit)?
            }
            DeviceCanvasBrush::Gradient(gradient) => {
                gradient.device_paint(&mut self.canvas, bounds, limit)?
            }
        };
        let Some((mut paint, texture)) = sampled else {
            return Ok(());
        };
        let device_path = project_canvas_path(path, transform.0.map(f64::from));
        paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
        self.canvas.save();
        self.canvas.reset_transform();
        // Project the shape independently of the pixel-aligned pattern.
        // The clip, opacity, shadow and blend still belong to the draw.
        if let Some(width) = projected_width {
            let mut paint = crate::items::vector::stroke_paint(node, width, paint);
            paint.set_line_dash(&[]);
            self.canvas.stroke_path(&device_path, &paint);
        } else {
            if !affine_outline && even_odd {
                paint.set_fill_rule(FillRule::EvenOdd);
            }
            self.canvas.fill_path(&device_path, &paint);
        }
        self.canvas.restore();
        self.canvas.delete_image(texture);
        Ok(())
    }

    fn canvas_path_brush<'p>(
        &self,
        node: &'p Node,
        channel: &str,
        bounds: Rect,
    ) -> Option<CanvasBrush<'p>> {
        match node.properties.get(channel)? {
            xrack_runtime::PropertyRef::Color(value) => {
                Some(CanvasBrush::Local(Paint::color(color(value))))
            }
            xrack_runtime::PropertyRef::Brush(brush) => {
                self.canvas_relative_brush(node, brush, bounds, false)
            }
            _ => None,
        }
    }
}

pub(super) fn project_canvas_path(path: &Path, [a, b, c, d, tx, ty]: [f64; 6]) -> Path {
    let map = |x: f32, y: f32| {
        let [x, y] = [f64::from(x), f64::from(y)];
        (
            a.mul_add(x, c.mul_add(y, tx)) as f32,
            b.mul_add(x, d.mul_add(y, ty)) as f32,
        )
    };
    let mut projected = Path::new();
    for verb in path.verbs() {
        match verb {
            Verb::MoveTo(x, y) => {
                let (x, y) = map(x, y);
                projected.move_to(x, y);
            }
            Verb::LineTo(x, y) => {
                let (x, y) = map(x, y);
                projected.line_to(x, y);
            }
            Verb::BezierTo(x1, y1, x2, y2, x, y) => {
                let (x1, y1) = map(x1, y1);
                let (x2, y2) = map(x2, y2);
                let (x, y) = map(x, y);
                projected.bezier_to(x1, y1, x2, y2, x, y);
            }
            Verb::Close => projected.close(),
            Verb::Solid => projected.solidity(Solidity::Solid),
            Verb::Hole => projected.solidity(Solidity::Hole),
        }
    }
    for dot in path.stroke_dots() {
        let (x, y) = map(dot.position[0], dot.position[1]);
        let [dx, dy] = dot.tangent.map(f64::from);
        let tx = a.mul_add(dx, c * dy);
        let ty = b.mul_add(dx, d * dy);
        let length = tx.hypot(ty);
        if length.is_finite() && length > 0.0 {
            projected.add_stroke_dot(xrack_painter::StrokeDot {
                position: [x, y],
                tangent: [(tx / length) as f32, (ty / length) as f32],
            });
        }
    }
    projected
}

pub(super) fn canvas_path_paint_space(node: &Node) -> [f64; 3] {
    if let Some(xrack_runtime::PropertyRef::Transform2D(transform)) =
        node.properties.get("__canvas-path-paint-space")
    {
        let [unit, _, _, _, x, y] = transform.coefficients();
        [unit, x, y]
    } else {
        [1.0, 0.0, 0.0]
    }
}

pub(super) fn canvas_path_paint_origin(node: &Node) -> [f64; 2] {
    if let Some(xrack_runtime::PropertyRef::Point2D(point)) =
        node.properties.get("__canvas-path-paint-origin")
    {
        [point.x.0, point.y.0]
    } else {
        [0.0; 2]
    }
}

pub(super) fn canvas_path_paint_rect(node: &Node, bounds: Rect) -> [f64; 4] {
    let [unit, x, y] = canvas_path_paint_space(node);
    let [origin_x, origin_y] = canvas_path_paint_origin(node);
    let left = node.number("__canvas-brush-rect-x").unwrap_or(-origin_x);
    let top = node.number("__canvas-brush-rect-y").unwrap_or(-origin_y);
    let width = node
        .number("__canvas-brush-rect-w")
        .unwrap_or(f64::from(bounds.width));
    let height = node
        .number("__canvas-brush-rect-h")
        .unwrap_or(f64::from(bounds.height));
    [
        f64::from(bounds.x) + left.mul_add(unit, x),
        f64::from(bounds.y) + top.mul_add(unit, y),
        width * unit,
        height * unit,
    ]
}

pub(super) fn clip_canvas_without_antialiasing(
    canvas: &mut xrack_painter::Canvas<xrack_painter::renderer::WGPURenderer>,
    path: xrack_assets::VectorPath,
    bounds: Rect,
    rule: FillRule,
) -> Result<bool, String> {
    use resvg::tiny_skia;

    let transform = canvas.transform();
    let [a, b, c, d, _, _] = transform.0;
    let (x, y) = transform.transform_point(bounds.x, bounds.y);
    let Some(path) = path.transform(tiny_skia::Transform::from_row(a, b, c, d, x, y)) else {
        return Ok(false);
    };
    let area = path.bounds();
    let left = area.left().floor().max(0.0);
    let top = area.top().floor().max(0.0);
    let width = (area.right().ceil().min(canvas.width() as f32) - left) as u32;
    let height = (area.bottom().ceil().min(canvas.height() as f32) - top) as u32;
    if width == 0 || height == 0 {
        return Ok(false);
    }
    if u64::from(width) * u64::from(height) > crate::MAX_RENDER_PIXELS {
        return Err("Canvas clip exceeds the raster budget".into());
    }
    let mut mask = tiny_skia::Mask::new(width, height).ok_or("cannot allocate Canvas clip")?;
    mask.fill_path(
        &path,
        if rule == FillRule::EvenOdd {
            tiny_skia::FillRule::EvenOdd
        } else {
            tiny_skia::FillRule::Winding
        },
        false,
        tiny_skia::Transform::from_translate(-left, -top),
    );

    // The upstream clip API smooths arbitrary paths. Represent the hard mask
    // with pixel-aligned spans, which have no fractional boundary coverage.
    let mut clip = Path::new();
    let mut nonempty = false;
    for (y, row) in mask.data().chunks_exact(width as usize).enumerate() {
        let mut start = 0;
        for (x, alpha) in row.iter().copied().chain([0]).enumerate() {
            if alpha == 0 {
                if x > start {
                    clip.rect(left + start as f32, top + y as f32, (x - start) as f32, 1.0);
                    nonempty = true;
                }
                start = x + 1;
            }
        }
    }
    if nonempty {
        canvas.reset_transform();
        canvas.clip_path(&clip, FillRule::NonZero);
        canvas.set_transform(&transform);
    }
    Ok(nonempty)
}

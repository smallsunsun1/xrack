//! Measure and paint text in the current canvas coordinate space.

use super::*;

impl Renderer {
    pub(super) fn canvas_text_job(
        &mut self,
        scene: &Node,
        node: &Node,
        result: &mut CanvasFrameResult,
    ) -> Result<(), String> {
        let font = node
            .font("canvas-request-font")
            .ok_or("missing Canvas font")?;
        let text = node.text("canvas-request-text").unwrap_or_default();
        let small_caps = node.boolean("canvas-request-small-caps", false);
        let oblique = node.boolean("canvas-request-oblique", false);
        self.text.set_window(scene);
        match node.int("canvas-request-kind") {
            Some(3) => {
                result.width = self
                    .text
                    .canvas_text_width(text, font, small_caps, oblique)?;
            }
            Some(8) => {
                result.data_url = self
                    .text
                    .canvas_text_path(text, font, small_caps, oblique)?;
            }
            _ => return Err("unknown Canvas request".into()),
        }
        Ok(())
    }

    pub(super) fn canvas_resolution(
        &self,
        node: &Node,
        kind: i64,
    ) -> Result<CanvasResolution, String> {
        let resolution = if node.boolean("canvas-request-exact-size", false) {
            let extent = |key| {
                node.int(key)
                    .and_then(|value| u32::try_from(value).ok())
                    .filter(|value| *value > 0)
                    .ok_or("invalid Canvas output size")
            };
            CanvasResolution::Exact([
                extent("canvas-request-output-w")?,
                extent("canvas-request-output-h")?,
            ])
        } else if node.boolean("canvas-request-window-scale", false) {
            CanvasResolution::Scale(self.canvas_frame_scale)
        } else if matches!(kind, 6 | 7) {
            CanvasResolution::ExplicitScale(
                node.number("canvas-request-scale")
                    .filter(|&scale| {
                        let raster_scale = scale as f32;
                        raster_scale.is_finite() && raster_scale > 0.0
                    })
                    .ok_or("invalid Canvas export scale")?,
            )
        } else {
            CanvasResolution::Scale(1.0)
        };
        Ok(resolution)
    }

    pub(in crate::items) fn paint_canvas_surface_viewport(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        viewport: CanvasViewportClip,
    ) -> Result<(), String> {
        // The cache stores coverage within the visible part of each pixel.
        // The window applies the viewport when it composites this texture.
        self.paint_canvas_composite_group_with_viewport(Some(viewport), |renderer| {
            renderer.paint_canvas_element(node, layout, path, frame, in_layout)
        })
    }

    pub(crate) fn paint_canvas_effects(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let previous = self.canvas.set_device_pixel_coverage(true);
        let result = self.paint_canvas_command(node, layout, path, frame, in_layout);
        self.canvas.set_device_pixel_coverage(previous);
        result
    }

    pub(super) fn paint_canvas_text(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        content: Rect,
    ) -> Result<(), String> {
        let bounds = layout.bounds;
        let rtl = layout.layout_direction_override() == Some(LayoutDirection::RightToLeft);
        if node.boolean("__canvas-no-antialias", false) {
            return self.paint_canvas_text_in_space(node, bounds, content, rtl);
        }
        let transform = self.canvas.transform();
        let [a, b, c, d, tx, ty] = transform.0;
        let average_scale = transform.average_scale();
        // Match the painter's atlas classification, including its allowance
        // for drift from a uniform matrix.
        let atlas =
            a > 0.0 && b.abs() < 1e-3 && c.abs() < 1e-3 && (a - d).abs() < 1e-3 * a.max(1.0);
        let exact_uniform = a == d && b == 0.0 && c == 0.0;
        // the painter rounds the shaping scale to steps of 0.1. Use a
        // smaller local coordinate space before it can round to zero.
        // Close-to-uniform matrices use an unscaled atlas (or outlines)
        // so the backend retains their full linear transform.
        let scale = if 0.0 < average_scale && (average_scale < 0.05 || atlas && !exact_uniform) {
            average_scale
        } else {
            1.0
        };
        let unit = f64::from(scale);
        let origin = self.canvas_text_origin;
        let offset = if atlas && (tx != 0.0 || ty != 0.0 || origin != [0.0; 2]) {
            let [a, b, c, d, tx, ty] = transform.0.map(f64::from);
            let tx = tx + f64::from(origin[0]);
            let ty = ty + f64::from(origin[1]);
            let determinant = a * d - b * c;
            let offset = [
                (d * tx - c * ty) * unit / determinant,
                (a * ty - b * tx) * unit / determinant,
            ];
            offset
                .into_iter()
                .all(|coordinate| (coordinate as f32).is_finite())
                .then_some(offset)
        } else {
            None
        };
        if scale == 1.0 && offset.is_none() {
            return self.paint_canvas_text_in_space(node, bounds, content, rtl);
        }
        let text = if scale == 1.0 {
            Cow::Borrowed(node)
        } else {
            Cow::Owned(scale_canvas_text(node, bounds, unit))
        };
        // The atlas uses the window's pixel grid. Apply any capture or tile
        // offset after rasterizing the glyphs, like an integer texture crop.
        let (offset, translation) = offset.map_or(([0.0; 2], [tx, ty]), |offset| {
            (offset, [-origin[0], -origin[1]])
        });
        let scaled_rect = |rect: Rect| {
            Rect::new(
                f64::from(rect.x).mul_add(unit, offset[0]) as f32,
                f64::from(rect.y).mul_add(unit, offset[1]) as f32,
                rect.width * scale,
                rect.height * scale,
            )
        };
        self.canvas.save();
        self.canvas.reset_transform();
        self.canvas.set_transform(&xrack_painter::Transform2D([
            a / scale,
            b / scale,
            c / scale,
            d / scale,
            translation[0],
            translation[1],
        ]));
        let result =
            self.paint_canvas_text_in_space(&text, scaled_rect(bounds), scaled_rect(content), rtl);
        self.canvas.restore();
        result
    }

    fn paint_canvas_text_in_space(
        &mut self,
        node: &Node,
        bounds: Rect,
        content: Rect,
        rtl: bool,
    ) -> Result<(), String> {
        let text = node.text("text").unwrap_or_default();
        let logical_length = |name| match node.properties.get(name) {
            Some(xrack_runtime::PropertyRef::Length(Length(value))) if value.is_finite() => value,
            _ => 0.0,
        };
        let anchor = [
            f64::from(bounds.x) + logical_length("__canvas-text-x"),
            f64::from(bounds.y) + logical_length("__canvas-text-y"),
        ];
        let alignment = match node.int("__canvas-text-align") {
            Some(1) => Align::Center,
            Some(2) => Align::Right,
            Some(3) if rtl => Align::Right,
            Some(4) if !rtl => Align::Right,
            _ => Align::Left,
        };
        let baseline = match node.int("__canvas-text-baseline") {
            Some(1) => Baseline::Middle,
            Some(2) => Baseline::Alphabetic,
            Some(3) => Baseline::Bottom,
            _ => Baseline::Top,
        };
        let device_scale = self.canvas.transform().average_scale();
        let styled = self.text.canvas_text_paint(
            node,
            Paint::color(xrack_painter::Color::white()),
            device_scale,
        );
        let geometry_scale = styled.geometry_scale;
        let rebase = geometry_scale != 1.0;
        let [x, y] = if rebase {
            [0.0; 2]
        } else {
            anchor.map(|coordinate| coordinate as f32)
        };
        let line = if let Some(line) = self.text.canvas_text_line(
            text,
            &styled,
            node.boolean("__canvas-text-small-caps", false),
        )? {
            let font = self
                .text
                .context()
                .measure_font(&styled.paint)
                .map_err(|error| format!("cannot measure Canvas text baseline: {error}"))?;
            let start = match alignment {
                Align::Left => x,
                Align::Center => x - line.width * 0.5,
                Align::Right => x - line.width,
            };
            let baseline_y = y + match baseline {
                Baseline::Alphabetic => 0.0,
                Baseline::Top => font.ascender(),
                Baseline::Middle => font.ascender().midpoint(font.descender()),
                Baseline::Bottom => font.descender(),
            };
            Some((line, start, baseline_y))
        } else {
            None
        };
        let outline = logical_length("__canvas-text-outline-width") as f32;
        let synthetic_slant = line
            .as_ref()
            .is_some_and(|(line, _, _)| line.runs.iter().any(|run| run.shear_angle != 0.0));
        let (positioned, origin) = line
            .as_ref()
            .map_or((None, [x, y]), |(line, x, y)| (Some(line), [*x, *y]));
        let mut glyph_path = None;
        for (key, color_name, stroke) in [
            ("__canvas-fill-paint", "color", false),
            ("__canvas-stroke-paint", "__canvas-text-outline", true),
        ] {
            if stroke && outline <= 0.0 {
                continue;
            }
            let spec = match node.properties.get(key) {
                Some(xrack_runtime::PropertyRef::CanvasPaint(spec)) => Some(spec),
                _ => None,
            };
            let resolved = if let Some(spec) = spec {
                self.canvas_brush(node, bounds, content, spec)?
            } else {
                node.color(color_name)
                    .filter(|tint| tint.0 & 0xff != 0)
                    .map(|tint| (CanvasBrush::Local(Paint::color(color(tint))), content))
            };
            let Some((brush, clip)) = resolved else {
                continue;
            };
            let (paint, device) = match brush {
                CanvasBrush::Local(paint) => (paint, None),
                CanvasBrush::Device(brush) => {
                    (Paint::color(xrack_painter::Color::white()), Some(brush))
                }
            };
            let mut paint = self.text.canvas_text_paint(node, paint, device_scale).paint;
            paint.set_anti_alias(!node.boolean("__canvas-no-antialias", false));
            paint.set_text_align(alignment);
            paint.set_text_baseline(baseline);
            if stroke {
                paint = crate::items::vector::stroke_paint(node, outline, paint);
            }
            let positioned_brush = spec.is_some_and(|spec| {
                matches!(spec.mode, 2..=5) || !matches!(spec.brush, Brush::Solid(_))
            });
            if rebase
                || device.is_some()
                || node.boolean("__canvas-no-antialias", false)
                || (stroke && !paint.line_dash().is_empty())
                || (synthetic_slant && positioned_brush)
            {
                // Glyph atlas sampling smooths edges. Contours support hard
                // coverage, dashes, and brushes unaffected by synthetic slant.
                if glyph_path.is_none() {
                    let outline = self
                        .text
                        .canvas_text_positioned_path(text, &paint, origin, positioned)?;
                    glyph_path = Some(if rebase {
                        project_canvas_path(
                            &outline,
                            [
                                geometry_scale,
                                0.0,
                                0.0,
                                geometry_scale,
                                anchor[0],
                                anchor[1],
                            ],
                        )
                    } else {
                        outline
                    });
                }
                if let Some(path) = &glyph_path {
                    self.paint_group(clip, 1.0, |renderer| {
                        if let Some(brush) = &device {
                            return renderer.paint_device_canvas_path(
                                node,
                                path,
                                brush,
                                stroke.then_some((outline, false)),
                                false,
                            );
                        }
                        if stroke {
                            renderer.canvas.stroke_path(path, &paint);
                        } else {
                            renderer.canvas.fill_path(path, &paint);
                        }
                        Ok(())
                    })?;
                }
                continue;
            }
            if stroke {
                self.paint_group(clip, 1.0, |renderer| {
                    renderer.text.stroke_canvas_text(
                        &mut renderer.canvas,
                        text,
                        &paint,
                        origin,
                        positioned,
                    )
                })?;
                continue;
            }
            self.paint_group(clip, 1.0, |renderer| {
                let draw = |renderer: &mut Self, x, y, text: &str, paint: &Paint| {
                    renderer
                        .text
                        .fill_text(&mut renderer.canvas, x, y, text, paint)
                        .map_err(|error| format!("cannot paint Canvas text: {error}"))
                };
                if let Some((line, start, baseline_y)) = &line {
                    paint.set_text_align(Align::Left);
                    paint.set_text_baseline(Baseline::Alphabetic);
                    for run in &line.runs {
                        styled.apply_run(&mut paint, run);
                        if run.shear_angle != 0.0 {
                            renderer.canvas.save();
                            renderer.canvas.translate(*start + run.offset, *baseline_y);
                            renderer.canvas.skew_x(run.shear_angle);
                            let result = draw(renderer, 0.0, 0.0, &run.text, &paint);
                            renderer.canvas.restore();
                            result?;
                        } else {
                            draw(
                                renderer,
                                *start + run.offset,
                                *baseline_y,
                                &run.text,
                                &paint,
                            )?;
                        }
                    }
                } else {
                    draw(renderer, x, y, text, &paint)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

fn scale_canvas_text(node: &Node, bounds: Rect, unit: f64) -> Node {
    let mut text = node.clone();
    for name in [
        "font-size",
        "__canvas-text-x",
        "__canvas-text-y",
        "__canvas-text-outline-width",
        "stroke-dash-offset",
    ] {
        if let Some(xrack_runtime::PropertyRef::Length(Length(length))) = node.properties.get(name)
        {
            text.write_input(name, Length(length * unit));
        }
    }
    let dashes = match node.properties.get("stroke-dashes") {
        Some(xrack_runtime::PropertyRef::CanvasDashPattern(dashes)) => Some(
            dashes
                .iter()
                .map(|&length| (f64::from(length) * unit) as f32)
                .collect(),
        ),
        Some(xrack_runtime::PropertyRef::IntList(dashes)) => Some(
            dashes
                .iter()
                .map(|&length| (length as f64 * unit) as f32)
                .collect(),
        ),
        Some(xrack_runtime::PropertyRef::IntModel(dashes)) => Some(
            dashes
                .snapshot()
                .into_iter()
                .map(|length| (length as f64 * unit) as f32)
                .collect(),
        ),
        _ => None,
    };
    if let Some(dashes) = dashes {
        text.write_input(
            "stroke-dashes",
            xrack_runtime::PropertyValue::CanvasDashPattern(dashes),
        );
    }
    let [paint_unit, x, y] = canvas_path_paint_space(node).map(|value| value * unit);
    text.write_input(
        "__canvas-path-paint-space",
        xrack_runtime::Transform2D::from_coefficients([paint_unit, 0.0, 0.0, paint_unit, x, y]),
    );
    for (name, extent) in [
        ("__canvas-brush-rect-w", bounds.width),
        ("__canvas-brush-rect-h", bounds.height),
    ] {
        text.write_default_input(name, || f64::from(extent));
    }
    text
}

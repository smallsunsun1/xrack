//! Composite shadows, copied regions, and direct image replacements.

use super::*;

impl Renderer {
    pub(super) fn paint_canvas_blended_shadow(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        tint: xrack_runtime::Color,
        opacity: f32,
        blend: Option<BlendMode>,
        clip: Option<composite::CommandClip<'_>>,
    ) -> Result<(), String> {
        let Some(reach) = CanvasShadowReach::for_node(node, self.canvas.transform()) else {
            return Ok(());
        };
        if opacity == 0.0 {
            return Ok(());
        }
        let sigma = reach.blur * 0.5;
        let device_shift = (sigma > 0.0).then(|| {
            let pixels = reach.offset.map(f32::floor);
            let remainder = [reach.offset[0] - pixels[0], reach.offset[1] - pixels[1]];
            (pixels, remainder)
        });
        let mut draw_at_offset = |renderer: &mut Renderer, source: &Node, alpha| {
            renderer.canvas.save();
            let mut draw = |renderer: &mut Renderer| {
                // Shift the caster by whole pixels before blurring. The
                // filter below handles the fractional part of the offset.
                let offset = device_shift.map_or(reach.offset, |(pixels, _)| pixels);
                renderer.offset_canvas_shadow(offset);
                renderer.canvas.set_global_alpha(alpha);
                renderer.paint_canvas_shadow_caster(source, layout, path, frame, in_layout)
            };
            let result = if let Some(clip) = clip {
                clip.paint(renderer, draw)
            } else {
                draw(renderer)
            };
            renderer.canvas.restore();
            result
        };
        if reach.blur == 0.0
            && blend.is_none()
            && let Some(alpha) = canvas_solid_alpha(node)
        {
            if alpha == 0.0 {
                return Ok(());
            }
            return draw_at_offset(self, &canvas_geometry_paint(node, tint), opacity * alpha);
        }

        let tint = color(tint);
        let mut filters = Vec::with_capacity(3);
        if let Some((_, [dx, dy])) = device_shift {
            filters.push(ImageFilter::gaussian_blur(sigma));
            if dx != 0.0 || dy != 0.0 {
                filters.push(ImageFilter::Offset { dx, dy });
            }
        }
        filters.push(ImageFilter::ColorMatrix {
            matrix: [
                0.0, 0.0, 0.0, 0.0, tint.r, 0.0, 0.0, 0.0, 0.0, tint.g, 0.0, 0.0, 0.0, 0.0, tint.b,
                0.0, 0.0, 0.0, tint.a, 0.0,
            ],
        });
        let mut effects = LayerEffects::new().with_filters(&filters);
        if let Some(blend) = blend {
            effects = effects.with_blend(blend);
        }
        let mut draw = |renderer: &mut Renderer| {
            // The layer uses the authored opacity. A blurred caster draws
            // into the padded layer, so the clip applies after the filter.
            renderer.canvas.set_global_alpha(opacity);
            renderer.with_paint_layer(&effects, |renderer, captured| {
                if captured {
                    draw_at_offset(renderer, node, 1.0)
                } else {
                    Err("Canvas shadow exceeds the offscreen layer budget".into())
                }
            })
        };
        if blend.is_some() && sigma == 0.0 {
            return draw(self);
        }
        let Some(ink) = composite::ink_bounds(node, layout) else {
            return draw(self);
        };
        let mut ink = crate::canvas_transform(&self.canvas).map_rect(ink);
        ink.x += reach.offset[0];
        ink.y += reach.offset[1];
        // Bound filtered stores by the displaced ink and enough margin for
        // the blur pyramid, even on a large Canvas with no authored clip.
        let reach = if sigma > 0.0 { 4.0 * sigma + 4.0 } else { 2.0 };
        let target = ink.inset(-reach).intersect(Rect::new(
            0.0,
            0.0,
            self.canvas.width() as f32,
            self.canvas.height() as f32,
        ));
        // A crop or retained tile can miss the entire shadow. An empty
        // filter store in that case does not require an allocation.
        if target.width <= 0.0 || target.height <= 0.0 {
            return Ok(());
        }
        let bounds = crate::image::canvas_source_bounds(&self.canvas, target);
        self.paint_group(bounds, 1.0, draw)
    }

    pub(super) fn offset_canvas_shadow(&mut self, [x, y]: [f32; 2]) {
        let mut transform = self.canvas.transform();
        transform.0[4] += x;
        transform.0[5] += y;
        self.canvas.reset_transform();
        self.canvas.set_transform(&transform);
    }

    pub(super) fn paint_canvas_shadow_caster(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let Some((source, leaf, local_transform)) = canvas_shadow_primitive(node, layout) else {
            return self.paint_canvas_element(node, layout, path, frame, in_layout);
        };
        self.canvas.save();
        let transform = local_transform.then(crate::canvas_transform(&self.canvas));
        crate::transform::set_canvas_transform(&mut self.canvas, transform);
        // Use the prepared primitive's geometry with the displaced target's
        // bounds. The source's layout clip can be empty even if its shadow
        // lands on the canvas. The active GPU clip still caps actual writes.
        let mut leaf = leaf.clone();
        leaf.visible = true;
        leaf.clip = crate::image::canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let depth = path.len();
        path.push(0);
        if node.children[0].boolean("__canvas-command-state", false) {
            path.push(0);
        }
        let result = if has_effects(source) {
            self.paint_canvas_effects(source, &leaf, path, frame, in_layout)
        } else {
            self.paint_canvas_element(source, &leaf, path, frame, in_layout)
        };
        path.truncate(depth);
        self.canvas.restore();
        result
    }

    pub(super) fn paint_canvas_copy(
        &mut self,
        opacity: f32,
        coverage_opacity: f32,
        mut draw: impl FnMut(&mut Self, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        // Copy computes D * (1 - coverage) + source * coverage.
        self.canvas.set_global_alpha(coverage_opacity);
        self.canvas
            .global_composite_operation(CompositeOperation::DestinationOut);
        draw(self, true)?;
        self.canvas.set_global_alpha(opacity);
        self.canvas
            .global_composite_operation(CompositeOperation::Lighter);
        draw(self, false)
    }

    pub(super) fn paint_canvas_element(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let previous_batching = std::mem::replace(&mut self.display_batching, false);
        let inline = self.inline_target.take();
        let result = self.paint_element(
            node,
            layout,
            path,
            PaintFrame {
                damage: None,
                ..frame
            },
            in_layout,
        );
        self.inline_target = inline;
        self.display_batching = previous_batching;
        result
    }

    pub(super) fn paint_local_canvas_rectangle(
        &mut self,
        blend: i64,
        bounds: Rect,
        tint: xrack_painter::Color,
        antialias: bool,
    ) -> bool {
        if !matches!(blend, 6 | 10 | 23) && !(matches!(blend, 2 | 3 | 8) && tint.a == 1.0) {
            return false;
        }
        self.canvas.set_global_alpha(1.0);
        let mut path = Path::new();
        path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        let draw = |canvas: &mut xrack_painter::Canvas<_>, color| {
            canvas.fill_path(&path, &Paint::color(color).with_anti_alias(antialias));
        };
        match blend {
            6 | 10 | 23 => {
                // Erase by coverage independently of the source alpha before
                // adding the source for Copy. DestinationIn erases C * (1-Sa).
                let alpha = if blend == 6 { 1.0 - tint.a } else { 1.0 };
                self.canvas
                    .global_composite_operation(CompositeOperation::DestinationOut);
                draw(
                    &mut self.canvas,
                    xrack_painter::Color::rgbaf(0.0, 0.0, 0.0, alpha),
                );
                if blend == 10 && tint.a > 0.0 {
                    self.canvas
                        .global_composite_operation(CompositeOperation::Lighter);
                    draw(&mut self.canvas, tint);
                }
            }
            _ => {
                // With an opaque source, the sampled source alpha is coverage.
                let (source, destination) = opaque_canvas_blend(blend);
                self.canvas.global_composite_blend_func(source, destination);
                draw(&mut self.canvas, tint);
            }
        }
        true
    }

    pub(super) fn paint_canvas_box_shadow(
        &mut self,
        effect: &Node,
        layout: &LayoutNode,
        blur: f32,
        tint: xrack_runtime::Color,
    ) -> Result<bool, String> {
        let Some((primitive, layout, transform)) = canvas_shadow_primitive(effect, layout) else {
            return Ok(false);
        };
        let offset = ["__canvas-shadow-local-x", "__canvas-shadow-local-y"]
            .map(|name| effect.length(name).unwrap_or_default());
        let shadow = if let Some(fill) = solid_rectangle_color(primitive, layout) {
            crate::items::canvas_shadow::box_shadow(layout.bounds, offset, blur, |_, _| {
                fill.0 as u8
            })
        } else if !primitive.properties.contains_key("__canvas-image-rect-w")
            && let Some(xrack_runtime::PropertyRef::TextureData2D(data)) =
                primitive.properties.get("__canvas-bitmap")
            && let Some(pixels) = data.pixel_image()
            && !pixels.size().contains(&0)
        {
            let presentation = ImagePresentation::for_node(primitive, pixels.size(), false);
            let placement = presentation.placement(layout.bounds);
            if presentation.region != ImageRegion::full(pixels.size())
                || placement.repeat != [false; 2]
            {
                return Ok(false);
            }
            crate::items::canvas_shadow::image_box_shadow(placement.pattern, &pixels, offset, blur)
        } else {
            None
        };
        let Some((bounds, rgba)) = shadow else {
            return Ok(false);
        };
        let [w, h] = [bounds.width as u32, bounds.height as u32];
        if u32::max(w, h) > self.device.limits().max_texture_dimension_2d {
            return Ok(false);
        }
        let pixels = TextureData2D::from_rgba8(i64::from(w), i64::from(h), rgba)
            .pixel_image()
            .ok_or("invalid Canvas shadow mask")?;
        let texture = self.images.canvas_bitmap_texture(
            &mut self.canvas,
            pixels,
            ImageRegion::full([w, h]),
            ImageFlags::empty(),
        )?;
        self.canvas.save();
        let transform = transform.then(crate::canvas_transform(&self.canvas));
        crate::transform::set_canvas_transform(&mut self.canvas, transform);
        let mut path = Path::new();
        path.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        self.canvas.fill_path(
            &path,
            &Paint::image_tint(
                texture,
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                0.0,
                color(tint),
            )
            .with_anti_alias(false),
        );
        self.canvas.restore();
        Ok(true)
    }

    pub(super) fn paint_sharp_rectangle_shadow(
        &mut self,
        effect: &Node,
        layout: &LayoutNode,
        [x, y]: [f32; 2],
        tint: xrack_runtime::Color,
    ) -> bool {
        let Some((bounds, fill)) = solid_canvas_rectangle(effect, layout) else {
            return false;
        };
        let mut tint = color(tint);
        tint.a *= color(fill).a;
        let mut path = Path::new();
        path.rect(bounds.x + x, bounds.y + y, bounds.width, bounds.height);
        // Composite only the rectangle. A padded shadow texture affects
        // unrelated destination pixels for operators such as Copy.
        self.canvas.fill_path(
            &path,
            &Paint::color(tint).with_anti_alias(!effect.boolean("__canvas-no-antialias", false)),
        );
        true
    }

    pub(super) fn replace_canvas_pixels(
        &mut self,
        pixels: Arc<xrack_runtime::scene3d::MeshImage>,
        source: [u32; 2],
        bounds: Rect,
        visible: Rect,
        extend_edge_texels: bool,
    ) -> Result<(), String> {
        let area = bounds.intersect(visible);
        if area.width <= 0.0 || area.height <= 0.0 {
            return Ok(());
        }
        let [width, height] = pixels.size();
        let start = [
            (area.x - bounds.x).floor() as u32,
            (area.y - bounds.y).floor() as u32,
        ];
        let end = [
            ((area.x - bounds.x) + area.width).ceil() as u32,
            ((area.y - bounds.y) + area.height).ceil() as u32,
        ];
        let available = [
            width.saturating_sub(source[0]).min(bounds.width as u32),
            height.saturating_sub(source[1]).min(bounds.height as u32),
        ];
        let size = [
            end[0].min(available[0]).saturating_sub(start[0]),
            end[1].min(available[1]).saturating_sub(start[1]),
        ];
        let limit = self.device.limits().max_texture_dimension_2d;
        let side = limit.min(PIXEL_READ_TILE_SIDE);
        let split = size.into_iter().any(|edge| edge > side);
        let padding = u32::from(split && limit > 2);
        let side = limit.saturating_sub(2 * padding).min(side);
        // The separate coverage mask will trim this extension. Sampling
        // beyond just the outside edges keeps their texels available even
        // where the device pixel's center is outside the replaced rectangle.
        let footprint = if extend_edge_texels {
            crate::image::canvas_source_bounds(&self.canvas, Rect::new(0.0, 0.0, 2.0, 2.0))
        } else {
            Rect::default()
        };
        self.canvas
            .global_composite_operation(CompositeOperation::Copy);
        for CanvasSnapshotTile {
            size: [width, height],
            offset: [x, y],
        } in pixel_tiles(size, side)
        {
            let x = start[0] + x;
            let y = start[1] + y;
            // A pixel center can land exactly on a tile edge after a
            // reflection. Let either tile sample both neighbors there.
            let upload_x = x.saturating_sub(padding);
            let upload_y = y.saturating_sub(padding);
            let region = ImageRegion {
                x: source[0] + upload_x,
                y: source[1] + upload_y,
                width: (x + width + padding).min(available[0]) - upload_x,
                height: (y + height + padding).min(available[1]) - upload_y,
            };
            let image = self.images.canvas_bitmap_texture(
                &mut self.canvas,
                pixels.clone(),
                region,
                ImageFlags::NEAREST,
            )?;
            let left = if x == 0 { footprint.width } else { 0.0 };
            let top = if y == 0 { footprint.height } else { 0.0 };
            let right = if x + width == available[0] {
                footprint.width
            } else {
                0.0
            };
            let bottom = if y + height == available[1] {
                footprint.height
            } else {
                0.0
            };
            let [x, y] = [bounds.x + x as f32, bounds.y + y as f32];
            let paint = Paint::image(
                image,
                bounds.x + upload_x as f32,
                bounds.y + upload_y as f32,
                region.width as f32,
                region.height as f32,
                0.0,
                1.0,
            )
            .with_anti_alias(false);
            let mut path = Path::new();
            path.rect(
                x - left,
                y - top,
                width as f32 + left + right,
                height as f32 + top + bottom,
            );
            self.canvas.fill_path(&path, &paint);
        }
        Ok(())
    }
}

fn canvas_shadow_primitive<'a>(
    effect: &'a Node,
    layout: &'a LayoutNode,
) -> Option<(
    &'a Node,
    &'a LayoutNode,
    xrack_layout::Transform2D<xrack_layout::LayoutSpace, xrack_layout::LayoutSpace>,
)> {
    let ([first], [layout]) = (effect.children.as_slice(), layout.children.as_slice()) else {
        return None;
    };
    if !first.boolean("__canvas-command-state", false) {
        return Some((first, layout, xrack_layout::Transform2D::IDENTITY));
    }
    let ([primitive], [child]) = (first.children.as_slice(), layout.children.as_slice()) else {
        return None;
    };
    Some((primitive, child, layout.local_transform()))
}

pub(super) fn solid_canvas_rectangle(
    effect: &Node,
    layout: &LayoutNode,
) -> Option<(Rect, xrack_runtime::Color)> {
    let ([node], [layout]) = (effect.children.as_slice(), layout.children.as_slice()) else {
        return None;
    };
    solid_rectangle_color(node, layout).map(|fill| (layout.bounds, fill))
}

fn solid_rectangle_color(node: &Node, layout: &LayoutNode) -> Option<xrack_runtime::Color> {
    if node.kind != ItemKind::Rectangle
        || !node.children.is_empty()
        || !layout.local_transform().is_identity()
        || node.length("border-width").unwrap_or_default() != 0.0
        || node.length("border-radius").unwrap_or_default() != 0.0
    {
        return None;
    }
    node.color("background")
}

pub(super) fn composite(blend: i64) -> CompositeOperation {
    match blend {
        2 => CompositeOperation::SourceIn,
        3 => CompositeOperation::SourceOut,
        4 => CompositeOperation::Atop,
        5 => CompositeOperation::DestinationOver,
        6 => CompositeOperation::DestinationIn,
        7 => CompositeOperation::DestinationOut,
        8 => CompositeOperation::DestinationAtop,
        9 => CompositeOperation::Lighter,
        10 => CompositeOperation::Copy,
        11 => CompositeOperation::Xor,
        _ => CompositeOperation::SourceOver,
    }
}

pub(super) fn blend_mode(blend: i64) -> Option<BlendMode> {
    Some(match blend {
        12 => BlendMode::Multiply,
        13 => BlendMode::Screen,
        14 => BlendMode::Overlay,
        15 => BlendMode::Darken,
        16 => BlendMode::Lighten,
        17 => BlendMode::ColorDodge,
        18 => BlendMode::ColorBurn,
        19 => BlendMode::HardLight,
        20 => BlendMode::SoftLight,
        21 => BlendMode::Difference,
        22 => BlendMode::Exclusion,
        _ => return None,
    })
}

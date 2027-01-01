//! Resolve transforms, clipping, and primitive paint operations per command.

use super::*;

impl Renderer {
    pub(super) fn paint_canvas_command(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<(), String> {
        let pixel_replacement = node.properties.contains_key("__canvas-pixels");
        let blend = if pixel_replacement {
            10
        } else {
            node.int("__canvas-blend").unwrap_or_default()
        };
        let shadow = node.color("__canvas-shadow-color");
        let shadow_reach =
            shadow.and_then(|_| CanvasShadowReach::for_node(node, self.canvas.transform()));
        let shadow = shadow_reach.and(shadow);
        let sharp_shadow = shadow_reach.is_some_and(|reach| reach.blur == 0.0);
        let sharp_source_over = blend <= 1 && sharp_shadow;
        let viewport_blend =
            blend <= 11 && self.canvas_source_touches_fractional_edge(node, layout);
        if ((2..23).contains(&blend)
            || blend <= 1
                && (viewport_blend || node.properties.contains_key("__canvas-paint-alpha")))
            && let Some([fill, stroke]) = split_canvas_paints(node)
        {
            self.paint_canvas_effects(&fill, layout, path, frame, in_layout)?;
            return self.paint_canvas_effects(&stroke, layout, path, frame, in_layout);
        }
        if let Some(key) = node.text("__canvas-history-image") {
            if let Some(texture) = self
                .canvas_viewports
                .replay(key)
                .and_then(|viewport| viewport.raster_on(&self.device))
            {
                let bounds = layout.bounds;
                let mut presentation =
                    ImagePresentation::for_node(node, [texture.width(), texture.height()], false);
                presentation.antialiasing = false;
                return self.paint_group(layout.clip_rect(bounds), 1.0, |renderer| {
                    crate::image::draw_live_texture(
                        &mut renderer.canvas,
                        texture,
                        bounds,
                        presentation,
                        crate::image::Colorize::Original,
                    )
                });
            }
            return Ok(());
        }
        if node.boolean("__canvas-content", false)
            && let Some(viewport) = self.canvas_surface_viewport.take()
        {
            return self
                .paint_canvas_surface_viewport(node, layout, path, frame, in_layout, viewport);
        }
        if let Some((width, height)) = node
            .length("__canvas-tile-width")
            .zip(node.length("__canvas-tile-height"))
            && self.paint_canvas_tiles(node, layout, path, frame, [width, height])?
        {
            return Ok(());
        }
        if (node.boolean("__canvas-threaded", false) || node.boolean("__canvas-cooperative", false))
            && self.paint_canvas_surface(node, layout, path, frame, in_layout)?
        {
            return Ok(());
        }
        self.record_canvas_strategy(node, CanvasRenderStrategy::Immediate);
        let bounds = layout.bounds;
        // A draw wholly outside the viewport must not alter the visible
        // fraction of a pixel when the layer is clipped at composition.
        if self.canvas_layer_capture
            && shadow.is_none()
            && composite::blend_cuts_destination(blend)
            && composite::ink_bounds(node, layout).is_some_and(|ink| {
                let visible = ink.intersect(layout.clip);
                visible.width <= 0.0 || visible.height <= 0.0
            })
        {
            return Ok(());
        }
        let image_rect = canvas_image_rect(node, bounds);
        let text = node.boolean("__canvas-text", false);
        let mut content = if self.canvas_layer_capture
            || text
            || image_rect.is_some()
            || node.boolean("__canvas-path", false)
        {
            // The GPU carries the Canvas and authored path clips. The
            // viewport clip of an isolated Canvas applies at composition.
            self.canvas_target_bounds()
        } else if uses_ancestor_clip(node) {
            layout.clip
        } else {
            layout.clip.intersect(bounds)
        };
        let command_clip = node.length("__canvas-clip-w").map(|width| {
            Rect::new(
                bounds.x + node.length("__canvas-clip-x").unwrap_or_default(),
                bounds.y + node.length("__canvas-clip-y").unwrap_or_default(),
                width,
                node.length("__canvas-clip-h").unwrap_or_default(),
            )
        });
        let opacity = node
            .float("__canvas-paint-alpha")
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if self.canvas_composite_target.as_ref().is_some_and(|target| {
            viewport_blend
                || !pixel_replacement
                    && (composite::needs_target(node)
                        || target.has_fractional_viewport()
                            && composite::blend_cuts_destination(blend))
        }) {
            return self.paint_group(content, 1.0, |renderer| {
                renderer.paint_canvas_local_composite(
                    node,
                    layout,
                    path,
                    frame,
                    in_layout,
                    opacity,
                    blend,
                    command_clip,
                )
            });
        }
        // The command's clip belongs to the displaced caster. For a tinted
        // SourceOver shadow, capture it with the ink instead of applying it
        // to the layer quad at composition time.
        let shadow = if sharp_source_over {
            if let Some(tint) = shadow {
                self.paint_group(content, 1.0, |renderer| {
                    renderer.paint_canvas_blended_shadow(
                        node,
                        layout,
                        path,
                        frame,
                        in_layout,
                        tint,
                        opacity,
                        None,
                        Some(composite::CommandClip {
                            node,
                            bounds,
                            rectangle: command_clip,
                        }),
                    )
                })?;
            }
            None
        } else {
            shadow
        };
        if let Some(clip) = command_clip {
            content = content.intersect(clip);
        }
        self.paint_group(content, 1.0, |renderer| {
            if let Some(result) =
                renderer.paint_canvas_primitive(node, layout, frame, in_layout, content)
            {
                return result;
            }
            if !renderer.clip_canvas_paths(node, bounds)? {
                return Ok(());
            }

            if (!renderer.canvas_layer_capture
                && node.boolean("__canvas-content", false)
                && renderer.canvas_viewport_clip().is_some())
                || (node.boolean("__canvas-layer", false)
                    && node.children.iter().any(composite::needs_target))
            {
                return renderer.paint_canvas_composite_group(|renderer| {
                    renderer.paint_canvas_element(node, layout, path, frame, in_layout)
                });
            }
            let local_blend = node.boolean("__canvas-local-blend", false);
            let advanced_blend = blend_mode(blend);
            if local_blend
                && shadow.is_none()
                && let Some((bounds, fill)) = solid_canvas_rectangle(node, layout)
            {
                let mut tint = color(fill);
                tint.a *= opacity;
                let anti_alias = !node.boolean("__canvas-no-antialias", false);
                if renderer.paint_local_canvas_rectangle(blend, bounds, tint, anti_alias) {
                    return Ok(());
                }
            }
            if shadow.is_none()
                && matches!(blend, 2 | 3 | 6 | 8)
                && let Some(alpha) = canvas_solid_alpha(node)
            {
                let alpha = alpha * opacity;
                if blend == 6 {
                    // DestinationIn keeps D * (1 - coverage + source_alpha * coverage).
                    if alpha < 1.0 {
                        renderer.canvas.set_global_alpha(1.0 - alpha);
                        renderer
                            .canvas
                            .global_composite_operation(CompositeOperation::DestinationOut);
                        renderer.paint_canvas_element(
                            &canvas_coverage(node),
                            layout,
                            path,
                            frame,
                            in_layout,
                        )?;
                    }
                    return Ok(());
                }
                if alpha == 1.0 {
                    // For an opaque paint the fragment alpha is precisely geometry coverage.
                    let (source, destination) = opaque_canvas_blend(blend);
                    renderer.canvas.set_global_alpha(1.0);
                    renderer
                        .canvas
                        .global_composite_blend_func(source, destination);
                    return renderer.paint_canvas_element(node, layout, path, frame, in_layout);
                }
            }
            if blend == 10 {
                let sharp_shadow_alpha = if sharp_shadow {
                    canvas_solid_alpha(node)
                } else {
                    None
                };
                if shadow.is_none() || sharp_shadow_alpha.is_some() {
                    if let Some(((shadow, reach), alpha)) =
                        shadow.zip(shadow_reach).zip(sharp_shadow_alpha)
                    {
                        if alpha > 0.0 && opacity > 0.0 {
                            let shadow_node = canvas_geometry_paint(node, shadow);
                            renderer.canvas.save();
                            renderer.offset_canvas_shadow(reach.offset);
                            let coverage = canvas_coverage(&shadow_node);
                            let result = renderer.paint_canvas_copy(
                                opacity * alpha,
                                opacity * alpha,
                                |renderer, mask| {
                                    renderer.paint_canvas_shadow_caster(
                                        if mask { &coverage } else { &shadow_node },
                                        layout,
                                        path,
                                        frame,
                                        in_layout,
                                    )
                                },
                            );
                            renderer.canvas.restore();
                            result?;
                        }
                    }
                    let coverage = canvas_coverage(node);
                    return renderer.paint_canvas_copy(opacity, 1.0, |renderer, mask| {
                        renderer.paint_canvas_element(
                            if mask { &coverage } else { node },
                            layout,
                            path,
                            frame,
                            in_layout,
                        )
                    });
                }
            }
            if blend == 23 {
                renderer.canvas.set_global_alpha(1.0);
            } else if node.properties.contains_key("__canvas-paint-alpha") {
                renderer.canvas.set_global_alpha(opacity);
            }
            renderer.canvas.global_composite_operation(if blend == 23 {
                CompositeOperation::DestinationOut
            } else {
                composite(blend)
            });
            let shadow = if let Some((tint, blend)) = shadow.zip(advanced_blend) {
                // The shadow and the foreground each blend against the target.
                // The foreground must see the destination after the shadow.
                renderer.paint_canvas_blended_shadow(
                    node,
                    layout,
                    path,
                    frame,
                    in_layout,
                    tint,
                    opacity,
                    Some(blend),
                    None,
                )?;
                None
            } else {
                shadow
            };
            // The direct Porter-Duff operators retain the destination
            // when coverage is zero. Use the same coverage path with or
            // without a shadow, including at fractional rectangular clips.
            let canvas_layer = node.boolean("__canvas-layer", false);
            let isolated = advanced_blend.is_some() || canvas_layer;
            let mut draw_source = |renderer: &mut Self| {
                let previous_shadow = renderer.canvas_shadow;
                if let Some((shadow, active)) = shadow.zip(shadow_reach) {
                    let painted = if active.blur > 0.0 && blend <= 1 {
                        let authored_blur =
                            canvas_shadow_length(node, "__canvas-shadow-blur") as f32;
                        authored_blur > 0.0
                            && authored_blur.is_finite()
                            && renderer.paint_canvas_box_shadow(
                                node,
                                layout,
                                authored_blur,
                                shadow,
                            )?
                    } else if local_blend && active.blur == 0.0 {
                        let offset = ["__canvas-shadow-x", "__canvas-shadow-y"]
                            .map(|name| canvas_shadow_length(node, name) as f32);
                        offset.iter().all(|value| value.is_finite())
                            && renderer.paint_sharp_rectangle_shadow(node, layout, offset, shadow)
                    } else {
                        false
                    };
                    if !painted {
                        renderer.canvas.set_shadow_color(color(shadow));
                        renderer.canvas.set_shadow_blur(active.blur);
                        renderer
                            .canvas
                            .set_shadow_offset(active.offset[0], active.offset[1]);
                        renderer.canvas_shadow = Some(active);
                    }
                }
                let coverage;
                let source = if blend == 23 {
                    coverage = canvas_coverage(node);
                    &coverage
                } else {
                    node
                };
                let result = renderer.paint_canvas_element(source, layout, path, frame, in_layout);
                renderer.canvas_shadow = previous_shadow;
                result
            };
            if isolated {
                let mut effects = LayerEffects::new();
                if let Some(mode) = advanced_blend {
                    effects = effects.with_blend(mode);
                }
                renderer.with_paint_layer(&effects, |renderer, captured| {
                    if captured && canvas_layer {
                        renderer.with_canvas_layer_capture(draw_source)
                    } else if captured {
                        draw_source(renderer)
                    } else {
                        Err("Canvas composition exceeds the offscreen layer budget".into())
                    }
                })
            } else {
                draw_source(renderer)
            }
        })
    }

    pub(super) fn paint_canvas_primitive(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        in_layout: bool,
        content: Rect,
    ) -> Option<Result<(), String>> {
        let bounds = layout.bounds;
        let image_rect = canvas_image_rect(node, bounds);
        if let Some(xrack_runtime::PropertyRef::TextureData2D(data)) =
            node.properties.get("__canvas-bitmap")
            && let Some(pixels) = data.pixel_image()
        {
            let target = self.canvas_source_target();
            let presentation = ImagePresentation::for_node(node, pixels.size(), in_layout);
            let (bounds, presentation) = if let Some(rect) = image_rect {
                let clip = crate::image::canvas_source_bounds(&self.canvas, target);
                (
                    canvas_image_draw_bounds(rect),
                    presentation.with_canvas_sampling(rect, clip),
                )
            } else {
                (bounds, presentation)
            };
            if node.boolean("__canvas-image-coverage", false) {
                crate::image::draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
                return Some(Ok(()));
            }
            let texture_limit = self.device.limits().max_texture_dimension_2d;
            return Some(self.images.draw_canvas_bitmap(
                &mut self.canvas,
                pixels,
                bounds,
                presentation,
                texture_limit,
                target,
            ));
        }
        if let Some(rect) = image_rect {
            return Some(self.paint_canvas_projected_image(
                node,
                rect,
                frame.scale * layout.world_transform().max_scale(),
            ));
        }
        if let Some((pixels, source)) = canvas_pixel_source(node) {
            return Some(self.replace_canvas_pixels(pixels, source, bounds, content, false));
        }
        if node.boolean("__canvas-text", false) {
            return Some(self.paint_canvas_text(node, layout, content));
        }
        if node.properties.contains_key("__canvas-fill-paint")
            || node.properties.contains_key("__canvas-stroke-paint")
            || node.properties.contains_key("__canvas-path-paint-space")
            || node.properties.contains_key("__canvas-projected-fill")
            || node.properties.contains_key("__canvas-projected-stroke")
            || node
                .properties
                .contains_key("__canvas-path-projected-paint")
        {
            return Some(self.paint_canvas_path(node, bounds, content));
        }
        None
    }

    fn paint_canvas_projected_image(
        &mut self,
        node: &Node,
        rect: [f64; 4],
        scale: f32,
    ) -> Result<(), String> {
        use crate::image::{
            Colorize, canvas_source_bounds, draw_canvas_image_coverage, draw_live_texture,
        };

        let bounds = canvas_image_draw_bounds(rect);
        let clip = canvas_source_bounds(&self.canvas, self.canvas_source_target());
        let coverage = node.boolean("__canvas-image-coverage", false);
        if let Some(texture) = node
            .image_texture_input()
            .and_then(|name| self.scene3d.item_color_texture(name))
        {
            let texture = self.viewport_display_texture(texture);
            let size = [texture.width(), texture.height()];
            let presentation =
                ImagePresentation::for_node(node, size, false).with_canvas_sampling(rect, clip);
            if coverage {
                draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
                return Ok(());
            }
            return draw_live_texture(
                &mut self.canvas,
                texture,
                bounds,
                presentation,
                Colorize::Original,
            );
        }
        if let Some(asset) = node.image_asset("source") {
            let size = asset.size();
            let mut presentation = ImagePresentation::for_node(node, size, false);
            if let Some(window) = asset.sampling_region() {
                presentation = presentation.with_sampling_window(size, window);
            }
            let presentation = if asset.pixels().is_some_and(|pixels| pixels.edges.is_some()) {
                presentation.with_visible_clip(clip)
            } else {
                presentation.with_canvas_sampling(rect, clip)
            };
            if coverage {
                draw_canvas_image_coverage(&mut self.canvas, bounds, presentation);
                return Ok(());
            }
            return self.images.draw(
                &mut self.canvas,
                &asset,
                bounds,
                scale,
                presentation,
                Colorize::Original,
            );
        }
        Ok(())
    }

    pub(super) fn clip_canvas_paths(&mut self, node: &Node, bounds: Rect) -> Result<bool, String> {
        for clip in node.strings("__canvas-clips") {
            let rule = if clip.starts_with('1') {
                FillRule::EvenOdd
            } else {
                FillRule::NonZero
            };
            let commands = clip.get(1..).unwrap_or_default();
            let transform = self.canvas.transform();
            let source = parse_path(commands)
                .and_then(|source| {
                    if source.as_ref().is_some_and(|path| {
                        path.points().iter().any(|p| {
                            crate::items::vector::projected_canvas_coordinate_is_wide(
                                transform,
                                bounds.x + p.x,
                                bounds.y + p.y,
                            )
                        })
                    }) {
                        Err("Canvas clip requires clipping in drawing space".to_owned())
                    } else {
                        Ok(source)
                    }
                })
                .or_else(|_| {
                    let transform = self.canvas.transform();
                    let target = self.canvas_source_target();
                    let placement = xrack_runtime::Transform2D::translation(
                        Length(f64::from(bounds.x)),
                        Length(f64::from(bounds.y)),
                    );
                    let fill_clip =
                        crate::items::vector::canvas_fill_clip(target, placement, transform);
                    let source = parse_canvas_path(
                        commands,
                        |contour| {
                            crate::items::vector::canvas_contour_may_touch(
                                contour,
                                target,
                                transform,
                                |x, y| [f64::from(bounds.x) + x, f64::from(bounds.y) + y],
                            )
                        },
                        Some(fill_clip),
                    )?;
                    let limit = crate::items::vector::DRAWABLE_COORDINATE_LIMIT;
                    if source.as_ref().is_some_and(|path| {
                        path.points().iter().any(|p| {
                            let (x, y) = transform.transform_point(bounds.x + p.x, bounds.y + p.y);
                            !(x.abs() <= limit && y.abs() <= limit)
                        })
                    }) {
                        return Err("Canvas clip coordinates exceed the drawable range".to_owned());
                    }
                    Ok(source)
                })?;
            let Some(source) = source else {
                return Ok(false);
            };
            if node.boolean("__canvas-no-antialias", false) {
                if !clip_canvas_without_antialiasing(&mut self.canvas, source, bounds, rule)? {
                    return Ok(false);
                }
                continue;
            }
            let mut path = Path::new();
            for segment in vector_segments(&source) {
                match segment {
                    VectorSegment::MoveTo([x, y]) => path.move_to(bounds.x + x, bounds.y + y),
                    VectorSegment::LineTo([x, y]) => path.line_to(bounds.x + x, bounds.y + y),
                    VectorSegment::QuadTo([x1, y1], [x, y]) => {
                        path.quad_to(bounds.x + x1, bounds.y + y1, bounds.x + x, bounds.y + y);
                    }
                    VectorSegment::CubicTo([x1, y1], [x2, y2], [x, y]) => path.bezier_to(
                        bounds.x + x1,
                        bounds.y + y1,
                        bounds.x + x2,
                        bounds.y + y2,
                        bounds.x + x,
                        bounds.y + y,
                    ),
                    VectorSegment::Close => path.close(),
                }
            }
            self.canvas.clip_path(&path, rule);
        }

        Ok(true)
    }
}

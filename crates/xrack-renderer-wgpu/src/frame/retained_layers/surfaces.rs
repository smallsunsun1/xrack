//! Admit and capture cached window surfaces and viewports.

use super::*;

impl Renderer {
    pub(crate) fn cached_window_layer(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        in_layout: bool,
        frame: PaintFrame<'_>,
    ) -> Option<WindowLayer> {
        if Self::exact_masked_group(node, layout, frame) {
            return self.cached_masked_group(node, layout, path, in_layout, frame);
        }
        let bounds = layout.bounds;
        let opacity = node.opacity();
        let full_coverage = layout.clip.x <= bounds.x
            && layout.clip.y <= bounds.y
            && layout.clip.x + layout.clip.width >= bounds.x + bounds.width
            && layout.clip.y + layout.clip.height >= bounds.y + bounds.height;
        let hinted = node.boolean("cache-rendering-hint", false);
        let whole_group =
            hinted || Self::can_composite_exact_opacity(node, layout, frame.scale, opacity);
        if !(whole_group || Self::can_cache_window_surface(node, layout, frame.scale))
            || !opacity.is_finite()
            || layout.allows_overflow()
            || !layout.local_transform().is_identity()
            || layout.table_pane_clip().is_some()
            || !full_coverage && !can_crop_sampled_layer(layout, frame.scale)
        {
            return None;
        }
        let owner = self.opacity_owner(path);
        if fractional_window_surface(layout) && !whole_group {
            let placement = LayerPlacement {
                bounds,
                scale: frame.scale,
            };
            let matches_phase = |layer: &OpacityLayer| {
                layer.surface_only
                    && (LayerPlacement {
                        bounds: layer.captured_layout.bounds,
                        scale: layer.scale,
                    })
                    .preserves_surface_raster(placement)
                    && layer
                        .node
                        .same_paint_inputs(node, PaintComparison::PositionResolved)
                    && layer.palette == frame.theme
                    && layer.in_layout == in_layout
                    && same_window_surface_layout(&layer.captured_layout, layout)
            };
            if !self
                .retained_layers
                .opacity
                .get(&owner)
                .is_some_and(&matches_phase)
                && self
                    .retained_layers
                    .alternate_opacity
                    .get(&owner)
                    .is_some_and(&matches_phase)
            {
                if let Some(mut layer) = self.retained_layers.alternate_opacity.remove(&owner) {
                    layer.last_frame = self.retained_layers.frame_number;
                    if let Some(mut previous) =
                        self.retained_layers.opacity.insert(owner.clone(), layer)
                    {
                        previous.last_frame = self.retained_layers.frame_number;
                        self.retained_layers
                            .alternate_opacity
                            .insert(owner.clone(), previous);
                    }
                }
            }
        }
        let layer = self.retained_layers.opacity.get_mut(&owner)?;
        // Group opacity must also apply to the children of the surface.
        if layer.surface_only == whole_group
            || layer.scale != frame.scale
            || layer.palette != frame.theme
            || layer.in_layout != in_layout
            || !full_coverage && layer.resample_origin.is_none()
        {
            return None;
        }
        let image = layer.image.cached.as_ref()?.clone();
        let raster_bounds = if layer.surface_only
            && (matches!(item_paint(node), ItemPaint::Rectangle)
                || fractional_window_surface(layout))
        {
            let captured = LayerPlacement {
                bounds: layer.captured_layout.bounds,
                scale: layer.scale,
            };
            let current = LayerPlacement {
                bounds,
                scale: frame.scale,
            };
            // The background raster covers only the panel surface. Descendant
            // layout and the current ancestor clip are handled by the compositor.
            if !captured.preserves_surface_raster(current)
                || !same_window_surface_layout(&layer.captured_layout, layout)
                || !layer
                    .node
                    .same_paint_inputs(node, PaintComparison::PositionResolved)
            {
                return None;
            }
            logical_bounds(device_bounds(bounds, frame.scale), frame.scale)
        } else {
            if !layer
                .node
                .same_paint_inputs(node, PaintComparison::CompositedLayer)
                || !layer.idle_controls.is_empty()
                    && !layer.controls_idle(node, &mut path.to_vec(), frame.input)
            {
                return None;
            }
            let clip = if full_coverage {
                bounds
            } else {
                bounds.intersect(layout.clip)
            };
            let prepared = frame.prepared_layout.map(|frame| (frame, path));
            if !layer.reuse_at(layout, clip, full_coverage, false, prepared) {
                if let Some(layer) = self.retained_layers.opacity.remove(&owner) {
                    layer.release_image(&mut self.canvas);
                }
                return None;
            }
            layer.raster_bounds
        };
        Some(WindowLayer {
            owner: Some(owner),
            source: WindowLayerSource::Texture(image),
            bounds: raster_bounds,
            uv: [0.0, 0.0, 1.0, 1.0],
            opacity,
            surface_only: layer.surface_only,
            mask: None,
            clip_samples: [false; 2],
            edge_clip: None,
        })
    }

    pub(super) fn can_composite_exact_opacity(
        node: &Node,
        layout: &LayoutNode,
        scale: f32,
        opacity: f32,
    ) -> bool {
        0.0 < opacity
            && opacity < 1.0
            && !node.children.is_empty()
            && scale >= 1.0
            && !layout.has_ancestor_clip_chain()
            && layout.clip.intersect(layout.bounds) == layout.bounds
            && crate::pixel_aligned(layout.bounds, scale)
    }

    pub(crate) fn can_cache_window_surface(node: &Node, layout: &LayoutNode, scale: f32) -> bool {
        let plain = match item_paint(node) {
            ItemPaint::Rectangle => {
                node.opacity() == 1.0
                    && node.color("background").is_some()
                    && crate::rectangle::plain_surface(node, layout)
            }
            ItemPaint::Label | ItemPaint::Text => {
                Self::is_plain_label(node, layout)
                    && matches!(
                        node.properties.get("text"),
                        Some(xrack_runtime::PropertyRef::String(_))
                    )
            }
            ItemPaint::Image { animated: false } => {
                Self::is_plain_image(node, layout)
                    && node
                        .image_asset("source")
                        .is_some_and(|asset| asset.pixels().is_some())
            }
            _ => false,
        };
        plain
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
            && layout.clip.intersect(layout.bounds) == layout.bounds
            && (fractional_window_surface(layout) || crate::pixel_aligned(layout.bounds, scale))
            && shadow::nonempty(layout.bounds)
    }

    pub(crate) fn admit_window_surface(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        scale: f32,
    ) -> bool {
        let owner = self.opacity_owner(path);
        let previous_frame = self.retained_layers.frame_number.wrapping_sub(1);
        let placement = LayerPlacement {
            bounds: layout.bounds,
            scale,
        };
        let candidates = &mut self.retained_layers.changing_groups;
        if let Some(previous) = candidates.get_mut(&owner) {
            let stable = (previous.last_frame == previous_frame
                || fractional_window_surface(layout)
                    && previous.window_surface
                    && previous_frame.wrapping_sub(previous.last_frame) <= 2)
                && if fractional_window_surface(layout) {
                    previous.moving_phase.is_some_and(|old| {
                        old.scale == placement.scale
                            && old.bounds.width == placement.bounds.width
                            && old.bounds.height == placement.bounds.height
                    }) && previous
                        .node
                        .same_paint_inputs(node, PaintComparison::PositionResolved)
                } else if matches!(item_paint(node), ItemPaint::Rectangle) {
                    previous
                        .moving_phase
                        .is_some_and(|old| old.preserves_surface_raster(placement))
                        && previous
                            .node
                            .same_paint_inputs(node, PaintComparison::PositionResolved)
                } else {
                    previous.moving_phase == Some(placement)
                        && previous.node.same_paint_inputs(node, PaintComparison::Item)
                };
            if !stable {
                previous.node.as_mut().clone_from(node);
            }
            previous.last_frame = self.retained_layers.frame_number;
            previous.moving_phase = Some(placement);
            previous.window_surface = true;
            return stable;
        }
        if candidates.len() < MAX_LAYERS {
            candidates.insert(
                owner,
                ChangingGroup {
                    node: Box::new(node.clone()),
                    last_frame: self.retained_layers.frame_number,
                    moving_phase: Some(placement),
                    window_surface: true,
                },
            );
        }
        false
    }

    pub(crate) fn capture_window_surface(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        in_layout: bool,
        frame: PaintFrame<'_>,
    ) -> Option<WindowLayer> {
        let bounds = layout.bounds;
        let owner = self.opacity_owner(path);
        if let Some(layer) = self.retained_layers.opacity.remove(&owner) {
            if fractional_window_surface(layout)
                && layer.surface_only
                && layer.scale == frame.scale
                && layer.palette == frame.theme
                && layer.in_layout == in_layout
                && layer
                    .node
                    .same_paint_inputs(node, PaintComparison::PositionResolved)
                && same_window_surface_layout(&layer.captured_layout, layout)
                && !(LayerPlacement {
                    bounds: layer.captured_layout.bounds,
                    scale: layer.scale,
                })
                .same_phase(LayerPlacement {
                    bounds,
                    scale: frame.scale,
                })
                && layer.captured_layout.bounds.width == bounds.width
                && layer.captured_layout.bounds.height == bounds.height
            {
                if let Some(old) = self
                    .retained_layers
                    .alternate_opacity
                    .insert(owner.clone(), layer)
                {
                    old.release_image(&mut self.canvas);
                }
            } else {
                layer.release_image(&mut self.canvas);
            }
        }
        // Ordinary paints blend coverage directly into the window.
        // The float image keeps that coverage until the final blend.
        let captured = self
            .capture_device_texture_with_format(
                device_bounds(bounds, frame.scale),
                frame.scale,
                wgpu::TextureFormat::Rgba16Float,
                |renderer| {
                    renderer.paint_group(bounds, 1.0, |renderer| {
                        let item = xrack_layout::item::ItemRef { node, layout };
                        renderer.replay_captured_surface(item, &mut path.to_vec(), frame, in_layout)
                    })
                },
            )
            .ok()??;
        let raster = captured.register(&mut self.canvas, ImageFlags::NEAREST)?;
        let image = Rc::new(CachedLayerImage {
            texture: captured.texture,
            binding: OnceCell::new(),
        });
        self.retained_layers.opacity.insert(
            owner.clone(),
            OpacityLayer {
                node: Box::new(node.clone()),
                captured_layout: Box::new(layout.clone()),
                exact_placement: None,
                capture_clip: bounds,
                full_coverage: true,
                image: Rc::new(OpacityImage {
                    image: raster.image,
                    bytes: raster.bytes,
                    cached: Some(image.clone()),
                    fonts: None,
                }),
                raster_bounds: raster.bounds,
                resample_origin: None,
                sampled_clips: None,
                scale: frame.scale,
                palette: frame.theme,
                in_layout,
                surface_only: true,
                idle_controls: Vec::new(),
                used: true,
                last_frame: self.retained_layers.frame_number,
                recaptured_at_new_phase: false,
            },
        );
        self.retained_layers.opacity_stats.rasterized += 1;
        Some(WindowLayer {
            owner: Some(owner),
            source: WindowLayerSource::Texture(image),
            bounds: raster.bounds,
            uv: [0.0, 0.0, 1.0, 1.0],
            opacity: 1.0,
            surface_only: true,
            mask: None,
            clip_samples: [false; 2],
            edge_clip: None,
        })
    }

    pub(crate) fn capture_window_viewport(
        &mut self,
        clip: Rect,
        scale: f32,
        underlay: Option<crate::UiColor>,
        reserved: &mut u64,
        paint: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Option<WindowLayer> {
        let physical = device_bounds(clip, scale);
        let underlay = underlay.filter(|color| {
            color.0 & 255 == 255
                && self
                    .inline_target
                    .as_ref()
                    .is_some_and(|t| !t.format().is_srgb())
        });
        let format = if underlay.is_some() {
            wgpu::TextureFormat::Rgba8Unorm
        } else {
            wgpu::TextureFormat::Rgba16Float
        };
        let bytes = capture_bytes(physical.width as u32, physical.height as u32, format);
        let available = self
            .retained_layers
            .budget
            .saturating_sub(self.retained_layers.resident_bytes())
            .saturating_sub(*reserved);
        if bytes > available {
            return None;
        }
        // A leading pane can reproduce the target's per-draw RGBA8
        // blending exactly. Other panes still need a transparent surface.
        let captured = self
            .capture_device_texture_with_format(physical, scale, format, |renderer| {
                if let Some(background) = underlay {
                    renderer.canvas.clear_rect(
                        0,
                        0,
                        physical.width as u32,
                        physical.height as u32,
                        crate::color(background),
                    );
                }
                paint(renderer)
            })
            .ok()??;
        *reserved += captured.bytes;
        Some(WindowLayer {
            owner: None,
            source: WindowLayerSource::Texture(Rc::new(CachedLayerImage {
                texture: captured.texture,
                binding: OnceCell::new(),
            })),
            bounds: captured.bounds,
            uv: [0.0, 0.0, 1.0, 1.0],
            opacity: 1.0,
            surface_only: false,
            mask: None,
            clip_samples: [false; 2],
            edge_clip: None,
        })
    }

    pub(crate) fn window_clip_masks(
        &mut self,
        shapes: &[RoundedClip],
        scale: f32,
    ) -> Option<LayerClip> {
        self.window_clip_mask(shapes, scale, false)
    }
}

fn fractional_window_surface(layout: &LayoutNode) -> bool {
    crate::display_list::fractional_window_composition() && layout.has_ancestor_clip_chain()
}

fn same_window_surface_layout(before: &LayoutNode, after: &LayoutNode) -> bool {
    before.enabled == after.enabled
        && before.layout_direction_override() == after.layout_direction_override()
        && before.world_transform().max_scale() == after.world_transform().max_scale()
}

pub(super) fn transient_opacity_bounds(
    node: &Node,
    layout: &LayoutNode,
    scale: f32,
    limit: u32,
    shadow: Option<&(shadow::OuterShadow, Rect)>,
    composite_under_ancestor_clip: bool,
) -> Option<(Rect, Rect)> {
    // A clipped group can capture the rectangular source and composite on
    // the main canvas, where the ancestor's shaped clip is still active.
    if layout.allows_overflow()
        || (!composite_under_ancestor_clip && layout.has_ancestor_clip_chain())
        || node.children.is_empty() && !crate::rectangle::single_fill(node, layout)
        || !passive_content(node)
    {
        return None;
    }
    opacity_bounds(layout, scale, limit, shadow)
}

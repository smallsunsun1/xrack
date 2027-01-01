//! Manage retained clip and shadow masks and capture initial layers.

use super::*;

impl Renderer {
    pub(crate) fn prepare_shadow_mask(
        &mut self,
        shadow: Option<&(shadow::OuterShadow, Rect)>,
        layout: &LayoutNode,
        scale: f32,
        for_capture: bool,
    ) -> Result<Option<shadow::ShadowDraw>, String> {
        let Some((shadow, _)) = shadow else {
            return Ok(None);
        };
        if !self.can_retain_layer(scale) || layout.has_ancestor_clip_chain() {
            return Ok(None);
        }
        let Some(tile) = shadow.mask_tile(scale, layout.clip) else {
            return Ok(None);
        };
        let last_frame = self.retained_layers.frame_number;
        if let Some(mask) = self.retained_layers.shadow_masks.get_mut(&tile.key) {
            mask.last_frame = last_frame;
            self.retained_layers.shadow_mask_stats.reused += 1;
            let image = if for_capture {
                mask.capture
            } else {
                mask.main.image
            };
            return Ok(Some(shadow.masked_draw(image, tile)));
        }
        if self.retained_layers.new_shadow_masks >= MAX_NEW_SHADOW_MASKS
            || !self.make_shadow_mask_room()
        {
            return Ok(None);
        }
        let Some(texture) = self.capture_device_texture(tile.source_pixels, scale, |renderer| {
            shadow.draw_mask(&mut renderer.canvas, tile, scale);
            Ok(())
        })?
        else {
            return Ok(None);
        };
        let Some((offscreen, _)) = self.retained_layers.capture.as_mut() else {
            return Ok(None);
        };
        let flags = tile.sampling();
        let Some(capture) = texture.register(offscreen, flags) else {
            return Ok(None);
        };
        let Some(main) = self.cache_shadow_mask(tile.key, &texture, capture.image, flags) else {
            return Ok(None);
        };
        let image = if for_capture { capture.image } else { main };
        Ok(Some(shadow.masked_draw(image, tile)))
    }

    fn cache_shadow_mask(
        &mut self,
        key: shadow::ShadowMaskKey,
        texture: &CapturedTexture,
        capture: ImageId,
        flags: ImageFlags,
    ) -> Option<ImageId> {
        let Some(main) = texture.register(&mut self.canvas, flags) else {
            if let Some((canvas, _)) = self.retained_layers.capture.as_mut() {
                canvas.delete_image(capture);
            }
            return None;
        };
        self.retained_layers.shadow_masks.insert(
            key,
            ShadowMask {
                main,
                capture,
                last_frame: self.retained_layers.frame_number,
            },
        );
        self.retained_layers.new_shadow_masks += 1;
        self.retained_layers.shadow_mask_stats.rasterized += 1;
        Some(main.image)
    }

    fn make_shadow_mask_room(&mut self) -> bool {
        if self.retained_layers.shadow_masks.len() < MAX_SHADOW_MASKS {
            return true;
        }
        let frame = self.retained_layers.frame_number;
        let oldest = self
            .retained_layers
            .shadow_masks
            .iter()
            .filter(|(_, mask)| mask.last_frame != frame)
            .max_by_key(|(_, mask)| frame.wrapping_sub(mask.last_frame))
            .map(|(key, _)| *key);
        let Some(mask) = oldest.and_then(|key| self.retained_layers.shadow_masks.remove(&key))
        else {
            return false;
        };
        mask.delete(
            &mut self.canvas,
            self.retained_layers
                .capture
                .as_mut()
                .map(|(canvas, _)| canvas),
        );
        true
    }

    pub(crate) fn can_retain_layer(&self, scale: f32) -> bool {
        self.can_cache_on_main_canvas() && has_device_scale(canvas_transform(&self.canvas), scale)
    }

    pub(crate) fn opacity_layer_count(&self) -> usize {
        self.retained_layers.opacity.len()
    }

    pub(super) fn opacity_owner(&self, path: &[usize]) -> LayerOwner {
        self.cache_opaque_layers
            .then(|| self.render_scene.node_at(path))
            .flatten()
            .map_or_else(|| LayerOwner::Path(path.to_vec()), LayerOwner::SceneNode)
    }

    pub(crate) fn exact_masked_group(
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> bool {
        Self::can_capture_clipped_group(node, layout, frame.scale)
            && !node.boolean("cache-rendering-hint", false)
            && shadow::OuterShadow::clipped_for_node(
                node,
                layout,
                frame.scale,
                frame.theme.role(crate::Role::Border),
            )
            .is_none()
    }

    pub(super) fn can_capture_clipped_group(node: &Node, layout: &LayoutNode, scale: f32) -> bool {
        !cfg!(any(target_os = "ios", target_os = "android"))
            && 0.0 < node.opacity()
            && node.opacity() < 1.0
            && scale >= 1.0
            && !node.children.is_empty()
            && layout.has_ancestor_clip_chain()
            && !layout.allows_overflow()
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none()
    }

    pub(super) fn cached_masked_group(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        in_layout: bool,
        frame: PaintFrame<'_>,
    ) -> Option<WindowLayer> {
        let clip = layout.bounds.intersect(layout.clip);
        if clip != layout.bounds || !shadow::nonempty(clip) {
            return None;
        }
        let owner = self.opacity_owner(path);
        let style = OpacityTileStyle {
            scale: frame.scale,
            palette: frame.theme,
            in_layout,
        };
        // Each texture retains the exact device-pixel phase of its capture.
        // The compositor applies the ancestor clip in the new placement.
        for cache in [
            &mut self.retained_layers.opacity,
            &mut self.retained_layers.alternate_opacity,
        ] {
            let Some(layer) = cache.get_mut(&owner) else {
                continue;
            };
            if layer.resample_origin.is_some()
                || !layer.matches_paint(node, style)
                || !layer.reuse_at(layout, clip, true, true, None)
            {
                continue;
            }
            let Some(image) = layer.image.cached.clone() else {
                continue;
            };
            layer.last_frame = self.retained_layers.frame_number;
            return Some(WindowLayer {
                owner: Some(owner),
                source: WindowLayerSource::Texture(image),
                bounds: layer.raster_bounds,
                uv: [0.0, 0.0, 1.0, 1.0],
                opacity: node.opacity(),
                surface_only: false,
                mask: None,
                clip_samples: [false; 2],
                edge_clip: (!crate::pixel_aligned(clip, frame.scale)).then_some(clip),
            });
        }
        None
    }

    pub(super) fn window_clip_mask(
        &mut self,
        shapes: &[RoundedClip],
        scale: f32,
        raster_only: bool,
    ) -> Option<LayerClip> {
        let bounds = shapes
            .iter()
            .map(|shape| shape.bounds)
            .reduce(Rect::intersect)?;
        let physical = device_bounds(bounds, scale);
        let origin = [physical.x as i32, physical.y as i32];
        // Moving a nested clip can alternate between analytic and raster
        // coverage. Keep the other representation of this exact pixel phase.
        if shapes.len() == 1
            && let Some(alternate) = self
                .retained_layers
                .window_clip_masks
                .iter()
                .find(|entry| entry.matches(shapes, physical, scale, !raster_only))
        {
            alternate
                .mask
                .last_frame
                .set(self.retained_layers.frame_number);
        }
        if let Some(entry) = self
            .retained_layers
            .window_clip_masks
            .iter()
            .find(|entry| entry.matches(shapes, physical, scale, raster_only))
        {
            return Some(LayerClip {
                mask: entry.mask.clone(),
                origin,
                second: None,
            });
        }
        let captured = self
            .capture_device_texture_with_format(
                physical,
                scale,
                wgpu::TextureFormat::R16Float,
                |renderer| {
                    for shape in shapes.iter() {
                        let mut path = Path::new();
                        append_rect(&mut path, shape.bounds, shape.radii);
                        renderer.canvas.clip_path(&path, FillRule::NonZero);
                    }
                    let mut fill = Path::new();
                    let extent = bounds.inset(-1.0 / scale);
                    fill.rect(extent.x, extent.y, extent.width, extent.height);
                    let mut paint = Paint::color(Color::white());
                    paint.set_anti_alias(false);
                    renderer.canvas.fill_path(&fill, &paint);
                    Ok(())
                },
            )
            .ok()??;
        let mask = Rc::new(WindowClipMask {
            texture: captured.texture,
            binding: OnceCell::new(),
            last_frame: Cell::new(self.retained_layers.frame_number),
        });
        self.retained_layers
            .window_clip_masks
            .push(RetainedClipMask {
                shapes: Rc::from(shapes),
                raster_only,
                scale,
                physical,
                mask: mask.clone(),
                bytes: captured.bytes,
            });
        Some(LayerClip {
            mask,
            origin,
            second: None,
        })
    }

    pub(super) fn capture_initial_shadow_masks(
        &mut self,
        masks: Vec<(shadow::OuterShadow, shadow::ShadowTile)>,
        scale: f32,
    ) -> Result<(), String> {
        let Some(atlas) = &self.retained_layers.opacity_atlas else {
            return Ok(());
        };
        let output = atlas.texture.clone();
        let mut budget = self
            .retained_layers
            .budget
            .saturating_sub(self.retained_layers.resident_bytes());
        let mut captures = Vec::with_capacity(masks.len());
        for (source, tile) in masks {
            let Some(texture) = CapturedTexture::allocate(
                &self.device,
                tile.source_pixels,
                scale,
                wgpu::TextureFormat::Rgba8Unorm,
                budget,
            ) else {
                continue;
            };
            budget -= texture.bytes;
            captures.push((source, tile, texture));
        }
        if captures.is_empty() {
            return Ok(());
        }
        let Some(registered) = self.with_capture_canvas(|renderer| {
            let canvas = &mut renderer.canvas;
            canvas.set_size(output.width(), output.height(), scale);
            let mut registered = Vec::with_capacity(captures.len());
            // Submit small chunks before the opacity atlas starts to sample
            // them. The GPU filters a chunk while the next one is recorded.
            for chunk in captures.chunks(MAX_NEW_SHADOW_MASKS) {
                let start = registered.len();
                for (source, tile, texture) in chunk {
                    // A the painter image target stores rows bottom-up.
                    let flags = tile.sampling() | ImageFlags::FLIP_Y;
                    let Some(raster) = texture.register(canvas, flags) else {
                        continue;
                    };
                    canvas.set_render_target(RenderTarget::Image(raster.image));
                    canvas.reset();
                    canvas.clear_rect(
                        0,
                        0,
                        texture.texture.width(),
                        texture.texture.height(),
                        Color::rgba(0, 0, 0, 0),
                    );
                    canvas.scale(scale, scale);
                    source.draw_mask_into_image(canvas, *tile, scale, raster.image);
                    registered.push((tile.key, texture, raster.image, flags));
                }
                if registered.len() != start {
                    // The screen attachment receives no draws. Reuse the
                    // upcoming atlas as the output for this flush.
                    canvas.set_render_target(RenderTarget::Screen);
                    xrack_runtime::update_profile::submit_gpu();
                    crate::render_graph::Submission::one(
                        &renderer.queue,
                        crate::render_graph::Stage::Canvas,
                        canvas.flush_to_output(&output),
                    );
                }
            }
            Ok(registered)
        })?
        else {
            return Ok(());
        };
        for (key, texture, image, flags) in registered {
            let _ = self.cache_shadow_mask(key, texture, image, flags);
        }
        Ok(())
    }
}

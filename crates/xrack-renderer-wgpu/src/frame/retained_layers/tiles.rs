//! Capture and reuse opacity tiles with the appropriate compositing paths.

use super::*;

impl Renderer {
    pub(crate) fn paint_transient_opacity(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        source: OpacitySource<'_>,
    ) -> Result<bool, String> {
        let transform = canvas_transform(&self.canvas);
        let source = if has_device_scale(transform, frame.scale) {
            source
        } else {
            // A letterboxed HUD can have a different scale from the window.
            // Integral translations preserve the device phase of the capture.
            static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let Some([scale, _]) = transform.axis_scales() else {
                return Ok(false);
            };
            if !matches!(source, OpacitySource::Transient(None))
                || !scale.is_finite()
                || scale < 1.0
                || !crate::transform::has_pixel_aligned_scale(transform, scale)
                || !*ENABLED.get_or_init(|| {
                    std::env::var_os("XRACK_SCALED_OPACITY").is_none_or(|v| v != "0")
                })
                || node.boolean("__canvas-device-coverage", false)
                || !layout.local_transform().is_identity()
                || layout.table_pane_clip().is_some()
                || !(crate::rectangle::single_fill(node, layout)
                    && node.color("background").is_some()
                    || Self::plain_label_content(node))
            {
                return Ok(false);
            }
            OpacitySource::ScaledLeaf(scale)
        };
        let moving_layer = matches!(source, OpacitySource::MovingLayer);
        let device_space = matches!(source, OpacitySource::ScaledLeaf(_));
        let Some((tile, clip)) =
            self.capture_opacity_tile(node, layout, path, frame, in_layout, source)?
        else {
            return Ok(false);
        };
        if device_space {
            self.canvas.save();
            self.canvas.reset_transform();
            static BATCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let drawn = if *BATCH
                .get_or_init(|| std::env::var_os("XRACK_PARTICLE_BATCH").is_none_or(|v| v != "0"))
            {
                self.canvas.save();
                self.canvas
                    .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
                let r = tile.raster;
                let batch = self.canvas.draw_atlas_instance(
                    tile.image,
                    [r.x, r.y, r.width, r.height],
                    [tile.offset.x, tile.offset.y],
                    node.opacity(),
                );
                self.canvas.restore();
                batch
            } else {
                None
            };
            if let Some(new_draw) = drawn {
                let stats = &mut self.retained_layers.opacity_atlas_stats;
                stats.groups += 1;
                stats.instanced_tiles += 1;
                stats.instance_draws += u64::from(new_draw);
            } else {
                self.draw_opacity_tile(tile, clip, node.opacity(), false);
            }
            self.canvas.restore();
        } else {
            self.draw_opacity_tile(
                tile,
                clip,
                node.opacity(),
                moving_layer && !crate::pixel_aligned(clip, frame.scale),
            );
        }
        Ok(true)
    }

    pub(super) fn paint_retained_opacity_tile(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> bool {
        // The normal painter can replay the same retained pixels under
        // its live clip, even when the window cannot batch every draw.
        if let Some((raster, clip, position)) =
            self.lookup_retained_opacity(node, layout, frame, in_layout)
            && let Some(atlas) = self.retained_layers.window_opacity_atlas.as_mut()
        {
            let edge = atlas.image.texture.width();
            if atlas.canvas_image.is_none() {
                let info = ImageInfo::new(
                    ImageFlags::PREMULTIPLIED | ImageFlags::NEAREST,
                    edge as usize,
                    edge as usize,
                    PixelFormat::Rgba8,
                );
                atlas.canvas_image = self
                    .canvas
                    .create_image_from_native_texture(atlas.image.texture.clone(), info)
                    .ok();
            }
            if let Some(image) = atlas.canvas_image {
                let tile = OpacityTilePlacement::new(image, edge, frame.scale, raster, position);
                self.draw_opacity_tile(
                    tile,
                    clip,
                    node.opacity(),
                    !crate::pixel_aligned(clip, frame.scale),
                );
                self.retained_layers.opacity_atlas_stats.retained_hits += 1;
                return true;
            }
        }
        false
    }

    pub(super) fn can_reuse_opacity_tiles(&self, node: &Node, frame: PaintFrame<'_>) -> bool {
        self.cached_layer_compositing
            && self.retained_layers.opacity_tile_sharing
            && !self.retained_layers.opacity_atlas_disabled
            && frame.damage.is_none()
            && !node.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture)
    }

    fn lookup_retained_opacity(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Option<(Rect, Rect, [u32; 2])> {
        let clip = layout.bounds.intersect(layout.clip);
        if !self.can_reuse_opacity_tiles(node, frame) || !shadow::nonempty(clip) {
            return None;
        }
        let device = device_bounds(clip, frame.scale);
        let style = OpacityTileStyle {
            scale: frame.scale,
            palette: frame.theme,
            in_layout,
        };
        let capture = OpacityTileCapture {
            moving: true,
            mask: None,
            fonts: self.text.registered_font_counts(),
        };
        if let Some(atlas) = self.retained_layers.window_opacity_atlas.as_mut()
            && let Some(position) = atlas.retained.iter_mut().find_map(|tile| {
                let position = tile.capture.reuse_retained(
                    node,
                    layout,
                    clip,
                    device,
                    style,
                    capture,
                    tile.can_crop,
                )?;
                tile.last_frame = self.retained_layers.frame_number;
                Some(position)
            })
        {
            atlas.last_frame = self.retained_layers.frame_number;
            return Some((logical_bounds(device, frame.scale), clip, position));
        }
        None
    }

    pub(crate) fn capture_composited_opacity(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
    ) -> Result<Option<WindowLayer>, String> {
        if let Some((raster, clip, position)) =
            self.lookup_retained_opacity(node, layout, frame, in_layout)
        {
            let Some(atlas) = &self.retained_layers.window_opacity_atlas else {
                return Ok(None);
            };
            return Ok(Some(Self::composited_opacity_layer(
                atlas.image.clone(),
                raster,
                clip,
                position,
                frame.scale,
                node.opacity(),
            )));
        }
        let Some((tile, clip)) = self.capture_opacity_tile(
            node,
            layout,
            path,
            frame,
            in_layout,
            OpacitySource::Composited,
        )?
        else {
            return Ok(None);
        };
        let Some(atlas) = self.retained_layers.opacity_atlas.as_ref() else {
            return Ok(None);
        };
        let image = atlas
            .composited
            .get_or_init(|| {
                Rc::new(CachedLayerImage {
                    texture: atlas.texture.clone(),
                    binding: OnceCell::new(),
                })
            })
            .clone();
        let position = [
            (tile.offset.x * tile.scale).round() as u32,
            (tile.offset.y * tile.scale).round() as u32,
        ];
        Ok(Some(Self::composited_opacity_layer(
            image,
            tile.raster,
            clip,
            position,
            frame.scale,
            node.opacity(),
        )))
    }

    fn composited_opacity_layer(
        image: Rc<CachedLayerImage>,
        bounds: Rect,
        clip: Rect,
        position: [u32; 2],
        scale: f32,
        opacity: f32,
    ) -> WindowLayer {
        let extent = image.texture.width() as f32;
        WindowLayer {
            owner: None,
            source: WindowLayerSource::Texture(image),
            bounds,
            uv: [
                position[0] as f32 / extent,
                position[1] as f32 / extent,
                (position[0] as f32 + bounds.width * scale) / extent,
                (position[1] as f32 + bounds.height * scale) / extent,
            ],
            opacity,
            surface_only: false,
            mask: None,
            clip_samples: [false; 2],
            edge_clip: (!crate::pixel_aligned(clip, scale)).then_some(clip),
        }
    }

    pub(super) fn copy_retained_opacity(
        &mut self,
        source: &wgpu::Texture,
        origin: [u32; 2],
        mut tile: OpacityTile,
    ) {
        let cache = &mut self.retained_layers;
        let [width, height] = [tile.device.width as u32, tile.device.height as u32];
        if cache.window_opacity_atlas.is_none() {
            let limit = MAX_WINDOW_ATLAS_EDGE.min(self.device.limits().max_texture_dimension_2d);
            let budget = cache.budget.saturating_sub(cache.resident_bytes());
            let Some(edge) = [limit, MIN_WINDOW_ATLAS_EDGE].into_iter().find(|edge| {
                *edge <= limit
                    && opacity_tile_fits(width, height, *edge)
                    && WindowOpacityAtlas::bytes(*edge) <= budget
            }) else {
                return;
            };
            cache.window_opacity_atlas = Some(WindowOpacityAtlas::new(
                &self.device,
                edge,
                cache.frame_number,
            ));
        }
        let Some(atlas) = cache.window_opacity_atlas.as_mut() else {
            return;
        };
        let allocation = (atlas.retained.len() < MAX_LAYERS)
            .then(|| {
                atlas
                    .packing
                    .add_rect(width as usize, height as usize)
                    .map(|(x, y)| ([x as u32, y as u32], [width, height]))
                    .or_else(|| atlas.take_dead_slot(width, height, cache.frame_number))
            })
            .flatten();
        let (index, slot) = if let Some((origin, slot)) = allocation {
            tile.position = origin;
            (atlas.retained.len(), slot)
        } else {
            atlas.grow_next_frame |= atlas.retained.len() < MAX_LAYERS
                && atlas.image.texture.width() < MAX_OPACITY_ATLAS_EDGE
                && opacity_tile_fits(width, height, MAX_OPACITY_ATLAS_EDGE);
            // An earlier draw in this frame may still sample its tile.
            // Reuse only an older slot whose allocation contains the new tile.
            let Some((index, old)) = atlas
                .retained
                .iter()
                .enumerate()
                .filter(|(_, old)| {
                    old.last_frame != cache.frame_number
                        && old.slot[0] >= width
                        && old.slot[1] >= height
                })
                .max_by_key(|(_, old)| cache.frame_number.wrapping_sub(old.last_frame))
            else {
                return;
            };
            tile.position = old.capture.position;
            (index, old.slot)
        };
        let encoder = self.custom_encoder.get_or_insert_with(|| {
            self.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("XRack opacity tile copies"),
                })
        });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: source,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: origin[0],
                    y: origin[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &atlas.image.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: tile.position[0],
                    y: tile.position[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let can_crop = Self::crop_retained_opacity(&tile.node);
        let entry = RetainedOpacityTile {
            capture: tile,
            slot,
            last_frame: cache.frame_number,
            can_crop,
        };
        atlas.last_frame = cache.frame_number;
        if index == atlas.retained.len() {
            atlas.retained.push(entry);
        } else {
            atlas.retained[index] = entry;
        }
    }

    fn crop_retained_opacity(node: &Node) -> bool {
        matches!(
            item_paint(node),
            ItemPaint::Rectangle | ItemPaint::Text | ItemPaint::Label
        ) && node.color("drop-shadow-color").is_none()
            && node.color("inner-shadow-color").is_none()
            && node.children.iter().all(Self::crop_retained_opacity)
    }

    fn capture_opacity_tile(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        source: OpacitySource<'_>,
    ) -> Result<Option<(OpacityTilePlacement, Rect)>, String> {
        let (shadow, moving_layer) = match source {
            OpacitySource::Transient(shadow) => (shadow, false),
            OpacitySource::ScaledLeaf(_) => (None, false),
            OpacitySource::MovingLayer | OpacitySource::Composited => (None, true),
        };
        if cfg!(any(target_os = "ios", target_os = "android"))
            || self.retained_layers.opacity_atlas_disabled
            || !self.can_cache_on_main_canvas()
            || self.retained_layers.vectors.opacity_passthrough
        {
            return Ok(None);
        }
        let limit = self.opacity_atlas_limit();
        // The retained painter handles the cache hint before this fallback.
        // Capture live content at its current phase and apply the ancestor's
        // shaped clip on the main canvas during replay.
        let scaled_leaf = matches!(source, OpacitySource::ScaledLeaf(_));
        let tile_scale = if let OpacitySource::ScaledLeaf(scale) = source {
            scale
        } else {
            frame.scale
        };
        let clipped_transient = scaled_leaf
            || matches!(source, OpacitySource::Transient(None))
                && Self::can_capture_clipped_group(node, layout, frame.scale);
        let bounds = if scaled_leaf {
            // The leaf was checked before switching coordinate spaces. Keep
            // the ancestor clip in the destination canvas, as for begin_layer.
            opacity_bounds(layout, tile_scale, limit, None)
        } else {
            transient_opacity_bounds(
                node,
                layout,
                tile_scale,
                limit,
                shadow,
                moving_layer || clipped_transient,
            )
        };
        let Some((clip, device)) = bounds else {
            return Ok(None);
        };
        let raster = logical_bounds(device, tile_scale);
        let [width, height] = [device.width as u32, device.height as u32];
        self.retained_layers.opacity_demand.record(width, height);
        let demand = self.retained_layers.previous_opacity_demand;
        if demand.groups < 2
            && !(self.retained_layers.opacity_atlas.is_some()
                && (node.children.is_empty()
                    || shadow.is_some()
                    || clipped_transient
                    || matches!(source, OpacitySource::Composited)))
        {
            return Ok(None);
        }
        let mask = self.prepare_shadow_mask(shadow, layout, tile_scale, true)?;
        if shadow.is_some() && mask.is_none() {
            return Ok(None);
        }
        let desired_edge = demand.atlas_edge(width, height, limit);
        if self
            .retained_layers
            .opacity_atlas
            .as_ref()
            .is_none_or(|atlas| !atlas.cleared && atlas.texture.width() < desired_edge)
        {
            self.create_opacity_atlas(desired_edge);
        }
        let share_tiles =
            !scaled_leaf && self.retained_layers.opacity_tile_sharing && tile_scale >= 1.0;
        let style = OpacityTileStyle {
            scale: tile_scale,
            palette: frame.theme,
            in_layout,
        };
        let capture = OpacityTileCapture {
            moving: moving_layer,
            mask,
            fonts: self.text.registered_font_counts(),
        };
        let Some(atlas) = self.retained_layers.opacity_atlas.as_mut() else {
            return Ok(None);
        };
        let edge = atlas.texture.width();
        let image = atlas.image;
        let shared = if share_tiles {
            atlas
                .tiles
                .iter()
                .find(|tile| tile.matches(node, layout, clip, device, style, capture))
                .map(|tile| tile.position)
        } else {
            None
        };
        let position = if let Some(position) = shared {
            self.retained_layers.opacity_atlas_stats.reused_tiles += 1;
            position
        } else {
            let Some((x, y)) = atlas.allocate_slot(width as usize, height as usize) else {
                return Ok(None);
            };
            [x as u32, y as u32]
        };
        atlas.last_frame = self.retained_layers.frame_number;
        if scaled_leaf {
            // Match the isolated painter's device-space scissor, integer
            // origin and DPI. A second logical scaling would soften edges.
            let transform = canvas_transform(&self.canvas);
            let [tx, ty] = transform.translation();
            let dst = Rect::new(device.x + tx, device.y + ty, device.width, device.height);
            let tile = OpacityTilePlacement::new(image, edge, 1.0, dst, position);
            let [x, y] = position.map(|n| n as f32);
            if !self.record_opacity_tiles(
                OpacityTilePlacement {
                    scale: frame.scale,
                    ..tile
                },
                |renderer| {
                    renderer.canvas.reset();
                    renderer.canvas.scissor(x, y, device.width, device.height);
                    renderer.canvas.translate(x - device.x, y - device.y);
                    renderer.canvas.scale(tile_scale, tile_scale);
                    renderer.with_canvas_pixel_offset([dst.x - x, dst.y - y], |r| {
                        r.paint_element(node, layout, path, frame, in_layout)
                    })
                },
            )? {
                return Ok(None);
            }
            return Ok(Some((tile, transform.map_rect(clip))));
        }
        let tile = OpacityTilePlacement::new(image, edge, tile_scale, raster, position);
        if shared.is_none() {
            let paint = shadow.map(|(source, clip)| shadow::ShadowPaint {
                source,
                clip: *clip,
                mask,
            });
            let capture_clip = if moving_layer { clip } else { raster };
            if !self.record_opacity_tile(tile, capture_clip, |renderer| {
                renderer.paint_element_with_shadow(node, layout, path, frame, in_layout, paint)
            })? {
                return Ok(None);
            }
            if share_tiles
                && capture.fonts == self.text.registered_font_counts()
                && let Some(atlas) = &mut self.retained_layers.opacity_atlas
                && atlas.image == image
                && atlas.tiles.len() < MAX_SHARED_OPACITY_TILES
            {
                atlas.tiles.push(OpacityTile {
                    node: node.clone(),
                    layout: Box::new(layout.clone()),
                    clip,
                    device,
                    position,
                    style,
                    capture,
                });
            }
        }
        if moving_layer
            && share_tiles
            && self.can_reuse_opacity_tiles(node, frame)
            && capture.fonts == self.text.registered_font_counts()
            && let Some(atlas) = self.retained_layers.opacity_atlas.as_ref()
            && (atlas
                .previous_tiles
                .iter()
                .any(|tile| tile.same_content(node, layout, style, capture.fonts))
                || self.retained_layers.has_retained_opacity_paint(
                    node,
                    layout,
                    style,
                    capture.fonts,
                ))
        {
            let source = atlas.texture.clone();
            self.copy_retained_opacity(
                &source,
                position,
                OpacityTile {
                    node: node.clone(),
                    layout: Box::new(layout.clone()),
                    clip,
                    device,
                    position,
                    style,
                    capture,
                },
            );
        }
        Ok(Some((tile, clip)))
    }
}

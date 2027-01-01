//! Reuse or redraw individual opacity groups and stack layers.

use super::*;

impl Renderer {
    pub(crate) fn retain_composited_layers(&mut self, layers: &[WindowLayer]) {
        let atlas = self
            .retained_layers
            .opacity_atlas
            .as_ref()
            .and_then(|atlas| atlas.composited.get());
        let retained = self.retained_layers.window_opacity_atlas.as_ref();
        for item in layers {
            if let Some(atlas) = retained
                && item.owner.is_none()
                && matches!(&item.source, WindowLayerSource::Texture(source) if Rc::ptr_eq(source, &atlas.image))
            {
                self.retained_layers.opacity_atlas_stats.retained_hits += 1;
            }
            if let Some(image) = atlas
                && matches!(&item.source, WindowLayerSource::Texture(source) if Rc::ptr_eq(source, image))
            {
                self.retained_layers.opacity_atlas_stats.groups += 1;
            }
            if let Some(clip) = &item.mask {
                clip.mask.last_frame.set(self.retained_layers.frame_number);
                if let Some(second) = &clip.second {
                    second
                        .mask
                        .last_frame
                        .set(self.retained_layers.frame_number);
                }
            }
            let Some(owner) = &item.owner else {
                continue;
            };
            if let Some(layer) = self.retained_layers.opacity.get_mut(owner) {
                layer.used = true;
                layer.last_frame = self.retained_layers.frame_number;
            }
            self.retained_layers.changing_groups.remove(owner);
            self.retained_layers.opacity_stats.reused += 1;
        }
    }

    pub(crate) fn can_cache_on_main_canvas(&self) -> bool {
        !self.retained_layers.capturing && self.retained_layers.budget > 0
    }

    pub(crate) fn using_capture_canvas(&self) -> bool {
        self.retained_layers.capturing
    }

    pub(crate) fn paint_stack_layer(
        &mut self,
        page: &Rc<(Node, LayoutNode)>,
        bounds: Rect,
        offset: Point,
        frame: PaintFrame<'_>,
        cacheable: bool,
    ) -> Result<(), String> {
        let layer = if cacheable && self.can_retain_layer(frame.scale) {
            self.stack_layer_image(page, bounds, frame)?
        } else {
            None
        };
        self.canvas.translate(offset.x, offset.y);
        if let Some(raster) = layer {
            self.composite_layer(raster, 1.0, true);
            Ok(())
        } else {
            self.retained_layers.stats.direct += 1;
            self.paint(&page.0, &page.1, &mut Vec::new(), frame, false)
        }
    }

    pub(crate) fn paint_retained_opacity(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        frame: PaintFrame<'_>,
        in_layout: bool,
        shadow: Option<&(shadow::OuterShadow, Rect)>,
    ) -> Result<bool, String> {
        if !self.can_retain_layer(frame.scale) || node.children.is_empty() && shadow.is_none() {
            return Ok(false);
        }
        let content = layout.clip.intersect(layout.bounds);
        let full = shadow.map_or(layout.bounds, |(shadow, _)| {
            shadow::union(layout.bounds, shadow.paint_bounds())
        });
        let hint = node.boolean("cache-rendering-hint", false)
            && shadow.is_none()
            && shadow::nonempty(full);
        let resample = hint
            && layout.clip.x <= full.x
            && layout.clip.y <= full.y
            && layout.clip.x + layout.clip.width >= full.x + full.width
            && layout.clip.y + layout.clip.height >= full.y + full.height;
        let clip = if resample {
            full
        } else {
            shadow.map_or(content, |(_, effect)| shadow::union(content, *effect))
        };
        let full_coverage = clip == full;
        let pixel_aligned = crate::pixel_aligned(clip, frame.scale);
        if shadow.is_some() && (!pixel_aligned || layout.has_ancestor_clip_chain()) {
            return Ok(false);
        }
        let composite =
            |renderer: &mut Self, raster: Raster, cropped_sample: bool| -> Result<bool, String> {
                if cropped_sample {
                    renderer.paint_group(layout.clip, 1.0, |renderer| {
                        renderer.composite_layer(raster, node.opacity(), false);
                        Ok(())
                    })?;
                } else if resample || clip == raster.bounds && pixel_aligned {
                    renderer.composite_layer(raster, node.opacity(), false);
                } else {
                    renderer.paint_group(clip, 1.0, |renderer| {
                        renderer.composite_layer(raster, node.opacity(), true);
                        Ok(())
                    })?;
                }
                Ok(true)
            };
        let owner = self.opacity_owner(path);
        let placement = LayerPlacement {
            bounds: layout.bounds,
            scale: frame.scale,
        };
        let track_phase = !resample
            && shadow.is_none()
            && node.opacity() < 1.0
            && !self.retained_layers.opacity_atlas_disabled
            && !cfg!(any(target_os = "ios", target_os = "android"));
        let exact_placement = track_phase
            && frame.scale >= 1.0
            && layout.has_ancestor_clip_chain()
            && layout.local_transform().is_identity()
            && layout.table_pane_clip().is_none();
        let exact_outer_clip = exact_placement && full_coverage;
        let style = OpacityTileStyle {
            scale: frame.scale,
            palette: frame.theme,
            in_layout,
        };
        let mut phase_changed = false;
        let mut repeated_phase_change = false;
        let mut cropped_sample = false;
        let mut discard_sample = false;
        let cached = self
            .retained_layers
            .opacity
            .get_mut(&owner)
            .and_then(|layer| {
                if !layer.matches_paint(node, style)
                    || !layer.controls_idle(node, path, frame.input)
                {
                    return None;
                }
                let sampled = layer.resample_origin.is_some();
                let crop =
                    sampled && hint && !resample && can_crop_sampled_layer(layout, frame.scale);
                if sampled != resample && !crop {
                    return None;
                }
                let previous = layer.captured_layout.bounds;
                if layer.reuse_at(layout, clip, full_coverage, exact_outer_clip, None) {
                    layer.used = true;
                    layer.last_frame = self.retained_layers.frame_number;
                    layer.recaptured_at_new_phase = false;
                    cropped_sample = crop;
                    return Some(layer.raster());
                }
                discard_sample = sampled;
                phase_changed = track_phase
                    && previous.width == placement.bounds.width
                    && previous.height == placement.bounds.height
                    && !LayerPlacement {
                        bounds: previous,
                        scale: layer.scale,
                    }
                    .same_phase(placement);
                repeated_phase_change = phase_changed && layer.recaptured_at_new_phase;
                None
            });
        if discard_sample && let Some(layer) = self.retained_layers.opacity.remove(&owner) {
            layer.release_image(&mut self.canvas);
        }
        let cached = cached.or_else(|| {
            if !exact_outer_clip {
                return None;
            }
            let primary = self.retained_layers.opacity.get_mut(&owner)?;
            let layer = self.retained_layers.alternate_opacity.get_mut(&owner)?;
            if !layer.matches_paint(node, style)
                || !layer.controls_idle(node, path, frame.input)
                || !layer.reuse_at(layout, clip, full_coverage, true, None)
            {
                return None;
            }
            layer.used = true;
            layer.last_frame = self.retained_layers.frame_number;
            primary.used = true;
            primary.last_frame = self.retained_layers.frame_number;
            Some(layer.raster())
        });
        let raster = if let Some(raster) = cached {
            self.retained_layers.changing_groups.remove(&owner);
            self.retained_layers.opacity_stats.reused += 1;
            raster
        } else {
            let reuse_cropped = exact_placement && !full_coverage;
            if reuse_cropped && self.paint_retained_opacity_tile(node, layout, frame, in_layout) {
                self.retained_layers.changing_groups.remove(&owner);
                return Ok(true);
            }
            let defer_unstable = resample
                || shadow.is_some()
                || !cfg!(any(target_os = "ios", target_os = "android"));
            let mut idle_controls = Vec::new();
            let group_depth = path.len();
            if !passive_content(node)
                && (!resample
                    || !collect_idle_controls(
                        node,
                        layout,
                        path,
                        frame.input,
                        group_depth,
                        &mut idle_controls,
                    ))
            {
                return Ok(false);
            }
            // A cold atlas can handle shadowed siblings in one pass. Admit
            // a persistent capture only if the group's paint stays stable.
            let defer_new_capture = !idle_controls.is_empty()
                || shadow.is_some()
                    && node.opacity() < 1.0
                    && self.retained_layers.previous_opacity_demand.groups < 2
                    && self.retained_layers.opacity_atlas.is_some()
                    && !self.retained_layers.vectors.opacity_passthrough
                    && transient_opacity_bounds(
                        node,
                        layout,
                        frame.scale,
                        self.opacity_atlas_limit(),
                        shadow,
                        false,
                    )
                    .is_some();
            if defer_unstable
                && !self.retained_layers.admit_stable_group(
                    &owner,
                    node,
                    placement,
                    repeated_phase_change,
                    defer_new_capture,
                )
            {
                if hint && let Some(layer) = self.retained_layers.opacity.remove(&owner) {
                    self.retained_layers.remember_hinted_layer(
                        owner.clone(),
                        layer,
                        &mut self.canvas,
                    );
                }
                let moving = track_phase
                    && self
                        .retained_layers
                        .changing_groups
                        .get(&owner)
                        .is_some_and(|group| group.moving_phase.is_some());
                if !moving {
                    return Ok(false);
                }
                if (!reuse_cropped
                    && self.paint_retained_opacity_tile(node, layout, frame, in_layout))
                    || self.paint_transient_opacity(
                        node,
                        layout,
                        path,
                        frame,
                        in_layout,
                        OpacitySource::MovingLayer,
                    )?
                {
                    return Ok(true);
                }
                // The atlas can be warming up or full. Preserve the
                // isolated layer's sampling in that frame as well.
            }
            // Reuse a prior raster when this frame would already use a
            // retained layer. Unstable or interactive paint keeps the
            // original direct path and its sampling at the transition.
            if hint {
                let layers = &mut self.retained_layers;
                let reused = layers.hinted_history.iter_mut().rposition(|(key, layer)| {
                    key == &owner
                        && layer.captured_layout.bounds == layout.bounds
                        && layer.capture_clip == clip
                        && layer.resample_origin.is_some() == resample
                        && layer.matches_paint(node, style)
                        && layer.controls_idle(node, path, frame.input)
                        && layer.reuse_at(layout, clip, full_coverage, false, None)
                });
                if let Some(index) = reused {
                    let (_, mut layer) = layers.hinted_history.remove(index);
                    layer.used = true;
                    layer.last_frame = layers.frame_number;
                    let raster = layer.raster();
                    if let Some(previous) = layers.opacity.insert(owner.clone(), layer) {
                        layers.remember_hinted_layer(owner.clone(), previous, &mut self.canvas);
                    }
                    layers.opacity_stats.reused += 1;
                    return composite(self, raster, false);
                }
            }
            if phase_changed && !repeated_phase_change {
                // A first phase change still gets a retained capture.
                // Its extent lets the shared atlas size the next frame
                // if several siblings keep changing phase.
                let device = device_bounds(clip, frame.scale);
                let [width, height] = [device.width as u32, device.height as u32];
                if opacity_tile_fits(width, height, self.opacity_atlas_limit()) {
                    self.retained_layers.opacity_demand.record(width, height);
                }
            }
            if let Some(old) = self.retained_layers.alternate_opacity.remove(&owner) {
                old.release_image(&mut self.canvas);
            }
            let keep_previous_phase =
                exact_outer_clip && phase_changed && self.retained_capture_slots() > 0 && {
                    let device = device_bounds(clip, frame.scale);
                    let bytes = device.width as u64 * device.height as u64 * 4;
                    self.retained_layers
                        .budget
                        .saturating_sub(self.retained_layers.resident_bytes())
                        >= bytes
                };
            if let Some(layer) = self.retained_layers.opacity.remove(&owner) {
                if keep_previous_phase
                    && layer.full_coverage
                    && layer.capture_clip == layer.captured_layout.bounds
                    && layer.captured_layout.has_ancestor_clip_chain()
                {
                    // The first phase change already needs a new capture.
                    // Keep the previous one for a later whole-pixel translation.
                    self.retained_layers
                        .alternate_opacity
                        .insert(owner.clone(), layer);
                } else if hint {
                    self.retained_layers.remember_hinted_layer(
                        owner.clone(),
                        layer,
                        &mut self.canvas,
                    );
                } else {
                    layer.release_image(&mut self.canvas);
                }
            }
            let flags = if pixel_aligned && !resample {
                ImageFlags::NEAREST
            } else {
                ImageFlags::empty()
            };
            let mask = self.prepare_shadow_mask(shadow, layout, frame.scale, true)?;
            let paint = shadow.map(|(source, clip)| shadow::ShadowPaint {
                source,
                clip: *clip,
                mask,
            });
            // Include a clear border for bilinear sampling at fractional
            // positions and keep the original group clip inside the texture.
            let bounds = if resample {
                clip.inset(-1.0 / frame.scale)
            } else {
                clip
            };
            let raster_bounds = logical_bounds(device_bounds(bounds, frame.scale), frame.scale);
            let exact = !resample
                && shadow.is_none()
                && Self::can_composite_exact_opacity(node, layout, frame.scale, node.opacity());
            let origin = resample.then_some(Point {
                x: raster_bounds.x - layout.bounds.x,
                y: raster_bounds.y - layout.bounds.y,
            });
            // The ancestor shape clips the composed quad. Complete captures
            // of the same paint can share across whole-pixel translations.
            let share_exact = exact
                || exact_outer_clip
                    && full_coverage
                    && !node.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture);
            let share = if resample {
                self.retained_layers.hinted_layer_sharing
            } else {
                share_exact && self.retained_layers.opacity_tile_sharing
            };
            let fonts = self.text.registered_font_counts();
            let shared = (share && self.retained_layers.opacity.len() < MAX_LAYERS)
                .then(|| {
                    self.retained_layers
                        .opacity
                        .values()
                        .chain(self.retained_layers.alternate_opacity.values())
                        .find(|layer| {
                            (resample || layer.image.fonts == Some(fonts))
                                && layer.shares_capture(node, layout, style, raster_bounds, origin)
                        })
                        .map(|layer| layer.image.clone())
                })
                .flatten();
            let image = if let Some(image) = shared {
                self.retained_layers.opacity_stats.reused += 1;
                image
            } else {
                let Some(captured) = self.capture_texture(
                    bounds,
                    frame.scale,
                    wgpu::TextureFormat::Rgba8Unorm,
                    |renderer| {
                        renderer.paint_group(clip, 1.0, |renderer| {
                            renderer.paint_element_with_shadow(
                                node, layout, path, frame, in_layout, paint,
                            )
                        })
                    },
                )?
                else {
                    self.retained_layers.opacity_stats.direct += 1;
                    return Ok(false);
                };
                let Some(raster) = captured.register(&mut self.canvas, flags) else {
                    self.retained_layers.opacity_stats.direct += 1;
                    return Ok(false);
                };
                self.retained_layers.opacity_stats.rasterized += 1;
                // An isolated capture can fill a gap left by the temporary
                // atlas. Keep its exact crop when this paint already recurs.
                if reuse_cropped
                    && self.can_reuse_opacity_tiles(node, frame)
                    && fonts == self.text.registered_font_counts()
                    && self
                        .retained_layers
                        .has_retained_opacity_paint(node, layout, style, fonts)
                {
                    self.copy_retained_opacity(
                        &captured.texture,
                        [0, 0],
                        OpacityTile {
                            node: node.clone(),
                            layout: Box::new(layout.clone()),
                            clip,
                            device: device_bounds(clip, frame.scale),
                            position: [0, 0],
                            style,
                            capture: OpacityTileCapture {
                                moving: true,
                                mask: None,
                                fonts,
                            },
                        },
                    );
                }
                Rc::new(OpacityImage {
                    image: raster.image,
                    bytes: raster.bytes,
                    // At texel centers the compositor's linear sampler
                    // gives the same pixels as the exact retained layer.
                    cached: (resample || exact || exact_outer_clip).then(|| {
                        Rc::new(CachedLayerImage {
                            texture: captured.texture,
                            binding: OnceCell::new(),
                        })
                    }),
                    fonts: (share_exact && fonts == self.text.registered_font_counts())
                        .then_some(fonts),
                })
            };
            let raster = Raster {
                image: image.image,
                bytes: image.bytes,
                bounds: raster_bounds,
            };
            self.retained_layers.opacity.insert(
                owner,
                OpacityLayer {
                    node: Box::new(node.clone()),
                    captured_layout: Box::new(layout.clone()),
                    exact_placement: None,
                    capture_clip: clip,
                    full_coverage,
                    image,
                    raster_bounds,
                    resample_origin: origin,
                    sampled_clips: resample.then(|| sampled_clip_regions(layout)),
                    scale: frame.scale,
                    palette: frame.theme,
                    in_layout,
                    surface_only: false,
                    idle_controls,
                    used: true,
                    last_frame: self.retained_layers.frame_number,
                    recaptured_at_new_phase: phase_changed,
                },
            );
            raster
        };
        composite(self, raster, cropped_sample)
    }

    fn composite_layer(&mut self, raster: Raster, opacity: f32, antialias: bool) {
        let bounds = raster.bounds;
        let mut shape = Path::new();
        shape.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        let mut paint = Paint::image(
            raster.image,
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            0.0,
            opacity,
        );
        paint.set_anti_alias(antialias);
        self.canvas.fill_path(&shape, &paint);
    }

    pub(super) fn opacity_atlas_limit(&self) -> u32 {
        let limit = self
            .device
            .limits()
            .max_texture_dimension_2d
            .min(MAX_OPACITY_ATLAS_EDGE);
        let extent = self.canvas.width().max(self.canvas.height()).min(limit);
        extent.next_power_of_two().max(256).min(limit)
    }

    pub(crate) fn prepare_opacity_atlas_for_children(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        frame: PaintFrame<'_>,
    ) -> Result<(), String> {
        if cfg!(any(target_os = "ios", target_os = "android"))
            || self.retained_layers.opacity_atlas_disabled
            || self.retained_layers.opacity_atlas.is_some()
            || self.retained_layers.previous_opacity_demand.groups >= 2
            || layout.paint_paths().take(2).count() < 2
        {
            return Ok(());
        }
        let limit = self.opacity_atlas_limit();
        let mut demand = OpacityDemand::default();
        let mask_slots =
            if self.retained_layers.shadow_masks.is_empty() && self.can_retain_layer(frame.scale) {
                MAX_SHADOW_MASKS.min(self.retained_capture_slots())
            } else {
                0
            };
        let mut mask_keys = HashSet::new();
        let mut masks = Vec::new();
        for (_, child, item) in layout.paint_entries(node) {
            let opacity = child.opacity();
            if !item.visible
                || !(0.0 < opacity && opacity < 1.0)
                || !item.local_transform().is_identity()
                || item.table_pane_clip().is_some()
                || frame.damage.is_some_and(|damage| {
                    !crate::window_damage::intersects_damage(child, item, frame, damage)
                })
            {
                continue;
            }
            let shadow = shadow::OuterShadow::clipped_for_node(
                child,
                item,
                frame.scale,
                frame.theme.role(crate::Role::Border),
            );
            let Some((clip, device)) =
                transient_opacity_bounds(child, item, frame.scale, limit, shadow.as_ref(), false)
            else {
                continue;
            };
            if shadow.is_none()
                && !(child.children.is_empty()
                    && (!crate::pixel_aligned(clip, frame.scale)
                        || !crate::pixel_aligned(item.bounds, frame.scale)))
            {
                continue;
            }
            demand.record(device.width as u32, device.height as u32);
            if masks.len() < mask_slots
                && let Some((source, _)) = shadow
                && let Some(tile) = source.initial_batch_tile(frame.scale, item.clip)
                && mask_keys.insert(tile.key)
            {
                masks.push((source, tile));
            }
        }
        if demand.groups >= 2 {
            // Allocate for these siblings before recording the first capture.
            self.create_opacity_atlas(demand.atlas_edge(0, 0, limit));
            if masks.len() > MAX_NEW_SHADOW_MASKS {
                self.capture_initial_shadow_masks(masks, frame.scale)?;
            }
        }
        Ok(())
    }
}

pub(super) fn opacity_bounds(
    layout: &LayoutNode,
    scale: f32,
    limit: u32,
    shadow: Option<&(shadow::OuterShadow, Rect)>,
) -> Option<(Rect, Rect)> {
    let content = layout.clip.intersect(layout.bounds);
    let clip = shadow.map_or(content, |(_, effect)| shadow::union(content, *effect));
    if !shadow::nonempty(clip) {
        return None;
    }
    let device = device_bounds(clip, scale);
    (opacity_tile_fits(device.width as u32, device.height as u32, limit)
        && shadow.is_none_or(|(shadow, _)| shadow.mask_tile(scale, layout.clip).is_some()))
    .then_some((clip, device))
}

pub(super) fn opacity_tile_fits(width: u32, height: u32, limit: u32) -> bool {
    width <= limit
        && height <= limit
        && u64::from(width) * u64::from(height) <= u64::from(limit) * u64::from(limit) / 4
}

pub(crate) fn passive_content(node: &Node) -> bool {
    !threaded_canvas(node)
        && passive_item(item_paint(node))
        && node.children.iter().all(passive_content)
}

fn threaded_canvas(node: &Node) -> bool {
    node.boolean("__canvas-threaded", false) || node.boolean("__canvas-cooperative", false)
}

fn passive_item(paint: ItemPaint) -> bool {
    matches!(
        paint,
        ItemPaint::Rectangle
            | ItemPaint::Text
            | ItemPaint::Label
            | ItemPaint::Vector
            | ItemPaint::Image { animated: false }
            | ItemPaint::Container(
                ContainerPaint::Horizontal
                    | ContainerPaint::Vertical
                    | ContainerPaint::Grid
                    | ContainerPaint::Row
                    | ContainerPaint::Column
            )
    )
}

pub(super) fn idle_button(node: &Node, path: &[usize], input: &crate::Interaction) -> bool {
    !input.is_hovered(path)
        && !input.is_pressed(path)
        && !input.is_focused(path)
        && !node
            .button_press_handle()
            .as_ref()
            .is_some_and(xrack_runtime::ButtonPressHandle::is_synthetic_pressed)
}

/// Hinted groups can retain push buttons in their idle appearance. The
/// native hit path stays live and interactive frames paint the original tree.
fn collect_idle_controls(
    node: &Node,
    layout: &LayoutNode,
    path: &mut Vec<usize>,
    input: &crate::Interaction,
    group_depth: usize,
    controls: &mut Vec<Box<[usize]>>,
) -> bool {
    if !layout.visible {
        return true;
    }
    if threaded_canvas(node) || node.list_view().metrics.is_some() {
        return false;
    }
    let paint = item_paint(node);
    let button = matches!(paint, ItemPaint::Button(ButtonStyle::Push))
        && node.kind == xrack_runtime::ItemKind::Button
        && !node.is_item_delegate();
    if button {
        if !idle_button(node, path, input) {
            return false;
        }
        controls.push(Box::from(&path[group_depth..]));
    } else if !passive_item(paint)
        && !matches!(paint, ItemPaint::Container(ContainerPaint::ButtonContent))
    {
        return false;
    }
    let depth = path.len();
    for (entry, child, placed) in layout.paint_entries(node) {
        path.extend_from_slice(entry.as_slice());
        let idle = collect_idle_controls(child, placed, path, input, group_depth, controls);
        path.truncate(depth);
        if !idle {
            return false;
        }
    }
    true
}

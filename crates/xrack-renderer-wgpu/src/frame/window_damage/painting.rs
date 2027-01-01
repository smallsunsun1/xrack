//! Decide when to replay a window region or redraw the full frame.

use super::*;

impl WindowDamageState {
    pub(crate) fn trim(&mut self) {
        *self = Self {
            forced: self.forced,
            ..Self::default()
        };
    }

    pub(crate) fn invalidate_scene_sources(&mut self) {
        self.previous = None;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        if let Some(backing) = &mut self.backing {
            backing.valid = false;
        }
        self.small_frames = 0;
        self.analysis = AnalysisCost::default();
    }

    pub(super) fn defer_analysis(&mut self) {
        self.invalidate();
        if !self.forced {
            self.previous = None;
            self.retry_in = self.retry_interval.max(RETRY_INTERVAL);
            self.retry_interval = self.retry_in.saturating_mul(2).min(MAX_RETRY_INTERVAL);
        }
    }

    pub(super) fn can_analyze(&mut self, transfer_budget: Duration, patch_copy: bool) -> bool {
        if self.forced {
            return true;
        }
        if self.retry_in > 0 {
            self.retry_in -= 1;
            return false;
        }
        // Shared uploads lower the CPU cost of a full batch, even when
        // a small opaque patch still saves most of the GPU work. Let the
        // measured analysis and skipped-work checks decide in that case.
        let minimum = if patch_copy {
            transfer_budget
        } else {
            transfer_budget.mul_f32(1.5)
        };
        self.direct.typical >= minimum
    }

    pub(super) fn profitable(
        &mut self,
        scene: &Scene,
        damage: Option<&DamageRegions>,
        transfer_budget: Duration,
        analysis_start: Instant,
        valid_backing: bool,
        top_painters: Option<&mut [Option<usize>; MAX_REGIONS]>,
    ) -> bool {
        if self.forced {
            return true;
        }
        let index = &scene.geometry.index;
        let (full, dirty) =
            if let Some((replay, tops)) = scene.geometry.replay_index.as_ref().zip(top_painters) {
                index.paint_work(damage, &mut self.work_seen, |region, painter| {
                    let top = &mut tops[region];
                    if replay.children[painter].is_some() && top.is_none_or(|top| painter > top) {
                        *top = Some(painter);
                    }
                })
            } else {
                index.paint_work(damage, &mut self.work_seen, |_, _| {})
            };
        let skipped = full.saturating_sub(dirty);
        // Timing alone can overestimate the cost of a small window when the
        // UI thread is busy or the driver is still warming its pipelines.
        if skipped < MIN_SKIPPED_WORK {
            return false;
        }
        let reference = *self.direct.work.get_or_insert(full.max(1));
        let ratio = (skipped as f64 / reference as f64).min(1.0);
        let saved = self.direct.typical.mul_f64(ratio);
        self.analysis.worthwhile(
            saved,
            transfer_budget,
            analysis_start.elapsed(),
            valid_backing,
        )
    }

    fn direct_paint(
        &mut self,
        renderer: &mut Renderer,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<WindowDamage, String> {
        let start = (!self.forced).then(|| self.direct.start_sample()).flatten();
        renderer.paint_frame(scene, layout, target, frame)?;
        if let Some(start) = start {
            self.direct.observe(start.elapsed());
        }
        Ok(WindowDamage::Full)
    }

    pub(super) fn paint(
        &mut self,
        renderer: &mut Renderer,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
        transfer_budget: Duration,
    ) -> Result<WindowDamage, String> {
        if self
            .backing
            .as_ref()
            .is_some_and(|backing| !backing.matches(target, frame.scale))
        {
            self.backing = None;
            self.previous = None;
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        let analysis_start = Instant::now();
        if self.previous.as_ref().is_some_and(|old| {
            old.geometry
                .custom_items
                .iter()
                .any(|(_, token)| !token.alive())
        }) {
            // Losing the baseline alone would still leave the old pixels valid.
            self.invalidate_scene_sources();
        }
        renderer.text.set_window(scene);
        let window = Rect::new(
            0.0,
            0.0,
            target.width() as f32 / frame.scale,
            target.height() as f32 / frame.scale,
        );
        let current = (window == layout.bounds)
            .then(|| {
                Scene::capture(
                    renderer,
                    scene,
                    layout,
                    frame,
                    target,
                    &mut self.previous,
                    self.forced,
                )
            })
            .flatten();
        let Some((current, projected)) = current else {
            self.previous = None;
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        };

        let planned = projected.or_else(|| {
            self.previous
                .as_ref()
                .map(|previous| WindowDamage::between(previous, &current))
        });
        if planned == Some(WindowDamage::Full) {
            if self.forced {
                self.previous = Some(current);
            }
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        if planned.is_none() && !self.forced {
            // Establish the scene baseline with a direct frame. The first
            // snapshot does not offer evidence that future damage stays local.
            self.previous = Some(current);
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        let refresh_captures = !current.geometry.capture_images.is_empty()
            && (renderer.needs_redraw
                || planned != Some(WindowDamage::Unchanged)
                || self.previous.as_ref().is_none_or(|previous| {
                    !current.root.shares_storage_with(&previous.root)
                        || !Rc::ptr_eq(&current.geometry, &previous.geometry)
                }));
        if (renderer.scene3d.animated_effects() || renderer.scene3d.extension_redraws.active())
            && !refresh_captures
        {
            self.previous = None;
            self.invalidate();
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        let planned = planned.unwrap_or(WindowDamage::Unchanged);
        // Use the previous frame only to estimate the work. The replay is
        // resolved with the changes reported by the current offscreen passes.
        let estimated = if refresh_captures && !self.forced {
            current
                .geometry
                .with_capture_damage(planned, renderer.scene_item_textures.capture_changes())
        } else {
            planned
        };
        let damage = planned.regions();
        let estimated_damage = estimated.regions();
        let valid = self.backing.as_ref().is_some_and(|backing| backing.valid);
        let native_candidate = !current.geometry.custom_items.is_empty()
            && current.geometry.items.len() <= 2048
            && damage.as_ref().is_some_and(|regions| regions.len == 1)
            && matches!(
                target.format(),
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            );
        let can_update_pixels = !refresh_captures
            && valid
            && damage.is_some()
            && self.backing.as_ref().is_some_and(|backing| {
                backing
                    .texture
                    .usage()
                    .contains(wgpu::TextureUsages::COPY_DST)
            })
            && !renderer.needs_redraw
            && !renderer.cache_opaque_layers
            && !renderer.inspect_scene
            && current.input.is_empty()
            && current.geometry.islands.is_empty()
            && (current.geometry.replay_index.is_some() || native_candidate)
            && renderer.scene_item_textures.is_idle();
        // The cost query already walks the same painters needed for each fill.
        let mut top_painters = (can_update_pixels && !self.forced).then_some([None; MAX_REGIONS]);
        // The first damage query can include building the painter index.
        // Give cheap native updates one more direct frame to measure a warm
        // query before backing off. This does not qualify a backing texture.
        let cold_patch = !valid
            && native_candidate
            && self.direct.many_opaque_leaves
            && self.analysis.previous.is_none()
            && self.direct.typical > transfer_budget;
        if (!self.forced && estimated == WindowDamage::Full)
            || !self.profitable(
                &current,
                estimated_damage.as_ref(),
                transfer_budget,
                analysis_start,
                valid,
                top_painters.as_mut(),
            )
        {
            if cold_patch && self.analysis.misses == 1 {
                self.previous = Some(current);
            } else {
                self.defer_analysis();
            }
            return self.direct_paint(renderer, scene, layout, target, frame);
        }
        if !valid && !self.forced {
            self.small_frames += 1;
            if self.small_frames < PRIME_AFTER {
                self.previous = Some(current);
                return self.direct_paint(renderer, scene, layout, target, frame);
            }
        }
        let backing = self
            .backing
            .take()
            .or_else(|| WindowBacking::new(renderer, target, frame.scale));
        let Some(mut backing) = backing else {
            self.defer_analysis();
            return self.direct_paint(renderer, scene, layout, target, frame);
        };
        // A shared index proves that only eligible background values changed.
        // Position updates consume the previous snapshot before we get here.
        let same_geometry = self
            .previous
            .as_ref()
            .is_some_and(|previous| Rc::ptr_eq(&previous.geometry, &current.geometry));
        if !same_geometry {
            backing.patches.clear();
        }
        let mut work = if valid { planned } else { WindowDamage::Full };
        let texture_sources_idle = || {
            !scene.contains_scene_feature(xrack_runtime::SceneFeature::SceneTextureSource)
                && !scene.contains_scene_feature(xrack_runtime::SceneFeature::SceneImageTexture)
        };
        let solid_updates = &mut self.solid_updates;
        let mut patches = Vec::new();
        let mut remaining_damage = None;
        if can_update_pixels
            && let Some(regions) = damage.as_ref()
            && texture_sources_idle()
        {
            let cache_patches = same_geometry && renderer.display_batching;
            let mut remaining = DamageRegions::default();
            // Keep the CPU pixel budget bounded as the rectangle count grows.
            let mut upload_pixels = regions.len.max(16).next_power_of_two() as u64 * 256;
            if regions.merged_to_fit
                && backing
                    .texture
                    .usage()
                    .contains(wgpu::TextureUsages::STORAGE_BINDING)
            {
                // A compute fill uploads small records even when a merged area covers many pixels.
                upload_pixels *= 3;
            }
            for (index, &region) in regions.rectangles().iter().enumerate() {
                let pixels = u64::from(region.width) * u64::from(region.height);
                if native_candidate
                    && pixels <= upload_pixels
                    && let Some(update) = current
                        .geometry
                        .native_patch(renderer, scene, layout, region)
                {
                    solid_updates.push(update);
                    continue;
                }
                if pixels <= upload_pixels
                    && let Some(update) = current.geometry.solid_update(
                        scene,
                        layout,
                        region,
                        frame,
                        top_painters.as_ref().map_or_else(
                            || current.geometry.top_painter(region),
                            |tops| tops[index],
                        ),
                    )
                {
                    solid_updates.push(update);
                    upload_pixels -= pixels;
                    continue;
                }
                if cache_patches
                    && let Some(key) = current.geometry.patch_key(scene, region)
                    && let Some(patch) = backing.prepare_patch(&renderer.device, key)
                {
                    let restore = patch.restore;
                    patches.push(patch);
                    if restore {
                        continue;
                    }
                }
                // Resolved regions are already sorted and disjoint. Each indexed
                // painter fits in one region or clips its writes to the replay.
                remaining.insert_at(remaining.len, region);
            }
            remaining_damage = Some(remaining);
        }
        if valid && damage.is_some() && (!native_candidate || solid_updates.is_empty()) {
            // A changed scene or non-solid update must qualify again.
            self.direct.many_opaque_leaves = false;
        }
        let repaint = remaining_damage.as_ref().or(damage.as_ref());
        let solid_fills = &mut self.canvas_fills;
        solid_fills.clear();
        // Large mixed batches can avoid a separate dispatch or upload pass.
        // Small batches cost less as direct writes.
        if repaint.is_some_and(|regions| regions.len > 0)
            && solid_updates.len() >= 128
            && !renderer.rectangle_batches.disabled
        {
            let clip = Rect::new(
                0.0,
                0.0,
                target.width() as f32 / frame.scale,
                target.height() as f32 / frame.scale,
            );
            let mut push = |rect: DamageRect, color: [u8; 4]| {
                let rect = crate::retained_layers::logical_bounds(rect.as_rect(), frame.scale);
                let color = xrack_runtime::Color(u32::from_be_bytes(color));
                let Some(solid) =
                    crate::rectangle::Solid::from_rect(rect, clip, color, frame.scale)
                else {
                    return false;
                };
                solid_fills.push(solid);
                true
            };
            if !solid_updates.iter().all(|update| match &update.pixels {
                SolidPixels::Single(color) => push(update.region, *color),
                SolidPixels::Pieces(pieces) => {
                    pieces.iter().all(|&(rect, color)| push(rect, color))
                }
            }) {
                solid_fills.clear();
            }
        }
        #[cfg(not(target_family = "wasm"))]
        let defer = renderer.window_handoff;
        #[cfg(target_family = "wasm")]
        let defer = false;
        let transfer = if defer {
            #[cfg(not(target_family = "wasm"))]
            {
                renderer.window_transfer = Some(WindowTransfer {
                    resources: backing.transfer.clone(),
                    target: target.clone(),
                    patches,
                    updates: if solid_fills.is_empty() {
                        std::mem::take(solid_updates)
                    } else {
                        Vec::new()
                    },
                });
            }
            None
        } else {
            Some(
                backing
                    .transfer
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .encode_transfer(
                        &renderer.device,
                        &renderer.queue,
                        target,
                        &patches,
                        if solid_fills.is_empty() {
                            solid_updates
                        } else {
                            &[]
                        },
                    ),
            )
        };
        solid_updates.clear();
        if refresh_captures && valid {
            let mut capture_damage = WindowCaptureDamage {
                geometry: &current.geometry,
                work,
            };
            renderer.paint_frame_with_transfer(
                scene,
                layout,
                &backing.texture,
                frame,
                transfer.map(crate::FrameOutput::Transfer),
                Some(&mut capture_damage),
            )?;
            work = capture_damage.work;
        } else if work == WindowDamage::Unchanged || repaint.is_some_and(|regions| regions.len == 0)
        {
            if renderer.cache_opaque_layers || renderer.inspect_scene {
                renderer.scene_changes = renderer
                    .render_scene
                    .synchronize(scene, renderer.scene_generation);
            }
            xrack_runtime::update_profile::submit_gpu();
            xrack_runtime::update_profile::transfer_window_image();
            if transfer.is_some() {
                crate::render_graph::Submission::one(
                    &renderer.queue,
                    crate::render_graph::Stage::Transfer,
                    transfer,
                );
            }
        } else {
            let damage = repaint.filter(|_| valid);
            let replay = damage.and_then(|regions| current.geometry.damaged_children(regions));
            renderer.paint_frame_with_transfer(
                scene,
                layout,
                &backing.texture,
                PaintFrame {
                    damage: damage.map(|regions| crate::PaintDamage {
                        regions,
                        replay: replay.as_ref(),
                        solid_fills,
                    }),
                    ..frame
                },
                transfer.map(crate::FrameOutput::Transfer),
                None,
            )?;
        }
        backing.valid = true;
        self.retry_interval = RETRY_INTERVAL;
        self.backing = Some(backing);
        self.previous = Some(current);
        Ok(work)
    }
}

impl Renderer {
    /// Bypass the adaptive cost policy for comparison and diagnostics.
    /// All safety checks and direct full-frame fallbacks still apply.
    #[doc(hidden)]
    pub fn set_window_damage_forced(&mut self, forced: bool) {
        if forced != self.window_damage.forced {
            self.window_damage = WindowDamageState {
                forced,
                ..Default::default()
            };
        }
    }

    pub(crate) fn paint_window(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: &wgpu::Texture,
        frame: PaintFrame<'_>,
    ) -> Result<WindowDamage, String> {
        if frame.input.has_system_back_offset() {
            self.window_damage.invalidate_scene_sources();
            self.paint_frame(scene, layout, target, frame)?;
            return Ok(WindowDamage::Full);
        }
        // Require a conservative savings margin for each window size.
        // CPU savings are the signal so the UI thread never waits for GPU timing.
        let pixels = u64::from(target.width()) * u64::from(target.height());
        // Many native fills can join one batch, making a full frame cheap
        // enough to hide the even cheaper single-patch path. On Metal a
        // measured patch needs only a queue write and a direct texture copy.
        // Keep the usual margin for shader blits, other adapters and scenes.
        let patch_copy = self.window_damage.direct.many_opaque_leaves
            && self.backend == wgpu::Backend::Metal
            && frame.prepared_layout.is_some()
            && target.usage().contains(wgpu::TextureUsages::COPY_DST)
            && matches!(
                target.format(),
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            );
        let fixed_us = if patch_copy { 45 } else { 150 };
        let transfer_budget = Duration::from_micros(fixed_us + pixels.div_ceil(32_000));
        if !self.window_damage.can_analyze(transfer_budget, patch_copy) {
            let state = &mut self.window_damage;
            state.previous = None;
            state.invalidate();
            if state.direct.typical < transfer_budget {
                state.backing = None;
            }
            let start = state.direct.start_sample();
            let before = self.paint_node_stats.opaque_leaves;
            self.paint_frame(scene, layout, target, frame)?;
            self.window_damage.direct.many_opaque_leaves =
                self.paint_node_stats.opaque_leaves.saturating_sub(before) >= MIN_SKIPPED_WORK;
            if let Some(start) = start {
                self.window_damage.direct.observe(start.elapsed());
            }
            return Ok(WindowDamage::Full);
        }
        let mut damage = std::mem::take(&mut self.window_damage);
        let result = damage.paint(self, scene, layout, target, frame, transfer_budget);
        if result.is_err() {
            damage.previous = None;
            damage.invalidate();
        }
        self.window_damage = damage;
        result
    }
}

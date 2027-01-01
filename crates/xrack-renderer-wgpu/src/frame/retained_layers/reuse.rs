//! Match cached opacity layers, placements, translations, and clip regions.

use super::*;

impl RetainedClipMask {
    pub(super) fn matches(
        &self,
        shapes: &[RoundedClip],
        physical: Rect,
        scale: f32,
        raster_only: bool,
    ) -> bool {
        if self.scale != scale
            || self.raster_only != raster_only
            || self.physical.width != physical.width
            || self.physical.height != physical.height
            || self.shapes.len() != shapes.len()
        {
            return false;
        }
        let dx = physical.x - self.physical.x;
        let dy = physical.y - self.physical.y;
        // Device-pixel translations preserve the mask. Allow for rounding
        // when the layout coordinates were formed in logical pixels.
        let tolerance = 1.0 / 1024.0;
        self.shapes.iter().zip(shapes).all(|(before, after)| {
            before.radii == after.radii
                && before.bounds.width == after.bounds.width
                && before.bounds.height == after.bounds.height
                && ((after.bounds.x - before.bounds.x) * scale - dx).abs() <= tolerance
                && ((after.bounds.y - before.bounds.y) * scale - dy).abs() <= tolerance
        })
    }
}

impl WindowLayer {
    pub(crate) fn tinted_alpha(
        quad: xrack_painter::Quad,
        image: Rc<CachedLayerImage>,
        color: Color,
        tile: AlphaTile,
    ) -> Self {
        let [r, g, b] = [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as u32);
        Self {
            owner: None,
            source: WindowLayerSource::TintedAlpha {
                image,
                tile,
                tint: (r << 16) | (g << 8) | b,
            },
            bounds: Rect::new(quad.x0, quad.y0, quad.x1 - quad.x0, quad.y1 - quad.y0),
            uv: [quad.s0, quad.t0, quad.s1, quad.t1],
            opacity: 1.0,
            surface_only: true,
            mask: None,
            clip_samples: [false; 2],
            edge_clip: None,
        }
    }

    pub(crate) fn solid(bounds: Rect, color: Color) -> Self {
        Self {
            owner: None,
            source: WindowLayerSource::Solid(color),
            bounds,
            uv: [0.0; 4],
            opacity: 1.0,
            surface_only: true,
            mask: None,
            clip_samples: [false; 2],
            edge_clip: None,
        }
    }

    pub(crate) fn covered_solid(bounds: Rect, color: Color, scale: f32) -> Self {
        let [r, g, b] = [color.r, color.g, color.b].map(|value| (value * 255.0).round() as u32);
        let edges = [
            bounds.x,
            bounds.y,
            bounds.x + bounds.width,
            bounds.y + bounds.height,
        ]
        .map(|edge| edge * scale);
        Self {
            source: WindowLayerSource::CoveredSolid {
                tint: (r << 16) | (g << 8) | b,
                edges,
            },
            ..Self::solid(logical_bounds(device_bounds(bounds, scale), scale), color)
        }
    }

    pub(crate) fn crop(&mut self, clip: Rect) {
        let source = self.bounds;
        let visible = source.intersect(clip);
        let relative = [
            (visible.x - source.x) / source.width,
            (visible.y - source.y) / source.height,
            (visible.x + visible.width - source.x) / source.width,
            (visible.y + visible.height - source.y) / source.height,
        ]
        .map(|value| value.clamp(0.0, 1.0));
        let [u, v, right, bottom] = self.uv;
        self.uv = [
            u + relative[0] * (right - u),
            v + relative[1] * (bottom - v),
            u + relative[2] * (right - u),
            v + relative[3] * (bottom - v),
        ];
        self.bounds = visible;
    }
}

impl OpacityLayer {
    pub(super) fn raster(&self) -> Raster {
        Raster {
            image: self.image.image,
            bytes: self.image.bytes,
            bounds: self.raster_bounds,
        }
    }

    pub(super) fn release_image(&self, canvas: &mut Canvas<WGPURenderer>) {
        if Rc::strong_count(&self.image) == 1 {
            canvas.delete_image(self.image.image);
        }
    }

    // Paint equality verifies the retained paths against the current tree.
    // Check only controls whose appearance can change without a new scene.
    pub(super) fn controls_idle(
        &self,
        node: &Node,
        path: &mut Vec<usize>,
        input: &crate::Interaction,
    ) -> bool {
        let depth = path.len();
        self.idle_controls.iter().all(|relative| {
            let Some(control) = node.at_path(relative) else {
                return false;
            };
            path.extend_from_slice(relative);
            let idle = idle_button(control, path, input);
            path.truncate(depth);
            idle
        })
    }

    pub(super) fn matches_paint(&self, node: &Node, style: OpacityTileStyle) -> bool {
        !self.surface_only
            && self.scale == style.scale
            && self.palette == style.palette
            && self.in_layout == style.in_layout
            && self
                .node
                .same_paint_inputs(node, PaintComparison::CompositedLayer)
    }

    pub(super) fn shares_capture(
        &self,
        node: &Node,
        layout: &LayoutNode,
        style: OpacityTileStyle,
        bounds: Rect,
        origin: Option<Point>,
    ) -> bool {
        // A sampled capture stores its original offset from the layout
        // origin. An exact capture must use the same device-pixel phase.
        if self.resample_origin != origin
            || self.raster_bounds.width != bounds.width
            || self.raster_bounds.height != bounds.height
            || !self.matches_paint(node, style)
        {
            return false;
        }
        let offset = Point {
            x: layout.bounds.x - self.captured_layout.bounds.x,
            y: layout.bounds.y - self.captured_layout.bounds.y,
        };
        let sampled = origin.is_some();
        if !sampled
            && (!self.full_coverage
                || self.capture_clip != self.captured_layout.bounds
                || (offset.x * style.scale).fract() != 0.0
                || (offset.y * style.scale).fract() != 0.0)
        {
            return false;
        }
        let mut motion = LayoutMove::new(self.capture_clip, layout.bounds, offset, 0.0);
        self.captured_layout.matches_translated(
            layout,
            sampled || layout.has_ancestor_clip_chain(),
            |before, after| translated_geometry_matches(before, after, &mut motion),
        )
    }

    pub(super) fn reuse_at(
        &mut self,
        layout: &LayoutNode,
        clip: Rect,
        full_coverage: bool,
        exact_outer_clip: bool,
        prepared: Option<(&Rc<LayoutNode>, &[usize])>,
    ) -> bool {
        let previous = self.captured_layout.bounds;
        let next = layout.bounds;
        // Exact capture reuse also covers clipped surfaces which cannot move.
        if previous == next && self.capture_clip == clip {
            let matched = self
                .exact_placement
                .as_ref()
                .zip(prepared)
                .is_some_and(|(placement, (frame, _))| placement.matches(frame, layout));
            let shared_template =
                !matched && clip == next && self.captured_layout.matches_local_translation(layout);
            if matched || shared_template || self.captured_layout.as_ref() == layout {
                if !matched {
                    self.exact_placement = prepared
                        .and_then(|(frame, path)| ExactLayerPlacement::new(frame, path, layout));
                    // A capture made before the local cache was populated
                    // can share the template after an exact layout match.
                    if !shared_template && clip == next && layout.matches_local_translation(layout)
                    {
                        *self.captured_layout = layout.clone();
                    }
                }
                let bounds = if self.resample_origin.is_some() {
                    clip.inset(-1.0 / self.scale)
                } else {
                    clip
                };
                self.raster_bounds = logical_bounds(device_bounds(bounds, self.scale), self.scale);
                return true;
            }
        }
        // A cropped raster cannot reveal content that was outside its old clip.
        // A fully covered subtree raster leaves the ancestor shape on the
        // destination canvas. Exact translation still checks the clip chain of
        // every descendant, including clips introduced inside the subtree.
        if !self.full_coverage
            || !full_coverage
                && (self.resample_origin.is_none() || !can_crop_sampled_layer(layout, self.scale))
            || self.resample_origin.is_none()
                && !exact_outer_clip
                && (layout.has_ancestor_clip_chain()
                    || self.captured_layout.has_ancestor_clip_chain())
        {
            return false;
        }
        let offset = Point {
            x: next.x - previous.x,
            y: next.y - previous.y,
        };
        let (raster_bounds, tolerance) = if let Some(origin) = self.resample_origin {
            let mut raster = self.raster_bounds;
            raster.x = next.x + origin.x;
            raster.y = next.y + origin.y;
            // Addition at two absolute positions can round local coordinates
            // differently. Allow only subpixel floating-point noise here.
            (raster, 1.0 / (1024.0 * self.scale))
        } else {
            // Whole device pixels keep the capture's text and edge phase.
            let dx = offset.x * self.scale;
            let dy = offset.y * self.scale;
            let before = device_bounds(self.capture_clip, self.scale);
            let after = device_bounds(clip, self.scale);
            if dx.fract() != 0.0
                || dy.fract() != 0.0
                || Rect::new(before.x + dx, before.y + dy, before.width, before.height) != after
            {
                return false;
            }
            (logical_bounds(after, self.scale), 0.0)
        };
        let shared_template = self.capture_clip == previous
            && clip == next
            && self.captured_layout.matches_local_translation(layout);
        if !shared_template {
            let mut motion = LayoutMove::new(previous, next, offset, tolerance);
            if (!full_coverage || self.capture_clip != previous)
                && let Some(clips) = &self.sampled_clips
            {
                motion.sampled_clips = Some(clips.iter());
                motion.viewport = layout.clip;
            }
            if !self.captured_layout.matches_translated(
                layout,
                self.resample_origin.is_some() || exact_outer_clip,
                |before, after| translated_geometry_matches(before, after, &mut motion),
            ) {
                return false;
            }
        }
        self.raster_bounds = raster_bounds;
        true
    }
}

pub(super) fn can_crop_sampled_layer(layout: &LayoutNode, scale: f32) -> bool {
    scale >= 1.0 && crate::pixel_aligned(layout.clip, scale)
}

pub(super) fn sampled_clip_regions(layout: &LayoutNode) -> Box<[Rect]> {
    fn visit(layout: &LayoutNode, bounds: Rect, clips: &mut Vec<Rect>) {
        let mut clip = layout.clip.intersect(bounds);
        clip.x -= bounds.x;
        clip.y -= bounds.y;
        clips.push(clip);
        for child in &layout.children {
            visit(child, bounds, clips);
        }
    }
    let mut clips = Vec::new();
    visit(layout, layout.bounds, &mut clips);
    clips.into_boxed_slice()
}

pub(crate) fn device_bounds(bounds: Rect, scale: f32) -> Rect {
    let left = (bounds.x * scale).floor();
    let top = (bounds.y * scale).floor();
    Rect::new(
        left,
        top,
        ((bounds.x + bounds.width) * scale).ceil() - left,
        ((bounds.y + bounds.height) * scale).ceil() - top,
    )
}

pub(crate) fn logical_bounds(bounds: Rect, scale: f32) -> Rect {
    Rect::new(
        bounds.x / scale,
        bounds.y / scale,
        bounds.width / scale,
        bounds.height / scale,
    )
}

impl LayoutMove<'_> {
    pub(super) fn new(previous: Rect, next: Rect, offset: Point, tolerance: f32) -> Self {
        Self {
            previous,
            next,
            offset,
            tolerance,
            sampled_clips: None,
            viewport: next,
            exact_crop: None,
        }
    }
}

fn translated_geometry_matches(
    previous: &LayoutNode,
    next: &LayoutNode,
    motion: &mut LayoutMove<'_>,
) -> bool {
    let translated = |rect: Rect, offset: Point| {
        Rect::new(
            rect.x + offset.x,
            rect.y + offset.y,
            rect.width,
            rect.height,
        )
    };
    let equal = |a: Rect, b: Rect| {
        a == b
            || motion.tolerance > 0.0
                && (a.x - b.x).abs() <= motion.tolerance
                && (a.y - b.y).abs() <= motion.tolerance
                && (a.width - b.width).abs() <= motion.tolerance
                && (a.height - b.height).abs() <= motion.tolerance
    };
    let clip = if let Some(regions) = &mut motion.sampled_clips {
        let Some(region) = regions.next() else {
            return false;
        };
        translated(
            *region,
            Point {
                x: motion.next.x,
                y: motion.next.y,
            },
        )
        .intersect(motion.viewport)
    } else {
        let clip = translated(previous.clip.intersect(motion.previous), motion.offset);
        if let Some(viewport) = motion.exact_crop {
            if !next.local_transform().is_identity() || next.table_pane_clip().is_some() {
                return false;
            }
            clip.intersect(viewport)
        } else {
            clip
        }
    };
    let next_clip = next.clip.intersect(motion.next);
    equal(translated(previous.bounds, motion.offset), next.bounds)
        && (equal(clip, next_clip)
            || (motion.sampled_clips.is_some() || motion.exact_crop.is_some())
                && !shadow::nonempty(clip)
                && !shadow::nonempty(next_clip))
}

impl ShadowMask {
    pub(super) fn delete(
        &self,
        main: &mut Canvas<WGPURenderer>,
        capture: Option<&mut Canvas<WGPURenderer>>,
    ) {
        main.delete_image(self.main.image);
        if let Some(capture) = capture {
            capture.delete_image(self.capture);
        }
    }
}

impl OpacityTilePlacement {
    pub(super) fn new(
        image: ImageId,
        edge: u32,
        scale: f32,
        raster: Rect,
        position: [u32; 2],
    ) -> Self {
        Self {
            image,
            edge,
            scale,
            raster,
            offset: Point {
                x: position[0] as f32 / scale,
                y: position[1] as f32 / scale,
            },
        }
    }
}

impl OpacityAtlas {
    pub(super) fn allocate_slot(&mut self, width: usize, height: usize) -> Option<(usize, usize)> {
        let position = self.slots.add_rect(width, height)?;
        self.allocations.push((width, height));
        Some(position)
    }
}

impl OpacityTile {
    pub(super) fn same_content(
        &self,
        node: &Node,
        layout: &LayoutNode,
        style: OpacityTileStyle,
        fonts: [usize; 2],
    ) -> bool {
        self.capture.moving
            && self.style == style
            && self.capture.fonts == fonts
            && self.layout.bounds.width == layout.bounds.width
            && self.layout.bounds.height == layout.bounds.height
            && self
                .node
                .same_paint_inputs(node, PaintComparison::CompositedLayer)
    }

    pub(super) fn reuse_retained(
        &self,
        node: &Node,
        layout: &LayoutNode,
        clip: Rect,
        device: Rect,
        style: OpacityTileStyle,
        capture: OpacityTileCapture,
        can_crop: bool,
    ) -> Option<[u32; 2]> {
        if self.matches(node, layout, clip, device, style, capture) {
            return Some(self.position);
        }
        let clipped_edges = |clip: Rect, bounds: Rect| {
            [
                clip.x > bounds.x,
                clip.y > bounds.y,
                clip.x + clip.width < bounds.x + bounds.width,
                clip.y + clip.height < bounds.y + bounds.height,
            ]
        };
        let previous = self.layout.bounds;
        let next = layout.bounds;
        // Both captures must already be clipped on the same sides.
        // Switching from a full capture can change soft edge coverage on
        // the opposite side, even when the new cut is pixel-aligned.
        if !can_crop
            || clip == next
            || self.clip == previous
            || self.style != style
            || self.capture.fonts != capture.fonts
            || previous.width != next.width
            || previous.height != next.height
            || clipped_edges(self.clip, previous) != clipped_edges(clip, next)
            || !can_crop_sampled_layer(layout, style.scale)
            || !can_crop_sampled_layer(&self.layout, style.scale)
        {
            return None;
        }
        let offset = Point {
            x: next.x - previous.x,
            y: next.y - previous.y,
        };
        let [dx, dy] = [offset.x * style.scale, offset.y * style.scale];
        let [x, y] = [
            device.x - (self.device.x + dx),
            device.y - (self.device.y + dy),
        ];
        if dx.fract() != 0.0
            || dy.fract() != 0.0
            || x < 0.0
            || y < 0.0
            || x + device.width > self.device.width
            || y + device.height > self.device.height
            || !self
                .node
                .same_paint_inputs(node, PaintComparison::CompositedLayer)
        {
            return None;
        }
        let mut motion = LayoutMove::new(self.clip, clip, offset, 0.0);
        motion.exact_crop = Some(layout.clip);
        self.layout
            .matches_translated(layout, true, |before, after| {
                // Clipping a child can change its own antialiasing. A smaller
                // crop may only reduce the root's visible area.
                (std::ptr::eq(after, layout)
                    || (!before.allows_overflow()
                        && !after.allows_overflow()
                        && before.clip.intersect(before.bounds) == before.bounds
                        && after.clip.intersect(after.bounds) == after.bounds))
                    && translated_geometry_matches(before, after, &mut motion)
            })
            .then(|| [self.position[0] + x as u32, self.position[1] + y as u32])
    }

    pub(super) fn matches(
        &self,
        node: &Node,
        layout: &LayoutNode,
        clip: Rect,
        device: Rect,
        style: OpacityTileStyle,
        capture: OpacityTileCapture,
    ) -> bool {
        if self.style != style
            || self.capture.moving != capture.moving
            || self.capture.fonts != capture.fonts
            || self.device.width != device.width
            || self.device.height != device.height
            || self.layout.bounds.width != layout.bounds.width
            || self.layout.bounds.height != layout.bounds.height
        {
            return false;
        }
        // Only a whole-device-pixel translation can reuse the sampled
        // text and antialiased edges. Retain the full layout comparison.
        let offset = Point {
            x: layout.bounds.x - self.layout.bounds.x,
            y: layout.bounds.y - self.layout.bounds.y,
        };
        let shadow_matches = match (self.capture.mask, capture.mask) {
            (Some(previous), Some(next)) => previous.matches_translation(next, offset),
            (None, None) => true,
            _ => false,
        };
        if !shadow_matches
            || offset.x * style.scale != device.x - self.device.x
            || offset.y * style.scale != device.y - self.device.y
            || Rect::new(
                self.clip.x + offset.x,
                self.clip.y + offset.y,
                self.clip.width,
                self.clip.height,
            ) != clip
            || !self
                .node
                .same_paint_inputs(node, PaintComparison::CompositedLayer)
        {
            return false;
        }
        let mut motion = LayoutMove::new(self.clip, clip, offset, 0.0);
        self.layout
            .matches_translated(layout, capture.moving, |before, after| {
                translated_geometry_matches(before, after, &mut motion)
            })
    }
}

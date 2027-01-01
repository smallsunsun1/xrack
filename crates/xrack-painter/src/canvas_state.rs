//! Save and restore canvas state and resolve transforms, scissors, and compositing.

use super::*;

impl<T> Canvas<T>
where
    T: Renderer,
{
    // State Handling

    /// Pushes and saves the current render state into a state stack.
    ///
    /// A matching [`restore`](Self::restore) pops it. Layers share this
    /// stack: [`begin_layer`](Self::begin_layer) pushes an entry of its own
    /// that [`end_layer`](Self::end_layer), or a `restore()` reaching it,
    /// pops. The stack is bounded at 16,384 levels; a save past that is
    /// still paired with its restore, but nothing draws at that level and
    /// the changes made to the state there are discarded when it unwinds.
    pub fn save(&mut self) {
        if self.push_past_depth_limit(false) {
            return;
        }
        let state = self
            .state_stack
            .last()
            .map_or_else(State::default, |state| *state);

        self.state_stack.push(state);
    }

    /// Restores the previous render state.
    ///
    /// A layer opened by [`begin_layer`](Self::begin_layer) is an entry on
    /// the same stack, so a `restore()` with the layer's own entry on top
    /// closes the layer exactly as [`end_layer`](Self::end_layer) would
    /// (Skia's `saveLayer()` / `restore()` pairing). An unmatched restore at
    /// the base state is ignored.
    pub fn restore(&mut self) {
        if self.pop_past_depth_limit().is_some() {
            // A save or layer past the limit: nothing was drawn.
            return;
        }
        if self
            .layers
            .last()
            .is_some_and(|layer| layer.state_depth == self.state_stack.len())
        {
            self.end_layer();
            return;
        }
        if self.state_stack.len() == 1 {
            return;
        }
        self.pop_state();
    }

    /// Pops the state on top and the clips it owned.
    pub(super) fn pop_state(&mut self) {
        self.state_stack.pop();
        let depth = self.state().clip_depth;
        self.pop_clips_to(depth);
    }

    /// Resets current state to default values. Does not affect the state stack.
    ///
    /// Clips added at this state level are dropped with the rest of the
    /// level's state; clips established by outer levels stay in force, as
    /// they would after a `restore()`.
    pub fn reset(&mut self) {
        // A reset discards pending layers along with the state (WPT
        // 2d.layer.reset); drawing continues where the outermost one began.
        // Entries past the depth limit go with them.
        self.overflow.clear();
        self.discard_open_layers();
        // The clip stack is shared across state levels: this level owns the
        // entries past the depth it inherited from its parent (none at the
        // base level). Resetting the recorded depth without dropping those
        // entries would leave the stencil plane clipping draws the state
        // says are unclipped.
        let inherited_depth = self
            .state_stack
            .len()
            .checked_sub(2)
            .map_or(0, |parent| self.state_stack[parent].clip_depth);
        *self.state_mut() = State {
            clip_depth: inherited_depth,
            ..State::default()
        };
        self.pop_clips_to(inherited_depth);
    }

    /// Saves the current state before calling the callback and restores it afterwards
    ///
    /// This is less error prone than remembering to match `save()` -> `restore()` calls
    pub fn save_with(&mut self, mut callback: impl FnMut(&mut Self)) {
        self.save();

        callback(self);

        self.restore();
    }

    // Render styles

    /// Sets the transparency applied to all rendered shapes.
    ///
    /// Already transparent paths will get proportionally more transparent as well.
    pub fn set_global_alpha(&mut self, alpha: f32) {
        self.state_mut().alpha = alpha;
    }

    /// The active axis-aligned rectangular scissor in target pixels, as x, y, width and height.
    #[doc(hidden)]
    pub fn device_scissor_bounds(&self) -> Option<[f32; 4]> {
        let scissor = self.state().scissor;
        scissor.extent?;
        let (width, height) = self.render_target_size();
        let rect = scissor.device_bounds(width, height)?;
        Some([rect.x, rect.y, rect.w, rect.h])
    }

    /// Device-space clips whose edges require coverage beyond an axis-aligned scissor.
    #[doc(hidden)]
    pub fn device_clip_boxes(&self) -> [Option<DeviceClipBox>; 3] {
        let shape = self.clip_shape().map(|(shape, _)| shape);
        let cut = self.clip_cut();
        let scissor = self.state().scissor;
        let scissor_bounds = self.device_scissor_bounds();
        let transformed_scissor = if scissor_bounds.is_none() {
            scissor.extent.map(|extent| clip::RoundedBox {
                frame: scissor.transform,
                extent,
                radii: [scissor.radius; 2],
            })
        } else {
            None
        };
        [shape, cut, transformed_scissor].map(|shape| {
            let shape = shape?;
            let Transform2D([_, b, c, ..]) = shape.frame;
            let redundant = b == 0.0
                && c == 0.0
                && shape.radii == [0.0; 2]
                && scissor_bounds.is_some_and(|[x, y, width, height]| {
                    let bounds = shape.bounds();
                    bounds.contains(x, y) && bounds.contains(x + width, y + height)
                });
            (!shape.pixel_aligned_rect() && !redundant).then_some(DeviceClipBox(shape))
        })
    }

    /// Reapply a device-space clip on the current target without changing the draw transform.
    #[doc(hidden)]
    pub fn clip_device_box(&mut self, clip: DeviceClipBox) {
        let previous = self.state().transform;
        self.state_mut().transform = clip.0.frame;
        self.clip_path(&clip.0.path(), FillRule::NonZero);
        self.state_mut().transform = previous;
    }

    /// Sets the composite operation.
    pub fn global_composite_operation(&mut self, op: CompositeOperation) {
        self.state_mut().composite_operation = CompositeOperationState::new(op);
    }

    /// Sets the composite operation with custom pixel arithmetic.
    pub fn global_composite_blend_func(
        &mut self,
        src_factor: BlendFactor,
        dst_factor: BlendFactor,
    ) {
        self.global_composite_blend_func_separate(src_factor, dst_factor, src_factor, dst_factor);
    }

    /// Sets the composite operation with custom pixel arithmetic for RGB and alpha components separately.
    pub fn global_composite_blend_func_separate(
        &mut self,
        src_rgb: BlendFactor,
        dst_rgb: BlendFactor,
        src_alpha: BlendFactor,
        dst_alpha: BlendFactor,
    ) {
        self.state_mut().composite_operation = CompositeOperationState {
            src_rgb,
            src_alpha,
            dst_rgb,
            dst_alpha,
        }
    }

    /// Sets a new render target. All drawing operations after this call will happen on the provided render target
    pub fn set_render_target(&mut self, target: RenderTarget) {
        if let RenderTarget::Image(id) = target
            && (self.pending_image_deletions.contains(&id) || self.images.info(id).is_none())
        {
            return;
        }
        if self.current_render_target != target {
            self.append_cmd(Command::new(CommandType::SetRenderTarget(target)));
            self.current_render_target = target;
        }
    }

    /// Anchor gradient dithering to the device pixel grid of a source image.
    /// The origin is that image's pixel coordinate at this render target's top left.
    #[doc(hidden)]
    pub fn set_gradient_dither_origin(&mut self, origin: Option<[f64; 2]>) -> Option<[f64; 2]> {
        let origin = origin
            .filter(|origin| origin.iter().all(|coordinate| coordinate.is_finite()))
            .map(|origin| origin.map(|coordinate| coordinate.round().rem_euclid(256.0)));
        std::mem::replace(&mut self.gradient_dither_origin, origin)
    }

    #[doc(hidden)]
    pub fn gradient_dither_origin(&self) -> Option<[f64; 2]> {
        self.gradient_dither_origin
    }

    /// Whether an ancestor is already collecting this canvas's geometry.
    #[doc(hidden)]
    pub fn has_batch_root(&self) -> bool {
        self.batch_root.is_some()
    }

    /// Install a local geometry boundary. Restore the returned root when
    /// leaving the subtree, including after a failed paint.
    #[doc(hidden)]
    pub fn replace_batch_root(
        &mut self,
        root: Option<std::sync::Arc<renderer::BatchRoot>>,
    ) -> Option<std::sync::Arc<renderer::BatchRoot>> {
        std::mem::replace(&mut self.batch_root, root)
    }

    // Transforms

    /// Resets current transform to a identity matrix.
    pub fn reset_transform(&mut self) {
        self.state_mut().transform = Transform2D::identity();
    }

    #[allow(clippy::many_single_char_names)]
    /// Premultiplies current coordinate system by specified transform.
    pub fn set_transform(&mut self, transform: &Transform2D) {
        self.state_mut().transform.premultiply(transform);
    }

    /// Translates the current coordinate system.
    pub fn translate(&mut self, x: f32, y: f32) {
        let t = Transform2D::translation(x, y);
        self.state_mut().transform.premultiply(&t);
    }

    /// Rotates the current coordinate system. Angle is specified in radians.
    pub fn rotate(&mut self, angle: f32) {
        let t = Transform2D::rotation(angle);
        self.state_mut().transform.premultiply(&t);
    }

    /// Scales the current coordinate system.
    pub fn scale(&mut self, x: f32, y: f32) {
        let t = Transform2D::scaling(x, y);
        self.state_mut().transform.premultiply(&t);
    }

    /// Skews the current coordinate system along X axis. Angle is specified in radians.
    pub fn skew_x(&mut self, angle: f32) {
        let mut t = Transform2D::identity();
        t.skew_x(angle);
        self.state_mut().transform.premultiply(&t);
    }

    /// Skews the current coordinate system along Y axis. Angle is specified in radians.
    pub fn skew_y(&mut self, angle: f32) {
        let mut t = Transform2D::identity();
        t.skew_y(angle);
        self.state_mut().transform.premultiply(&t);
    }

    /// Returns the current transformation matrix
    pub fn transform(&self) -> Transform2D {
        self.state().transform
    }

    // Scissoring

    /// Sets the current scissor rectangle.
    ///
    /// The scissor rectangle is transformed by the current transform.
    pub fn scissor(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.rounded_scissor(x, y, w, h, 0.0);
    }

    /// Sets the current rounded scissor rectangle.
    ///
    /// The scissor rectangle is transformed by the current transform.
    pub fn rounded_scissor(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let state = self.state_mut();

        let w = w.max(0.0);
        let h = h.max(0.0);

        let mut transform = Transform2D::translation(x + w * 0.5, y + h * 0.5);
        transform *= state.transform;
        state.scissor.transform = transform;

        state.scissor.extent = Some([w * 0.5, h * 0.5]);
        state.scissor.radius = r.max(0.0).min(w * 0.5).min(h * 0.5);
    }

    /// Intersects current scissor rectangle with the specified rectangle.
    ///
    /// The scissor rectangle is transformed by the current transform.
    /// Note: in case the rotation of previous scissor rect differs from
    /// the current one, the intersection will be done between the specified
    /// rectangle and the previous scissor rectangle transformed in the current
    /// transform space. The resulting shape is always rectangle.
    pub fn intersect_scissor(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.intersect_rounded_scissor(x, y, w, h, 0.0);
    }

    /// Intersects current scissor rectangle with the specified rounded rectangle.
    ///
    /// The resulting rounded corners are exact when this is the first active
    /// scissor or when the previous clip is a containing rectangle with the same
    /// transform. Other intersections fall back to rectangular scissoring.
    pub fn intersect_rounded_scissor(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let tolerance = self.dist_tol;
        let state = self.state_mut();

        // If no previous scissor has been set, set the scissor as current scissor.
        let Some(extent) = state.scissor.extent else {
            self.rounded_scissor(x, y, w, h, r);
            return;
        };

        // Transform the current scissor rect into current transform space.
        // If there is difference in rotation, this will be approximation.

        let Transform2D([a, b, c, d, tx, ty]) = state.scissor.transform / state.transform;

        let ex = extent[0];
        let ey = extent[1];

        let tex = ex * a.abs() + ey * c.abs();
        let tey = ex * b.abs() + ey * d.abs();

        let rect = Rect::new(tx - tex, ty - tey, tex * 2.0, tey * 2.0);
        let res = rect.intersect(Rect::new(x, y, w, h));

        let requested = Rect::new(x, y, w, h);
        let requested_contains_existing = requested.x <= rect.x + tolerance
            && requested.y <= rect.y + tolerance
            && rect.x + rect.w <= requested.x + requested.w + tolerance
            && rect.y + rect.h <= requested.y + requested.h + tolerance;
        if r <= 0.0 && state.scissor.radius > 0.0 && requested_contains_existing {
            return;
        }

        if r <= 0.0 && state.scissor.radius > 0.0 {
            let radius = state.scissor.radius;
            let contains_point = |x: f32, y: f32| {
                let left = rect.x + radius;
                let right = rect.x + rect.w - radius;
                let top = rect.y + radius;
                let bottom = rect.y + rect.h - radius;
                let dx = if x < left {
                    left - x
                } else if x > right {
                    x - right
                } else {
                    0.0
                };
                let dy = if y < top {
                    top - y
                } else if y > bottom {
                    y - bottom
                } else {
                    0.0
                };
                dx * dx + dy * dy <= (radius + tolerance) * (radius + tolerance)
            };
            let rounded_contains_requested = contains_point(requested.x, requested.y)
                && contains_point(requested.x + requested.w, requested.y)
                && contains_point(requested.x, requested.y + requested.h)
                && contains_point(requested.x + requested.w, requested.y + requested.h);
            if rounded_contains_requested {
                self.scissor(res.x, res.y, res.w, res.h);
            } else {
                self.rounded_scissor(res.x, res.y, res.w, res.h, radius);
            }
            return;
        }

        let contains_requested = rect.x <= requested.x + tolerance
            && rect.y <= requested.y + tolerance
            && requested.x + requested.w <= rect.x + rect.w + tolerance
            && requested.y + requested.h <= rect.y + rect.h + tolerance;
        if contains_requested {
            self.rounded_scissor(requested.x, requested.y, requested.w, requested.h, r);
        } else {
            self.scissor(res.x, res.y, res.w, res.h);
        }
    }

    /// Reset and disables scissoring.
    pub fn reset_scissor(&mut self) {
        self.state_mut().scissor = Scissor::default();
    }

    //

    #[expect(
        clippy::expect_used,
        reason = "The canvas always retains its initial state."
    )]
    pub(super) fn state(&self) -> &State {
        self.state_stack
            .last()
            .expect("The canvas always retains its initial state.")
    }

    #[expect(
        clippy::expect_used,
        reason = "The canvas always retains its initial state."
    )]
    pub(super) fn state_mut(&mut self) -> &mut State {
        self.state_stack
            .last_mut()
            .expect("The canvas always retains its initial state.")
    }
}

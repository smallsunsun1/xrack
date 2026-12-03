//! What fits: the transient image budget, the filter work budget, the state
//! depth limit and the store sizing against the texture limit.

use super::*;

/// The blur padding a store of `extent` px can afford under the backend's
/// texture `limit`, given that stores round up to `granularity`: the full
/// `pad` when it fits, else what leaves the rounded store within the limit,
/// never negative. A layer or shadow at the limit then captures with its
/// reach truncated at the store edge rather than passing through.
pub(crate) fn bounded_pad(pad: f32, extent: f32, limit: usize, granularity: usize) -> f32 {
    if pad <= 0.0 {
        return 0.0;
    }
    let room = limit as f32 - extent.ceil() - granularity as f32;
    pad.min((room * 0.5).floor().max(0.0))
}

/// A blur's reach around a store, per axis: three sigma of the quadrature
/// sum of each axis's `sigmas` (each within the chain bound), rounded up;
/// `None` without a blur on either axis.
pub(crate) fn blur_reach(sigmas: impl IntoIterator<Item = [f32; 2]>) -> Option<[f32; 2]> {
    let mut sigma_sq = [0.0f32; 2];
    for pair in sigmas {
        for (sum, sigma) in sigma_sq.iter_mut().zip(pair) {
            if let Some(sigma) = chain_blur_sigma(sigma) {
                *sum += sigma * sigma;
            }
        }
    }
    (sigma_sq[0] > 0.0 || sigma_sq[1] > 0.0).then(|| sigma_sq.map(|sq| (sq.sqrt() * 3.0).ceil()))
}

/// A chain's reach around a store, per axis: the reach of its blurs
/// ([`blur_reach`]) plus the radius of each morphology - a dilation carries
/// content outward by it, an erosion reads that far beyond the store to
/// erode the edge rightly, instead of into the transparent outside - and
/// the magnitude of each offset, rounded up; `None` when nothing reaches.
pub(crate) fn chain_reach(filters: &[ImageFilter]) -> Option<[f32; 2]> {
    let mut reach = blur_reach(filters.iter().filter_map(|f| match f {
        ImageFilter::GaussianBlur { sigma_x, sigma_y } => Some([*sigma_x, *sigma_y]),
        _ => None,
    }))
    .unwrap_or([0.0; 2]);
    for filter in filters {
        match *filter {
            ImageFilter::Morphology {
                radius_x, radius_y, ..
            } => {
                reach[0] += morphology_radius(radius_x);
                reach[1] += morphology_radius(radius_y);
            }
            ImageFilter::Offset { dx, dy } => {
                reach[0] += offset_pixels(dx).abs().ceil();
                reach[1] += offset_pixels(dy).abs().ceil();
            }
            _ => {}
        }
    }
    (reach[0] > 0.0 || reach[1] > 0.0).then_some(reach)
}

/// The pixel a store keeps beyond its content on every side for antialiased
/// edges.
pub(crate) const FRINGE_PAD: f32 = 2.0;

/// A store's extent as exact ends, before rounding: what a layer or a
/// shadow's coverage captures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StoreSpan {
    pub(crate) x0: f32,
    pub(crate) y0: f32,
    pub(crate) x1: f32,
    pub(crate) y1: f32,
}

impl StoreSpan {
    /// `x0..x1` by `y0..y1`, padded by `pad` (per axis) on every side.
    pub(crate) fn padded(x0: f32, y0: f32, x1: f32, y1: f32, pad: [f32; 2]) -> Self {
        Self {
            x0: x0 - pad[0],
            y0: y0 - pad[1],
            x1: x1 + pad[0],
            y1: y1 + pad[1],
        }
    }

    /// Kept within `pad` (per axis) of a `width` x `height` canvas: content
    /// further out cannot reach into it.
    pub(crate) fn clamped(self, width: f32, height: f32, pad: [f32; 2]) -> Self {
        Self {
            x0: self.x0.max(-pad[0]),
            y0: self.y0.max(-pad[1]),
            x1: self.x1.min(width + pad[0]),
            y1: self.y1.min(height + pad[1]),
        }
    }

    /// Grown to take in what casts a shadow into it - the source up to the
    /// `offset` away, plus the blur's `spread` - as far as a store within the
    /// texture `limit` leaves room.
    pub(crate) fn with_shadow_reach(self, offset: [f32; 2], spread: f32, limit: usize) -> Self {
        let [dx, dy] = offset;
        let (x0, x1) = reach_within(
            self.x0,
            self.x1,
            (dx + spread).max(0.0),
            (spread - dx).max(0.0),
            limit,
        );
        let (y0, y1) = reach_within(
            self.y0,
            self.y1,
            (dy + spread).max(0.0),
            (spread - dy).max(0.0),
            limit,
        );
        Self { x0, y0, x1, y1 }
    }

    /// The store: ends rounded outward to whole pixels, size rounded up to
    /// `granularity`.
    pub(crate) fn store(self, granularity: usize) -> StorePlan {
        let (x0, y0, x1, y1) = (
            self.x0.floor(),
            self.y0.floor(),
            self.x1.ceil(),
            self.y1.ceil(),
        );
        StorePlan {
            origin: (x0, y0),
            width: transient::round_up((x1 - x0) as usize, granularity),
            height: transient::round_up((y1 - y0) as usize, granularity),
        }
    }
}

/// A store's origin in device space and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StorePlan {
    pub(crate) origin: (f32, f32),
    pub(crate) width: usize,
    pub(crate) height: usize,
}

impl StorePlan {
    /// Whether the backend can hold it: non-empty and within its texture
    /// `limit`.
    pub(crate) fn fits(&self, limit: usize) -> bool {
        self.width > 0 && self.height > 0 && self.width <= limit && self.height <= limit
    }
}

/// `lo..hi` grown by up to `before` and `after` and rounded outward, as
/// far as a store of `limit` pixels leaves room; short of room, each side
/// gets its share of what is left.
fn reach_within(lo: f32, hi: f32, before: f32, after: f32, limit: usize) -> (f32, f32) {
    let fit = (limit - limit % transient::LAYER_GRANULARITY) as f32;
    let grown = ((lo - before).floor(), (hi + after).ceil());
    if before + after <= 0.0 || grown.1 - grown.0 <= fit {
        return grown;
    }
    let (lo, hi) = (lo.floor(), hi.ceil());
    let scale = ((fit - (hi - lo)).max(0.0) / (before + after)).min(1.0);
    (lo - (before * scale).floor(), hi + (after * scale).floor())
}

/// The deepest the state stack goes, WebKit's canvas limit. A level costs
/// about a hundred bytes plus whatever it clips, so this bounds the stack
/// near 1.6 MiB however deeply an untrusted scene nests. Past it the canvas
/// saturates: a `save()` or `begin_layer()` becomes one entry that its
/// `restore()` or `end_layer()` pairs with, and until the last of those
/// entries pops nothing draws and the changes made to the state are
/// discarded - the conservative reading of every effect a layer past the
/// limit could have declared.
pub(crate) const MAX_STATE_DEPTH: usize = 16 * 1024;

pub(crate) const DEFAULT_FILTER_WORK_BUDGET: u64 = 4 * 1024 * 1024 * 1024;

impl<T> Canvas<T>
where
    T: Renderer,
{
    /// Whether the stack is past [`MAX_STATE_DEPTH`]: nothing draws until
    /// the entries past it are popped.
    pub(crate) fn saturated(&self) -> bool {
        !self.overflow.is_empty()
    }

    /// Records a save or layer past [`MAX_STATE_DEPTH`] and says so; below
    /// the limit it records nothing and the caller pushes a real level. The
    /// first entry snapshots the deepest real state, which setters keep
    /// writing into meanwhile; popping the last entry restores the snapshot.
    #[expect(
        clippy::expect_used,
        reason = "Saturation starts with a full state stack."
    )]
    pub(crate) fn push_past_depth_limit(&mut self, layer: bool) -> bool {
        if !self.saturated() && self.state_stack.len() < MAX_STATE_DEPTH {
            return false;
        }
        if self.overflow.is_empty() {
            self.overflow_state = *self
                .state_stack
                .last()
                .expect("Saturation starts with a full state stack.");
        }
        if !self.warned_overflow {
            self.warned_overflow = true;
            log::warn!("the state stack is {MAX_STATE_DEPTH} deep: nothing draws until it unwinds");
        }
        self.overflow.push(layer);
        true
    }

    /// Pops the innermost entry past the limit, reporting whether it was a
    /// layer; the last one restores the state saved when saturation began.
    pub(crate) fn pop_past_depth_limit(&mut self) -> Option<bool> {
        let layer = self.overflow.pop()?;
        self.restore_after_saturation();
        Some(layer)
    }

    /// Pops through the innermost layer entry past the limit; false, popping
    /// nothing, when none of the entries is a layer.
    pub(crate) fn pop_layer_past_depth_limit(&mut self) -> bool {
        let Some(boundary) = self.overflow.iter().rposition(|&layer| layer) else {
            return false;
        };
        self.overflow.truncate(boundary);
        self.restore_after_saturation();
        true
    }

    #[expect(
        clippy::expect_used,
        reason = "The initial canvas state remains in the stack."
    )]
    pub(crate) fn restore_after_saturation(&mut self) {
        if self.overflow.is_empty() {
            *self
                .state_stack
                .last_mut()
                .expect("The initial canvas state remains in the stack.") = self.overflow_state;
        }
    }

    pub(crate) fn defer_image_deletion(&mut self, id: ImageId) {
        // A layer's store or scratch is the canvas's own.
        if self.transients.owns(id)
            || self.images.info(id).is_none()
            || !self.pending_image_deletions.insert(id)
        {
            return;
        }
        if self.current_render_target == RenderTarget::Image(id) {
            self.set_render_target(RenderTarget::Screen);
        }
        for layer in &mut self.layers {
            if layer.previous_target == RenderTarget::Image(id) {
                layer.previous_target = RenderTarget::Screen;
            }
        }
        self.forget_clip_target(RenderTarget::Image(id));
    }

    /// Acquires a transient offscreen image from the pool; see `transient.rs`.
    pub(crate) fn acquire_transient_image(
        &mut self,
        width: usize,
        height: usize,
        flags: ImageFlags,
    ) -> Result<ImageId, ErrorKind> {
        self.transients
            .acquire(&mut self.images, &mut self.renderer, width, height, flags)
    }

    pub(crate) fn acquire_transient_image_reserving(
        &mut self,
        width: usize,
        height: usize,
        flags: ImageFlags,
        headroom: usize,
    ) -> Result<ImageId, ErrorKind> {
        self.transients.acquire_reserving(
            &mut self.images,
            &mut self.renderer,
            width,
            height,
            flags,
            headroom,
        )
    }

    /// Returns a transient image to the pool once every command that reads it
    /// has been recorded.
    pub(crate) fn release_transient_image(&mut self, id: ImageId) {
        // The pool may hand the image to the next layer; clip state from a
        // discarded layer's store must not follow it there.
        self.forget_clip_target(RenderTarget::Image(id));
        self.transients.release(&self.images, id);
    }

    /// Cancels a reservation before it records commands. Fresh images are
    /// freed immediately; reused images remain alive for earlier commands.
    pub(crate) fn rollback_transient_image(&mut self, id: ImageId) {
        self.forget_clip_target(RenderTarget::Image(id));
        self.transients
            .rollback(&mut self.images, &mut self.renderer, id);
    }

    /// Returns the backend-estimated bytes charged to the transient budget,
    /// including conservative attachment and blur-scratch reservations. This
    /// is an admission estimate, not a renderer-wide live-allocation counter.
    pub fn transient_image_bytes(&self) -> usize {
        self.transients.bytes()
    }

    /// Caps the estimated cost admitted for transient layer, filter, mask, and
    /// shadow images. The default is 128 MiB. Work that does not fit degrades
    /// as documented by the operation. Smaller targets should set a
    /// platform-appropriate value.
    pub fn set_transient_image_budget(&mut self, bytes: usize) {
        self.transients.set_budget(bytes);
    }

    /// Caps texture-sampling work recorded between flushes by filter chains,
    /// turbulence and shadow blurs. The default is roughly 4 billion samples.
    /// Work that does not fit degrades as documented by the operation.
    pub fn set_filter_work_budget(&mut self, samples: u64) {
        self.filter_work_budget = samples;
    }

    pub(crate) fn reserve_filter_work(&mut self, work: u64) -> bool {
        if self.filter_work.saturating_add(work) > self.filter_work_budget {
            return false;
        }
        self.filter_work = self.filter_work.saturating_add(work);
        true
    }

    pub(crate) fn refund_filter_work(&mut self, work: u64) {
        self.filter_work = self.filter_work.saturating_sub(work);
    }

    /// Deletes the frame's transient images, except those of layers still
    /// open across the flush: a layer's draws so far already live in its
    /// capture and the ones still to come must land in the same image, and
    /// its effects draw at `end_layer` through the images reserved for them
    /// with it.
    pub(crate) fn release_transient_images(&mut self) {
        let held: Vec<ImageId> = self.layers.iter().flat_map(LayerRecord::images).collect();
        self.transients
            .release_all(&mut self.images, &mut self.renderer, &held);
    }

    pub(crate) fn release_pending_images(&mut self) {
        // What an open layer still reads at its composite: its mask and
        // its blends' backdrops.
        let held: HashSet<ImageId> = self
            .layers
            .iter()
            .flat_map(|layer| {
                let backdrops = layer
                    .effects
                    .filters
                    .iter()
                    .filter_map(|filter| match filter {
                        ImageFilter::Blend { backdrop, .. } => Some(*backdrop),
                        _ => None,
                    });
                layer
                    .effects
                    .mask
                    .map(|mask| mask.image)
                    .into_iter()
                    .chain(backdrops)
            })
            .collect();
        let releasable: Vec<ImageId> = self
            .pending_image_deletions
            .iter()
            .filter(|id| !held.contains(id))
            .copied()
            .collect();
        for id in releasable {
            self.pending_image_deletions.remove(&id);
            self.images.remove(&mut self.renderer, id);
        }
    }
}

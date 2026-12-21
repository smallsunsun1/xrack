//! Clipping to a path: the clip stack, the boxes ([`shape`]) and coverage
//! masks ([`mask`]) that each draw's fragment shader evaluates, and the
//! stencil plane - its replay per target and the quads that arm and resolve
//! it - for what neither takes.

use std::collections::BTreeMap;

use super::*;
use crate::path::PathCache;
use rgb::FromSlice;

mod coverage;
mod fill;
mod intersection;
mod mask;
mod shape;
pub(crate) use fill::{FillMasks, THIN_FILL_SPAN, is_thin};
use fill::{PlacedMask, Placement};
#[doc(hidden)]
pub use mask::DeviceClipPath;
pub(crate) use mask::{ClipMasks, MaskImage};
use mask::{ConvexClip, MaskOutline};
pub(crate) use shape::{ClipCoverage, RectFill, RoundedBox};

#[derive(Debug)]
pub(crate) struct ClipGeometry {
    pub(crate) vertices: Box<[Vertex]>,
}

struct MaskScope {
    within: [i32; 4],
    parent: Option<(Rc<MaskImage>, [i32; 2])>,
}

#[derive(Debug)]
pub(crate) struct ClipEntry {
    pub(crate) target: RenderTarget,
    pub(crate) kind: ClipKind,
}

#[derive(Debug)]
pub(crate) enum ClipKind {
    /// Rasterized into the target's stencil clip plane.
    Stencil {
        geometry: Rc<ClipGeometry>,
        fill_rule: FillRule,
        bounds: Bounds,
        prior_armed: Rect,
        armed: Rect,
    },
    /// Evaluated by each draw's fragment shader, in device space, as the
    /// coverage worked out when the clip was taken. The innermost one on a
    /// target is the one in force: each is stacked as what it leaves of the
    /// one before it. Where the clip and the shape make no one box, `cut` is
    /// a box with square corners and parallel sides that cuts the shape,
    /// carried by each draw in the scissor's place: the cuts on a target
    /// clip together as what all of them cover.
    Shape {
        shape: RoundedBox,
        coverage: ClipCoverage,
        cut: Option<RoundedBox>,
    },
    /// Read by each draw's fragment shader from a coverage mask whose
    /// corner lies at `origin` on the target. The innermost one on a target
    /// is the one in force: each is rasterized as what it leaves of the one
    /// before it.
    Mask {
        mask: Rc<MaskImage>,
        origin: [i32; 2],
    },
}

/// How much finer than a fill's outline a mask's is flattened: at a 64th of
/// the tolerance a curve's chords stay within a few hundredths of a pixel of
/// it, where a fill's are up to a fifth of a pixel inside - a ring of circles
/// 38 and 18 pixels in radius is then 0.005 of a pixel's coverage from its
/// area on average and 0.02 at worst, against 0.064 and 0.22.
pub(crate) const MASK_TESSELLATION: f32 = 1.0 / 64.0;
/// A cropped fill mask spans at most one `THIN_FILL_SPAN` of pixels.
const MASK_TILE_EDGE: i32 = 256;
const MASK_TILE_POINT_BUDGET: usize = THIN_FILL_SPAN as usize * 8;

/// The page on which a prepared mask's texel coordinates are valid.
#[derive(Clone, Copy)]
struct FillMaskPage {
    image: ImageId,
    size: [usize; 2],
}

struct FillMaskContours<'a> {
    paths: Vec<Vec<[f32; 2]>>,
    rule: FillRule,
    resolve_winding: bool,
    intersections: &'a [MaskOutline],
}

#[derive(Default)]
struct FillMaskTile {
    paths: Vec<usize>,
    clips: Vec<ClipTilePath>,
}

struct ClipTilePath {
    outline: usize,
    child: usize,
    path: usize,
}

fn mask_tiles(contour: &[[f32; 2]], target: Bounds) -> impl Iterator<Item = (i32, i32)> {
    let bounds = Bounds::from_points(contour.iter().map(|&[x, y]| (x, y))).intersect(target);
    let extent = (bounds.minx < bounds.maxx && bounds.miny < bounds.maxy).then_some([
        bounds.minx.floor() as i32,
        bounds.miny.floor() as i32,
        bounds.maxx.ceil() as i32,
        bounds.maxy.ceil() as i32,
    ]);
    extent.into_iter().flat_map(|[left, top, right, bottom]| {
        (top / MASK_TILE_EDGE..=(bottom - 1) / MASK_TILE_EDGE).flat_map(move |y| {
            (left / MASK_TILE_EDGE..=(right - 1) / MASK_TILE_EDGE).map(move |x| (y, x))
        })
    })
}

/// The coverage mask a draw carries: the image, where its corner lies on
/// the target, the pixels it spans there and what one of them is of the
/// image, which is no smaller. `hard` takes a pixel whole or not at all,
/// for an operation that coverage cannot bound.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct MaskCoverage {
    pub(crate) image: ImageId,
    pub(crate) origin: [f32; 2],
    pub(crate) size: [f32; 2],
    pub(crate) texel: [f32; 2],
    pub(crate) hard: bool,
    pub(crate) normalize: bool,
}

impl MaskCoverage {
    /// The device rectangle outside which the mask is empty: the pixels it
    /// spans.
    pub(crate) fn reach(&self) -> Bounds {
        Bounds {
            minx: self.origin[0],
            miny: self.origin[1],
            maxx: self.origin[0] + self.size[0],
            maxy: self.origin[1] + self.size[1],
        }
    }
}

/// What clips a draw: the clip shape and the scissor - the boxes - and the
/// coverage mask.
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct DrawClip {
    pub(crate) shape: Option<ClipCoverage>,
    pub(crate) scissor: Scissor,
    pub(crate) mask: Option<MaskCoverage>,
}

pub(crate) struct DeviceClips {
    boxes: [Option<RoundedBox>; 3],
    polygons: Vec<ConvexClip>,
    outlines: Vec<MaskOutline>,
    pixel_crop: Option<Bounds>,
}

impl DeviceClips {
    pub(crate) fn cuts_bounds(&self, bounds: Bounds, fringe: f32) -> bool {
        let bounds = bounds_with_fringe(bounds, fringe);
        !self.outlines.is_empty()
            || self.boxes.iter().flatten().any(|clip| {
                !clip
                    .coverage(fringe)
                    .is_some_and(|coverage| coverage.holds(&bounds))
            })
            || self.polygons.iter().any(|clip| !clip.holds(bounds))
    }
}

fn bounds_with_fringe(bounds: Bounds, fringe: f32) -> Bounds {
    Bounds {
        minx: bounds.minx - fringe,
        miny: bounds.miny - fringe,
        maxx: bounds.maxx + fringe,
        maxy: bounds.maxy + fringe,
    }
}

/// The boxes a draw meets: the clip shape - with the scissor, where the two
/// make one box - and the scissor left beside it, as the scissor it is and
/// as a box of its own. Worked out for a scissor and a shape, and kept for
/// the draws that follow under the same two.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ClipBoxes {
    of: (Scissor, Option<RoundedBox>, Option<RoundedBox>),
    shape: Option<(RoundedBox, ClipCoverage)>,
    scissor: Scissor,
    scissor_box: Option<(RoundedBox, ClipCoverage)>,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct ClipPlaneState {
    pub(crate) count: usize,
    pub(crate) dirty: bool,
    pub(crate) armed: Rect,
}

impl<T> Canvas<T>
where
    T: Renderer,
{
    /// Drops the clips above `depth`. Their target planes are reconciled only
    /// when drawing resumes on them, so consecutive restores coalesce.
    #[expect(
        clippy::expect_used,
        reason = "Every saved clip entry was registered with its target plane."
    )]
    pub(crate) fn pop_clips_to(&mut self, depth: usize) {
        if self.clip_stack.len() <= depth {
            return;
        }

        let mut removed = HashMap::<RenderTarget, (usize, Rect)>::new();
        for entry in self.clip_stack.drain(depth..) {
            if let ClipKind::Stencil { prior_armed, .. } = entry.kind {
                removed
                    .entry(entry.target)
                    .and_modify(|(count, _)| *count += 1)
                    .or_insert((1, prior_armed));
            }
        }
        for (target, (count, armed)) in removed {
            let plane = self
                .clip_planes
                .get_mut(&target)
                .expect("a clip entry has a target plane");
            plane.count -= count;
            plane.dirty = true;
            plane.armed = armed;
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "A dirty clip plane was looked up before it is replayed."
    )]
    pub(crate) fn reconcile_current_clip_plane(&mut self) {
        // A suppressed layer records no current-target draws, so defer stencil
        // repair instead of marking an unrecorded replay clean.
        if self.commands_suppressed() {
            return;
        }
        let target = self.current_render_target;
        let dirty = self
            .clip_planes
            .get(&target)
            .is_some_and(|plane| plane.dirty);
        if !dirty {
            return;
        }
        self.clip_planes
            .get_mut(&target)
            .expect("A dirty clip plane was looked up before it is replayed.")
            .dirty = false;
        self.replay_clip_stack();
        if self
            .clip_planes
            .get(&target)
            .is_some_and(|plane| plane.count == 0)
        {
            self.clip_planes.remove(&target);
        }
    }

    /// Whether the stencil clip gates draws into the current render target:
    /// some clip on the stack was taken on it.
    pub(crate) fn clip_active(&self) -> bool {
        self.clip_planes
            .get(&self.current_render_target)
            .is_some_and(|plane| plane.count != 0)
    }

    pub(crate) fn forget_clip_target(&mut self, target: RenderTarget) {
        let removed: Vec<usize> = self
            .clip_stack
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| (entry.target == target).then_some(index))
            .collect();
        if !removed.is_empty() {
            for state in &mut self.state_stack {
                state.clip_depth -= removed.partition_point(|&index| index < state.clip_depth);
            }
            self.clip_stack.retain(|entry| entry.target != target);
        }
        self.clip_planes.remove(&target);
    }

    /// Intersects the clip region with `path` under the current transform,
    /// with `fill_rule` as the clip-rule: Canvas 2D `clip()`, SVG `clip-path`
    /// and `clip-rule`. Drawing after this call is limited to the
    /// intersection of every clip taken on the current render target.
    ///
    /// A clip's edge takes coverage as a fill's does. A clip whose path
    /// outlines a rectangle (under any transform), a rounded rectangle, one
    /// rounded at the two corners of a side only, or an ellipse is a shape
    /// that the fragment shader of each draw under it evaluates, and a
    /// rectangle with sides parallel to a shape that it cuts clips with it
    /// in the scissor's place; any other clip is rasterized into a coverage
    /// mask, one byte for each pixel of its bounds, that those shaders read.
    /// A mask is kept, within a budget
    /// ([`set_clip_mask_budget`](Self::set_clip_mask_budget)), while its clip
    /// does not change or moves by whole pixels. Canvas can draw through a
    /// temporary mask when the cache is full. A stencil clip takes each
    /// pixel whole. A shape is also taken on the stencil if a draw reaches past it
    /// under it with a composite operation that changes the destination
    /// where the source is transparent ([`CompositeOperation::Copy`],
    /// `SourceIn`, `SourceOut`, `DestinationIn`, `DestinationAtop`); under a
    /// mask such an operation takes each pixel whole or not at all.
    ///
    /// A draw that stays inside a shape is not clipped: an edge it shares
    /// with the clip is its own. A draw that reaches past it takes the
    /// clip's coverage over its own, so that where the two share an edge a
    /// pixel half inside is a quarter covered - except an upright rectangle
    /// filled under an upright shape or cut, which is cut to a rectangular
    /// one and drawn as a rounded one it covers. A scissor meets a draw as a
    /// shape does, and one that makes one box with the shape - around it,
    /// inside it, or two rectangles with parallel sides - clips with it as
    /// that box: an edge the two share takes coverage once. A mask's
    /// coverage multiplies every draw under it.
    ///
    /// Clips are part of the saved state - [`restore`](Self::restore) drops
    /// the clips taken since the matching [`save`](Self::save) - and belong
    /// to the render target they were taken on: a clip on the canvas still
    /// applies when a layer opened on it is composited back, and a clip taken
    /// inside a layer or while rendering into an image gates only that layer
    /// or image.
    ///
    /// [`clear_rect`](Self::clear_rect) is not clipped; a Canvas 2D
    /// `clearRect` under a clip is a fill of the rect with an opaque paint
    /// under [`CompositeOperation::DestinationOut`].
    pub fn clip_path(&mut self, path: &Path, fill_rule: FillRule) {
        if self.saturated() {
            // Nothing draws past the depth limit, so nothing to gate; the
            // clip would only cost geometry.
            return;
        }
        if self.clip_to_shape(path) || self.clip_to_mask(&[(path, fill_rule)]) {
            return;
        }
        let (geometry, bounds) = self.stencil_geometry(path, &self.state().transform);
        self.clip_to_stencil(geometry, bounds, fill_rule);
    }

    /// Intersects the clip region with the union of `paths`, each under its
    /// own fill rule and all under the current transform: an SVG `clipPath`
    /// with several children, each with its `clip-rule`. One path clips as
    /// [`clip_path`](Self::clip_path) does, none leaves nothing to draw on.
    ///
    /// The union is taken in a coverage mask, where children that share an
    /// edge leave no seam along it. When the masks' budget
    /// ([`set_clip_mask_budget`](Self::set_clip_mask_budget)) has no room
    /// for it the children clip as one path under the first one's rule, on
    /// the stencil: children that overlap under even-odd, or wind opposite
    /// ways, then cut holes into one another.
    pub fn clip_paths(&mut self, paths: &[(&Path, FillRule)]) {
        if let [(path, fill_rule)] = paths {
            return self.clip_path(path, *fill_rule);
        }
        if self.saturated() || self.clip_to_mask(paths) {
            return;
        }
        let transform = self.state().transform;
        let mut vertices = Vec::new();
        let mut bounds = Bounds::default();
        for (path, _) in paths {
            let path_cache = path.cache(&transform, self.tess_tol, self.dist_tol);
            vertices.extend(path_cache.winding_triangles());
            bounds = Bounds {
                minx: bounds.minx.min(path_cache.bounds.minx),
                miny: bounds.miny.min(path_cache.bounds.miny),
                maxx: bounds.maxx.max(path_cache.bounds.maxx),
                maxy: bounds.maxy.max(path_cache.bounds.maxy),
            };
        }
        let geometry = Rc::new(ClipGeometry {
            vertices: vertices.into_boxed_slice(),
        });
        let fill_rule = paths
            .first()
            .map_or(FillRule::NonZero, |(_, fill_rule)| *fill_rule);
        self.clip_to_stencil(geometry, bounds, fill_rule);
    }

    /// The retained masks' budget in bytes: a mask holds a byte for each pixel of
    /// its clip's bounds, and an image of as many.
    pub fn clip_mask_budget(&self) -> usize {
        self.clip_masks.budget()
    }

    /// What the retained masks and spare textures hold, in bytes.
    pub fn clip_mask_bytes(&self) -> usize {
        self.clip_masks.bytes()
    }

    /// Sets the budget of the coverage masks that antialias clips to paths
    /// which are no rectangle, rounded rectangle or ellipse. A mask is kept
    /// while a clip holds it and for two frames after, so that a clip which
    /// has not changed costs a lookup. In Canvas device-pixel mode, a mask
    /// outside the cache budget is retained through drawing and then released.
    /// Other drawing modes use the stencil for such clips. A budget of zero
    /// explicitly selects the stencil for path masks.
    pub fn set_clip_mask_budget(&mut self, bytes: usize) {
        self.clip_masks.set_budget(bytes);
    }

    /// Whether an antialiased thin fill - twice its area over its perimeter
    /// under two pixels, its bounds spanning at most 65,536 - is drawn
    /// through a coverage mask, as it is by default: the fringes of its
    /// edges would over-ink it. The masks share an atlas that
    /// grows from a quarter of a megabyte to four as frames need and shrinks
    /// when a moving scene's masks need less, and at most 256 are made a
    /// frame; past either a thin fill is filled as any other.
    pub fn set_thin_fill_masks(&mut self, enabled: bool) {
        self.fill_masks.set_enabled(enabled);
    }

    /// Intersects the stencil clip plane of the current render target with
    /// `geometry`, the winding fans of a clip, under `fill_rule`.
    fn clip_to_stencil(&mut self, geometry: Rc<ClipGeometry>, bounds: Bounds, fill_rule: FillRule) {
        self.reconcile_current_clip_plane();
        let target = self.current_render_target;
        let target_rect = self.render_target_rect();
        let path_rect = Self::clip_bounds(bounds, target_rect);
        let previous_armed = self
            .clip_planes
            .get(&target)
            .map_or(target_rect, |plane| plane.armed);

        if !self.clip_active() {
            self.emit_clip_reset(true);
        }
        self.emit_clip_fill(&geometry, fill_rule, previous_armed);
        let armed = previous_armed.intersect(path_rect);
        self.clip_stack.push(ClipEntry {
            target,
            kind: ClipKind::Stencil {
                geometry,
                fill_rule,
                bounds,
                prior_armed: previous_armed,
                armed,
            },
        });
        let plane = self.clip_planes.entry(target).or_insert(ClipPlaneState {
            count: 0,
            dirty: false,
            armed: target_rect,
        });
        plane.count += 1;
        plane.armed = armed;
        self.state_mut().clip_depth = self.clip_stack.len();
    }

    /// Takes the clip as a coverage mask for the fragment shader: the union
    /// of `paths`, each under its rule, cut by the mask already in force on
    /// the target. Canvas can draw through a temporary mask after the cache
    /// fills. A clip that cannot record a mask leaves it to the stencil.
    fn clip_to_mask(&mut self, paths: &[(&Path, FillRule)]) -> bool {
        if self.clip_masks.budget() == 0 {
            return false;
        }
        let transform = self.state().transform;
        // Flattened finer than a fill's outline, whose fringe hides what a
        // mask's exact area would show: the path's own cache, kept at the
        // fill's tolerance, is not used.
        let tolerance = self.tess_tol * MASK_TESSELLATION;
        let target = self.current_render_target;
        let scope = self.mask_scope();
        // The clip bit for bit: asked for as before, it has its mask. It is
        // built where the last one was, so that one found again allocates
        // nothing.
        let mut request = std::mem::take(&mut self.clip_masks.request);
        request.clear();
        request.push(u32::from(self.device_pixel_coverage));
        request.push(paths.len() as u32);
        for &(path, fill_rule) in paths {
            request.push(u32::from(fill_rule == FillRule::EvenOdd));
            path.words(&mut request);
        }
        request.extend(transform.0.map(f32::to_bits));
        request.extend([tolerance.to_bits(), self.dist_tol.to_bits()]);
        request.extend(scope.within.map(|side| side as u32));
        if let Some((parent, at)) = &scope.parent {
            request.extend([
                parent.id as u32,
                (parent.id >> 32) as u32,
                at[0] as u32,
                at[1] as u32,
            ]);
        }
        if let Some((mask, origin)) = self.clip_masks.asked(&request) {
            self.clip_masks.request = request;
            self.clip_stack.push(ClipEntry {
                target,
                kind: ClipKind::Mask { mask, origin },
            });
            self.state_mut().clip_depth = self.clip_stack.len();
            return true;
        }
        // A new request is remembered by a copy, the buffer kept for the next.
        let remembered = request.clone();
        self.clip_masks.request = request;
        let mut outline = MaskOutline::default();
        for &(path, fill_rule) in paths {
            let mut path_cache =
                path::PathCache::new(path.verbs(), &transform, tolerance, self.dist_tol);
            outline.child(fill_rule, path_cache.outlines(fill_rule));
        }
        self.record_clip_mask(&outline, scope, Some(remembered))
    }

    #[doc(hidden)]
    pub fn has_device_clip_paths(&self) -> bool {
        self.clip_stack.iter().any(|entry| {
            entry.target == self.current_render_target
                && matches!(entry.kind, ClipKind::Mask { .. })
        })
    }

    /// Capture each path separately so target changes preserve the clip intersection.
    #[doc(hidden)]
    pub fn device_clip_paths(&self) -> Vec<DeviceClipPath> {
        self.clip_stack
            .iter()
            .filter_map(|entry| match &entry.kind {
                ClipKind::Mask { mask, origin } if entry.target == self.current_render_target => {
                    Some(mask.key.device_clip_path(*origin))
                }
                _ => None,
            })
            .collect()
    }

    /// Replay the outline without flattening its already quantized contours again.
    #[doc(hidden)]
    pub fn clip_device_path(&mut self, clip: &DeviceClipPath) -> bool {
        if self.saturated() {
            return true;
        }
        self.clip_masks.budget() != 0
            && clip
                .outline()
                .is_some_and(|outline| self.record_clip_mask(&outline, self.mask_scope(), None))
    }

    fn mask_scope(&self) -> MaskScope {
        let target = self.current_render_target;
        let (width, height) = self.render_target_size();
        let parent = self
            .clip_stack
            .iter()
            .rev()
            .find_map(|entry| match &entry.kind {
                ClipKind::Mask { mask, origin } if entry.target == target => {
                    Some((mask.clone(), *origin))
                }
                _ => None,
            });
        let within = parent
            .as_ref()
            .map_or([0, 0, width as i32, height as i32], |(mask, at)| {
                let [mask_width, mask_height] = mask.size();
                // Outside the mask in force nothing is left to clip.
                [
                    at[0].max(0),
                    at[1].max(0),
                    (at[0] + mask_width as i32).min(width as i32),
                    (at[1] + mask_height as i32).min(height as i32),
                ]
            });
        MaskScope { within, parent }
    }

    fn record_clip_mask(
        &mut self,
        outline: &MaskOutline,
        scope: MaskScope,
        request: Option<Vec<u32>>,
    ) -> bool {
        let target = self.current_render_target;
        let MaskScope { within, parent } = scope;
        let rect = outline.rect(within);
        let origin = [rect[0], rect[1]];
        let inside = parent
            .as_ref()
            .map(|(parent, at)| (parent.id, [origin[0] - at[0], origin[1] - at[1]]));
        let key = outline.key(rect, inside, self.device_pixel_coverage, false);
        if let Some((parent, at)) = &parent {
            if *at == origin && parent.key.same_outline(&key) {
                // The clip in force over again clips to no less.
                return true;
            }
        }
        let (mask, cached) = match self.clip_masks.get(&key) {
            Some(mask) => (mask, true),
            None => {
                let (cached, dropped) = self.clip_masks.make_room(key.size());
                for image in dropped {
                    self.images.remove(&mut self.renderer, image);
                }
                if !cached && !self.device_pixel_coverage {
                    return false;
                }
                let intersection = if self.device_pixel_coverage && parent.is_some() {
                    let parents = self.clip_stack.iter().filter_map(|entry| {
                        if entry.target == target
                            && let ClipKind::Mask { mask, origin: at } = &entry.kind
                        {
                            Some((&mask.key, [at[0] - origin[0], at[1] - origin[1]]))
                        } else {
                            None
                        }
                    });
                    key.rasterize_intersection(&mut self.clip_masks.coverage, parents)
                } else {
                    None
                };
                let pixels = intersection.unwrap_or_else(|| {
                    let mut pixels = key.rasterize(&mut self.clip_masks.coverage);
                    if let (Some((parent, _)), Some((_, offset))) = (&parent, inside) {
                        parent.cut(&mut pixels, key.size(), offset);
                    }
                    pixels
                });
                let [mask_width, mask_height] = key.size();
                let (image, uploaded) = match self.clip_masks.spare_image(key.size()) {
                    Some(image) => {
                        let source = ImageSource::Gray(imgref::Img::new(
                            pixels.as_gray(),
                            mask_width,
                            mask_height,
                        ));
                        (
                            image,
                            self.images.update(&mut self.renderer, image, source, 0, 0),
                        )
                    }
                    None => {
                        let [width, height] = mask::image_size(key.size());
                        let info =
                            ImageInfo::new(ImageFlags::NEAREST, width, height, PixelFormat::Gray8);
                        let Ok(image) = self.images.alloc(&mut self.renderer, info) else {
                            return false;
                        };
                        // A new image is uploaded whole, the mask in its
                        // corner: a backend clears a texture whose first
                        // upload leaves part of it unwritten, and on wgpu
                        // five such textures cost every frame after 8 ms
                        // of a 70 ms frame of blurred layers.
                        let mut whole = vec![0; width * height];
                        for (row, line) in pixels.chunks_exact(mask_width).enumerate() {
                            whole[row * width..][..mask_width].copy_from_slice(line);
                        }
                        let source =
                            ImageSource::Gray(imgref::Img::new(whole.as_gray(), width, height));
                        (
                            image,
                            self.images.update(&mut self.renderer, image, source, 0, 0),
                        )
                    }
                };
                if uploaded.is_err() {
                    self.images.remove(&mut self.renderer, image);
                    return false;
                }
                (self.clip_masks.keep(key, image, pixels, cached), cached)
            }
        };
        if cached && let Some(request) = request {
            self.clip_masks.remember(request, &mask, origin);
        }
        self.clip_stack.push(ClipEntry {
            target,
            kind: ClipKind::Mask { mask, origin },
        });
        self.state_mut().clip_depth = self.clip_stack.len();
        true
    }

    /// Draws a thin fill (see [`fill`]) as a quad over its
    /// coverage mask in the atlas of fill masks. `false` - the frame has made
    /// its share of masks, or the atlas has no room - leaves the fill to its
    /// fringe. `transform` places the path and `paint_transform` the paint,
    /// as in `fill_path_internal`: a glyph drawn as an outline is placed by
    /// its own transform and painted by the run's.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_through_mask(
        &mut self,
        path: &Path,
        path_cache: &mut PathCache,
        transform: &Transform2D,
        paint_transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        fill_rule: FillRule,
        resolve_winding: bool,
        clip: Option<&DrawClip>,
    ) -> bool {
        let (width, height) = self.render_target_size();
        let within = [0, 0, width as i32, height as i32];
        let mut request = std::mem::take(&mut self.fill_masks.request);
        request.clear();
        request.push(u32::from(resolve_winding));
        request.push(u32::from(fill_rule == FillRule::EvenOdd));
        path.words(&mut request);
        request.extend(transform.0.map(f32::to_bits));
        request.extend([self.tess_tol.to_bits(), self.dist_tol.to_bits()]);
        request.extend(within.map(|side| side as u32));
        let mut mask = self.fill_masks.asked(&request);
        if self.fill_masks.image.is_none() {
            self.fill_masks.limit(self.renderer.max_texture_size());
        }
        // Bypass outline construction when the current page cannot take
        // the fill and there is no appropriate fallback.
        let b = path_cache.bounds;
        let r = mask::pixel_rect([b.minx, b.miny, b.maxx, b.maxy], within);
        let size = [(r[2] - r[0]) as usize, (r[3] - r[1]) as usize];
        let can_place = if self.device_pixel_coverage {
            self.fill_masks.supports(size)
        } else {
            self.fill_masks.may_make(size)
        };
        if mask.is_none() && can_place {
            mask = self.fill_mask(path_cache, fill_rule, within, resolve_winding);
            if let Some(mask) = mask {
                self.fill_masks.remember(request.clone(), mask);
            }
        }
        self.fill_masks.request = request;
        if let (Some(mask), Some(page)) = (mask, self.fill_mask_page()) {
            self.draw_fill_mask(mask, page, paint_transform, paint_flavor, clip);
            return true;
        }
        // Span is measured by area. A long, thin Canvas path may still
        // exceed a single page's width or height.
        self.device_pixel_coverage
            && self.fill_masks.supports([1, 1])
            && self.fill_through_tiled_masks(
                path_cache,
                paint_transform,
                paint_flavor,
                fill_rule,
                resolve_winding,
                clip,
            )
    }

    fn fill_mask_page(&self) -> Option<FillMaskPage> {
        Some(FillMaskPage {
            image: self.fill_masks.image?,
            size: self.fill_masks.size(),
        })
    }

    fn draw_fill_mask(
        &mut self,
        mask: PlacedMask,
        page: FillMaskPage,
        paint_transform: &Transform2D,
        paint_flavor: &PaintFlavor,
        clip: Option<&DrawClip>,
    ) {
        // The quad covers the mask's pixels exactly, each fragment reading
        // the texel of its own pixel.
        let [x0, y0, x1, y1] = mask.rect.map(|side| side as f32);
        let [width, height] = page.size.map(|side| side as f32);
        let [s0, t0] = [mask.atlas[0] as f32 / width, mask.atlas[1] as f32 / height];
        // A transposed mask runs down the atlas where the quad runs across.
        let [across, down] = if mask.transposed {
            [y1 - y0, x1 - x0]
        } else {
            [x1 - x0, y1 - y0]
        };
        let (s1, t1) = (s0 + across / width, t0 + down / height);
        let ((s_right, t_right), (s_below, t_below)) = if mask.transposed {
            ((s0, t1), (s1, t0))
        } else {
            ((s1, t0), (s0, t1))
        };
        let verts = [
            Vertex::new(x0, y0, s0, t0),
            Vertex::new(x1, y1, s1, t1),
            Vertex::new(x1, y0, s_right, t_right),
            Vertex::new(x0, y0, s0, t0),
            Vertex::new(x0, y1, s_below, t_below),
            Vertex::new(x1, y1, s1, t1),
        ];
        let glyph = GlyphTexture::AlphaMask(page.image);
        if let Some(clip) = clip {
            self.render_triangles_clipped(&verts, paint_transform, paint_flavor, glyph, clip);
        } else {
            self.render_triangles(&verts, paint_transform, paint_flavor, glyph);
        }
    }

    /// The mask of a fill not asked for before: found by its outline, or
    /// made where the atlas has room for it. The atlas is made once a mask
    /// has its place, as large as the mask needs: a first thin fill that is
    /// refused, or larger than the first atlas, makes none to no purpose.
    fn fill_mask(
        &mut self,
        path_cache: &mut PathCache,
        fill_rule: FillRule,
        within: [i32; 4],
        resolve_winding: bool,
    ) -> Option<PlacedMask> {
        // The fill's own outline: flattened again 64 times finer, as a
        // clip's is, the corpus's thin fills came only 0.7 % nearer.
        let mut outline = MaskOutline::default();
        outline.child(fill_rule, path_cache.outlines(fill_rule));
        self.place_fill_outline(&outline, within, resolve_winding, &[])
    }

    fn place_fill_outline(
        &mut self,
        outline: &MaskOutline,
        within: [i32; 4],
        resolve_winding: bool,
        intersections: &[MaskOutline],
    ) -> Option<PlacedMask> {
        let rect = outline.rect(within);
        // A mask taller than it is wide is rasterized and kept transposed, so
        // that the rows written, copied and uploaded one at a time are long.
        let transposed = rect[3] - rect[1] > rect[2] - rect[0];
        let key = outline
            .key(rect, None, resolve_winding, transposed)
            .with_intersections(intersections, [rect[0], rect[1]]);
        if let Some(atlas) = self.fill_masks.get(&key) {
            return Some(PlacedMask {
                atlas,
                rect,
                transposed,
            });
        }
        let atlas = loop {
            match self.fill_masks.place(key.size()) {
                Placement::At(at) => break at,
                Placement::Grow => {
                    // The masks made this frame go to the image their quads
                    // read before it is let go.
                    self.upload_fill_masks();
                    if !self.fill_masks.may_make(key.size()) {
                        return None;
                    }
                    self.fill_masks.grow(key.size());
                }
                Placement::Refused => {
                    if !self.device_pixel_coverage || !self.fill_masks.supports(key.size()) {
                        return None;
                    }
                    self.upload_fill_masks();
                    if !self.fill_masks.next_page() {
                        return None;
                    }
                }
            }
        };
        // An atlas that cannot be made places no more masks this frame: the
        // place just taken is never drawn, and the atlas starts over.
        if self.fill_mask_atlas().is_none() {
            self.fill_masks.fail();
            return None;
        }
        self.fill_masks.make(key, atlas).then_some(PlacedMask {
            atlas,
            rect,
            transposed,
        })
    }

    /// Use disjoint device-pixel tiles so sparse outlines do not allocate
    /// coverage for the empty space between contours. Prepare every mask
    /// before drawing, so an allocation failure can fall back without
    /// compositing any tile twice.
    pub(crate) fn fill_through_tiled_masks(
        &mut self,
        cache: &mut PathCache,
        paint_transform: &Transform2D,
        paint: &PaintFlavor,
        rule: FillRule,
        resolve_winding: bool,
        clip: Option<&DrawClip>,
    ) -> bool {
        self.fill_contour_masks(
            FillMaskContours {
                paths: cache.outlines(rule).collect(),
                rule,
                resolve_winding,
                intersections: &[],
            },
            paint_transform,
            paint,
            clip,
        )
    }

    fn fill_contour_masks(
        &mut self,
        contours: FillMaskContours<'_>,
        paint_transform: &Transform2D,
        paint: &PaintFlavor,
        clip: Option<&DrawClip>,
    ) -> bool {
        let (width, height) = self.render_target_size();
        let target = Bounds {
            minx: 0.0,
            miny: 0.0,
            maxx: width,
            maxy: height,
        };
        let target = contours
            .intersections
            .iter()
            .fold(target, |target, outline| target.intersect(outline.bounds()));
        let mut tiles = BTreeMap::<(i32, i32), FillMaskTile>::new();
        let mut remaining = MASK_TILE_POINT_BUDGET;
        for (index, contour) in contours.paths.iter().enumerate() {
            for at in mask_tiles(contour, target) {
                let Some(budget) = remaining.checked_sub(contour.len()) else {
                    return false;
                };
                remaining = budget;
                tiles.entry(at).or_default().paths.push(index);
            }
        }
        if tiles.is_empty() {
            return true;
        }
        for (outline, clip) in contours.intersections.iter().enumerate() {
            for (child, (_, paths)) in clip.children.iter().enumerate() {
                for (path, contour) in paths.iter().enumerate() {
                    for at in mask_tiles(contour, target) {
                        if let Some(tile) = tiles.get_mut(&at) {
                            let Some(budget) = remaining.checked_sub(contour.len()) else {
                                return false;
                            };
                            remaining = budget;
                            tile.clips.push(ClipTilePath {
                                outline,
                                child,
                                path,
                            });
                        }
                    }
                }
            }
        }
        if self.fill_masks.image.is_none() {
            self.fill_masks.limit(self.renderer.max_texture_size());
        }
        let mut masks = Vec::with_capacity(tiles.len());
        for ((y, x), tile) in tiles {
            let (left, top) = (x * MASK_TILE_EDGE, y * MASK_TILE_EDGE);
            let within = [
                left,
                top,
                (left + MASK_TILE_EDGE).min(width as i32),
                (top + MASK_TILE_EDGE).min(height as i32),
            ];
            let mut outline = MaskOutline::default();
            outline.child(
                contours.rule,
                tile.paths
                    .into_iter()
                    .map(|index| contours.paths[index].clone()),
            );
            let mut clips: Vec<_> = contours
                .intersections
                .iter()
                .map(|_| MaskOutline::default())
                .collect();
            for paths in tile
                .clips
                .chunk_by(|a, b| a.outline == b.outline && a.child == b.child)
            {
                let Some(first) = paths.first() else { continue };
                let (rule, source) = &contours.intersections[first.outline].children[first.child];
                clips[first.outline]
                    .child(*rule, paths.iter().map(|entry| source[entry.path].clone()));
            }
            if clips.iter().any(|outline| outline.children.is_empty()) {
                continue;
            }
            let Some(mask) =
                self.place_fill_outline(&outline, within, contours.resolve_winding, &clips)
            else {
                return false;
            };
            let Some(page) = self.fill_mask_page() else {
                return false;
            };
            masks.push((mask, page));
        }
        for (mask, page) in masks {
            self.draw_fill_mask(mask, page, paint_transform, paint, clip);
        }
        true
    }

    /// The atlas of fill masks, made when the first mask has its place in
    /// it and uploaded whole, as a clip mask's image is, so that no backend
    /// clears it before each use.
    fn fill_mask_atlas(&mut self) -> Option<ImageId> {
        if let Some(image) = self.fill_masks.image {
            return Some(image);
        }
        let [width, height] = self.fill_masks.size();
        let info = ImageInfo::new(ImageFlags::NEAREST, width, height, PixelFormat::Gray8);
        let image = self.images.alloc(&mut self.renderer, info).ok()?;
        // Whole, the rows kept and blank ones below them: an atlas that grew
        // keeps the masks of the one before.
        let mut whole = vec![0; width * height];
        whole[..self.fill_masks.pixels.len()].copy_from_slice(&self.fill_masks.pixels);
        let source = ImageSource::Gray(imgref::Img::new(whole.as_gray(), width, height));
        if self
            .images
            .update(&mut self.renderer, image, source, 0, 0)
            .is_err()
        {
            self.images.remove(&mut self.renderer, image);
            return None;
        }
        self.fill_masks.image = Some(image);
        Some(image)
    }

    /// Uploads the fill masks made since the last flush: the rectangle they
    /// span, in one update, before the commands that read them are drawn.
    pub(crate) fn upload_fill_masks(&mut self) {
        let Some(image) = self.fill_masks.image else {
            return;
        };
        let Some(([x, y], [width, height], rows)) = self.fill_masks.take_upload() else {
            return;
        };
        let source = ImageSource::Gray(imgref::Img::new(rows.as_gray(), width, height));
        // A failed upload leaves the frame's masks blank where their quads,
        // recorded already, read them: those thin fills are missing from
        // this frame, the later ones keep their fringe, and the atlas starts
        // over to make them again in the next.
        if self
            .images
            .update(&mut self.renderer, image, source, x, y)
            .is_err()
        {
            self.fill_masks.fail();
        }
    }

    /// Takes the clip as a shape for the fragment shader, if `path` outlines
    /// one - or one cut by a box with square corners, as a rectangle rounded
    /// on one side is - and it combines with the shape already in force: a
    /// draw carries a single shape, and the cuts in the scissor's place.
    /// `false` leaves the clip to the stencil.
    fn clip_to_shape(&mut self, path: &Path) -> bool {
        let Some((shape, strays, cut)) = RoundedBox::fit_with_cut(path) else {
            return false;
        };
        let transform = self.state().transform;
        let mut shape = shape.transformed(&transform);
        let mut cut = cut.map(|cut| cut.transformed(&transform));
        let Some(mut coverage) = shape.coverage(self.coverage_fringe()) else {
            return false;
        };
        // A unit of the path is no longer on the target than the longer of
        // the transform's axes.
        let scale = transform[0]
            .hypot(transform[1])
            .max(transform[2].hypot(transform[3]));
        coverage = coverage.straying(strays * scale / self.coverage_fringe());
        let in_force = self.clip_shape();
        if let Some((current, current_coverage)) = in_force {
            if let Some(both) = current.intersection(&shape, self.coverage_fringe()) {
                if both == current {
                    // The shape in force already clips to less.
                    (shape, coverage) = (current, current_coverage);
                } else {
                    let Some(both_coverage) = both.coverage(self.coverage_fringe()) else {
                        return false;
                    };
                    // Each corner of what the two leave is a corner of one
                    // of them.
                    let strays = coverage.strays.max(current_coverage.strays);
                    (shape, coverage) = (both, both_coverage.straying(strays));
                }
            } else if coverage.contains(&current) {
                (shape, coverage) = (current, current_coverage);
            } else if !current_coverage.contains(&shape) {
                // The two make no one box. A box with square corners and
                // parallel sides cuts the other one, which is in force.
                let rect = |b: &RoundedBox| b.radii == [0.0, 0.0] && b.parallel(&current);
                let cutting = if rect(&shape) {
                    let cutting = shape;
                    (shape, coverage) = (current, current_coverage);
                    cutting
                } else if rect(&current) {
                    current
                } else {
                    return false;
                };
                cut = match cut {
                    Some(cut) => match cut.rect_intersection(&cutting) {
                        Some(both) => Some(both),
                        None => return false,
                    },
                    None => Some(cutting),
                };
            }
        }
        if let Some(this) = cut {
            // A cut thinner than a pixel is for the stencil, as such a
            // shape is; one the shape lies within cuts nothing; one has to
            // be parallel to the cuts in force to clip with them as a box.
            let Some(this_coverage) = this.coverage(self.coverage_fringe()) else {
                return false;
            };
            if this_coverage.contains(&shape) {
                cut = None;
            } else if self.clip_cut().is_some_and(|cuts| !cuts.parallel(&this)) {
                return false;
            }
        }
        if cut.is_none() && in_force.is_some_and(|(current, _)| current == shape) {
            return true;
        }
        self.clip_stack.push(ClipEntry {
            target: self.current_render_target,
            kind: ClipKind::Shape {
                shape,
                coverage,
                cut,
            },
        });
        self.state_mut().clip_depth = self.clip_stack.len();
        true
    }

    /// A path's winding fans under `transform`, for the stencil, and their bounds.
    fn stencil_geometry(&self, path: &Path, transform: &Transform2D) -> (Rc<ClipGeometry>, Bounds) {
        let path_cache = path.cache(transform, self.tess_tol, self.dist_tol);
        let geometry = ClipGeometry {
            vertices: path_cache.winding_triangles().into_boxed_slice(),
        };
        (Rc::new(geometry), path_cache.bounds)
    }

    /// The boxes in force as a draw meets them. The scissor is a box like
    /// the clip shape: where the two make one ([`RoundedBox::with_scissor`])
    /// that box stands for both, and no scissor is left beside it. Otherwise
    /// the scissor, cut by the cuts in force, clips beside the shape, along
    /// the sides of it that cut into the shape
    /// ([`RoundedBox::trimmed_scissor`]): an edge it shares with the shape
    /// is the shape's.
    fn clip_boxes(&mut self, shape: Option<(RoundedBox, ClipCoverage)>) -> ClipBoxes {
        let scissor = self.state().scissor;
        let cut = self.clip_cut();
        let of = (scissor, shape.map(|(shape, _)| shape), cut);
        if let Some(last) = self.last_clip_boxes.as_ref().filter(|last| last.of == of) {
            return *last;
        }
        let scissor_box = scissor.extent.map(|extent| RoundedBox {
            frame: scissor.transform,
            extent,
            radii: [scissor.radius; 2],
        });
        let scissor_box = match (scissor_box, cut) {
            (Some(scissor_box), Some(cut)) => match scissor_box.rect_intersection(&cut) {
                Some(both) => Some(both),
                None => {
                    // A rounded scissor, or one at an angle to the cuts:
                    // they clip on the stencil, and the shapes with them.
                    self.shapes_to_stencil();
                    return self.clip_boxes(None);
                }
            },
            (scissor_box, cut) => scissor_box.or(cut),
        };
        // The round corners a square scissor leaves are the shape's; a
        // rounded scissor's own are exact.
        let both = match (shape, scissor_box) {
            (Some((shape, coverage)), Some(scissor_box)) => {
                let strays = if scissor_box.radii == [0.0; 2] {
                    coverage.strays
                } else {
                    0.0
                };
                shape
                    .with_scissor(&scissor_box, self.coverage_fringe())
                    .map(|(both, both_coverage)| (both, both_coverage.straying(strays)))
            }
            _ => None,
        };
        let boxes = match both {
            Some(both) => ClipBoxes {
                of,
                shape: Some(both),
                scissor: Scissor::default(),
                scissor_box: None,
            },
            None => {
                let scissor_box = match (shape, scissor_box) {
                    (Some((shape, _)), Some(scissor_box)) => {
                        shape.trimmed_scissor(&scissor_box, self.coverage_fringe())
                    }
                    (_, scissor_box) => scissor_box,
                };
                ClipBoxes {
                    of,
                    shape,
                    scissor: scissor_box.map_or(Scissor::default(), |scissor_box| Scissor {
                        transform: scissor_box.frame,
                        extent: Some(scissor_box.extent),
                        radius: scissor_box.radii[0],
                    }),
                    scissor_box: scissor_box.and_then(|scissor_box| {
                        Some((scissor_box, scissor_box.coverage(self.coverage_fringe())?))
                    }),
                }
            }
        };
        self.last_clip_boxes = Some(boxes);
        boxes
    }

    /// The clip shape and the scissor a draw over `bounds` carries; `bounds`
    /// is asked for only under a shape or a scissor. `outline` is the draw's
    /// path, flattened, and how far the draw reaches around it.
    pub(crate) fn draw_clip(
        &mut self,
        bounds: impl FnOnce() -> Bounds,
        outline: Option<(&PathCache, f32)>,
    ) -> DrawClip {
        self.fill_clip(bounds, outline, None).0
    }

    fn device_clip_sources(&self) -> Option<([Option<RoundedBox>; 3], bool)> {
        if !self.device_pixel_coverage
            || !self.state().composite_operation.takes_coverage()
            || self.clip_active()
        {
            return None;
        }
        let (shape, mask) = self.clips_in_force();
        let scissor = self.state().scissor;
        let boxes = [
            scissor.extent.map(|extent| RoundedBox {
                frame: scissor.transform,
                extent,
                radii: [scissor.radius; 2],
            }),
            shape.map(|(shape, _)| shape),
            self.clip_cut(),
        ];
        let has_mask = mask.is_some();
        let has_fractional_box = boxes
            .iter()
            .flatten()
            .any(|clip| !clip.pixel_aligned_rect());
        (has_mask || has_fractional_box).then_some((boxes, has_mask))
    }

    /// Whether a clip may need joint coverage with an antialiased outline.
    pub fn has_device_outline_clip(&self) -> bool {
        self.device_clip_sources().is_some()
    }

    /// Clips with available device geometry. The draw and these clips can
    /// be intersected before their coverage is resolved.
    pub(crate) fn device_outline_clips(&self, bounds: Bounds) -> Option<DeviceClips> {
        let (mut boxes, has_mask) = self.device_clip_sources()?;
        let fringe = self.coverage_fringe();
        let bounds = bounds_with_fringe(bounds, fringe);
        let mut cuts = false;
        let mut outlines = Vec::new();
        let mut pixel_crop: Option<Bounds> = None;
        for entry in &mut boxes {
            let Some(clip) = *entry else { continue };
            let Transform2D([a, b, c, d, ..]) = clip.frame;
            if !clip.frame.0.into_iter().all(f32::is_finite) || (a * d - b * c).abs() < 1e-6 {
                return None;
            }
            // Integer tile edges crop whole pixels. Keeping those edges out of
            // the outline also keeps its rasterization identical across tiles.
            if clip.pixel_aligned_rect() {
                let b = clip.bounds();
                let crop = Bounds {
                    minx: b.minx.round(),
                    miny: b.miny.round(),
                    maxx: b.maxx.round(),
                    maxy: b.maxy.round(),
                };
                pixel_crop = Some(pixel_crop.map_or(crop, |prior| prior.intersect(crop)));
                *entry = None;
                continue;
            }
            let cuts_here = !clip
                .coverage(fringe)
                .is_some_and(|coverage| coverage.holds(&bounds));
            cuts |= cuts_here;
            if clip.radii != [0.0; 2] {
                if cuts_here {
                    let path = clip.path();
                    let mut cache = PathCache::new(
                        path.verbs(),
                        &clip.frame,
                        self.tess_tol * MASK_TESSELLATION,
                        self.dist_tol,
                    );
                    let mut outline = MaskOutline::default();
                    outline.child(FillRule::NonZero, cache.outlines(FillRule::NonZero));
                    outlines.push(outline);
                }
                *entry = None;
            }
        }
        let mut polygons = Vec::new();
        if has_mask {
            for entry in &self.clip_stack {
                if entry.target == self.current_render_target
                    && let ClipKind::Mask { mask, origin } = &entry.kind
                {
                    if let Some(polygon) = mask.key.convex_clip(*origin) {
                        cuts |= !polygon.holds(bounds);
                        polygons.push(polygon);
                    } else {
                        outlines.push(mask.key.device_outline(*origin)?);
                        cuts = true;
                    }
                }
            }
        }
        cuts.then_some(DeviceClips {
            boxes,
            polygons,
            outlines,
            pixel_crop,
        })
    }

    /// Paint the intersection in device coordinates. Rasterizing the shape
    /// and the clip independently would let disjoint subpixel pieces share
    /// coverage, or attenuate a shared edge twice.
    pub(crate) fn fill_clipped_device_outline(
        &mut self,
        cache: &mut PathCache,
        clips: &DeviceClips,
        paint_transform: &Transform2D,
        paint: &PaintFlavor,
        rule: FillRule,
        union: bool,
    ) -> bool {
        let overlap = clips
            .boxes
            .iter()
            .flatten()
            .fold(cache.bounds, |bounds, clip| bounds.intersect(clip.bounds()));
        let overlap = clips
            .polygons
            .iter()
            .fold(overlap, |bounds, clip| bounds.intersect(clip.bounds));
        let overlap = clips
            .outlines
            .iter()
            .fold(overlap, |bounds, clip| bounds.intersect(clip.bounds()));
        let visible = clips
            .pixel_crop
            .map_or(overlap, |crop| overlap.intersect(crop));
        if visible.minx >= visible.maxx || visible.miny >= visible.maxy {
            return true;
        }
        let clip = DrawClip {
            shape: self.shape_carried.then_some(ClipCoverage::EVERYWHERE),
            scissor: clips
                .pixel_crop
                .map_or_else(Scissor::default, |crop| Scissor {
                    transform: Transform2D::translation(
                        (crop.minx + crop.maxx) * 0.5,
                        (crop.miny + crop.maxy) * 0.5,
                    ),
                    extent: Some([(crop.maxx - crop.minx) * 0.5, (crop.maxy - crop.miny) * 0.5]),
                    radius: 0.0,
                }),
            ..DrawClip::default()
        };
        let mut outline = Path::new();
        let mut contours = Vec::new();
        let sweep = union || !clips.outlines.is_empty();
        for mut contour in cache.outlines(rule) {
            for clip in clips.boxes.iter().flatten() {
                contour = clip.cut_outline(contour.into_iter());
                if contour.len() < 3 {
                    break;
                }
            }
            for clip in &clips.polygons {
                if contour.len() < 3 {
                    break;
                }
                contour = clip.cut_outline(contour);
            }
            if contour.len() < 3 {
                continue;
            }
            if sweep {
                contours.push(contour);
            } else {
                intersection::append_contour(&mut outline, &contour);
            }
        }
        let rule = if sweep {
            let Some(clipped) = intersection::intersect(rule, &contours, &clips.outlines, overlap)
            else {
                // Resolve the fill and each authored clip together in
                // device-pixel tiles when the whole-outline sweep runs out
                // of work. The resulting mask already includes the clips.
                return self.fill_masks.enabled()
                    && self.fill_contour_masks(
                        FillMaskContours {
                            paths: contours,
                            rule,
                            resolve_winding: true,
                            intersections: &clips.outlines,
                        },
                        paint_transform,
                        paint,
                        Some(&clip),
                    );
            };
            outline = clipped;
            FillRule::NonZero
        } else {
            rule
        };
        if outline.is_empty() {
            return true;
        }
        let device = Transform2D::identity();
        let mut clipped = outline.cache(&device, self.tess_tol, self.dist_tol);
        let b = clipped.bounds;
        if self.fill_masks.enabled() {
            let area = (b.maxx - b.minx) * (b.maxy - b.miny);
            let drawn = if area <= THIN_FILL_SPAN {
                self.fill_through_mask(
                    &outline,
                    &mut clipped,
                    &device,
                    paint_transform,
                    paint,
                    rule,
                    !sweep,
                    Some(&clip),
                )
            } else {
                self.fill_through_tiled_masks(
                    &mut clipped,
                    paint_transform,
                    paint,
                    rule,
                    !sweep,
                    Some(&clip),
                )
            };
            if drawn {
                return true;
            }
        }
        // The intersection is still valid when no coverage mask can be
        // placed. Fill it directly, without reapplying the original clips.
        let fringe = if clipped.pixel_aligned_rectangles() {
            0.0
        } else {
            self.coverage_fringe()
        };
        clipped.expand_fill(fringe, LineJoin::Miter, 2.4, rule);
        self.emit_path_fill(&clipped, paint_transform, paint, rule, &clip, fringe);
        true
    }

    /// What clips a draw over `bounds`, and for an antialiased fill -
    /// `fill`, its path and transform - what to fill in the path's place
    /// when it is an upright rect ([`RectFill`]).
    ///
    /// A box - the shape, the scissor, or the one the two make - takes
    /// nothing from a draw it holds whole - by its bounds or, failing that,
    /// by the points of its outline - or from the rect such a fill shares
    /// with it, so an edge the draw has in common with the box is
    /// antialiased once. Such a draw carries no scissor, and no shape - or,
    /// after a draw that carried one, a coverage of one everywhere, so that
    /// the renderer goes on with the shader variant it has bound. A mask
    /// multiplies every draw under it. An operation that changes the
    /// destination where its source is transparent would change the pixels
    /// outside the clip too: before a draw that reaches them the shapes
    /// move to the stencil, and a mask takes each pixel whole or not at all.
    pub(crate) fn fill_clip(
        &mut self,
        bounds: impl FnOnce() -> Bounds,
        outline: Option<(&PathCache, f32)>,
        fill: Option<(&Path, &Transform2D)>,
    ) -> (DrawClip, Option<RectFill>) {
        if self.state().scissor.extent.is_none() && self.clip_stack.is_empty() {
            self.shape_carried = false;
            let clip = DrawClip {
                scissor: self.state().scissor,
                ..DrawClip::default()
            };
            return (clip, None);
        }
        let (shape, mask) = self.clips_in_force();
        let mask = mask.map(|mask| MaskCoverage {
            hard: !self.state().composite_operation.takes_coverage(),
            ..mask
        });
        let boxes = self.clip_boxes(shape);
        if boxes.shape.is_none() && boxes.scissor_box.is_none() {
            self.shape_carried = false;
            let clip = DrawClip {
                shape: None,
                scissor: boxes.scissor,
                mask,
            };
            return (clip, None);
        }
        let bounds = bounds();
        let fringe_width = self.coverage_fringe();
        let holds = |coverage: &ClipCoverage| {
            coverage.holds(&bounds)
                || outline.is_some_and(|(path, spread)| {
                    coverage.holds_outline(
                        &bounds,
                        path.positions_between_chords(),
                        spread / fringe_width,
                        path.straddle() / fringe_width,
                    )
                })
        };
        let mut scissor = boxes.scissor;
        // The fill as an upright rect: worked out for a box that cuts it, once.
        let mut upright: Option<Option<RoundedBox>> = None;
        let fill_rect = |upright: &mut Option<Option<RoundedBox>>| {
            *upright.get_or_insert_with(|| {
                fill.and_then(|(path, transform)| RoundedBox::upright_rect(path, transform))
            })
        };
        let mut rect = None;
        if let Some((scissor_box, coverage)) = boxes.scissor_box {
            if holds(&coverage) {
                scissor = Scissor::default();
            } else {
                match fill_rect(&mut upright)
                    .and_then(|fill| scissor_box.rect_fill(&fill, self.coverage_fringe()))
                {
                    // The rect the fill shares with the scissor, which then
                    // clips no more; a shape still clips it.
                    Some(RectFill::Shared(both)) => {
                        (upright, rect, scissor) = (
                            Some(Some(both)),
                            Some(RectFill::Shared(both)),
                            Scissor::default(),
                        );
                    }
                    covered @ Some(RectFill::Covered(_)) if boxes.shape.is_none() => rect = covered,
                    _ => {}
                }
            }
        }
        let Some((shape, coverage)) = boxes.shape else {
            self.shape_carried = false;
            let clip = DrawClip {
                shape: None,
                scissor,
                mask,
            };
            return (clip, rect);
        };
        let held = match rect {
            Some(RectFill::Shared(both)) => coverage.holds(&both.bounds()),
            _ => holds(&coverage),
        };
        let shared = if held {
            None
        } else {
            fill_rect(&mut upright).and_then(|fill| shape.rect_fill(&fill, self.coverage_fringe()))
        };
        let rect = shared.or(rect);
        if held || matches!(shared, Some(RectFill::Shared(_))) {
            let clip = DrawClip {
                shape: self.shape_carried.then_some(ClipCoverage::EVERYWHERE),
                scissor,
                mask,
            };
            return (clip, rect);
        }
        self.shape_carried = self.state().composite_operation.takes_coverage();
        if self.shape_carried {
            let clip = DrawClip {
                shape: Some(coverage),
                scissor,
                mask,
            };
            return (clip, rect);
        }
        self.shapes_to_stencil();
        // The scissor clips on its own again, as it was set.
        let clip = DrawClip {
            shape: None,
            scissor: self.state().scissor,
            mask,
        };
        (clip, None)
    }

    /// Moves the current render target's clip shapes, and their cuts, to the
    /// stencil. The shapes beneath the one in force contain it, but each
    /// would be in force once it is gone: all of them move.
    fn shapes_to_stencil(&mut self) {
        let target = self.current_render_target;
        let mut moved = false;
        for index in 0..self.clip_stack.len() {
            let ClipEntry {
                target: on,
                kind: ClipKind::Shape { shape, cut, .. },
            } = self.clip_stack[index]
            else {
                continue;
            };
            if on != target {
                continue;
            }
            let (geometry, bounds) = match cut {
                None => self.stencil_geometry(&shape.path(), &shape.frame),
                Some(cut) => {
                    // What the two cover, both convex: the shape's outline,
                    // flattened, cut by the box.
                    let outline = shape.path();
                    let outline = outline.cache(&shape.frame, self.tess_tol, self.dist_tol);
                    let mut path = Path::new();
                    for (i, [x, y]) in cut.cut_outline(outline.positions()).into_iter().enumerate()
                    {
                        if i == 0 {
                            path.move_to(x, y);
                        } else {
                            path.line_to(x, y);
                        }
                    }
                    path.close();
                    self.stencil_geometry(&path, &Transform2D::identity())
                }
            };
            // The replay below works out what each entry leaves armed.
            self.clip_stack[index].kind = ClipKind::Stencil {
                geometry,
                fill_rule: FillRule::NonZero,
                bounds,
                prior_armed: Rect::default(),
                armed: Rect::default(),
            };
            let armed = self.render_target_rect();
            let plane = self.clip_planes.entry(target).or_insert(ClipPlaneState {
                count: 0,
                dirty: false,
                armed,
            });
            plane.count += 1;
            plane.dirty = true;
            moved = true;
        }
        if moved {
            self.reconcile_current_clip_plane();
        }
    }

    /// The shape and the mask in force on the current render target: the
    /// innermost of each.
    fn clips_in_force(&self) -> (Option<(RoundedBox, ClipCoverage)>, Option<MaskCoverage>) {
        let target = self.current_render_target;
        let (mut shape, mut mask) = (None, None);
        for entry in self
            .clip_stack
            .iter()
            .rev()
            .filter(|entry| entry.target == target)
        {
            match &entry.kind {
                ClipKind::Shape {
                    shape: box_,
                    coverage,
                    ..
                } if shape.is_none() => shape = Some((*box_, *coverage)),
                ClipKind::Mask {
                    mask: image,
                    origin,
                } if mask.is_none() => {
                    let [width, height] = image.size();
                    let [image_width, image_height] = mask::image_size(image.size());
                    mask = Some(MaskCoverage {
                        image: image.image,
                        origin: [origin[0] as f32, origin[1] as f32],
                        size: [width as f32, height as f32],
                        texel: [1.0 / image_width as f32, 1.0 / image_height as f32],
                        hard: false,
                        normalize: false,
                    });
                }
                _ => {}
            }
            if shape.is_some() && mask.is_some() {
                break;
            }
        }
        (shape, mask)
    }

    /// The device rect outside which the clip on the current render target's
    /// stencil leaves nothing, or `None` when the stencil doesn't clip.
    pub(crate) fn stencil_clip_reach(&self) -> Option<Bounds> {
        self.clip_planes
            .get(&self.current_render_target)
            .filter(|plane| plane.count != 0)
            .map(|plane| Bounds {
                minx: plane.armed.x,
                miny: plane.armed.y,
                maxx: plane.armed.x + plane.armed.w,
                maxy: plane.armed.y + plane.armed.h,
            })
    }

    /// The shape clip in force on the current render target, and its coverage.
    pub(crate) fn clip_shape(&self) -> Option<(RoundedBox, ClipCoverage)> {
        let target = self.current_render_target;
        self.clip_stack
            .iter()
            .rev()
            .find_map(|entry| match entry.kind {
                ClipKind::Shape {
                    shape, coverage, ..
                } if entry.target == target => Some((shape, coverage)),
                _ => None,
            })
    }

    /// The cuts in force on the current render target, as one box: what all
    /// of them cover. They are parallel, as each was taken.
    pub(crate) fn clip_cut(&self) -> Option<RoundedBox> {
        let target = self.current_render_target;
        self.clip_stack
            .iter()
            .filter(|entry| entry.target == target)
            .filter_map(|entry| match entry.kind {
                ClipKind::Shape { cut, .. } => cut,
                ClipKind::Stencil { .. } | ClipKind::Mask { .. } => None,
            })
            .reduce(|both, cut| both.rect_intersection(&cut).unwrap_or(both))
    }

    /// Re-establishes the current render target's stencil clip plane from
    /// the stack: disarmed when no clip on it survives, otherwise reset to
    /// visible and re-intersected with the survivors (a few stencil-only
    /// draws, no color work).
    pub(crate) fn replay_clip_stack(&mut self) {
        let target = self.current_render_target;
        let entries: Vec<_> = self
            .clip_stack
            .iter()
            .filter(|entry| entry.target == target)
            .filter_map(|entry| match &entry.kind {
                ClipKind::Stencil {
                    geometry,
                    fill_rule,
                    bounds,
                    ..
                } => Some((geometry.clone(), *fill_rule, *bounds)),
                ClipKind::Shape { .. } | ClipKind::Mask { .. } => None,
            })
            .collect();
        if entries.is_empty() {
            self.emit_clip_reset(false);
            return;
        }
        self.emit_clip_reset(true);
        let mut previous_armed = self.render_target_rect();
        let target_rect = previous_armed;
        let mut armed_values = Vec::with_capacity(entries.len());
        for (geometry, fill_rule, bounds) in entries {
            self.emit_clip_fill(&geometry, fill_rule, previous_armed);
            let armed = previous_armed.intersect(Self::clip_bounds(bounds, target_rect));
            armed_values.push((previous_armed, armed));
            previous_armed = armed;
        }
        let stencils = self
            .clip_stack
            .iter_mut()
            .filter(|entry| entry.target == target)
            .filter_map(|entry| match &mut entry.kind {
                ClipKind::Stencil {
                    prior_armed, armed, ..
                } => Some((prior_armed, armed)),
                ClipKind::Shape { .. } | ClipKind::Mask { .. } => None,
            });
        for ((prior_armed, armed), (prior, now)) in stencils.zip(armed_values) {
            *prior_armed = prior;
            *armed = now;
        }
        if let Some(plane) = self.clip_planes.get_mut(&target) {
            plane.armed = previous_armed;
        }
    }

    pub(crate) fn render_target_rect(&self) -> Rect {
        let (width, height) = self.render_target_size();
        Rect::new(0.0, 0.0, width, height)
    }

    pub(crate) fn clip_bounds(bounds: Bounds, target: Rect) -> Rect {
        if ![bounds.minx, bounds.miny, bounds.maxx, bounds.maxy]
            .into_iter()
            .all(f32::is_finite)
            || bounds.minx > bounds.maxx
            || bounds.miny > bounds.maxy
        {
            return Rect::default();
        }
        Rect::new(
            bounds.minx - 1.0,
            bounds.miny - 1.0,
            bounds.maxx - bounds.minx + 2.0,
            bounds.maxy - bounds.miny + 2.0,
        )
        .intersect(target)
    }

    /// Pushes a triangle strip over the whole current render target and
    /// returns its vertex range: the stencil quads that arm, disarm and
    /// resolve the clip plane must reach every pixel of the target, which
    /// for a layer store is the store, not the canvas.
    pub(crate) fn push_target_quad(&mut self) -> (usize, usize) {
        self.push_clip_quad(self.render_target_rect())
    }

    pub(crate) fn push_clip_quad(&mut self, rect: Rect) -> (usize, usize) {
        let offset = self.verts.len();
        let x1 = rect.x + rect.w;
        let y1 = rect.y + rect.h;
        self.verts.push(Vertex::new(rect.x, y1, 0.5, 1.0));
        self.verts.push(Vertex::new(x1, y1, 0.5, 1.0));
        self.verts.push(Vertex::new(rect.x, rect.y, 0.5, 1.0));
        self.verts.push(Vertex::new(x1, rect.y, 0.5, 1.0));
        (offset, 4)
    }

    pub(crate) fn emit_clip_reset(&mut self, visible: bool) {
        let mut cmd = Command::new(CommandType::ClipReset { visible });
        cmd.triangles_verts = Some(self.push_target_quad());
        self.append_cmd(cmd);
    }

    pub(crate) fn emit_clip_fill(
        &mut self,
        geometry: &ClipGeometry,
        fill_rule: FillRule,
        resolve: Rect,
    ) {
        let mut cmd = Command::new(CommandType::ClipFill);
        cmd.fill_rule = fill_rule;

        let offset = self.verts.len();
        self.verts.extend_from_slice(&geometry.vertices);
        if !geometry.vertices.is_empty() {
            cmd.drawables.push(Drawable {
                fill_verts: Some((offset, geometry.vertices.len())),
                ..Drawable::default()
            });
        }

        cmd.triangles_verts = Some(self.push_clip_quad(resolve));
        self.append_cmd(cmd);
    }
}

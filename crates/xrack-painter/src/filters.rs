//! Image filters and their passes: chains over an image, the pass planner,
//! the blur pyramid, the morphology split and the work each pass costs.

use super::*;

/// A pyramid level: how many times a pass's image is halved along x and
/// along y from the chain's own size.
pub(crate) type Level = [u8; 2];

/// The level of a pass at the chain's own size.
pub(crate) const FULL: Level = [0, 0];

#[derive(Clone, Debug, Default)]
pub(crate) struct FilterScratchImages {
    pub(crate) chain: [Option<ImageId>; 2],
    /// The horizontal scratch of a full-size two-pass filter, a blur or a
    /// morphology.
    pub(crate) two_pass: Option<ImageId>,
    // A blend's backdrop, placed into an image of the chain's size just
    // before its pass; one serves every blend in the chain in turn.
    pub(crate) blend: Option<ImageId>,
    /// The pyramid levels the plan's passes render at, each with its
    /// images, in the order the plan reaches them.
    pub(crate) levels: Vec<(Level, LevelImages)>,
}

/// The images of one pyramid level: the one the chain is halved into, and,
/// where a blur runs at this level, its target and horizontal scratch.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LevelImages {
    pub(crate) down: Option<ImageId>,
    pub(crate) blurred: Option<ImageId>,
    pub(crate) blur: Option<ImageId>,
}

impl FilterScratchImages {
    pub(crate) fn images(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.chain
            .iter()
            .flatten()
            .copied()
            .chain(self.two_pass)
            .chain(self.blend)
            .chain(
                self.levels
                    .iter()
                    .flat_map(|(_, level)| [level.down, level.blurred, level.blur])
                    .flatten(),
            )
    }

    /// The images reserved at pyramid `level`.
    #[expect(
        clippy::expect_used,
        reason = "Admission reserves every image level referenced by the plan."
    )]
    fn level(&self, level: Level) -> LevelImages {
        self.levels
            .iter()
            .find(|(at, _)| *at == level)
            .map(|(_, images)| *images)
            .expect("images were reserved at every level the plan uses")
    }
}

/// What a filter pass's command carries besides its filter and images.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PassDraw {
    /// A blend's placed backdrop and the pass's inputs beyond its mode.
    pub(crate) backdrop: Option<(ImageId, BlendPass)>,
    /// The matrices a two-draw filter carries in its draws.
    pub(crate) fused: Fused,
    /// The rect the result is drawn inside, in the target's texel rows.
    pub(crate) crop: Option<[u32; 4]>,
}

/// One pass of a filter plan: `filter`, rendered into an image at pyramid
/// `level` - [`FULL`] the chain's own size, `[m, n]` the chain halved m
/// times along x and n times along y.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pass {
    pub(crate) filter: ImageFilter,
    pub(crate) level: Level,
    /// The matrices a two-draw filter carries in its draws.
    pub(crate) fused: Fused,
    /// The rect the pass's result is clipped to ([`ImageFilter::Crop`]), as
    /// given: x, y, width, height.
    pub(crate) crop: Option<[f32; 4]>,
}

impl Pass {
    pub(crate) fn at(filter: ImageFilter, level: Level) -> Self {
        Self {
            filter,
            level,
            fused: Fused::default(),
            crop: None,
        }
    }

    /// The size of the image this pass renders into, for a chain of
    /// `width` x `height`.
    pub(crate) fn size(&self, width: usize, height: usize) -> (usize, usize) {
        level_size(width, height, self.level)
    }
}

/// Pyramid `level` of a `width` x `height` image: halved `level[0]` times
/// along x and `level[1]` times along y, rounded up, never empty.
pub(crate) fn level_size(width: usize, height: usize, level: Level) -> (usize, usize) {
    let halve = |n: usize, times: u8| n.div_ceil(1 << times).max(1);
    (halve(width, level[0]), halve(height, level[1]))
}

/// How many times an axis is halved at most: the ceiling below, halved this
/// often, is the shader's per-pass bound.
pub(crate) const MAX_LEVELS: usize = 6;

/// The largest standard deviation a blur chain, a layer filter or a shadow
/// renders on an axis; above it the sigma is clamped, so an absurd or
/// non-finite sigma plans a bounded pyramid. Skia stops at 532 (`kMaxSigma`,
/// a 1000 px box kernel); the reach, three sigma, is what bounds a store at
/// this value.
pub(crate) const MAX_CHAIN_BLUR_SIGMA: f32 = 512.0;

/// The standard deviation a chain renders for a requested `sigma`: `None`
/// for a degenerate one (zero, negative, NaN), which the coefficient
/// sanitization renders as a copy, else the value clamped to
/// [`MAX_CHAIN_BLUR_SIGMA`]. The one place the pyramid and the store
/// padding read a blur's sigma, so the passes a chain runs and the reach a
/// layer or shadow pads for cannot disagree.
pub(crate) fn chain_blur_sigma(sigma: f32) -> Option<f32> {
    (sigma > 0.0).then(|| sigma.min(MAX_CHAIN_BLUR_SIGMA))
}

/// How a Gaussian blur of `sigma_x` by `sigma_y` runs within the shader's
/// per-pass bound B ([`renderer::MAX_BLUR_SIGMA`]). Within it on both axes,
/// one pass at the chain's size with the values untouched. Above it on an
/// axis, the way Skia's GPU blur does: identity passes halve the chain
/// along that axis n = ceil(log2(sigma / B)) times (a bilinear tap at an
/// exact half scale averages the two texels it sits between), the blur runs at that
/// level with sigma / 2^n - in (B/2, B] - on the halved axis and the
/// requested value on an axis left whole, and an identity pass scales the
/// result back up, bilinearly. A blur of sigma 77 is then four halvings, a
/// blur over a sixteenth of the pixels and one full-size copy, where
/// quadrature passes of B were 93 full-size blurs; the box prefilter of the
/// halving widens the blur by under a tenth of a percent. A degenerate
/// sigma is the copy it always was on its axis.
pub(crate) fn blur_passes(sigma_x: f32, sigma_y: f32) -> Vec<Pass> {
    let bound = renderer::MAX_BLUR_SIGMA;
    let depth = |sigma: f32| -> u8 {
        chain_blur_sigma(sigma)
            .filter(|sigma| *sigma > bound)
            .map_or(0, |sigma| (sigma / bound).log2().ceil() as u8)
    };
    let depths = [depth(sigma_x), depth(sigma_y)];
    let deepest = depths[0].max(depths[1]);
    if deepest == 0 {
        return vec![Pass::at(
            ImageFilter::GaussianBlur { sigma_x, sigma_y },
            FULL,
        )];
    }
    debug_assert!(usize::from(deepest) <= MAX_LEVELS);
    // Halved with its axis; an axis left whole keeps its value.
    let at_depth = |sigma: f32, depth: u8| {
        if depth == 0 {
            sigma
        } else {
            sigma.min(MAX_CHAIN_BLUR_SIGMA) / f32::from(1u16 << depth)
        }
    };
    let mut passes = Vec::with_capacity(usize::from(deepest) + 2);
    passes.extend((1..=deepest).map(|halvings| {
        Pass::at(
            ImageFilter::identity(),
            [halvings.min(depths[0]), halvings.min(depths[1])],
        )
    }));
    passes.push(Pass::at(
        ImageFilter::GaussianBlur {
            sigma_x: at_depth(sigma_x, depths[0]),
            sigma_y: at_depth(sigma_y, depths[1]),
        },
        depths,
    ));
    passes.push(Pass::at(ImageFilter::identity(), FULL));
    passes
}

/// The largest morphology radius one shader draw covers on an axis: the
/// loop's constant bound, as for the blur.
pub(crate) const MAX_MORPHOLOGY_RADIUS: f32 = 24.0;

/// A morphology radius as the shader runs it: whole device pixels, rounded
/// as Skia rounds them (Gecko takes the ceiling); zero for a degenerate
/// value (negative, non-finite), which leaves the axis alone. The one place
/// the passes, the work and a layer's reach read a radius.
pub(crate) fn morphology_radius(radius: f32) -> f32 {
    if radius.is_finite() && radius > 0.0 {
        radius.round()
    } else {
        0.0
    }
}

/// An offset's shift as the shader runs it: the value, or zero for a
/// non-finite one.
pub(crate) fn offset_pixels(shift: f32) -> f32 {
    if shift.is_finite() { shift } else { 0.0 }
}

/// How a morphology of `radius_x` by `radius_y` runs within the shader's
/// per-draw bound ([`MAX_MORPHOLOGY_RADIUS`]): the radii rounded to whole
/// pixels, each axis in as many passes of at most the bound as its radius
/// needs - dilations and erosions by a rectangle compose by adding their
/// radii, so the split is exact - the shorter axis done first and copying
/// through (radius 0) in the remaining passes. Both radii zero is the one
/// copy pass the shader runs with no taps.
pub(crate) fn morphology_passes(
    radius_x: f32,
    radius_y: f32,
    operator: MorphologyOperator,
) -> Vec<Pass> {
    let bound = MAX_MORPHOLOGY_RADIUS;
    let radii = [morphology_radius(radius_x), morphology_radius(radius_y)];
    let count = radii
        .map(|radius| (radius / bound).ceil() as usize)
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(1);
    (0..count)
        .map(|pass| {
            let left = |radius: f32| (radius - bound * pass as f32).clamp(0.0, bound);
            Pass::at(
                ImageFilter::Morphology {
                    radius_x: left(radii[0]),
                    radius_y: left(radii[1]),
                    operator,
                },
                FULL,
            )
        })
        .collect()
}

/// The taps one morphology draw takes per pixel along an axis of `radius`
/// (whole pixels, within the bound): the center and `radius` either side.
fn morphology_taps(radius: f32) -> u64 {
    1 + 2 * (morphology_radius(radius).min(MAX_MORPHOLOGY_RADIUS) as u64)
}

/// The taps one blur draw takes per pixel along an axis of `sigma`: the
/// shader's kernel reaches 3 sigma either side of the center tap, and a
/// degenerate axis is the single center tap of a copy.
fn axis_taps(sigma: f32) -> u64 {
    let sigma = if sigma > 0.0 {
        sigma.min(renderer::MAX_BLUR_SIGMA)
    } else {
        1e-3
    };
    let radius = (3.0 * sigma).ceil() as u64;
    1 + 2 * radius.saturating_sub(1)
}

pub(crate) const MAX_FILTER_PASSES: usize = 257;

/// What a blend charges per pixel: the pass reads the image and its
/// backdrop, and placing the backdrop clears the scratch and draws into it.
pub(crate) const BLEND_SAMPLES: u64 = 4;

/// The work a layer's blend mode charges: one blend pass over the store,
/// the copy of the backdrop included.
pub(crate) fn blend_work(width: usize, height: usize) -> u64 {
    (width as u64)
        .saturating_mul(height as u64)
        .saturating_mul(BLEND_SAMPLES)
}

/// The samples a plan over a `width` x `height` chain takes: each pass's
/// per-pixel cost over the pixels of its level.
pub(crate) fn filter_work(passes: &[Pass], width: usize, height: usize) -> u64 {
    passes.iter().fold(0u64, |total, pass| {
        let per_pixel = match pass.filter {
            ImageFilter::GaussianBlur { sigma_x, sigma_y } => {
                axis_taps(sigma_x) + axis_taps(sigma_y)
            }
            ImageFilter::Morphology {
                radius_x, radius_y, ..
            } => morphology_taps(radius_x) + morphology_taps(radius_y),
            ImageFilter::Turbulence { num_octaves, .. } => {
                (8 * u64::from(num_octaves.min(10))).max(1)
            }
            ImageFilter::Blend { .. } => BLEND_SAMPLES,
            _ => 1,
        };
        let (w, h) = pass.size(width, height);
        total.saturating_add(
            (w as u64)
                .saturating_mul(h as u64)
                .saturating_mul(per_pixel),
        )
    })
}

/// The passes a filter list runs as: runs of adjacent color matrices folded
/// where that is exact ([`ImageFilter::fold_with`]), a zero offset being the
/// identity matrix, each Gaussian blur above the shader's per-pass bound
/// run down the pyramid and back ([`blur_passes`]), each morphology as the
/// passes its radii need ([`morphology_passes`]), and a matrix beside a
/// pyramid's halving or scale back up folded into that pass, which is a
/// matrix too. The plan says nothing about orientation:
/// [`plan_stores_flipped`] follows the image through the passes, and the
/// caller reads its target the way they leave it. An empty list plans no pass;
/// `None` rejects a plan above [`MAX_FILTER_PASSES`]. What
/// [`Canvas::filter_image_chain`] executes and what a layer's scratch
/// reservation is sized from, so the two cannot disagree.
pub(crate) fn filter_passes(filters: &[ImageFilter]) -> Option<Vec<Pass>> {
    if filters.len() > MAX_FILTER_PASSES {
        return None;
    }
    // Fold first, expand second: the pyramid's identity passes sit at other
    // levels than their neighbours, and expanding after the fold keeps them
    // out of it. ImageFilter is Copy, so neither list deep-copies anything.
    let mut folded: Vec<ImageFilter> = Vec::with_capacity(filters.len().min(MAX_FILTER_PASSES));
    for filter in filters {
        let filter = match *filter {
            ImageFilter::Offset { dx, dy } => {
                let (dx, dy) = (offset_pixels(dx), offset_pixels(dy));
                if dx == 0.0 && dy == 0.0 {
                    ImageFilter::identity()
                } else {
                    ImageFilter::Offset { dx, dy }
                }
            }
            other => other,
        };
        if let Some(prev) = folded.last_mut() {
            if let Some(merged) = prev.fold_with(filter) {
                *prev = merged;
                continue;
            }
        }
        folded.push(filter);
    }
    // A crop rides the pass before it: that pass draws inside the rect only.
    // With no pass before it, it is a copy of its own.
    let crop_onto = |passes: &mut Vec<Pass>, rect: [f32; 4]| match passes.last_mut() {
        Some(last) if last.level == FULL => {
            last.crop = Some(last.crop.map_or(rect, |first| crop_both(first, rect)))
        }
        _ => passes.push(Pass {
            crop: Some(rect),
            ..Pass::at(ImageFilter::identity(), FULL)
        }),
    };
    let mut passes: Vec<Pass> = Vec::with_capacity(folded.len() + MAX_LEVELS + 2);
    for filter in folded {
        match filter {
            ImageFilter::GaussianBlur { sigma_x, sigma_y } => {
                passes.extend(blur_passes(sigma_x, sigma_y))
            }
            ImageFilter::Morphology {
                radius_x,
                radius_y,
                operator,
            } => passes.extend(morphology_passes(radius_x, radius_y, operator)),
            ImageFilter::Crop {
                x,
                y,
                width,
                height,
            } => crop_onto(&mut passes, [x, y, width, height]),
            other => passes.push(Pass::at(other, FULL)),
        }
        if passes.len() > MAX_FILTER_PASSES {
            return None;
        }
    }
    // Fold again across the pyramid's identity passes. A matrix pass and a
    // resampling pass merge into one matrix pass reading what the first
    // read and writing where the second wrote, which keeps the resampling
    // exact only when one of the two was at a single size: a matrix before
    // the first halving rides that halving, a matrix after the scale back
    // up rides that; two halvings stay two.
    let mut folded_passes: Vec<Pass> = Vec::with_capacity(passes.len());
    let mut previous_in = FULL;
    for pass in passes {
        if let Some(prev) = folded_passes.last_mut() {
            let one_size = previous_in == prev.level || prev.level == pass.level;
            if one_size {
                let merged = prev.filter.fold_with(pass.filter);
                if let (Some(merged), Some(crop)) = (merged, folded_crop(prev.crop, &pass)) {
                    *prev = Pass {
                        crop,
                        ..Pass::at(merged, pass.level)
                    };
                    continue;
                }
            }
            previous_in = prev.level;
        }
        folded_passes.push(pass);
    }
    // Fuse the matrices beside a two-draw filter into its draws: an
    // alpha-only matrix just before it, read at the filter's own size, is
    // what every tap of its first draw reads; any matrix just after it, at
    // its size, is applied by its second draw before storing - one draw
    // fewer each, the same arithmetic.
    let mut fused: Vec<Pass> = Vec::with_capacity(folded_passes.len());
    let mut previous_in = FULL;
    for pass in folded_passes {
        if let Some(prev) = fused.last_mut() {
            if let ImageFilter::ColorMatrix { matrix } = pass.filter {
                if prev.filter.two_pass()
                    && prev.level == pass.level
                    && prev.fused.post_matrix.is_none()
                {
                    if let Some(crop) = folded_crop(prev.crop, &pass) {
                        prev.fused.post_matrix = Some(matrix);
                        prev.crop = crop;
                        continue;
                    }
                }
            }
            if let ImageFilter::ColorMatrix { matrix } = prev.filter {
                if pass.filter.two_pass()
                    && prev.level == pass.level
                    && previous_in == prev.level
                    && alpha_only(&matrix)
                    && !pass.fused.source_alpha
                    && prev.crop.is_none()
                {
                    *prev = Pass {
                        fused: Fused {
                            source_alpha: true,
                            ..pass.fused
                        },
                        ..pass
                    };
                    continue;
                }
            }
            previous_in = prev.level;
        }
        fused.push(pass);
    }
    Some(fused)
}

/// What two crops, one after the other, leave: the rect both hold.
fn crop_both([ax, ay, aw, ah]: [f32; 4], [bx, by, bw, bh]: [f32; 4]) -> [f32; 4] {
    let (x, y) = (ax.max(bx), ay.max(by));
    let (right, bottom) = ((ax + aw).min(bx + bw), (ay + ah).min(by + bh));
    [x, y, (right - x).max(0.0), (bottom - y).max(0.0)]
}

/// The crop of the one pass that a pass cropped to `first` and `then`, a
/// pass after it that maps each pixel by itself, make together - or `None`
/// when no one crop leaves what the two do. Where `then`'s own crop lies
/// inside `first` the first crop took nothing that is left. Anywhere else
/// it left transparent black, which `then` must leave as it is for the
/// crop to come after it instead: a color matrix does unless it adds to
/// alpha, a transfer always. A crop is a rect of full-size pixels, so the
/// pass that takes it over must draw at full size: a pyramid's first
/// halving does not.
fn folded_crop(first: Option<[f32; 4]>, then: &Pass) -> Option<Option<[f32; 4]>> {
    let Some(first) = first else {
        return Some(then.crop);
    };
    if then.level != FULL {
        return None;
    }
    let [ax, ay, aw, ah] = first;
    let inside = then.crop.is_some_and(|[bx, by, bw, bh]| {
        ax <= bx && ay <= by && bx + bw <= ax + aw && by + bh <= ay + ah
    });
    let keeps_clear = match then.filter {
        ImageFilter::ColorMatrix { matrix } => matrix[19] <= 0.0,
        ImageFilter::LinearRgbToSrgb | ImageFilter::SrgbToLinearRgb => true,
        _ => false,
    };
    if inside {
        Some(then.crop)
    } else if keeps_clear {
        Some(Some(then.crop.map_or(first, |then| crop_both(first, then))))
    } else {
        None
    }
}

/// Whether a matrix keeps alpha and nothing else - `SourceAlpha` as a
/// color matrix - which a two-draw filter's first draw can read directly.
fn alpha_only(matrix: &[f32; 20]) -> bool {
    matrix[..15].iter().all(|v| *v == 0.0) && matrix[15..] == [0.0, 0.0, 0.0, 1.0, 0.0]
}

/// Whether a plan leaves its result stored the way a render target is, rows
/// bottom up, given whether its source is: each pass in turn by
/// [`ImageFilter::stores_flipped`].
pub(crate) fn plan_stores_flipped(passes: &[Pass], source_flipped: bool) -> bool {
    passes.iter().fold(source_flipped, |flipped, pass| {
        pass.filter.stores_flipped(flipped)
    })
}

impl<T> Canvas<T>
where
    T: Renderer,
{
    /// Renders the given `source_image` into `target_image` while applying a filter effect.
    ///
    /// The target image must have the same size as the source image. The filtering is recorded
    /// as a drawing command and run by the renderer when [`Self::flush()`] is called.
    ///
    /// The filtering does not take any transformation set on the Canvas into account nor does it
    /// change the current rendering target.
    ///
    /// This is one shader pass, and a Gaussian blur pass renders a standard
    /// deviation of at most 8 device pixels per axis (the shader's kernel is
    /// bounded at 24 taps per side, a GLES 2.0 loop constraint): a larger
    /// sigma is clamped to 8 here, as a morphology radius is clamped to 24.
    /// For a blur above that use
    /// [`filter_image_chain`](Self::filter_image_chain), which renders it at
    /// a downsampled size where it fits one pass, and for a wider morphology
    /// too, which it runs as the passes that sum to it.
    ///
    /// [`ImageFilter::Turbulence`] reads nothing from `source_image` - it only takes the output
    /// size from it - and keeps a small per-seed cache of lattice textures (512 KB each, the
    /// last four seeds used) alive across flushes.
    /// Unsafe in-place sampling filters, over-budget work and a blur that
    /// cannot reserve its transient scratch leave the target unchanged.
    pub fn filter_image(
        &mut self,
        target_image: ImageId,
        filter: ImageFilter,
        source_image: ImageId,
    ) {
        if matches!(filter, ImageFilter::Blend { .. } | ImageFilter::Crop { .. }) {
            // A blend places its backdrop in a scratch first, and a crop is
            // the rect a pass of the plan draws inside: the chain owns both,
            // and a chain of the one filter is the one pass.
            let _ =
                self.filter_image_chain(target_image, std::slice::from_ref(&filter), source_image);
            return;
        }
        let Ok((image_width, image_height)) = self.image_size(source_image) else {
            return;
        };
        if self.image_info(target_image).is_err() {
            return;
        }
        if target_image == source_image
            && !filter.two_pass()
            && !matches!(filter, ImageFilter::Turbulence { .. })
        {
            return;
        }
        let source_flipped = self
            .images
            .info(source_image)
            .is_some_and(|info| info.flags().contains(ImageFlags::FLIP_Y));
        let filter = match filter.oriented(source_flipped) {
            // One draw per axis: the radius the shader can take.
            ImageFilter::Morphology {
                radius_x,
                radius_y,
                operator,
            } => ImageFilter::Morphology {
                radius_x: morphology_radius(radius_x).min(MAX_MORPHOLOGY_RADIUS),
                radius_y: morphology_radius(radius_y).min(MAX_MORPHOLOGY_RADIUS),
                operator,
            },
            ImageFilter::Offset { dx, dy } => ImageFilter::Offset {
                dx: offset_pixels(dx),
                dy: offset_pixels(dy),
            },
            other => other,
        };
        let work = filter_work(&[Pass::at(filter, FULL)], image_width, image_height);
        if !self.reserve_filter_work(work) {
            return;
        }
        let blur_scratch = if filter.two_pass() {
            match self.acquire_transient_image(image_width, image_height, ImageFlags::PREMULTIPLIED)
            {
                Ok(image) => Some(image),
                Err(_) => {
                    self.refund_filter_work(work);
                    return;
                }
            }
        } else {
            None
        };
        let recorded = self.filter_image_with_scratch(
            target_image,
            filter,
            source_image,
            blur_scratch,
            PassDraw::default(),
        );
        if let Some(image) = blur_scratch {
            self.release_transient_image(image);
        }
        if !recorded {
            self.refund_filter_work(work);
        }
    }

    pub(crate) fn filter_image_with_scratch(
        &mut self,
        target_image: ImageId,
        filter: ImageFilter,
        source_image: ImageId,
        blur_scratch: Option<ImageId>,
        draw: PassDraw,
    ) -> bool {
        debug_assert_eq!(filter.two_pass(), blur_scratch.is_some());
        debug_assert_eq!(
            matches!(filter, ImageFilter::Blend { .. }),
            draw.backdrop.is_some()
        );
        debug_assert!(
            target_image != source_image
                || filter.two_pass()
                || matches!(filter, ImageFilter::Turbulence { .. })
        );
        if let Some(scratch) = blur_scratch {
            debug_assert!(scratch != source_image && scratch != target_image);
        }
        // The quad covers the target: a pass between images of different
        // sizes (a pyramid's halving and its scale back up) resamples the
        // whole source over it, as the renderers set the shader's extent to
        // the target too.
        let Ok((image_width, image_height)) = self.image_size(target_image) else {
            return false;
        };

        // The renderer will receive a RenderFilteredImage command with two triangles attached that
        // cover the target. A turbulence pass generates rather than samples, so it binds its noise
        // lattice where the source would go.
        let sampled = match filter {
            ImageFilter::Turbulence { seed, .. } => match self.turbulence_lattice(seed) {
                Ok(lattice) => lattice,
                Err(_) => return false,
            },
            _ => source_image,
        };
        debug_assert!(
            filter.two_pass() || (!draw.fused.source_alpha && draw.fused.post_matrix.is_none())
        );
        let mut cmd = Command::new(CommandType::RenderFilteredImage {
            target_image,
            filter,
        });
        cmd.image = Some(sampled);
        cmd.filter_scratch = blur_scratch;
        cmd.fused = draw.fused;
        cmd.crop = draw.crop;
        if let Some((placed, pass)) = draw.backdrop {
            cmd.glyph_texture = GlyphTexture::ColorTexture(placed);
            cmd.blend_pass = pass;
        }

        let vertex_offset = self.verts.len();

        let image_width = image_width as f32;
        let image_height = image_height as f32;

        let quad_x0 = 0.0;
        let quad_y0 = -image_height;
        let quad_x1 = image_width;
        let quad_y1 = image_height;

        // The blur samples where it draws.
        self.verts
            .push(Vertex::new(quad_x0, quad_y0, quad_x0, quad_y0));
        self.verts
            .push(Vertex::new(quad_x1, quad_y1, quad_x1, quad_y1));
        self.verts
            .push(Vertex::new(quad_x1, quad_y0, quad_x1, quad_y0));
        self.verts
            .push(Vertex::new(quad_x0, quad_y0, quad_x0, quad_y0));
        self.verts
            .push(Vertex::new(quad_x0, quad_y1, quad_x0, quad_y1));
        self.verts
            .push(Vertex::new(quad_x1, quad_y1, quad_x1, quad_y1));

        cmd.triangles_verts = Some((vertex_offset, 6));

        self.append_cmd(cmd);
        if let Some(plane) = self.clip_planes.get_mut(&RenderTarget::Image(target_image)) {
            plane.dirty = true;
        }
        true
    }

    /// The lattice texture for a turbulence seed, built on first use and kept
    /// for the [`turbulence::LATTICE_CACHE_CAPACITY`] most recently used seeds.
    /// An evicted lattice is deleted at the next flush, once any command
    /// already recorded against it has run.
    pub(crate) fn turbulence_lattice(&mut self, seed: i32) -> Result<ImageId, ErrorKind> {
        if let Some(at) = self
            .turbulence_lattices
            .iter()
            .position(|(s, _)| *s == seed)
        {
            let entry = self.turbulence_lattices.remove(at);
            self.turbulence_lattices.push(entry);
            return Ok(entry.1);
        }
        let texels = turbulence::lattice_texels(seed);
        let id = self.create_image(
            turbulence::lattice_source(&texels),
            turbulence::lattice_flags(),
        )?;
        self.turbulence_lattices.push((seed, id));
        if self.turbulence_lattices.len() > turbulence::LATTICE_CACHE_CAPACITY {
            let (_, evicted) = self.turbulence_lattices.remove(0);
            self.defer_image_deletion(evicted);
        }
        Ok(id)
    }

    pub(crate) fn prepare_turbulence_lattices(&mut self, passes: &[Pass]) -> Result<(), ErrorKind> {
        for pass in passes {
            if let ImageFilter::Turbulence { seed, .. } = pass.filter {
                self.turbulence_lattice(seed)?;
            }
        }
        Ok(())
    }

    /// Applies a list of image filters as one chain, `filters[0]` first —
    /// the execution model behind a Canvas `ctx.filter` list
    /// (`"blur(5px) brightness(1.2)"`) and SVG filter chains.
    ///
    /// Runs of adjacent color-matrix filters fold into a single matrix on the
    /// CPU (see [`ImageFilter::fold_with`]), so a run of color operations costs
    /// one GPU pass - as long as each matrix but the last stays within [0, 1];
    /// one that can overflow (`brightness(>1)`, `contrast`, `sepia`) keeps its
    /// own pass so its clamp still happens, matching how browsers clamp per
    /// filter function. A Gaussian blur whose standard deviation on an axis
    /// is above the 8 device pixels one shader pass covers runs the way
    /// Skia's GPU blur does: the image is halved along that axis until the
    /// sigma, halved with it, fits one pass, blurred there, and scaled back
    /// up bilinearly - the full reach, where the single-pass
    /// [`filter_image`](Self::filter_image) would clamp to 8, for about one
    /// copy of the image plus a small blur, and the halving widens the blur
    /// by under a tenth of a percent. Sigma is capped at 512 and one
    /// operation at 257 planned passes. A morphology whose radius on an axis
    /// is above the 24 pixels one draw covers runs as passes whose radii sum
    /// to it, which is exact for its rectangle; an offset is one pass, and a
    /// zero one folds away. Passes that do not fold ping-pong between at
    /// most two transient scratch images sized like the source; a blur
    /// within the bound or a morphology reserves one more full-size
    /// horizontal scratch, a blur above the bound the pyramid's levels (under
    /// a third of the source in all when both axes are halved) and its
    /// scratches at the blur's level, so peak transient memory is twice the
    /// source image, or three times across a blur - bounded regardless of
    /// chain length or sigma either way. The scratches are freed at the next
    /// flush. All color work is in unpremultiplied sRGB with output clamped
    /// to [0, 1] per pass, so an alpha-amplifying matrix feeding a blur
    /// cannot blow out later passes.
    ///
    /// The result lands in the target the way the target's flags say it is
    /// read: a target created with `ImageFlags::PREMULTIPLIED |
    /// ImageFlags::FLIP_Y`, the convention of a single color-matrix
    /// [`filter_image`](Self::filter_image) call, composites upright, and so
    /// does one without `FLIP_Y`. Every single draw turns the stored image
    /// over, the two-draw filters leave it as it was and noise lands the
    /// way any draw into an image does, so the chain adds one copy pass
    /// when its passes would store the result the other way from the flag -
    /// a lone blur into a `FLIP_Y` target, say - and none otherwise. An
    /// empty list is one copy under the `FLIP_Y`
    /// convention. Create targets premultiplied so semi-transparent results
    /// composite once, not twice.
    ///
    /// A chain may run in place (`target_image` the same as `source_image`):
    /// a single sampling pass turns the image over, so it is followed by the
    /// copy that reads it back the right way up, and nothing samples what it
    /// writes; a two-draw filter goes through its scratch.
    ///
    /// Returns [`ErrorKind::ImageIdNotFound`] when either image is missing,
    /// [`ErrorKind::FilterPassLimitExceeded`] when
    /// the chain exceeds the per-operation pass cap,
    /// [`ErrorKind::FilterWorkBudgetExceeded`] when it exceeds the command
    /// stream's work budget, and [`ErrorKind::TransientImageBudgetExceeded`]
    /// when its scratches do not fit; either way no pass runs and
    /// `target_image` is left as it was. A layer's chain never
    /// stops here - its scratches are reserved at
    /// [`begin_layer`](Self::begin_layer) with the layer's store.
    ///
    /// The chain borrows `source_image` and `target_image` without taking
    /// ownership - both may be caller-managed or acquired transients (a layer
    /// capture pass, say, can feed its layer in as `source_image` and keep
    /// releasing it on its own schedule). Only the internal scratches are
    /// tied to the flush lifecycle, so composing this under group effects
    /// adds no copies and no extra retained images.
    pub fn filter_image_chain(
        &mut self,
        target_image: ImageId,
        filters: &[ImageFilter],
        source_image: ImageId,
    ) -> Result<(), ErrorKind> {
        let mut passes = filter_passes(filters).ok_or(ErrorKind::FilterPassLimitExceeded)?;
        let (width, height) = self.image_size(source_image)?;
        self.image_info(target_image)?;
        if target_image == source_image && filters.is_empty() {
            return Ok(());
        }
        let stored_flipped = |canvas: &Self, image: ImageId| {
            canvas
                .images
                .info(image)
                .is_some_and(|info| info.flags().contains(ImageFlags::FLIP_Y))
        };
        // How the passes leave the result stored against how the target is
        // read; an empty list is the one copy it always was.
        let other_way = plan_stores_flipped(&passes, stored_flipped(self, source_image))
            != stored_flipped(self, target_image);
        if passes.is_empty() || other_way {
            if passes.len() == MAX_FILTER_PASSES {
                return Err(ErrorKind::FilterPassLimitExceeded);
            }
            passes.push(Pass::at(ImageFilter::identity(), FULL));
        }
        for pass in &passes {
            if let ImageFilter::Blend { backdrop, .. } = pass.filter {
                self.image_info(backdrop)?;
            }
        }
        let work = filter_work(&passes, width, height);
        if !self.reserve_filter_work(work) {
            return Err(ErrorKind::FilterWorkBudgetExceeded);
        }
        if let Err(err) = self.prepare_turbulence_lattices(&passes) {
            self.refund_filter_work(work);
            return Err(err);
        }
        let scratch = self
            .acquire_filter_scratches(width, height, &passes, 2, 0)
            .inspect_err(|_| self.refund_filter_work(work))?;
        self.run_filter_passes(
            target_image,
            &passes,
            source_image,
            scratch,
            false,
            (0.0, 0.0),
        );
        Ok(())
    }

    /// Blurs the `width` x `height` rect at (`x`, `y`) of the current render
    /// target, in device pixels, in place: a Gaussian blur of standard
    /// deviation `sigma`, such as the backdrop of a frosted panel drawn over
    /// it.
    ///
    /// The rect is in device pixels, so the transform doesn't apply, nor do
    /// global alpha and the composite operation; the scissor and
    /// [`clip_path`](Self::clip_path) clip it as they clip a fill. Only the
    /// pixels of the rect the clips leave change, and the part of it beyond
    /// the render target is skipped. A `sigma` that is zero, negative or NaN
    /// leaves the target alone.
    ///
    /// The blur reads the target up to three sigma beyond what it changes,
    /// so the rect's edges blend with what surrounds it rather than fading
    /// out; where that reach passes the target's edge, the edge pixels
    /// repeat outward, unlike the transparent surround of
    /// [`filter_image`](Self::filter_image).
    ///
    /// The rect and its reach are blurred along x into a transient image,
    /// then along y back onto the target. A `sigma` above the 8 device
    /// pixels one shader pass covers instead runs them down the pyramid
    /// [`filter_image_chain`](Self::filter_image_chain) uses, and is drawn
    /// back up onto the target from there. Sigma is capped at 512.
    ///
    /// The screen can't be read while drawn to, so it's copied first, which needs:
    /// - WGPU: `wgpu::TextureUsages::COPY_SRC` on the output texture, and the
    ///   output must be mip 0 of a single-layer texture.
    /// - OpenGL: a single-sampled framebuffer.
    ///
    /// An image target is read in place; on WGPU it needs `TEXTURE_BINDING`.
    /// The blur is skipped with a warning when a requirement isn't met.
    ///
    /// Returns [`ErrorKind::UnsupportedOperation`] while a
    /// [`begin_layer`](Self::begin_layer) capture is open,
    /// [`ErrorKind::FilterWorkBudgetExceeded`] when the blur exceeds the
    /// command stream's work budget and
    /// [`ErrorKind::TransientImageBudgetExceeded`] when its images don't fit;
    /// on an error the target is left as it was.
    pub fn blur_rect(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        sigma: f32,
    ) -> Result<(), ErrorKind> {
        let mut rect = Path::new();
        rect.rect(x as f32, y as f32, width as f32, height as f32);
        self.blur_fill(
            &rect,
            &Transform2D::identity(),
            false,
            FillRule::NonZero,
            sigma,
            1.0,
        )
    }

    /// Blurs the current render target in place inside `path`, filled with
    /// `fill_rule`: a backdrop blur behind a shape, such as a frosted panel
    /// with rounded corners. Unlike [`blur_rect`](Self::blur_rect), the
    /// current transform maps the path and scales `sigma` (by the square
    /// root of its determinant's magnitude), the edge is antialiased and
    /// global alpha scales the blur.
    /// No shadow is drawn.
    ///
    /// Like `blur_rect`, it ignores the composite operation: each pixel is
    /// mixed from its own value toward the blur by the fill's coverage, so a
    /// pixel the path covers whole becomes the blur, translucent or not.
    /// A part of the path thinner than about two pixels is covered twice,
    /// as a translucent fill of it is, and comes out too bright.
    ///
    /// Requirements, the blur's reach and its errors are those of
    /// [`blur_rect`](Self::blur_rect).
    pub fn blur_path(
        &mut self,
        path: &Path,
        fill_rule: FillRule,
        sigma: f32,
    ) -> Result<(), ErrorKind> {
        let transform = self.state().transform;
        let Transform2D([a, b, c, d, ..]) = transform;
        let sigma = sigma * (a * d - b * c).abs().sqrt();
        self.blur_fill(path, &transform, true, fill_rule, sigma, self.state().alpha)
    }

    /// Blurs the current render target by `sigma` in place inside `path`
    /// under `transform`, filled with `fill_rule` and clipped as a fill,
    /// antialiased with `anti_alias` and scaled by `alpha`.
    #[expect(
        clippy::expect_used,
        reason = "The admitted blur owns the transient images used by its lowering."
    )]
    fn blur_fill(
        &mut self,
        path: &Path,
        transform: &Transform2D,
        anti_alias: bool,
        fill_rule: FillRule,
        sigma: f32,
        alpha: f32,
    ) -> Result<(), ErrorKind> {
        // An open capture draws into its store, not onto the render target.
        if self.layers.iter().any(|layer| layer.image.is_some()) {
            return Err(ErrorKind::UnsupportedOperation);
        }
        let Some(sigma) = chain_blur_sigma(sigma) else {
            return Ok(());
        };
        if alpha <= 0.0 || self.commands_suppressed() {
            return Ok(());
        }
        self.reconcile_current_clip_plane();
        let mut shared = None;
        let (clip, path_cache, fringe_width) =
            self.fill_outline(path, transform, anti_alias, fill_rule, &mut shared);
        let Some([x, y, width, height]) = self.fill_region(path_cache.expanded_bounds(), &clip)
        else {
            return Ok(());
        };
        let (target_width, target_height) = self.render_target_size();
        let (target_width, target_height) = (target_width as u32, target_height as u32);
        let (right, bottom) = (x + width, y + height);
        let reach = (3.0 * sigma).ceil() as u32;
        let (left, top) = (x.saturating_sub(reach), y.saturating_sub(reach));
        let src = [
            left,
            top,
            right.saturating_add(reach).min(target_width) - left,
            bottom.saturating_add(reach).min(target_height) - top,
        ];
        let mut passes = blur_passes(sigma, sigma);
        // The first draw clamps the footprint to the target's edges, so later
        // draws need no clamp. Within one pass the y draw reads only the
        // region's columns, so the x scratch needs no reach beside them.
        let reach_x = if passes.len() == 1 { 0 } else { reach };
        let footprint_width = (width + 2 * reach_x) as usize;
        let footprint_height = (height + 2 * reach) as usize;
        let work = filter_work(&passes, footprint_width, footprint_height);
        if !self.reserve_filter_work(work) {
            return Err(ErrorKind::FilterWorkBudgetExceeded);
        }
        // What runs at the footprint's size draws onto the target instead:
        // the blur's y draw, or the pyramid's scale back up.
        passes.pop();
        let scratch = if passes.is_empty() {
            self.acquire_transient_image(
                footprint_width,
                footprint_height,
                ImageFlags::PREMULTIPLIED,
            )
            .map(|image| (Some(image), FilterScratchImages::default()))
        } else {
            self.acquire_filter_scratches(footprint_width, footprint_height, &passes, 0, 0)
                .map(|scratch| (None, scratch))
        };
        let (x_scratch, pyramid) = match scratch {
            Ok(scratch) => scratch,
            Err(err) => {
                self.refund_filter_work(work);
                return Err(err);
            }
        };

        // The first draw reads the target: the blur's x draw, or the
        // pyramid's first halving. What it writes is stored as a draw into
        // an image stores it.
        let (first, first_sigma) = match x_scratch {
            Some(x_scratch) => (x_scratch, sigma),
            None => (
                pyramid
                    .level(passes[0].level)
                    .down
                    .expect("an image was reserved at every level in use"),
                0.0,
            ),
        };
        let (first_width, first_height) = self
            .image_size(first)
            .expect("a transient image has a size");
        let (footprint_x, footprint_y) = (x as f32 - reach_x as f32, y as f32 - reach as f32);
        let mut cmd = Command::new(CommandType::StartBlur {
            target_image: first,
            src,
            sigma: first_sigma,
            // `first` stretches over the footprint.
            sample_transform: Transform2D([
                footprint_width as f32 / first_width as f32,
                0.0,
                0.0,
                footprint_height as f32 / first_height as f32,
                footprint_x,
                footprint_y,
            ]),
        });
        cmd.triangles_verts =
            Some(self.push_device_quad([0, 0, first_width as u32, first_height as u32]));
        self.append_cmd(cmd);

        let (source, y_sigma, flip_y) = match x_scratch {
            Some(x_scratch) => (x_scratch, sigma, true),
            None => {
                let (level, flipped) = self.record_filter_passes(
                    first,
                    &passes[1..],
                    (first, true),
                    &pyramid,
                    false,
                    (0.0, 0.0),
                );
                // A degenerate sigma makes the y draw the pyramid's scale back up.
                (level, 0.0, flipped)
            }
        };
        // `source` stretches over the footprint, stored the other way up when
        // `flip_y`.
        let sample_transform = if flip_y {
            Transform2D([
                1.0,
                0.0,
                0.0,
                -1.0,
                -footprint_x,
                footprint_height as f32 + footprint_y,
            ])
        } else {
            Transform2D([1.0, 0.0, 0.0, 1.0, -footprint_x, -footprint_y])
        };
        let fill_params = Params::blur_fill(
            [footprint_width as f32, footprint_height as f32],
            y_sigma,
            &sample_transform,
            alpha,
            &clip,
            self.coverage_fringe(),
        );
        // Without a fringe, alpha or a clip that ramps, the fill covers every
        // pixel it draws whole, and the blur replaces it.
        let erase = fringe_width > 0.0
            || alpha < 1.0
            || clip.shape.and_then(|shape| shape.reach()).is_some()
            || clip.mask.is_some()
            || clip.scissor.reach(0.0).is_some();
        let stencil_params =
            (!path_cache.is_convex()).then(|| Params::stencil().with_hard_clip_mask(&clip));
        let mut cmd = Command::new(CommandType::FinishBlur {
            stencil_params,
            fill_params,
            erase,
        });
        cmd.image = Some(source);
        cmd.fill_rule = fill_rule;
        self.push_fill(&mut cmd, &path_cache, fringe_width);
        self.append_cmd(cmd);

        for id in x_scratch.into_iter().chain(pyramid.images()) {
            self.release_transient_image(id);
        }
        Ok(())
    }

    /// The pixels of the render target a fill over `bounds`, in device
    /// pixels and its fringe included, clipped by `clip`, can change,
    /// rounded out to whole pixels; `None` for no pixel.
    fn fill_region(&self, bounds: Bounds, clip: &DrawClip) -> Option<[u32; 4]> {
        let reach = [
            clip.scissor.reach(self.coverage_fringe()),
            clip.shape.and_then(|shape| shape.reach()),
            clip.mask.map(|mask| mask.reach()),
            self.stencil_clip_reach(),
        ]
        .into_iter()
        .flatten()
        .fold(bounds, Bounds::intersect);
        if [reach.minx, reach.miny, reach.maxx, reach.maxy]
            .iter()
            .any(|v| v.is_nan())
        {
            return None;
        }
        let (target_width, target_height) = self.render_target_size();
        let left = reach.minx.floor().max(0.0);
        let top = reach.miny.floor().max(0.0);
        let right = reach.maxx.ceil().min(target_width);
        let bottom = reach.maxy.ceil().min(target_height);
        if right <= left || bottom <= top {
            return None;
        }
        Some([left, top, right - left, bottom - top].map(|v| v as u32))
    }

    /// Pushes two triangles covering `rect`, `[x, y, width, height]` in
    /// device pixels, as a fill without a fringe, and returns their vertex
    /// range.
    fn push_device_quad(&mut self, [x, y, width, height]: [u32; 4]) -> (usize, usize) {
        let (x0, y0) = (x as f32, y as f32);
        let (x1, y1) = (x0 + width as f32, y0 + height as f32);
        let start = self.verts.len();
        self.verts.extend(
            [(x0, y0), (x1, y1), (x1, y0), (x0, y0), (x0, y1), (x1, y1)]
                .map(|(x, y)| Vertex::new(x, y, 0.5, 1.0)),
        );
        (start, 6)
    }

    /// Acquires the scratches a plan's `passes` run through: the full-size
    /// images its full-size passes ping-pong between - none for one such
    /// pass, which writes its target directly, one for two, two beyond, up
    /// to `chain_limit` - a horizontal scratch for a full-size two-pass
    /// filter (a blur or a morphology), a blend's backdrop, and for each
    /// pyramid level in use the image the chain is halved into plus, where
    /// a blur runs there, its target and scratch. Scratches hold premultiplied filter output; the flag keeps
    /// every consumer (filter passes and composites) reading them under the
    /// same alpha convention - without it, semi-transparent content is
    /// premultiplied a second time at each read and darkens per pass. Holds
    /// nothing on failure.
    pub(crate) fn acquire_filter_scratches(
        &mut self,
        width: usize,
        height: usize,
        passes: &[Pass],
        chain_limit: usize,
        headroom: usize,
    ) -> Result<FilterScratchImages, ErrorKind> {
        let is_two_pass = |pass: &Pass| pass.filter.two_pass();
        let full = passes.iter().filter(|pass| pass.level == FULL).count();
        let chain = full.saturating_sub(1).min(chain_limit);
        let two_pass = passes
            .iter()
            .any(|pass| pass.level == FULL && is_two_pass(pass));
        let blend = passes
            .iter()
            .any(|pass| matches!(pass.filter, ImageFilter::Blend { .. }));
        // Each level in use, in plan order, and whether a blur runs there.
        let mut levels: Vec<(Level, bool)> = Vec::new();
        for pass in passes.iter().filter(|pass| pass.level != FULL) {
            match levels.iter_mut().find(|(level, _)| *level == pass.level) {
                Some((_, blurred)) => *blurred |= is_two_pass(pass),
                None => levels.push((pass.level, is_two_pass(pass))),
            }
        }
        let mut wanted: Vec<(usize, usize)> = Vec::with_capacity(chain + 2 + 3 * levels.len());
        wanted.extend(std::iter::repeat_n(
            (width, height),
            chain + usize::from(two_pass) + usize::from(blend),
        ));
        for (level, blurred) in &levels {
            let size = level_size(width, height, *level);
            wanted.extend(std::iter::repeat_n(size, if *blurred { 3 } else { 1 }));
        }
        let mut acquired: Vec<ImageId> = Vec::with_capacity(wanted.len());
        for (w, h) in wanted {
            match self.acquire_transient_image_reserving(w, h, ImageFlags::PREMULTIPLIED, headroom)
            {
                Ok(id) => acquired.push(id),
                Err(err) => {
                    for id in acquired {
                        self.rollback_transient_image(id);
                    }
                    return Err(err);
                }
            }
        }
        // Handed out in the order they were asked for.
        let mut next = acquired.into_iter();
        let mut scratch = FilterScratchImages::default();
        for slot in scratch.chain.iter_mut().take(chain) {
            *slot = next.next();
        }
        if two_pass {
            scratch.two_pass = next.next();
        }
        if blend {
            scratch.blend = next.next();
        }
        for (level, blurred) in levels {
            let down = next.next();
            let (blurred, blur) = if blurred {
                (next.next(), next.next())
            } else {
                (None, None)
            };
            scratch.levels.push((
                level,
                LevelImages {
                    down,
                    blurred,
                    blur,
                },
            ));
        }
        debug_assert!(next.next().is_none());
        Ok(scratch)
    }

    /// Runs `passes` from `source_image` to `target_image` through the
    /// scratches. `origin` is where the source's (0, 0) sits in the space a
    /// blend's backdrop rect is given in: the layer's root origin for a
    /// layer's chain, (0, 0) for a chain over the caller's own image.
    pub(crate) fn run_filter_passes(
        &mut self,
        target_image: ImageId,
        passes: &[Pass],
        source_image: ImageId,
        scratch: FilterScratchImages,
        target_as_scratch: bool,
        origin: (f32, f32),
    ) {
        // A render target (FLIP_Y) holds its rows the other way up from an upload.
        let source_flipped = self
            .images
            .info(source_image)
            .is_some_and(|info| info.flags().contains(ImageFlags::FLIP_Y));
        let (last, _) = self.record_filter_passes(
            target_image,
            passes,
            (source_image, source_flipped),
            &scratch,
            target_as_scratch,
            origin,
        );
        debug_assert_eq!(
            last, target_image,
            "the plan's last pass lands in the target"
        );
        for id in scratch.images() {
            self.release_transient_image(id);
        }
    }

    /// Records `passes` as [`run_filter_passes`](Self::run_filter_passes)
    /// does, from a source stored flipped or not, holding on to the
    /// scratches, and returns the image the last pass wrote - `target_image`
    /// when a pass runs at the chain's size, else a pyramid level's - and
    /// whether it is stored flipped.
    #[expect(
        clippy::expect_used,
        reason = "Filter admission reserves scratch and level images for the exact admitted pass sequence."
    )]
    pub(crate) fn record_filter_passes(
        &mut self,
        target_image: ImageId,
        passes: &[Pass],
        (source_image, source_flipped): (ImageId, bool),
        scratch: &FilterScratchImages,
        target_as_scratch: bool,
        origin: (f32, f32),
    ) -> (ImageId, bool) {
        debug_assert!(!target_as_scratch || target_image != source_image);
        let mut src = source_image;
        // Storage orientation of `src` at each pass, as each pass leaves it
        // per `ImageFilter::stores_flipped`.
        let mut src_flipped = source_flipped;
        // The full-size passes alternate between the target (or the two
        // scratches) so that the last of them lands in the target; a pyramid
        // level's passes write that level's own images.
        let mut full_left = passes.iter().filter(|pass| pass.level == FULL).count();
        for pass in passes {
            let two_pass = pass.filter.two_pass();
            let (dst, two_pass_scratch) = if pass.level == FULL {
                full_left -= 1;
                let dst = if full_left == 0 {
                    target_image
                } else if target_as_scratch {
                    if full_left.is_multiple_of(2) {
                        target_image
                    } else {
                        scratch.chain[0]
                            .expect("a scratch was acquired for every full pass but the last")
                    }
                } else {
                    scratch.chain[(full_left - 1) % 2]
                        .expect("a scratch was acquired for every full pass but the last")
                };
                (dst, scratch.two_pass)
            } else {
                let level = scratch.level(pass.level);
                let dst = if two_pass {
                    level
                        .blurred
                        .expect("a blurred image was reserved at the blur's level")
                } else {
                    level
                        .down
                        .expect("an image was reserved at every level in use")
                };
                (dst, level.blur)
            };
            let two_pass_scratch = two_pass.then(|| {
                two_pass_scratch.expect("a scratch was reserved for every two-pass filter")
            });
            // An offset is given for an upright image; the source may be
            // stored the other way up at this point of the chain.
            let filter = &pass.filter.oriented(src_flipped);
            let backdrop = match filter {
                ImageFilter::Blend {
                    backdrop,
                    x,
                    y,
                    width,
                    height,
                    ..
                } => {
                    let placed = scratch.blend.expect("a blend scratch was reserved");
                    self.place_blend_backdrop(
                        placed,
                        *backdrop,
                        (x - origin.0, y - origin.1, *width, *height),
                    );
                    // The placement is a draw into an image: stored the way
                    // a render target is, so upside down against an upright
                    // source at this pass.
                    let pass = BlendPass {
                        backdrop_flipped: !src_flipped,
                        ..BlendPass::default()
                    };
                    Some((placed, pass))
                }
                _ => None,
            };
            // The crop in the rows the pass's result is stored in, rounded
            // out to whole pixels and cut to the image.
            let crop = pass.crop.map(|[x, y, width, height]| {
                let (image_width, image_height) = self.image_size(dst).unwrap_or((0, 0));
                let (image_width, image_height) = (image_width as f32, image_height as f32);
                // `max` and `min` pass over an edge that is no number, so a
                // rect with one holds no pixel.
                let left = (x - origin.0).floor().max(0.0).min(image_width);
                let top = (y - origin.1).floor().max(0.0).min(image_height);
                let right = (x + width - origin.0).ceil().max(left).min(image_width);
                let bottom = (y + height - origin.1).ceil().max(top).min(image_height);
                let first_row = if filter.stores_flipped(src_flipped) {
                    image_height - bottom
                } else {
                    top
                };
                [
                    left as u32,
                    first_row as u32,
                    (right - left) as u32,
                    (bottom - top) as u32,
                ]
            });
            let draw = PassDraw {
                backdrop,
                fused: pass.fused,
                crop,
            };
            let _ = self.filter_image_with_scratch(dst, *filter, src, two_pass_scratch, draw);
            src_flipped = filter.stores_flipped(src_flipped);
            src = dst;
        }
        (src, src_flipped)
    }
}

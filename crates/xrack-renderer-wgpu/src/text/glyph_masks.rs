use crate::{Canvas, Paint, TextSystem, WGPURenderer, label_glyphs::FontRun};
use std::{cell::Cell, collections::HashMap};
use xrack_painter::{
    Atlas, Color, DrawCommand, FontId, GlyphDrawCommands, ImageFlags, ImageId, PixelFormat,
    PositionedGlyph, Quad, TextMetrics, renderer::RenderTarget,
};

const SIDE: usize = 1024;
const REGION_SIDE: usize = SIDE / 2;
const REGION_COUNT: usize = 4;
const DENSE_GLYPH_IDS: u16 = 512;
const SUBPIXEL_PHASES: usize = 11;
const MAX_FONT_PAGES: usize = 8;
const DENSE_SLOTS: usize = DENSE_GLYPH_IDS as usize * SUBPIXEL_PHASES;
const POSITIVE_SLOTS: usize = (u16::MAX as usize + 1) * SUBPIXEL_PHASES;
const NEGATIVE_ORIGIN: f32 = 2.0 * SIDE as f32;
const MAX_MASKS_PER_FRAME: usize = 64;
const MAX_FALLBACK_RUNS_PER_FRAME: usize = 32;

#[derive(Default)]
pub(crate) struct GlyphMasks {
    texture: Option<MaskTexture>,
    pages: Vec<Page>,
    scroll_lines: Vec<Option<ScrollLine>>,
    pending: usize,
    remaining: usize,
    pub(crate) defer_preparation: bool,
    fallback_runs: usize,
    pipeline_warmup: AtlasPipelineWarmup,
}

#[derive(Default, PartialEq, Eq)]
enum AtlasPipelineWarmup {
    #[default]
    Unrequested,
    Pending,
    Finished,
}

struct MaskTexture {
    revision: std::rc::Rc<()>,
    image: ImageId,
    regions: [MaskRegion; REGION_COUNT],
    frame: u64,
    needs_reclaim: bool,
}

struct MaskRegion {
    packing: Atlas,
    slots: Vec<(usize, usize)>,
    last_used: Cell<u64>,
    last_allocated: u64,
    clear: bool,
}

pub(crate) struct MaskRun<'a> {
    pub(crate) font: FontId,
    pub(crate) positions: &'a [PositionedGlyph],
    pub(crate) paint: &'a Paint,
    pub(crate) scale: f32,
    pub(crate) cache_short_run: bool,
}

pub(crate) enum OutlineRuns {
    Drawn,
    Fallback,
    Unsupported,
}

pub(crate) struct OutlineBatch<'a> {
    pub(crate) runs: &'a [FontRun],
    pub(crate) glyphs: &'a [PositionedGlyph],
    pub(crate) paint: &'a Paint,
    pub(crate) scale: f32,
    pub(crate) allow_partial: bool,
}

enum OutlineSpan {
    Mask(usize),
    Native(usize),
}

struct Page {
    index: usize,
    font: FontId,
    size: f32,
    scale: f32,
    tiles: Vec<Option<Tile>>,
    // Rare glyph IDs and negative phases share the atlas without
    // allocating empty slots up to the highest glyph ID.
    sparse: HashMap<usize, Tile>,
    pending: Vec<(usize, PositionedGlyph)>,
}

#[derive(Clone, Copy)]
struct Tile {
    uv: [f32; 4],
    extent: [f32; 4],
    region: u8,
    ready: bool,
}

fn placed_edges([left, top, right, bottom]: [f32; 4], x: f32, y: f32) -> [f32; 4] {
    let x = x.trunc();
    let y = y.round();
    [x + left, y + top, x + right, y + bottom]
}

pub(crate) fn subpixel_phase(fract: f32) -> i8 {
    ((fract.abs() / 0.1 + 0.5).trunc() * 0.1 * 10.0).copysign(fract) as i8
}

// The outline is measured before applying the signed subpixel offset.
// Reserve the outer column on the shifted side, including for clip tests.
fn mask_extent(bounds: super::GlyphExtents, phase: i8) -> [f32; 4] {
    let mut edges = bounds.padded_edges();
    if phase < 0 {
        edges[0] -= 1.0;
    } else if phase > 0 {
        edges[2] += 1.0;
    }
    edges
}

fn mask_phase(index: usize) -> i8 {
    let phase = (index % SUBPIXEL_PHASES) as i8;
    if index < POSITIVE_SLOTS {
        phase
    } else {
        -phase
    }
}

fn mask_slot(glyph: u16, x: f32, y: f32) -> Option<usize> {
    const MAX_COORDINATE: f32 = 1_048_576.0;
    if !(x.abs() <= MAX_COORDINATE && y.abs() <= MAX_COORDINATE) {
        return None;
    }
    let phase = if SUBPIXEL_PHASES == 1 {
        0
    } else {
        subpixel_phase(x.fract())
    };
    let base = if phase < 0 { POSITIVE_SLOTS } else { 0 };
    Some(base + usize::from(glyph) * SUBPIXEL_PHASES + phase.unsigned_abs() as usize)
}

fn quad(edges: [f32; 4], uv: [f32; 4], inverse: f32) -> Quad {
    let [x0, y0, x1, y1] = edges.map(|edge| edge * inverse);
    let [s0, t0, s1, t1] = uv;
    Quad {
        x0,
        y0,
        x1,
        y1,
        s0,
        t0,
        s1,
        t1,
    }
}

pub(crate) fn draw_mask_quads(
    canvas: &mut Canvas<WGPURenderer>,
    image: ImageId,
    quads: Vec<Quad>,
    paint: &Paint,
) {
    canvas.draw_glyph_commands(
        GlyphDrawCommands {
            alpha_glyphs: vec![DrawCommand {
                image_id: image,
                quads,
            }],
            ..Default::default()
        },
        paint,
    );
}

impl GlyphMasks {
    pub(crate) fn request_atlas_pipeline_warmup(&mut self) {
        if self.pipeline_warmup == AtlasPipelineWarmup::Unrequested {
            self.pipeline_warmup = AtlasPipelineWarmup::Pending;
        }
    }

    pub(crate) fn atlas_pipeline_warmup_pending(&self) -> bool {
        self.pipeline_warmup == AtlasPipelineWarmup::Pending
    }

    pub(crate) fn warm_atlas_pipelines(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        use xrack_painter::{BlendFactor, CompositeOperation, Path};

        self.pipeline_warmup = AtlasPipelineWarmup::Finished;
        // The native atlas normally uses stencil while seeding complex
        // outlines. A later page with only convex outlines uses these two
        // variants without stencil. Prepare them in the same canvas cache.
        let Ok(image) = canvas.create_image_empty(8, 8, PixelFormat::Rgba8, ImageFlags::NEAREST)
        else {
            return;
        };
        canvas.save();
        canvas.with_render_target(RenderTarget::Image(image), |canvas| {
            canvas.reset_transform();
            canvas.reset_scissor();
            canvas.set_global_alpha(1.0);
            canvas.set_shadow_color(Color::rgba(0, 0, 0, 0));
            canvas.global_composite_operation(CompositeOperation::SourceOver);
            canvas.clear_rect(1, 1, 2, 2, Color::black());
            canvas.global_composite_blend_func(BlendFactor::SrcAlpha, BlendFactor::One);
            let mut path = Path::new();
            path.rect(2.0, 2.0, 2.0, 2.0);
            let mask = Paint::color(Color::rgbf(0.125, 0.125, 0.125)).with_anti_alias(false);
            canvas.fill_path(&path, &mask);
        });
        canvas.restore();
        canvas.delete_image(image);
    }

    pub(crate) fn begin_frame(&mut self) {
        self.fallback_runs = MAX_FALLBACK_RUNS_PER_FRAME;
        self.remaining = MAX_MASKS_PER_FRAME;
        if let Some(slots) = self.texture.as_mut().and_then(MaskTexture::begin_frame) {
            for (page, slot) in slots.drain(..) {
                self.pages[page].remove(slot);
            }
            self.pending = 0;
            for page in &mut self.pages {
                page.remove_evicted_pending();
                self.pending += page.pending.len();
            }
        }
    }

    pub(crate) fn can_prepare_during_paint(&self, portable_cell: bool) -> bool {
        portable_cell && !self.defer_preparation
    }

    /// Evicting even one mask invalidates the recorded UVs on this page.
    pub(crate) fn run_revision(&self, id: ImageId) -> Option<std::rc::Rc<()>> {
        self.texture
            .as_ref()
            .filter(|t| t.image == id)
            .map(|t| t.revision.clone())
    }

    pub(crate) fn retain_run(&self, id: ImageId, revision: &std::rc::Rc<()>, regions: u8) -> bool {
        let Some(t) = self
            .texture
            .as_ref()
            .filter(|t| t.image == id && std::rc::Rc::ptr_eq(&t.revision, revision))
        else {
            return false;
        };
        t.touch(regions);
        true
    }

    pub(crate) fn run_regions(quads: &xrack_painter::renderer::FrozenQuads) -> u8 {
        quads.tile_centers().fold(0, |mask, [u, v]| {
            // Atlas tile allocation starts at the top, texture V at the bottom.
            mask | (1 << (usize::from(u >= 0.5) + 2 * usize::from(v < 0.5)))
        })
    }

    /// Repeated labels may initially request the same small alphabet at
    /// multiple horizontal phases. Complete that pattern during the pending
    /// atlas pass. Do not infer similarity from consecutive font glyph IDs.
    pub(crate) fn prime_shared_phases(&mut self, text: &TextSystem) {
        const LIMIT: usize = 8;
        let Some(texture) = self.texture.as_mut() else {
            return;
        };
        if texture.needs_reclaim
            || !texture.regions[REGION_COUNT - 1].slots.is_empty()
            || self.remaining < LIMIT * 2
        {
            return;
        }
        let mut budget = LIMIT;
        for page in &mut self.pages {
            if page.pending.is_empty() || page.size * page.scale > 40. {
                continue;
            }
            // A new glyph can link phases observed in different frames.
            // Restrict speculation to the connected phases of this update.
            let mut requested = 0u16;
            for &(index, _) in &page.pending {
                if index < DENSE_SLOTS {
                    requested |= 1 << (index % SUBPIXEL_PHASES);
                }
            }
            if requested == 0 {
                continue;
            }
            let mut phases = [0u16; DENSE_GLYPH_IDS as usize];
            for (bits, slots) in phases.iter_mut().zip(page.tiles.chunks(SUBPIXEL_PHASES)) {
                for (phase, slot) in slots.iter().enumerate() {
                    if slot.is_some() {
                        *bits |= 1 << phase;
                    }
                }
            }
            // Two independent observations must link the same pair of
            // phases before scheduling a missing variant.
            let mut once = [0u16; SUBPIXEL_PHASES];
            let mut shared = [0u16; SUBPIXEL_PHASES];
            for &bits in &phases {
                if bits.count_ones() < 2 {
                    continue;
                }
                let mut remaining = bits;
                while remaining != 0 {
                    let p = remaining.trailing_zeros() as usize;
                    shared[p] |= once[p] & bits;
                    once[p] |= bits;
                    remaining &= remaining - 1;
                }
            }
            // Serve variants of the requested phases first. Only spend
            // spare capacity on the indirect links of multilingual runs.
            for secondary in [false, true] {
                for (glyph, &bits) in phases.iter().enumerate() {
                    let mut source = bits;
                    let mut missing = 0u16;
                    while source != 0 {
                        let p = source.trailing_zeros() as usize;
                        source &= source - 1;
                        if !secondary {
                            missing |= shared[p] & !bits & requested;
                        } else if requested & bits != 0 && (shared[p] & bits).count_ones() >= 2 {
                            missing |= once[p] & !bits & !requested;
                        }
                    }
                    while missing != 0 {
                        let phase = missing.trailing_zeros() as usize;
                        missing &= missing - 1;
                        let index = glyph * SUBPIXEL_PHASES + phase;
                        if page.tile(index).is_none()
                            && page.schedule(text, texture, index, glyph as u16, phase as i8)
                        {
                            self.remaining -= 1;
                            self.pending += 1;
                            budget -= 1;
                            if budget == 0 {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending != 0
    }

    pub(crate) fn prepare(&mut self, canvas: &mut Canvas<WGPURenderer>) -> bool {
        let Some(texture) = self.texture.as_mut() else {
            return false;
        };
        canvas.save();
        let success = canvas.with_render_target(RenderTarget::Image(texture.image), |canvas| {
            canvas.reset_scissor();
            canvas.set_global_alpha(1.0);
            canvas.global_composite_operation(xrack_painter::CompositeOperation::SourceOver);
            canvas.set_shadow_color(Color::rgba(0, 0, 0, 0));
            texture.clear_reclaimed(canvas);
            self.pages.iter_mut().all(|page| page.prepare(canvas))
        });
        canvas.restore();
        if success {
            self.pending = 0;
        } else {
            self.discard_texture(canvas);
        }
        success
    }

    pub(crate) fn discard_texture(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        if let Some(texture) = self.texture.take() {
            canvas.delete_image(texture.image);
        }
        self.pages.clear();
        self.scroll_lines.clear();
        self.pending = 0;
    }

    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        text: &TextSystem,
        run: MaskRun<'_>,
    ) -> bool {
        let MaskRun {
            font,
            positions,
            paint,
            scale,
            cache_short_run,
        } = run;
        let size = paint.font_size();
        if (!cache_short_run && positions.len() < 12) || !(size > 0.0 && size * scale <= 40.0) {
            return false;
        }
        let Some(page) = page(&mut self.pages, font, size, scale, || true) else {
            return false;
        };
        let texture = match &mut self.texture {
            Some(value) => value,
            slot => {
                let Some(texture) = MaskTexture::new(canvas) else {
                    return false;
                };
                slot.insert(texture)
            }
        };
        let mut ready = true;
        let mut used = 0;
        let mut quads = Vec::with_capacity(positions.len());
        let inverse = 1.0 / scale;
        for glyph in positions {
            let x = glyph.x * scale;
            let y = glyph.y * scale;
            let Some(index) = mask_slot(glyph.glyph_id, x, y) else {
                return false;
            };
            if let Some(tile) = page.tile(index) {
                if !tile.ready {
                    ready = false;
                    continue;
                }
                used |= 1 << tile.region;
                quads.push(quad(placed_edges(tile.extent, x, y), tile.uv, inverse));
            } else {
                ready = false;
                if self.remaining != 0
                    && page.schedule(text, texture, index, glyph.glyph_id, mask_phase(index))
                {
                    self.pending += 1;
                    self.remaining -= 1;
                }
            }
        }
        if ready {
            texture.touch(used);
            draw_mask_quads(canvas, texture.image, quads, paint);
        }
        ready
    }

    pub(crate) fn draw_outline_runs(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        text: &TextSystem,
        batch: OutlineBatch<'_>,
    ) -> Result<OutlineRuns, String> {
        let OutlineBatch {
            runs,
            glyphs,
            paint,
            scale,
            ..
        } = batch;
        let size = paint.font_size();
        if runs.len() < 4 || !(size > 0.0 && size * scale <= 40.0) {
            return Ok(OutlineRuns::Fallback);
        }
        let positions = runs.iter().flat_map(|run| {
            glyphs[run.glyphs.clone()]
                .iter()
                .map(|glyph| (run.font, glyph.glyph_id, glyph.x, glyph.y, true))
        });
        let masked = self
            .clipped_batch(paint, scale, false)
            .and_then(|mut masks| {
                let spans = masks.outline_spans(&batch, text)?;
                Some((masks.finish(), spans))
            });
        if let Some(((image, quads), spans)) = masked {
            if spans.is_empty() {
                if !quads.is_empty() {
                    draw_mask_quads(canvas, image, quads, paint);
                }
            } else {
                let mut quads = quads.into_iter();
                for span in spans {
                    match span {
                        OutlineSpan::Mask(count) => draw_mask_quads(
                            canvas,
                            image,
                            quads.by_ref().take(count).collect(),
                            paint,
                        ),
                        OutlineSpan::Native(index) => {
                            let run = &runs[index];
                            canvas
                                .fill_glyph_run(
                                    run.font,
                                    &[],
                                    glyphs[run.glyphs.clone()].iter().cloned(),
                                    paint,
                                )
                                .map_err(|error| format!("text drawing failed: {error}"))?;
                        }
                    }
                }
                self.prime_positioned(canvas, text, positions, paint, scale);
            }
            return Ok(OutlineRuns::Drawn);
        }
        // Reject bitmap, color and variable glyphs before spending the
        // preparation budget on a batch that cannot be replayed together.
        if positions
            .clone()
            .any(|(font, glyph, _, _, _)| text.outline_glyph(font, glyph).is_none())
        {
            return Ok(OutlineRuns::Unsupported);
        }
        self.prime_positioned(canvas, text, positions, paint, scale);
        Ok(OutlineRuns::Fallback)
    }
}

impl GlyphMasks {
    pub(crate) fn prime_fallback(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        text: &TextSystem,
        metrics: &TextMetrics,
        paint: &Paint,
        scale: f32,
    ) {
        self.prime_positioned(
            canvas,
            text,
            metrics.glyphs.iter().map(|glyph| {
                (
                    glyph.font_id,
                    glyph.glyph_id,
                    glyph.x,
                    glyph.y,
                    !glyph.c.is_control(),
                )
            }),
            paint,
            scale,
        );
    }

    pub(crate) fn prime_positioned(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        text: &TextSystem,
        glyphs: impl Iterator<Item = (FontId, u16, f32, f32, bool)> + Clone,
        paint: &Paint,
        scale: f32,
    ) {
        let size = paint.font_size();
        if self.fallback_runs == 0 || self.remaining == 0 || !(size > 0.0 && size * scale <= 40.0) {
            return;
        }
        let Some((first, _, _, _, _)) = glyphs.clone().next() else {
            return;
        };
        self.fallback_runs -= 1;
        if !glyphs
            .clone()
            .any(|(font, glyph, _, _, _)| font != first || glyph >= DENSE_GLYPH_IDS)
        {
            return;
        }
        // Ordinary text has already drawn these glyphs. Use the same
        // font IDs and positions to request masks for a later frame.
        for (font, glyph, x, y, drawable) in glyphs {
            if self.remaining == 0 {
                break;
            }
            if !drawable {
                continue;
            }
            let Some(index) = mask_slot(glyph, x * scale, y * scale) else {
                continue;
            };
            let Some(page) = page(&mut self.pages, font, size, scale, || {
                text.outline_glyph(font, glyph)
                    .is_some_and(|outline| outline.bounds.is_some())
            }) else {
                continue;
            };
            if page.tile(index).is_some() {
                continue;
            }
            let texture = match &mut self.texture {
                Some(value) => value,
                slot => {
                    let Some(texture) = MaskTexture::new(canvas) else {
                        return;
                    };
                    slot.insert(texture)
                }
            };
            if page.schedule(text, texture, index, glyph, mask_phase(index)) {
                self.pending += 1;
                self.remaining -= 1;
            }
        }
    }
}

fn page(
    pages: &mut Vec<Page>,
    font: FontId,
    size: f32,
    scale: f32,
    admit: impl FnOnce() -> bool,
) -> Option<&mut Page> {
    let index = pages
        .iter()
        .position(|page| page.font == font && page.size == size && page.scale == scale);
    if let Some(index) = index {
        return pages.get_mut(index);
    }
    if pages.len() == MAX_FONT_PAGES || !admit() {
        return None;
    }
    pages.push(Page {
        index: pages.len(),
        font,
        size,
        scale,
        tiles: Vec::new(),
        sparse: HashMap::new(),
        pending: Vec::new(),
    });
    pages.last_mut()
}

impl MaskTexture {
    fn new(canvas: &mut Canvas<WGPURenderer>) -> Option<Self> {
        // Coverage uses one channel and is independent of the window's color format.
        let image = canvas
            .create_image_empty(SIDE, SIDE, PixelFormat::Gray8, ImageFlags::NEAREST)
            .ok()?;
        Some(Self {
            image,
            revision: std::rc::Rc::new(()),
            regions: std::array::from_fn(|_| MaskRegion {
                packing: Atlas::new(REGION_SIDE, REGION_SIDE),
                slots: Vec::new(),
                last_used: Cell::new(0),
                last_allocated: 0,
                clear: false,
            }),
            frame: 1,
            needs_reclaim: false,
        })
    }

    fn begin_frame(&mut self) -> Option<&mut Vec<(usize, usize)>> {
        self.frame += 1;
        if !std::mem::take(&mut self.needs_reclaim) {
            return None;
        }
        // Earlier frames have already been submitted to the same queue.
        // Clear the reclaimed region before this frame samples a new slot.
        // Break ties in render use by protecting more recent allocations.
        let region = self
            .regions
            .iter_mut()
            .filter(|region| !region.slots.is_empty())
            .min_by_key(|region| (region.last_used.get(), region.last_allocated))?;
        self.revision = std::rc::Rc::new(());
        region.packing.reset(REGION_SIDE, REGION_SIDE);
        region.clear = true;
        Some(&mut region.slots)
    }

    fn touch(&self, mut used: u8) {
        while used != 0 {
            let index = used.trailing_zeros() as usize;
            self.regions[index].last_used.set(self.frame);
            used &= used - 1;
        }
    }

    fn allocate(&mut self, width: usize, height: usize) -> Option<(usize, usize, usize)> {
        for (index, region) in self.regions.iter_mut().enumerate() {
            if let Some((x, y)) = region.packing.add_rect(width, height) {
                region.last_used.set(self.frame);
                region.last_allocated = self.frame;
                let (origin_x, origin_y) = region_origin(index);
                return Some((index, origin_x + x, origin_y + y));
            }
        }
        self.needs_reclaim = true;
        None
    }

    fn clear_reclaimed(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        for (index, region) in self.regions.iter_mut().enumerate() {
            if std::mem::take(&mut region.clear) {
                let (x, y) = region_origin(index);
                canvas.clear_rect(
                    x as u32,
                    y as u32,
                    REGION_SIDE as u32,
                    REGION_SIDE as u32,
                    Color::rgba(0, 0, 0, 0),
                );
            }
        }
    }
}

fn region_origin(index: usize) -> (usize, usize) {
    ((index % 2) * REGION_SIDE, (index / 2) * REGION_SIDE)
}

impl Page {
    fn tile(&self, index: usize) -> Option<Tile> {
        if index < DENSE_SLOTS {
            self.tiles.get(index).copied().flatten()
        } else {
            self.sparse.get(&index).copied()
        }
    }

    fn remove(&mut self, index: usize) {
        if index < DENSE_SLOTS {
            self.tiles[index] = None;
        } else {
            self.sparse.remove(&index);
        }
    }

    fn remove_evicted_pending(&mut self) {
        let tiles = &self.tiles;
        let sparse = &self.sparse;
        self.pending.retain(|(index, _)| {
            if *index < DENSE_SLOTS {
                tiles[*index].is_some()
            } else {
                sparse.contains_key(index)
            }
        });
    }

    fn schedule(
        &mut self,
        text: &TextSystem,
        texture: &mut MaskTexture,
        index: usize,
        glyph: u16,
        phase: i8,
    ) -> bool {
        let Some(outline) = text.outline_glyph(self.font, glyph) else {
            return false;
        };
        let Some(extent) = outline
            .atlas_extents(crate::text::atlas_size_range(self.size, self.scale))
            .map(|bounds| mask_extent(bounds, phase))
        else {
            return false;
        };
        self.schedule_extent(texture, index, glyph, phase, extent)
    }

    fn schedule_extent(
        &mut self,
        texture: &mut MaskTexture,
        index: usize,
        glyph: u16,
        phase: i8,
        extent: [f32; 4],
    ) -> bool {
        let [left, top, right, bottom] = extent;
        let width = (right - left) as usize;
        let height = (bottom - top) as usize;
        if width == 0 || width > 128 || height == 0 || height > 128 {
            return false;
        }
        // Leave room for a positive bearing so the atlas pen position
        // remains nonnegative and uses the same subpixel bin.
        let leading = left.max(0.0) as usize;
        if leading > 128 {
            return false;
        }
        let Some((region, x, y)) = texture.allocate(width + leading, height) else {
            return false;
        };
        let x = x + leading;
        let fraction = if phase.abs() == 10 {
            0.98 * f32::from(phase.signum())
        } else {
            f32::from(phase) / 10.0
        };
        // the painter uses the signed fraction of the pen position. Keep
        // negative pens negative when preparing their masks and translate
        // the canvas to place the result inside the texture.
        let origin = x as f32 - left - if phase < 0 { NEGATIVE_ORIGIN } else { 0.0 };
        let sample = origin + fraction;
        if sample.trunc() != origin || subpixel_phase(sample.fract()) != phase {
            return false;
        }
        // the painter reverses the Y axis for image targets.
        let (top_uv, bottom_uv) = (SIDE - y, SIDE - (y + height));
        let uv = [x, top_uv, x + width, bottom_uv].map(|edge| edge as f32 / SIDE as f32);
        let tile = Tile {
            uv,
            extent,
            region: region as u8,
            ready: false,
        };
        texture.regions[region].slots.push((self.index, index));
        if index < DENSE_SLOTS {
            if self.tiles.len() <= index {
                self.tiles.resize(index + 1, None);
            }
            self.tiles[index] = Some(tile);
        } else {
            self.sparse.insert(index, tile);
        }
        self.pending.push((
            index,
            PositionedGlyph {
                x: sample / self.scale,
                y: (y as f32 - top) / self.scale,
                glyph_id: glyph,
            },
        ));
        true
    }

    fn prepare(&mut self, canvas: &mut Canvas<WGPURenderer>) -> bool {
        if self.pending.is_empty() {
            return true;
        }
        for negative in [false, true] {
            let mut glyphs = self
                .pending
                .iter()
                .filter(|(index, _)| (*index >= POSITIVE_SLOTS) == negative)
                .map(|(_, glyph)| glyph.clone())
                .peekable();
            if glyphs.peek().is_none() {
                continue;
            }
            let translation = if negative { NEGATIVE_ORIGIN } else { 0.0 };
            crate::transform::set_canvas_transform(
                canvas,
                crate::CanvasTransform::from_coefficients([
                    self.scale,
                    0.0,
                    0.0,
                    self.scale,
                    translation,
                    0.0,
                ]),
            );
            if canvas
                .fill_glyph_run(
                    self.font,
                    &[],
                    glyphs,
                    &Paint::color(Color::white()).with_font_size(self.size),
                )
                .is_err()
            {
                return false;
            }
        }
        for (index, _) in self.pending.drain(..) {
            let tile = if index < DENSE_SLOTS {
                self.tiles[index].as_mut()
            } else {
                self.sparse.get_mut(&index)
            };
            if let Some(tile) = tile {
                tile.ready = true;
            }
        }
        true
    }
}

// One bounded page for the visible labels and recently departed rows.
// A weak label key never keeps the document or shaped runs alive.
const SCROLL_LINES: usize = 256;

struct ScrollLine {
    source: std::rc::Weak<super::PreparedLabel>,
    revision: std::rc::Rc<()>,
    regions: u8,
    dpi: f32,
    x: f32,
    baseline: f32,
    snapped: f32,
    clip: crate::Rect,
    clipped: bool,
    quads: Vec<Quad>,
}

struct ColumnHint {
    font: FontId,
    glyph: u16,
    start: f32,
    end: f32,
    repeat: Option<f32>,
}

pub(crate) struct MaskBatch<'a> {
    scroll_lines: &'a mut Vec<Option<ScrollLine>>,
    collect_columns: bool,
    columns: Vec<ColumnHint>,
    pub(crate) translated: u64,
    texture: &'a mut MaskTexture,
    used: u8,
    pages: &'a mut Vec<Page>,
    page: Option<usize>,
    pending: &'a mut usize,
    remaining: &'a mut usize,
    allow_preparation: bool,
    size: f32,
    scale: f32,
    inverse: f32,
    empty_glyph: Option<(FontId, u16)>,
    pub(crate) quads: Vec<Quad>,
    pub(crate) clipped: bool,
}

impl GlyphMasks {
    /// A mixed panel may start with several fallback fonts and no prior
    /// single-font draw. Reserve the shared atlas before collecting the run.
    pub(crate) fn mixed_batch(
        &mut self,
        canvas: &mut Canvas<WGPURenderer>,
        paint: &Paint,
        scale: f32,
    ) -> Option<MaskBatch<'_>> {
        if self.defer_preparation {
            return None;
        }
        if self.texture.is_none() {
            self.texture = Some(MaskTexture::new(canvas)?);
        }
        self.mask_batch(paint.font_size(), scale, true)
    }

    pub(crate) fn clipped_batch(
        &mut self,
        paint: &Paint,
        scale: f32,
        portable_cell: bool,
    ) -> Option<MaskBatch<'_>> {
        let size = paint.font_size();
        let allow_preparation = self.can_prepare_during_paint(portable_cell);
        if !self.pages.iter().any(|page| {
            page.size == size
                && page.scale == scale
                && (!page.tiles.is_empty() || !page.sparse.is_empty())
        }) {
            return None;
        }
        self.mask_batch(size, scale, allow_preparation)
    }

    fn mask_batch(
        &mut self,
        size: f32,
        scale: f32,
        allow_preparation: bool,
    ) -> Option<MaskBatch<'_>> {
        Some(MaskBatch {
            collect_columns: self.scroll_lines.is_empty(),
            scroll_lines: &mut self.scroll_lines,
            columns: Vec::new(),
            translated: 0,
            texture: self.texture.as_mut()?,
            used: 0,
            pages: &mut self.pages,
            pending: &mut self.pending,
            remaining: &mut self.remaining,
            allow_preparation,
            page: None,
            size,
            scale,
            inverse: 1.0 / scale,
            empty_glyph: None,
            quads: Vec::new(),
            clipped: false,
        })
    }
}

impl MaskBatch<'_> {
    /// Recover only the coverage quads. Paint, blend and clip state stay
    /// with this frame. A different font or string has a different label.
    pub(crate) fn scroll_line(
        &mut self,
        label: &std::rc::Rc<super::PreparedLabel>,
        bounds: crate::Rect,
        clip: crate::Rect,
        append: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        use std::rc::Rc;
        let Some((offset, _)) = label.only_line() else {
            return false;
        };
        let ptr = Rc::as_ptr(label) as usize;
        let slot = ((ptr >> 4) ^ (ptr >> 12)) % SCROLL_LINES;
        let dpi = self.scale;
        let scale = crate::cell_glyphs::measurement_scale(dpi);
        // Repeat the shaper's operation order. A logical integer translation
        // alone does not prove that the baseline rounds to the same pixel.
        let snap = |baseline: f32| {
            let y = ((bounds.y + offset.y) * scale + baseline) * (1. / scale) * dpi;
            y.round()
        };
        if let Some(Some(old)) = self.scroll_lines.get(slot)
            && std::ptr::eq(old.source.as_ptr(), Rc::as_ptr(label))
            && Rc::ptr_eq(&self.texture.revision, &old.revision)
            && old.dpi == dpi
            && old.x == bounds.x
            && old.clip.x == clip.x
            && old.clip.width == clip.width
            && old.clip.height == clip.height
        {
            let y = snap(old.baseline);
            let dy = y - old.snapped;
            if y.abs() < 1_000_000. && old.clip.y + dy == clip.y {
                self.used |= old.regions;
                self.clipped = old.clipped;
                self.translated += 1;
                let delta = dy * self.inverse;
                self.quads.extend(old.quads.iter().map(|q| Quad {
                    y0: q.y0 + delta,
                    y1: q.y1 + delta,
                    ..*q
                }));
                return true;
            }
        }
        let start = self.quads.len();
        let previous = std::mem::take(&mut self.used);
        let ok = append(self);
        let regions = self.used;
        self.used |= previous;
        if !ok {
            return false;
        }
        // Combining marks and vertical advances can snap independently.
        let glyphs = label.glyphs.borrow();
        let Some((_, run)) = glyphs.as_ref() else {
            return true;
        };
        // A cold batch may show several aligned columns whose suffixes
        // grow as the view scrolls. Retain actual pen positions as hints,
        // never glyph IDs inferred from their neighbors.
        if self.columns.len() < 32
            && self.allow_preparation
            && self.collect_columns
            && let Some((last, prefix)) = run.glyphs.split_last()
            && last.drawable
            && last.advance[0] > 0.
            && last.advance[1] == 0.
            && last.offset == [0., 0.]
        {
            let start = prefix
                .iter()
                .fold((bounds.x + offset.x) * scale, |x, g| x + g.advance[0]);
            let pixels = |x: f32| x * (1. / scale) * dpi;
            // Kerning can change the advance of the first glyph in a
            // repeated pair. A third occurrence would use that pair advance
            // again, not the unpaired advance of the terminal glyph.
            let repeat = prefix
                .last()
                .filter(|prev| {
                    prev.font == last.font
                        && prev.id == last.id
                        && prev.drawable
                        && prev.offset == [0., 0.]
                        && prev.advance[1] == 0.
                        && prev.advance[0] > 0.
                        && prev.advance[0] != last.advance[0]
                })
                .map(|prev| pixels(start + prev.advance[0]));
            self.columns.push(ColumnHint {
                font: last.font,
                glyph: last.id,
                start: pixels(start),
                end: pixels(start + last.advance[0]),
                repeat,
            });
        }
        if *self.pending > 0
            || self.quads.len() == start
            || self.quads.len() - start > 64
            || run
                .glyphs
                .iter()
                .any(|g| g.offset[1] != 0. || g.advance[1] != 0.)
        {
            return true;
        }
        let snapped = snap(run.baseline);
        if snapped.abs() >= 1_000_000. {
            return true;
        }
        if self.scroll_lines.is_empty() {
            self.scroll_lines.resize_with(SCROLL_LINES, || None);
        }
        let mut quads = self.scroll_lines[slot]
            .take()
            .map(|old| old.quads)
            .unwrap_or_default();
        quads.clear();
        quads.extend_from_slice(&self.quads[start..]);
        self.scroll_lines[slot] = Some(ScrollLine {
            source: Rc::downgrade(label),
            revision: self.texture.revision.clone(),
            regions,
            dpi,
            x: bounds.x,
            baseline: run.baseline,
            snapped,
            clip,
            clipped: self.clipped,
            quads,
        });
        true
    }

    /// Use spare atlas work only when the same gap was observed on several
    /// lines and a new column has already been requested in this batch.
    pub(crate) fn prime_columns(&mut self, text: &TextSystem) {
        if self.columns.len() < 4
            || *self.pending == 0
            || *self.remaining < 16
            || self.size * self.scale > 40.
            || self.texture.needs_reclaim
            || !self.texture.regions[REGION_COUNT - 1].slots.is_empty()
        {
            return;
        }
        let mut budget = 20.min(self.remaining.saturating_sub(16));
        for &ColumnHint {
            font,
            glyph,
            start: x,
            end,
            repeat,
        } in &self.columns
        {
            // Some pairs are kerned. Use nearby pen positions for admission
            // only. The atlas key still uses the exact observed phase.
            let near = |p: f32| (p - x).abs() <= (end - x) * 0.25;
            let adjacent = self
                .columns
                .iter()
                .filter(|col| col.font == font && near(col.end));
            if adjacent.take(3).count() < 3 {
                continue;
            }
            let Some(page) = self
                .pages
                .iter_mut()
                .find(|p| p.font == font && p.size == self.size && p.scale == self.scale)
            else {
                continue;
            };
            let candidates = self
                .columns
                .iter()
                .filter(|col| col.font == font && (near(col.end) || near(col.start)))
                .map(|col| (col.glyph, end));
            for (id, position) in repeat.map(|p| (glyph, p)).into_iter().chain(candidates) {
                if budget == 0 {
                    return;
                }
                let Some(index) = mask_slot(id, position, 0.) else {
                    continue;
                };
                if page.tile(index).is_none()
                    && page.schedule(text, self.texture, index, id, mask_phase(index))
                {
                    *self.remaining -= 1;
                    *self.pending += 1;
                    budget -= 1;
                }
            }
        }
    }

    fn outline_spans(
        &mut self,
        batch: &OutlineBatch<'_>,
        text: &TextSystem,
    ) -> Option<Vec<OutlineSpan>> {
        // The label's scissor clips the draw. Keep native runs intact and
        // combine only adjacent completed mask runs to preserve paint order.
        let edges = [
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::INFINITY,
        ];
        let mut spans = Vec::new();
        let mut covered = 0;
        for (index, run) in batch.runs.iter().enumerate() {
            let start = self.quads.len();
            if batch.glyphs[run.glyphs.clone()]
                .iter()
                .all(|glyph| self.append(run.font, glyph.glyph_id, [glyph.x, glyph.y], edges, text))
            {
                continue;
            }
            if !batch.allow_partial {
                return None;
            }
            self.quads.truncate(start);
            if start > covered {
                spans.push(OutlineSpan::Mask(start - covered));
                covered = start;
            }
            spans.push(OutlineSpan::Native(index));
        }
        if !spans.is_empty() {
            if self.quads.is_empty() {
                return None;
            }
            if self.quads.len() > covered {
                spans.push(OutlineSpan::Mask(self.quads.len() - covered));
            }
        }
        Some(spans)
    }

    pub(crate) fn append(
        &mut self,
        font: FontId,
        glyph: u16,
        origin: [f32; 2],
        edge: [f32; 4],
        text: &TextSystem,
    ) -> bool {
        let page_index = self
            .page
            .filter(|&page| self.pages[page].font == font)
            .or_else(|| {
                self.pages.iter().position(|page| {
                    page.font == font && page.size == self.size && page.scale == self.scale
                })
            });
        self.page = page_index;
        let [x, y] = origin.map(|position| position * self.scale);
        let Some(index) = mask_slot(glyph, x, y) else {
            return false;
        };
        let outside = |[left, top, right, bottom]: [f32; 4]| {
            right <= edge[0] || bottom <= edge[1] || left >= edge[2] || top >= edge[3]
        };
        let tile = if let Some(tile) = page_index.and_then(|page| self.pages[page].tile(index)) {
            tile
        } else {
            if self.empty_glyph == Some((font, glyph)) {
                return true;
            }
            let Some(outline) = text.outline_glyph(font, glyph) else {
                return false;
            };
            if outline.bounds.is_none() {
                self.empty_glyph = Some((font, glyph));
                return true;
            }
            let phase = mask_phase(index);
            let Some(extent) = outline
                .atlas_extents(crate::text::atlas_size_range(self.size, self.scale))
                .map(|bounds| mask_extent(bounds, phase))
            else {
                return false;
            };
            // A hidden glyph neither requires a tile nor consumes a slot in
            // the per-frame preparation budget for visible glyphs.
            if outside(placed_edges(extent, x, y)) {
                self.clipped = true;
                return true;
            }
            if !self.allow_preparation || *self.remaining == 0 {
                return false;
            }
            let page = if let Some(index) = page_index {
                &mut self.pages[index]
            } else {
                let Some(page) = page(self.pages, font, self.size, self.scale, || true) else {
                    return false;
                };
                self.page = Some(page.index);
                page
            };
            if !page.schedule_extent(self.texture, index, glyph, phase, extent) {
                return false;
            }
            *self.pending += 1;
            *self.remaining -= 1;
            let Some(tile) = page.tile(index) else {
                return false;
            };
            tile
        };
        let mut edges = placed_edges(tile.extent, x, y);
        let mut uv = tile.uv;
        if edges[0] < edge[0] || edges[1] < edge[1] || edges[2] > edge[2] || edges[3] > edge[3] {
            let clipped = [
                edges[0].max(edge[0]),
                edges[1].max(edge[1]),
                edges[2].min(edge[2]),
                edges[3].min(edge[3]),
            ];
            if clipped[0] >= clipped[2] || clipped[1] >= clipped[3] {
                self.clipped = true;
                return true;
            }
            let dy = if uv[3] > uv[1] { 1.0 } else { -1.0 };
            for (i, (value, sign)) in uv.iter_mut().zip([1.0, dy, 1.0, dy]).enumerate() {
                *value += (clipped[i] - edges[i]) * sign / SIDE as f32;
            }
            edges = clipped;
            self.clipped = true;
        }
        if !tile.ready && !self.allow_preparation {
            return false;
        }
        self.used |= 1 << tile.region;
        self.quads.push(quad(edges, uv, self.inverse));
        true
    }

    pub(crate) fn finish(self) -> (ImageId, Vec<Quad>) {
        self.texture.touch(self.used);
        (self.texture.image, self.quads)
    }
}

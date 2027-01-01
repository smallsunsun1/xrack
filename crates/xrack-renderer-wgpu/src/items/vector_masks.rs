use crate::{
    Renderer, color, pixel_aligned,
    retained_layers::{LayerStats, Raster, device_bounds},
    vector::{Geometry, GeometryKey, Source},
};
use std::collections::{HashMap, HashSet, hash_map::RandomState};
use xrack_layout::{LayoutNode, Rect};
use xrack_painter::{
    Canvas, Color, DrawCommand, GlyphDrawCommands, ImageFlags, Paint, Path, Quad,
    renderer::WGPURenderer,
};
use xrack_runtime::{Brush, Node};

const MAX_CANDIDATES: usize = 128;
const MAX_CAPTURES_PER_FRAME: usize = 4;
const MAX_EDGE_PX: f32 = 256.0;
// Keep the worst-case coverage memory of 24 maximum-size RGBA masks.
const MASK_BUDGET_BYTES: u64 = 6 * 1024 * 1024;
const MAX_MASK_TEXTURES: usize = MAX_CANDIDATES * 2;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    geometry: GeometryKey,
    scale: u32,
    alpha: [u32; 2],
    device_pixel_coverage: bool,
}

#[derive(Clone, Copy)]
enum Plane {
    Fill,
    Stroke,
}

impl Plane {
    fn index(self) -> usize {
        match self {
            Self::Fill => 0,
            Self::Stroke => 1,
        }
    }
}

struct Entry {
    source: Source,
    rasters: [Option<Raster>; 2],
    used: bool,
}

#[derive(Clone, Copy)]
enum MaskPaint<'a> {
    Solid(Color),
    Gradient { brush: &'a Brush, alpha: f32 },
}

impl MaskPaint<'_> {
    fn alpha(self) -> f32 {
        match self {
            Self::Solid(tint) => tint.a,
            Self::Gradient { alpha, .. } => alpha,
        }
    }
}

/// Pixel-aligned vector paths can share their coverage across colors and
/// across instances when source alpha is uniform. Keep the fill and stroke
/// separate so they composite in the same order as direct draws.
#[derive(Default)]
pub(crate) struct Masks {
    hash: RandomState,
    entries: HashMap<Key, Entry>,
    seen: HashSet<Key>,
    previous: HashSet<Key>,
    saw_previous_candidate: bool,
    require_previous_candidate: bool,
    captures: usize,
    textures: usize,
    bytes: u64,
    disabled: bool,
    pub(crate) opacity_passthrough: bool,
    pub(crate) stats: LayerStats,
}

impl Masks {
    pub(crate) fn begin_frame(&mut self) {
        // Several copies in one frame can be a morphing set of icons. When a
        // whole batch of candidates changed, wait for a stable shape before
        // spending a capture on it. Hits on existing masks bypass this check.
        self.require_previous_candidate =
            self.seen.len() >= MAX_CAPTURES_PER_FRAME * 2 && !self.saw_previous_candidate;
        self.saw_previous_candidate = false;
        std::mem::swap(&mut self.seen, &mut self.previous);
        self.seen.clear();
        self.captures = 0;
        for entry in self.entries.values_mut() {
            entry.used = false;
        }
    }

    pub(crate) fn finish_frame(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        self.entries.retain(|_, entry| {
            if entry.used {
                return true;
            }
            for raster in entry.rasters.iter().flatten() {
                canvas.delete_image(raster.image);
                self.bytes -= raster.bytes;
                self.textures -= 1;
            }
            false
        });
    }

    pub(crate) fn clear(&mut self, canvas: &mut Canvas<WGPURenderer>) {
        for entry in self.entries.drain().map(|(_, entry)| entry) {
            for raster in entry.rasters.into_iter().flatten() {
                canvas.delete_image(raster.image);
            }
        }
        self.reset_canvas();
    }

    pub(crate) fn reset_canvas(&mut self) {
        self.entries.clear();
        self.seen.clear();
        self.previous.clear();
        self.saw_previous_candidate = false;
        self.require_previous_candidate = false;
        self.bytes = 0;
        self.textures = 0;
    }

    pub(crate) fn resident_bytes(&self) -> u64 {
        self.bytes
    }

    fn can_capture(&self, local: Rect, scale: f32, missing: usize) -> bool {
        let physical = device_bounds(local, scale);
        let bytes = physical.width as u64 * physical.height as u64 * 4;
        self.captures + missing <= MAX_CAPTURES_PER_FRAME
            && self.textures + missing <= MAX_MASK_TEXTURES
            && self.bytes + bytes * missing as u64 <= MASK_BUDGET_BYTES
    }

    fn repeated(&mut self, key: Key) -> bool {
        let repeated_from_previous = self.previous.contains(&key);
        self.saw_previous_candidate |= repeated_from_previous;
        let repeated_this_frame = if self.seen.len() < MAX_CANDIDATES {
            !self.seen.insert(key)
        } else {
            self.seen.contains(&key)
        };
        repeated_from_previous || (!self.require_previous_candidate && repeated_this_frame)
    }
}

impl Renderer {
    /// Turn off coverage reuse to compare against direct vector drawing.
    #[doc(hidden)]
    pub fn set_vector_mask_cache_enabled(&mut self, enabled: bool) {
        if self.retained_layers.vectors.disabled == enabled {
            self.retained_layers.vectors.clear(&mut self.canvas);
            self.retained_layers.vectors.disabled = !enabled;
        }
    }

    #[doc(hidden)]
    pub fn vector_mask_stats(&self) -> LayerStats {
        self.retained_layers.vectors.stats
    }

    pub(crate) fn paint_vector(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        scale: f32,
    ) -> Result<(), String> {
        let Some(geometry) = Geometry::for_node(node) else {
            return Ok(());
        };
        if !self.paint_vector_masks(&geometry, layout, scale)? {
            self.retained_layers.vectors.stats.direct += 1;
            let source_target = self.canvas_source_target();
            self.vector_paths
                .draw(&mut self.canvas, &geometry, layout.bounds, source_target)?;
        }
        Ok(())
    }

    fn paint_vector_masks(
        &mut self,
        geometry: &Geometry<'_>,
        layout: &LayoutNode,
        scale: f32,
    ) -> Result<bool, String> {
        let bounds = layout.bounds;
        if self.vector_paths.disabled
            || self.retained_layers.vectors.disabled
            || self.retained_layers.vectors.opacity_passthrough
            // A fractional Canvas clip and its path require a joint
            // coverage calculation. Clipping an independent mask loses it.
            || self.canvas.has_device_outline_clip()
            || geometry.has_custom_paint()
            || geometry.node.boolean("__canvas-no-antialias", false)
            || !geometry.warrants_mask()
            || !self.can_retain_layer(scale)
            || layout.has_ancestor_clip_chain()
            || !mask_bounds(bounds, scale)
            || !pixel_aligned(bounds.intersect(layout.clip), scale)
            || (geometry.node.boolean("__canvas-path", false)
                && crate::vector::canvas_path_extent(geometry.node, bounds)
                    .is_none_or(|ink| ink.intersect(bounds) != ink))
        {
            return Ok(false);
        }
        let node = geometry.node;
        let Some(fill) = mask_paint(node, "fill") else {
            return Ok(false);
        };
        let stroke = if geometry.stroke > 0.0 {
            let Some(stroke) = mask_paint(node, "stroke") else {
                return Ok(false);
            };
            stroke
        } else {
            None
        };
        if fill.is_none() && stroke.is_none() {
            return Ok(false);
        }

        let local = Rect::new(0.0, 0.0, bounds.width, bounds.height);
        let cache = &mut self.retained_layers.vectors;
        let key = Key {
            geometry: geometry.key(&cache.hash, local),
            scale: scale.to_bits(),
            alpha: [fill, stroke].map(|paint| paint.map_or(0, |paint| paint.alpha().to_bits())),
            device_pixel_coverage: self.canvas.device_pixel_coverage(),
        };
        let cached = if let Some(entry) = cache.entries.get_mut(&key) {
            if !entry.source.matches(geometry) {
                return Ok(false);
            }
            entry.used = true;
            entry.rasters
        } else {
            if !cache.repeated(key) {
                return Ok(false);
            }
            [None; 2]
        };
        let mut draw = [cached[0].zip(fill), cached[1].zip(stroke)];
        let reused = usize::from(draw[0].is_some()) + usize::from(draw[1].is_some());
        let missing = usize::from(fill.is_some()) + usize::from(stroke.is_some()) - reused;
        if missing != 0 {
            if !cache.can_capture(local, scale, missing) {
                return Ok(false);
            }
            // Both coverage planes use the same mapped path and flattened contours.
            let Some(path) = self.vector_paths.build(geometry, local)? else {
                return Ok(false);
            };
            for (plane, paint) in [(Plane::Fill, fill), (Plane::Stroke, stroke)] {
                let slot = &mut draw[plane.index()];
                let Some(paint) = paint.filter(|_| slot.is_none()) else {
                    continue;
                };
                let Some(raster) = self.capture_vector_mask(key, geometry, local, plane, &path)?
                else {
                    return Ok(false);
                };
                *slot = Some((raster, paint));
            }
        }
        self.retained_layers.vectors.stats.reused += reused as u64;
        let mut rect = Path::new();
        rect.rect(bounds.x, bounds.y, bounds.width, bounds.height);
        for (raster, paint) in draw.into_iter().flatten() {
            match paint {
                MaskPaint::Solid(mut tint) => {
                    // The raster already includes the source alpha.
                    tint.a = 1.0;
                    let mut paint = Paint::image_tint(
                        raster.image,
                        bounds.x,
                        bounds.y,
                        bounds.width,
                        bounds.height,
                        0.0,
                        tint,
                    );
                    paint.set_anti_alias(false);
                    self.canvas.fill_path(&rect, &paint);
                }
                MaskPaint::Gradient { brush, .. } => {
                    paint_gradient_mask(&mut self.canvas, raster, bounds, brush);
                }
            }
        }
        Ok(true)
    }

    fn capture_vector_mask(
        &mut self,
        key: Key,
        geometry: &Geometry<'_>,
        bounds: Rect,
        plane: Plane,
        path: &Path,
    ) -> Result<Option<Raster>, String> {
        let cache = &mut self.retained_layers.vectors;
        cache.captures += 1;
        let scale = f32::from_bits(key.scale);
        let alpha = f32::from_bits(key.alpha[plane.index()]);
        // A white coverage mask samples identically from either linear format.
        // Match a BGRA window so the capture can share the window's pipelines.
        let format = match self.inline_target.as_ref().map(wgpu::Texture::format) {
            Some(wgpu::TextureFormat::Bgra8Unorm) => wgpu::TextureFormat::Bgra8Unorm,
            _ => wgpu::TextureFormat::Rgba8Unorm,
        };
        let Some(raster) =
            self.capture_layer(bounds, scale, format, ImageFlags::NEAREST, |renderer| {
                let previous = renderer
                    .canvas
                    .set_device_pixel_coverage(key.device_pixel_coverage);
                let mut paint = Paint::color(Color::rgbaf(1.0, 1.0, 1.0, alpha));
                match plane {
                    Plane::Fill => renderer.canvas.fill_path(path, &paint),
                    Plane::Stroke => {
                        paint.set_line_width(geometry.stroke);
                        renderer.canvas.stroke_path(path, &paint);
                    }
                }
                renderer.canvas.set_device_pixel_coverage(previous);
                Ok(())
            })?
        else {
            return Ok(None);
        };
        let cache = &mut self.retained_layers.vectors;
        let entry = cache.entries.entry(key).or_insert_with(|| Entry {
            source: geometry.source(),
            rasters: [None, None],
            used: true,
        });
        entry.rasters[plane.index()] = Some(raster);
        cache.bytes += raster.bytes;
        cache.textures += 1;
        cache.stats.rasterized += 1;
        Ok(Some(raster))
    }
}

fn mask_bounds(bounds: Rect, scale: f32) -> bool {
    pixel_aligned(bounds, scale)
        && [bounds.width, bounds.height].into_iter().all(|size| {
            let pixels = size * scale;
            pixels > 0.0 && pixels <= MAX_EDGE_PX
        })
}

fn mask_paint<'a>(node: &'a Node, property: &str) -> Option<Option<MaskPaint<'a>>> {
    match node.properties.get(property) {
        Some(
            xrack_runtime::PropertyRef::Color(tint)
            | xrack_runtime::PropertyRef::Brush(&Brush::Solid(tint)),
        ) => {
            let tint = color(tint);
            Some((tint.a > 0.0).then_some(MaskPaint::Solid(tint)))
        }
        Some(xrack_runtime::PropertyRef::Brush(
            brush @ (Brush::Linear { stops, .. } | Brush::Radial { stops }),
        )) => {
            let alpha = color(stops.first()?.color).a;
            // An overlap's accumulated coverage varies with its source alpha.
            // A varying-alpha gradient cannot use the same coverage at each pixel.
            stops
                .iter()
                .all(|stop| color(stop.color).a == alpha)
                .then_some((alpha > 0.0).then_some(MaskPaint::Gradient { brush, alpha }))
        }
        _ => Some(None),
    }
}

fn paint_gradient_mask(
    canvas: &mut Canvas<WGPURenderer>,
    raster: Raster,
    bounds: Rect,
    brush: &Brush,
) {
    let paint = crate::paint_brush_with(brush, bounds, |value| {
        let mut tint = color(value);
        tint.a = 1.0;
        tint
    });
    // the painter's alpha-mask shader multiplies the current paint by the red
    // channel of a separate texture. The retained white raster is premultiplied.
    let commands = GlyphDrawCommands {
        alpha_glyphs: vec![DrawCommand {
            image_id: raster.image,
            quads: vec![Quad {
                x0: bounds.x,
                y0: bounds.y,
                x1: bounds.x + bounds.width,
                y1: bounds.y + bounds.height,
                s0: 0.0,
                t0: 0.0,
                s1: 1.0,
                t1: 1.0,
            }],
        }],
        color_glyphs: Vec::new(),
    };
    canvas.draw_glyph_commands(commands, &paint);
}

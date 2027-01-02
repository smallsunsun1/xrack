//! Feed eligible local commands into the parent display list in source
//! order. A command that needs the local canvas ends just the current run.
use super::*;
use std::cell::OnceCell;
use xrack_painter::renderer::IndexedMesh;
use xrack_runtime::PaintPart;

/// One observation is not enough to justify a buffer. In particular a
/// series that changes every frame should keep using streamed rectangles.
#[derive(Default)]
struct FillPreparation {
    eligible: OnceCell<bool>,
    packed: OnceCell<Option<FillRun>>,
}

fn plain_fill(command: &CustomItemDrawing, size: Rect) -> bool {
    let CustomItemDrawing::Fill { bounds, color } = command else {
        return false;
    };
    let r = local(*bounds);
    color.0 & 255 == 255 && usable_rect(r) && crate::pixel_aligned(r, 1.) && r.intersect(size) == r
}

impl FillPreparation {
    fn accepts(&self, part: &PaintPart, area: Rect) -> bool {
        *self.eligible.get_or_init(|| {
            part.commands()
                .drawings()
                .iter()
                .all(|d| plain_fill(d, area))
        })
    }
}

fn cached_run(part: &PaintPart) -> Option<&FillRun> {
    part.cached::<FillPreparation>()?.packed.get()?.as_ref()
}

struct FillRun {
    mesh: IndexedMesh,
    count: usize,
}

impl FillRun {
    // Only immutable, integral opaque fills. An arbitrary clip, a fractional
    // transform or a different target always keeps the regular painter path.
    fn pack(commands: &PaintNode) -> Option<Self> {
        let count = commands.len();
        let mut vertices = Vec::with_capacity(count * 4);
        let mut indices = Vec::with_capacity(count * 6);
        for command in commands.drawings() {
            let CustomItemDrawing::Fill {
                bounds,
                color: tint,
            } = command
            else {
                return None;
            };
            let rect = local(*bounds);
            let base = vertices.len() as u32;
            let x = rect.x;
            let y = rect.y;
            let r = x + rect.width;
            let b = y + rect.height;
            let tint = color(*tint);
            vertices.extend([[x, y], [r, y], [x, b], [r, b]].map(|pos| (pos, [0.; 2], tint)));
            indices.extend([base, base + 1, base + 2, base + 2, base + 1, base + 3]);
        }
        Some(Self {
            mesh: IndexedMesh::new(vertices.into_iter(), std::sync::Arc::new(indices))?,
            count,
        })
    }
}

impl Renderer {
    /// Only a certified rectangle-only recording can be replayed through a
    /// smaller screen scissor. All other commands keep group-wide damage.
    pub(crate) fn clippable_parts(parts: &xrack_runtime::PaintPartList, bounds: Rect) -> bool {
        let area = Rect::new(0., 0., bounds.width, bounds.height);
        parts.parts().iter().all(|part| {
            if let Some(prepared) = part.cached::<FillPreparation>() {
                return prepared.accepts(part, area);
            }
            part.commands().len() <= 16
                && part
                    .commands()
                    .drawings()
                    .iter()
                    .all(|d| plain_fill(d, area))
        })
    }

    /// A first visit still uses the ordinary list. Only an unchanged run
    /// can have passed the earlier damage check with a large command count.
    pub(super) fn prepare_part_replay(
        &mut self,
        parts: &xrack_runtime::PaintPartList,
        bounds: Rect,
    ) -> bool {
        if !self.subtree_geometry || self.rectangle_batches.disabled {
            return false;
        }
        for part in parts.parts() {
            if (64..=4096).contains(&part.commands().len()) {
                if self.prepare_fills(part, bounds).is_none() {
                    return false;
                }
            }
        }
        Self::clippable_parts(parts, bounds)
    }

    fn prepare_fills<'p>(&mut self, part: &'p PaintPart, bounds: Rect) -> Option<&'p FillRun> {
        let local = Rect::new(0., 0., bounds.width, bounds.height);
        let mut cold = false;
        let cache = part.prepared(|| {
            cold = true;
            FillPreparation::default()
        })?;
        if cold || !cache.accepts(part, local) {
            return None;
        }
        let mut packed = false;
        let run = cache
            .packed
            .get_or_init(|| {
                packed = true;
                FillRun::pack(part.commands())
            })
            .as_ref()?;
        if packed {
            self.paint_node_stats.packed_fills += run.count as u64;
        }
        Some(run)
    }

    pub(super) fn replay_part_regions(
        &mut self,
        parts: &xrack_runtime::PaintPartList,
        regions: &crate::DamageRegions,
        bounds: Rect,
        scale: f32,
    ) {
        for region in regions.rectangles() {
            let clip =
                crate::retained_layers::logical_bounds(region.as_rect(), scale).intersect(bounds);
            if !usable_rect(clip) {
                continue;
            }
            self.canvas.save();
            self.canvas
                .intersect_scissor(clip.x, clip.y, clip.width, clip.height);
            self.canvas.translate(bounds.x, bounds.y);
            let clip = Rect::new(
                clip.x - bounds.x,
                clip.y - bounds.y,
                clip.width,
                clip.height,
            );
            for part in parts.parts() {
                if let Some(run) = cached_run(part) {
                    self.draw_part_mesh(run);
                    self.paint_node_stats.retained_fills += run.count as u64;
                } else {
                    for cmd in part.commands().drawings() {
                        if let CustomItemDrawing::Fill {
                            bounds: area,
                            color,
                        } = cmd
                            && let Some(rect) =
                                rectangle::Solid::from_rect(local(*area), clip, *color, scale)
                        {
                            rect.draw(&mut self.canvas);
                        }
                    }
                }
            }
            self.canvas.restore();
        }
    }

    fn draw_part_mesh(&mut self, run: &FillRun) {
        let white = color(Color(0xffffffff));
        self.canvas
            .draw_indexed_mesh(&run.mesh, run.count * 6, None, white, white, None);
    }

    pub(super) fn collect_part(
        &mut self,
        part: &PaintPart,
        bounds: Rect,
        clip: Rect,
        scale: f32,
        display: &mut crate::DisplayList<'_>,
    ) -> Result<bool, String> {
        if !self.subtree_geometry
            || !(64..=4096).contains(&part.commands().len())
            || clip != bounds
            || self.using_capture_canvas()
            || self.retained_layers.vectors.opacity_passthrough
            || !matches!(scale, 1. | 2.)
            || !has_pixel_aligned_scale(canvas_transform(&self.canvas), scale)
        {
            return Ok(false);
        }
        let warm = cached_run(part).is_some();
        let Some(run) = self.prepare_fills(part, bounds) else {
            return Ok(false);
        };
        display.submit(self)?;
        self.canvas.save();
        self.canvas.translate(bounds.x, bounds.y);
        self.draw_part_mesh(run);
        self.canvas.restore();
        if warm {
            self.paint_node_stats.retained_fills += run.count as u64;
        }
        Ok(true)
    }

    pub(super) fn collect_commands(
        &mut self,
        paint: &PaintNode,
        bounds: Rect,
        clip: Rect,
        scale: f32,
        display: &mut crate::DisplayList<'_>,
    ) -> Result<(), String> {
        let square = |command: &CustomItemDrawing| {
            let CustomItemDrawing::Fill {
                bounds: area,
                color: tint,
            } = command
            else {
                return None;
            };
            rectangle::Solid::from_rect(
                Rect::new(
                    bounds.x + area.x,
                    bounds.y + area.y,
                    area.width,
                    area.height,
                ),
                clip,
                *tint,
                scale,
            )
        };
        // Avoid expanding long plot runs into full display primitives just
        // because a sibling is a label. Stop at the first coverage or order
        // barrier. The ordinary loop must see that command at its old index.
        let commands = paint.drawings();
        let mut consumed = 0;
        if commands.len() >= 64
            && self.display_batching
            && !self.retained_layers.vectors.opacity_passthrough
            && commands[..8]
                .iter()
                .all(|d| matches!(d, CustomItemDrawing::Fill { .. }))
        {
            let mut run = Vec::with_capacity(commands.len().min(4096) + 8);
            run.extend(commands.iter().map_while(square));
            if run.len() >= 64 {
                consumed = run.len();
                self.paint_node_stats.collected_fills += consumed as u64;
                display.push(Primitive::SquareRun(run));
            }
        }
        let mut local_start = None;
        for (i, command) in commands.iter().enumerate().skip(consumed) {
            if let Some(solid) = square(command) {
                if let Some(first) = local_start.take() {
                    self.replay_segment(paint, first..i, bounds, clip, scale)?;
                }
                display.push(Primitive::Rectangle(solid));
                self.paint_node_stats.collected_fills += 1;
            } else if local_start.is_none() {
                display.submit(self)?;
                self.paint_node_stats.barrier_reasons.record(command);
                local_start = Some(i);
            }
        }
        if let Some(first) = local_start {
            self.replay_segment(paint, first..paint.len(), bounds, clip, scale)?;
        }
        Ok(())
    }

    fn replay_segment(
        &mut self,
        paint: &PaintNode,
        range: std::ops::Range<usize>,
        bounds: Rect,
        clip: Rect,
        scale: f32,
    ) -> Result<(), String> {
        self.paint_node_stats.local_barriers += 1;
        self.draw_placed_geometry(segment(paint, range), bounds, clip, scale)
    }
}

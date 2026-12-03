use lyon_tessellation::{
    FillRule,
    math::{Point, point},
    path::{Path, PathEvent, iterator::PathIterator, path::Builder},
};
use ttf_parser::OutlineBuilder;

use crate::scene3d::mesh::extrusion::{FilledOutline, fill_outline};

const MAX_OUTLINE_EDGES: usize = 24_000;

pub(super) struct Outlines {
    builder: Builder,
    edge_count: usize,
}

impl Outlines {
    pub(super) fn new() -> Self {
        Self {
            builder: Path::builder(),
            edge_count: 0,
        }
    }

    pub(super) fn add_glyph(
        &mut self,
        face: &ttf_parser::Face<'_>,
        glyph_id: ttf_parser::GlyphId,
        origin: [f32; 2],
        scale: f32,
        tolerance: f32,
    ) -> Option<()> {
        let mut glyph = GlyphPath {
            builder: Path::builder(),
            origin,
            scale,
            open: false,
        };
        if face.outline_glyph(glyph_id, &mut glyph).is_none() {
            return Some(());
        }
        glyph.close();
        let glyph = glyph.builder.build();
        let mut contours: Vec<Vec<Point>> = Vec::new();
        let mut area = 0.0;
        for event in glyph.iter().flattened(tolerance) {
            match event {
                PathEvent::Begin { at } => contours.push(vec![at]),
                PathEvent::Line { from, to } => {
                    let contour = contours.last_mut()?;
                    if from.distance_to(to) > 1e-7 {
                        self.edge_count += 1;
                        if self.edge_count > MAX_OUTLINE_EDGES {
                            return None;
                        }
                        area += from.x * to.y - from.y * to.x;
                        contour.push(to);
                    }
                }
                PathEvent::End { last, first, .. } => {
                    area += last.x * first.y - last.y * first.x;
                }
                _ => {}
            }
        }
        // TrueType and CFF outlines may use opposite exterior winding. Keep
        // glyph counters while giving overlaps between glyphs the same fill sign.
        for mut contour in contours.into_iter().filter(|points| points.len() >= 3) {
            if area < 0.0 {
                contour.reverse();
            }
            self.builder.begin(contour[0]);
            for point in contour[1..].iter().copied() {
                self.builder.line_to(point);
            }
            self.builder.end(true);
        }
        Some(())
    }

    pub(super) fn fill(self) -> Option<FilledOutline> {
        fill_outline(&self.builder.build(), FillRule::NonZero)
    }
}

struct GlyphPath {
    builder: Builder,
    origin: [f32; 2],
    scale: f32,
    open: bool,
}

impl GlyphPath {
    fn point(&self, x: f32, y: f32) -> Point {
        point(
            self.origin[0] + self.scale * x,
            self.origin[1] + self.scale * y,
        )
    }
}

impl OutlineBuilder for GlyphPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.builder.begin(self.point(x, y));
        self.open = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if self.open {
            self.builder.line_to(self.point(x, y));
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        if self.open {
            self.builder
                .quadratic_bezier_to(self.point(x1, y1), self.point(x, y));
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        if self.open {
            self.builder
                .cubic_bezier_to(self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        }
    }

    fn close(&mut self) {
        if self.open {
            self.builder.end(true);
            self.open = false;
        }
    }
}

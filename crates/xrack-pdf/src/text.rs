//! Unicode text and glyph locations in the coordinate system used for page rendering.

use std::ops::Range;
use std::sync::Arc;

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, RenderContent, SoftMask, interpret_page,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{BezPath, Point, Rect, Shape};

use crate::PdfPageBounds;

/// A range of UTF-8 bytes and its glyph bounds in top-left page coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfTextMatch {
    pub range: Range<usize>,
    pub bounds: Vec<PdfPageBounds>,
}

/// Text and its glyph geometry, in page drawing order.
#[derive(Clone, Default)]
pub struct PdfPageText(Arc<PageText>);

#[derive(Default)]
struct PageText {
    text: String,
    glyphs: Vec<(Range<usize>, PdfPageBounds)>,
    blocks: Vec<PdfPageBounds>,
}

const GLYPHS_PER_BLOCK: usize = 64;

fn union(a: PdfPageBounds, b: PdfPageBounds) -> PdfPageBounds {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    PdfPageBounds {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

impl PdfPageText {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn allocated_bytes(&self) -> usize {
        self.0.text.capacity()
            + self.0.glyphs.capacity() * std::mem::size_of::<(Range<usize>, PdfPageBounds)>()
            + self.0.blocks.capacity() * std::mem::size_of::<PdfPageBounds>()
    }

    pub fn text(&self) -> &str {
        &self.0.text
    }

    /// Return the glyph bounds intersecting a UTF-8 byte range.
    pub fn bounds(&self, range: Range<usize>) -> Vec<PdfPageBounds> {
        if range.is_empty() {
            return Vec::new();
        }
        let start = self
            .0
            .glyphs
            .partition_point(|(glyph, _)| glyph.end <= range.start);
        self.0.glyphs[start..]
            .iter()
            .take_while(|(glyph, _)| glyph.start < range.end)
            .map(|(_, bounds)| *bounds)
            .collect()
    }

    /// Return a byte offset for the nearest glyph's start or end.
    pub fn byte_at(&self, x: f64, y: f64) -> Option<usize> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let distance = |bounds: &PdfPageBounds| {
            let dx = x - x.clamp(bounds.x, bounds.x + bounds.width);
            let dy = y - y.clamp(bounds.y, bounds.y + bounds.height);
            dx * dx + dy * dy
        };
        let mut nearest = None;
        let mut best = f64::INFINITY;
        for (block, glyphs) in self
            .0
            .blocks
            .iter()
            .zip(self.0.glyphs.chunks(GLYPHS_PER_BLOCK))
        {
            if nearest.is_some() && distance(block) > best {
                continue;
            }
            for (range, bounds) in glyphs {
                let next = distance(bounds);
                if nearest.is_none() || next < best {
                    best = next;
                    nearest = Some((range, bounds));
                }
            }
        }
        let (range, bounds) = nearest?;
        Some(if x < bounds.x + bounds.width / 2.0 {
            range.start
        } else {
            range.end
        })
    }

    /// Match an exact, non-empty query in the decoded page text.
    pub fn find<'a>(&'a self, query: &'a str) -> impl Iterator<Item = PdfTextMatch> + 'a {
        let len = query.len();
        self.0
            .text
            .match_indices(query)
            .filter(move |_| len > 0)
            .map(move |(at, _)| {
                let range = at..at + len;
                PdfTextMatch {
                    bounds: self.bounds(range.clone()),
                    range,
                }
            })
    }
}

#[derive(Default)]
struct TextDevice {
    page: PageText,
    last_baseline: Option<f64>,
}

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn pop_clip(&mut self) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn pop_transparency_group(&mut self) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        if let Some(first) = run.glyphs().first() {
            let transform = props.transform * first.transform();
            let baseline = (transform * Point::ORIGIN).y;
            let height = ((transform * Point::new(0.0, 1000.0)).y - baseline).abs();
            if self
                .last_baseline
                .is_some_and(|previous| (previous - baseline).abs() > height.max(1.0) / 2.0)
            {
                self.page.text.push('\n');
            }
            self.last_baseline = Some(baseline);
        }
        for glyph in run.glyphs() {
            let start = self.page.text.len();
            match glyph.as_unicode() {
                Some(BfString::Char(c)) => self.page.text.push(c),
                Some(BfString::String(text)) => self.page.text.push_str(&text),
                None => self.page.text.push(char::REPLACEMENT_CHARACTER),
            }
            let (ink, advance) = match &**glyph {
                Glyph::Outline(outline) => {
                    let path = outline.outline();
                    (
                        (!path.is_empty()).then(|| path.bounding_box()),
                        outline.advance_width(),
                    )
                }
                Glyph::Type3(glyph) => (None, glyph.advance_width()),
            };
            // Whitespace and Type 3 glyphs have no outline in this device. Use
            // their advance cell so selections can still contain those glyphs.
            let rect = ink.unwrap_or_else(|| {
                Rect::new(0.0, -200.0, f64::from(advance.unwrap_or(500.0)), 800.0)
            });
            let rect = (props.transform * glyph.transform()).transform_rect_bbox(rect);
            let bounds = PdfPageBounds {
                x: rect.x0,
                y: rect.y0,
                width: rect.width(),
                height: rect.height(),
            };
            if rect.is_finite() {
                self.page.glyphs.push((start..self.page.text.len(), bounds));
            }
        }
    }
}

pub(super) fn extract(page: &Page<'_>, [width, height]: [f64; 2]) -> PdfPageText {
    let cache = InterpreterCache::new();
    let settings = hayro::hayro_interpret::InterpreterSettings {
        render_content: RenderContent::PAGE,
        ..Default::default()
    };
    let mut ctx = Context::new(
        page.initial_transform(true).to_kurbo(),
        Rect::new(0.0, 0.0, width, height),
        &cache,
        page.xref(),
        settings,
    );
    let mut device = TextDevice::default();
    interpret_page(page, &mut ctx, &mut device);
    device.page.blocks = device
        .page
        .glyphs
        .chunks(GLYPHS_PER_BLOCK)
        .filter_map(|glyphs| glyphs.iter().map(|(_, bounds)| *bounds).reduce(union))
        .collect();
    PdfPageText(Arc::new(device.page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_blocks_preserve_nearest_glyph_and_draw_order_ties() {
        let bounds = |x, y| PdfPageBounds {
            x,
            y,
            width: 4.0,
            height: 8.0,
        };
        let glyphs = (0..192)
            .map(|index| {
                let row = index / 32;
                let column = index % 32;
                (
                    index..index + 1,
                    bounds(f64::from(column as u32) * 6.0, f64::from(row as u32) * 12.0),
                )
            })
            .collect::<Vec<_>>();
        let blocks = glyphs
            .chunks(GLYPHS_PER_BLOCK)
            .filter_map(|glyphs| glyphs.iter().map(|(_, bounds)| *bounds).reduce(union))
            .collect();
        let text = PdfPageText(Arc::new(PageText {
            text: "x".repeat(glyphs.len()),
            glyphs,
            blocks,
        }));
        for (x, y) in [
            (-10.0_f64, -5.0_f64),
            (5.0, 4.0),
            (7.0, 14.0),
            (49.0, 36.0),
            (35.0, 400.0),
        ] {
            let reference = text
                .0
                .glyphs
                .iter()
                .min_by(|(_, a), (_, b)| {
                    let distance = |rect: &PdfPageBounds| {
                        let dx = x - x.clamp(rect.x, rect.x + rect.width);
                        let dy = y - y.clamp(rect.y, rect.y + rect.height);
                        dx * dx + dy * dy
                    };
                    distance(a).total_cmp(&distance(b))
                })
                .map(|(range, rect)| {
                    if x < rect.x + rect.width / 2.0 {
                        range.start
                    } else {
                        range.end
                    }
                });
            assert_eq!(text.byte_at(x, y), reference);
        }
    }
}

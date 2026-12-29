//! Inline styling for multiline editors. Layout, painting, hit testing and
//! selection must agree on the same shaped glyph advances.
use super::{
    Baseline, Canvas, Color, Paint, Point, Rect, TextStyle, TextSystem, VisualTextLine,
    WGPURenderer, fill_with_selection,
};
use std::ops::Range;
use xrack_runtime::{Node, StyledText};

pub(crate) use xrack_layout::editor_styles as content;

pub(crate) struct StyledEditor<'a> {
    pub system: &'a TextSystem,
    pub node: &'a Node,
    pub styles: &'a StyledText,
}

impl StyledEditor<'_> {
    /// Intersect runs and links, including unstyled gaps. For scrolled
    /// documents start directly at the first range that overlaps this line.
    fn segments(
        &self,
        line: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, TextStyle, bool)> + '_ {
        self.styles.spans(line).map(|(range, mut style, link)| {
            style.underline |= link.is_some();
            (range, style, link.is_some())
        })
    }

    fn paint(&self, style: TextStyle, tint: Color) -> Paint {
        let mut paint = self.system.paint_styled(self.node, tint, style);
        paint.set_text_baseline(Baseline::Top);
        paint
    }

    pub(super) fn advance(&self, line: Range<usize>) -> f32 {
        self.segments(line)
            .map(|(range, style, _)| {
                if let Some(image) = self.styles.inline_image_at(range.start) {
                    return image.width();
                }
                self.system.advance_painted(
                    &self.styles.text()[range],
                    &self.paint(style, Color::white()),
                )
            })
            .sum()
    }

    pub(super) fn shape(&self, line: Range<usize>) -> VisualTextLine {
        let text = &self.styles.text()[line.clone()];
        let base = self.system.paint_node(self.node, Color::white(), false);
        let direction = self.styles.paragraph_style_at(line.start).direction;
        let order = self
            .system
            .shape_visual_line(text, &base, false)
            .with_base_direction(text, direction);
        let mut glyphs = Vec::new();
        let mut fragments = self.fragments(&line, &order);
        fragments.sort_by(|a, b| a.x.total_cmp(&b.x));
        for fragment in fragments {
            if let Some(image) = self
                .styles
                .inline_image_at(line.start + fragment.range.start)
            {
                glyphs.push((fragment.range.start, image.width()));
                continue;
            }
            let part = &text[fragment.range.clone()];
            let paint = self.paint(fragment.style, Color::white());
            let metrics = self
                .system
                .context()
                .measure_text(0., 0., part, &paint)
                .unwrap_or_default();
            glyphs.extend(
                metrics
                    .glyphs
                    .into_iter()
                    .map(|glyph| (fragment.range.start + glyph.byte_index, glyph.advance_x)),
            );
        }
        VisualTextLine::new(text, glyphs).with_base_direction(text, direction)
    }

    /// One logical run may occupy disjoint visual intervals in a bidi line.
    pub(crate) fn fragments(&self, line: &Range<usize>, visual: &VisualTextLine) -> Vec<Fragment> {
        let cells = visual.graphemes();
        let mut result = Vec::new();
        for (range, style, link) in self.segments(line.clone()) {
            let mut i = cells.partition_point(|g| g.bytes.end <= range.start - line.start);
            let end = cells.partition_point(|g| g.bytes.start < range.end - line.start);
            while i < end {
                let first = i;
                i += 1;
                while i < end
                    && !visual.expanded_at(cells[i].bytes.start)
                    && !visual.expanded_at(cells[i - 1].bytes.start)
                    && cells[i].rtl == cells[i - 1].rtl
                    && (cells[i].leading - cells[i - 1].trailing).abs() < 0.01
                {
                    i += 1;
                }
                let last = &cells[i - 1];
                result.push(Fragment {
                    range: cells[first].bytes.start..last.bytes.end,
                    x: cells[first].leading.min(last.trailing),
                    width: (cells[first].leading - last.trailing).abs(),
                    style: style.clone(),
                    link,
                });
            }
        }
        result
    }

    pub(crate) fn draw(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        painter: &mut super::inline_images::InlinePainter<'_>,
        line: &Range<usize>,
        fragments: &[Fragment],
        ink: LineInk<'_>,
    ) -> Result<(), String> {
        let text = &self.styles.text()[line.clone()];
        for part in fragments {
            if let Some(image) = self.styles.inline_image_at(line.start + part.range.start) {
                let selected = ink
                    .selected
                    .iter()
                    .any(|span| span.start < part.x + part.width && span.end > part.x);
                painter.draw_image(
                    canvas,
                    image,
                    Point {
                        x: ink.origin.x + part.x,
                        y: ink.origin.y + ink.baseline.unwrap_or(image.height()),
                    },
                    selected.then_some(ink.selection_fill),
                )?;
                continue;
            }
            let tint = part
                .style
                .color
                .filter(|_| ink.enabled)
                .map(crate::color)
                .unwrap_or(if part.link && ink.enabled {
                    ink.link_tint
                } else {
                    ink.tint
                });
            let mut paint = self.paint(part.style.clone(), tint);
            let y = if let Some(baseline) = ink.baseline {
                paint.set_text_baseline(Baseline::Alphabetic);
                ink.origin.y + baseline + self.system.inline_font(self.node, &part.style).shift
            } else {
                ink.origin.y
            };
            fill_with_selection(
                canvas,
                ink.clip,
                ink.origin.x,
                &paint,
                ink.selected,
                ink.selection_color,
                |canvas, paint| {
                    self.system.fill_editor_run(
                        canvas,
                        ink.origin.x + part.x,
                        y,
                        &text[part.range.clone()],
                        paint,
                    )
                },
            )
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

pub(crate) struct Fragment {
    range: Range<usize>,
    x: f32,
    width: f32,
    style: TextStyle,
    link: bool,
}

impl Fragment {
    pub(crate) fn highlight(&self, x: f32, y: f32, height: f32) -> Option<(Rect, Color)> {
        Some((
            Rect::new(x + self.x, y, self.width, height),
            crate::color(self.style.background?),
        ))
    }
}
pub(crate) struct LineInk<'a> {
    pub selection_fill: Color,
    pub clip: Rect,
    pub origin: Point,
    pub baseline: Option<f32>,
    pub tint: Color,
    pub link_tint: Color,
    pub enabled: bool,
    pub selected: &'a [Range<f32>],
    pub selection_color: Option<Color>,
}

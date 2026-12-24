//! Inline styling for multiline editors. Layout, painting, hit testing and
//! selection must agree on the same shaped glyph advances.
use super::{
    Baseline, Canvas, Color, ErrorKind, Paint, Point, Rect, TextStyle, TextSystem, VisualTextLine,
    WGPURenderer, fill_with_selection,
};
use std::ops::Range;
use xrack_runtime::{Node, StyledText};

/// An asynchronous highlighter or an active IME can be one revision behind.
/// Never index the editor's current text with stale byte offsets.
pub(crate) fn content<'a>(node: &'a Node, text: &str) -> Option<&'a StyledText> {
    let style = node.styled_text("styled-content")?;
    (!node.is_password()
        && style.text() == text
        && (!style.runs().is_empty() || !style.links().is_empty()))
    .then_some(style)
}

pub(crate) struct StyledEditor<'a> {
    pub system: &'a TextSystem,
    pub node: &'a Node,
    pub styles: &'a StyledText,
}

impl StyledEditor<'_> {
    /// Intersect runs and links, including unstyled gaps. For scrolled
    /// documents start directly at the first range that overlaps this line.
    fn segments(&self, line: Range<usize>) -> impl Iterator<Item = (Range<usize>, TextStyle)> + '_ {
        let mut at = line.start;
        let runs = self.styles.runs();
        let links = self.styles.links();
        let mut r = runs.partition_point(|run| run.end <= at);
        let mut l = links.partition_point(|link| link.end <= at);
        std::iter::from_fn(move || {
            if at >= line.end {
                return None;
            }
            let mut to = line.end;
            let mut style = TextStyle::default();
            if let Some(run) = runs.get(r) {
                if run.start > at {
                    to = to.min(run.start);
                } else {
                    style = run.style;
                    to = to.min(run.end);
                }
            }
            if let Some(link) = links.get(l) {
                if link.start > at {
                    to = to.min(link.start);
                } else {
                    style.underline = true;
                    to = to.min(link.end);
                }
            }
            if runs.get(r).is_some_and(|run| run.end == to) {
                r += 1;
            }
            if links.get(l).is_some_and(|link| link.end == to) {
                l += 1;
            }
            let range = at..to;
            at = to;
            Some((range, style))
        })
    }

    fn paint(&self, style: TextStyle, tint: Color) -> Paint {
        let mut paint = self.system.paint_styled(self.node, tint, style);
        paint.set_text_baseline(Baseline::Top);
        paint
    }

    pub(super) fn advance(&self, line: Range<usize>) -> f32 {
        self.segments(line)
            .map(|(range, style)| {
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
        let order = self.system.shape_visual_line(text, &base, false);
        let mut glyphs = Vec::new();
        let mut fragments = self.fragments(&line, &order);
        fragments.sort_by(|a, b| a.x.total_cmp(&b.x));
        for fragment in fragments {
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
        VisualTextLine::new(text, glyphs)
    }

    /// One logical run may occupy disjoint visual intervals in a bidi line.
    fn fragments(&self, line: &Range<usize>, visual: &VisualTextLine) -> Vec<Fragment> {
        let cells = visual.graphemes();
        let mut result = Vec::new();
        for (range, style) in self.segments(line.clone()) {
            let mut i = cells.partition_point(|g| g.bytes.end <= range.start - line.start);
            let end = cells.partition_point(|g| g.bytes.start < range.end - line.start);
            while i < end {
                let first = i;
                i += 1;
                while i < end
                    && cells[i].rtl == cells[i - 1].rtl
                    && (cells[i].leading - cells[i - 1].trailing).abs() < 0.01
                {
                    i += 1;
                }
                let last = &cells[i - 1];
                result.push(Fragment {
                    range: cells[first].bytes.start..last.bytes.end,
                    x: cells[first].leading.min(last.trailing),
                    style,
                });
            }
        }
        result
    }

    pub(crate) fn draw(
        &self,
        canvas: &mut Canvas<WGPURenderer>,
        line: &Range<usize>,
        visual: &VisualTextLine,
        ink: LineInk<'_>,
    ) -> Result<(), ErrorKind> {
        let text = &self.styles.text()[line.clone()];
        for part in self.fragments(line, visual) {
            let tint = part
                .style
                .color
                .filter(|_| ink.enabled)
                .map(crate::color)
                .unwrap_or(ink.tint);
            let paint = self.paint(part.style, tint);
            fill_with_selection(
                canvas,
                ink.clip,
                ink.origin.x,
                &paint,
                ink.selected,
                ink.selection_color,
                |canvas, paint| {
                    self.system
                        .fill_text(
                            canvas,
                            ink.origin.x + part.x,
                            ink.origin.y,
                            &text[part.range.clone()],
                            paint,
                        )
                        .map(|_| ())
                },
            )?;
        }
        Ok(())
    }
}

struct Fragment {
    range: Range<usize>,
    x: f32,
    style: TextStyle,
}
pub(crate) struct LineInk<'a> {
    pub clip: Rect,
    pub origin: Point,
    pub tint: Color,
    pub enabled: bool,
    pub selected: &'a [Range<f32>],
    pub selection_color: Option<Color>,
}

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
    system: &'a TextSystem,
    node: &'a Node,
    styles: &'a StyledText,
    paints: std::cell::RefCell<Vec<(TextStyle, Paint)>>,
}

impl<'a> StyledEditor<'a> {
    pub(crate) fn new(system: &'a TextSystem, node: &'a Node, styles: &'a StyledText) -> Self {
        Self {
            system,
            node,
            styles,
            paints: Default::default(),
        }
    }
    /// Intersect runs and links, including unstyled gaps. For scrolled
    /// documents start directly at the first range that overlaps this line.
    fn segments(
        &self,
        line: Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, TextStyle, bool)> + '_ {
        self.styles
            .spans(line)
            .map(|(range, style, link)| (range, style, link.is_some()))
    }

    fn paint(&self, style: TextStyle, tint: Color) -> Paint {
        // Resolve the small set of repeated styles once per editor pass.
        // Recolor a local paint so links and selected ink remain independent.
        if let Some((_, paint)) = self.paints.borrow().iter().find(|(s, _)| *s == style) {
            return paint.clone().with_color(tint);
        }
        let mut paint = self.system.paint_styled(self.node, tint, style.clone());
        paint.set_text_baseline(Baseline::Top);
        if self.paints.borrow().len() < 12 {
            self.paints.borrow_mut().push((style, paint.clone()));
        }
        paint
    }

    pub(super) fn advance(&self, line: Range<usize>) -> f32 {
        self.segments(line)
            .map(|(range, style, _)| {
                if let Some(image) = self.styles.inline_image_at(range.start) {
                    return image.advance();
                }
                self.system.context().horizontal_advance(
                    &style.transform.display(&self.styles.text()[range]),
                    &self.paint(style, Color::white()),
                    None,
                )
            })
            .sum()
    }

    pub(super) fn shape(&self, line: Range<usize>) -> VisualTextLine {
        let text = &self.styles.text()[line.clone()];
        let direction = self.styles.paragraph_style_at(line.start).direction;
        let mut glyphs = Vec::with_capacity(text.len().min(1024));
        let mut measure = |range: Range<usize>, style: TextStyle| {
            if let Some(image) = self.styles.inline_image_at(line.start + range.start) {
                glyphs.push((range.start, image.advance()));
                return;
            }
            let (display, source) = style.transform.shape_text(&text[range.clone()]);
            let paint = self.paint(style, Color::white());
            let first = glyphs.len();
            self.system
                .context()
                .horizontal_advance(&display, &paint, Some(&mut glyphs));
            for (at, _) in &mut glyphs[first..] {
                *at = range.start + source.get(*at).copied().unwrap_or(*at);
            }
        };
        if direction != Some(xrack_runtime::LayoutDirection::RightToLeft)
            && VisualTextLine::is_simple_ltr(text)
        {
            // There are no reordered fragments. Shape each styled run once
            // and leave grapheme geometry until this line is actually used.
            for (r, style, _) in self.segments(line.clone()) {
                measure(r.start - line.start..r.end - line.start, style);
            }
            return VisualTextLine::deferred(text, glyphs);
        }
        let base = self.system.paint_node(self.node, Color::white(), false);
        // Bidi needs the unstyled visual order before we shape each
        // styled fragment. Avoid retaining positioned copies of both.
        let mut order_glyphs = Vec::with_capacity(text.len().min(1024));
        self.system
            .context()
            .horizontal_advance(text, &base, Some(&mut order_glyphs));
        let order = VisualTextLine::new(text, order_glyphs).with_base_direction(text, direction);
        let mut fragments = self.fragments(&line, &order);
        fragments.sort_by(|a, b| a.x.total_cmp(&b.x));
        for fragment in fragments {
            measure(fragment.range, fragment.style);
        }
        VisualTextLine::deferred(text, glyphs).with_base_direction(text, direction)
    }

    /// One logical run may occupy disjoint visual intervals in a bidi line.
    pub(crate) fn fragments(&self, line: &Range<usize>, visual: &VisualTextLine) -> Vec<Fragment> {
        let mut result = Vec::new();
        for (range, style, link) in self.segments(line.clone()) {
            let local = range.start - line.start..range.end - line.start;
            for (range, visual) in visual.paint_runs(local) {
                result.push(Fragment {
                    range,
                    x: visual.start,
                    width: visual.end - visual.start,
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
                if image.float().is_some() {
                    continue;
                }
                let selected = ink
                    .selected
                    .iter()
                    .any(|span| span.start < part.x + part.width && span.end > part.x);
                painter.draw_image(
                    canvas,
                    image,
                    Point {
                        x: ink.origin.x + part.x,
                        y: ink.origin.y
                            + image.bottom(ink.baseline.unwrap_or(image.height()), ink.height),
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
            let display = part.style.transform.display(&text[part.range.clone()]);
            fill_with_selection(
                canvas,
                ink.clip,
                ink.origin.x,
                &paint,
                ink.selected,
                ink.selection_color,
                |canvas, paint| {
                    self.system
                        .fill_editor_run(canvas, ink.origin.x + part.x, y, &display, paint)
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
    pub height: f32,
    pub tint: Color,
    pub link_tint: Color,
    pub enabled: bool,
    pub selected: &'a [Range<f32>],
    pub selection_color: Option<Color>,
}

#[cfg(test)]
#[test]
fn word_cache_matches_editor_shaping_with_real_fonts() -> Result<(), String> {
    use xrack_layout::{EditorShapeCache, ListLayout};
    use xrack_runtime::{Length, TextWrap};

    let system = TextSystem::system()?;
    let mut node = Node::new("TextArea", None);
    node.set_property("font-size", Length(15.625).into());
    let mut cache = EditorShapeCache::word_shaped();
    for sample in [
        "Map for the <b>North station</b> · <a href='#gate'>gate 14</a>. Départ de l'hôtel, 7:35. ",
        "<span style='letter-spacing:0.15px;word-spacing:2px'>Read or review this line</span> and <b>carry</b> on. ",
        "An office in the café near 北京 — e\u{301}, 👩‍💻 — <i>finishing</i> the list. ",
        "A mixed paragraph <i>مصباح</i> with 附件, a 17% share and a long word like acknowledgement. ",
    ] {
        let html = format!("<p>Details</p><p>{}</p>", sample.repeat(4));
        let initial = StyledText::from_html(&html).unwrap();
        let shifted = initial.with_typed_text(2..2, " more ", None).unwrap();
        for doc in [&initial, &shifted] {
            let styled = StyledEditor::new(&system, &node, doc);
            let lists = ListLayout::default();
            let layout = |cache: &mut EditorShapeCache, width| {
                cache.layout(
                    doc,
                    Rect::new(0., 0., width, 200.),
                    21.875,
                    TextWrap::WordWrap,
                    &lists,
                    |r| styled.advance(r),
                    |r| styled.shape(r),
                    |s| system.inline_line(&node, s),
                )
            };
            let at = doc.text().find('\n').unwrap() + 1;
            let boundary =
                styled.advance(at..at + doc.text()[at..].match_indices(' ').nth(4).unwrap().0);
            for w in [
                401.,
                212.5,
                90.,
                345.875,
                boundary,
                boundary.next_up(),
                boundary.next_down(),
                75.,
                517.,
                151.25,
                300.,
                401.,
            ] {
                let reused = layout(&mut cache, w);
                let direct = layout(&mut EditorShapeCache::default(), w);
                assert!(
                    reused == direct,
                    "different word or caret geometry at {w} in {sample}"
                );
            }
        }
    }
    Ok(())
}

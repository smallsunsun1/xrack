//! Reflow one verified paragraph without repartitioning the whole text or
//! revisiting every line's intrinsic metrics. Structural edits always use the
//! full layout path. Existing snapshots retain their original Arc storage.
use super::*;
use crate::TextAlignment;
use xrack_runtime::TextStyle;

impl EditorShapeCache {
    #[allow(clippy::too_many_arguments)]
    pub fn layout_aligned(
        &mut self,
        document: &StyledText,
        area: Rect,
        line_height: f32,
        wrap: TextWrap,
        lists: &ListLayout,
        alignment: TextAlignment,
        advance: impl Fn(Range<usize>) -> f32,
        shape: impl Fn(Range<usize>) -> VisualTextLine,
        mut font_metrics: impl FnMut(&TextStyle) -> InlineLineMetrics,
    ) -> TextAreaLayout {
        let local = self
            .placed
            .take()
            .filter(|(last, _)| *last == alignment)
            .and_then(|(_, last)| {
                self.reflow_local(
                    *last,
                    document,
                    area,
                    line_height,
                    wrap,
                    lists,
                    alignment,
                    &advance,
                    &shape,
                    &mut font_metrics,
                )
            });
        let layout = local.unwrap_or_else(|| {
            self.layout(
                document,
                area,
                line_height,
                wrap,
                lists,
                advance,
                shape,
                font_metrics,
            )
            .aligned_paragraphs(document.text(), Some(document), alignment, |_| {
                unreachable!("editor geometry includes every visual line")
            })
        });
        if self.geometry.is_some() {
            self.placed = Some((alignment, Box::new(layout.clone())));
        }
        layout
    }

    #[allow(clippy::too_many_arguments)]
    fn reflow_local(
        &mut self,
        mut previous: TextAreaLayout,
        doc: &StyledText,
        area: Rect,
        line_height: f32,
        wrap: TextWrap,
        lists: &ListLayout,
        alignment: TextAlignment,
        advance: &impl Fn(Range<usize>) -> f32,
        shape: &impl Fn(Range<usize>) -> VisualTextLine,
        font_metrics: &mut impl FnMut(&TextStyle) -> InlineLineMetrics,
    ) -> Option<TextAreaLayout> {
        let at = doc.inline_edit_since(&self.document)?;
        if self.geometry != Some((line_height, wrap))
            || previous.area.width != area.width
            || !lists.is_empty()
            || !previous.can_patch_editor(&self.lines, &self.visual)
            || !doc.inline_images().is_empty()
            || !self.document.inline_images().is_empty()
            || doc.has_typography() != self.document.has_typography()
        {
            return None;
        }
        let i = self.parts.partition_point(|p| p.bytes.end < at);
        let part = self.parts.get(i)?;
        if part.bytes.start > at
            || part.width != area.width
            || part.lines.len() > 32
            || alignment
                .at_paragraph(Some(doc), part.bytes.start)
                .is_justified()
        {
            return None;
        }
        let suffix = self.document.text().len() - part.bytes.end;
        let bytes = part.bytes.start..doc.text().len().checked_sub(suffix)?;
        let rows = part.lines.clone();
        let mut changed = Vec::with_capacity(rows.len());
        TextAreaLayout::wrap_hard_line(
            doc.text(),
            bytes.clone(),
            area.width,
            wrap,
            advance,
            |_| 0,
            true,
            Some(doc),
            &mut changed,
        );
        if changed.len() != rows.len() {
            return None;
        }
        if doc.has_typography() {
            let base = font_metrics(&TextStyle::default());
            for (line, index) in changed.iter().zip(rows.clone()) {
                let metrics = InlineLineMetrics::for_range(doc, line, base, &mut *font_metrics);
                if self.metrics.get(index) != Some(&metrics) {
                    return None;
                }
            }
        }

        // All checks precede mutation. Only the relative byte positions of
        // the following rows change. Never change an older retained frame.
        let old_end = part.bytes.end;
        let new_end = bytes.end;
        previous.release_editor_arrays();
        let ranges = Arc::make_mut(&mut self.lines);
        let visual = Arc::make_mut(&mut self.visual);
        for (index, line) in rows.clone().zip(changed) {
            visual[index] = shape(line.clone());
            ranges[index] = line;
        }
        if old_end != new_end {
            let shift = |r: &mut Range<usize>| {
                r.start = new_end + (r.start - old_end);
                r.end = new_end + (r.end - old_end);
            };
            for r in &mut ranges[rows.end..] {
                shift(r);
            }
            for part in &mut self.parts[i + 1..] {
                shift(&mut part.bytes);
            }
        }
        let part = &mut self.parts[i];
        part.bytes = bytes;
        part.words = None;
        part.alternates.clear();
        part.wraps.clear();
        part.measures.clear();
        self.document = doc.clone();
        Some(previous.patch_editor(
            doc,
            area,
            alignment,
            self.lines.clone(),
            self.visual.clone(),
            rows,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use xrack_runtime::{Node, TextHorizontalAlignment};

    fn render(
        cache: &mut EditorShapeCache,
        d: &StyledText,
        width: f32,
        height: f32,
        calls: &Cell<usize>,
    ) -> TextAreaLayout {
        let mut node = Node::new("TextArea", None);
        node.set_property(
            "horizontal-alignment",
            TextHorizontalAlignment::Start.into(),
        );
        let alignment = TextAlignment::editor(&node, None);
        let glyphs = |r: Range<usize>| {
            let mut result = Vec::new();
            for (span, s, _) in d.spans(r.clone()) {
                let w = if s.bold { 7.125 } else { 5.25 };
                result.extend(
                    d.text()[span.clone()]
                        .char_indices()
                        .map(|(b, _)| (b + span.start - r.start, w)),
                );
            }
            result
        };
        cache.layout_aligned(
            d,
            Rect::new(2., 3., width, height),
            14.,
            TextWrap::WordWrap,
            &ListLayout::measure(d, 10., |s| s.len() as f32 * 6.),
            alignment,
            |r| glyphs(r).iter().map(|g| g.1).sum::<f32>(),
            |r| {
                calls.set(calls.get() + 1);
                VisualTextLine::deferred(&d.text()[r.clone()], glyphs(r.clone()))
                    .with_base_direction(
                        &d.text()[r.clone()],
                        d.paragraph_style_at(r.start).direction,
                    )
            },
            |s| InlineLineMetrics {
                above: s.font_size.map_or(9., |f| f.pixels()),
                below: 5.,
            },
        )
    }

    #[test]
    fn a_local_edit_updates_only_the_changed_paragraph_and_preserves_previous_frames() {
        let source = StyledText::from_html(
            &"<p style='margin:0 8px 4px 7px'><b>Map</b> river</p>".repeat(128),
        )
        .unwrap();
        let mut cache = EditorShapeCache::word_shaped();
        let calls = Cell::new(0);
        let before = render(&mut cache, &source, 270., 105., &calls);
        let boundaries = before.lines.to_vec();
        let images = before.visual_line(0).unwrap().clone();
        let mut d = source;
        for i in [0, 65, 127, 2, 124, 9] {
            let at = d.text().match_indices("river").nth(i).unwrap().0;
            d = d.with_typed_text(at..at, "水", None).unwrap();
            calls.set(0);
            let result = render(&mut cache, &d, 270., 121., &calls);
            assert_eq!(calls.get(), 1);
            assert!(result == render(&mut EditorShapeCache::default(), &d, 270., 121., &calls));
            assert_eq!(&*before.lines, boundaries);
            assert_eq!(before.visual_line(0), Some(&images));
        }
    }

    #[test]
    fn local_reflow_rechecks_alignment_metrics_overflow_and_changed_line_counts() {
        let cases = [
            "<p align='right'>abc def ghi</p><p>Next</p>",
            "<p style='text-indent:12px;margin:2px 8px'>abc def ghi</p><p>Next</p>",
            "<blockquote><p>abc def ghi</p><p>Next</p></blockquote>",
            "<p align='justify'>abc def ghi</p><p>Next</p>",
            "<p><span style='font-size:30px'>abc</span> def ghi</p><p>Next</p>",
            "<p style='white-space:nowrap'>abc def ghi</p><p>Next</p>",
            "<ul><li>abc def ghi</li><li>Next</li></ul>",
            "<table><tr><td>abc def ghi</td><td>Next</td></tr></table>",
        ];
        for source in cases {
            let d = StyledText::from_html(source).unwrap();
            let at = d.text().find("abc").unwrap();
            for w in [35., 58.5, 108., 135.25] {
                for insert in [
                    "אבג",
                    "Z",
                    "",
                    "longer words at this position",
                    "e\u{301}",
                    "first\nsecond",
                ] {
                    let mut cache = EditorShapeCache::word_shaped();
                    let calls = Cell::new(0);
                    render(&mut cache, &d, w, 101., &calls);
                    let Ok(next) =
                        d.with_typed_text(at..at + 3, insert, Some(TextStyle::default()))
                    else {
                        continue;
                    };
                    let result = render(&mut cache, &next, w, 66., &calls);
                    assert!(
                        result == render(&mut EditorShapeCache::default(), &next, w, 66., &calls),
                        "{source} {insert} {w}"
                    );
                    let resized = render(&mut cache, &next, w + 13., 99., &calls);
                    assert!(
                        resized
                            == render(
                                &mut EditorShapeCache::default(),
                                &next,
                                w + 13.,
                                99.,
                                &calls
                            )
                    );
                }
            }
        }
    }
}

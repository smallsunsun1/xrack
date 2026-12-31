//! Reuse local shaping across document revisions. Byte offsets and visual
//! geometry live in different spaces. Newlines can shift the entire suffix
//! without changing a single glyph there.
mod local;
mod reflow;
mod word_shapes;
use super::table_grid::TableGrid;
use super::visual_text::SavedLine;
use crate::{InlineLineMetrics, ListLayout, Rect, TextAreaLayout, VisualTextLine};
use std::{ops::Range, sync::Arc};
use word_shapes::WordShapes;
use xrack_runtime::{StyledText, TextWrap};

/// Single-generation editor cache. The renderer must reset this when the
/// underlying font selection or shaping context changes.
#[derive(Default)]
#[doc(hidden)]
pub struct EditorShapeCache {
    word_shaped: bool,
    placed: Option<(crate::TextAlignment, Box<TextAreaLayout>)>,
    document: StyledText,
    geometry: Option<(f32, TextWrap)>,
    parts: Vec<Part>,
    lines: Arc<[Range<usize>]>,
    visual: Arc<[VisualTextLine]>,
    // Intrinsic metrics only. Table padding, alignment and paragraph gaps
    // are applied after reuse, and may depend on neighboring rows.
    metrics: Vec<InlineLineMetrics>,
    floats: Option<Box<super::float_layout::Reuse>>,
}

/// For unindented paragraphs every decision in a wrap compares one
/// measured advance against the same available width. The intersection
/// of those decisions is exact, including at a fractional-pixel boundary.
#[derive(Clone)]
struct WrapRecord {
    widths: Range<f32>,
    // Byte positions of soft breaks, relative to this paragraph.
    ends: [u32; 5],
}

impl WrapRecord {
    fn capture(widths: Range<f32>, bytes: &Range<usize>, lines: &[Range<usize>]) -> Option<Self> {
        let (_, soft) = lines.split_last()?;
        let mut ends = [0; 5];
        if soft.len() > ends.len() {
            return None;
        }
        for (slot, line) in ends.iter_mut().zip(soft) {
            *slot = u32::try_from(line.end - bytes.start).ok()?;
        }
        Some(Self { widths, ends })
    }
    fn append(&self, bytes: Range<usize>, lines: &mut Vec<Range<usize>>) {
        let mut start = bytes.start;
        for &end in self.ends.iter().take_while(|&&e| e != 0) {
            let next = bytes.start + end as usize;
            lines.push(start..next);
            start = next;
        }
        lines.push(start..bytes.end);
    }
}

struct Part {
    words: Option<Box<WordShapes>>,
    bytes: Range<usize>,
    width: f32,
    gutter: f32,
    lines: Range<usize>,
    measures: Vec<((u32, u32), f32)>,
    // When a resize crosses a wrap point, going back should not shape
    // the entire paragraph again. These ranges are relative to bytes.start.
    alternates: Vec<(Range<usize>, SavedLine)>,
    wraps: Vec<WrapRecord>,
}

pub(super) fn same_contents(
    left: &StyledText,
    a: Range<usize>,
    right: &StyledText,
    b: Range<usize>,
) -> bool {
    if left.text()[a.clone()] != right.text()[b.clone()]
        || left.paragraph_style_at(a.start) != right.paragraph_style_at(b.start)
        || super::paragraph_layout::Insets::at(left, a.start)
            != super::paragraph_layout::Insets::at(right, b.start)
    {
        return false;
    }
    let images = |d: &StyledText, r: &Range<usize>| d.images_in(r.clone()).len();
    if images(left, &a) != images(right, &b)
        || !left
            .images_in(a.clone())
            .iter()
            .zip(right.images_in(b.clone()))
            .all(|(l, r)| l.start - a.start == r.start - b.start && l.image == r.image)
    {
        return false;
    }
    // Spans are contiguous and include gaps. Link destinations do not
    // affect glyphs, but the boundaries between text and links do.
    left.spans(a)
        .map(|(r, s, l)| (r.len(), s, l.is_some()))
        .eq(right.spans(b).map(|(r, s, l)| (r.len(), s, l.is_some())))
}

impl EditorShapeCache {
    /// Enable reuse for painters that shape Unicode words independently in
    /// each style span and sum glyph advances by word, then by span.
    pub fn word_shaped() -> Self {
        Self {
            word_shaped: true,
            ..Self::default()
        }
    }

    // A column can change width while the unwrapped text inside it stays
    // identical. Reuse only a full hard line previously measured by the
    // same painter. Column constraints, padding and span allocation are
    // still recomputed in the new viewport. No second cache is necessary.
    fn cell_advance(&self, range: &Range<usize>, lists: &ListLayout) -> Option<f32> {
        let i = self
            .parts
            .partition_point(|part| part.bytes.start < range.start);
        let part = self.parts.get(i)?;
        if part.bytes != *range || part.gutter != lists.gutter(range.start) {
            return None;
        }
        let key = (0, u32::try_from(range.len()).ok()?);
        let at = part.measures.binary_search_by_key(&key, |&(k, _)| k).ok()?;
        Some(part.measures[at].1)
    }

    /// Advances exclude the marker gutter, which can change even when a
    /// list item's own text and formatting are unchanged.
    #[allow(clippy::too_many_arguments)]
    pub fn layout(
        &mut self,
        document: &StyledText,
        area: Rect,
        line_height: f32,
        wrap: TextWrap,
        lists: &ListLayout,
        advance: impl Fn(Range<usize>) -> f32,
        shape: impl Fn(Range<usize>) -> VisualTextLine,
        mut font_metrics: impl FnMut(&xrack_runtime::TextStyle) -> InlineLineMetrics,
    ) -> TextAreaLayout {
        self.placed = None;
        let measure = |r: Range<usize>| lists.gutter(r.start) + advance(r);
        if super::float_layout::needed(document) {
            if self.geometry.is_some() {
                *self = Self {
                    word_shaped: self.word_shaped,
                    ..Self::default()
                };
            }
            let base = font_metrics(&Default::default());
            return super::float_layout::editor(
                &mut self.floats,
                document,
                area,
                line_height,
                wrap,
                lists,
                &measure,
                shape,
                |range| InlineLineMetrics::for_range(document, range, base, &mut font_metrics),
            );
        }
        self.floats = None;
        let compatible = self.geometry == Some((line_height, wrap));
        let same = compatible && self.document == *document;
        let column_advance = |range: Range<usize>| {
            if same && let Some(width) = self.cell_advance(&range, lists) {
                return width;
            }
            measure(range)
        };
        let grid = TableGrid::measure(
            document,
            area.width,
            line_height / 1.4,
            wrap,
            &column_advance,
        );
        // A resize cannot add or remove a hard separator. Reuse the previous
        // partition without scanning the UTF-8 buffer or copying its ranges.
        // Tables can have inner widths and cell-specific line separators.
        let inputs = if same && grid.is_empty() {
            None
        } else {
            let mut parts = Vec::with_capacity(self.parts.len());
            TextAreaLayout::hard_lines(
                document.text(),
                area.width,
                Some((document, &grid)),
                |r, w| parts.push((r, w)),
            );
            Some(parts)
        };
        let count = inputs.as_ref().map_or(self.parts.len(), Vec::len);
        let mut parts = Vec::with_capacity(count);
        let mut lines =
            Vec::with_capacity(count.max(self.lines.len().min(count.saturating_mul(2))));
        let mut visual: Vec<VisualTextLine> = Vec::with_capacity(lines.capacity());
        let mut reflow = reflow::Reflow::default();
        let edit = if compatible && self.parts.len() == count {
            document.inline_edit_since(&self.document)
        } else {
            None
        };
        let base = document
            .has_typography()
            .then(|| font_metrics(&Default::default()));
        let mut metrics = Vec::with_capacity(if base.is_some() { lines.capacity() } else { 0 });
        let mut widest = 0f32;
        // Keep a bounded set of exact range measurements across interactive
        // resizes. Neither previous revisions nor prior layouts form a chain.
        let mut budget = 65536usize;
        let mut retained = 6 * 1024 * 1024usize;
        for index in 0..count {
            let (bytes, width) = match &inputs {
                Some(inputs) => inputs[index].clone(),
                None => (self.parts[index].bytes.clone(), area.width),
            };
            let gutter = lists.gutter(bytes.start);
            let matches = |old: &Part| {
                compatible
                    && gutter == old.gutter
                    && (same && old.bytes == bytes
                        || same_contents(
                            &self.document,
                            old.bytes.clone(),
                            document,
                            bytes.clone(),
                        ))
            };
            let suffix = (index + self.parts.len()).checked_sub(count);
            // A typed edit with no structural change preserves paragraph
            // indices, including the entire tail shifted by the byte delta.
            let unchanged = edit.is_some_and(|at| at < bytes.start || at > bytes.end)
                && self.parts[index].gutter == gutter;
            let prior = if unchanged || self.parts.get(index).is_some_and(matches) {
                Some(index)
            } else {
                suffix.filter(|&i| i != index && self.parts.get(i).is_some_and(matches))
            };
            let (mut measures, mut alternates, mut wraps) = prior
                .map(|i| {
                    let part = &mut self.parts[i];
                    (
                        std::mem::take(&mut part.measures),
                        std::mem::take(&mut part.alternates),
                        std::mem::take(&mut part.wraps),
                    )
                })
                .unwrap_or_default();
            let words = if let Some(i) = prior {
                self.parts[i].words.take().filter(|w| w.bytes() <= retained)
            } else if self.word_shaped && width > 0. && wrap == TextWrap::WordWrap {
                WordShapes::capture(document, &bytes, &shape, retained)
            } else {
                None
            };
            if let Some(w) = &words {
                retained -= w.bytes();
            }
            let previous = prior.map(|i| &self.parts[i]);
            let start = lines.len();
            let mut shared = None;
            measures.truncate(budget);
            budget -= measures.len();
            if let Some(p) = previous.filter(|p| {
                p.width == width
                    || wrap == TextWrap::NoWrap
                    || (p.lines.len() == 1 && width > p.width && p.width > 0.)
            }) {
                lines.extend(self.lines[p.lines.clone()].iter().map(|line| {
                    bytes.start + (line.start - p.bytes.start)
                        ..bytes.start + (line.end - p.bytes.start)
                }));
            } else if width > 0.
                && bytes.len() <= 512
                && !alternates.is_empty()
                && document.paragraphs().is_empty()
                && measures
                    .binary_search_by_key(&(0, bytes.len() as u32), |&(key, _)| key)
                    .is_ok_and(|i| measures[i].1 <= width)
                && alternates
                    .iter()
                    .any(|(line, _)| line.start == 0 && line.end == bytes.len())
            {
                // The entire unindented paragraph is known to fit. Restore
                // its own exact shape without scanning neighboring rows.
                lines.push(bytes.clone());
            } else if let Some(at) = wraps
                .iter()
                .position(|p| width > 0. && p.widths.contains(&width))
            {
                let chosen = wraps.remove(at);
                chosen.append(bytes.clone(), &mut lines);
                wraps.push(chosen);
            } else {
                let repeated = if same
                    && self.word_shaped
                    && wrap == TextWrap::WordWrap
                    && prior == Some(index)
                    && self.parts.len() >= 16
                {
                    reflow.find(
                        document,
                        index,
                        width,
                        &self.parts,
                        &self.visual,
                        words.as_deref(),
                        &parts,
                        &lines,
                    )
                } else {
                    None
                };
                if let Some(hit) = repeated {
                    shared = Some(hit.rows.start);
                    let mut from = bytes.start;
                    for i in hit.rows {
                        let next = from + lines[i].len();
                        lines.push(from..next);
                        from = next;
                    }
                    debug_assert_eq!(from, bytes.end);
                    if let Some(proof) = hit.proof {
                        if wraps.len() >= 8 {
                            wraps.remove(0);
                        }
                        wraps.push(proof);
                    }
                } else {
                    let mut widths = 0.0f32..f32::INFINITY;
                    TextAreaLayout::wrap_hard_line(
                        document.text(),
                        bytes.clone(),
                        width,
                        wrap,
                        |r| {
                            let (Ok(a), Ok(b)) = (
                                u32::try_from(r.start - bytes.start),
                                u32::try_from(r.end - bytes.start),
                            ) else {
                                widths.end = 0.;
                                return measure(r);
                            };
                            let key = (a, b);
                            let result = if let Some(w) = words
                                .as_ref()
                                .and_then(|w| w.advance(a as usize..b as usize))
                            {
                                lists.gutter(r.start) + w
                            } else {
                                match measures.binary_search_by_key(&key, |&(key, _)| key) {
                                    Ok(i) => measures[i].1,
                                    Err(i) => {
                                        let value = measure(r);
                                        if budget > 0 && measures.len() < 128 {
                                            measures.insert(i, (key, value));
                                            budget -= 1;
                                        }
                                        value
                                    }
                                }
                            };
                            if !result.is_finite() {
                                widths.end = 0.;
                            } else if result <= width {
                                widths.start = widths.start.max(result);
                            } else {
                                widths.end = widths.end.min(result);
                            }
                            result
                        },
                        |_| 0,
                        true,
                        Some(document),
                        &mut lines,
                    );
                    if width > 0.
                        && widths.contains(&width)
                        && lines.len() - start > 1
                        && retained >= std::mem::size_of::<WrapRecord>()
                        && (document.paragraphs().is_empty() || {
                            let style = document.paragraph_style_at(bytes.start);
                            style.quote_depth == 0
                                && style.first_line_indent.pixels() == 0.
                                && style.margin_left.pixels() == 0.
                                && style.margin_right.pixels() == 0.
                        })
                        && let Some(proof) = WrapRecord::capture(widths, &bytes, &lines[start..])
                    {
                        if wraps.len() >= 8 {
                            wraps.remove(0);
                        }
                        wraps.push(proof);
                    }
                }
            }
            let size = std::mem::size_of::<WrapRecord>();
            if wraps.len() > retained / size {
                wraps.truncate(retained / size);
                wraps.shrink_to_fit();
            }
            retained -= wraps.len() * size;
            for line in &lines[start..] {
                let cached = previous.and_then(|p| {
                    let from = p.bytes.start + (line.start - bytes.start);
                    let at = self.lines[p.lines.clone()]
                        .binary_search_by_key(&from, |l| l.start)
                        .ok()?;
                    let i = p.lines.start + at;
                    (line.len() == self.lines[i].len()).then_some(i)
                });
                let relative = line.start - bytes.start..line.end - bytes.start;
                if let Some(base) = base {
                    metrics.push(
                        cached
                            .and_then(|i| self.metrics.get(i).copied())
                            .unwrap_or_else(|| {
                                InlineLineMetrics::for_range(
                                    document,
                                    line,
                                    base,
                                    &mut font_metrics,
                                )
                            }),
                    );
                }
                // Remove a saved alternative when it becomes current, even
                // if another row could provide the same geometry this pass.
                let shaped = cached
                    .map(|i| self.visual[i].clone())
                    .or_else(|| {
                        let i = alternates.iter().position(|(r, _)| *r == relative)?;
                        Some(
                            alternates
                                .swap_remove(i)
                                .1
                                .restore(&document.text()[line.clone()]),
                        )
                    })
                    .or_else(|| {
                        shared.map(|first| {
                            visual[first + (visual.len() - start)]
                                .for_equivalent_text(&document.text()[line.clone()])
                        })
                    })
                    .or_else(|| {
                        words
                            .as_ref()?
                            .line(relative, &document.text()[line.clone()])
                    })
                    .unwrap_or_else(|| shape(line.clone()));
                widest = widest.max(shaped.width());
                visual.push(shaped);
            }
            if let Some(p) = previous.filter(|p| {
                words.is_none() && p.width != width && p.lines.len() <= 6 && retained > 0
            }) {
                for i in p.lines.clone() {
                    let relative =
                        self.lines[i].start - p.bytes.start..self.lines[i].end - p.bytes.start;
                    if !lines[start..].iter().any(|r| {
                        r.start - bytes.start == relative.start && r.len() == relative.len()
                    }) && let Some(saved) = SavedLine::from_line(
                        &self.visual[i],
                        &self.document.text()[self.lines[i].clone()],
                        retained,
                    ) {
                        if alternates.len() >= 10 {
                            alternates.remove(0);
                        }
                        alternates.push((relative, saved));
                    }
                }
            }
            alternates.retain(|(_, line)| {
                if let Some(left) = retained.checked_sub(line.allocated_bytes()) {
                    retained = left;
                    true
                } else {
                    false
                }
            });
            parts.push(Part {
                words,
                alternates,
                wraps,
                bytes,
                width,
                gutter,
                lines: start..lines.len(),
                measures,
            });
        }
        let visual: Arc<[_]> = visual.into();
        let mut layout =
            TextAreaLayout::from_lines(area, line_height, lines, widest, Some(visual.clone()));
        layout.grid = grid;
        layout = layout.with_lists(lists.clone());
        if base.is_some() {
            layout = layout.with_line_metrics(document, metrics.iter().copied());
        }
        self.metrics = metrics;
        self.lines = layout.lines.clone();
        self.visual = visual;
        self.parts = parts;
        self.document = document.clone();
        self.geometry = Some((line_height, wrap));
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use xrack_runtime::{ImageAsset, InlineImage, LoadedImage};

    fn checked(
        cache: &mut EditorShapeCache,
        doc: &StyledText,
        width: f32,
        wrap: TextWrap,
    ) -> usize {
        let area = Rect::new(0., 0., width, 120.);
        let lists = ListLayout::measure(doc, 10., |text| text.len() as f32 * 9.);
        let count = Cell::new(0);
        let glyphs = |r: Range<usize>| {
            let mut glyphs = Vec::new();
            for (span, style, link) in doc.spans(r.clone()) {
                let advance = doc.inline_image_at(span.start).map_or(
                    if style.bold {
                        9.
                    } else if link.is_some() {
                        7.
                    } else {
                        5.
                    },
                    |image| image.advance(),
                );
                glyphs.extend(
                    doc.text()[span.clone()]
                        .char_indices()
                        .map(|(i, _)| (span.start - r.start + i, advance)),
                );
            }
            glyphs
        };
        let measure = |r: Range<usize>| glyphs(r).iter().map(|g| g.1).sum::<f32>();
        let shape = |r: Range<usize>| {
            VisualTextLine::new(&doc.text()[r.clone()], glyphs(r.clone())).with_base_direction(
                &doc.text()[r.clone()],
                doc.paragraph_style_at(r.start).direction,
            )
        };
        let font = |s: &xrack_runtime::TextStyle| InlineLineMetrics {
            above: s.font_size.map_or(8., |size| size.pixels()),
            below: 6.,
        };
        let cached = cache.layout(
            doc,
            area,
            14.,
            wrap,
            &lists,
            measure,
            |r| {
                count.set(count.get() + 1);
                shape(r)
            },
            font,
        );
        let rebuilt = if super::super::float_layout::needed(doc) {
            let base = font(&Default::default());
            let placed = super::super::float_layout::compose(
                doc,
                width,
                10.,
                wrap,
                &|r| lists.gutter(r.start) + measure(r),
                |r| InlineLineMetrics::for_range(doc, r, base, &mut |s| font(s)),
            );
            let visual = placed.ranges.iter().cloned().map(shape).collect();
            TextAreaLayout::from_flow(area, 14., placed, visual).with_lists(lists)
        } else {
            TextAreaLayout::shaped_document(
                doc,
                area,
                14.,
                wrap,
                |r| lists.gutter(r.start) + measure(r),
                shape,
            )
            .with_lists(lists)
            .with_run_metrics(doc, font)
        };
        assert!(
            cached == rebuilt,
            "stale lines at {width} {wrap:?} {:?}",
            doc.text()
        );
        count.get()
    }

    #[test]
    fn floating_paragraphs_use_only_verified_clear_edges_after_edit_and_resize() {
        let mut cache = EditorShapeCache::default();
        let asset =
            ImageAsset::Loaded(LoadedImage::from_rgba8([1, 1], vec![40, 170, 115, 255]).unwrap());
        let load =
            |s: &str| StyledText::from_html_with_inline_images(s, |_| Ok(asset.clone())).unwrap();
        let html="<p style='margin:0'><img src='a' width=28 height=25 style='float:right'>walk along the western shore and wave to the boat</p>".repeat(8);
        let first = load(&html);
        let shaped = checked(&mut cache, &first, 120., TextWrap::WordWrap);
        assert!(shaped >= 16);
        let next = first.with_typed_text(3..3, "北👩‍💻 ", None).unwrap();
        let changed = checked(&mut cache, &next, 120., TextWrap::WordWrap);
        assert!((1..=6).contains(&changed), "{changed} shaped lines");
        assert_eq!(checked(&mut cache, &next, 120., TextWrap::WordWrap), 0);
        assert!(checked(&mut cache, &next, 95., TextWrap::WordWrap) > changed);
        let high = load(&html.replacen("height=25", "height=127", 1));
        let left = load(&html.replacen("float:right", "float:left", 1));
        for doc in [&first, &high, &left, &next, &first] {
            checked(&mut cache, doc, 120., TextWrap::CharWrap);
        }
        let tall = load(
            "<p style='margin:0'><img src='a' width='50' height='112' align='left'>One</p><p style='margin:0'>Second flow with words on multiple lines</p><p>Third</p>",
        );
        let small = load(
            "<p style='margin:0'><img src='a' width='50' height='8' align='left'>One</p><p style='margin:0'>Second flow with words on multiple lines</p><p>Third</p>",
        );
        checked(&mut cache, &small, 95., TextWrap::WordWrap);
        assert!(checked(&mut cache, &tall, 95., TextWrap::WordWrap) > 1);
        checked(&mut cache, &small, 95., TextWrap::WordWrap);
        checked(
            &mut cache,
            &StyledText::from_plain_text("ordinary"),
            95.,
            TextWrap::WordWrap,
        );
        checked(&mut cache, &tall, 95., TextWrap::WordWrap);
    }

    #[test]
    fn edits_shift_untouched_lines_and_resolve_new_runs_at_the_same_offsets() {
        let mut cache = EditorShapeCache::default();
        let a = StyledText::from_html("<p>start</p><p><b>two</b></p><p>مرحبا 👩‍💻</p>").unwrap();
        let b = a.with_preedit(0..0, "new\n").unwrap();
        assert_eq!(checked(&mut cache, &a, 300., TextWrap::WordWrap), 3);
        assert_eq!(checked(&mut cache, &b, 300., TextWrap::WordWrap), 1);
        assert_eq!(checked(&mut cache, &a, 300., TextWrap::WordWrap), 0);
        let c = StyledText::from_html("<p>start</p><p><a href='#x'>two</a></p><p>مرحبا 👩‍💻</p>")
            .unwrap();
        assert_eq!(checked(&mut cache, &c, 300., TextWrap::WordWrap), 1);
        assert_eq!(checked(&mut cache, &c, 280., TextWrap::WordWrap), 0);
        assert_eq!(checked(&mut cache, &c, 120., TextWrap::NoWrap), 3);
        let source =
            ImageAsset::Loaded(LoadedImage::from_rgba8([1, 1], vec![10, 30, 24, 255]).unwrap());
        for width in [16., 62.] {
            let pic = StyledText::from_inline_image(
                InlineImage::new(source.clone().into(), "test", width, 32.).unwrap(),
            );
            assert_eq!(checked(&mut cache, &pic, 120., TextWrap::NoWrap), 1);
        }
    }

    #[test]
    fn local_edits_reuse_intrinsic_heights_without_reusing_row_placement() {
        let doc = StyledText::from_html(
            &"<p style='margin:0'><span style='font-size:18px'>line</span> of text</p>".repeat(200),
        )
        .unwrap();
        let mut cache = EditorShapeCache::default();
        let probe = |cache: &mut EditorShapeCache, document: &StyledText| {
            let calls = Cell::new(0);
            let plan = cache.layout(
                document,
                Rect::new(0., 0., 220., 120.),
                14.,
                TextWrap::WordWrap,
                &ListLayout::default(),
                |r| r.len() as f32 * 6.,
                |r| {
                    let text = &document.text()[r];
                    VisualTextLine::deferred(text, text.char_indices().map(|(i, _)| (i, 6.)))
                },
                |s| {
                    calls.set(calls.get() + 1);
                    InlineLineMetrics {
                        above: s.font_size.map_or(8., |v| v.pixels()),
                        below: 6.,
                    }
                },
            );
            (plan, calls.get())
        };
        let (before, first) = probe(&mut cache, &doc);
        assert!(first >= 200);
        let at = doc.text().match_indices("line").nth(103).unwrap().0 + 2;
        let next = doc
            .with_typed_text(
                at..at,
                "X",
                Some(xrack_runtime::TextStyle {
                    font_size: xrack_runtime::InlineFontSize::from_pixels(33.),
                    ..Default::default()
                }),
            )
            .unwrap();
        assert_eq!(next.inline_edit_since(&doc), Some(at));
        let (after, again) = probe(&mut cache, &next);
        assert!(
            again <= 5,
            "{again} font measurements for a single changed line"
        );
        assert!(after.line_top(104) > before.line_top(104));
        assert_eq!(after.line_top(103), before.line_top(103));
        let (fresh, _) = probe(&mut EditorShapeCache::default(), &next);
        assert!(
            after == fresh,
            "edited line heights must match a cold layout"
        );
        assert!(
            probe(&mut cache, &doc).0 == before,
            "undo must restore the previous line geometry"
        );
        // Switch to the independent test shaper with a new font context.
        let mut cache = EditorShapeCache::default();
        for insert in ["\n", "👩‍💻", "aa", "\u{301}", ""] {
            let next = doc.with_preedit(at..at + 1, insert).unwrap();
            checked(&mut cache, &next, 155., TextWrap::WordWrap);
            checked(&mut cache, &next, 43., TextWrap::WordWrap);
            checked(&mut cache, &doc, 155., TextWrap::WordWrap);
        }
    }

    #[test]
    fn wrap_intervals_preserve_exact_decisions_at_fractional_boundaries_and_after_edits() {
        let plain = StyledText::from_html("<p style='margin:0'>alpha beta gamma delta epsilon</p><p style='margin-left:5px;text-indent:3px'>A B C D E F</p><p>👩‍💻北方 ABC مرحبا</p>").unwrap();
        let changed = plain.with_typed_text(0..0, "e\u{301}xx", None).unwrap();
        for mode in [TextWrap::WordWrap, TextWrap::CharWrap] {
            let mut cache = EditorShapeCache::default();
            for doc in [&plain, &changed, &plain] {
                for width in [
                    45., 100., 45.00001, 50., 49.999996, 0., 121., 76., 90., 99., 120., 65., 75.,
                    150., 12., 50., 72., 44.999996, 50.,
                ] {
                    checked(&mut cache, doc, width, mode);
                }
                assert!(cache.parts.iter().any(|part| !part.wraps.is_empty()));
                assert!(cache.parts[1].wraps.is_empty());
            }
        }
    }

    #[test]
    fn repeated_resize_restores_deferred_lines_at_new_document_offsets() {
        let doc = StyledText::from_html(
            &"<p style='margin:0'><b>North</b> station 017 船 🚤 further upstream</p>".repeat(40),
        )
        .unwrap();
        let mut cache = EditorShapeCache::default();
        let cold =
            |d: &StyledText, width: f32, cache: &mut EditorShapeCache, calls: &Cell<usize>| {
                cache.layout(
                    d,
                    Rect::new(0., 0., width, 160.),
                    14.,
                    TextWrap::WordWrap,
                    &ListLayout::default(),
                    |r| d.text()[r].chars().count() as f32 * 5.,
                    |r| {
                        calls.set(calls.get() + 1);
                        let s = &d.text()[r];
                        VisualTextLine::deferred(s, s.char_indices().map(|(b, _)| (b, 5.)))
                    },
                    |_| InlineLineMetrics {
                        above: 10.,
                        below: 4.,
                    },
                )
            };
        let changed = doc.with_typed_text(0..0, "A", None).unwrap();
        let calls = Cell::new(0);
        cold(&doc, 102., &mut cache, &calls);
        cold(&doc, 208., &mut cache, &calls);
        calls.set(0);
        let warm = cold(&changed, 103., &mut cache, &calls);
        assert!(calls.get() < 6, "{} shapes", calls.get());
        let fresh = cold(&changed, 103., &mut EditorShapeCache::default(), &calls);
        assert!(warm == fresh);
        for (i, r) in warm.lines.iter().enumerate() {
            let offset = crate::TextPosition {
                offset: r.end,
                trailing: true,
            };
            assert_eq!(
                warm.caret_point(changed.text(), offset, |_| 0.),
                fresh.caret_point(changed.text(), offset, |_| 0.)
            );
            assert_eq!(
                warm.visual_line(i).unwrap().graphemes(),
                fresh.visual_line(i).unwrap().graphemes()
            );
        }
    }

    #[test]
    fn returning_across_a_wrap_point_reuses_both_shapes() {
        let mut cache = EditorShapeCache::default();
        let doc = StyledText::from_html("<p><b>Wide</b> paragraph</p>").unwrap();
        assert_eq!(checked(&mut cache, &doc, 200., TextWrap::WordWrap), 1);
        assert!(checked(&mut cache, &doc, 50., TextWrap::WordWrap) > 1);
        assert_eq!(checked(&mut cache, &doc, 180., TextWrap::WordWrap), 0);
        assert_eq!(checked(&mut cache, &doc, 50., TextWrap::WordWrap), 0);
        let changed = doc.with_typed_text(2..2, "x", None).unwrap();
        assert_eq!(checked(&mut cache, &changed, 180., TextWrap::WordWrap), 1);
    }

    #[test]
    fn resizing_tables_reuses_only_exact_cell_advances_with_current_column_constraints() {
        let source = format!(
            "<table width='100%' cellpadding='3' border='1'>{}</table>",
            "<tr><td width='30%'>ii</td><td><b>é</b><br>W</td><td>北</td></tr>".repeat(96)
        );
        let doc = StyledText::from_html(&source).unwrap();
        let measure = |cache: &mut EditorShapeCache, doc: &StyledText, width, height| {
            let calls = Cell::new(0usize);
            let glyphs = |r: Range<usize>| {
                doc.text()[r]
                    .char_indices()
                    .map(|(at, c)| (at, if c == 'W' { 19. } else { 6. }))
                    .collect::<Vec<_>>()
            };
            let plan = cache.layout(
                doc,
                Rect::new(0., 0., width, 160.),
                height,
                TextWrap::WordWrap,
                &ListLayout::default(),
                |r| {
                    calls.set(calls.get() + 1);
                    glyphs(r).iter().map(|x| x.1).sum()
                },
                |r| VisualTextLine::deferred(&doc.text()[r.clone()], glyphs(r)),
                |_| InlineLineMetrics {
                    above: 10.,
                    below: 4.,
                },
            );
            (plan, calls.get())
        };
        let mut cache = EditorShapeCache::word_shaped();
        let (initial, first) = measure(&mut cache, &doc, 520., 14.);
        assert!(first >= 384);
        let (wide, count) = measure(&mut cache, &doc, 763., 14.);
        assert_eq!(count, 0, "remeasured {count} unchanged cell lines");
        assert!(wide == measure(&mut EditorShapeCache::default(), &doc, 763., 14.).0);
        assert!(initial == measure(&mut EditorShapeCache::default(), &doc, 520., 14.).0);
        let changed = StyledText::from_html(&source.replacen("ii", "WW", 1)).unwrap();
        let (different, rechecked) = measure(&mut cache, &changed, 119., 14.);
        assert!(rechecked > 0);
        assert!(different == measure(&mut EditorShapeCache::default(), &changed, 119., 14.).0);
        let (taller, rechecked) = measure(&mut cache, &changed, 763., 21.);
        assert!(rechecked > 0);
        assert!(taller == measure(&mut EditorShapeCache::default(), &changed, 763., 21.).0);
        for part in &mut cache.parts {
            part.measures.clear();
        }
        let (evicted, rechecked) = measure(&mut cache, &changed, 901., 21.);
        assert!(rechecked >= 384);
        assert!(evicted == measure(&mut EditorShapeCache::default(), &changed, 901., 21.).0);
    }

    #[test]
    fn resizes_lists_tables_and_complex_breaks_match_fresh_geometry() {
        let mut cache = EditorShapeCache::default();
        for html in [
            "<ol start='8'><li>pair of <b>words</b></li><li>second part</li></ol>",
            "<ol start='9'><li>pair of <b>words</b></li><li>second part</li></ol>",
            "<p dir='rtl'>مرحبا بكم</p><p>中文👨‍👩‍👧‍👦 and one more word</p>",
            "<table><tr><td>first <b>word</b><br>last</td><td>next</td></tr></table>",
            "<p style='text-indent:14px'>text, more words. same</p>",
        ] {
            let doc = StyledText::from_html(html).unwrap();
            for wrap in [TextWrap::WordWrap, TextWrap::CharWrap] {
                for width in [320., 130., 100., 20., 1., 0., 5., 32., 120., 290., 108.] {
                    checked(&mut cache, &doc, width, wrap);
                }
            }
        }
    }
}

//! Re-wrap an unchanged, unidirectional paragraph using the painter's words.
//! A span is one independently shaped text, image or link range.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

#[derive(PartialEq)]
struct Word {
    end: u16,
    glyph_end: u16,
    width: f32,
    span_end: bool,
    cut: bool,
}

#[derive(PartialEq)]
pub(super) struct WordShapes {
    ends: Box<[Word]>,
    glyphs: Arc<[f32]>,
}

impl WordShapes {
    pub(super) fn capture(
        document: &StyledText,
        bytes: &Range<usize>,
        shape: &impl Fn(Range<usize>) -> VisualTextLine,
        remaining: usize,
    ) -> Option<Box<Self>> {
        // Keep the normal sparse prefix cache for short lines and very large
        // paragraphs. In particular, never shape an unbounded hard line.
        if !(128..=4096).contains(&bytes.len()) || remaining < bytes.len() * 2 {
            return None;
        }
        let text = &document.text()[bytes.clone()];
        let paragraph = document.paragraph_style_at(bytes.start);
        if paragraph.no_wrap
            || paragraph.direction == Some(xrack_runtime::LayoutDirection::RightToLeft)
            || !document.images_in(bytes.clone()).is_empty()
            || !text.as_bytes().contains(&b' ')
            || !text.chars().all(simple_ltr)
            || document
                .spans(bytes.clone())
                .any(|(_, style, _)| style.transform != xrack_runtime::TextTransform::None)
        {
            return None;
        }
        // Ligatures and reordered or missing clusters must keep the original
        // byte map. Only reuse spans with one advancing glyph per scalar.
        let glyphs = shape(bytes.clone()).sequential_advances(text)?;
        let mut g = 0;
        let mut ends = Vec::new();
        for (r, _, _) in document.spans(bytes.clone()) {
            let span = &document.text()[r.clone()];
            for (start, word) in span.split_word_bound_indices() {
                let next = start + word.len();
                let glyph_end = g + word.chars().count();
                let width = glyphs[g..glyph_end].iter().sum();
                let span_end = next == span.len();
                // This is already a Unicode word boundary. A single trailing
                // punctuation token separated from the next word cannot join
                // either side when the run is split. Keep decimal points,
                // contractions and punctuation sequences on the regular path.
                let before_punctuation = match &span.as_bytes()[next..] {
                    [mark] | [mark, b' ', ..] if mark.is_ascii_punctuation() => word
                        .as_bytes()
                        .last()
                        .is_some_and(u8::is_ascii_alphanumeric),
                    _ => false,
                };
                ends.push(Word {
                    end: (r.start + next - bytes.start) as u16,
                    glyph_end: glyph_end as u16,
                    width,
                    span_end,
                    // At a style edge the painter always starts a new run.
                    cut: span_end
                        || before_punctuation
                        || word.ends_with(' ')
                        || span[next..].starts_with(' '),
                });
                g = glyph_end;
            }
        }
        let saved = Self {
            ends: ends.into(),
            glyphs,
        };
        (saved.bytes() <= remaining).then(|| Box::new(saved))
    }

    pub(super) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + std::mem::size_of_val(&*self.ends)
            + std::mem::size_of_val(&*self.glyphs)
            + 2 * std::mem::size_of::<usize>()
    }

    pub(super) fn stop(&self, at: usize) -> Option<usize> {
        if at == 0 {
            return Some(0);
        }
        let i = self
            .ends
            .binary_search_by_key(&at, |w| w.end as usize)
            .ok()?;
        self.ends[i].cut.then_some(i + 1)
    }

    // Keep both levels of f32 addition. A prefix subtraction or a single
    // flat sum can move a soft break at a fractional-pixel boundary.
    pub(super) fn advance(&self, range: Range<usize>) -> Option<f32> {
        let tokens = &self.ends[self.stop(range.start)?..self.stop(range.end)?];
        let (mut total, mut span) = (0., 0.);
        for word in tokens {
            span += word.width;
            if word.span_end {
                total += span;
                span = 0.;
            }
        }
        Some(total + span)
    }

    pub(super) fn line(&self, range: Range<usize>, text: &str) -> Option<VisualTextLine> {
        let at = |offset| {
            self.stop(offset).map(|i| {
                if i == 0 {
                    0
                } else {
                    self.ends[i - 1].glyph_end as usize
                }
            })
        };
        let glyphs = &self.glyphs[at(range.start)?..at(range.end)?];
        Some(VisualTextLine::from_sequential(text, glyphs))
    }
}

fn simple_ltr(ch: char) -> bool {
    use unicode_bidi::{
        BidiClass::{CS, EN, ES, ET, L, ON, WS},
        bidi_class,
    };
    matches!(ch, ' '..='~')
        || (!ch.is_control() && matches!(bidi_class(ch), L | EN | ES | ET | CS | ON | WS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn width(ch: char, bold: bool) -> f32 {
        let dx = if bold { 7.913 } else { 5.017 };
        if ch == ' ' {
            3.21
        } else {
            dx + (ch as u32 % 6) as f32 / 7.
        }
    }

    fn advance(document: &StyledText, range: Range<usize>) -> f32 {
        document
            .spans(range)
            .map(|(r, style, _)| {
                document.text()[r]
                    .split_word_bounds()
                    .map(|word| word.chars().map(|c| width(c, style.bold)).sum::<f32>())
                    .sum::<f32>()
            })
            .sum()
    }

    fn shape(document: &StyledText, line: Range<usize>) -> VisualTextLine {
        let mut out = Vec::new();
        for (r, style, _) in document.spans(line.clone()) {
            let start = r.start - line.start;
            out.extend(
                document.text()[r]
                    .char_indices()
                    .map(|(i, c)| (start + i, width(c, style.bold))),
            );
        }
        VisualTextLine::deferred(&document.text()[line], out)
    }

    fn fixture() -> StyledText {
        let row = "École de <b>l'est</b> 3.14 测试 <a href='#test'>Gate</a> via the station, take the right fork. ";
        StyledText::from_html(&format!("<p>Map</p><p>{}</p>", row.repeat(4))).unwrap()
    }

    #[test]
    fn breaks_before_standalone_punctuation_keep_both_word_maps() {
        let row = "Don't split 12.05 or a.b inside the word. First, check status: ready! Can we continue? ";
        let doc = StyledText::from_plain_text(row.repeat(3));
        let text = doc.text();
        let words =
            WordShapes::capture(&doc, &(0..text.len()), &|r| shape(&doc, r), usize::MAX).unwrap();
        for token in ["word.", "First,", "status:", "ready!", "continue?"] {
            let at = text.find(token).unwrap() + token.len() - 1;
            for r in [0..at, at..text.len()] {
                assert_eq!(words.advance(r.clone()), Some(advance(&doc, r.clone())));
                assert_eq!(
                    words.line(r.clone(), &text[r.clone()]),
                    Some(shape(&doc, r))
                );
            }
        }
        for (token, n) in [("Don't", 3), ("12.05", 2), ("a.b", 1)] {
            assert!(words.stop(text.find(token).unwrap() + n).is_none());
        }
    }

    #[test]
    fn word_widths_keep_painter_rounding_and_require_complete_ranges() {
        let doc = fixture();
        let start = doc.text().find('É').unwrap();
        let r = start..doc.text().len();
        let words = WordShapes::capture(&doc, &r, &|line| shape(&doc, line), usize::MAX).unwrap();
        assert!(words.advance(0..3).is_none());
        let stops = std::iter::once(0)
            .chain(
                words
                    .ends
                    .iter()
                    .filter(|word| word.cut)
                    .map(|w| w.end as usize),
            )
            .collect::<Vec<_>>();
        for (i, &a) in stops.iter().enumerate() {
            for &b in &stops[i + 1..] {
                let r = start + a..start + b;
                assert_eq!(words.advance(a..b), Some(advance(&doc, r.clone())));
                assert_eq!(
                    words.line(a..b, &doc.text()[r.clone()]),
                    Some(shape(&doc, r))
                );
            }
        }
        assert!(
            WordShapes::capture(&doc, &r, &|line| shape(&doc, line), words.bytes() - 1).is_none()
        );
    }

    #[test]
    fn word_reuse_matches_cold_reflow_at_exact_boundaries_and_after_edits() {
        let doc = fixture();
        let shifted = doc.with_typed_text(0..0, "Top ", None).unwrap();
        let at = shifted.text().find("station").unwrap();
        let edited = shifted.with_typed_text(at..at + 7, "café", None).unwrap();
        let mut cache = EditorShapeCache::word_shaped();
        for d in [&doc, &shifted, &edited, &doc] {
            let start = d.text().find('É').unwrap();
            let limit = advance(d, start..d.text().find("3.14").unwrap());
            let calls = Cell::new(0);
            let plan = |c: &mut EditorShapeCache, w| {
                c.layout(
                    d,
                    Rect::new(0., 0., w, 110.),
                    14.,
                    TextWrap::WordWrap,
                    &ListLayout::default(),
                    |r| advance(d, r),
                    |r| {
                        calls.set(calls.get() + 1);
                        shape(d, r)
                    },
                    |_| InlineLineMetrics {
                        above: 10.,
                        below: 4.,
                    },
                )
            };
            for w in [
                limit.next_down(),
                limit,
                limit.next_up(),
                117.7,
                152.45,
                243.,
                17.,
                42.,
                304.,
                193.,
                142.,
            ] {
                let warm = plan(&mut cache, w);
                let reused = calls.replace(0);
                let cold = plan(&mut EditorShapeCache::default(), w);
                let fresh = calls.replace(0);
                assert!(warm == cold, "unequal geometry at {w}");
                if w == limit {
                    assert!(reused < fresh, "eligible lines should reuse shaped words");
                }
                assert!(cache.parts.iter().any(|part| part.words.is_some()));
            }
        }
    }

    #[test]
    fn ambiguous_glyph_maps_and_contextual_paragraphs_use_full_shaping() {
        let d = fixture();
        let r = d.text().find('É').unwrap()..d.text().len();
        let ligature = |r: Range<usize>| VisualTextLine::deferred(&d.text()[r], [(0, 10.)]);
        assert!(WordShapes::capture(&d, &r, &ligature, usize::MAX).is_none());
        for source in [
            format!("<p dir='rtl'>{}</p>", "point ".repeat(30)),
            format!("<p>{}</p>", "north مرحبا ".repeat(20)),
            format!("<p style='white-space:nowrap'>{}</p>", "word ".repeat(42)),
            format!(
                "<p style='text-transform:uppercase'>{}</p>",
                "east ".repeat(32)
            ),
            format!("<p>{}</p>", "south ".repeat(710)),
        ] {
            let d = StyledText::from_html(&source).unwrap();
            assert!(
                WordShapes::capture(
                    &d,
                    &(0..d.text().len()),
                    &|_| panic!("unexpected shape"),
                    usize::MAX
                )
                .is_none()
            );
        }
    }
}

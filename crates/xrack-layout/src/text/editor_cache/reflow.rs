//! Short-lived reuse while a resize crosses a soft break.
//! Many rows of a log or report share geometry despite containing different
//! words. An equal total width is only a lookup key, never a proof.

use super::{Part, StyledText, VisualTextLine, WordShapes, WrapRecord};
use std::collections::HashMap;
use std::ops::Range;
use xrack_runtime::TextTransform;

#[derive(Default)]
pub(super) struct Reflow {
    candidates: HashMap<(usize, u32, u32, bool), usize>,
}

pub(super) struct Match {
    pub rows: Range<usize>,
    pub proof: Option<WrapRecord>,
}

impl Reflow {
    // Compare full paragraphs or their measured prefixes in the same font context.
    // All indices expire with this layout pass.
    #[allow(clippy::too_many_arguments)]
    pub fn find(
        &mut self,
        doc: &StyledText,
        index: usize,
        width: f32,
        past: &[Part],
        measured: &[VisualTextLine],
        words: Option<&WordShapes>,
        current: &[Part],
        lines: &[Range<usize>],
    ) -> Option<Match> {
        let row = past.get(index)?;
        if row.lines.is_empty()
            || row.bytes.len() < 16
            || row.bytes.len() > 4096
            || row.gutter != 0.
            || width <= 0.
            || !doc.inline_images().is_empty()
            || !doc.paragraphs().is_empty()
        {
            return None;
        }
        let shape = &measured[row.lines.start];
        if row.lines.len() == 1 && words.is_none() && shape.width() < width {
            return None;
        }
        let group = (
            row.bytes.len(),
            shape.width().to_bits(),
            width.to_bits(),
            words.is_some(),
        );
        let prior = match self.candidates.get(&group) {
            Some(&i) => i,
            None => {
                if self.candidates.len() < 64 {
                    self.candidates.insert(group, index);
                }
                return None;
            }
        };
        let model = current.get(prior)?;
        let old = past.get(prior)?;
        // The wrap cache has a byte ceiling. Even after eviction the
        // current pass has exact rows at this width. Never treat them as
        // evidence for another width without a retained interval.
        let proof = model.wraps.iter().find(|p| p.widths.contains(&width));
        let a = &doc.text()[old.bytes.clone()];
        let b = &doc.text()[row.bytes.clone()];
        let through = if let Some(words) = words {
            // Longer paragraphs keep a complete word map. Every cut must
            // be a painter word boundary, including cuts on later rows.
            if model.words.as_deref() != Some(words)
                || lines[model.lines.clone()]
                    .iter()
                    .any(|r| words.stop(r.end - model.bytes.start).is_none())
            {
                return None;
            }
            a.len()
        } else {
            // A different word must fit in both first lines. Later
            // characters and all their styles are identical, including
            // when several narrow rows coalesce into a single line.
            let prior_len = shape.matching_advance_bytes(&measured[old.lines.start])?;
            (lines[model.lines.start].end - model.bytes.start).min(prior_len)
        };
        if !independent_prefix(a, b, through) || !matching_spans(doc, &old.bytes, &row.bytes) {
            return None;
        }
        Some(Match {
            rows: model.lines.clone(),
            proof: proof.cloned(),
        })
    }
}

// Every replacement is a whole, isolated ASCII word within the unchanged
// LTR prefix. Substitutions must fit inside the verified range. Thus
// shaping, bidi levels, word boundaries and the order of f32 additions in
// every probed whole-word prefix are identical. All following text is equal.
fn independent_prefix(a: &str, b: &str, first: usize) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let Some(last) = a.bytes().zip(b.bytes()).rposition(|(a, b)| a != b) else {
        return true;
    };
    if !a.as_bytes()[0].is_ascii_alphabetic()
        || last >= first
        || !a.is_char_boundary(first)
        || !b.is_char_boundary(first)
    {
        return false;
    }
    let Some(end) = a.as_bytes()[last..first]
        .iter()
        .position(|c| *c == b' ')
        .map(|n| n + last)
    else {
        return false;
    };
    if b.as_bytes()[end] != b' ' || !VisualTextLine::is_simple_ltr(&a[..end]) {
        return false;
    }
    let mut words = b[..end].split(' ');
    for left in a[..end].split(' ') {
        let Some(right) = words.next() else {
            return false;
        };
        if left != right
            && (left.len() != right.len()
                || !left.bytes().zip(right.bytes()).all(|(x, y)| {
                    (x.is_ascii_alphabetic() && y.is_ascii_alphabetic())
                        || (x.is_ascii_digit() && y.is_ascii_digit())
                }))
        {
            return false;
        }
    }
    words.next().is_none()
}

fn matching_spans(doc: &StyledText, a: &Range<usize>, b: &Range<usize>) -> bool {
    let mut other = doc.borrowed_spans(b.clone());
    for (part, style, link) in doc.borrowed_spans(a.clone()) {
        let Some((r, s, l)) = other.next() else {
            return false;
        };
        if part.len() != r.len()
            || style.is_some_and(|s| s.transform != TextTransform::None)
            || style != s
            || link.is_some() != l.is_some()
        {
            return false;
        }
    }
    other.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorShapeCache, InlineLineMetrics, ListLayout, Rect, TextAreaLayout};
    use std::cell::Cell;
    use xrack_runtime::TextWrap;

    fn layout(
        doc: &StyledText,
        cache: &mut EditorShapeCache,
        width: f32,
    ) -> (TextAreaLayout, usize) {
        let calls = Cell::new(0usize);
        let glyphs = |range: Range<usize>| {
            doc.text()[range]
                .char_indices()
                .map(|(at, c)| {
                    (
                        at,
                        match c {
                            'W' => 13.,
                            'i' => 3.,
                            _ => 8.,
                        },
                    )
                })
                .collect::<Vec<_>>()
        };
        let layout = cache.layout(
            doc,
            Rect::new(0., 0., width, 190.),
            19.,
            TextWrap::WordWrap,
            &ListLayout::default(),
            |r| glyphs(r).iter().map(|x| x.1).sum(),
            |r| {
                calls.set(calls.get() + 1);
                VisualTextLine::deferred(&doc.text()[r.clone()], glyphs(r))
            },
            |_| InlineLineMetrics {
                above: 14.,
                below: 5.,
            },
        );
        (layout, calls.get())
    }

    #[test]
    fn resize_uses_matching_glyph_maps_and_checks_word_boundaries() {
        let samples = (0..128)
            .map(|n| format!("Boat {n:03} <b>North</b> dock, 清晨 مرحبا 👩‍💻"))
            .collect::<Vec<_>>()
            .join("<br>");
        let doc = StyledText::from_html(&samples).unwrap();
        let mut cache = EditorShapeCache::word_shaped();
        let (original, _) = layout(&doc, &mut cache, 600.);
        assert_eq!(original.lines.len(), 128);
        let (changed, n) = layout(&doc, &mut cache, 190.);
        let (reference, _) = layout(&doc, &mut EditorShapeCache::default(), 190.);
        assert!(changed == reference);
        assert!(changed.lines.len() >= 256);
        assert!(n <= 4, "reshaped {n} lines");
        for width in [600., 181., 89., 600., 47., 189., 96., 615., 190.] {
            let (again, _) = layout(&doc, &mut cache, width);
            let (cold, _) = layout(&doc, &mut EditorShapeCache::default(), width);
            assert!(again == cold, "at {width}");
        }
        assert!(original == layout(&doc, &mut EditorShapeCache::default(), 600.).0);
    }

    #[test]
    fn eviction_does_not_force_whole_document_reshaping_when_widening() {
        let data = (0..96)
            .map(|n| format!("Line {n:04} crossing the canal with 水面 and مرحبا"))
            .collect::<Vec<_>>()
            .join("\n");
        let doc = StyledText::from_plain_text(data);
        let mut cache = EditorShapeCache::word_shaped();
        let (small, _) = layout(&doc, &mut cache, 212.);
        assert!(small.lines.len() > 96);
        for width in [600., 254., 192., 402., 152., 602.] {
            for p in &mut cache.parts {
                p.wraps.clear();
                p.alternates.clear();
                p.measures.clear();
                p.words = None;
            }
            let (next, recomputed) = layout(&doc, &mut cache, width);
            let (reference, _) = layout(&doc, &mut EditorShapeCache::default(), width);
            assert!(next == reference, "mismatch at {width}");
            assert!(recomputed < 10, "shaped {recomputed} at width {width}");
        }
    }

    #[test]
    fn a_width_cycle_does_not_retain_duplicate_alternative_ranges() {
        use std::collections::HashSet;
        let text = (0..60)
            .map(|i| format!("Entry {i:04} at the 码头 with مرحبا and emoji 🚀"))
            .collect::<Vec<_>>()
            .join("\n");
        let doc = StyledText::from_plain_text(text);
        let mut cache = EditorShapeCache::word_shaped();
        for width in [
            608., 232., 630., 240., 620., 208., 660., 221., 690., 251., 644.,
        ] {
            let (warm, _) = layout(&doc, &mut cache, width);
            let (cold, _) = layout(&doc, &mut EditorShapeCache::default(), width);
            assert!(warm == cold, "width {width}");
            for part in &cache.parts {
                let mut spans = HashSet::new();
                for (range, _) in &part.alternates {
                    assert!(spans.insert(range.clone()));
                    assert!(
                        !cache.lines[part.lines.clone()]
                            .iter()
                            .any(|row| row.start - part.bytes.start == range.start
                                && row.len() == range.len())
                    );
                }
            }
        }
    }

    #[test]
    fn resizing_preserves_hard_ranges_across_crlf_empty_lines_and_edits() {
        let original = StyledText::from_plain_text(
            "a\r\n\r\nlong text that wraps at many widths\n\r中😀\n".repeat(16),
        );
        let at = original.text().find("long").unwrap() + 2;
        let changed = original.with_typed_text(at..at, "中", None).unwrap();
        let split = changed.with_typed_text(at..at, "\n", None).unwrap();
        let mut warm = EditorShapeCache::word_shaped();
        for value in [&original, &changed, &split, &changed, &original] {
            for width in [480., 112., 56., 507., 41., 480.] {
                let actual = layout(value, &mut warm, width).0;
                let fresh = layout(value, &mut EditorShapeCache::default(), width).0;
                assert!(actual == fresh, "incorrect hard range at {width}");
            }
        }
    }

    #[test]
    fn shared_rows_check_borrowed_styles_and_link_boundaries() {
        let doc = StyledText::from_html(concat!(
            "<p>Log <b>ABC</b> <a href='#a'>42</a></p>",
            "<p>Log <b>DEF</b> <a href='#b'>20</a></p>",
            "<p>Log <i>GHI</i> <a href='#b'>20</a></p>",
            "<p>Log <b>JKL</b> <a href='#b'>2</a>0</p>",
            "<p>Log <b>MNO</b> 20</p>",
        ))
        .unwrap();
        let parts = doc
            .text()
            .match_indices("Log")
            .map(|(i, _)| i..i + 10)
            .collect::<Vec<_>>();
        assert!(matching_spans(&doc, &parts[0], &parts[1]));
        for row in &parts[2..] {
            assert!(!matching_spans(&doc, &parts[0], row));
        }
        let shifted = doc.with_typed_text(1..1, "北", None).unwrap();
        let at = |i: usize| (parts[i].start + "北".len())..(parts[i].end + "北".len());
        assert!(!matching_spans(&shifted, &at(1), &at(2)));
        assert!(!matching_spans(&shifted, &at(1), &at(3)));
    }

    #[test]
    fn repeated_long_paragraphs_reuse_only_proven_word_breaks() {
        let text=(0..70).map(|n|{
            format!("The ferry {n:03} crosses the canal to meet the early train. The route {n:03} passes under the red bridge. Bring food and water before leaving the pier.")
        }).collect::<Vec<_>>().join("\n");
        let doc = StyledText::from_plain_text(text);
        let mut reused = EditorShapeCache::word_shaped();
        for w in [500., 315., 762., 300., 280., 136., 54., 500., 311.] {
            let (layout_a, _) = layout(&doc, &mut reused, w);
            assert!(
                layout_a == layout(&doc, &mut EditorShapeCache::default(), w).0,
                "{w}"
            );
        }
    }

    #[test]
    fn equal_total_width_is_insufficient_and_breaks_cannot_cut_substituted_words() {
        for (a, b) in [
            ("Wiiii", "iiiiW"),
            ("a---b", "ab cd"),
            ("door1", "doorA"),
            ("north", "south"),
        ] {
            let doc = StyledText::from_plain_text(
                format!("Row {a} here in port 123\nRow {b} here in port 123\n").repeat(24),
            );
            for width in [31., 37., 60., 82., 102., 113.] {
                let mut cache = EditorShapeCache::word_shaped();
                layout(&doc, &mut cache, 800.);
                assert!(
                    layout(&doc, &mut cache, width).0
                        == layout(&doc, &mut EditorShapeCache::default(), width).0,
                    "{a}/{b} at {width}"
                );
            }
        }
        assert!(!independent_prefix("WIDE 123 star", "WIDE 456 star", 7));
        assert!(!independent_prefix("אב 123 star", "אב 456 star", 11));
        assert!(!independent_prefix("Row A-B rest", "Row X-Y rest", 8));
        assert!(!independent_prefix(
            "Test A\u{301} rest",
            "Test B\u{301} rest",
            9
        ));
    }
}

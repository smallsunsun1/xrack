//! Inline content insets, paragraph ornaments and break opportunities.
//! Byte offsets remain offsets into the committed text. Nothing is inserted
//! in front of an indented line or between stretched words.
use super::label::{LabelPlan, PlannedLabelLine};
use crate::{Point, Rect, VisualTextLine};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use xrack_runtime::{Color, LayoutDirection, StyledText};

const QUOTE_GUTTER: f32 = 18.;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) struct Insets {
    pub left: f32,
    pub right: f32,
}

impl Insets {
    pub fn total(self) -> f32 {
        self.left + self.right
    }

    pub fn at(doc: &StyledText, offset: usize) -> Self {
        let lines = doc.paragraphs();
        let i = lines.partition_point(|p| p.end < offset);
        let Some(p) = lines.get(i).filter(|p| p.start <= offset) else {
            return Self::default();
        };
        let style = p.style;
        let mut result = Self {
            left: style.margin_left.pixels(),
            right: style.margin_right.pixels(),
        };
        let indent = if p.start == offset {
            style.first_line_indent.pixels()
        } else {
            0.
        };
        let quote = QUOTE_GUTTER * f32::from(style.quote_depth);
        if quote != 0. || indent != 0. {
            let rtl = style.direction.map_or_else(
                || {
                    unicode_bidi::get_base_direction(&doc.text()[p.start..p.end])
                        == unicode_bidi::Direction::Rtl
                },
                |dir| dir == LayoutDirection::RightToLeft,
            );
            let leading = if rtl {
                &mut result.right
            } else {
                &mut result.left
            };
            *leading = (*leading + indent).max(0.) + quote;
        }
        result
    }
}

/// Background and quote rails for one wrapped line. Bounds use the same
/// coordinates as text selection and caret rectangles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParagraphBand {
    pub bounds: Rect,
    pub background: Option<Color>,
    pub depth: u8,
    pub rtl: bool,
    pub rule: bool,
}

impl ParagraphBand {
    pub(super) fn for_line(document: &StyledText, offset: usize, bounds: Rect) -> Option<Self> {
        let p = document.paragraph_style_at(offset);
        if p.background.is_none() && p.quote_depth == 0 && !p.rule {
            return None;
        }
        let rtl = p.quote_depth > 0
            && document.paragraph_direction_at(offset, LayoutDirection::LeftToRight)
                == LayoutDirection::RightToLeft;
        let width = (bounds.width - p.margin_left.pixels() - p.margin_right.pixels()).max(0.);
        let rule = if p.rule {
            p.rule_width.preferred(width).unwrap_or(width).min(width)
        } else {
            width
        };
        Some(Self {
            bounds: Rect::new(
                bounds.x + p.margin_left.pixels() + (width - rule) * 0.5,
                bounds.y,
                rule,
                bounds.height,
            ),
            background: p.background,
            depth: p.quote_depth,
            rtl,
            rule: p.rule,
        })
    }

    pub fn rails(self) -> impl Iterator<Item = Rect> {
        (0..self.depth).filter_map(move |i| {
            let offset = f32::from(i) * QUOTE_GUTTER + 3.;
            let x = if self.rtl {
                self.bounds.width - offset - 2.
            } else {
                offset
            };
            (x >= 0. && x + 2. <= self.bounds.width).then_some(Rect::new(
                self.bounds.x + x,
                self.bounds.y,
                2.,
                self.bounds.height,
            ))
        })
    }

    pub fn separator(self) -> Option<Rect> {
        let leading = f32::from(self.depth) * QUOTE_GUTTER;
        (self.rule && self.bounds.width > leading).then_some(Rect::new(
            self.bounds.x + if self.rtl { 0. } else { leading },
            self.bounds.y + (self.bounds.height - 1.) * 0.5,
            self.bounds.width - leading,
            1.,
        ))
    }
}

pub(super) fn soft_end(text: &str, line: Range<usize>) -> bool {
    // Labels trim trailing whitespace, whereas an editor keeps it editable.
    // Look for actual content before the next hard break. Skip blank lines
    // first so a long run of spaces wrapping into many rows stays linear.
    !text[line.clone()].trim_start().is_empty()
        && text[line.end..]
            .chars()
            .take_while(|&c| !matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}'))
            .any(|c| !c.is_whitespace())
}

impl LabelPlan {
    /// Split only for painting. Observers count source lines, not the runs
    /// used to place their glyphs. A hard break or ellipsis ends the line.
    #[doc(hidden)]
    pub fn justify_for_paint(
        &mut self,
        text: &str,
        target: f32,
        mut shape: impl FnMut(&str) -> VisualTextLine,
    ) {
        if !target.is_finite() || target <= 0. {
            return;
        }
        let mut runs = Vec::with_capacity(self.lines.len());
        for line in self.lines.drain(..) {
            if !line.ellipsis && soft_end(text, line.range.clone()) {
                let part = &text[line.range.clone()];
                let mut visual = shape(part);
                if visual.justify(part, target) {
                    for (bytes, span) in visual.paint_runs(0..part.len()) {
                        runs.push(PlannedLabelLine {
                            range: line.range.start + bytes.start..line.range.start + bytes.end,
                            ellipsis: false,
                            origin: Point {
                                x: span.start,
                                y: line.origin.y,
                            },
                        });
                    }
                    continue;
                }
            }
            runs.push(line);
        }
        self.lines = runs;
    }
}

/// Prefer inter-word adjustment. Without spaces, expand only between
/// adjacent CJK graphemes. Never split a cluster, a number or a URL.
pub(super) fn gaps(text: &str) -> Vec<Range<usize>> {
    let mut slots = Vec::new();
    let tail = text.trim_end().len();
    let head = text.len() - text.trim_start().len();
    if head >= tail {
        return slots;
    }
    for (i, _) in text[head..tail].match_indices(' ') {
        slots.push(i + head..i + head + 1);
    }
    if !slots.is_empty() {
        return slots;
    }
    let mut prior = None;
    for (at, cluster) in text.grapheme_indices(true) {
        let ideographic = matches!(
            cluster.chars().next(),
            Some(
                '\u{3041}'..='\u{30ff}'
                | '\u{3400}'..='\u{9fff}'
                | '\u{ac00}'..='\u{d7a3}'
                | '\u{20000}'..='\u{323af}',
            )
        );
        if ideographic && let Some(index) = prior {
            slots.push(index..at);
        }
        prior = ideographic.then_some(at);
    }
    slots
}

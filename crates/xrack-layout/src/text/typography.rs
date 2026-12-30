//! Vertical geometry shared by display text, editors and accessibility.
//! Logical offsets grow downwards. A positive shift lowers the glyph baseline.
use crate::FontScale;
use std::ops::Range;
use xrack_runtime::{StyledText, TextBaseline, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineFontMetrics {
    pub size: f32,
    pub shift: f32,
}

impl InlineFontMetrics {
    pub fn resolve(style: &TextStyle, default_size: f32, scale: &FontScale) -> Self {
        let nominal = style.font_size.map_or_else(
            || {
                style.font_scale.map_or(default_size, |v| {
                    (default_size * v.factor()).clamp(1., 512.)
                })
            },
            |size| scale.layout_size(size.pixels()),
        );
        let (factor, offset) = match style.baseline {
            TextBaseline::Normal => (1.0, 0.0),
            TextBaseline::Subscript => (2.0 / 3.0, 0.2),
            TextBaseline::Superscript => (2.0 / 3.0, -0.36),
        };
        Self {
            size: (nominal * factor).max(1.0),
            shift: nominal * offset,
        }
    }

    /// Accommodate the actual face as well as the usual 1.4 em line box.
    pub fn line(self, ascent: f32, descent: f32) -> InlineLineMetrics {
        let ascent = ascent.max(0.);
        let below = (self.size * 1.4 - ascent).max(descent.abs());
        InlineLineMetrics {
            above: (ascent - self.shift).max(0.),
            below: (below + self.shift).max(0.),
        }
    }

    pub fn estimated_line(self) -> InlineLineMetrics {
        self.line(self.size * 0.8, self.size * 0.2)
    }
}

/// Approximate shapers do not return glyph clusters. Use complete
/// graphemes so composition marks and ZWJ sequences gain no internal gap.
pub(crate) fn spaced_advance(s: &str, style: &TextStyle, width: f32) -> f32 {
    use unicode_segmentation::UnicodeSegmentation;
    if style.word_spacing.is_none() && style.letter_spacing.is_none() {
        return width;
    }
    let letters = style.letter_spacing.map_or(0., |d| d.pixels());
    let words = style.word_spacing.map_or(0., |d| d.pixels());
    let delta = s
        .graphemes(true)
        .map(|g| {
            if matches!(g, " " | "\u{a0}" | "\u{3000}") {
                letters + words
            } else {
                letters
            }
        })
        .sum::<f32>();
    (width + delta).max(0.)
}

/// A line has one common baseline, even if individual runs move above or
/// below it. Empty lines and smaller runs retain the editor's base strut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineLineMetrics {
    pub above: f32,
    pub below: f32,
}
impl InlineLineMetrics {
    pub fn height(self) -> f32 {
        (self.above + self.below).max(1.)
    }
    pub(crate) fn for_range(
        document: &StyledText,
        range: &Range<usize>,
        base: Self,
        measure: &mut impl FnMut(&TextStyle) -> Self,
    ) -> Self {
        let mut line = base;
        let mut baseline_min = 0.0f32;
        let mut box_min = 0.0f32;
        for item in document.images_in(range.clone()) {
            if item.image.float().is_some() {
                continue;
            }
            if item.image.alignment().is_none() {
                baseline_min = baseline_min.max(item.image.height());
            }
            box_min = box_min.max(item.image.height());
        }
        line.above = line.above.max(baseline_min);
        let runs = document.runs();
        let first = runs.partition_point(|run| run.end <= range.start);
        for run in runs[first..].iter().take_while(|run| run.start < range.end) {
            let required = measure(&run.style);
            line.above = line.above.max(required.above);
            line.below = line.below.max(required.below);
        }
        let height = document
            .paragraph_style_at(range.start)
            .line_height
            .resolve(line.height());
        // Split leading on both sides of the common baseline. Inline
        // objects must still fit when the requested line height is small.
        // A centered or edge-aligned object expands the line box but
        // does not push the text baseline down to the object's bottom.
        let height = height.max(box_min);
        let above = (line.above + (height - line.height()) * 0.5).clamp(baseline_min, height);
        Self {
            above,
            below: height - above,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineBox {
    pub top: f32,
    pub metrics: InlineLineMetrics,
}
impl LineBox {
    pub fn bottom(self) -> f32 {
        self.top + self.metrics.height()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EditorMeasure, Point, Rect, Size, TextAreaMotion, TextEdit, TextMeasurer, TextPosition,
    };
    use xrack_runtime::{Node, TextOverflow, TextVerticalAlignment, TextWrap};

    struct Cells;
    impl TextMeasurer for Cells {
        fn measure(&mut self, text: &str, size: f32, _: f32) -> Size {
            Size::new(text.chars().count() as f32 * size * 0.5, size * 1.4)
        }
        fn font_size(&self, _: &Node) -> f32 {
            10.
        }
    }

    #[track_caller]
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.005, "{a} vs {b}")
    }

    fn formatted_plan(
        html: &str,
        width: f32,
        wrap: TextWrap,
    ) -> (StyledText, crate::TextAreaLayout, crate::StyledTextLayout) {
        let doc = StyledText::from_html(html).unwrap();
        let mut field = Node::new("TextArea", None);
        field.set_editable_styled_text(doc.clone());
        field.set_property("wrap", wrap.into());
        field.set_property("padding", xrack_runtime::Length(0.).into());
        let editor = Cells.measure_editor(
            &field,
            EditorMeasure {
                value: doc.text(),
                styles: Some(&doc),
                bounds: Rect::new(0., 0., width, 1000.),
                direction: None,
                caret: None,
                drag_scroll: None,
                completion: None,
            },
        );
        let mut label = Node::new("StyledText", None);
        label.set_property("text", doc.clone().into());
        label.set_property("wrap", wrap.into());
        let label = Cells
            .layout_styled_text(&label, Size::new(width, 1000.))
            .unwrap();
        (doc, editor, label)
    }

    #[test]
    fn no_wrap_obeys_hard_breaks_and_allows_horizontal_scroll_in_labels_and_editors() {
        for style in ["pre", "nowrap"] {
            let html = format!(
                "<p style='white-space:{style}'>abcdefghij</p><p style='white-space:pre-wrap'>abcdefghij</p>"
            );
            for wrap in [TextWrap::WordWrap, TextWrap::CharWrap] {
                let (doc, editor, label) = formatted_plan(&html, 26., wrap);
                assert_eq!(editor.lines[0], 0..10);
                assert!(editor.lines.len() >= 3 && editor.max_scroll.x > 0.);
                let head = &label.fragments[0];
                assert_eq!(head.text(&doc), "abcdefghij");
                assert!(head.bounds.width > 26.);
                assert!(editor.lines.iter().skip(1).all(|line| line.len() < 10));
                let plain = html.replace("pre-wrap", "pre").replace("nowrap", "pre");
                let (_, fixed, _) = formatted_plan(&plain, 26., wrap);
                assert_eq!(fixed.lines.as_ref(), &[0..10, 11..21]);
            }
        }
    }

    #[test]
    fn paragraph_insets_line_height_decorations_and_caret_share_one_plan() {
        let html = "<blockquote><p style='margin-left:6px;margin-right:4px;text-indent:12px;line-height:150%;background-color:red'>abcdefghi</p></blockquote><hr><p style='line-height:24px'>End</p>";
        let (doc, editor, label) = formatted_plan(html, 60., TextWrap::CharWrap);
        assert_eq!(doc.text(), "abcdefghi\n\nEnd");
        assert_eq!(editor.lines.as_ref(), &[0..4, 4..9, 10..10, 11..14]);
        near(editor.line_offset(0), 36.);
        near(editor.line_offset(1), 24.);
        near(editor.line_height_at(0), 21.);
        // Each side of the rule borders a paragraph with a 12px margin.
        near(editor.line_top(2), 54.);
        near(editor.line_top(3), 80.);
        near(editor.line_height_at(3), 24.);
        near(editor.content_height(), 104.);
        let compact = html.replace("<p style='", "<p style='margin:0;");
        let (_, compact_editor, compact_label) = formatted_plan(&compact, 60., TextWrap::CharWrap);
        near(compact_editor.line_top(2), 42.);
        near(compact_editor.content_height(), 80.);
        near(compact_label.metrics.height, 80.);
        near(label.metrics.height, editor.content_height());
        let bands = label.fragments.paragraph_bands();
        assert_eq!(bands.len(), 3);
        assert_eq!(bands[0].rails().count(), 1);
        assert!(bands[2].separator().is_some());
        assert_eq!(bands[1].background, Some(xrack_runtime::Color(0xff0000ff)));
        for (i, band) in bands.iter().enumerate() {
            assert_eq!(Some(*band), editor.paragraph_band(&doc, i));
        }
        for (i, r) in editor.lines.iter().enumerate() {
            if r.is_empty() {
                continue;
            }
            let f = label
                .fragments
                .iter()
                .find(|f| {
                    f.source_span()
                        .0
                        .is_some_and(|range| range.start == r.start)
                })
                .unwrap();
            near(f.bounds.x, editor.line_offset(i));
            near(f.bounds.y, editor.line_top(i));
        }
    }

    #[test]
    fn justified_plain_labels_reflow_at_exact_widths_without_changing_observed_lines() {
        use crate::{LabelPlan, LabelStyle, VisualTextLine};
        use xrack_runtime::TextHorizontalAlignment;
        for kind in ["Text", "Label"] {
            let mut node = Node::new(kind, None);
            node.set_property(
                "horizontal-alignment",
                TextHorizontalAlignment::Justify.into(),
            );
            node.set_property("wrap", TextWrap::CharWrap.into());
            let style = LabelStyle::for_node(&node, None);
            let hard = "aa bb  \r\naa bb\t";
            let mut fixed =
                LabelPlan::measured_text(hard, Size::new(60., 120.), 10., style, None, |s| {
                    s.len() as f32 * 5.
                });
            fixed.justify_for_paint(hard, 60., |_| panic!("hard break was stretched"));
            near(fixed.metrics.width, 25.);
            assert_eq!(fixed.lines.len(), 2);
            for source in [
                "aa bb cc dd\nend",
                "中文排版测试文段\nend",
                "אא בב גג דד\nend",
            ] {
                for width in [32., 34., 32.] {
                    let mut plan = LabelPlan::measured_text(
                        source,
                        Size::new(width, 120.),
                        10.,
                        style,
                        None,
                        |s| s.chars().count() as f32 * 5.,
                    );
                    let count = plan.lines.len();
                    assert_eq!(count, 3);
                    near(plan.size.width, width);
                    let visible = plan.lines[0].range.clone();
                    let second = plan.lines[1].clone();
                    let last = plan.lines[2].clone();
                    plan.justify_for_paint(source, width, |s| {
                        VisualTextLine::new(s, s.char_indices().map(|(i, _)| (i, 5.)))
                    });
                    assert_eq!(plan.metrics.lines, count);
                    assert!(plan.lines.len() > count);
                    let n = plan.lines.len() - 2;
                    assert_eq!(plan.lines[n], second);
                    assert_eq!(plan.lines[n + 1], last);
                    let first = &plan.lines[..n];
                    let content: String = first.iter().map(|l| &source[l.range.clone()]).collect();
                    assert_eq!(content, &source[visible]);
                    let right = first
                        .iter()
                        .map(|l| l.origin.x + source[l.range.clone()].chars().count() as f32 * 5.)
                        .fold(0., f32::max);
                    near(right, width);
                    if source.starts_with('א') {
                        near(second.origin.x, width - 25.);
                    }
                }
            }
        }
    }

    #[test]
    fn justified_cells_keep_natural_width_before_line_and_paragraph_separators() {
        let (doc, editor, label) = formatted_plan(
            "<table width='100%'><tr><td align='justify'><p>aa bb<br>cc dd</p><p>ee ff</p></td></tr></table>",
            120.,
            TextWrap::WordWrap,
        );
        assert!(doc.text().contains("aa bb\u{2028}cc dd\u{2029}ee ff"));
        assert_eq!(
            doc.paragraph_style_at(1).alignment,
            Some(xrack_runtime::TextHorizontalAlignment::Justify)
        );
        for part in ["aa bb", "cc dd", "ee ff"] {
            let start = doc.text().find(part).unwrap();
            let index = editor.lines.iter().position(|r| r.start == start).unwrap();
            near(editor.visual_line(index).unwrap().width(), 25.);
            let width = label
                .fragments
                .iter()
                .filter(|f| {
                    f.source_span()
                        .0
                        .is_some_and(|r| r.start >= start && r.start < start + part.len())
                })
                .map(|f| f.bounds.width)
                .sum();
            near(width, 25.);
        }
    }

    #[test]
    fn paragraph_justification_keeps_hit_selection_and_final_line_in_sync() {
        for text in ["aa bb cc dd", "中文排版测试文段"] {
            let html = format!("<p align='justify'>{text}</p>");
            let (doc, editor, mut label) = formatted_plan(&html, 32., TextWrap::CharWrap);
            let first = editor.visual_line(0).unwrap();
            near(first.width(), 31.);
            assert!(editor.visual_line(1).unwrap().width() < 31.);
            for cell in first.graphemes() {
                let hit = editor.hit(
                    doc.text(),
                    Point {
                        x: cell.leading + 0.1,
                        y: 5.,
                    },
                    Point::default(),
                    |_| 0.,
                );
                assert_eq!(hit.offset, cell.bytes.start);
            }
            near(first.selection_spans(0..editor.lines[0].end)[0].end, 31.);
            let last = label
                .fragments
                .iter()
                .take_while(|f| f.bounds.y == 0.)
                .last()
                .unwrap();
            near(last.bounds.x + last.bounds.width, 32.);
            label.shape_selection(&doc, |s, _| {
                crate::VisualTextLine::new(s, s.char_indices().map(|(at, _)| (at, 5.)))
            });
            let hit = label.selection_hit(Point { x: 31.9, y: 2. }).unwrap();
            assert_eq!(hit.offset, editor.lines[0].end);
        }
    }

    #[test]
    fn typography_mixed_editor_lines_share_caret_hit_test_paging_and_scroll() {
        let styled =
            StyledText::from_html("a<br><span style='font-size:30px'>ab</span><br>c<br>d").unwrap();
        let mut node = Node::new("TextArea", None);
        node.set_editable_styled_text(styled.clone());
        node.set_property("wrap", TextWrap::NoWrap.into());
        node.set_property("padding", xrack_runtime::Length(0.).into());
        let value = styled.text();
        let mut plan = Cells.measure_editor(
            &node,
            EditorMeasure {
                value,
                styles: Some(&styled),
                bounds: Rect::new(0., 0., 210., 35.),
                direction: None,
                caret: None,
                drag_scroll: None,
                completion: None,
            },
        );
        assert_eq!(&*plan.lines, &[0..1, 2..4, 5..6, 7..8]);
        near(plan.line_top(2), 56.);
        near(plan.line_height_at(1), 42.);
        near(plan.content_height(), 84.);
        near(plan.visual_line(1).unwrap().width(), 30.);
        let pos = TextPosition {
            offset: 3,
            trailing: false,
        };
        let pt = plan.caret_point(value, pos, |_| 0.);
        near(pt.x, 15.);
        near(pt.y, 14.);
        let hit = plan.hit(
            value,
            Point {
                x: pt.x + plan.area.x,
                y: plan.area.y + pt.y + 36.,
            },
            Point::default(),
            |_| 0.,
        );
        assert_eq!(hit.offset, 3);
        assert_eq!(plan.line_at_y(55.9), 1);
        assert_eq!(plan.line_at_y(56.), 2);
        assert_eq!(plan.visible_lines(Point { x: 0., y: 14. }), 1..2);
        let mut edit = TextEdit::default();
        plan.move_caret(value, &mut edit, TextAreaMotion::PageDown, false, |_| 0.);
        assert_eq!(edit.caret(value), 2);
        plan.move_caret(value, &mut edit, TextAreaMotion::PageDown, false, |_| 0.);
        assert_eq!(edit.caret(value), 5);
        let viewport = Rect::new(0., 0., plan.area.width, 42.);
        plan = plan.with_viewport(viewport);
        near(plan.max_scroll.y, 42.);
        near(plan.keep_visible(Point::default(), pt).y, 14.);
        assert_eq!(plan.visible_lines(Point { x: 0., y: 14. }), 1..2);
    }

    #[test]
    fn typography_label_uses_real_heights_for_alignment_elision_and_clipping() {
        let styled =
            StyledText::from_html("<span style='font-size:24px'>Big</span><br>next<br>end")
                .unwrap();
        let mut node = Node::new("StyledText", None);
        node.set_property("text", styled.into());
        node.set_property("vertical-alignment", TextVerticalAlignment::Bottom.into());
        let whole = Cells
            .layout_styled_text(&node, Size::new(240., 100.))
            .unwrap();
        near(whole.metrics.height, 61.6);
        near(whole.fragments[0].bounds.y, 38.4);
        near(whole.fragments[1].bounds.y, 72.);
        near(whole.fragments[0].bounds.width, 36.);
        let clipped = Cells
            .layout_styled_text(&node, Size::new(240., 40.))
            .unwrap();
        assert_eq!(clipped.metrics.lines, 2);
        assert!(clipped.metrics.truncated);
        node.set_property("overflow", TextOverflow::Elide.into());
        let elided = Cells
            .layout_styled_text(&node, Size::new(240., 40.))
            .unwrap();
        assert_eq!(elided.metrics.lines, 1);
        near(elided.metrics.height, 33.6);
        assert!(elided.metrics.truncated);
        assert!(elided.fragments.iter().any(|f| f.source_span().0.is_none()));
    }

    #[test]
    fn paragraph_alignment_uses_the_whole_wrapped_block_and_respects_direction() {
        use xrack_runtime::{LayoutDirection, ParagraphFormat, TextHorizontalAlignment as H};
        let original = StyledText::from_plain_text("abc def ghi jkl mno\nمرحبا\nend");
        let split = original.text().find('\n').unwrap();
        let doc = original
            .with_paragraph_format(0..split + 1, ParagraphFormat::Alignment(Some(H::Right)))
            .unwrap()
            .with_paragraph_format(
                split + 1..split + 1,
                ParagraphFormat::Alignment(Some(H::Start)),
            )
            .unwrap();
        let mut field = Node::new("TextEdit", None);
        field.set_editable_styled_text(doc.clone());
        field.set_property("padding", xrack_runtime::Length(0.).into());
        field.set_property("wrap", TextWrap::WordWrap.into());
        let measure = |direction| {
            Cells.measure_editor(
                &field,
                EditorMeasure {
                    value: doc.text(),
                    styles: Some(&doc),
                    bounds: Rect::new(0., 0., 45., 190.),
                    direction,
                    caret: None,
                    drag_scroll: None,
                    completion: None,
                },
            )
        };
        let natural = measure(None);
        let ltr = measure(Some(LayoutDirection::LeftToRight));
        let rtl = measure(Some(LayoutDirection::RightToLeft));
        assert!(natural.lines.len() > 3);
        for (index, range) in natural.lines.iter().enumerate() {
            let offset = natural.line_offset(index);
            let right = natural.area.width - 1. - natural.visual_line(index).unwrap().width();
            if range.start < split {
                near(offset, right);
                near(ltr.line_offset(index), right);
                near(rtl.line_offset(index), right);
            } else if range.start == split + 1 {
                near(offset, right);
                near(ltr.line_offset(index), 0.);
                near(rtl.line_offset(index), right);
            } else {
                near(offset, 0.);
                near(rtl.line_offset(index), right);
            }
        }
    }

    fn flow_pair(
        html: &str,
        width: f32,
    ) -> (StyledText, crate::TextAreaLayout, crate::StyledTextLayout) {
        let doc = StyledText::from_html_with_inline_images(html, |_| {
            Ok(xrack_runtime::ImageAsset::Loaded(
                xrack_runtime::LoadedImage::from_rgba8([1, 1], vec![255; 4]).unwrap(),
            ))
        })
        .unwrap();
        let mut field = Node::new("TextArea", None);
        field.set_editable_styled_text(doc.clone());
        field.set_property("wrap", TextWrap::CharWrap.into());
        field.set_property("padding", xrack_runtime::Length(0.).into());
        let editor = Cells.measure_editor(
            &field,
            EditorMeasure {
                value: doc.text(),
                styles: Some(&doc),
                bounds: Rect::new(0., 0., width, 1000.),
                direction: None,
                caret: None,
                drag_scroll: None,
                completion: None,
            },
        );
        let mut label = Node::new("StyledText", None);
        label.set_property("text", doc.clone().into());
        label.set_property("wrap", TextWrap::CharWrap.into());
        let label = Cells
            .layout_styled_text(&label, Size::new(width, 1000.))
            .unwrap();
        (doc, editor, label)
    }

    #[test]
    fn floating_images_reserve_only_the_lines_they_intersect() {
        for (side, x, left) in [("left", 0., 30.), ("right", 70., 0.)] {
            let html = format!(
                "<p style='margin:0'><a href='#x'><img src='p' width='30' height='36' align='{side}' alt='Photo'></a>{}</p>",
                "s".repeat(66)
            );
            let (doc, plan, label) = flow_pair(&html, 100.);
            let rect = plan.floating_image_at(0).unwrap();
            assert_eq!(rect, Rect::new(x, 0., 30., 36.));
            assert_eq!(
                plan.lines.as_ref(),
                &[0..17, 17..31, 31..45, 45..65, 65..69]
            );
            near(plan.content_height(), 70.);
            near(label.metrics.height, 70.);
            for i in 0..5 {
                near(plan.line_offset(i), if i < 3 { left } else { 0. });
                near(plan.line_top(i), 14. * i as f32);
            }
            let image = label
                .fragments
                .iter()
                .find(|f| f.source_span().0 == Some(0..3))
                .unwrap();
            assert_eq!(image.bounds, rect);
            assert_eq!(image.link(), Some(0));
            for (dx, offset) in [(2., 0), (24., 3)] {
                let point = Point { x: x + dx, y: 31. };
                assert_eq!(
                    plan.hit(doc.text(), point, Point::default(), |_| 0.).offset,
                    offset
                );
                assert_eq!(plan.line_at_point(point.x, point.y), 0);
            }
        }
    }

    #[test]
    fn floating_object_height_survives_the_last_line_and_narrow_widths() {
        let (doc, plan, label) =
            flow_pair("<img src='p' width=60 height=88 align=right alt=Map>", 96.);
        assert_eq!(plan.lines.len(), 1);
        assert_eq!(plan.lines[0], 0..doc.text().len());
        near(plan.content_height(), 88.);
        near(label.metrics.height, 88.);
        let (_, plan, _) = flow_pair("<img src='p' width=64 height=50 align=left>abc", 50.);
        assert_eq!(plan.lines[0], 0..3);
        assert!(plan.line_top(1) >= 50.);
        assert!(plan.max_scroll.x >= 14.);
    }

    #[test]
    fn adjacent_float_bands_survive_paragraph_edges_and_expire_independently() {
        let (_, plan, _) = flow_pair(
            "<p style='margin:0'><img src='a' width=20 height=36 align=left><img src='b' width=30 height=16 align=right>123</p><p style='margin:0'>abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ</p>",
            100.,
        );
        let pictures = plan.floating_images().collect::<Vec<_>>();
        assert_eq!(
            pictures,
            vec![
                (0, Rect::new(0., 0., 20., 36.)),
                (3, Rect::new(70., 0., 30., 16.))
            ]
        );
        assert_eq!(plan.lines[1].len(), 10);
        assert_eq!(plan.lines[2].len(), 16);
        assert_eq!(plan.lines[3].len(), 20);
        near(plan.line_offset(2), 20.);
        near(plan.line_offset(3), 0.);
    }

    #[test]
    fn left_and_right_tables_wrap_text_without_stealing_its_hit_regions() {
        for (side, x, left) in [("left", 0., 40.), ("right", 80., 0.)] {
            let source = format!(
                "<table width='40' cellpadding='0' style='float:{side}'><tr><td>A</td></tr><tr><td>B</td></tr></table><p style='margin:0'>{}</p>",
                "z".repeat(80)
            );
            let (doc, plan, label) = flow_pair(&source, 120.);
            let start = doc.text().find('z').unwrap();
            let body = plan.line_index(TextPosition {
                offset: start,
                trailing: false,
            });
            let cell_index = plan.line_index(TextPosition {
                offset: doc.text().find('A').unwrap(),
                trailing: false,
            });
            let (cell, _) = plan.table_cell_rect(cell_index).unwrap();
            near(cell.x, x);
            near(cell.width, 40.);
            near(plan.line_top(body), 0.);
            near(plan.line_offset(body), left);
            // The two bordered rows occupy 32px. Three 14px lines touch them.
            near(cell.height, 16.);
            near(plan.line_offset(body + 2), left);
            near(plan.line_offset(body + 3), 0.);
            assert_eq!(plan.lines[body].len(), 16);
            assert_eq!(plan.lines[body + 2].len(), 16);
            assert_eq!(plan.lines[body + 3].len(), 24);
            assert_eq!(plan.line_at_point(x + 2., 17.), cell_index + 1);
            assert_eq!(plan.line_at_point(left + 4., 17.), body + 1);
            near(plan.content_height(), label.metrics.height);
            near(label.fragments.table_frames().next().unwrap().bounds.x, x);
        }
    }

    #[test]
    fn floating_content_in_table_cells_uses_an_independent_coordinate_system() {
        let source = "<table width='200' cellpadding='3'><tr><td>First</td><td><p style='margin:0'><img src='a' alt='A' width='32' height='52' style='float:right'>Go</p></td></tr></table><p style='margin:0'>Done</p>";
        let (doc, plan, label) = flow_pair(source, 200.);
        let at = doc.text().find('\u{fffc}').unwrap();
        let picture = plan.floating_image_at(at).unwrap();
        let line = plan.line_index(TextPosition {
            offset: at,
            trailing: false,
        });
        let (cell, _) = plan.table_cell_rect(line).unwrap();
        near(picture.x + picture.width, cell.x + cell.width - 3.);
        near(picture.y, cell.y + 3.);
        assert!(cell.height >= 58.);
        let next = plan.line_index(TextPosition {
            offset: doc.text().find("Done").unwrap(),
            trailing: false,
        });
        near(plan.line_top(next), cell.y + cell.height);
        near(plan.line_offset(next), 0.);
        near(plan.content_height(), label.metrics.height);
    }

    #[test]
    fn inline_image_width_height_caret_and_bidi_share_one_geometry() {
        let value = StyledText::from_html_with_inline_images(
            "AB<img src='p' width='31' height='42' alt='Leaf'>D",
            |_| {
                Ok(xrack_runtime::ImageAsset::Loaded(
                    xrack_runtime::LoadedImage::from_rgba8([1, 1], vec![255; 4]).unwrap(),
                ))
            },
        )
        .unwrap();
        let mut node = Node::new("TextArea", None);
        node.set_editable_styled_text(value.clone());
        node.set_property("padding", xrack_runtime::Length(0.).into());
        node.set_property("wrap", TextWrap::WordWrap.into());
        let measure = |width: f32| {
            Cells.measure_editor(
                &node,
                EditorMeasure {
                    value: value.text(),
                    styles: Some(&value),
                    bounds: Rect::new(0., 0., width, 200.),
                    direction: None,
                    caret: None,
                    drag_scroll: None,
                    completion: None,
                },
            )
        };
        let plan = measure(200.);
        near(plan.line_baseline(0).unwrap(), 42.);
        near(plan.content_height(), 48.);
        near(plan.visual_line(0).unwrap().width(), 46.);
        let edges = |at| {
            plan.caret_point(
                value.text(),
                TextPosition {
                    offset: at,
                    trailing: false,
                },
                |_| 0.,
            )
            .x
        };
        near(edges(5) - edges(2), 31.);
        for (x, at) in [(14., 2), (39., 5)] {
            assert_eq!(
                plan.hit(value.text(), Point { x, y: 3. }, Point::default(), |_| 0.)
                    .offset,
                at
            );
        }
        let narrow = measure(35.);
        assert!(narrow.lines.len() > 1);
        assert!(narrow.lines.iter().any(|r| r.start <= 2 && 5 <= r.end));
        let mut label = Node::new("StyledText", None);
        label.set_property("text", value.clone().into());
        let whole = Cells
            .layout_styled_text(&label, Size::new(200., 125.))
            .unwrap();
        near(whole.metrics.width, 46.);
        near(whole.metrics.height, 48.);
        let object = whole
            .fragments
            .iter()
            .find(|f| f.source_span().0 == Some(2..5))
            .unwrap();
        near(object.bounds.width, 31.);
        near(object.bounds.x, 10.);
    }

    #[test]
    fn vertical_object_alignment_separates_the_text_baseline_from_the_object_bottom() {
        use xrack_runtime::{InlineImage, LoadedImage, TextVerticalAlignment::*};
        let pixel = LoadedImage::from_rgba8([1, 1], vec![255; 4]).unwrap();
        let base = InlineLineMetrics {
            above: 10.,
            below: 4.,
        };
        for (alignment, expected) in [
            (None, 40.),
            (Some(Top), 23.),
            (Some(Center), 23.),
            (Some(Bottom), 23.),
        ] {
            let picture =
                InlineImage::new(xrack_runtime::Image::Loaded(pixel.clone()), "", 40., 40.)
                    .unwrap()
                    .with_alignment(alignment);
            let doc = StyledText::from_inline_image(picture.clone());
            let line =
                InlineLineMetrics::for_range(&doc, &(0..doc.text().len()), base, &mut |_| base);
            near(line.above, expected);
            near(picture.bottom(line.above, line.height()), 40.);
        }
        for (alignment, expected) in [
            (None, 10.),
            (Some(Top), 8.),
            (Some(Center), 11.),
            (Some(Bottom), 14.),
        ] {
            let picture = InlineImage::new(xrack_runtime::Image::Loaded(pixel.clone()), "", 8., 8.)
                .unwrap()
                .with_alignment(alignment);
            near(picture.bottom(base.above, base.height()), expected);
        }
    }

    #[test]
    fn cell_alignment_paragraph_rules_and_relative_sizes_match_editor_and_label() {
        let html = "<p>A</p><hr width='50%'><table width='100%' cellpadding='2'><tr bgcolor='#bada55'><td>top<br>two<br>three</td><td valign='middle'>Mid</td><td style='vertical-align:bottom'>End</td></tr></table>";
        let (doc, editor, label) = formatted_plan(html, 240., TextWrap::WordWrap);
        let line = |s: &str| {
            editor
                .lines
                .iter()
                .position(|r| r.start == doc.text().find(s).unwrap())
                .unwrap()
        };
        near(
            editor.line_top(line("Mid")),
            editor.line_top(line("two")) - 2.,
        );
        near(
            editor.line_top(line("End")),
            editor.line_top(line("three")) - 2.,
        );
        let frames = label.fragments.table_frames().collect::<Vec<_>>();
        assert!(
            frames
                .iter()
                .all(|frame| frame.background == Some(xrack_runtime::Color(0xbada55ff)))
        );
        let rule = editor.paragraph_band(&doc, 1).unwrap().separator().unwrap();
        near(rule.x, 60.);
        near(rule.width, 120.);
        let value = StyledText::from_html("<big>larger</big>").unwrap();
        let style = &value.runs()[0].style;
        near(
            InlineFontMetrics::resolve(style, 20., &FontScale::default()).size,
            24.,
        );
        near(
            InlineFontMetrics::resolve(style, 15., &FontScale::default()).size,
            18.,
        );
    }

    #[test]
    fn nested_cells_hit_the_innermost_row_and_keep_local_bounds_after_resize() {
        let source = r#"<table width="100%" cellpadding="5"><tr><td>Outer<table width="100%" cellpadding="3"><tr><td rowspan="2">Left</td><td><p align="right">Up</p><p style="margin-top:7px;background-color:red">here</p></td></tr><tr><td>Below</td></tr></table>After</td><td>Far</td></tr></table>"#;
        for width in [264., 180., 139.] {
            let (doc, area, label) = formatted_plan(source, width, TextWrap::WordWrap);
            let frames = label.fragments.table_frames().collect::<Vec<_>>();
            assert_eq!(frames.len(), 5);
            assert_eq!(
                frames,
                (0..area.lines.len())
                    .filter_map(|i| area.table_frame(i))
                    .collect::<Vec<_>>()
            );
            near(area.content_height(), label.metrics.height);
            let parent = frames[0].bounds;
            let right = frames[4].bounds;
            near(parent.x + parent.width, right.x);
            for f in &frames[1..4] {
                assert!(f.bounds.x >= parent.x + 4.99);
                assert!(f.bounds.y > parent.y + 5.);
                assert!(f.bounds.x + f.bounds.width <= right.x - 4.99);
                assert!(f.bounds.y + f.bounds.height < parent.y + parent.height - 5.);
            }
            near(
                frames[1].bounds.height,
                frames[2].bounds.height + frames[3].bounds.height,
            );
            for (i, range) in area.lines.iter().enumerate().filter(|(_, r)| !r.is_empty()) {
                let x = area.line_offset(i) + 0.1;
                assert_eq!(
                    area.line_at_point(x, area.line_top(i) + 2.),
                    i,
                    "{:?}",
                    &doc.text()[range.clone()]
                );
            }
            let find = |s: &str| {
                area.lines
                    .iter()
                    .position(|r| r.start == doc.text().find(s).unwrap())
                    .unwrap()
            };
            assert!(
                area.line_top(find("After"))
                    >= frames[3].bounds.y + frames[3].bounds.height - 0.001
            );
            assert!(area.line_top(find("here")) - area.line_top(find("Up")) >= 20.99);
            let band = area.paragraph_band(&doc, find("here")).unwrap();
            near(band.bounds.x, frames[2].bounds.x + 3.);
            near(band.bounds.width, frames[2].bounds.width - 6.);
        }
    }

    #[test]
    fn fractional_cell_padding_never_wraps_a_word_that_sized_its_column() {
        let doc = StyledText::table(2, 2)
            .unwrap()
            .with_typed_text(1..1, "North", None)
            .unwrap();
        for wrap in [TextWrap::WordWrap, TextWrap::CharWrap] {
            let lines = |width| {
                crate::TextAreaLayout::wrap_document(&doc, width, 16., wrap, |bytes| {
                    bytes.len() as f32 * 16. * 0.55
                })
                .0
            };
            assert_eq!(lines(346.)[1], 1..6);
            assert!(lines(60.)[1].end < 6);
        }
    }

    #[test]
    fn table_boundaries_keep_hit_and_caret_positions_without_extra_empty_rows() {
        let html = r#"<table width="100%" cellpadding="4"><tr><td><table width="100%" cellpadding="3"><tr><td>X</td></tr></table></td><td>Y</td></tr></table>"#;
        let (doc, area, label) = formatted_plan(html, 220., TextWrap::WordWrap);
        let cells = label.fragments.table_frames().collect::<Vec<_>>();
        let (outer, inner, right) = (cells[0].bounds, cells[1].bounds, cells[2].bounds);
        near(outer.y, 0.);
        near(inner.y, 4.);
        near(inner.x, 4.);
        near(outer.height, inner.height + 8.);
        near(outer.height, area.content_height());
        near(outer.height, label.metrics.height);
        assert_eq!(area.visual_row_count(), 1);
        assert_eq!(label.metrics.lines, 1);
        assert!(!label.metrics.truncated);
        let byte = doc.text().find('X').unwrap();
        let before_inner = byte - '\u{2029}'.len_utf8();
        let after_inner = byte + 1 + '\u{2029}'.len_utf8();
        for (pos, x, y) in [
            (0, 0., 0.),
            (before_inner, inner.x, inner.y),
            (
                after_inner,
                inner.x + inner.width,
                inner.y + inner.height - 14.,
            ),
            (
                doc.text().len(),
                right.x + right.width,
                right.y + right.height - 14.,
            ),
        ] {
            let at = TextPosition {
                offset: pos,
                trailing: false,
            };
            let point = area.caret_point(doc.text(), at, |_| 0.);
            near(point.x, x);
            near(point.y, y);
            let hit = area.hit(doc.text(), Point { x, y: y + 1. }, Point::default(), |_| 0.);
            assert_eq!(hit.offset, pos, "boundary at {point:?}");
        }
        // A genuinely empty cell and an authored blank line still need a
        // normal line box. Typing before or after the grid is independent.
        let (_, blank, _) = formatted_plan(
            "<table><tr><td></td></tr></table>",
            160.,
            TextWrap::WordWrap,
        );
        assert!(blank.content_height() >= 14.);
        for value in [format!("Before{html}"), format!("{html}After")] {
            let (_, placed, _) = formatted_plan(&value, 220., TextWrap::WordWrap);
            near(placed.content_height(), area.content_height() + 14.);
        }
    }

    #[test]
    fn interior_table_boundaries_keep_an_authored_blank_and_a_following_paragraph() {
        let grid = "<table width='80%' cellpadding='3'><tr><td>One</td></tr></table>";
        let (_, single, _) = formatted_plan(grid, 200., TextWrap::WordWrap);
        let height = single.content_height();
        let html = format!("{grid}<p style='margin:0'>Body</p>{grid}");
        let (doc, plan, label) = formatted_plan(&html, 200., TextWrap::WordWrap);
        assert_eq!(plan.visual_row_count(), 3);
        assert_eq!(label.metrics.lines, 3);
        near(plan.content_height(), height * 2. + 14.);
        near(label.metrics.height, plan.content_height());
        let body = doc.text().find("Body").unwrap();
        let i = plan.lines.iter().position(|r| r.start == body).unwrap();
        near(plan.line_top(i), height);
        let after = format!(
            "{grid}<p style='margin:0;-qt-paragraph-type:empty'><br></p><p style='margin:0'>After</p>"
        );
        let (doc, plan, label) = formatted_plan(&after, 200., TextWrap::WordWrap);
        assert!(doc.text().ends_with("\n\nAfter"));
        near(plan.content_height(), height + 28.);
        near(label.metrics.height, plan.content_height());
        assert_eq!(plan.visual_row_count(), 3);
    }

    #[test]
    fn collapsed_borders_resolve_each_neighbor_on_a_spanning_edge_once() {
        use crate::{CellBorders, CellSide};
        let source = r##"<table cellspacing="12" style="border-collapse:collapse;border:2px dashed #315a2e"><tr><td rowspan="2" style="border-right:4px double red">A</td><td style="border-left:2px dashed blue">B</td></tr><tr><td style="border-left:6px dotted lime">C</td></tr></table>"##;
        let (_, editor, label) = formatted_plan(source, 250., TextWrap::WordWrap);
        let frames = label.fragments.table_frames().collect::<Vec<_>>();
        assert_eq!(frames.len(), 3);
        assert_eq!(
            editor
                .lines
                .iter()
                .enumerate()
                .filter_map(|(i, _)| editor.table_frame(i))
                .collect::<Vec<_>>(),
            frames
        );
        let [a, b, c] = [frames[0], frames[1], frames[2]];
        near(a.bounds.x + a.bounds.width, b.bounds.x);
        near(b.bounds.y + b.bounds.height, c.bounds.y);
        let CellBorders::Segments(aa) = a.borders else {
            panic!("missing shared lines")
        };
        let CellBorders::Segments(bb) = b.borders else {
            panic!("missing shared lines")
        };
        let CellBorders::Segments(cc) = c.borders else {
            panic!("missing shared lines")
        };
        let right = aa.iter().find(|s| s.side == CellSide::Right).unwrap();
        near(right.start, 0.);
        near(right.end, b.bounds.height);
        assert_eq!(right.border.color, Some(xrack_runtime::Color(0xff0000ff)));
        assert!(!bb.iter().any(|s| s.side == CellSide::Left));
        assert!(bb.iter().any(|s| s.side == CellSide::Bottom));
        assert!(!cc.iter().any(|s| s.side == CellSide::Top));
        let left = cc.iter().find(|s| s.side == CellSide::Left).unwrap();
        near(left.border.pixels(), 6.);
        near(left.end, c.bounds.height);
    }

    #[test]
    fn rich_table_wraps_preserve_spanned_hit_targets_and_per_line_placement() {
        let html = r##"<table width="100%" border="2" cellpadding="4" cellspacing="3"><tr><td rowspan="2" bgcolor="red" width="40%">abc def ghi<br>last</td><td>upper</td></tr><tr><td>lower</td></tr><tr><td colspan="2">wide</td></tr></table>"##;
        let (doc, editor, label) = formatted_plan(html, 90., TextWrap::WordWrap);
        let frames = label.fragments.table_frames().collect::<Vec<_>>();
        assert_eq!(frames.len(), 4);
        let left = frames[0];
        near(left.bounds.width, 36.);
        near(frames[1].bounds.x, 39.);
        near(frames[3].bounds.width, 90.);
        near(
            frames[1].bounds.y + frames[1].bounds.height + 3.,
            frames[2].bounds.y,
        );
        near(
            frames[2].bounds.y + frames[2].bounds.height,
            left.bounds.y + left.bounds.height,
        );
        assert_eq!(left.background, Some(xrack_runtime::Color(0xff0000ff)));
        let crate::CellBorders::Uniform(edge) = left.borders else {
            panic!("expected uniform border")
        };
        near(edge.pixels(), 2.);
        assert_eq!(editor.visual_row_count(), 3);
        assert!(editor.lines.len() > 7);
        assert_eq!(
            editor
                .lines
                .iter()
                .enumerate()
                .filter_map(|(i, _)| editor.table_frame(i))
                .collect::<Vec<_>>(),
            frames
        );
        near(editor.content_height(), label.metrics.height);
        for (i, range) in editor
            .lines
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.is_empty())
        {
            let pt = Point {
                x: editor.line_offset(i) + 0.1,
                y: editor.line_top(i) + 1.,
            };
            assert_eq!(editor.line_at_point(pt.x, pt.y), i, "{range:?}");
            assert_eq!(
                editor.hit(doc.text(), pt, Point::default(), |_| 0.).offset,
                range.start
            );
            let y = editor.line_top(i);
            let visible = editor
                .clone()
                .with_viewport(Rect::new(0., 0., 90., 8.))
                .visible_lines(Point { x: 0., y });
            assert!(visible.contains(&i));
        }
        let mut edit = TextEdit::default();
        let upper = doc.text().find("upper").unwrap();
        edit.place_caret(
            doc.text(),
            TextPosition {
                offset: upper,
                trailing: false,
            },
            false,
        );
        editor.move_caret(doc.text(), &mut edit, TextAreaMotion::Down, false, |_| 0.);
        assert_eq!(edit.caret(doc.text()), doc.text().find("lower").unwrap());
        editor.move_caret(doc.text(), &mut edit, TextAreaMotion::Up, false, |_| 0.);
        assert_eq!(edit.caret(doc.text()), upper);
        let (_, unwrapped, _) = formatted_plan(html, 90., TextWrap::NoWrap);
        assert!(unwrapped.lines.len() < editor.lines.len());
        assert!(unwrapped.max_scroll.x > 0.);
    }

    #[test]
    fn rich_table_layout_shares_grid_width_hit_regions_and_vertical_movement() {
        use xrack_runtime::Length;
        let doc=StyledText::from_html(r##"<table><tr><th>A</th><th>B</th></tr><tr><td>very long name</td><td><a href="#n"><span style="font-size:21px">8</span></a></td></tr></table>"##).unwrap();
        let value = doc.text();
        let mut node = Node::new("TextArea", None);
        node.set_editable_styled_text(doc.clone());
        node.set_property("padding", Length(0.).into());
        node.set_property("wrap", TextWrap::WordWrap.into());
        let measure = |width: f32| {
            Cells.measure_editor(
                &node,
                EditorMeasure {
                    value,
                    styles: Some(&doc),
                    bounds: Rect::new(0., 0., width, 200.),
                    direction: None,
                    caret: None,
                    drag_scroll: None,
                    completion: None,
                },
            )
        };
        let plan = measure(280.);
        assert_eq!(plan.visual_row_count(), 2);
        assert_eq!(plan.lines.len(), 6);
        let cells = (1..=4)
            .map(|i| plan.table_cell_rect(i).unwrap())
            .collect::<Vec<_>>();
        assert!(cells[0].1 && cells[1].1 && !cells[2].1 && !cells[3].1);
        near(cells[0].0.x, cells[2].0.x);
        near(cells[1].0.x, cells[3].0.x);
        near(cells[0].0.y, cells[1].0.y);
        near(cells[0].0.width, cells[2].0.width);
        near(cells[2].0.height, cells[3].0.height);
        assert!(cells[3].0.height > cells[0].0.height + 10.);
        assert!(cells[0].0.width > 70.);
        for (line, name) in [(1, "A"), (2, "B"), (3, "very long name"), (4, "8")] {
            let range = plan.lines[line].clone();
            assert_eq!(&value[range.clone()], name);
            let point = plan.caret_point(
                value,
                TextPosition {
                    offset: range.start,
                    trailing: false,
                },
                |_| 0.,
            );
            let hit = plan.hit(
                value,
                Point {
                    x: point.x + 1.,
                    y: point.y + 5.,
                },
                Point::default(),
                |_| 0.,
            );
            assert_eq!(hit.offset, range.start, "{name}");
        }
        let mut edit = TextEdit::default();
        edit.place_caret(
            value,
            TextPosition {
                offset: plan.lines[2].start,
                trailing: false,
            },
            false,
        );
        plan.move_caret(value, &mut edit, TextAreaMotion::Down, false, |_| 0.);
        assert_eq!(edit.caret(value), plan.lines[4].start);
        plan.move_caret(value, &mut edit, TextAreaMotion::Up, false, |_| 0.);
        assert_eq!(edit.caret(value), plan.lines[2].start);
        let mut label = Node::new("StyledText", None);
        label.set_property("text", doc.clone().into());
        label.set_property("wrap", TextWrap::WordWrap.into());
        let whole = Cells
            .layout_styled_text(&label, Size::new(280., 200.))
            .unwrap();
        assert_eq!(whole.fragments.table_cells().collect::<Vec<_>>(), cells);
        assert_eq!(whole.metrics.lines, plan.visual_row_count());
        near(whole.metrics.height, plan.content_height());
        let narrow = measure(55.);
        assert!(narrow.max_scroll.x <= 1.);
        assert!(narrow.content_height() > plan.content_height());
        let last_cell = narrow
            .lines
            .iter()
            .position(|r| r.start == plan.lines[4].start)
            .unwrap();
        assert!(last_cell > 4);
        assert_eq!(narrow.visual_row_count(), plan.visual_row_count());
        let scroll = Point {
            x: narrow.max_scroll.x,
            y: 0.,
        };
        let hit = narrow.hit(
            value,
            Point {
                x: narrow.line_offset(last_cell) - scroll.x + 1.,
                y: narrow.line_top(last_cell) + 3.,
            },
            scroll,
            |_| 0.,
        );
        assert_eq!(hit.offset, plan.lines[4].start);
        label.set_property("max-lines", 1_i64.into());
        let clipped = Cells
            .layout_styled_text(&label, Size::new(280., 200.))
            .unwrap();
        assert!(clipped.metrics.truncated);
        assert_eq!(clipped.fragments.table_cells().count(), 2);
        assert_eq!(clipped.metrics.lines, 1);
    }

    #[test]
    fn paragraph_direction_reorders_whole_clusters_links_and_list_gutters() {
        use xrack_runtime::{LayoutDirection::*, Length, ParagraphFormat};
        let natural = StyledText::from_html(
            r##"<ul><li><a href="#latin">AX</a> 12 <a href="#rtl">شرق</a></li></ul>"##,
        )
        .unwrap();
        let rtl = natural
            .with_paragraph_format(0..0, ParagraphFormat::Direction(Some(RightToLeft)))
            .unwrap();
        let measure = |doc: &StyledText| {
            let mut node = Node::new("TextArea", None);
            node.set_editable_styled_text(doc.clone());
            node.set_property("padding", Length(0.).into());
            Cells.measure_editor(
                &node,
                EditorMeasure {
                    value: doc.text(),
                    styles: Some(doc),
                    bounds: Rect::new(0., 0., 200., 80.),
                    direction: None,
                    caret: None,
                    drag_scroll: None,
                    completion: None,
                },
            )
        };
        let normal = measure(&natural);
        let forced = measure(&rtl);
        let line = forced.visual_line(0).unwrap();
        let first = &line.graphemes()[0];
        let last = line.graphemes().last().unwrap();
        assert!(line.is_rtl() && !normal.visual_line(0).unwrap().is_rtl());
        assert!(first.leading > last.leading && !first.rtl && last.rtl);
        near(line.width(), normal.visual_line(0).unwrap().width());
        assert!(
            forced.line_offset(0) > 110.
                && forced.list_marker(0).unwrap().1 > forced.line_offset(0) + line.width()
        );
        for cell in line.graphemes() {
            let x = cell.leading * 0.75 + cell.trailing * 0.25;
            let hit = forced.hit(
                rtl.text(),
                Point {
                    x: x + forced.area.x + forced.line_offset(0),
                    y: forced.area.y + 4.,
                },
                Point::default(),
                |_| 0.,
            );
            assert_eq!(hit.offset, cell.bytes.start);
        }
        let mut node = Node::new("StyledText", None);
        node.set_property("text", rtl.clone().into());
        let label = Cells
            .layout_styled_text(&node, Size::new(200., 80.))
            .unwrap();
        let left = |id| {
            label
                .fragments
                .iter()
                .find(|f| f.link() == Some(id))
                .unwrap()
                .bounds
                .x
        };
        assert!(left(0) > left(1));
        assert!(
            label
                .fragments
                .iter()
                .last()
                .unwrap()
                .list_marker()
                .is_some()
        );
        let emoji = "A 👩‍💻 e\u{301} 👋";
        let line = crate::VisualTextLine::new(emoji, emoji.char_indices().map(|(at, _)| (at, 2.)))
            .with_base_direction(emoji, Some(RightToLeft));
        assert_eq!(line.graphemes().len(), 7);
    }

    #[test]
    fn paragraph_spacing_moves_both_surfaces_and_hit_tests_the_nearest_visible_line() {
        let value=StyledText::from_html("<p style='margin-top:22px;margin-bottom:20px'>AA BB</p><p style='margin-top:10px;margin-bottom:30px'>C</p>").unwrap();
        let mut node = Node::new("TextArea", None);
        node.set_editable_styled_text(value.clone());
        node.set_property("padding", xrack_runtime::Length(0.).into());
        node.set_property("wrap", TextWrap::WordWrap.into());
        let plan = Cells.measure_editor(
            &node,
            EditorMeasure {
                value: value.text(),
                styles: Some(&value),
                bounds: Rect::new(0., 0., 22., 32.),
                direction: None,
                caret: None,
                drag_scroll: None,
                completion: None,
            },
        );
        assert_eq!(plan.lines.len(), 3);
        for (line, y) in [(0, 0.), (1, 14.), (2, 48.)] {
            near(plan.line_top(line), y);
            near(plan.line_height_at(line), 14.);
        }
        near(plan.content_height(), 62.);
        near(plan.max_scroll.y, 30.);
        assert_eq!(plan.line_at_y(37.), 1);
        assert_eq!(plan.line_at_y(39.), 2);
        let point = plan.caret_point(
            value.text(),
            TextPosition {
                offset: 6,
                trailing: false,
            },
            |_| 0.,
        );
        near(point.y, 48.);
        let mut label = Node::new("StyledText", None);
        label.set_property("text", value.clone().into());
        label.set_property("wrap", TextWrap::WordWrap.into());
        let whole = Cells
            .layout_styled_text(&label, Size::new(22., 125.))
            .unwrap();
        near(whole.metrics.height, 62.);
        near(whole.fragments.iter().last().unwrap().bounds.y, 48.);
        let clipped = Cells
            .layout_styled_text(&label, Size::new(22., 45.))
            .unwrap();
        assert_eq!(clipped.metrics.lines, 2);
        assert!(clipped.metrics.truncated);
    }

    #[test]
    fn structured_lists_markers_have_no_caret_slots_and_repeat_only_on_hard_breaks() {
        use xrack_runtime::{Length, ListMarker};
        let value = StyledText::from_html(
            "<ol start='9'><li>abc def ghi jkl</li><li>ab</li><li>مرحبا</li></ol>",
        )
        .unwrap();
        let mut node = Node::new("TextArea", None);
        node.set_editable_styled_text(value.clone());
        node.set_property("padding", Length(0.).into());
        node.set_property("wrap", TextWrap::WordWrap.into());
        let plan = Cells.measure_editor(
            &node,
            EditorMeasure {
                value: value.text(),
                styles: Some(&value),
                bounds: Rect::new(0., 0., 52., 220.),
                direction: None,
                caret: None,
                drag_scroll: None,
                completion: None,
            },
        );
        assert!(plan.lines.len() > 3);
        let markers: Vec<_> = (0..plan.lines.len())
            .filter_map(|i| plan.list_marker(i).map(|(marker, x)| (i, marker, x)))
            .collect();
        assert_eq!(markers.len(), 3);
        let [(first, nine, x1), (second, ten, x2), (third, eleven, x3)] =
            markers.try_into().unwrap();
        assert_eq!(
            (first, nine, ten, eleven),
            (
                0,
                ListMarker::Numbered(9),
                ListMarker::Numbered(10),
                ListMarker::Numbered(11)
            )
        );
        assert!(second > 1 && x1 > x2 && x2 >= 0.);
        let gutter = plan.line_offset(first);
        for i in 0..=second {
            near(plan.line_offset(i), gutter);
            assert!(plan.content_line_width(i) <= plan.area.width + 0.01);
        }
        assert!(x3 > plan.line_offset(third) + plan.visual_line(third).unwrap().width());
        let at = plan.hit(
            value.text(),
            Point {
                x: plan.area.x + x1,
                y: plan.area.y + 1.,
            },
            Point::default(),
            |_| 0.,
        );
        assert_eq!(at.offset, 0);
        near(plan.caret_point(value.text(), at, |_| 0.).x, gutter);
        let mut label = Node::new("StyledText", None);
        label.set_property("text", value.clone().into());
        label.set_property("wrap", TextWrap::WordWrap.into());
        let measured = Cells
            .layout_styled_text(&label, Size::new(52., 220.))
            .unwrap();
        let visible = measured
            .fragments
            .iter()
            .filter(|f| f.source_span().0.is_none())
            .map(|f| f.text(&value))
            .collect::<Vec<_>>();
        assert_eq!(visible, ["9.", "10.", "11."]);
        assert_eq!(value.text(), "abc def ghi jkl\nab\nمرحبا");
    }

    #[test]
    fn typography_script_offsets_scale_once_and_do_not_change_the_document() {
        let scale = FontScale::linear(1.5).unwrap();
        let mut style = TextStyle {
            font_size: xrack_runtime::InlineFontSize::from_pixels(24.),
            ..Default::default()
        };
        let normal = InlineFontMetrics::resolve(&style, 12., &scale);
        near(normal.size, 36.);
        near(normal.shift, 0.);
        style.baseline = TextBaseline::Superscript;
        let raised = InlineFontMetrics::resolve(&style, 12., &scale);
        style.baseline = TextBaseline::Subscript;
        let lowered = InlineFontMetrics::resolve(&style, 12., &scale);
        near(raised.size, 24.);
        near(lowered.size, 24.);
        assert!(raised.shift < 0. && lowered.shift > 0.);
        assert!(raised.estimated_line().above > lowered.estimated_line().above);
        assert!(raised.estimated_line().below < lowered.estimated_line().below);
    }
}

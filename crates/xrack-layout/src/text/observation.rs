//! Text observations are evaluated only for fields with readers. Input
//! and layout can change independently, for example while selecting or
//! composing without invalidating the component's own layout.
use crate::{
    ComboGeometry, Interaction, LabelStyle, LayoutNode, PasswordMask, Point, Rect, SearchGeometry,
    Size, StyledTextLayout, TextAlignment, TextAreaLayout, TextMeasurer, TextPosition,
    VisualTextLine, display_text, entry_origin, text_editor_line_bounds, text_editor_viewport,
};
use std::{cell::RefCell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;
use xrack_runtime::{
    Bounds2D, ItemKind, LayoutDirection, Length, Node, Point2D, StyledText, TextPositionMap,
    TextView, TextViewLink, TextViewMetrics, combo_editable, is_multiline_text_input,
    text_input_value, text_query,
};

pub struct EditorMeasure<'a> {
    pub value: &'a str,
    pub styles: Option<&'a StyledText>,
    pub bounds: Rect,
    pub direction: Option<LayoutDirection>,
    pub caret: Option<TextPosition>,
    pub drag_scroll: Option<f32>,
    pub completion: Option<(&'a str, Rect)>,
}

pub(crate) fn shape_default(text: &str, mut width: impl FnMut(&str) -> f32) -> VisualTextLine {
    VisualTextLine::new(
        text,
        text.grapheme_indices(true).map(|(i, g)| (i, width(g))),
    )
}

impl EditorMeasure<'_> {
    pub(crate) fn measure(
        self,
        node: &Node,
        metrics: &mut (impl TextMeasurer + ?Sized),
    ) -> TextAreaLayout {
        let size = metrics.font_size(node);
        let scale = metrics.font_scale();
        let metrics = RefCell::new(metrics);
        let width = |text: &str| {
            metrics
                .borrow_mut()
                .measure_node(node, text, f32::MAX)
                .width
        };
        let area = text_editor_viewport(node, self.bounds);
        if is_multiline_text_input(node.kind) {
            if let Some(styles) = self
                .styles
                .filter(|value| value.has_typography() && value.text() == self.value)
            {
                let projected = styles.resolve_headings(node.font_size().unwrap_or(size));
                let styles = &projected;
                let font = |style: &xrack_runtime::TextStyle| {
                    crate::InlineFontMetrics::resolve(style, size, &scale)
                };
                let measure = |value: &str, style: &xrack_runtime::TextStyle| {
                    let width = metrics
                        .borrow_mut()
                        .measure_node_at_size(node, value, font(style).size, f32::MAX)
                        .width;
                    super::typography::spaced_advance(value, style, width)
                };
                let lists = crate::ListLayout::measure(styles, size, width);
                return crate::EditorShapeCache::default()
                    .layout(
                        styles,
                        area,
                        size * 1.4,
                        node.text_wrap(),
                        &lists,
                        |range| {
                            styles
                                .spans(range)
                                .map(|(part, s, _)| {
                                    styles.inline_image_at(part.start).map_or_else(
                                        || measure(&self.value[part], &s),
                                        |image| image.advance(),
                                    )
                                })
                                .sum::<f32>()
                        },
                        |range| {
                            let start = range.start;
                            let value = &self.value[range.clone()];
                            VisualTextLine::new(
                                value,
                                styles.spans(range).flat_map(|(part, s, _)| {
                                    self.value[part.clone()].grapheme_indices(true).map(
                                        move |(i, g)| {
                                            (
                                                part.start - start + i,
                                                styles.inline_image_at(part.start + i).map_or_else(
                                                    || measure(g, &s),
                                                    |image| image.advance(),
                                                ),
                                            )
                                        },
                                    )
                                }),
                            )
                            .with_base_direction(value, styles.paragraph_style_at(start).direction)
                        },
                        |style| font(style).estimated_line(),
                    )
                    .aligned_paragraphs(
                        self.value,
                        Some(styles),
                        TextAlignment::editor(node, self.direction),
                        width,
                    );
            }
            return TextAreaLayout::shaped_ranges(
                self.value,
                area,
                size * 1.4,
                node.text_wrap(),
                |r| width(&self.value[r]),
                |r| shape_default(&self.value[r], width),
            )
            .aligned(
                self.value,
                TextAlignment::editor(node, self.direction),
                width,
            );
        }
        let line = shape_default(self.value, width);
        let (x, _) = entry_origin(
            node,
            area,
            &line,
            self.caret,
            false,
            self.direction,
            self.drag_scroll,
        );
        TextAreaLayout::single_line(
            line,
            self.value.len(),
            text_editor_line_bounds(area, size * 1.4),
            x,
        )
    }
}

fn local(rect: Rect, bounds: Rect) -> Rect {
    Rect::new(
        rect.x - bounds.x,
        rect.y - bounds.y,
        rect.width,
        rect.height,
    )
}

fn rectangle(x: f32, y: f32, w: f32, h: f32) -> Bounds2D {
    let p = |x: f32, y: f32| Point2D::new(Length(x.into()), Length(y.into()));
    Bounds2D::new(p(x, y), p(x + w, y + h))
}

fn caret_rect(layout: &TextAreaLayout, scroll: Point, pos: TextPosition, width: f32) -> Bounds2D {
    let line = layout.line_index(pos);
    let Some(visual) = layout.visual_line(line) else {
        return Bounds2D::default();
    };
    let range = &layout.lines[line];
    let within = pos.offset.clamp(range.start, range.end) - range.start;
    let x = visual.caret_x(TextPosition {
        offset: if pos.trailing {
            within
        } else {
            grapheme_start(visual, within)
        },
        trailing: pos.trailing,
    });
    rectangle(
        layout.area.x + layout.line_offset(line) + x - scroll.x,
        layout.area.y + layout.line_top(line) - scroll.y,
        width,
        layout.line_height_at(line),
    )
}

fn grapheme_start(line: &VisualTextLine, within: usize) -> usize {
    let cells = line.graphemes();
    let index = cells.partition_point(|g| g.bytes.end <= within);
    cells.get(index).map_or(within, |g| g.bytes.start)
}

/// Only offsets are retained. In particular the map does not keep an
/// unmasked copy of a password or any composition string.
#[derive(PartialEq)]
struct EditorMap {
    cursor_width: f32,
    layout: TextAreaLayout,
    scroll: Point,
    // Empty for ordinary text. Its shaped lines already contain every stop.
    edges: Vec<(usize, usize)>,
}

impl TextPositionMap for EditorMap {
    fn position_at(&self, x: f32, y: f32) -> usize {
        let line = self.layout.line_at_point(
            x - self.layout.area.x + self.scroll.x,
            y - self.layout.area.y + self.scroll.y,
        );
        let x = x - self.layout.area.x - self.layout.line_offset(line) + self.scroll.x;
        let offset = self.layout.lines[line].start
            + self.layout.visual_line(line).map_or(0, |l| l.hit(x).offset);
        if self.edges.is_empty() {
            return offset;
        }
        let edge = self.edges.partition_point(|&(_, shown)| shown < offset);
        if let Some(&(source, shown)) = self.edges.get(edge)
            && shown == offset
        {
            return source;
        }
        self.edges[edge.saturating_sub(1)].0
    }

    fn position_to_rectangle(&self, offset: usize) -> Bounds2D {
        let edge = self
            .edges
            .partition_point(|&(source, _)| source <= offset)
            .saturating_sub(1);
        let offset = self.edges.get(edge).map_or(offset, |edge| edge.1);
        caret_rect(
            &self.layout,
            self.scroll,
            TextPosition {
                offset,
                trailing: false,
            },
            self.cursor_width,
        )
    }
}

fn editor(
    view: &TextView,
    node: &Node,
    item: &LayoutNode,
    input: &Interaction,
    path: &[usize],
    metrics: &mut impl TextMeasurer,
) {
    if node.kind == ItemKind::ComboBox && !combo_editable(node) {
        view.clear();
        return;
    }
    let text = text_input_value(node);
    let styles = node.styled_text("styled-content");
    let active = item.enabled && input.editor_active(path);
    let retained = input.displayed_editor(node, path);
    let edit = retained.filter(|_| active);
    let mark = edit.map_or("", |e| e.preedit.as_str());
    let measure = view.observes(text_query::MEASURE | text_query::POSITIONS | text_query::CURSOR);
    if !measure && !view.observes(text_query::DISPLAY) {
        view.publish_text(text, styles, "", mark, node.is_password());
        return;
    }
    // Preserve the origin of a retained selection. Window deactivation
    // suppresses the mark even if keyboard focus stays on this control.
    let shown = display_text(node, text, retained, active);
    let value = if shown.placeholder { "" } else { shown.value() };
    // Password properties stay masked even during a timed character echo
    // and when a host has temporarily revealed the painted value.
    if node.is_password() && view.observes(text_query::DISPLAY) {
        let mut projected = text.to_owned();
        if let Some(edit) = edit.filter(|_| !mark.is_empty()) {
            projected.replace_range(edit.selection(text), mark);
        }
        let safe = PasswordMask::for_node(node, &projected);
        view.publish_text(text, None, safe.display(), "", true);
    } else {
        view.publish_text(text, styles, value, mark, node.is_password());
    }
    if !measure {
        return;
    }
    let bounds = if combo_editable(node) {
        ComboGeometry::for_control(node, item.bounds, item.layout_direction).entry
    } else if node.kind == ItemKind::SearchField {
        SearchGeometry::for_layout(item).entry
    } else {
        item.bounds
    };
    let completion = input.combo_completion(node, path);
    let layout = if let Some(plan) = item.editor_links().filter(|_| mark.is_empty()) {
        plan.layout.clone()
    } else {
        metrics.measure_editor(
            node,
            EditorMeasure {
                value,
                styles: shown.styles.as_deref(),
                bounds: local(bounds, item.bounds),
                direction: item.layout_direction_override(),
                caret: shown.caret,
                drag_scroll: edit.and_then(|edit| edit.horizontal_drag_scroll()),
                completion: completion
                    .as_ref()
                    .map(|hint| (hint.suffix(), local(item.clip, item.bounds))),
            },
        )
    };
    let scroll = layout.clamp_scroll(input.text_scroll(path));
    if view.observes(text_query::MEASURE) {
        let width = (0..layout.lines.len())
            .map(|i| layout.content_line_width(i))
            .fold(0., f32::max);
        view.publish_metrics(TextViewMetrics {
            width,
            height: layout.content_height(),
            lines: layout.visual_row_count(),
            truncated: false,
        });
    }
    if view.observes(text_query::CURSOR) {
        // The cursor may be hidden while its geometry still anchors a
        // popup. A toolbar can retain a selection after taking focus.
        let position = shown.caret.unwrap_or_else(|| {
            if !mark.is_empty() {
                return TextPosition {
                    offset: shown.composition.end,
                    trailing: true,
                };
            }
            let mut pos = retained.map_or_else(TextPosition::default, |e| e.position(text));
            if node.password_masked() {
                pos.offset = PasswordMask::for_node(node, text).display_offset(pos.offset);
            }
            pos
        });
        view.publish_cursor(caret_rect(
            &layout,
            scroll,
            position,
            node.text_cursor_width(),
        ));
    }
    if view.observes(text_query::POSITIONS) {
        if mark.is_empty() && !node.password_masked() {
            view.publish_map(EditorMap {
                cursor_width: node.text_cursor_width(),
                layout,
                scroll,
                edges: Vec::new(),
            });
            return;
        }
        let range = edit.filter(|_| !mark.is_empty()).map(|e| e.selection(text));
        let mut projected = std::borrow::Cow::Borrowed(text);
        if let Some(r) = range.clone()
            && node.password_masked()
        {
            projected.to_mut().replace_range(r, mark);
        }
        let mask = node
            .password_masked()
            .then(|| PasswordMask::for_editor(node, &projected, edit.filter(|_| mark.is_empty())));
        let edges = text
            .grapheme_indices(true)
            .map(|(offset, _)| offset)
            .chain(std::iter::once(text.len()))
            .filter_map(|offset| {
                let at = match &range {
                    Some(r) if offset > r.start && offset >= r.end => offset - r.len() + mark.len(),
                    // There are no committed caret stops inside the transient
                    // replacement. All intermediate hits map to its start.
                    Some(r) if offset > r.start => return None,
                    _ => offset,
                };
                Some((
                    offset,
                    mask.as_ref().map_or(at, |mask| mask.display_offset(at)),
                ))
            })
            .collect();
        view.publish_map(EditorMap {
            cursor_width: node.text_cursor_width(),
            layout,
            scroll,
            edges,
        });
    }
}

pub(crate) fn publish(
    view: &TextView,
    node: &Node,
    item: &LayoutNode,
    input: &Interaction,
    path: &[usize],
    text: &mut impl TextMeasurer,
) {
    if view.observes(text_query::PARAGRAPH) {
        let doc = if node.kind == ItemKind::StyledText {
            node.styled_text("text")
        } else {
            crate::editor_styles(node, text_input_value(node))
        };
        let text = doc.map_or_else(|| text_input_value(node), |doc| doc.text());
        let caret = input
            .displayed_editor(node, path)
            .map_or(0, |edit| edit.caret(text));
        let mut style = doc.map_or_else(xrack_runtime::ParagraphStyle::default, |doc| {
            doc.paragraph_style_at(caret)
        });
        if style.alignment.is_none()
            && let Some(xrack_runtime::Value::TextHorizontalAlignment(value)) =
                node.properties.get("horizontal-alignment")
        {
            style.alignment = Some(*value);
        }
        if style.alignment.is_none()
            && node.kind != ItemKind::StyledText
            && style.direction.is_none()
            && item.layout_direction_override().is_none()
        {
            style.alignment = Some(xrack_runtime::TextHorizontalAlignment::Left);
        }
        if view.observes(text_query::DIRECTION) && style.direction.is_none() {
            style.direction = Some(xrack_runtime::ParagraphStyle::resolve_direction(
                text,
                caret,
                item.layout_direction,
            ));
        }
        let marker = doc.and_then(|document| document.list_marker_at(caret));
        view.publish_paragraph(style, marker);
    }
    if view.observes(text_query::FORMATTING) {
        let doc = if node.kind == ItemKind::StyledText {
            node.styled_text("text")
        } else {
            crate::editor_styles(node, text_input_value(node))
        };
        let editor = input.displayed_editor(node, path);
        let selection = doc
            .zip(editor)
            .map(|(doc, edit)| (doc, edit.selection(doc.text())));
        view.publish_formatting_with_typing(
            selection,
            editor.and_then(|edit| edit.typing_style.clone()),
        );
    }
    if view.observes(text_query::LINKS) {
        let document = node.link_document();
        let links = input
            .visible_text_links(node, item, path)
            .filter_map(|(index, bounds)| {
                let dest = &document?.links().get(index)?.href;
                let r = local(bounds, item.bounds);
                Some(TextViewLink {
                    bounds: rectangle(r.x, r.y, r.width, r.height),
                    href: Rc::from(dest.as_ref()),
                })
            })
            .collect();
        view.publish_links(links);
    }
    let size = Size::new(item.bounds.width, item.bounds.height);
    match node.kind {
        ItemKind::Text | ItemKind::Label => {
            let value = node.text("text").unwrap_or("");
            view.publish_text(value, None, "", "", false);
            if view.observes(text_query::MEASURE) {
                let direction = item.layout_direction_override();
                let available = LabelStyle::for_node(node, direction).content_constraints(size);
                view.publish_metrics(text.observed_label(node, available, direction));
            }
        }
        ItemKind::StyledText => styled(view, node, item, input, path, text),
        _ => editor(view, node, item, input, path, text),
    }
}

#[derive(PartialEq)]
struct StyledMap {
    plan: Rc<StyledTextLayout>,
    len: usize,
}
impl TextPositionMap for StyledMap {
    fn position_at(&self, x: f32, y: f32) -> usize {
        self.plan
            .selection_hit(Point { x, y })
            .map_or(0, |pos| pos.offset)
    }
    fn position_to_rectangle(&self, offset: usize) -> Bounds2D {
        let offset = offset.min(self.len);
        let mut end = None;
        for (fragment, dy) in self.plan.fragments.placed() {
            let Some((line, range, prefix)) = fragment.selection_geometry() else {
                continue;
            };
            if offset < range.start || offset > range.end {
                continue;
            }
            let within = offset - range.start + prefix;
            let at = grapheme_start(line, within);
            let x = line.caret_x(TextPosition {
                offset: at,
                trailing: offset == range.end,
            });
            let rect = rectangle(
                fragment.bounds.x + x,
                fragment.bounds.y + dy,
                1.,
                fragment.bounds.height,
            );
            if offset < range.end {
                return rect;
            }
            end = Some(rect);
        }
        end.unwrap_or_default()
    }
}

fn styled(
    view: &TextView,
    node: &Node,
    item: &LayoutNode,
    input: &Interaction,
    path: &[usize],
    text: &mut impl TextMeasurer,
) {
    let Some(document) = node.styled_text("text") else {
        view.clear();
        return;
    };
    let value = document.text();
    view.publish_text(value, Some(document), "", "", false);
    if !view.observes(text_query::MEASURE | text_query::POSITIONS | text_query::CURSOR) {
        return;
    }
    let Some(mut plan) = item.styled_text.clone().or_else(|| {
        item.measure_styled_text(node, |size| text.shared_styled_text_layout(node, size))
    }) else {
        view.clear();
        return;
    };
    if view.observes(text_query::MEASURE) {
        let available = LabelStyle::for_node(node, item.layout_direction_override())
            .content_constraints(Size::new(item.bounds.width, item.bounds.height));
        // Only a clipped plan needs a second pass. A retained renderer may
        // defer most fragments; querying metrics must not materialize them.
        let metrics = if plan.metrics.truncated && available.height.is_infinite() {
            text.shared_styled_text_layout(node, available)
                .map_or(plan.metrics, |full| full.metrics)
        } else {
            plan.metrics
        };
        view.publish_metrics(metrics);
    }
    if !view.observes(text_query::POSITIONS | text_query::CURSOR) {
        return;
    }
    if plan
        .fragments
        .placed()
        .any(|(f, _)| f.source_span().0.is_some() && f.selection_geometry().is_none())
    {
        Rc::make_mut(&mut plan).shape_selection(document, |part, style| {
            text.shape_observed_span(node, part, style)
        });
    }
    let map = StyledMap {
        plan,
        len: value.len(),
    };
    if view.observes(text_query::CURSOR) {
        let cursor = input
            .displayed_editor(node, path)
            .map_or_else(Bounds2D::default, |edit| {
                map.position_to_rectangle(edit.caret(value))
            });
        view.publish_cursor(cursor);
    }
    if view.observes(text_query::POSITIONS) {
        view.publish_map(map);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextEdit, layout};
    use xrack_runtime::{GeometryHandle, InputType};

    struct Cells;
    impl TextMeasurer for Cells {
        fn measure(&mut self, text: &str, size: f32, max: f32) -> Size {
            Size::new((text.graphemes(true).count() as f32 * 9.).min(max), size)
        }
    }

    fn field(kind: &'static str, value: &str) -> Node {
        let mut root = Node::new("Window", None);
        let mut field = Node::new(kind, Some("input"));
        for (name, pixels) in [
            ("x", 42.),
            ("y", 41.),
            ("width", 136.),
            ("height", 70.),
            ("padding", 5.),
            ("font-size", 15.),
        ] {
            field.set_property(name, Length(pixels).into());
        }
        field.set_property("text", value.to_owned().into());
        root.children.push(field);
        root
    }

    #[test]
    fn clipping_preserves_content_size_and_only_elision_or_line_limits_truncate() {
        use xrack_runtime::{TextOverflow, TextWrap};
        for kind in ["Text", "Label", "StyledText"] {
            let mut root = field(kind, "");
            let handle = GeometryHandle::default().with_text_view(text_query::MEASURE);
            let view = handle.text_view();
            let refresh = |root: &mut Node, value: &str| {
                let node = &mut root.children[0];
                node.set_property(
                    "text",
                    if kind == "StyledText" {
                        StyledText::from_plain_text(value).into()
                    } else {
                        value.to_owned().into()
                    },
                );
                let frame = layout(root, Size::new(320., 240.), &mut Cells);
                publish(
                    view,
                    &root.children[0],
                    &frame.children[0],
                    &Interaction::default(),
                    &[0],
                    &mut Cells,
                );
            };
            let node = &mut root.children[0];
            node.set_property("width", Length(36.).into());
            node.set_property("height", Length(22.).into());
            node.set_property("wrap", TextWrap::NoWrap.into());
            refresh(&mut root, "123456");
            assert_eq!(view.content_width(), Length(54.), "{kind}");
            assert_eq!(view.line_count(), 1);
            assert!(!view.truncated());
            refresh(&mut root, "A\n\nB");
            assert_eq!(view.line_count(), 3, "{kind}");
            assert_eq!(view.content_height(), Length(63.));
            assert!(!view.truncated());
            root.children[0].set_property("max-lines", 1_i64.into());
            refresh(&mut root, "A\n\nB");
            assert_eq!(view.line_count(), 1);
            assert!(view.truncated());
            refresh(&mut root, "A ");
            assert!(!view.truncated());
            root.children[0].set_property("overflow", TextOverflow::Elide.into());
            refresh(&mut root, "123456");
            assert!(view.truncated());
            assert!(view.content_width().0 <= 36.);
        }
    }

    #[test]
    fn an_ime_replacement_has_no_committed_offsets_inside_the_mark() {
        let original = "North\n山👩‍💻";
        let root = field("TextEdit", original);
        let bounds = layout(&root, Size::new(320., 240.), &mut Cells);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&root, &bounds, &[0]).unwrap();
        input.focus_target(&root, &bounds, target);
        input.sync_editor(&root);
        let editor = input.editor.as_mut().unwrap();
        editor.set_selection(original, 5, TextPosition::default());
        editor.set_preedit("bei".to_owned(), Some((2, 2)));
        let handle = GeometryHandle::default().with_text_view(text_query::Requirements::MAX);
        let view = handle.text_view();
        publish(
            view,
            &root.children[0],
            &bounds.children[0],
            &input,
            &[0],
            &mut Cells,
        );
        assert_eq!(view.preedit_text(), "bei");
        assert_eq!(view.display_text(), "bei\n山👩‍💻");
        assert_eq!(view.text_length(), original.len() as i64);
        assert_eq!(view.get_text(5, 0), "North");
        assert_eq!(view.line_count(), 2);
        assert_eq!(view.content_width(), Length(27.));
        assert_eq!(view.cursor_rectangle().min().x, Length(23.));
        for offset in 0..5 {
            assert_eq!(view.position_to_rectangle(offset).min().x, Length(5.));
        }
        assert_eq!(view.position_at(Length(14.), Length(8.)), 0);
        assert_eq!(view.position_at(Length(32.), Length(8.)), 5);
        assert_eq!(view.position_at(Length(5.), Length(28.)), 6);
        assert_eq!(view.position_to_rectangle(8).min().x, Length(5.));
        assert_eq!(view.position_to_rectangle(9).min().x, Length(14.));
        assert_eq!(view.position_to_rectangle(i64::MAX).min().x, Length(23.));
        assert_eq!(view.get_text(9, i64::MAX), "👩‍💻");
        handle.clear();
        assert_eq!(view.line_count(), 0);
        assert_eq!(view.position_at(Length(0.), Length(0.)), -1);
        assert!(!view.cursor_rectangle().valid());
        assert_eq!(view.preedit_text(), "");
    }

    #[test]
    fn plain_position_reads_share_grapheme_boundaries_with_editing_commands() {
        let value = "北👩‍💻e\u{301}\r\nب";
        let root = field("TextEdit", value);
        let bounds = layout(&root, Size::new(320., 240.), &mut Cells);
        let handle = GeometryHandle::default().with_text_view(text_query::Requirements::MAX);
        let view = handle.text_view();
        publish(
            view,
            &root.children[0],
            &bounds.children[0],
            &Interaction::default(),
            &[0],
            &mut Cells,
        );
        for (start, grapheme) in value.grapheme_indices(true) {
            let end = (start + grapheme.len()) as i64;
            let at = view.position_to_rectangle(start as i64);
            assert!(at.valid());
            for inside in start as i64..end {
                assert_eq!(view.position_to_rectangle(inside), at, "byte {inside}");
                assert_eq!(view.get_text(inside, end), grapheme);
                assert_eq!(view.get_formatted_text(end, inside).text(), grapheme);
            }
        }
        assert_eq!(
            view.position_to_rectangle(-1),
            view.position_to_rectangle(0)
        );
        assert_eq!(
            view.position_to_rectangle(i64::MAX),
            view.position_to_rectangle(value.len() as i64)
        );
    }

    #[test]
    fn window_deactivation_keeps_the_selection_without_the_preedit() {
        let value = "North";
        let mut root = field("LineEdit", value);
        root.children[0].set_property("persistent-selection", true.into());
        let layout = layout(&root, Size::new(320., 240.), &mut Cells);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&root, &layout, &[0]).unwrap();
        input.focus_target(&root, &layout, target);
        input.sync_editor(&root);
        let editor = input.editor.as_mut().unwrap();
        editor.set_selection(
            value,
            1,
            TextPosition {
                offset: 4,
                trailing: false,
            },
        );
        editor.set_preedit("zh".to_owned(), Some((2, 2)));
        let handle = GeometryHandle::default().with_text_view(text_query::Requirements::MAX);
        let view = handle.text_view();
        let sync = |input: &Interaction| {
            publish(
                view,
                &root.children[0],
                &layout.children[0],
                input,
                &[0],
                &mut Cells,
            )
        };
        sync(&input);
        assert_eq!(view.preedit_text(), "zh");
        assert_eq!(view.display_text(), "Nzhh");
        input.set_editor_window_active(false);
        assert!(input.is_focused(&[0]));
        sync(&input);
        assert_eq!(view.display_text(), value);
        assert_eq!(view.preedit_text(), "");
        assert_eq!(view.cursor_rectangle(), view.position_to_rectangle(4));
        assert_eq!(view.get_text(1, 4), "ort");
    }

    #[test]
    fn password_echo_does_not_leak_through_text_queries() {
        let value = "a👩‍💻ب";
        let mut root = field("LineEdit", value);
        let node = &mut root.children[0];
        node.set_property("input-type", InputType::Password.into());
        node.set_property("password-character", "*".to_owned().into());
        let bounds = layout(&root, Size::new(300., 170.), &mut Cells);
        let mut input = Interaction::default();
        let target = input.accessibility_target(&root, &bounds, &[0]).unwrap();
        input.focus_target(&root, &bounds, target);
        input.sync_editor(&root);
        let handle = GeometryHandle::default().with_text_view(text_query::Requirements::MAX);
        let view = handle.text_view();
        publish(
            view,
            &root.children[0],
            &bounds.children[0],
            &input,
            &[0],
            &mut Cells,
        );
        assert_eq!(view.display_text(), "***");
        assert_eq!(view.get_text(0, 99), "");
        assert!(!view.is_right_to_left(12, 99));
        assert_eq!(view.position_at(Length(23.), Length(20.)), 12);
        assert_eq!(view.position_to_rectangle(5).min().x, Length(14.));
        input.editor = Some(TextEdit::at_end(value));
        input
            .editor
            .as_mut()
            .unwrap()
            .set_preedit("密码".to_owned(), Some((6, 6)));
        root.children[0].set_property("password-visible", true.into());
        publish(
            view,
            &root.children[0],
            &bounds.children[0],
            &input,
            &[0],
            &mut Cells,
        );
        assert_eq!(view.display_text(), "*****");
        assert_eq!(view.preedit_text(), "");
    }
}

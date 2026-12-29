//! Link geometry for rich multiline editors. Keep local, unscrolled
//! intervals in the prepared frame. A text scroll does not relayout the node.
use crate::{EditorMeasure, Interaction, LayoutNode, Point, Rect, TextAreaLayout, TextMeasurer};
use std::rc::Rc;
use xrack_runtime::{ItemKind, LayoutDirection, Node, StyledText};

#[derive(PartialEq)]
pub(crate) struct EditorLinks {
    document: StyledText,
    pub(crate) layout: TextAreaLayout,
    spans: Vec<(usize, Rect)>,
}

impl std::fmt::Debug for EditorLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorLinks")
            .field("spans", &self.spans)
            .finish_non_exhaustive()
    }
}

impl EditorLinks {
    pub(crate) fn prepare(
        node: &Node,
        bounds: Rect,
        direction: Option<LayoutDirection>,
        measurer: &mut impl TextMeasurer,
    ) -> Option<Rc<Self>> {
        if !matches!(node.kind, ItemKind::TextEdit | ItemKind::TextArea) {
            return None;
        }
        let document = node.link_document()?;
        let layout = measurer.measure_editor(
            node,
            EditorMeasure {
                value: document.text(),
                styles: Some(document),
                bounds: Rect::new(0., 0., bounds.width, bounds.height),
                direction,
                caret: None,
                drag_scroll: None,
                completion: None,
            },
        );
        let mut spans = Vec::new();
        // Source ranges and lines are ordered. Do not enumerate unrelated
        // lines for sparse links. One logical range can have several bidi spans.
        for (index, link) in document.links().iter().enumerate() {
            let first = layout.lines.partition_point(|line| line.end <= link.start);
            for (n, line) in layout.lines.iter().enumerate().skip(first) {
                if line.start >= link.end {
                    break;
                }
                let Some(visual) = layout.visual_line(n) else {
                    continue;
                };
                let range =
                    link.start.saturating_sub(line.start)..link.end.min(line.end) - line.start;
                for span in visual.selection_spans(range) {
                    let rect = Rect::new(
                        layout.area.x + layout.line_offset(n) + span.start,
                        layout.area.y + n as f32 * layout.line_height,
                        span.end - span.start,
                        layout.line_height,
                    );
                    spans.push((index, rect));
                }
            }
        }
        Some(Rc::new(Self {
            document: document.clone(),
            layout,
            spans,
        }))
    }

    fn regions<'a>(
        &'a self,
        item: &'a LayoutNode,
        scroll: Point,
    ) -> impl Iterator<Item = (usize, Rect)> + 'a {
        let area = self.layout.area;
        let scroll = self.layout.clamp_scroll(scroll);
        let start = self
            .spans
            .partition_point(|(_, r)| r.y + r.height <= area.y + scroll.y);
        self.spans[start..]
            .iter()
            .take_while(move |(_, r)| r.y < area.y + area.height + scroll.y)
            .filter_map(move |&(idx, r)| {
                let local =
                    Rect::new(r.x - scroll.x, r.y - scroll.y, r.width, r.height).intersect(area);
                let rect = Rect::new(
                    item.bounds.x + local.x,
                    item.bounds.y + local.y,
                    local.width,
                    local.height,
                );
                let visible = item.clip_rect(rect.intersect(item.bounds));
                (visible.width > 0. && visible.height > 0.).then_some((idx, visible))
            })
    }
}

impl LayoutNode {
    pub(crate) fn editor_links(&self) -> Option<&EditorLinks> {
        self.details.as_ref()?.editor_links.as_deref()
    }
}

impl Interaction {
    /// Visible link spans in the same layout coordinates used for pointer
    /// routing. A composition can replace some or all of a link, temporarily
    /// moving other glyphs. Wait for its committed layout before activation.
    pub fn visible_text_links<'a>(
        &self,
        node: &Node,
        item: &'a LayoutNode,
        path: &[usize],
    ) -> impl Iterator<Item = (usize, Rect)> + use<'a> {
        let links = item.editor_links().filter(|plan| {
            item.visible
                && !(self.is_focused(path) && self.text_composition_active())
                && node.link_document() == Some(&plan.document)
        });
        let scroll = links.map_or_else(Point::default, |_| self.text_scroll(path));
        item.text_link_regions().chain(
            links
                .into_iter()
                .flat_map(move |plan| plan.regions(item, scroll)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Size, TextEditContext, TextPosition, layout};
    use unicode_segmentation::UnicodeSegmentation;
    use xrack_runtime::{ControlAction, Length, TextCommand, TextWrap};

    struct Cells;
    impl TextMeasurer for Cells {
        fn measure(&mut self, t: &str, size: f32, max: f32) -> Size {
            Size::new((t.graphemes(true).count() as f32 * 9.).min(max), size)
        }
    }

    fn scene(kind: &'static str, markup: &str) -> (Node, LayoutNode) {
        let mut window = Node::new("Window", None);
        let mut node = Node::new(kind, Some("editor"));
        for (name, n) in [
            ("x", 20.),
            ("y", 15.),
            ("width", 100.),
            ("height", 31.),
            ("padding", 5.),
            ("font-size", 15.),
        ] {
            node.set_property(name, Length(n).into());
        }
        let value = StyledText::from_markdown(markup).unwrap();
        node.set_property("text", value.text().to_owned().into());
        node.set_property("styled-content", value.into());
        node.set_property("wrap", TextWrap::CharWrap.into());
        window.children.push(node);
        let frame = layout(&window, Size::new(220., 150.), &mut Cells);
        (window, frame)
    }

    #[test]
    fn scrolling_wrapped_editor_links_uses_clipped_visible_glyphs() {
        for kind in ["TextArea", "TextEdit"] {
            let (root, frame) = scene(kind, "[abcdefghij12](#a) [京👩‍💻](#b)");
            let input_node = &root.children[0];
            let item = &frame.children[0];
            let mut input = Interaction::default();
            let regions = |input: &Interaction| {
                input
                    .visible_text_links(input_node, item, &[0])
                    .collect::<Vec<_>>()
            };
            let a = input.text_link_target(&root, &frame, &[0], 0).unwrap();
            assert!(input.text_link_target(&root, &frame, &[0], 1).is_none());
            assert_eq!(regions(&input), vec![(0, Rect::new(25., 20., 90., 21.))]);
            input.set_text_scroll(&a, Point { x: 0., y: 21. });
            assert_eq!(
                regions(&input),
                vec![
                    (0, Rect::new(25., 20., 18., 21.)),
                    (1, Rect::new(52., 20., 18., 21.))
                ]
            );
            for (x, expected) in [
                (24., None),
                (27., Some(0)),
                (47., None),
                (55., Some(1)),
                (95., None),
            ] {
                let point = Point { x, y: 26. };
                let target = input.target_at(&root, &frame, point).unwrap();
                assert_eq!(target.text_link_index(), expected, "{kind} {x}");
            }
            let b = input.text_link_target(&root, &frame, &[0], 1).unwrap();
            input.set_text_scroll(&a, Point::default());
            assert!(input.text_link_activation(&root, &frame, &b).is_none());
        }
    }

    #[test]
    fn editor_link_press_keeps_focus_and_drag_or_replacement_cancels_it() {
        let (root, frame) = scene("TextArea", "[abcdefghij](#a)");
        let point = Point { x: 34., y: 27. };
        let mut input = Interaction::default();
        input.pointer_move(&root, &frame, point);
        input.pointer_press_in_scene(&root, &frame);
        assert_eq!(input.focused.as_ref().unwrap().text_link_index(), None);
        input.sync_editor(&root);
        assert!(input.editor.is_some());
        let action = input.control_part_release(&root, &frame).unwrap();
        assert_eq!(action.action, ControlAction::ActivateTextLink(0));
        input.pointer_press_in_scene(&root, &frame);
        input.pointer_move(&root, &frame, Point { x: 88., ..point });
        input.pointer_move(&root, &frame, point);
        assert!(input.control_part_release(&root, &frame).is_none());
        input.pointer_press_in_scene(&root, &frame);
        let (other, next) = scene("TextArea", "[abcdefghij](#b)");
        assert!(input.control_part_release(&other, &next).is_none());
        input.pointer_move(&root, &frame, point);
        input.pointer_press_in_scene(&root, &frame);
        let mut replacement = root.clone();
        replacement.children[0].set_property("document-revision", 23_i64.into());
        assert!(input.control_part_release(&replacement, &frame).is_none());
    }

    #[test]
    fn formatted_copy_is_opt_in_selection_only_and_rejects_outdated_content() {
        let (mut root, frame) = scene("TextEdit", "**[North](#n)** plain");
        let mut input = Interaction::default();
        let target = input.accessibility_target(&root, &frame, &[0]).unwrap();
        input.focus_target(&root, &frame, target);
        input.sync_editor(&root);
        let editor = input.editor.as_mut().unwrap();
        editor.set_selection(
            "North plain",
            4,
            TextPosition {
                offset: 1,
                trailing: false,
            },
        );
        let ctx = TextEditContext::for_clipboard(&input, &root, TextCommand::Copy).unwrap();
        assert_eq!(ctx.selection(), "ort");
        assert!(ctx.selection_html(&root).is_none());
        root.children[0].set_property("copy-with-formatting", true.into());
        let html = ctx.selection_html(&root).unwrap();
        let part = StyledText::from_html(&html).unwrap();
        assert_eq!(part.text(), "ort");
        assert!(part.runs()[0].style.bold);
        assert_eq!(part.links()[0].href, "#n");
        root.children[0].set_property("text", "stale".to_owned().into());
        assert!(ctx.selection_html(&root).is_none());
        root.children[0].set_property("text", "North plain".to_owned().into());
        root.children[0].set_property("document-revision", 17_i64.into());
        assert!(ctx.selection_html(&root).is_none());
    }
}

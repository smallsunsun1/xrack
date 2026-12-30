//! Link geometry uses visible lines of the shared editor layout. The logical
//! order of table cells need not be monotonic in the vertical direction.
use crate::{EditorMeasure, Interaction, LayoutNode, Point, Rect, TextAreaLayout, TextMeasurer};
use std::rc::Rc;
use xrack_runtime::{ItemKind, LayoutDirection, Node, StyledText};

#[derive(PartialEq)]
pub(crate) struct EditorLinks {
    document: StyledText,
    pub(crate) layout: TextAreaLayout,
}

impl std::fmt::Debug for EditorLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorLinks")
            .field("links", &self.document.links().len())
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
        Some(Rc::new(Self {
            document: document.clone(),
            layout,
        }))
    }

    fn regions<'a>(
        &'a self,
        item: &'a LayoutNode,
        scroll: Point,
    ) -> impl Iterator<Item = (usize, Rect)> + 'a {
        let area = self.layout.area;
        let scroll = self.layout.clamp_scroll(scroll);
        // Do not force grapheme and bidi geometry for offscreen paragraphs.
        // A merged row can include a tall cell. Its last line may come before
        // the first visible line of an adjacent column in source order.
        let links = self.document.links();
        let pictures = self
            .layout
            .floating_images()
            .filter_map(move |(at, bounds)| {
                let i = links.partition_point(|link| link.end <= at);
                let link = links.get(i)?;
                if link.start > at {
                    return None;
                }
                let local = Rect::new(
                    area.x + bounds.x - scroll.x,
                    area.y + bounds.y - scroll.y,
                    bounds.width,
                    bounds.height,
                )
                .intersect(area);
                let bounds = Rect::new(
                    item.bounds.x + local.x,
                    item.bounds.y + local.y,
                    local.width,
                    local.height,
                );
                let visible = item.clip_rect(bounds.intersect(item.bounds));
                (visible.width > 0. && visible.height > 0.).then_some((i, visible))
            });
        self.layout
            .visible_lines(scroll)
            .flat_map(move |index| {
                let range = &self.layout.lines[index];
                let top = self.layout.line_top(index) - scroll.y;
                let height = self.layout.line_height_at(index);
                let first = links.partition_point(|link| link.end <= range.start);
                let end = if top + height <= 0. || top >= area.height || range.is_empty() {
                    first
                } else {
                    links.partition_point(|link| link.start < range.end)
                };
                let visual = self.layout.visual_line(index);
                (first..end).flat_map(move |i| {
                    let link = &links[i];
                    let overlap = link.start.saturating_sub(range.start)
                        ..link.end.min(range.end) - range.start;
                    let left = area.x + self.layout.line_offset(index) - scroll.x;
                    visual
                        .into_iter()
                        .flat_map(move |v| v.selection_spans(overlap.clone()))
                        .filter_map(move |span| {
                            let local = Rect::new(
                                left + span.start,
                                area.y + top,
                                span.end - span.start,
                                height,
                            )
                            .intersect(area);
                            let rect = Rect::new(
                                item.bounds.x + local.x,
                                item.bounds.y + local.y,
                                local.width,
                                local.height,
                            );
                            let visible = item.clip_rect(rect.intersect(item.bounds));
                            (visible.width > 0. && visible.height > 0.).then_some((i, visible))
                        })
                })
            })
            .chain(pictures)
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
    fn a_multiline_left_cell_cannot_hide_the_top_link_of_a_right_cell() {
        let mut window = Node::new("Window", None);
        let mut node = Node::new("TextArea", Some("editor"));
        node.set_property("height", Length(60.).into());
        node.set_property("width", Length(260.).into());
        node.set_property("padding", Length(0.).into());
        node.set_editable_styled_text(StyledText::from_html("<table width='100%'><tr><td><a href='#a'>top</a><br>middle<br>more<br>more<br><a href='#b'>bottom</a></td><td><a href='#c'>other</a></td></tr></table>").unwrap());
        window.children.push(node);
        let frame = layout(&window, Size::new(260., 60.), &mut Cells);
        let input = Interaction::default();
        let links = input
            .visible_text_links(&window.children[0], &frame.children[0], &[0])
            .map(|v| v.0)
            .collect::<Vec<_>>();
        assert_eq!(links, [0, 2]);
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

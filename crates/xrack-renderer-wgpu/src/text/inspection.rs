//! Read the same displayed projection that the editor paints. Only the
//! requested page is materialized. Nothing here writes bindings or moves focus.
use super::TextSystem;
use crate::items::entry::editor_part;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};
use xrack_layout::{
    Interaction, LayoutNode, Rect, display_text, entry_origin, text_editor_line_bounds,
    text_editor_viewport,
};
use xrack_runtime::{
    InspectedText, InspectedTextLine, ItemKind, Node, StyledText, combo_editable,
    is_multiline_text_input, is_text_input, spin_editable,
};

fn rect(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.width, r.height]
}
fn lengths(s: &str) -> [usize; 2] {
    [s.len(), s.encode_utf16().count()]
}
fn page_for(node: &Node, value: &str, doc: Option<&StyledText>, focused: bool) -> InspectedText {
    let mut page = InspectedText {
        kind: node.kind.name(),
        revision: node.text_document_revision(),
        focused,
        read_only: node.text_read_only(),
        committed: lengths(value),
        unit: "line",
        ..Default::default()
    };
    if let Some(doc) = doc {
        page.runs = doc.runs().len();
        page.links = doc.links().len();
        page.anchors = doc.anchors().len();
        page.paragraphs = doc.paragraphs().len();
        page.images = doc.inline_images().len();
        page.tables = doc.tables().count();
    }
    page
}

fn line_detail(
    item: &LayoutNode,
    clip: Rect,
    doc: Option<&StyledText>,
    range: Option<Range<usize>>,
    bounds: Rect,
    rtl: Option<bool>,
) -> InspectedTextLine {
    let cut = item.visible_window_bounds(bounds.intersect(clip));
    let mut line = InspectedTextLine {
        range: range.as_ref().map(|r| [r.start, r.end]),
        rect: rect(item.window_bounds(bounds)),
        visible: cut.width > 0. && cut.height > 0.,
        rtl,
        ..Default::default()
    };
    if let (Some(doc), Some(r)) = (doc, range)
        && doc.text().get(r.clone()).is_some()
    {
        line.cell = doc
            .table_cell_at(r.start)
            .and_then(|p| p.style.cell)
            .map(|cell| {
                [
                    cell.row,
                    cell.column,
                    cell.row_span,
                    cell.column_span,
                    u16::from(cell.depth),
                ]
            });
        for (run, s, link) in doc.spans(r) {
            for (used, kind) in [
                (s.bold, "bold"),
                (s.italic, "italic"),
                (s.underline, "underline"),
                (s.strikethrough, "strike"),
                (s.monospace, "monospace"),
                (s.overline, "overline"),
                (s.background.is_some(), "highlight"),
                (s.color.is_some(), "color"),
                (link.is_some(), "link"),
                (doc.inline_image_at(run.start).is_some(), "image"),
            ] {
                if used && !line.marks.contains(&kind) {
                    line.marks.push(kind);
                }
            }
        }
    }
    line
}

fn stamp(page: &InspectedText, display: &str, item: &LayoutNode) -> u64 {
    let mut h = DefaultHasher::new();
    display.hash(&mut h);
    page.revision.hash(&mut h);
    page.composing.hash(&mut h);
    page.focused.hash(&mut h);
    page.selection.hash(&mut h);
    page.preedit.hash(&mut h);
    page.count.hash(&mut h);
    (
        page.runs,
        page.links,
        page.anchors,
        page.images,
        page.tables,
        page.paragraphs,
    )
        .hash(&mut h);
    page.line_count.hash(&mut h);
    for p in page
        .viewport
        .into_iter()
        .chain(page.scroll)
        .chain(page.max_scroll)
        .chain(rect(item.bounds))
        .chain(page.caret.into_iter().flatten())
        .chain(page.magnifier.into_iter().flatten())
        .chain(page.handles.iter().flatten().copied())
    {
        p.to_bits().hash(&mut h);
    }
    h.finish()
}

impl TextSystem {
    /// Result offsets are UTF-8 bytes. Selection indexes committed text,
    /// while line fragments and the composition index the displayed text.
    #[doc(hidden)]
    pub fn inspect_text(
        &self,
        scene: &Node,
        root: &LayoutNode,
        input: &Interaction,
        path: &[usize],
        offset: usize,
        limit: usize,
    ) -> Result<(InspectedText, u64), &'static str> {
        if !(1..=48).contains(&limit) {
            return Err("INVALID_ARGUMENT");
        }
        let node = scene.at_path(path).ok_or("NOT_FOUND")?;
        if node.has_sensitive_input() {
            return Err("DENIED");
        }
        let item = root
            .at_path(path)
            .filter(|item| item.visible)
            .ok_or("NOT_CAPTURED")?;
        let label = node.kind == ItemKind::StyledText;
        if !(label || is_text_input(node.kind) || combo_editable(node) || spin_editable(node)) {
            return Err("INVALID_ARGUMENT");
        }
        let active = input.editor_active(path);
        if active
            && input
                .focused
                .as_ref()
                .is_none_or(|target| target.text_node_in(scene).is_none())
        {
            return Err("REVISION_CONFLICT");
        }
        let text = input.editor_value(node);
        let source = if label {
            node.styled_text("text")
        } else {
            xrack_layout::editor_styles(node, &text)
        };
        let value = source.map_or(text.as_ref(), StyledText::text);
        let editor = input.displayed_editor(node, path);
        let shown = display_text(node, value, editor, active);
        let display = if label { value } else { shown.value() };
        let doc = if label {
            source
        } else {
            shown.styles.as_deref()
        };
        let mut page = page_for(node, value, source, active);
        page.displayed = lengths(display);
        page.placeholder = shown.placeholder && !label;
        page.offset = offset;
        if let Some(edit) = editor {
            let endpoints = [edit.anchor(value), edit.caret(value)];
            page.selection = Some(endpoints);
            page.selection_utf16 = Some(endpoints.map(|at| value[..at].encode_utf16().count()));
            page.composing = active && edit.is_composing();
            if page.composing {
                page.preedit = Some([shown.composition.start, shown.composition.end]);
            }
        }
        if active {
            page.handles = self
                .touch_selection_handles(scene, root, input)
                .into_iter()
                .map(|h| [h.center.x, h.center.y, h.radius])
                .collect();
            page.magnifier = self
                .touch_magnifier_rect(scene, root, input, root.bounds)
                .map(rect);
        }
        let bounds = editor_part(node, item).unwrap_or(item.bounds);
        let dir = item.layout_direction_override();
        if label {
            let plan = item.styled_text.as_ref().ok_or("NOT_CAPTURED")?;
            page.viewport = rect(item.visible_window_bounds(item.bounds));
            page.unit = "fragment";
            page.line_count = plan.metrics.lines;
            page.count = plan.fragments.len();
            for (part, y) in plan.fragments.placed().skip(offset).take(limit) {
                let mut b = part.bounds;
                b.x += item.bounds.x;
                b.y += item.bounds.y + y;
                page.items.push(line_detail(
                    item,
                    item.bounds,
                    doc,
                    part.source_span().0,
                    b,
                    part.selection_geometry().map(|(line, ..)| line.is_rtl()),
                ));
            }
        } else if is_multiline_text_input(node.kind) {
            let layout = self.text_area_layout_with_styles(node, bounds, display, dir, doc);
            let scroll = layout.clamp_scroll(input.text_scroll(path));
            let area = layout.area;
            page.viewport = rect(item.visible_window_bounds(area));
            page.scroll = [scroll.x, scroll.y];
            page.max_scroll = [layout.max_scroll.x, layout.max_scroll.y];
            page.line_count = layout.visual_row_count();
            page.count = layout.lines.len();
            let origin = [area.x - scroll.x, area.y - scroll.y];
            if let Some(pos) = shown.caret {
                let point = layout.caret_point(display, pos, |s| self.advance_node(node, s));
                let h = layout.line_height_at(layout.line_index(pos));
                page.caret = Some(rect(item.window_bounds(Rect::new(
                    origin[0] + point.x,
                    origin[1] + point.y,
                    node.text_cursor_width(),
                    h,
                ))));
            }
            for index in offset..page.count.min(offset.saturating_add(limit)) {
                let b = Rect::new(
                    origin[0] + layout.line_offset(index),
                    origin[1] + layout.line_top(index),
                    layout.content_line_width(index).max(1.),
                    layout.line_height_at(index),
                );
                page.items.push(line_detail(
                    item,
                    area,
                    doc,
                    Some(layout.lines[index].clone()),
                    b,
                    layout.visual_line(index).map(|l| l.is_rtl()),
                ));
            }
        } else {
            let area = text_editor_viewport(node, bounds);
            let size = self.entry_font_size(node, bounds);
            let line = self.single_line_layout_at_size(node, display, size);
            let mut r = text_editor_line_bounds(area, size * 1.4);
            let (x, caret) = entry_origin(
                node,
                area,
                &line,
                shown.caret,
                shown.placeholder,
                dir,
                editor.and_then(|e| e.horizontal_drag_scroll()),
            );
            page.viewport = rect(item.visible_window_bounds(area));
            page.scroll = [(area.x - x).max(0.), 0.];
            page.max_scroll = [(line.width() - area.width).max(0.), 0.];
            page.line_count = 1;
            page.count = 1;
            if let Some(c) = caret {
                page.caret = Some(rect(item.window_bounds(Rect::new(
                    c,
                    r.y,
                    node.text_cursor_width(),
                    r.height,
                ))));
            }
            if offset == 0 {
                r.x = x;
                r.width = line.width().max(1.);
                page.items.push(line_detail(
                    item,
                    area,
                    None,
                    Some(0..display.len()),
                    r,
                    Some(line.is_rtl()),
                ));
            }
        }
        if offset > page.count {
            return Err("INVALID_ARGUMENT");
        }
        let key = stamp(&page, display, item);
        Ok((page, key))
    }
}

//! Map AccessKit text positions to the editor's current UTF-8 text.
use accesskit::{Node as AccessibleNode, NodeId, Role, TextDirection, TextSelection};
use std::{borrow::Cow, ops::Range};
use unicode_segmentation::UnicodeSegmentation;
use xrack_layout::{
    ComboGeometry, Interaction, LayoutSpace, PasswordMask, Point, Rect, TextAlignment,
    TextAreaLayout, TextEdit, TextPosition, Transform2D, VisualTextLine, WindowSpace, font_size,
    text_editor_line_bounds, text_editor_viewport,
};
use xrack_renderer_wgpu::TextSystem;
use xrack_runtime::ItemKind;
use xrack_runtime::{
    LayoutDirection, Node, StyledText, TextCommand, TextCommandAvailability, TextStyle, TextWrap,
    combo_editable, is_multiline_text_input, is_text_input, spin_editable, text_input_value,
};

// AccessKit represents word start indices with u8. Runs on the same visual
// line are linked so splitting a long line doesn't change line navigation.
const RUN_CHARACTERS: usize = 256;

pub(crate) fn supports_ranges(node: &Node) -> bool {
    is_text_input(node.kind)
        || combo_editable(node)
        || node.selectable_styled_text()
        || node.text_client().is_some()
}

pub(crate) fn accessible_text_value<'a>(
    node: &'a Node,
    input: &'a Interaction,
    path: &[usize],
) -> Cow<'a, str> {
    if let Some(client) = node.text_client() {
        Cow::Owned(client.text.to_string())
    } else if input.table_cell_editing(path) {
        input.editor_value(node)
    } else {
        Cow::Borrowed(text_input_value(node))
    }
}

pub(crate) fn selection_positions(editor: &TextEdit, value: &str) -> (usize, TextPosition) {
    if cfg!(target_os = "android")
        && editor.has_committed_suggestion(value)
        && let Some(cursor) = editor.preedit_cursor
    {
        // The replacement range is internal to the input method. Report the
        // caret drawn within the unchanged composing text to Android instead.
        let offset = editor.selection(value).start + cursor;
        return (
            offset,
            TextPosition {
                offset,
                trailing: false,
            },
        );
    }
    (editor.anchor(value), editor.position(value))
}

#[derive(PartialEq)]
pub(crate) struct EditorState {
    anchor: usize,
    focus: TextPosition,
    composing: bool,
    #[cfg(target_os = "android")]
    committed_suggestion: bool,
    horizontal_drag_scroll: Option<f32>,
    draft: Option<String>,
    pub(super) ios_actions: Option<IosTextActions>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct IosTextActions {
    commands: TextCommandAvailability,
    select_all: bool,
    paste: bool,
}

impl IosTextActions {
    pub(super) fn focused(scene: &Node, input: &Interaction) -> Option<Self> {
        let target = input.focused.as_ref()?;
        let node = target.node_in(scene)?;
        if input.menu_open() || !(input.is_text_editor(node, target) || spin_editable(node)) {
            return None;
        }
        let editor = input
            .editor
            .as_ref()
            .filter(|editor| !editor.is_composing())?;
        let value = input.editor_value(node);
        let selection = editor.selection(&value);
        Some(Self {
            commands: input.text_command_availability(
                scene,
                target,
                node,
                &value,
                !selection.is_empty(),
            ),
            select_all: selection.len() < value.len(),
            paste: !node.text_read_only(),
        })
    }

    pub(super) fn allows(self, command: TextCommand) -> bool {
        match command {
            TextCommand::SelectAll => self.select_all,
            TextCommand::Copy => self.commands.copy,
            TextCommand::Cut => self.commands.cut,
            TextCommand::Paste => self.paste,
            TextCommand::Undo => self.commands.undo,
            TextCommand::Redo => self.commands.redo,
            _ => false,
        }
    }
}

impl EditorState {
    pub fn focused(scene: &Node, input: &Interaction, ios: bool) -> Option<Self> {
        let target = input.focused.as_ref()?;
        let cell_editing = input.table_cell_editing(&target.path);
        let node = scene.at_path(&target.path)?;
        let draft = cell_editing || xrack_runtime::spin_editable(node);
        if !draft && !supports_ranges(node) {
            return None;
        }
        let editor = input.editor.as_ref()?;
        let text = if draft {
            input.editor_value(node)
        } else {
            accessible_text_value(node, input, &target.path)
        };
        let (anchor, focus) = selection_positions(editor, &text);
        Some(Self {
            anchor,
            focus,
            composing: editor.is_composing(),
            #[cfg(target_os = "android")]
            committed_suggestion: editor.has_committed_suggestion(&text),
            horizontal_drag_scroll: editor.horizontal_drag_scroll(),
            draft: draft.then(|| text.into_owned()),
            ios_actions: if ios {
                IosTextActions::focused(scene, input)
            } else {
                None
            },
        })
    }
}

struct Run {
    id: NodeId,
    offsets: Vec<usize>,
    trailing_boundary: bool,
}

pub(crate) struct TextDocument {
    runs: Vec<Run>,
    path: Vec<usize>,
    scroll: Point,
    cell_draft: Option<String>,
}

impl TextDocument {
    pub fn scroll_matches(&self, input: &Interaction) -> bool {
        self.scroll == input.text_scroll(&self.path)
    }

    pub fn matches_value(&self, scene: &Node, value: &str) -> bool {
        self.cell_draft.as_deref().map_or_else(
            || {
                scene
                    .at_path(&self.path)
                    .is_some_and(|node| text_input_value(node) == value)
            },
            |draft| draft == value,
        )
    }

    fn position(&self, position: TextPosition) -> accesskit::TextPosition {
        let mut index = self
            .runs
            .partition_point(|run| run.offsets[0] <= position.offset)
            - 1;
        if position.trailing
            && index > 0
            && self.runs[index].offsets[0] == position.offset
            && self.runs[index - 1].trailing_boundary
        {
            index -= 1;
        }
        let run = &self.runs[index];
        accesskit::TextPosition {
            node: run.id,
            character_index: run
                .offsets
                .binary_search(&position.offset)
                .unwrap_or_else(|next| next.saturating_sub(1)),
        }
    }

    pub fn selection(&self, editor: &TextEdit, value: &str) -> TextSelection {
        let (anchor, focus) = selection_positions(editor, value);
        self.selection_at(anchor, focus)
    }

    pub fn selection_at(&self, anchor: usize, position: TextPosition) -> TextSelection {
        let focus = self.position(position);
        TextSelection {
            anchor: if anchor == position.offset {
                focus
            } else {
                self.position(TextPosition {
                    offset: anchor,
                    trailing: false,
                })
            },
            focus,
        }
    }

    fn decode_position(&self, position: accesskit::TextPosition) -> Option<TextPosition> {
        let run = self.runs.iter().find(|run| run.id == position.node)?;
        let offset = *run.offsets.get(position.character_index)?;
        Some(TextPosition {
            offset,
            trailing: run.trailing_boundary && Some(&offset) == run.offsets.last(),
        })
    }

    pub fn decode(&self, selection: TextSelection) -> Option<(usize, TextPosition)> {
        Some((
            self.decode_position(selection.anchor)?.offset,
            self.decode_position(selection.focus)?,
        ))
    }
}

pub(crate) fn project_text(
    node: &Node,
    rect: Rect,
    path: &[usize],
    input: &Interaction,
    (scale, transform, direction, clip): (
        f64,
        Transform2D<LayoutSpace, WindowSpace>,
        Option<LayoutDirection>,
        Rect,
    ),
    text_system: Option<&TextSystem>,
    mut allocate_id: impl FnMut(usize, &str) -> NodeId,
) -> (TextDocument, Vec<(NodeId, AccessibleNode)>) {
    let text = accessible_text_value(node, input, path);
    let source = text.as_ref();
    let mask = node
        .is_password()
        .then(|| PasswordMask::for_node(node, source));
    let value = mask.as_ref().map_or(source, PasswordMask::display);
    // Only publish attributes of the committed, unmasked document. Marked
    // text is transient and must not change the screen reader's byte offsets.
    let styles = node.styled_text("styled-content").filter(|rich| {
        mask.is_none() && is_multiline_text_input(node.kind) && rich.text() == source
    });
    let projection = styles.map(|doc| {
        text_system.map_or_else(
            || doc.resolve_headings(font_size(node)),
            |system| system.styled_projection(node, doc),
        )
    });
    let styles = projection.as_ref();
    let editor = input.displayed_editor(node, path);
    let displayed_mask = node
        .password_masked()
        .then(|| PasswordMask::for_editor(node, source, editor));
    // Shape the same glyphs the user sees, while publishing only the redacted value.
    let measured = displayed_mask
        .as_ref()
        .map_or(source, PasswordMask::display);
    let scroll = input.text_scroll(path);
    let rect = if combo_editable(node) {
        ComboGeometry::for_control(node, rect, direction.unwrap_or_default()).entry
    } else if node.kind == ItemKind::SearchField {
        xrack_layout::SearchGeometry::with_layout_direction(rect, direction.unwrap_or_default())
            .entry
    } else {
        rect
    };
    let size = text_system.map_or_else(
        || font_size(node),
        |system| system.entry_font_size(node, rect),
    );
    let viewport = text_editor_viewport(node, rect);
    let multiline =
        is_multiline_text_input(node.kind) || node.text_client().is_some_and(|c| c.multiline);
    let layout = multiline.then(|| {
        text_system.map_or_else(
            || {
                TextAreaLayout::new(
                    value,
                    viewport,
                    size * 1.4,
                    TextWrap::NoWrap,
                    |_| 0.0,
                    str::len,
                )
            },
            |text_system| text_system.text_area_layout_in_direction(node, rect, value, direction),
        )
    });
    let single = 0..value.len();
    let lines = layout
        .as_ref()
        .map_or(std::slice::from_ref(&single), |layout| &layout.lines);
    let single_geometry = if multiline {
        None
    } else {
        text_system.map(|system| system.single_line_layout_at_size(node, measured, size))
    };
    let (origin, height) = if let Some(layout) = &layout {
        let scroll = layout.clamp_scroll(scroll);
        (
            Point {
                x: layout.area.x - scroll.x,
                y: layout.area.y - scroll.y,
            },
            layout.line_height,
        )
    } else {
        let height = size * 1.4;
        let alignment = TextAlignment::editor(node, direction);
        let offset = single_geometry.as_ref().map_or(0.0, |visual| {
            let caret = editor.map(|editor| {
                let mut caret = editor.position(source);
                if let Some(mask) = &displayed_mask {
                    caret.offset = mask.display_offset(caret.offset);
                }
                visual.caret_x(caret)
            });
            let aligned_x = viewport.x
                + alignment.single_line_view_offset(
                    viewport.width,
                    visual.width(),
                    visual.is_rtl(),
                    caret,
                    editor.and_then(TextEdit::horizontal_drag_scroll),
                );
            let draft_x = (|| {
                let completion = input.combo_completion(node, path)?;
                let (draft, _) = text_system?.inline_completion_positions(
                    node,
                    viewport,
                    visual,
                    aligned_x,
                    (completion.suffix(), clip),
                )?;
                Some(draft)
            })()
            .unwrap_or(aligned_x);
            draft_x - viewport.x
        });
        (
            Point {
                x: viewport.x + offset,
                y: text_editor_line_bounds(viewport, height).y,
            },
            height,
        )
    };
    let word_starts: Vec<_> = if mask.is_some() {
        Vec::new()
    } else {
        value
            .unicode_word_indices()
            .map(|(offset, _)| offset)
            .collect()
    };
    let mut document = TextDocument {
        runs: Vec::new(),
        path: path.to_vec(),
        scroll,
        cell_draft: input.table_cell_editing(path).then(|| source.to_owned()),
    };
    let mut nodes: Vec<(NodeId, AccessibleNode)> = Vec::new();

    for (index, line) in lines.iter().enumerate() {
        let next = lines.get(index + 1);
        // The renderer omits line terminators from the visual line. AccessKit
        // needs them in its text runs, including CRLF as a single character.
        let range = line.start..next.map_or(line.end, |next| next.start);
        let newline = range.end > line.end;
        let offsets = character_offsets(value, range);
        let count = offsets.len() - 1;
        let y = origin.y
            + layout
                .as_ref()
                .map_or(index as f32 * height, |layout| layout.line_top(index));
        let height = layout
            .as_ref()
            .map_or(height, |layout| layout.line_height_at(index));
        let positions = layout
            .as_ref()
            .and_then(|layout| layout.visual_line(index))
            .or(single_geometry.as_deref())
            .filter(|_| {
                y + height > viewport.y
                    && y < viewport.y + viewport.height
                    && editor.is_none_or(|editor| !editor.is_composing())
            })
            .and_then(|visual| character_geometry(visual, count, newline.then_some(size * 0.45)));

        let mut first = 0;
        loop {
            let limit = (first + RUN_CHARACTERS).min(count);
            let (limit, style, link) = annotated_span(styles, &offsets, first, limit);
            let end = positions
                .as_ref()
                .map_or(limit, |positions| contiguous_end(positions, first, limit));
            let offsets = &offsets[first..=end];
            let start_byte = offsets[0];
            let end_byte = offsets[end - first];
            let text = &value[start_byte..end_byte];
            let id = allocate_id(start_byte, text);
            let mut run = text_run(text, offsets, &word_starts);
            annotate_run(&mut run, node, style, link, text_system);
            annotate_paragraph(&mut run, styles, start_byte);
            if first != 0
                && let Some((previous_id, previous)) = nodes.last_mut()
            {
                previous.set_next_on_line(id);
                run.set_previous_on_line(*previous_id);
            }
            if let Some(bounds) = layout
                .as_ref()
                .and_then(|plan| plan.floating_image_at(start_byte))
                && editor.is_none_or(|e| !e.is_composing())
                && origin.y + bounds.y + bounds.height > viewport.y
                && origin.y + bounds.y < viewport.y + viewport.height
            {
                publish_geometry(
                    &mut run,
                    &[CharacterGeometry {
                        leading: 0.,
                        trailing: bounds.width,
                        rtl: false,
                    }],
                    Point {
                        x: origin.x + bounds.x,
                        y: origin.y + bounds.y,
                    },
                    bounds.height,
                    scale,
                    transform,
                );
            } else if let Some(positions) = &positions {
                publish_geometry(
                    &mut run,
                    &positions[first..end],
                    Point {
                        x: origin.x
                            + layout
                                .as_ref()
                                .map_or(0.0, |layout| layout.line_offset(index)),
                        y,
                    },
                    height,
                    scale,
                    transform,
                );
            }
            nodes.push((id, run));
            document.runs.push(Run {
                id,
                offsets: offsets
                    .iter()
                    .map(|&offset| {
                        mask.as_ref()
                            .map_or(offset, |mask| mask.source_offset(offset))
                    })
                    .collect(),
                trailing_boundary: end < count || next.is_some_and(|next| next.start == line.end),
            });
            if end == count {
                break;
            }
            first = end;
        }
    }
    (document, nodes)
}

pub(crate) fn project_styled_text(
    node: &Node,
    layout: &xrack_layout::LayoutNode,
    path: &[usize],
    scale: f64,
    text_system: Option<&TextSystem>,
    mut allocate_id: impl FnMut(usize, &str) -> NodeId,
) -> (TextDocument, Vec<(NodeId, AccessibleNode)>) {
    let value = text_input_value(node);
    let styles = node.styled_text("text").filter(|rich| rich.text() == value);
    let projection = styles.map(|doc| {
        text_system.map_or_else(
            || doc.resolve_headings(font_size(node)),
            |system| system.styled_projection(node, doc),
        )
    });
    let styles = projection.as_ref();
    let mut fragments = layout
        .styled_text
        .iter()
        .flat_map(|plan| plan.fragments.placed())
        .filter_map(|(fragment, offset)| {
            let (visual, range, prefix) = fragment.selection_geometry()?;
            let mut bounds = fragment.bounds;
            bounds.y += offset;
            Some((range, bounds, visual, prefix))
        })
        .collect::<Vec<_>>();
    fragments.sort_by_key(|(range, ..)| range.start);
    let mut segments = Vec::new();
    let mut end = 0;
    for (range, bounds, visual, prefix) in fragments {
        if end < range.start {
            segments.push((end..range.start, None));
        }
        end = range.end;
        segments.push((range, Some((bounds, visual, prefix))));
    }
    if end < value.len() || segments.is_empty() {
        segments.push((end..value.len(), None));
    }

    let starts: Vec<_> = value.unicode_word_indices().map(|(byte, _)| byte).collect();
    let mut document = TextDocument {
        runs: Vec::new(),
        path: path.to_vec(),
        scroll: Point::default(),
        cell_draft: None,
    };
    let mut nodes: Vec<(NodeId, AccessibleNode)> = Vec::new();
    let mut previous_line = None;
    for (index, (range, geometry)) in segments.iter().enumerate() {
        let offsets = character_offsets(value, range.clone());
        let count = offsets.len() - 1;
        let positions = geometry
            .and_then(|(_, visual, prefix)| character_geometry_from(visual, count, None, prefix));
        let line = geometry.map(|(bounds, _, _)| bounds.y);
        let mut first = 0;
        loop {
            let limit = (first + RUN_CHARACTERS).min(count);
            let (limit, style, link) = annotated_span(styles, &offsets, first, limit);
            let last = positions
                .as_ref()
                .map_or(limit, |positions| contiguous_end(positions, first, limit));
            let offsets = &offsets[first..=last];
            let start = offsets[0];
            let end = offsets[last - first];
            let text = &value[start..end];
            let id = allocate_id(start, text);
            let mut run = text_run(text, offsets, &starts);
            annotate_run(&mut run, node, style, link, text_system);
            annotate_paragraph(&mut run, styles, start);
            if let Some(((bounds, _, _), positions)) = geometry.as_ref().zip(positions.as_ref()) {
                publish_geometry(
                    &mut run,
                    &positions[first..last],
                    Point {
                        x: layout.bounds.x + bounds.x,
                        y: layout.bounds.y + bounds.y,
                    },
                    bounds.height,
                    scale,
                    layout.world_transform(),
                );
            }
            if (first != 0 || line.is_some() && line == previous_line)
                && let Some((previous_id, previous)) = nodes.last_mut()
            {
                previous.set_next_on_line(id);
                run.set_previous_on_line(*previous_id);
            }
            previous_line = line;
            let trailing_boundary = last < count
                || segments.get(index + 1).is_some_and(|(_, next)| {
                    line.is_some() && next.is_some_and(|(bounds, _, _)| line == Some(bounds.y))
                });
            document.runs.push(Run {
                id,
                offsets: offsets.to_vec(),
                trailing_boundary,
            });
            nodes.push((id, run));
            if last == count {
                break;
            }
            first = last;
        }
    }
    (document, nodes)
}

fn annotated_span<'a>(
    styles: Option<&'a StyledText>,
    offsets: &[usize],
    first: usize,
    limit: usize,
) -> (usize, TextStyle, Option<&'a str>) {
    let Some((span, style, link)) =
        styles.and_then(|s| s.spans(offsets[first]..offsets[limit]).next())
    else {
        return (limit, TextStyle::default(), None);
    };
    // Keep the same character boundaries as the selection and bidi geometry.
    let count = offsets[first..=limit].partition_point(|byte| *byte < span.end);
    (first + count, style, link.map(|l| l.href.as_ref()))
}

fn annotate_paragraph(run: &mut AccessibleNode, document: Option<&StyledText>, start: usize) {
    use xrack_runtime::TextHorizontalAlignment;
    if let Some(image) = document.and_then(|doc| doc.inline_image_at(start))
        && !image.alt().is_empty()
    {
        run.set_description(image.alt());
    }
    let Some(style) = document.map(|doc| doc.paragraph_style_at(start)) else {
        return;
    };
    if style.quote_depth > 0 {
        run.set_level(style.quote_depth.into());
    }
    if let Some(level) = style.heading {
        run.set_level(level.number().into());
    }
    if let Some(cell) = style.cell {
        // Keep the text run role and source byte mapping used for selecting
        // across cells. The parent editor remains one text surface.
        if style.heading.is_none() && style.quote_depth == 0 {
            run.set_level(usize::from(cell.depth) + 1);
        }
        run.set_row_index(cell.row.into());
        run.set_column_index(cell.column.into());
        run.set_row_count(cell.rows.into());
        run.set_column_count(cell.columns.into());
        run.set_row_span(cell.row_span.into());
        run.set_column_span(cell.column_span.into());
    }
    if let Some(item) = style.list {
        use xrack_runtime::ListKind;
        run.set_level(item.depth.into());
        let list_style = match item.kind {
            ListKind::Bullet => match style.list_style {
                xrack_runtime::ListStyle::Square => accesskit::ListStyle::Square,
                xrack_runtime::ListStyle::Circle => accesskit::ListStyle::Circle,
                _ => accesskit::ListStyle::Disc,
            },
            ListKind::Numbered { .. } if style.list_style != xrack_runtime::ListStyle::Default => {
                accesskit::ListStyle::Other
            }
            ListKind::Numbered { .. } => accesskit::ListStyle::Numeric,
            ListKind::Task { checked } => {
                run.set_toggled(if checked {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                });
                accesskit::ListStyle::Square
            }
        };
        run.set_list_style(list_style);
    }
    match style.alignment {
        Some(TextHorizontalAlignment::Center) => run.set_text_align(accesskit::TextAlign::Center),
        Some(TextHorizontalAlignment::Left) => run.set_text_align(accesskit::TextAlign::Left),
        Some(TextHorizontalAlignment::Right) => run.set_text_align(accesskit::TextAlign::Right),
        Some(TextHorizontalAlignment::Justify) => run.set_text_align(accesskit::TextAlign::Justify),
        _ => {}
    }
}

fn annotate_run(
    run: &mut AccessibleNode,
    node: &Node,
    style: TextStyle,
    link: Option<&str>,
    system: Option<&TextSystem>,
) {
    if let Some(n) = style
        .font_variations
        .as_ref()
        .and_then(|axes| axes.value(b"wght"))
    {
        run.set_font_weight(n.clamp(1., 1000.) as f32);
    } else if let Some(n) = style.font_weight {
        run.set_font_weight(n.value() as f32);
    } else if style.bold {
        run.set_font_weight(700.);
    }
    if style.italic {
        run.set_italic();
    }
    if style.monospace {
        run.set_font_family("monospace");
    } else if let Some(name) = &style.font_family {
        run.set_font_family(name.as_str());
    }
    if style.has_typography() {
        let font = system.map_or_else(
            || {
                xrack_layout::InlineFontMetrics::resolve(
                    &style,
                    font_size(node),
                    &Default::default(),
                )
            },
            |sys| sys.inline_font(node, &style),
        );
        run.set_font_size(font.size);
        match style.baseline {
            xrack_runtime::TextBaseline::Normal => {}
            xrack_runtime::TextBaseline::Superscript => {
                run.set_vertical_offset(accesskit::VerticalOffset::Superscript)
            }
            xrack_runtime::TextBaseline::Subscript => {
                run.set_vertical_offset(accesskit::VerticalOffset::Subscript)
            }
        }
    }
    let color = |c: xrack_runtime::Color| {
        let [red, green, blue, alpha] = c.0.to_be_bytes();
        accesskit::Color {
            red,
            green,
            blue,
            alpha,
        }
    };
    if let Some(tint) = style.color {
        run.set_foreground_color(color(tint));
    }
    if let Some(tint) = style.background {
        run.set_background_color(color(tint));
    }
    if let Some(href) = link {
        run.set_url(href);
    }
    if style.underline || style.strikethrough || style.overline {
        let tint = style
            .color
            .or_else(|| node.color("color"))
            .unwrap_or(xrack_runtime::Color(0x000000ff));
        let line = accesskit::TextDecoration {
            style: accesskit::TextDecorationStyle::Solid,
            color: color(tint),
        };
        if style.underline {
            run.set_underline(line);
        }
        if style.overline {
            run.set_overline(line);
        }
        if style.strikethrough {
            run.set_strikethrough(line);
        }
    }
}

fn text_run(text: &str, offsets: &[usize], word_starts: &[usize]) -> AccessibleNode {
    let mut run = AccessibleNode::new(Role::TextRun);
    run.set_value(text);
    run.set_character_lengths(
        offsets
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) as u8)
            .collect::<Vec<_>>(),
    );
    let words = word_starts.partition_point(|&offset| offset < offsets[0])
        ..word_starts.partition_point(|&offset| offset < offsets[offsets.len() - 1]);
    run.set_word_starts(
        word_starts[words]
            .iter()
            .filter_map(|offset| offsets.binary_search(offset).ok().map(|index| index as u8))
            .collect::<Vec<_>>(),
    );
    run
}

#[derive(Clone, Copy)]
struct CharacterGeometry {
    leading: f32,
    trailing: f32,
    rtl: bool,
}

fn character_geometry(
    visual: &VisualTextLine,
    count: usize,
    newline_width: Option<f32>,
) -> Option<Vec<CharacterGeometry>> {
    character_geometry_from(visual, count, newline_width, 0)
}

fn character_geometry_from(
    visual: &VisualTextLine,
    count: usize,
    newline_width: Option<f32>,
    prefix: usize,
) -> Option<Vec<CharacterGeometry>> {
    let cells = visual.graphemes();
    let cells = &cells[cells.partition_point(|cell| cell.bytes.end <= prefix)..];
    if cells.len() + usize::from(newline_width.is_some()) != count {
        return None;
    }
    let mut cells: Vec<_> = cells
        .iter()
        .map(|cell| CharacterGeometry {
            leading: cell.leading,
            trailing: cell.trailing,
            rtl: cell.rtl,
        })
        .collect();
    if let Some(width) = newline_width {
        let leading = cells.last().map_or(0.0, |cell| cell.trailing);
        let rtl = visual.is_rtl();
        cells.push(CharacterGeometry {
            leading,
            trailing: leading + if rtl { -width } else { width },
            rtl,
        });
    }
    Some(cells)
}

fn contiguous_end(cells: &[CharacterGeometry], first: usize, end: usize) -> usize {
    cells[first..end]
        .windows(2)
        .position(|pair| {
            pair[0].rtl != pair[1].rtl || (pair[0].trailing - pair[1].leading).abs() > 0.01
        })
        .map_or(end, |index| first + index + 1)
}

fn publish_geometry(
    run: &mut AccessibleNode,
    cells: &[CharacterGeometry],
    origin: Point,
    height: f32,
    scale: f64,
    transform: Transform2D<LayoutSpace, WindowSpace>,
) {
    let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
        return;
    };
    let left = first.leading.min(last.trailing);
    let right = first.leading.max(last.trailing);
    let bounds = transform.map_rect(Rect::new(origin.x + left, origin.y, right - left, height));
    run.set_bounds(accesskit::Rect::new(
        f64::from(bounds.x) * scale,
        f64::from(bounds.y) * scale,
        f64::from(bounds.x + bounds.width) * scale,
        f64::from(bounds.y + bounds.height) * scale,
    ));
    run.set_text_direction(if first.rtl {
        TextDirection::RightToLeft
    } else {
        TextDirection::LeftToRight
    });
    if let Some([sx, sy]) = transform.axis_scales()
        && sx > 0.0
        && sy > 0.0
    {
        let scale = scale as f32 * sx;
        run.set_character_positions(
            cells
                .iter()
                .map(|cell| (cell.leading - first.leading).abs() * scale)
                .collect::<Vec<_>>(),
        );
        run.set_character_widths(
            cells
                .iter()
                .map(|cell| (cell.trailing - cell.leading).abs() * scale)
                .collect::<Vec<_>>(),
        );
    }
}

fn character_offsets(value: &str, range: Range<usize>) -> Vec<usize> {
    let mut offsets = Vec::new();
    for (start, grapheme) in value[range.clone()].grapheme_indices(true) {
        let start = start + range.start;
        if u8::try_from(grapheme.len()).is_ok() {
            offsets.push(start);
        } else {
            // A single AccessKit character can encode at most 255 bytes.
            // The editor still clamps any incoming offset to the actual grapheme.
            offsets.extend(grapheme.char_indices().map(|(offset, _)| start + offset));
        }
    }
    offsets.push(range.end);
    offsets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs_for(node: &Node) -> (TextDocument, Vec<(NodeId, AccessibleNode)>) {
        let rect = Rect::new(0., 0., 500., 120.);
        let mut id = 0;
        project_text(
            node,
            rect,
            &[],
            &Interaction::default(),
            (1., Transform2D::IDENTITY, None, rect),
            None,
            |_, _| {
                id += 1;
                NodeId(id)
            },
        )
    }

    #[test]
    fn rich_table_spans_preserve_accessible_offsets_for_mixed_text() {
        let doc=StyledText::from_html("<table><tr><td colspan='2' rowspan='2'>甲<br>عربي</td><td>123</td></tr><tr><td>🙂</td></tr></table>").unwrap();
        let mut field = Node::new("TextArea", Some("f"));
        field.set_editable_styled_text(doc.clone());
        let (_, runs) = runs_for(&field);
        assert_eq!(
            runs.iter()
                .map(|(_, r)| r.value().unwrap_or(""))
                .collect::<String>(),
            doc.text()
        );
        for word in ["甲", "عربي"] {
            let run = &runs
                .iter()
                .find(|(_, r)| r.value().unwrap_or("").contains(word))
                .unwrap()
                .1;
            assert_eq!((run.column_index(), run.row_index()), (Some(0), Some(0)));
            assert_eq!((run.column_span(), run.row_span()), (Some(2), Some(2)));
        }
    }

    #[test]
    fn rich_table_accessibility_keeps_coordinates_and_text_offsets_on_cell_runs() {
        let rich = StyledText::from_markdown("| Name | Qty |\n|---|---|\n| 北 | 12 |").unwrap();
        let mut area = Node::new("TextArea", Some("notes"));
        area.set_property("text", rich.text().to_owned().into());
        area.set_property("styled-content", rich.clone().into());
        let (_, runs) = runs_for(&area);
        assert_eq!(
            runs.iter()
                .map(|(_, n)| n.value().unwrap())
                .collect::<String>(),
            rich.text()
        );
        for (label, row, col) in [("Name", 0, 0), ("Qty", 0, 1), ("北", 1, 0), ("12", 1, 1)] {
            let run = &runs
                .iter()
                .find(|(_, n)| n.value().unwrap().contains(label))
                .unwrap()
                .1;
            assert_eq!(run.row_index(), Some(row));
            assert_eq!(run.column_index(), Some(col));
            assert_eq!((run.row_count(), run.column_count()), (Some(2), Some(2)));
        }
    }

    #[test]
    fn inline_image_alt_description_has_one_grapheme_and_preceding_rtl_runs_keep_offsets() {
        let rich = StyledText::from_html_with_inline_images(
            "شرق<img src='p' alt='Map' width='32' height='24'>北",
            |_| {
                Ok(xrack_runtime::ImageAsset::Loaded(
                    xrack_runtime::LoadedImage::from_rgba8([1, 1], vec![255; 4]).unwrap(),
                ))
            },
        )
        .unwrap();
        let mut area = Node::new("TextArea", Some("document"));
        area.set_property("text", rich.text().to_owned().into());
        area.set_property("styled-content", rich.clone().into());
        let (_, runs) = runs_for(&area);
        let visible = runs
            .iter()
            .map(|(_, n)| n.value().unwrap())
            .collect::<String>();
        assert_eq!(visible, rich.text());
        let image = &runs
            .iter()
            .find(|(_, n)| n.value() == Some(xrack_runtime::INLINE_OBJECT))
            .unwrap()
            .1;
        assert_eq!(image.description(), Some("Map"));
        assert_eq!(image.character_lengths(), &[3]);
    }

    #[test]
    fn structured_lists_expose_level_and_task_semantics_without_extra_offsets() {
        let rich = StyledText::from_html(
            "<ol start='8'><li>one<ul><li class='checked'>two</li></ul></li><li>three</li></ol>",
        )
        .unwrap();
        let mut area = Node::new("TextArea", Some("document"));
        area.set_property("text", rich.text().to_owned().into());
        area.set_property("styled-content", rich.clone().into());
        let (_, runs) = runs_for(&area);
        let visible = runs
            .iter()
            .map(|(_, n)| n.value().unwrap())
            .collect::<String>();
        assert_eq!(visible, rich.text());
        let first = &runs[0].1;
        assert_eq!(first.list_style(), Some(accesskit::ListStyle::Numeric));
        assert_eq!(first.level(), Some(1));
        let task = &runs
            .iter()
            .find(|(_, n)| n.value().unwrap().contains("two"))
            .unwrap()
            .1;
        assert_eq!(task.level(), Some(2));
        assert_eq!(task.list_style(), Some(accesskit::ListStyle::Square));
        assert_eq!(task.toggled(), Some(accesskit::Toggled::True));
        assert_eq!(runs.last().unwrap().1.level(), Some(1));
    }

    #[test]
    fn nested_table_levels_and_marker_styles_keep_original_text_for_selection() {
        let doc=StyledText::from_html("<ul type='circle'><li>Point</li></ul><ol type='I'><li>Plan</li></ol><table><tr><td>Top<table><tr><td><span style='text-transform:uppercase;text-decoration:overline'>Straße</span></td></tr></table></td></tr></table>").unwrap();
        let mut field = Node::new("TextArea", Some("document"));
        field.set_editable_styled_text(doc.clone());
        let (_, runs) = runs_for(&field);
        let text = runs
            .iter()
            .filter_map(|(_, run)| run.value())
            .collect::<String>();
        assert_eq!(text, doc.text());
        let at = |s: &str| {
            &runs
                .iter()
                .find(|(_, r)| r.value().is_some_and(|text| text.contains(s)))
                .unwrap()
                .1
        };
        assert_eq!(at("Point").list_style(), Some(accesskit::ListStyle::Circle));
        assert_eq!(at("Plan").list_style(), Some(accesskit::ListStyle::Other));
        assert_eq!(at("Top").level(), Some(1));
        let inner = at("Straße");
        assert_eq!(inner.level(), Some(2));
        assert_eq!(inner.column_index(), Some(0));
        assert!(inner.overline().is_some());
    }

    #[test]
    fn formatting_boundaries_keep_accessible_text_and_reverse_selection_intact() {
        use xrack_runtime::{StyledLink, StyledRun};
        let value = "北e\u{301}👩‍💻عرب";
        let bold_start = "北".len();
        let link_start = "北e\u{301}".len();
        let bold_end = "北e\u{301}👩‍💻".len();
        let mut area = Node::new("TextArea", Some("document"));
        let style = TextStyle {
            bold: true,
            italic: true,
            monospace: true,
            strikethrough: true,
            color: Some(xrack_runtime::Color(0x2468acff)),
            background: Some(xrack_runtime::Color(0xffd690ff)),
            font_size: xrack_runtime::InlineFontSize::from_pixels(30.),
            baseline: xrack_runtime::TextBaseline::Superscript,
            ..Default::default()
        };
        let rich = StyledText::from_parts(
            value,
            vec![
                StyledRun {
                    start: bold_start,
                    end: link_start,
                    style: style.clone(),
                },
                StyledRun {
                    start: link_start,
                    end: bold_end,
                    style: TextStyle {
                        underline: true,
                        ..style
                    },
                },
            ],
            vec![StyledLink {
                start: link_start,
                end: value.len(),
                href: "https://example.com/field".into(),
            }],
        )
        .unwrap();
        area.set_property("text", value.to_owned().into());
        area.set_property("styled-content", rich.into());
        let (document, runs) = runs_for(&area);
        let values: Vec<_> = runs.iter().map(|(_, n)| n.value().unwrap()).collect();
        assert_eq!(values, ["北", "e\u{301}", "👩‍💻", "عرب"]);
        assert_eq!(values.concat(), value);
        assert_eq!(runs[0].1.font_weight(), None);
        assert_eq!(runs[1].1.font_weight(), Some(700.));
        assert_eq!(runs[1].1.font_family(), Some("monospace"));
        assert!(runs[1].1.is_italic());
        assert_eq!(runs[1].1.underline(), None);
        assert!(runs[2].1.strikethrough().is_some());
        assert_eq!(runs[2].1.underline().unwrap().color.red, 0x24);
        assert_eq!(runs[2].1.foreground_color().unwrap().blue, 0xac);
        assert_eq!(runs[2].1.background_color().unwrap().green, 0xd6);
        assert_eq!(runs[2].1.font_size(), Some(20.));
        assert_eq!(
            runs[2].1.vertical_offset(),
            Some(accesskit::VerticalOffset::Superscript)
        );
        assert!(runs[3].1.background_color().is_none());
        assert_eq!(runs[2].1.url(), Some("https://example.com/field"));
        assert_eq!(runs[2].1.character_lengths(), &["👩‍💻".len() as u8]);
        assert_eq!(runs[3].1.url(), Some("https://example.com/field"));
        assert!(runs[3].1.underline().is_none());
        assert_eq!(runs[3].1.font_weight(), None);
        let position = TextPosition {
            offset: link_start,
            trailing: true,
        };
        let selected = document.selection_at(value.len(), position);
        assert_eq!(selected.focus.node, runs[1].0);
        assert_eq!(document.decode(selected), Some((value.len(), position)));
        for pair in runs.windows(2) {
            assert_eq!(pair[0].1.next_on_line(), Some(pair[1].0));
            assert_eq!(pair[1].1.previous_on_line(), Some(pair[0].0));
        }
        area.set_property("text", "changed".to_owned().into());
        let (_, stale) = runs_for(&area);
        assert_eq!(stale.len(), 1);
        assert!(stale[0].1.url().is_none());
        assert!(stale[0].1.font_weight().is_none());
    }

    #[test]
    fn a_secret_editor_does_not_leak_style_splits_or_destinations() {
        let mut node = Node::new("LineEdit", None);
        let rich = StyledText::from_markdown("a[**key**](#private)").unwrap();
        node.set_property("text", rich.text().to_owned().into());
        node.set_property("styled-content", rich.into());
        node.set_property("input-type", xrack_runtime::InputType::Password.into());
        let (_, runs) = runs_for(&node);
        assert_eq!(runs.len(), 1);
        let run = &runs[0].1;
        assert_eq!(run.value(), Some("••••"));
        assert!(run.url().is_none());
        assert!(run.font_weight().is_none());
    }

    #[test]
    fn round_trips_both_visual_sides_of_a_soft_wrap() {
        let value = "你好世界";
        let document = TextDocument {
            runs: vec![
                Run {
                    id: NodeId(1),
                    offsets: vec![0, 3, 6],
                    trailing_boundary: true,
                },
                Run {
                    id: NodeId(2),
                    offsets: vec![6, 9, 12],
                    trailing_boundary: false,
                },
            ],
            path: Vec::new(),
            scroll: Point::default(),
            cell_draft: None,
        };
        let mut editor = TextEdit::default();
        for (trailing, node, character_index) in [(true, NodeId(1), 2), (false, NodeId(2), 0)] {
            let position = TextPosition {
                offset: 6,
                trailing,
            };
            editor.place_caret(value, position, false);
            let native = document.selection(&editor, value);
            assert_eq!(native.anchor, native.focus);
            assert_eq!(
                native.focus,
                accesskit::TextPosition {
                    node,
                    character_index
                }
            );
            assert_eq!(document.decode(native), Some((6, position)));
        }
    }

    #[test]
    fn publishes_right_to_left_run_geometry_in_logical_character_order() {
        let visual = VisualTextLine::new("aאבb", [0, 3, 1, 5].map(|offset| (offset, 10.0)));
        let cells = character_geometry(&visual, 4, None).unwrap();
        assert_eq!(contiguous_end(&cells, 0, 4), 1);
        assert_eq!(contiguous_end(&cells, 1, 4), 3);
        let mut node = AccessibleNode::new(Role::TextRun);
        publish_geometry(
            &mut node,
            &cells[1..3],
            Point::default(),
            12.0,
            1.0,
            Transform2D::IDENTITY,
        );
        assert_eq!(node.text_direction(), Some(TextDirection::RightToLeft));
        assert_eq!(
            node.bounds(),
            Some(accesskit::Rect::new(10.0, 0.0, 30.0, 12.0))
        );
        assert_eq!(node.character_positions(), Some([0.0, 10.0].as_slice()));
        assert_eq!(node.character_widths(), Some([10.0, 10.0].as_slice()));
    }

    #[test]
    fn links_long_text_runs_on_the_same_line() {
        let value = format!("{} two", "a".repeat(RUN_CHARACTERS + 1));
        let mut field = Node::new("LineEdit", None);
        field.properties.insert("text", value.clone().into());
        let mut id = 0;
        let (document, runs) = project_text(
            &field,
            Rect::new(0.0, 0.0, 800.0, 32.0),
            &[],
            &Interaction::default(),
            (
                1.0,
                Transform2D::IDENTITY,
                None,
                Rect::new(0.0, 0.0, 800.0, 32.0),
            ),
            None,
            |_, _| {
                id += 1;
                NodeId(id)
            },
        );
        let [(first, left), (last, right)] = runs.as_slice() else {
            panic!("expected two runs")
        };
        assert_eq!(left.character_lengths().len(), RUN_CHARACTERS);
        assert_eq!(left.next_on_line(), Some(*last));
        assert_eq!(right.previous_on_line(), Some(*first));
        assert_eq!(right.word_starts(), &[2]);
        let selection = document.selection(&TextEdit::at_end(&value), &value);
        assert_eq!(selection.focus.node, *last);
        assert_eq!(document.decode(selection).unwrap().1.offset, value.len());
    }
}

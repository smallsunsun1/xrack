//! A single projection from committed input and IME state to the text that
//! painting, geometry queries and selection must measure.
use crate::{PasswordMask, Rect, TextAlignment, TextEdit, TextPosition, VisualTextLine};
use std::{borrow::Cow, ops::Range};
use xrack_runtime::{LayoutDirection, Node, StyledText, is_multiline_text_input};

/// Check against the committed value before projecting any marked text.
/// Never index the editor's current text with stale highlighter offsets.
pub fn editor_styles<'a>(node: &'a Node, text: &str) -> Option<&'a StyledText> {
    let style = node.styled_text("styled-content")?;
    (!node.is_password()
        && style.text() == text
        && (!style.runs().is_empty()
            || !style.anchors().is_empty()
            || !style.links().is_empty()
            || !style.paragraphs().is_empty()
            || !style.inline_images().is_empty()
            || node.editable_styled_text().is_some()))
    .then_some(style)
}

pub struct DisplayText<'a> {
    pub content: Cow<'a, str>,
    pub styles: Option<Cow<'a, xrack_runtime::StyledText>>,
    pub selection: Range<usize>,
    pub composition: Range<usize>,
    pub caret: Option<TextPosition>,
    pub placeholder: bool,
}

impl DisplayText<'_> {
    pub fn value(&self) -> &str {
        self.styles
            .as_deref()
            .map_or(&self.content, |style| style.text())
    }
}

pub fn display_text<'a>(
    node: &'a Node,
    value: &'a str,
    editor: Option<&TextEdit>,
    active: bool,
) -> DisplayText<'a> {
    let mut content = Cow::Borrowed(value);
    let mut styles = if is_multiline_text_input(node.kind) {
        editor_styles(node, value).map(Cow::Borrowed)
    } else {
        None
    };
    let mut selection = 0..0;
    let mut composition = 0..0;
    let mut caret = None;
    if let Some(edit) = editor {
        selection = edit.selection(value);
        if !active || edit.preedit.is_empty() {
            caret = Some(edit.position(value));
        } else {
            styles = styles
                .and_then(|style| {
                    style
                        .with_typed_text(
                            selection.clone(),
                            &edit.preedit,
                            edit.typing_style.clone(),
                        )
                        .ok()
                })
                .map(Cow::Owned);
            if styles.is_none() {
                content
                    .to_mut()
                    .replace_range(selection.clone(), &edit.preedit);
            }
            composition = selection.start..selection.start + edit.preedit.len();
            caret = edit.preedit_cursor.map(|cursor| TextPosition {
                offset: composition.start + cursor,
                trailing: cursor > 0,
            });
            selection = edit.preedit_selection().map_or(0..0, |range| {
                composition.start + range.start..composition.start + range.end
            });
        }
    }
    let placeholder = styles.is_none() && content.is_empty();
    if placeholder {
        content = node.text("placeholder-text").unwrap_or("").into();
    } else if node.password_masked() {
        let mask = PasswordMask::for_editor(
            node,
            &content,
            editor.filter(|_| active && composition.is_empty()),
        );
        selection = mask.display_offset(selection.start)..mask.display_offset(selection.end);
        composition = mask.display_offset(composition.start)..mask.display_offset(composition.end);
        if let Some(caret) = &mut caret {
            caret.offset = mask.display_offset(caret.offset);
        }
        content = mask.into_display().into();
    }
    DisplayText {
        content,
        styles,
        selection,
        composition,
        caret,
        placeholder,
    }
}

pub fn entry_origin(
    node: &Node,
    area: Rect,
    line: &VisualTextLine,
    caret: Option<TextPosition>,
    placeholder: bool,
    direction: Option<LayoutDirection>,
    drag_scroll: Option<f32>,
) -> (f32, Option<f32>) {
    let alignment = TextAlignment::editor(node, direction);
    let advance = if placeholder {
        None
    } else {
        caret.map(|position| line.caret_x(position))
    };
    let x = area.x
        + alignment.single_line_view_offset(
            area.width,
            line.width(),
            line.is_rtl(),
            advance,
            if placeholder { None } else { drag_scroll },
        );
    let caret_x = if placeholder {
        caret.map(|_| {
            area.x + alignment.single_line_offset(area.width, 0.0, line.is_rtl(), Some(0.0))
        })
    } else {
        advance.map(|advance| x + advance)
    };
    (x, caret_x)
}

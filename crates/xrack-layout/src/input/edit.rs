use crate::{Interaction, Target};
use std::{ops::Range, time::Duration};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use xrack_runtime::{
    KeyModifiers, Node, TextCommand, floor_grapheme_boundary as boundary, spin_editable,
};

#[derive(Clone, Debug, Default)]
pub struct TextEdit {
    caret: usize,
    pub(crate) typing_style: Option<xrack_runtime::TextStyle>,
    anchor: usize,
    trailing: bool,
    preferred_x: Option<f32>,
    composition: Option<(u64, TextEditContext)>,
    selection_drag: Option<SelectionDrag>,
    horizontal_drag_scroll: Option<f32>,
    pub(crate) password_echo: Option<crate::password::PasswordEcho>,
    pub preedit: String,
    pub preedit_cursor: Option<usize>,
    preedit_anchor: Option<usize>,
}

/// Clamp a drag hit to the visible edge and advance the viewport toward it.
#[doc(hidden)]
pub fn selection_drag_axis(
    pointer: f32,
    start: f32,
    size: f32,
    offset: f32,
    limit: f32,
    elapsed: Duration,
) -> (f32, f32, bool) {
    if size <= 0.0 {
        return (start, offset, false);
    }
    let end = start + size;
    let outside = pointer - pointer.clamp(start, end);
    let speed = (70.0 + outside.abs() * 9.0).min(1600.0) * outside.signum();
    let offset = if outside == 0.0 {
        offset
    } else {
        (offset + speed * elapsed.as_secs_f32()).clamp(0.0, limit)
    };
    let pending = (outside < 0.0 && offset > 0.0) || (outside > 0.0 && offset < limit);
    (
        pointer.clamp(start, end.next_down().max(start)),
        offset,
        pending,
    )
}

#[derive(Clone, Debug)]
struct SelectionDrag {
    unit: SelectionUnit,
    value: String,
    anchor: Range<usize>,
}

#[derive(Clone, Copy, Debug)]
enum SelectionUnit {
    Word,
    Paragraph,
}

impl SelectionUnit {
    fn range(self, text: &str, position: TextPosition, password: bool) -> Range<usize> {
        if password {
            return 0..text.len();
        }
        match self {
            Self::Word => TextEdit::word_at(text, position, false),
            Self::Paragraph => {
                let offset = boundary(text, position.offset);
                let index = if position.trailing {
                    text[..offset]
                        .grapheme_indices(true)
                        .next_back()
                        .map_or(0, |(index, _)| index)
                } else {
                    offset
                };
                let separator = |c| matches!(c, '\n' | '\r' | '\u{2029}');
                let start = text[..index]
                    .char_indices()
                    .rfind(|(_, character)| separator(*character))
                    .map_or(0, |(index, character)| index + character.len_utf8());
                let end = text[index..]
                    .find(separator)
                    .map_or(text.len(), |end| index + end);
                start..end
            }
        }
    }
}

/// A logical offset with affinity to the preceding grapheme at a bidi or wrap boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextPosition {
    pub offset: usize,
    pub trailing: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum EditAction<'a> {
    Insert(&'a str),
    ReplaceAll(&'a str),
    ReplaceRange { start: i64, end: i64, text: &'a str },
    Backspace,
    Delete,
    BackspaceWord,
    DeleteWord,
    Left(bool),
    Right(bool),
    WordLeft(bool),
    WordRight(bool),
    Home(bool),
    End(bool),
    SelectAll,
}

impl EditAction<'_> {
    #[doc(hidden)]
    pub fn word_shortcut(key: &str, modifiers: KeyModifiers, macos: bool) -> Option<Self> {
        let word = if macos {
            modifiers.alt && !modifiers.control
        } else {
            modifiers.control && !modifiers.alt
        };
        if !word || modifiers.meta {
            return None;
        }
        Some(match key {
            "ArrowLeft" => Self::WordLeft(modifiers.shift),
            "ArrowRight" => Self::WordRight(modifiers.shift),
            "Backspace" => Self::BackspaceWord,
            "Delete" => Self::DeleteWord,
            _ => return None,
        })
    }

    pub(crate) fn changes_text(self) -> bool {
        matches!(
            self,
            Self::Insert(_)
                | Self::ReplaceAll(_)
                | Self::ReplaceRange { .. }
                | Self::Backspace
                | Self::Delete
                | Self::BackspaceWord
                | Self::DeleteWord
        )
    }
}

pub(crate) fn word_ranges(text: &str) -> impl DoubleEndedIterator<Item = Range<usize>> + '_ {
    text.split_word_bound_indices()
        .filter(|(_, word)| {
            word.chars()
                .any(|ch| !ch.is_whitespace() && !ch.is_control())
        })
        .map(|(index, word)| index..index + word.len())
}

pub(crate) struct AppliedEdit {
    pub text: String,
    pub start: usize,
    pub removed: String,
    pub inserted: String,
}

impl AppliedEdit {
    pub(crate) fn replace_text(self, original: &str, text: String) -> Self {
        if self.text == text {
            return self;
        }
        let (removed, inserted) = xrack_runtime::StyledText::draft_change(original, &text, None);
        Self {
            start: removed.start,
            removed: original[removed].to_owned(),
            inserted: text[inserted].to_owned(),
            text,
        }
    }

    /// Whole-buffer snapshots from native keyboards must not turn a local
    /// edit into a replacement of the entire styled document.
    pub(crate) fn refine_native(
        &mut self,
        doc: &xrack_runtime::StyledText,
        before: &TextEdit,
        after: &mut TextEdit,
    ) {
        let text = doc.text();
        let selected = before.selection(text);
        let (removed, inserted) =
            xrack_runtime::StyledText::draft_change(text, &self.text, Some(selected.clone()));
        let keep_style = removed == selected && selected.is_empty();
        self.start = removed.start;
        self.removed = text[removed.clone()].to_owned();
        self.inserted = self.text[inserted.clone()].to_owned();
        if self.inserted.contains('\n')
            && doc
                .table_cell_at(removed.start)
                .is_some_and(|p| removed.end <= p.end)
        {
            self.inserted = self.inserted.replace('\n', "\u{2029}");
            self.text.replace_range(inserted, &self.inserted);
        }
        let offset = boundary_after(&self.text, self.start + self.inserted.len());
        after.place_caret(
            &self.text,
            TextPosition {
                offset,
                trailing: !self.inserted.is_empty(),
            },
            false,
        );
        if keep_style {
            after.typing_style.clone_from(&before.typing_style);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelectionState {
    caret: TextPosition,
    anchor: usize,
    typing_style: Option<xrack_runtime::TextStyle>,
}

impl SelectionState {
    pub(crate) fn collapsed(&self) -> bool {
        self.caret.offset == self.anchor
    }
}

fn boundary_after(text: &str, position: usize) -> usize {
    if position == 0 || position >= text.len() {
        return position.min(text.len());
    }
    // Starting at the preceding scalar includes a boundary exactly at position.
    let previous = text.floor_char_boundary(position - 1);
    let mut cursor = GraphemeCursor::new(previous, text.len(), true);
    if let Ok(Some(index)) = cursor.next_boundary(text, 0) {
        return index;
    }
    text.grapheme_indices(true)
        .map(|(index, _)| index)
        .find(|&index| index >= position)
        .unwrap_or(text.len())
}

impl TextEdit {
    #[doc(hidden)]
    pub fn is_composing(&self) -> bool {
        self.composition.is_some() || !self.preedit.is_empty()
    }

    pub fn at_end(text: &str) -> Self {
        Self {
            caret: text.len(),
            anchor: text.len(),
            ..Self::default()
        }
    }

    pub fn caret(&self, text: &str) -> usize {
        boundary(text, self.caret)
    }

    pub fn anchor(&self, text: &str) -> usize {
        boundary(text, self.anchor)
    }

    pub fn position(&self, text: &str) -> TextPosition {
        TextPosition {
            offset: self.caret(text),
            trailing: self.trailing,
        }
    }

    pub fn place_caret(&mut self, text: &str, position: TextPosition, selecting: bool) {
        self.typing_style = None;
        self.set_preedit(String::new(), None);
        self.selection_drag = None;
        self.caret = boundary(text, position.offset);
        self.trailing = position.trailing;
        self.preferred_x = None;
        if !selecting {
            self.anchor = self.caret;
        }
    }

    pub fn set_selection(&mut self, text: &str, anchor: usize, focus: TextPosition) {
        self.place_caret(text, focus, false);
        self.anchor = boundary(text, anchor);
    }

    #[doc(hidden)]
    pub fn has_committed_suggestion(&self, text: &str) -> bool {
        !self.preedit.is_empty() && text[self.selection(text)] == self.preedit
    }

    pub(crate) fn word_at(text: &str, position: TextPosition, password: bool) -> Range<usize> {
        if password {
            return 0..text.len();
        }
        let offset = boundary(text, position.offset);
        let index = if position.trailing || offset == text.len() {
            text[..offset]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(index, _)| index)
        } else {
            offset
        };
        text.split_word_bound_indices()
            .find(|(offset, word)| *offset <= index && index < *offset + word.len())
            .map_or(index..index, |(offset, word)| {
                let end = text
                    .grapheme_indices(true)
                    .find(|(index, _)| *index >= offset + word.len())
                    .map_or(text.len(), |(index, _)| index);
                boundary(text, offset)..end
            })
    }

    #[doc(hidden)]
    pub fn start_word_drag(
        &mut self,
        text: &str,
        position: TextPosition,
        password: bool,
        select_word: bool,
    ) {
        self.start_selection_drag(text, position, password, SelectionUnit::Word, select_word);
    }

    #[doc(hidden)]
    pub fn start_paragraph_drag(&mut self, text: &str, position: TextPosition, password: bool) {
        self.start_selection_drag(text, position, password, SelectionUnit::Paragraph, true);
    }

    fn start_selection_drag(
        &mut self,
        text: &str,
        position: TextPosition,
        password: bool,
        unit: SelectionUnit,
        select: bool,
    ) {
        let anchor = unit.range(text, position, password);
        if select {
            self.set_selection(
                text,
                anchor.start,
                TextPosition {
                    offset: anchor.end,
                    trailing: true,
                },
            );
        } else {
            self.place_caret(text, position, false);
        }
        self.selection_drag = Some(SelectionDrag {
            unit,
            value: text.to_owned(),
            anchor,
        });
    }

    #[doc(hidden)]
    pub fn extend_selection_drag(&mut self, text: &str, position: TextPosition) -> bool {
        let Some(drag) = self.selection_drag.take().filter(|drag| drag.value == text) else {
            return false;
        };
        let range = drag.unit.range(text, position, false);
        let (anchor, caret, trailing) = if range.start < drag.anchor.start {
            (drag.anchor.end, range.start, false)
        } else {
            (drag.anchor.start, drag.anchor.end.max(range.end), true)
        };
        self.set_selection(
            text,
            anchor,
            TextPosition {
                offset: caret,
                trailing,
            },
        );
        self.selection_drag = Some(drag);
        true
    }

    pub(crate) fn preferred_x(&self) -> Option<f32> {
        self.preferred_x
    }

    pub(crate) fn set_preferred_x(&mut self, x: f32) {
        self.preferred_x = Some(x);
    }

    pub fn selection(&self, text: &str) -> Range<usize> {
        let caret = self.caret(text);
        let anchor = self.anchor(text);
        caret.min(anchor)..caret.max(anchor)
    }

    pub(crate) fn selection_state(&self, text: &str) -> SelectionState {
        SelectionState {
            caret: self.position(text),
            anchor: self.anchor(text),
            typing_style: self.typing_style.clone(),
        }
    }

    pub(crate) fn restore_selection(&mut self, text: &str, state: SelectionState) {
        self.set_selection(text, state.anchor, state.caret);
        self.typing_style = state.typing_style;
    }

    pub fn set_preedit(&mut self, value: String, cursor: Option<(usize, usize)>) {
        self.composition = None;
        self.update_preedit(value, cursor);
    }

    /// Project a native marked range without updating the component's committed text.
    #[doc(hidden)]
    pub fn set_native_preedit(
        &mut self,
        committed: &str,
        value: &str,
        marked: Range<usize>,
        selection: Range<usize>,
    ) {
        let prefix = &value[..marked.start];
        let suffix = &value[marked.end..];
        let text = &value[marked];
        // IMEs can mark only part of an existing grapheme when reconverting text.
        if let Some(replaced) = committed
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
        {
            let end = prefix.len() + replaced.len();
            let start = boundary(committed, prefix.len());
            let finish = boundary_after(committed, end);
            let before = &committed[start..prefix.len()];
            let after = &committed[end..finish];
            let typing = if start == finish && self.selection(committed) == (start..finish) {
                self.typing_style.clone()
            } else {
                None
            };
            self.set_selection(
                committed,
                start,
                TextPosition {
                    offset: finish,
                    trailing: false,
                },
            );
            self.typing_style = typing;
            self.set_preedit(
                [before, text, after].concat(),
                Some((selection.start + before.len(), selection.end + before.len())),
            );
        } else {
            self.set_preedit(text.to_owned(), Some((selection.start, selection.end)));
        }
    }

    fn update_preedit(&mut self, value: String, cursor: Option<(usize, usize)>) {
        self.password_echo = None;
        self.horizontal_drag_scroll = None;
        // Keep the active endpoint used for caret placement, and project
        // the other end onto a complete grapheme for native reconversion.
        (self.preedit_cursor, self.preedit_anchor) = match cursor {
            Some((a, b)) if a < b => (Some(boundary(&value, a)), Some(boundary_after(&value, b))),
            Some((a, b)) if b < a => (Some(boundary_after(&value, a)), Some(boundary(&value, b))),
            Some((a, _)) => {
                let pos = boundary(&value, a);
                (Some(pos), Some(pos))
            }
            None => (None, None),
        };
        self.preedit = value;
    }

    /// UTF-8 range within the marked text, separate from the committed selection.
    #[doc(hidden)]
    pub fn preedit_selection(&self) -> Option<Range<usize>> {
        let a = self.preedit_cursor?;
        let b = self.preedit_anchor?;
        (a != b).then_some(a.min(b)..a.max(b))
    }

    #[doc(hidden)]
    pub fn horizontal_drag_scroll(&self) -> Option<f32> {
        self.horizontal_drag_scroll
    }

    #[doc(hidden)]
    pub fn set_horizontal_drag_scroll(&mut self, offset: Option<f32>) {
        self.horizontal_drag_scroll = offset;
    }

    /// Return a replacement value for actions that change the committed text.
    pub fn apply(&mut self, text: &str, action: EditAction<'_>) -> Option<String> {
        self.apply_mode(text, action, false, false)
            .map(|edit| edit.text)
    }

    pub fn apply_multiline(&mut self, text: &str, action: EditAction<'_>) -> Option<String> {
        self.apply_mode(text, action, true, false)
            .map(|edit| edit.text)
    }

    pub(crate) fn apply_mode(
        &mut self,
        text: &str,
        action: EditAction<'_>,
        multiline: bool,
        overwrite: bool,
    ) -> Option<AppliedEdit> {
        self.set_preedit(String::new(), None);
        self.selection_drag = None;
        self.preferred_x = None;
        self.trailing = matches!(
            action,
            EditAction::Right(_) | EditAction::WordRight(_) | EditAction::End(_)
        );
        let caret = self.caret(text);
        let selection = self.selection(text);
        let left = || {
            text[..caret]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(index, _)| index)
        };
        let right = || {
            text[caret..]
                .graphemes(true)
                .next()
                .map_or(caret, |g| caret + g.len())
        };
        let previous_word = || {
            word_ranges(text)
                .rev()
                .find(|word| word.start < caret)
                .map_or(0, |word| boundary(text, word.start))
        };
        let next_word = || {
            word_ranges(text)
                .find(|word| word.end > caret)
                .map_or(text.len(), |word| boundary_after(text, word.end))
        };
        let mut move_caret = |next: usize, selecting: bool| {
            self.typing_style = None;
            self.caret = next;
            if !selecting {
                self.anchor = next;
            }
        };
        let (range, replacement) = match action {
            EditAction::Left(selecting) | EditAction::WordLeft(selecting) => {
                move_caret(
                    if !selecting && !selection.is_empty() {
                        selection.start
                    } else if matches!(action, EditAction::WordLeft(_)) {
                        previous_word()
                    } else {
                        left()
                    },
                    selecting,
                );
                return None;
            }
            EditAction::Right(selecting) | EditAction::WordRight(selecting) => {
                move_caret(
                    if !selecting && !selection.is_empty() {
                        selection.end
                    } else if matches!(action, EditAction::WordRight(_)) {
                        next_word()
                    } else {
                        right()
                    },
                    selecting,
                );
                return None;
            }
            EditAction::Home(selecting) => {
                move_caret(0, selecting);
                return None;
            }
            EditAction::End(selecting) => {
                move_caret(text.len(), selecting);
                return None;
            }
            EditAction::SelectAll => {
                self.typing_style = None;
                self.anchor = 0;
                self.caret = text.len();
                return None;
            }
            EditAction::Backspace if selection.is_empty() => (left()..caret, String::new()),
            EditAction::Delete if selection.is_empty() => (caret..right(), String::new()),
            EditAction::BackspaceWord if selection.is_empty() => {
                (previous_word()..caret, String::new())
            }
            EditAction::DeleteWord if selection.is_empty() => (caret..next_word(), String::new()),
            EditAction::Backspace
            | EditAction::Delete
            | EditAction::BackspaceWord
            | EditAction::DeleteWord => (selection, String::new()),
            EditAction::Insert(value)
            | EditAction::ReplaceAll(value)
            | EditAction::ReplaceRange { text: value, .. } => {
                let normalized;
                let value = if multiline {
                    normalized = value.replace("\r\n", "\n").replace('\r', "\n");
                    normalized.as_str()
                } else {
                    value
                };
                let filtered = value
                    .chars()
                    .filter(|ch| !ch.is_control() || (multiline && *ch == '\n'))
                    .collect::<String>();
                let explicit = match action {
                    EditAction::ReplaceAll(_) => Some(0..text.len()),
                    EditAction::ReplaceRange { start, end, .. } => {
                        let offset = |byte: i64| {
                            boundary(text, usize::try_from(byte.max(0)).unwrap_or(text.len()))
                        };
                        let (start, end) = (offset(start), offset(end));
                        Some(start.min(end)..start.max(end))
                    }
                    _ => None,
                };
                if filtered.is_empty() && !(explicit.is_some() && value.is_empty()) {
                    return None;
                }
                if let Some(range) = explicit {
                    (range, filtered)
                } else if overwrite && selection.is_empty() {
                    let end = overwrite_end(text, caret, &filtered);
                    (caret..end, filtered)
                } else {
                    (selection, filtered)
                }
            }
        };
        if range.is_empty() && replacement.is_empty() {
            return None;
        }
        let next = range.start + replacement.len();
        let mut result = String::with_capacity(text.len() - range.len() + replacement.len());
        result.push_str(&text[..range.start]);
        result.push_str(&replacement);
        result.push_str(&text[range.end..]);
        self.caret = boundary_after(&result, next);
        self.anchor = self.caret;
        self.trailing = !replacement.is_empty();
        Some(AppliedEdit {
            text: result,
            start: range.start,
            removed: text[range].to_owned(),
            inserted: replacement,
        })
    }
}

fn overwrite_end(text: &str, caret: usize, inserted: &str) -> usize {
    // Segment with the preceding grapheme so a combining mark does not consume the next one.
    let previous = text[..caret]
        .graphemes(true)
        .next_back()
        .unwrap_or_default();
    let combined = [previous, inserted].concat();
    let line_break = |cluster: &str| cluster.contains(['\r', '\n']);
    let count = combined
        .grapheme_indices(true)
        .filter(|(offset, _)| *offset >= previous.len())
        .take_while(|(_, cluster)| !line_break(cluster))
        .count();
    caret
        + text[caret..]
            .graphemes(true)
            .take(count)
            .take_while(|cluster| !line_break(cluster))
            .map(str::len)
            .sum::<usize>()
}

/// The focused editor and selection at the start of an asynchronous edit.
#[derive(Clone, Debug)]
pub struct TextEditContext {
    target: Target,
    text: String,
    image_source: Option<xrack_runtime::StyledText>,
    document: Option<xrack_runtime::StyledText>,
    typing_style: Option<xrack_runtime::TextStyle>,
    selection: Range<usize>,
    caret: TextPosition,
    password: bool,
    formatted_paste: bool,
}

impl TextEditContext {
    #[doc(hidden)]
    pub fn clipboard_allowed(node: &Node, command: TextCommand, selected: bool) -> bool {
        match command {
            TextCommand::Copy => selected && !node.is_password(),
            TextCommand::Cut => selected && !node.is_password() && !node.text_read_only(),
            TextCommand::Paste => !node.text_read_only(),
            _ => false,
        }
    }

    pub fn for_clipboard(input: &Interaction, scene: &Node, command: TextCommand) -> Option<Self> {
        let node = scene.interactive_at_path(&input.focused.as_ref()?.path)?;
        if !Self::clipboard_allowed(node, command, true) {
            return None;
        }
        let context = Self::capture(input, scene)?;
        Self::clipboard_allowed(node, command, !context.selection().is_empty()).then_some(context)
    }

    pub fn capture(input: &Interaction, scene: &Node) -> Option<Self> {
        let editor = input.editor.as_ref()?;
        if editor.is_composing() {
            return None;
        }
        let (target, text, selection, caret) = current(input, scene)?;
        let node = scene.at_path(&target.path)?;
        let image_source = if node.kind == xrack_runtime::ItemKind::StyledText {
            node.styled_text("text")
        } else {
            crate::editor_styles(node, &text)
        }
        .filter(|v| {
            !v.inline_images().is_empty() && v.text() == text.as_ref() && !node.is_password()
        })
        .cloned();
        Some(Self {
            target: target.clone(),
            text: text.into_owned(),
            image_source,
            document: scene.at_path(&target.path)?.editable_styled_text().cloned(),
            typing_style: editor.typing_style.clone(),
            selection,
            caret,
            password: scene.at_path(&target.path)?.is_password(),
            formatted_paste: scene
                .at_path(&target.path)?
                .boolean("paste-with-formatting", false),
        })
    }

    pub fn selection(&self) -> &str {
        &self.text[self.selection.clone()]
    }

    /// Plain clipboard flavor. The original selection remains unchanged
    /// for asynchronous cut validation, replacement and IME offsets.
    pub fn clipboard_text(&self) -> String {
        self.image_source
            .as_ref()
            .and_then(|doc| doc.clipboard_text(self.selection.clone()))
            .map_or_else(|| self.selection().to_owned(), |v| v.into_owned())
    }

    /// Check the original request and the current policy before consuming
    /// any optional clipboard representation.
    pub fn wants_formatted_paste(&self, scene: &Node) -> bool {
        self.formatted_paste
            && self.document.is_some()
            && !self.password
            && self.target.node_in(scene).is_some_and(|node| {
                !node.text_read_only()
                    && node.boolean("paste-with-formatting", false)
                    && node.text_document_revision() == self.target.document_revision
                    && node.editable_styled_text() == self.document.as_ref()
            })
    }

    /// Match the plain and rich flavors only for the original, still
    /// writable editor. Callers reject stale focus before delivering input.
    pub fn formatted_paste(
        &self,
        scene: &Node,
        plain: &str,
        html: &str,
    ) -> Option<xrack_runtime::StyledText> {
        if !self.wants_formatted_paste(scene) {
            return None;
        }
        xrack_assets::rich_clipboard::paste(plain, html)
    }

    /// Optional HTML for an outgoing clipboard operation. Keep plain text
    /// available to every host. Never include stale or obscured content.
    pub fn selection_html(&self, scene: &Node) -> Option<String> {
        if self.password || self.selection.is_empty() {
            return None;
        }
        let node = self.target.node_in(scene)?;
        if node.is_password()
            || !node.boolean("copy-with-formatting", false)
            || node.editable_styled_text() != self.document.as_ref()
            || self.target.document_revision != node.text_document_revision()
            || xrack_runtime::text_input_value(node) != self.text
        {
            return None;
        }
        let value = match node.kind {
            xrack_runtime::ItemKind::StyledText => node.styled_text("text")?,
            xrack_runtime::ItemKind::TextEdit | xrack_runtime::ItemKind::TextArea => {
                crate::editor_styles(node, &self.text)?
            }
            _ => return None,
        };
        xrack_assets::rich_clipboard::html(value, self.selection.clone())
    }

    pub fn is_current(&self, input: &Interaction, scene: &Node) -> bool {
        input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.is_composing())
            && self.matches(input, scene)
    }

    fn matches(&self, input: &Interaction, scene: &Node) -> bool {
        current(input, scene).is_some_and(|(target, text, selection, caret)| {
            self.target == *target
                && scene.at_path(&target.path).is_some_and(|node| {
                    node.is_password() == self.password
                        && node.editable_styled_text() == self.document.as_ref()
                })
                && self.typing_style.as_ref()
                    == input
                        .editor
                        .as_ref()
                        .and_then(|edit| edit.typing_style.as_ref())
                && self.text == text
                && self.selection == selection
                && self.caret == caret
        })
    }
}

/// Original owner and committed editing state of a native custom editor.
/// Geometry and marked text can change independently during a composition.
#[derive(Clone)]
pub struct CustomEditContext {
    target: Target,
    owner: Option<xrack_runtime::CustomItemId>,
    revision: u64,
    text: std::rc::Rc<str>,
    anchor: usize,
    focus: usize,
}

impl std::fmt::Debug for CustomEditContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomEditContext")
            .field("target", &self.target)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl CustomEditContext {
    pub fn capture(input: &Interaction, scene: &Node) -> Option<Self> {
        let target = input.focused.as_ref()?;
        let owner = target.node_in(scene)?;
        let client = owner.text_client()?;
        if input.menu_open()
            || client.read_only
            || scene.interactive_at_path(&target.path).is_none()
        {
            return None;
        }
        Some(Self {
            target: target.clone(),
            owner: owner.custom_item_data().id,
            revision: client.revision,
            text: client.text,
            anchor: client.anchor,
            focus: client.focus,
        })
    }

    pub fn is_current(&self, input: &Interaction, scene: &Node) -> bool {
        !input.menu_open()
            && input.focused.as_ref() == Some(&self.target)
            && scene.interactive_at_path(&self.target.path).is_some()
            && self.target.node_in(scene).is_some_and(|node| {
                node.custom_item_data().id == self.owner
                    && node.text_client().is_some_and(|client| {
                        !client.read_only
                            && client.revision == self.revision
                            && client.anchor == self.anchor
                            && client.focus == self.focus
                            && (std::rc::Rc::ptr_eq(&client.text, &self.text)
                                || client.text == self.text)
                    })
            })
    }

    /// Never send a late cancellation to the newly focused client.
    pub fn cancel(&self, scene: &Node) -> bool {
        self.target.node_in(scene).is_some_and(|node| {
            node.custom_item_data().id == self.owner
                && node.text_client().is_some_and(|client| client.composing)
                && node.send_text_event(xrack_runtime::TextClientEvent::Cancel)
        })
    }
}

impl Interaction {
    /// Common capability check for native shortcuts, accessibility and tests.
    /// Delayed writes must also validate their original editor context.
    pub fn allows_text_clipboard(&self, scene: &Node, command: TextCommand) -> bool {
        if self.menu_open() || self.text_composition_active() {
            return false;
        }
        let Some(target) = self.focused.as_ref() else {
            return false;
        };
        let Some(node) = target
            .node_in(scene)
            .filter(|_| scene.interactive_at_path(&target.path).is_some())
        else {
            return false;
        };
        if let Some(client) = node.text_client() {
            let selected = client.anchor != client.focus;
            return !client.composing
                && match command {
                    TextCommand::Copy => selected,
                    TextCommand::Cut => selected && !client.read_only,
                    TextCommand::Paste => !client.read_only,
                    _ => false,
                };
        }
        current(self, scene).is_some_and(|(_, _, selection, _)| {
            TextEditContext::clipboard_allowed(node, command, !selection.is_empty())
        })
    }

    /// Includes the period after composition starts, before the first mark.
    #[doc(hidden)]
    pub fn text_composition_active(&self) -> bool {
        self.editor.as_ref().is_some_and(TextEdit::is_composing)
            || self.custom_composition.is_some()
            || self.list_composition.is_some()
    }

    /// Keys used to navigate or confirm an IME candidate must not also
    /// activate the editor's default action or change the focused control.
    pub fn composition_owns_key(&self, key: &str) -> bool {
        self.text_composition_active() && Self::is_composition_key(key)
    }

    /// Native hosts can receive preedit without a numbered preview session.
    pub fn is_composition_key(key: &str) -> bool {
        matches!(
            key,
            "Enter"
                | "Tab"
                | "Escape"
                | " "
                | "Space"
                | "Backspace"
                | "Delete"
                | "ArrowLeft"
                | "ArrowRight"
                | "ArrowUp"
                | "ArrowDown"
                | "Home"
                | "End"
                | "PageUp"
                | "PageDown"
                | "Shift"
                | "Control"
                | "Meta"
                | "Alt"
        )
    }

    pub fn begin_text_composition(&mut self, scene: &Node, id: u64) -> bool {
        self.set_touch_selection_handles(false);
        let cancelled = self.cancel_text_composition_in(scene, None);
        if let Some(context) = CustomEditContext::capture(self, scene) {
            self.cancel_shortcut_sequence();
            self.custom_composition = Some((id, context));
            return true;
        }
        if let Some(focus) = self.list_typeahead_focus(scene).cloned() {
            self.cancel_shortcut_sequence();
            self.list_composition = Some((id, focus));
            return true;
        }
        let Some(context) = TextEditContext::capture(self, scene)
            .filter(|context| !self.menu_open() && context.can_compose(self, scene))
        else {
            return cancelled;
        };
        self.cancel_shortcut_sequence();
        self.dismiss_choice();
        self.break_text_edit_group();
        if let Some(editor) = &mut self.editor {
            editor.password_echo = None;
            editor.composition = Some((id, context));
        }
        true
    }

    pub fn update_text_composition(&mut self, scene: &Node, id: u64, text: String) -> bool {
        if let Some((active, context)) = &self.custom_composition {
            if *active != id {
                return false;
            }
            if !context.is_current(self, scene) {
                return self.cancel_text_composition_in(scene, Some(id));
            }
            return self.send_text_event(
                scene,
                xrack_runtime::TextClientEvent::Preedit {
                    text: &text,
                    cursor: Some((text.len(), text.len())),
                },
            );
        }
        let (current_id, valid) = match self.text_composition(scene) {
            Some(composition) => composition,
            None => return false,
        };
        if id != current_id {
            return false;
        }
        if !valid {
            return self.cancel_text_composition_in(scene, Some(id));
        }
        if let Some(editor) = &mut self.editor {
            let end = text.len();
            editor.update_preedit(text, Some((end, end)));
        }
        true
    }

    pub fn finish_text_composition(&mut self, scene: &Node, id: u64) -> (bool, bool) {
        let commit = self.text_composition(scene) == Some((id, true));
        if commit && self.custom_composition.take().is_some() {
            return (true, true);
        }
        let ended = self.cancel_text_composition_in(scene, Some(id));
        (ended, commit)
    }

    /// Resolve an IME session once. Only a built-in editor or typeahead may
    /// consume the returned insertion. Custom clients receive their own event.
    pub fn resolve_text_composition(&mut self, scene: &Node, id: u64, text: &str) -> (bool, bool) {
        let custom = self.custom_composition.is_some();
        let (ended, commit) = self.finish_text_composition(scene, id);
        if custom && commit {
            use xrack_runtime::TextClientEvent;
            self.send_text_event(
                scene,
                if text.is_empty() {
                    TextClientEvent::Cancel
                } else {
                    TextClientEvent::Commit(text)
                },
            );
        }
        (ended, commit && !custom && !text.is_empty())
    }

    /// Cancel a live session using the current scene. Never retain a Node from
    /// the previous frame: reading its widget fields can restore obsolete data.
    pub fn cancel_text_composition_in(&mut self, scene: &Node, id: Option<u64>) -> bool {
        if let Some((active, context)) = &self.custom_composition
            && id.is_none_or(|id| id == *active)
        {
            context.cancel(scene);
        }
        self.cancel_text_composition(id)
    }

    /// Clear bookkeeping when a host no longer has a scene.
    pub fn cancel_text_composition(&mut self, id: Option<u64>) -> bool {
        if self
            .custom_composition
            .as_ref()
            .is_some_and(|(current, _)| id.is_none_or(|id| id == *current))
        {
            self.custom_composition = None;
            return true;
        }
        if self
            .list_composition
            .as_ref()
            .is_some_and(|(current_id, _)| id.is_none_or(|id| id == *current_id))
        {
            self.list_composition = None;
            return true;
        }
        if let Some(editor) = &mut self.editor
            && let Some((current_id, _)) = &editor.composition
            && id.is_none_or(|id| id == *current_id)
        {
            editor.set_preedit(String::new(), None);
            return true;
        }
        false
    }

    // Only relocate the current IME session. In-flight clipboard requests
    // still need to validate their original target and document snapshot.
    pub(crate) fn move_composition(&mut self, from: &Target, to: &Target) {
        if from.mounted_item().is_none()
            || from.mounted_item() != to.mounted_item()
            || from.row_key != to.row_key
        {
            return;
        }
        if let Some((_, context)) = self.editor.as_mut().and_then(|e| e.composition.as_mut())
            && context.target == *from
        {
            context.target = to.clone();
        }
        if let Some((_, context)) = &mut self.custom_composition
            && context.target == *from
        {
            context.target = to.clone();
        }
    }

    pub(crate) fn reconcile_text_composition(&mut self, scene: &Node) {
        if let Some((id, false)) = self.text_composition(scene) {
            self.cancel_text_composition_in(scene, Some(id));
        }
    }

    fn text_composition(&self, scene: &Node) -> Option<(u64, bool)> {
        if let Some((id, context)) = &self.custom_composition {
            return Some((*id, context.is_current(self, scene)));
        }
        if let Some((id, focus)) = &self.list_composition {
            return Some((*id, self.list_typeahead_focus(scene) == Some(focus)));
        }
        let (id, context) = self.editor.as_ref()?.composition.as_ref()?;
        Some((*id, !self.menu_open() && context.can_compose(self, scene)))
    }
}

impl TextEditContext {
    /// Validate an ongoing native composition even while marked text is
    /// displayed. Clipboard replies must use is_current instead.
    #[doc(hidden)]
    pub fn can_compose(&self, input: &Interaction, scene: &Node) -> bool {
        self.matches(input, scene)
            && scene
                .interactive_at_path(&self.target.path)
                .is_some_and(|node| !node.text_read_only())
    }
}

fn current<'a>(
    input: &'a Interaction,
    scene: &'a Node,
) -> Option<(
    &'a Target,
    std::borrow::Cow<'a, str>,
    Range<usize>,
    TextPosition,
)> {
    let target = input.focused.as_ref()?;
    let node = scene
        .interactive_at_path(&target.path)
        .filter(|node| input.is_text_editor(node, target) || spin_editable(node))?;
    if !target.matches_node(node)
        || scene.row_key_at(&target.path) != target.row_key
        || target.document_revision != node.text_document_revision()
    {
        return None;
    }
    let editor = input.editor.as_ref()?;
    let text = input.editor_value(node);
    let selection = editor.selection(&text);
    let caret = editor.position(&text);
    Some((target, text, selection, caret))
}

#[cfg(test)]
mod word_tests {
    use super::*;

    #[test]
    fn caret_boundary_matches_full_segmentation_inside_utf8_and_clusters() {
        for text in [
            "",
            "ASCII\r\nline",
            "Préfixe a\u{301} 🧑‍💻 👋🏽",
            "🇩🇪🇨🇦🇺🇸🇫\r\nक्\u{200d}ष, \u{0600}x",
        ] {
            for position in 0..=text.len() + 1 {
                let expected = if position >= text.len() {
                    text.len()
                } else {
                    text.grapheme_indices(true)
                        .take_while(|(index, _)| *index <= position)
                        .last()
                        .map_or(0, |(index, _)| index)
                };
                assert_eq!(boundary(text, position), expected, "{text:?} at {position}");
                let after = text
                    .grapheme_indices(true)
                    .map(|(index, _)| index)
                    .find(|&index| index >= position)
                    .unwrap_or(text.len());
                assert_eq!(
                    boundary_after(text, position),
                    after,
                    "{text:?} at {position}"
                );
            }
        }
    }

    #[test]
    fn word_boundaries_keep_combining_sequences_and_joined_emoji_intact() {
        let text = "e\u{301}clair  👩‍💻 猫";
        let emoji = text.find('👩').unwrap();
        let mut editor = TextEdit::at_end(text);
        editor.apply(text, EditAction::WordLeft(false));
        assert_eq!(&text[editor.caret(text)..], "猫");
        editor.apply(text, EditAction::WordLeft(false));
        assert_eq!(editor.caret(text), emoji);
        editor.apply(text, EditAction::WordRight(true));
        assert_eq!(&text[editor.selection(text)], "👩‍💻");
        assert_eq!(
            editor.apply(text, EditAction::DeleteWord).as_deref(),
            Some("e\u{301}clair   猫")
        );

        let word = "first, second";
        let mut editor = TextEdit::at_end(word);
        assert_eq!(
            editor.apply(word, EditAction::BackspaceWord).as_deref(),
            Some("first, ")
        );
        assert_eq!(
            editor
                .apply("first, ", EditAction::BackspaceWord)
                .as_deref(),
            Some("first")
        );
    }

    #[test]
    fn overwrite_counts_new_graphemes_and_respects_line_boundaries() {
        let mut editor = TextEdit::default();
        let text = "e\u{301}👩‍💻\r\n猫";
        let result = editor
            .apply_mode(text, EditAction::Insert("ABC"), true, true)
            .unwrap();
        assert_eq!(result.text, "ABC\r\n猫");
        assert_eq!(result.removed, "e\u{301}👩‍💻");

        editor.place_caret(
            "e猫",
            TextPosition {
                offset: 1,
                trailing: true,
            },
            false,
        );
        let edit = editor
            .apply_mode("e猫", EditAction::Insert("\u{301}"), false, true)
            .unwrap();
        assert_eq!(edit.text, "e\u{301}猫");
        assert!(edit.removed.is_empty());

        editor.place_caret(text, TextPosition::default(), false);
        let edit = editor
            .apply_mode(text, EditAction::Insert("\n"), true, true)
            .unwrap();
        assert_eq!(edit.text, format!("\n{text}"));

        editor.set_selection(
            text,
            0,
            TextPosition {
                offset: "e\u{301}".len(),
                trailing: true,
            },
        );
        let edit = editor
            .apply_mode(text, EditAction::Insert("AB"), true, true)
            .unwrap();
        assert_eq!(edit.text, "AB👩‍💻\r\n猫");
    }

    #[test]
    fn pointer_paragraph_drag_keeps_paragraph_boundaries_in_both_directions() {
        let text = "左端\r\nsecond e\u{301} 👩‍💻\u{2029}last line";
        let second = text.find("second").unwrap();
        let third = text.find("last").unwrap();
        let position = |offset| TextPosition {
            offset,
            trailing: false,
        };
        let mut edit = TextEdit::default();
        edit.start_paragraph_drag(text, position(second + 2), false);
        assert_eq!(&text[edit.selection(text)], "second e\u{301} 👩‍💻");

        assert!(edit.extend_selection_drag(text, position(third + 1)));
        assert_eq!(
            &text[edit.selection(text)],
            "second e\u{301} 👩‍💻\u{2029}last line"
        );
        assert!(edit.extend_selection_drag(text, position(0)));
        assert_eq!(&text[edit.selection(text)], "左端\r\nsecond e\u{301} 👩‍💻");
        assert!(edit.extend_selection_drag(text, position(second)));
        assert_eq!(&text[edit.selection(text)], "second e\u{301} 👩‍💻");

        edit.start_paragraph_drag(text, position(0), true);
        assert_eq!(edit.selection(text), 0..text.len());
    }

    #[test]
    fn pointer_word_drag_keeps_its_anchor_when_extending_and_reversing() {
        let text = "alpha e\u{301}clair 👩‍💻 猫";
        let selected = text.find('e').unwrap();
        let after_word = text.find('👩').unwrap() - 1;
        let mut editor = TextEdit::at_end(text);
        editor.start_word_drag(
            text,
            TextPosition {
                offset: after_word,
                trailing: true,
            },
            false,
            true,
        );
        assert_eq!(&text[editor.selection(text)], "e\u{301}clair");
        assert!(editor.extend_selection_drag(
            text,
            TextPosition {
                offset: text.len(),
                trailing: true
            }
        ));
        assert_eq!(&text[editor.selection(text)], "e\u{301}clair 👩‍💻 猫");
        assert!(editor.extend_selection_drag(text, TextPosition::default()));
        assert_eq!(&text[editor.selection(text)], "alpha e\u{301}clair");
        assert!(editor.extend_selection_drag(
            text,
            TextPosition {
                offset: selected,
                trailing: false
            }
        ));
        assert_eq!(&text[editor.selection(text)], "e\u{301}clair");
        assert!(!editor.extend_selection_drag("replacement", TextPosition::default()));

        editor.start_word_drag(text, TextPosition::default(), true, true);
        assert_eq!(editor.selection(text), 0..text.len());

        let position = TextPosition {
            offset: 2,
            trailing: true,
        };
        editor.start_word_drag(text, position, false, false);
        assert_eq!(editor.selection(text), 2..2);
        assert!(editor.extend_selection_drag(
            text,
            TextPosition {
                offset: 3,
                trailing: true
            }
        ));
        assert_eq!(&text[editor.selection(text)], "alpha");
    }

    #[test]
    fn word_shortcuts_respect_the_keyboard_platform_and_alt_graph() {
        let option = KeyModifiers {
            alt: true,
            shift: true,
            ..Default::default()
        };
        let control = KeyModifiers {
            control: true,
            ..Default::default()
        };
        assert!(matches!(
            EditAction::word_shortcut("ArrowLeft", option, true),
            Some(EditAction::WordLeft(true))
        ));
        assert!(EditAction::word_shortcut("ArrowLeft", option, false).is_none());
        assert!(matches!(
            EditAction::word_shortcut("Backspace", control, false),
            Some(EditAction::BackspaceWord)
        ));
        assert!(EditAction::word_shortcut("Backspace", control, true).is_none());
        let both = KeyModifiers {
            alt: true,
            ..control
        };
        assert!(EditAction::word_shortcut("Delete", both, true).is_none());
        assert!(EditAction::word_shortcut("Delete", both, false).is_none());
    }
}

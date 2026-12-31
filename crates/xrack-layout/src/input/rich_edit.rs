//! Apply formatting, typing and clipboard fragments to the same editor history.
use super::*;
use crate::edit::AppliedEdit;
use xrack_runtime::{RichTextCommand, RichTextFormat, RoutedEvent, StyledText};

pub(super) struct EditRequest<'a> {
    pub action: EditAction<'a>,
    pub source: EditSource,
    pub now: Instant,
    content: EditContent<'a>,
}

enum EditContent<'a> {
    Plain,
    Fragment(&'a StyledText),
    Duplicate(&'a StyledText),
    Table(&'a xrack_runtime::TableUpdate),
}

impl<'a> EditRequest<'a> {
    pub fn plain(action: EditAction<'a>, source: EditSource, now: Instant) -> Self {
        Self {
            action,
            source,
            now,
            content: EditContent::Plain,
        }
    }

    pub fn updated_document(
        &self,
        document: &StyledText,
        edit: &AppliedEdit,
        editor: &mut TextEdit,
    ) -> Option<StyledText> {
        let range = edit.start..edit.start + edit.removed.len();
        if let EditContent::Table(update) = self.content {
            if range != update.replaced || update.document.text() != edit.text {
                return None;
            }
            editor.set_selection(
                &edit.text,
                update.selection.start,
                TextPosition {
                    offset: update.selection.end,
                    trailing: !update.selection.is_empty(),
                },
            );
            return Some(update.document.clone());
        }
        let updated = if let EditContent::Fragment(fragment) | EditContent::Duplicate(fragment) =
            self.content
        {
            editor.typing_style = None;
            // Never use style offsets from a string altered by filtering.
            if fragment.text() != edit.inserted {
                return None;
            }
            if matches!(self.content, EditContent::Duplicate(_)) {
                let focus = TextPosition {
                    offset: edit.start + edit.inserted.len(),
                    trailing: true,
                };
                editor.set_selection(&edit.text, edit.start, focus);
                if editor.selection(&edit.text) != (edit.start..focus.offset) {
                    return None;
                }
            } else if fragment.text().bytes().all(|b| b == b'\n')
                && fragment.table_cell_at(1).is_some()
            {
                editor.place_caret(
                    &edit.text,
                    TextPosition {
                        offset: edit.start + 1,
                        trailing: false,
                    },
                    false,
                );
            }
            document.with_fragment(range, fragment)
        } else if self.source == EditSource::Paste {
            document.with_plain_paste(range, &edit.inserted, editor.typing_style.clone())
        } else {
            if !matches!(self.action, EditAction::Insert(_))
                && !(self.source == EditSource::Ime
                    && matches!(self.action, EditAction::ReplaceAll(_)))
            {
                editor.typing_style = None;
            }
            document.with_typed_text(range, &edit.inserted, editor.typing_style.clone())
        }
        .ok()?;
        (updated.text() == edit.text).then_some(updated)
    }
}

pub(super) fn deliver_edit(
    component: &mut impl Component,
    scene: &Node,
    target: &Target,
    text: &str,
    document: Option<&StyledText>,
) -> bool {
    if let Some(document) = document {
        RoutedEvent::EditStyled(document).deliver_input(component, scene, &target.path)
    } else {
        component.edit_at(scene, &target.path, text.to_owned())
    }
}

impl Interaction {
    // Markers are outside the editable string. At their left edge,
    // Backspace reduces nesting before attempting to join paragraphs.
    pub(super) fn rich_block_key(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        action: EditAction<'_>,
        now: Instant,
    ) -> Option<bool> {
        if !matches!(
            action,
            EditAction::Insert("\n" | "\r" | "\r\n") | EditAction::Backspace
        ) {
            return None;
        }
        let target = self.focused.clone()?;
        let node = scene.interactive_at_path(&target.path)?;
        if !target.matches_node(node) || scene.row_key_at(&target.path) != target.row_key {
            return Some(false);
        }
        let doc = node.editable_styled_text()?;
        let editor = self.editor.as_ref()?;
        if editor.is_composing() || !editor.selection(doc.text()).is_empty() {
            return None;
        }
        let at = editor.caret(doc.text());
        let style = doc.paragraph_style_at(at);
        if style.list.is_none() && style.quote_depth == 0 {
            return None;
        }
        let start = at == 0 || doc.text()[..at].ends_with(['\r', '\n', '\u{2029}']);
        if !start {
            return None;
        }
        let change = match action {
            EditAction::Backspace if style.list.is_none() => {
                xrack_runtime::ParagraphFormat::QuoteDepth(style.quote_depth - 1)
            }
            EditAction::Insert(_)
                if style.list.is_none()
                    && (at == doc.text().len()
                        || doc.text()[at..].starts_with(['\r', '\n', '\u{2029}'])) =>
            {
                xrack_runtime::ParagraphFormat::QuoteDepth(style.quote_depth - 1)
            }
            EditAction::Insert(_) if style.list.is_none() => return None,
            EditAction::Backspace => xrack_runtime::ParagraphFormat::OutdentList,
            EditAction::Insert(_)
                if at == doc.text().len()
                    || doc.text()[at..].starts_with(['\r', '\n', '\u{2029}']) =>
            {
                xrack_runtime::ParagraphFormat::List(None)
            }
            _ => return None,
        };
        Some(self.format_selection(
            component,
            scene,
            &target,
            RichTextFormat::Paragraph(change),
            now,
        ))
    }

    pub(crate) fn apply_rich_text_command(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        layout: &LayoutNode,
        focus: &xrack_runtime::FocusTarget,
        command: RichTextCommand,
        now: Instant,
    ) -> bool {
        let Some(handle) = focus.resolve() else {
            return false;
        };
        let modal = self.active_dialog(layout).unwrap_or_default();
        let Some(target) = crate::focus_scope::handle_target(scene, layout, modal, &handle, true)
        else {
            return false;
        };
        if self.focused.as_ref() != Some(&target)
            || self.editor.as_ref().is_some_and(TextEdit::is_composing)
        {
            return false;
        }
        self.sync_editor(scene);
        match command {
            RichTextCommand::Table(operation) => {
                self.apply_table_change(component, scene, &target, operation, now)
            }
            RichTextCommand::SelectCell { previous } => self.move_text_cell(scene, previous),
            RichTextCommand::DuplicateSelection => {
                self.duplicate_selection(component, scene, &target, now)
            }
            RichTextCommand::Insert(fragment) => {
                self.insert_formatted_text(component, scene, &fragment, now)
            }
            RichTextCommand::Format(format) => {
                self.format_selection(component, scene, &target, format, now)
            }
        }
    }

    /// Replace the focused selection as a single atomic edit. Callers receiving
    /// asynchronous clipboard data must first revalidate their TextEditContext.
    #[doc(hidden)]
    pub fn insert_formatted_text(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        fragment: &StyledText,
        now: Instant,
    ) -> bool {
        let Some(target) = self.focused.clone() else {
            return false;
        };
        if self.editor.as_ref().is_none_or(TextEdit::is_composing)
            || target
                .node_in(scene)
                .and_then(Node::editable_styled_text)
                .is_none()
        {
            return false;
        }
        let Ok(fragment) = fragment.normalized_lines() else {
            return false;
        };
        if let Some(doc) = target.node_in(scene).and_then(Node::editable_styled_text)
            && let Some(editor) = &self.editor
            && let selection = editor.selection(doc.text())
            && doc.table_cell_at(selection.start).is_some()
        {
            let Ok(update) = doc.insert_cell_fragment(selection, &fragment) else {
                return false;
            };
            return self.apply_grid_update(component, scene, &target, doc, update, now);
        }
        let request = EditRequest {
            action: EditAction::Insert(fragment.text()),
            source: EditSource::Atomic,
            now,
            content: EditContent::Fragment(&fragment),
        };
        self.apply_text_edit_at(scene, &target, request, |target, text, document| {
            deliver_edit(component, scene, target, text, document)
        })
    }

    fn duplicate_selection(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        target: &Target,
        now: Instant,
    ) -> bool {
        let Some(document) = target.node_in(scene).and_then(Node::editable_styled_text) else {
            return false;
        };
        let Some(editor) = &self.editor else {
            return false;
        };
        let range = editor.selection(document.text());
        if range.is_empty() {
            return false;
        }
        let at = range.end as i64;
        let Ok(fragment) = document.duplicate_fragment(range) else {
            return false;
        };
        let request = EditRequest {
            action: EditAction::ReplaceRange {
                start: at,
                end: at,
                text: fragment.text(),
            },
            source: EditSource::Atomic,
            now,
            content: EditContent::Duplicate(&fragment),
        };
        self.apply_text_edit_at(scene, target, request, |target, text, value| {
            deliver_edit(component, scene, target, text, value)
        })
    }

    pub(super) fn move_text_cell(&mut self, scene: &Node, previous: bool) -> bool {
        let Some(target) = self.focused.as_ref() else {
            return false;
        };
        let Some(node) = target.node_in(scene) else {
            return false;
        };
        if scene.row_key_at(&target.path) != target.row_key
            || node.text_document_revision() != target.document_revision
        {
            return false;
        }
        let value = xrack_runtime::text_input_value(node);
        let Some(doc) = crate::editor_styles(node, value) else {
            return false;
        };
        let Some(editor) = self.editor.as_mut().filter(|editor| !editor.is_composing()) else {
            return false;
        };
        let selection = editor.selection(value);
        let Some(cell) = doc
            .table_cell_at(selection.start)
            .filter(|p| selection.end <= p.end)
        else {
            return false;
        };
        let Some(range) = doc.adjacent_cell(cell.start, previous) else {
            return false;
        };
        editor.set_selection(
            value,
            range.start,
            TextPosition {
                offset: range.end,
                trailing: !range.is_empty(),
            },
        );
        self.break_text_edit_group();
        true
    }

    fn apply_table_change(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        target: &Target,
        operation: xrack_runtime::TableOperation,
        now: Instant,
    ) -> bool {
        let Some(doc) = target
            .node_in(scene)
            .filter(|node| !node.text_read_only())
            .and_then(Node::editable_styled_text)
        else {
            return false;
        };
        let Some(editor) = &self.editor else {
            return false;
        };
        let Ok(update) = doc.edit_table(editor.caret(doc.text()), operation) else {
            return false;
        };
        self.apply_grid_update(component, scene, target, doc, update, now)
    }

    fn apply_grid_update(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        target: &Target,
        doc: &StyledText,
        update: xrack_runtime::TableUpdate,
        now: Instant,
    ) -> bool {
        // A header change has no text delta, even in a one-cell empty grid.
        if update.document.text() == doc.text() {
            return self.commit_annotations(component, scene, target, doc, update.document, now);
        }
        let request = EditRequest {
            action: EditAction::ReplaceRange {
                start: update.replaced.start as i64,
                end: update.replaced.end as i64,
                text: &update.document.text()[update.inserted.clone()],
            },
            source: EditSource::Atomic,
            now,
            content: EditContent::Table(&update),
        };
        self.apply_text_edit_at(scene, target, request, |target, text, value| {
            deliver_edit(component, scene, target, text, value)
        })
    }

    fn format_selection(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        target: &Target,
        format: RichTextFormat,
        now: Instant,
    ) -> bool {
        let Some(node) = target.node_in(scene).filter(|node| {
            !node.text_read_only() && node.text_document_revision() == target.document_revision
        }) else {
            return false;
        };
        let Some(document) = node.editable_styled_text() else {
            return false;
        };
        let Some(editor) = self.editor.as_mut() else {
            return false;
        };
        let text = document.text();
        let selection = editor.selection(text);
        if selection.is_empty()
            && !matches!(
                format,
                RichTextFormat::Paragraph(_) | RichTextFormat::Link(_)
            )
        {
            let Ok(inherited) = document.typing_style_at(selection.start) else {
                return false;
            };
            let current = editor.typing_style.as_ref().unwrap_or(&inherited);
            let updated = format.change_typing_style(current.clone());
            if &updated == current {
                return false;
            }
            editor.typing_style = (updated != inherited).then_some(updated);
            let history = self.history.entry(EditorKey::new(scene, target));
            history.observe_content(text, Some(document));
            history.break_group();
            return true;
        }
        let Ok(updated) = document.with_format(selection, format) else {
            return false;
        };
        self.commit_annotations(component, scene, target, document, updated, now)
    }

    fn commit_annotations(
        &mut self,
        component: &mut impl Component,
        scene: &Node,
        target: &Target,
        document: &StyledText,
        updated: StyledText,
        now: Instant,
    ) -> bool {
        let Some(editor) = &self.editor else {
            return false;
        };
        let text = document.text();
        debug_assert_eq!(updated.text(), text);
        if updated == *document
            || !RoutedEvent::EditStyled(&updated).deliver_input(component, scene, &target.path)
        {
            return false;
        }
        let state = editor.selection_state(text);
        let history = self.history.entry(EditorKey::new(scene, target));
        history.observe_content(text, Some(document));
        let (next, record) = Record::new(
            AppliedEdit {
                text: text.into(),
                start: 0,
                removed: String::new(),
                inserted: String::new(),
            },
            state.clone(),
            state,
        );
        history.push_content(next, record, Group::Atomic, now, Some(&updated));
        if let Some(source) = &mut self.persistent_editor {
            source.document = Some(updated);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::{DocumentMark, InputRoute, StyledRun, TextStyle};
    struct Note(StyledText);
    impl Component for Note {
        fn render(&self) -> Node {
            let mut node = Node::new("TextArea", None);
            node.set_editable_styled_text(self.0.clone());
            node
        }
        fn dispatch(&mut self, _: &str, _: &str) -> bool {
            false
        }
        fn route_input(&mut self, scene: &Node, _: &[usize], input: InputRoute<'_>) -> bool {
            let Some(value) = input.event().styled_update(scene, &self.0, 0) else {
                return false;
            };
            self.0 = value;
            true
        }
    }
    fn focus(note: &Note) -> (Interaction, Target) {
        let scene = note.render();
        let target = Target::from_node(vec![], &scene, true, None);
        let mut input = Interaction::default();
        input.focused = Some(target.clone());
        input.sync_editor(&scene);
        (input, target)
    }
    fn type_word(input: &mut Interaction, ui: &mut Note, value: &str) {
        let now = Instant::now();
        for letter in value.chars() {
            let scene = ui.render();
            input.sync_editor(&scene);
            assert!(input.edit_text(
                ui,
                &scene,
                EditAction::Insert(&letter.to_string()),
                EditSource::Keyboard,
                now
            ));
        }
    }
    fn replay(input: &mut Interaction, ui: &mut Note, redo: bool) {
        let scene = ui.render();
        assert!(input.replay_text_edit(ui, &scene, redo));
    }

    #[test]
    fn rich_table_enter_inserts_a_paragraph_in_the_cell_and_tab_skips_covered_slots() {
        let mut note = Note(
            StyledText::from_html(
                "<table><tr><td colspan='2'>X</td></tr><tr><td>Y</td><td>Z</td></tr></table>",
            )
            .unwrap(),
        );
        let original = note.0.clone();
        let (mut input, _) = focus(&note);
        input.editor.as_mut().unwrap().place_caret(
            note.0.text(),
            TextPosition {
                offset: 2,
                trailing: false,
            },
            false,
        );
        type_word(&mut input, &mut note, "\n");
        assert_eq!(note.0.text(), "\nX\u{2029}\nY\nZ\n");
        assert_eq!(note.0.table_at(2).unwrap().len(), 3);
        replay(&mut input, &mut note, false);
        assert_eq!(note.0, original);
        replay(&mut input, &mut note, true);
        assert!(input.move_text_cell(&note.render(), false));
        let range = input.editor.as_ref().unwrap().selection(note.0.text());
        assert_eq!(&note.0.text()[range], "Y");
    }

    #[test]
    fn inactive_rich_editor_keeps_undo_current_without_publishing_clipboard_permissions() {
        let mut note = Note(StyledText::from_plain_text("Field"));
        let handle = xrack_runtime::FocusHandle::with_text_state(true, true);
        let render = |note: &Note| {
            let mut node = note.render();
            node.set_focus_handle(&handle);
            node.set_property("persistent-selection", true.into());
            node
        };
        let scene = render(&note);
        let target = Target::from_node(Vec::new(), &scene, true, None);
        let mut input = Interaction::default();
        input.set_focus(Some(target.clone()));
        input.set_editor_window_active(false);
        input.sync_editor(&scene);
        input.apply_text_selection(&scene, xrack_runtime::TextCommand::SelectAll);
        assert!(input.format_selection(
            &mut note,
            &scene,
            &target,
            RichTextFormat::Toggle(DocumentMark::Bold),
            Instant::now()
        ));
        let scene = render(&note);
        input.sync_editor(&scene);
        let observers = crate::FocusObservers::default();
        observers.sync_text_editor(&input, &scene);
        assert!(handle.can_undo());
        assert!(
            !handle.can_redo() && !handle.has_focus() && !handle.can_cut() && !handle.can_copy()
        );
        assert_eq!(handle.selected_text(), "Field");
        input.clear_focus();
        observers.sync_text_editor(&input, &scene);
        assert!(handle.can_undo() && !handle.can_copy() && !handle.can_cut());
        input.set_focus(Some(target));
        input.sync_editor(&scene);
        assert!(input.replay_text_edit(&mut note, &scene, false));
        let scene = render(&note);
        input.sync_editor(&scene);
        observers.sync_text_editor(&input, &scene);
        assert!(handle.can_redo() && !handle.can_undo());
    }

    #[test]
    fn rich_table_can_insert_a_child_grid_and_paste_into_it_atomically() {
        let mut note =
            Note(StyledText::from_html("<table><tr><td>AB</td><td>C</td></tr></table>").unwrap());
        let original = note.0.clone();
        let (mut input, _) = focus(&note);
        input.editor.as_mut().unwrap().place_caret(
            note.0.text(),
            TextPosition {
                offset: 2,
                trailing: false,
            },
            false,
        );
        let scene = note.render();
        assert!(input.insert_formatted_text(
            &mut note,
            &scene,
            &StyledText::table(1, 2).unwrap(),
            Instant::now()
        ));
        let child = note.0.clone();
        assert_eq!(child.tables().count(), 2);
        let at = input.editor.as_ref().unwrap().caret(note.0.text());
        assert_eq!(child.paragraph_style_at(at).cell.unwrap().depth, 1);
        let scene = note.render();
        let rich =
            StyledText::from_html("<p align='right'><b>北</b></p><p><a href='#a'>OK</a></p>")
                .unwrap();
        assert!(input.insert_formatted_text(&mut note, &scene, &rich, Instant::now()));
        assert!(note.0.text().contains("北\u{2029}OK"));
        assert_eq!(note.0.links()[0].href, "#a");
        assert_eq!(note.0.table_at(at).unwrap().len(), 2);
        assert_eq!(
            note.0.paragraph_style_at(at).alignment,
            Some(xrack_runtime::TextHorizontalAlignment::Right)
        );
        assert_eq!(note.0, StyledText::from_html(&note.0.to_html()).unwrap());
        replay(&mut input, &mut note, false);
        assert_eq!(note.0, child);
        replay(&mut input, &mut note, false);
        assert_eq!(note.0, original);
    }

    #[test]
    fn paragraph_quote_backspace_decreases_one_level_then_becomes_editable_body() {
        let mut note = Note(StyledText::from_markdown("> > Hello").unwrap());
        let (mut input, _) = focus(&note);
        input.editor.as_mut().unwrap().place_caret(
            note.0.text(),
            TextPosition {
                offset: 0,
                trailing: false,
            },
            false,
        );
        for depth in [1, 0] {
            let scene = note.render();
            assert!(input.edit_text(
                &mut note,
                &scene,
                EditAction::Backspace,
                EditSource::Keyboard,
                Instant::now()
            ));
            assert_eq!(note.0.paragraph_style_at(0).quote_depth, depth);
            assert_eq!(note.0.text(), "Hello");
        }
        replay(&mut input, &mut note, false);
        assert_eq!(note.0.paragraph_style_at(0).quote_depth, 1);
    }

    #[test]
    fn rich_table_an_empty_cell_can_become_a_header_without_a_text_replacement() {
        let mut ui = Note(StyledText::table(1, 1).unwrap());
        let (mut input, target) = focus(&ui);
        input.editor.as_mut().unwrap().place_caret(
            ui.0.text(),
            TextPosition {
                offset: 1,
                trailing: false,
            },
            false,
        );
        let original = ui.0.clone();
        let scene = ui.render();
        assert!(input.apply_table_change(
            &mut ui,
            &scene,
            &target,
            xrack_runtime::TableOperation::ToggleHeader,
            Instant::now()
        ));
        assert!(ui.0.paragraph_style_at(1).cell.unwrap().header);
        assert_eq!(ui.0.text(), original.text());
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, original);
        replay(&mut input, &mut ui, true);
        assert!(ui.0.paragraph_style_at(1).cell.unwrap().header);
    }

    #[test]
    fn formatted_native_snapshot_preserves_neighboring_spans_links_images_and_undo() {
        let original=StyledText::from_html_with_inline_images(
            r##"<blockquote><p>Quote</p></blockquote><table><tr><td colspan="2" style="color:#ff0000">ab🚀cd</td></tr><tr><td><img src="one" alt="Leaf"></td><td><a href="#x">Next</a></td></tr></table>"##,
            |_|Ok(xrack_runtime::ImageAsset::Loaded(xrack_runtime::LoadedImage::from_rgba8([1,1],vec![255;4]).unwrap()))).unwrap();
        let mut ui = Note(original.clone());
        let (mut input, _) = focus(&ui);
        let a = original.text().find('b').unwrap();
        let b = original.text().find('c').unwrap();
        input.editor.as_mut().unwrap().set_selection(
            original.text(),
            b,
            TextPosition {
                offset: a,
                trailing: false,
            },
        );
        let scene = ui.render();
        let next = original.text().replace("b🚀", "你好");
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::ReplaceAll(&next),
            EditSource::Ime,
            Instant::now()
        ));
        let expected = original.with_typed_text(a..b, "你好", None).unwrap();
        assert_eq!(ui.0, expected);
        assert_eq!(
            input.editor.as_ref().unwrap().caret(&next),
            a + "你好".len()
        );
        assert_eq!(ui.0.inline_images().len(), 1);
        assert_eq!(ui.0.links()[0].href, "#x");
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, original);
        assert_eq!(input.editor.as_ref().unwrap().selection(ui.0.text()), a..b);
        replay(&mut input, &mut ui, true);
        assert_eq!(ui.0, expected);
        let scene = ui.render();
        let line = next.replace("你好", "你好\n");
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::ReplaceAll(&line),
            EditSource::Ime,
            Instant::now()
        ));
        assert!(ui.0.text().contains("你好\u{2029}cd"));
        assert_eq!(ui.0.table_at(a).unwrap().len(), 3);
    }

    #[test]
    fn formatted_reconversion_prefers_selected_repetition_and_preserves_new_typing_style() {
        let mut note = Note(StyledText::from_html("<b>x</b><i>x</i><u>x</u>").unwrap());
        let (mut input, _) = focus(&note);
        input.editor.as_mut().unwrap().set_selection(
            "xxx",
            1,
            TextPosition {
                offset: 2,
                trailing: true,
            },
        );
        let scene = note.render();
        assert!(input.edit_text(
            &mut note,
            &scene,
            EditAction::ReplaceAll("xx"),
            EditSource::Ime,
            Instant::now()
        ));
        assert!(note.0.runs()[0].style.bold && note.0.runs()[1].style.underline);
        let e = input.editor.as_mut().unwrap();
        e.place_caret(
            "xx",
            TextPosition {
                offset: 1,
                trailing: false,
            },
            false,
        );
        let typing = TextStyle {
            italic: true,
            word_spacing: xrack_runtime::TextDistance::from_pixels(5.),
            ..Default::default()
        };
        e.typing_style = Some(typing.clone());
        e.set_native_preedit("xx", "xnix", 1..3, 3..3);
        assert_eq!(e.typing_style, Some(typing.clone()));
        let scene = note.render();
        assert!(input.edit_text(
            &mut note,
            &scene,
            EditAction::ReplaceAll("x你x"),
            EditSource::Ime,
            Instant::now()
        ));
        assert_eq!(note.0.runs()[1].style, typing);
        assert_eq!(note.0.runs()[2].start, 4);
    }

    #[test]
    fn formatted_owner_requires_a_precise_styled_update() {
        let note = StyledText::from_markdown("**one** and one").unwrap();
        let mut ui = Note(note.clone());
        let scene = ui.render();
        assert!(
            RoutedEvent::Edit("one")
                .styled_update(&scene, &note, 0)
                .is_none()
        );
        assert!(!RoutedEvent::Edit("one").deliver_input(&mut ui, &scene, &[]));
        assert_eq!(ui.0, note);
        let remaining = note.with_typed_text(0..8, "", None).unwrap();
        assert!(RoutedEvent::EditStyled(&remaining).deliver_input(&mut ui, &scene, &[]));
        assert_eq!(ui.0.text(), "one");
        assert!(ui.0.runs().is_empty());
    }

    #[test]
    fn copying_a_picture_without_a_description_does_not_produce_an_empty_selection() {
        use xrack_runtime::{INLINE_OBJECT, Image, InlineImage, LoadedImage, TextCommand};
        let source =
            Image::Loaded(LoadedImage::from_rgba8([1, 1], vec![130, 20, 80, 255]).unwrap());
        let photo = InlineImage::new(source, "", 21., 13.).unwrap();
        let owner = Note(StyledText::from_inline_image(photo));
        let (mut input, _) = focus(&owner);
        let mut scene = owner.render();
        scene.set_property("copy-with-formatting", true.into());
        input.apply_text_selection(&scene, TextCommand::SelectAll);
        let copy =
            crate::TextEditContext::for_clipboard(&input, &scene, TextCommand::Copy).unwrap();
        assert_eq!(copy.clipboard_text(), INLINE_OBJECT);
        let html = copy.selection_html(&scene).unwrap();
        assert!(html.contains("data:image/png;base64,"));

        let mut target = Note(StyledText::from_plain_text("old"));
        let (mut input, _) = focus(&target);
        let mut scene = target.render();
        scene.set_property("paste-with-formatting", true.into());
        input.apply_text_selection(&scene, TextCommand::SelectAll);
        let paste =
            crate::TextEditContext::for_clipboard(&input, &scene, TextCommand::Paste).unwrap();
        assert!(paste.formatted_paste(&scene, "", &html).is_none());
        let value = paste
            .formatted_paste(&scene, &copy.clipboard_text(), &html)
            .unwrap();
        assert!(input.insert_formatted_text(&mut target, &scene, &value, Instant::now()));
        assert_eq!(target.0, owner.0);
        replay(&mut input, &mut target, false);
        assert_eq!(target.0.text(), "old");
        replay(&mut input, &mut target, true);
        assert_eq!(target.0, owner.0);
    }

    #[test]
    fn grouped_history_rebases_style_runs_after_switching_gaps_and_overwriting() {
        let original = StyledText::from_html("<p>01234<b>abc</b>56789<i>def</i>  end</p>").unwrap();
        let mut ui = Note(original.clone());
        let (mut input, _) = focus(&ui);
        let mut snapshots = vec![original];
        for (marker, key) in [('1', "xy"), ('7', "pq"), ('1', "z"), ('8', "ghi")] {
            let at = ui.0.text().find(marker).unwrap() + 1;
            input.editor.as_mut().unwrap().place_caret(
                ui.0.text(),
                TextPosition {
                    offset: at,
                    trailing: false,
                },
                false,
            );
            type_word(&mut input, &mut ui, key);
            snapshots.push(ui.0.clone());
        }
        let scene = ui.render();
        let mut overwrite = scene.clone();
        overwrite.set_property("overwrite-mode", true.into());
        assert!(input.edit_text(
            &mut ui,
            &overwrite,
            EditAction::Insert("P"),
            EditSource::Keyboard,
            Instant::now()
        ));
        snapshots.push(ui.0.clone());
        for value in snapshots[..snapshots.len() - 1].iter().rev() {
            replay(&mut input, &mut ui, false);
            assert_eq!(&ui.0, value);
        }
        for value in &snapshots[1..] {
            replay(&mut input, &mut ui, true);
            assert_eq!(&ui.0, value);
        }
    }

    #[test]
    fn editor_history_restores_named_targets_on_typing_and_same_text_paste() {
        let original = StyledText::from_html(
            "<p><a name='top'></a>A<a name='place'></a>BC<a name='end'></a></p>",
        )
        .unwrap();
        let mut ui = Note(original.clone());
        let (mut input, _) = focus(&ui);
        let select = |input: &mut Interaction, ui: &Note, start, offset| {
            input.editor.as_mut().unwrap().set_selection(
                ui.0.text(),
                start,
                TextPosition {
                    offset,
                    trailing: false,
                },
            );
        };
        select(&mut input, &ui, 1, 1);
        type_word(&mut input, &mut ui, "向北");
        let typed = ui.0.clone();
        assert_eq!(typed.text(), "A向北BC");
        assert_eq!(typed.anchor_position("place"), Some("A向北".len()));
        assert_eq!(typed.anchor_position("end"), Some(typed.text().len()));
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0.anchors(), original.anchors());
        assert_eq!(ui.0, original);
        replay(&mut input, &mut ui, true);
        assert_eq!(ui.0, typed);

        let offset = "A向北".len();
        select(&mut input, &ui, offset, offset + 1);
        let fragment = StyledText::from_html("<a name='replacement'></a>B").unwrap();
        let scene = ui.render();
        assert!(input.insert_formatted_text(&mut ui, &scene, &fragment, Instant::now()));
        let pasted = ui.0.clone();
        assert_eq!(pasted.text(), typed.text());
        assert_eq!(pasted.anchor_position("place"), None);
        assert_eq!(pasted.anchor_position("replacement"), Some(offset));
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, typed);
        replay(&mut input, &mut ui, true);
        assert_eq!(ui.0, pasted);
    }

    #[test]
    fn inline_image_history_rebases_neighbors_and_copies_escaped_alternatives() {
        use xrack_runtime::{Image, InlineImage, LoadedImage, TextCommand};
        let picture = |alt: &str| {
            let rgba = vec![125; 512 * 512 * 4];
            let image = Image::Loaded(LoadedImage::from_rgba8([512, 512], rgba).unwrap());
            StyledText::from_inline_image(InlineImage::new(image, alt, 26., 32.).unwrap())
        };
        let first = picture("A <tag>");
        let second = picture("B");
        let mut ui = Note(StyledText::from_plain_text("北"));
        let (mut input, _) = focus(&ui);
        let scene = ui.render();
        assert!(input.insert_formatted_text(&mut ui, &scene, &first, Instant::now()));
        let initial = ui.0.clone();
        assert_eq!(initial.plain_text_with_alternatives(), "北A <tag>");
        input.editor.as_mut().unwrap().set_selection(
            initial.text(),
            3,
            TextPosition {
                offset: 6,
                trailing: false,
            },
        );
        let mut scene = ui.render();
        scene.set_property("copy-with-formatting", true.into());
        let copied =
            crate::TextEditContext::for_clipboard(&input, &scene, TextCommand::Copy).unwrap();
        assert_eq!(copied.selection(), xrack_runtime::INLINE_OBJECT);
        assert_eq!(copied.clipboard_text(), "A <tag>");
        assert!(
            copied
                .selection_html(&scene)
                .unwrap()
                .contains("A &lt;tag&gt;")
        );
        assert!(input.insert_formatted_text(&mut ui, &scene, &second, Instant::now()));
        let replaced = ui.0.clone();
        assert_eq!(initial.text(), replaced.text());
        assert_eq!(replaced.plain_text_with_alternatives(), "北B");
        assert!(!copied.is_current(&input, &ui.render()));
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, initial);
        replay(&mut input, &mut ui, true);
        assert_eq!(ui.0, replaced);
        type_word(&mut input, &mut ui, "east");
        assert_eq!(ui.0.plain_text_with_alternatives(), "北Beast");
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, replaced);
        let scene = ui.render();
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::Backspace,
            EditSource::Keyboard,
            Instant::now()
        ));
        assert_eq!(ui.0.text(), "北");
        assert!(ui.0.inline_images().is_empty());
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, replaced);
    }

    #[test]
    fn structured_lists_empty_enter_backspace_and_task_edits_have_atomic_history() {
        use xrack_runtime::{ListMarker, ParagraphFormat};
        let source = StyledText::from_markdown("- [x] done").unwrap();
        let mut ui = Note(source.clone());
        let (mut input, _) = focus(&ui);
        type_word(&mut input, &mut ui, "\n");
        assert_eq!(ui.0.text(), "done\n");
        assert_eq!(ui.0.list_marker_at(5), Some(ListMarker::Task(false)));
        let second = ui.0.clone();
        type_word(&mut input, &mut ui, "\n");
        assert_eq!(ui.0.text(), "done\n");
        assert_eq!(ui.0.list_marker_at(5), None);
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, second);
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, source);
        let nested = source
            .with_paragraph_format(0..0, ParagraphFormat::IndentList)
            .unwrap();
        let mut ui = Note(nested.clone());
        let (mut input, _) = focus(&ui);
        input.editor.as_mut().unwrap().place_caret(
            ui.0.text(),
            TextPosition {
                offset: 0,
                trailing: false,
            },
            false,
        );
        for depth in [Some(1), None] {
            let scene = ui.render();
            assert!(input.edit_text(
                &mut ui,
                &scene,
                EditAction::Backspace,
                EditSource::Keyboard,
                Instant::now()
            ));
            assert_eq!(ui.0.text(), "done");
            assert_eq!(
                ui.0.paragraph_style_at(0).list.map(|item| item.depth),
                depth
            );
        }
        replay(&mut input, &mut ui, false);
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, nested);
    }

    #[test]
    fn formatted_small_edits_to_many_ranges_keep_undo_within_the_history_limit() {
        let count = 24576;
        let runs = (0..count)
            .map(|start| StyledRun {
                start,
                end: start + 1,
                style: TextStyle {
                    bold: start % 2 == 0,
                    italic: start % 2 != 0,
                    ..Default::default()
                },
            })
            .collect();
        let initial = StyledText::from_runs("X".repeat(count), runs).unwrap();
        let mut ui = Note(initial.clone());
        let (mut input, _) = focus(&ui);
        input.editor.as_mut().unwrap().place_caret(
            ui.0.text(),
            TextPosition {
                offset: 2,
                trailing: false,
            },
            false,
        );
        type_word(&mut input, &mut ui, "ABC");
        let after = ui.0.clone();
        assert_eq!(after.runs().len(), count);
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, initial);
        replay(&mut input, &mut ui, true);
        assert_eq!(ui.0, after);
    }

    #[test]
    fn formatted_pending_marks_apply_to_preedit_grouped_typing_and_history() {
        let initial = StyledText::from_plain_text("");
        let mut ui = Note(initial.clone());
        let (mut input, target) = focus(&ui);
        let scene = ui.render();
        assert!(input.format_selection(
            &mut ui,
            &scene,
            &target,
            RichTextFormat::Toggle(DocumentMark::Bold),
            Instant::now()
        ));
        let edit = input.editor.as_mut().unwrap();
        edit.set_preedit("拼音".to_owned(), Some((3, 3)));
        let projected = crate::display_text(&scene, "", Some(edit), true);
        assert_eq!(projected.value(), "拼音");
        assert!(projected.styles.as_ref().unwrap().runs()[0].style.bold);
        assert_eq!(ui.0, initial);
        edit.set_preedit(String::new(), None);
        type_word(&mut input, &mut ui, "北e\u{301}");
        assert_eq!(ui.0.runs()[0].end, ui.0.text().len());
        replay(&mut input, &mut ui, false);
        assert_eq!(ui.0, initial);
        assert!(
            input
                .editor
                .as_ref()
                .unwrap()
                .typing_style
                .as_ref()
                .unwrap()
                .bold
        );
        replay(&mut input, &mut ui, true);
        assert!(ui.0.runs()[0].style.bold);
    }

    #[test]
    fn formatted_undo_rebases_links_after_insert_delete_overwrite_and_combining_marks() {
        let source =
            StyledText::from_html(r##"<a href="#a">a</a> <b>B</b> <a href="#c">C</a>"##).unwrap();
        let mut ui = Note(source.clone());
        let (mut input, _) = focus(&ui);
        input.editor.as_mut().unwrap().place_caret(
            ui.0.text(),
            TextPosition {
                offset: 1,
                trailing: true,
            },
            false,
        );
        type_word(&mut input, &mut ui, "\u{301}江");
        let typed = ui.0.clone();
        assert_eq!(typed.links()[0].end, "a\u{301}".len());
        assert_eq!(typed.links()[1].start, typed.text().len() - 1);
        let mut scene = ui.render();
        scene.set_property("overwrite-mode", true.into());
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::Insert("新"),
            EditSource::Keyboard,
            Instant::now()
        ));
        let overwritten = ui.0.clone();
        let scene = ui.render();
        assert!(input.edit_text(
            &mut ui,
            &scene,
            EditAction::Backspace,
            EditSource::Keyboard,
            Instant::now()
        ));
        let deleted = ui.0.clone();
        for expected in [&overwritten, &typed, &source] {
            replay(&mut input, &mut ui, false);
            assert_eq!(&ui.0, expected);
        }
        for expected in [&typed, &overwritten, &deleted] {
            replay(&mut input, &mut ui, true);
            assert_eq!(&ui.0, expected);
        }
    }
}

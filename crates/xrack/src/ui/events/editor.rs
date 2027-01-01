//! Editable controls share draft validation and ordered updates with XR components.
use super::{ControlAction, InputRoute, ItemKind, Mount, Node, Target, Value};
use xrack_runtime::{SearchInput, SearchUpdate, text_input_value};

impl Mount {
    pub(super) fn combo_input(
        &self,
        old: &Node,
        node: &Node,
        action: ControlAction,
        input: InputRoute<'_>,
    ) -> bool {
        use xrack_runtime::{
            ComboEditor, ComboUpdate, combo_editable, prepare_combo_input_with_live_draft,
        };
        let editable = combo_editable(node);
        let before = text_input_value(node);
        let Some(input) = prepare_combo_input_with_live_draft(
            old,
            action,
            || input.is_current(),
            || editable,
            || {
                old.shares_storage_with(node)
                    || (old.model_stamp() == node.model_stamp()
                        && old.properties.get("model") == node.properties.get("model"))
            },
            || text_input_value(old) == before && node.accepts_text_submission(),
        ) else {
            return false;
        };
        let by_value = node.properties.contains_key("current-value");
        let editor = if !editable {
            ComboEditor::None
        } else if node.properties.contains_key("edit-text") {
            ComboEditor::Explicit
        } else {
            ComboEditor::Default
        };
        let mut finished = None;
        let mut handled = false;
        let applied = input.apply(editor, by_value, false, |update| {
            handled |= match update {
                ComboUpdate::Select(selection) if by_value => {
                    self.write("current-value", selection.value.clone())
                }
                ComboUpdate::Select(selection) => {
                    self.write("current-index", (selection.index as i64).into())
                }
                ComboUpdate::ClearIndex => self.write("current-index", (-1i64).into()),
                ComboUpdate::SetFreeText(text) => {
                    self.write("current-value", text.to_owned().into())
                }
                ComboUpdate::SetEditText(text) => self.write("edit-text", text.to_owned().into()),
                ComboUpdate::ResetEditText => false,
                ComboUpdate::FinishEdit { text, accepted } => {
                    if self.has("editing-finished") && self.focus.take_editor_changes(before) {
                        finished =
                            Some((text.to_owned(), accepted || node.accepts_text_submission()));
                    }
                    false
                }
                ComboUpdate::Selected(label) => self.emit("selected", &[label.to_owned().into()]),
                ComboUpdate::ValueSelected(value) => {
                    self.emit("value-selected", std::slice::from_ref(value))
                }
                ComboUpdate::Accepted(text) => self.emit("accepted", &[text.to_owned().into()]),
            };
            true
        });
        if applied && let Some((text, acceptable)) = finished {
            handled |= self.emit("editing-finished", &[text.into(), acceptable.into()]);
        }
        applied && handled
    }
}

impl Target<'_> {
    pub(super) fn edit_text(self, text: &str) -> bool {
        if text_input_value(self.old) != text_input_value(self.node) {
            return false;
        }
        if self.node.kind == ItemKind::SearchField {
            return self.search(SearchInput::Edit(text.to_owned()));
        }
        let property = if self.node.kind == ItemKind::ComboBox {
            "edit-text"
        } else {
            "text"
        };
        let wrote = self.slot.write(property, Value::String(text.to_owned()));
        self.edited(text) || wrote
    }

    pub(super) fn edit_styled(self) -> bool {
        let Some(current) = self.node.editable_styled_text() else {
            return false;
        };
        let Some(next) =
            self.input
                .event()
                .styled_update(self.old, current, self.node.text_document_revision())
        else {
            return false;
        };
        let changed = current.text() != next.text();
        let value = Value::StyledText(next.clone());
        if !self.slot.write("styled-content", value.clone()) {
            return false;
        }
        self.slot.emit("styled-edited", &[value]);
        if changed {
            self.edited(next.text());
        }
        true
    }

    fn edited(self, text: &str) -> bool {
        if self.slot.has("editing-finished") {
            self.slot
                .focus
                .record_editor_edit(text_input_value(self.node), text);
        }
        if self.node.kind == ItemKind::ComboBox
            || xrack_runtime::is_multiline_text_input(self.node.kind)
        {
            self.slot.emit("edited", &[text.to_owned().into()])
        } else {
            self.slot.emit("edited", &[])
        }
    }

    pub(super) fn search(self, input: SearchInput) -> bool {
        input.apply(
            || {
                self.slot.has("search-triggered")
                    && self
                        .with_current(|node| node.boolean("live", false))
                        .unwrap_or(false)
            },
            |update| {
                let (name, text) = match update {
                    SearchUpdate::SetText(text) => {
                        self.slot.write("text", text.to_owned().into());
                        return;
                    }
                    SearchUpdate::Edited(text) => ("edited", text),
                    SearchUpdate::Accepted(text) => ("accepted", text),
                    SearchUpdate::Triggered(text) => ("search-triggered", text),
                    SearchUpdate::Selected(text) => ("selected", text),
                };
                self.slot.emit(name, &[text.to_owned().into()]);
            },
        )
    }
}

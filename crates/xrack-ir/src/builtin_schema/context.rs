//! Restrictions depending on the surrounding document, shared by lowering
//! and editing. Unknown denotes an expression still being typed, never an
//! absent model in a complete document.
use super::{EventParameters, EventSpec, MethodSpec};
use xrack_syntax::{builtins::ItemKind, item_schema::Capability};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChoiceModel {
    #[default]
    Missing,
    Unknown,
    Strings,
    Count,
    Records,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ItemContext {
    pub model: ChoiceModel,
    pub non_exclusive: bool,
    pub repeated: bool,
    pub effects_allowed: bool,
    pub writable_styled_content: bool,
}

impl ItemContext {
    pub fn with_model(model: ChoiceModel) -> Self {
        Self {
            model,
            ..Self::default()
        }
    }
    pub fn group(non_exclusive: bool) -> Self {
        Self {
            non_exclusive,
            ..Self::default()
        }
    }
    pub fn permits_event(self, event: &EventSpec) -> bool {
        if event.name == "styled-edited" {
            return self.writable_styled_content;
        }
        !matches!(event.parameters, EventParameters::ChoiceValue)
            || matches!(self.model, ChoiceModel::Records | ChoiceModel::Unknown)
    }
    fn wheel_without_records(self, kind: ItemKind) -> bool {
        !matches!(self.model, ChoiceModel::Records | ChoiceModel::Unknown)
            && kind.declaration().has(Capability::WheelChoice)
    }
    pub fn permits_binding(self, kind: ItemKind, name: &str) -> bool {
        match (kind, name) {
            (ItemKind::TextArea | ItemKind::TextEdit, "paste-with-formatting") => {
                self.writable_styled_content
            }
            (ItemKind::TextArea | ItemKind::TextEdit, "text") => !self.writable_styled_content,
            (ItemKind::ButtonGroup, "current-index" | "current-value")
            | (ItemKind::ActionGroup, "current-value") => !self.non_exclusive,
            (_, "current-value") => !self.wheel_without_records(kind),
            _ => true,
        }
    }
    pub fn permits_read(self, kind: ItemKind, name: &str) -> bool {
        match (kind, name) {
            (ItemKind::ButtonGroup, "check-state") => self.non_exclusive,
            (ItemKind::ActionGroup, "current-value") => !self.non_exclusive,
            (_, "count" | "current-index" | "current-text" | "current-value") => {
                !self.wheel_without_records(kind)
            }
            _ => true,
        }
    }
    pub fn permits_receiver(self, kind: ItemKind, method: &str) -> bool {
        if kind.declaration().has(Capability::RichTextEditing)
            && Capability::RichTextEditing
                .methods()
                .iter()
                .any(|m| m.name == method)
        {
            return self.writable_styled_content && !self.repeated;
        }
        if kind == ItemKind::ButtonGroup && method == "set-check-state" {
            return self.non_exclusive;
        }
        if !self.repeated {
            return true;
        }
        !matches!(
            method,
            "focus" | "clear-focus" | "open-popup" | "close-popup" | "click" | "animate-click"
        )
    }
    pub fn permits_method(self, kind: ItemKind, method: &MethodSpec) -> bool {
        (!method.handler_only || self.effects_allowed)
            && self.permits_receiver(kind, method.signature.name)
    }
}

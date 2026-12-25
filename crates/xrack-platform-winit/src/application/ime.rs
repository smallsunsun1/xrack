//! Route marked text to its original editor across focus and scene changes.
use super::*;
use xrack_layout::{CustomEditContext, TextEditContext};

pub(crate) enum ImeOwner {
    Editor(TextEditContext),
    Native(CustomEditContext),
    List(Target),
    Cancelled,
}

impl ImeOwner {
    fn capture(input: &Interaction, scene: &Node) -> Self {
        if input.focused_text_client(scene).is_some() {
            return CustomEditContext::capture(input, scene).map_or(Self::Cancelled, Self::Native);
        }
        if let Some(list) = input.list_typeahead_focus(scene) {
            return Self::List(list.clone());
        }
        TextEditContext::capture(input, scene)
            .filter(|ctx| ctx.can_compose(input, scene))
            .map_or(Self::Cancelled, Self::Editor)
    }

    fn current(&self, input: &Interaction, scene: &Node) -> bool {
        match self {
            Self::Editor(context) => context.can_compose(input, scene),
            Self::Native(context) => context.is_current(input, scene),
            Self::List(target) => input.list_typeahead_focus(scene) == Some(target),
            Self::Cancelled => false,
        }
    }
}

impl<C: Component> Application<C> {
    pub(super) fn reconcile_native_ime(&mut self) {
        if let Some(ImeOwner::Native(context)) = &self.ime_owner
            && !context.is_current(&self.input, self.frame.scene())
        {
            self.invalidate_ime();
        }
    }

    pub(super) fn invalidate_ime(&mut self) {
        if matches!(self.ime_owner, Some(ImeOwner::Editor(_)))
            && let Some(editor) = self.input.editor.as_mut()
        {
            editor.set_preedit(String::new(), None);
        }
        if let Some(ImeOwner::Native(context)) = &self.ime_owner {
            context.cancel(self.frame.scene());
        }
        if self.ime_owner.is_some() {
            self.ime_owner = Some(ImeOwner::Cancelled);
        }
    }

    pub(crate) fn handle_ime(&mut self, event: Ime) {
        match event {
            Ime::Enabled => {
                self.ime_owner = None;
                self.ime_marked = false;
            }
            Ime::Disabled => {
                let composing = self.input.text_composition_active();
                self.ime_marked = false;
                let had_native = matches!(self.ime_owner, Some(ImeOwner::Native(_)));
                let unowned = self.ime_owner.is_none();
                self.invalidate_ime();
                if had_native
                    || (unowned
                        && self.input.send_text_event(
                            self.frame.scene(),
                            xrack_runtime::TextClientEvent::Cancel,
                        ))
                {
                    self.refresh_scene();
                }
                if let Some(editor) = &mut self.input.editor {
                    editor.set_preedit(String::new(), None);
                }
                if composing {
                    // A disabled IME need not send a final empty Preedit event.
                    // Publish the cleared state to reactive bindings immediately.
                    self.update_editor();
                } else if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            Ime::Commit(value) => {
                self.ime_marked = false;
                if self.input.menu_open()
                    || self
                        .ime_owner
                        .as_ref()
                        .is_some_and(|o| !o.current(&self.input, self.frame.scene()))
                {
                    self.invalidate_ime();
                    self.ime_owner = None;
                    self.update_editor();
                    return;
                }
                let owner = self.ime_owner.take();
                self.pending_clipboard = None;
                if matches!(owner, Some(ImeOwner::List(_))) {
                    self.list_typeahead_text(&value);
                } else if self.input.send_text_event(
                    self.frame.scene(),
                    xrack_runtime::TextClientEvent::Commit(&value),
                ) {
                    self.refresh_scene();
                } else if !matches!(owner, Some(ImeOwner::Native(_)))
                    && !self.list_typeahead_text(&value)
                {
                    self.edit_text_from(EditAction::Insert(&value), EditSource::Ime);
                }
            }
            Ime::Preedit(value, cursor) => {
                if self.input.menu_open() {
                    self.invalidate_ime();
                    return;
                }
                // Winit sends an empty preedit immediately before a commit.
                // Clear the underline but keep the original owner for that commit.
                if !value.is_empty() {
                    self.pending_clipboard = None;
                    self.input.cancel_shortcut_sequence();
                    // Further preedit events belong to the same session even
                    // when the user moved focus before the last update arrived.
                    if !self.ime_marked {
                        self.ime_owner = Some(ImeOwner::capture(&self.input, self.frame.scene()));
                    }
                }
                self.ime_marked = !value.is_empty();
                if self
                    .ime_owner
                    .as_ref()
                    .is_some_and(|o| !o.current(&self.input, self.frame.scene()))
                {
                    self.invalidate_ime();
                    self.update_editor();
                    return;
                }
                if self.input.send_text_event(
                    self.frame.scene(),
                    xrack_runtime::TextClientEvent::Preedit {
                        text: &value,
                        cursor,
                    },
                ) {
                    self.refresh_scene();
                    return;
                }
                if !value.is_empty() && self.input.editor.is_some() {
                    self.input.dismiss_choice();
                    self.input.break_text_edit_group();
                }
                if let Some(editor) = &mut self.input.editor {
                    editor.set_preedit(value, cursor);
                }
                self.update_editor();
            }
        }
    }
}

use super::*;

impl<C: Component> Application<C> {
    pub(super) fn request_clipboard(&mut self, shortcut: ClipboardShortcut) {
        self.pending_clipboard = None;
        self.input.break_text_edit_group();
        let command = match shortcut {
            ClipboardShortcut::Copy => xrack_runtime::TextCommand::Copy,
            ClipboardShortcut::Cut => xrack_runtime::TextCommand::Cut,
            ClipboardShortcut::Paste => xrack_runtime::TextCommand::Paste,
        };
        if !self
            .input
            .allows_text_clipboard(self.frame.scene(), command)
        {
            return;
        }
        if let Some(target) = self.input.focused.clone()
            && let Some(snapshot) = target
                .node_in(self.frame.scene())
                .and_then(Node::text_client)
        {
            let cut = matches!(shortcut, ClipboardShortcut::Cut);
            let copy = matches!(shortcut, ClipboardShortcut::Copy);
            let context = if copy {
                None
            } else {
                let Some(context) =
                    xrack_layout::CustomEditContext::capture(&self.input, self.frame.scene())
                else {
                    return;
                };
                Some(context)
            };
            let operation = if cut || copy {
                let selection =
                    snapshot.anchor.min(snapshot.focus)..snapshot.anchor.max(snapshot.focus);
                clipboard::Operation::Write(snapshot.text[selection].to_owned())
            } else {
                clipboard::Operation::Read
            };
            if let (Some(port), Some(events)) = (
                &self.clipboard,
                self.state.as_ref().map(|state| &state.host.events),
            ) {
                match port.borrow_mut().request(events, operation) {
                    Ok(id) => {
                        self.pending_clipboard = context.map(|context| {
                            PendingClipboard::new(
                                id,
                                ClipboardContext::NativeEditor { context, cut },
                            )
                        });
                    }
                    Err(error) => eprintln!("XRack clipboard: {error}"),
                }
            }
            return;
        }
        let Some((operation, context)) =
            clipboard::edit_request(&self.input, self.frame.scene(), &shortcut)
        else {
            return;
        };
        let (Some(clipboard), Some(events)) = (
            &self.clipboard,
            self.state.as_ref().map(|state| &state.host.events),
        ) else {
            return;
        };
        match clipboard.borrow_mut().request(events, operation) {
            Ok(id) if !matches!(shortcut, ClipboardShortcut::Copy) => {
                let context = if matches!(shortcut, ClipboardShortcut::Paste) {
                    ClipboardContext::Paste(context)
                } else {
                    ClipboardContext::Cut(context)
                };
                self.pending_clipboard = Some(PendingClipboard::new(id, context));
            }
            Ok(_) => {}
            Err(error) => eprintln!("XRack clipboard: {error}"),
        }
    }

    fn clipboard_reply_ready(&self) -> bool {
        #[cfg(target_os = "ios")]
        return self.ios_application_active && self.focus_active;
        #[cfg(not(target_os = "ios"))]
        true
    }

    pub(super) fn finish_clipboard(&mut self, reply: ClipboardReply) {
        self.accept_clipboard_reply(reply, self.clipboard_reply_ready());
    }

    pub(crate) fn accept_clipboard_reply(&mut self, reply: ClipboardReply, ready: bool) {
        let Some(request) = self
            .pending_clipboard
            .as_mut()
            .filter(|request| request.id == reply.id)
        else {
            if let Err(error) = reply.result {
                eprintln!("XRack clipboard: {error}");
            }
            return;
        };
        let result = match reply.result {
            Ok(ClipboardValue::Text(text)) if !ready && !text.is_empty() => {
                request.deferred_text = Some(text);
                return;
            }
            Ok(result) => result,
            Err(error) => {
                self.pending_clipboard = None;
                eprintln!("XRack clipboard: {error}");
                return;
            }
        };
        let Some(request) = self.pending_clipboard.take() else {
            return;
        };
        if self.component.scene_dirty() {
            self.refresh_scene();
        }
        match (request.context, result) {
            (ClipboardContext::NativeEditor { context, cut }, reply) => {
                let scene = self.frame.scene();
                if !context.is_current(&self.input, scene) {
                    return;
                }
                let Some(node) = self.input.focused_text_client(scene) else {
                    return;
                };
                if node.text_client().is_none_or(|client| client.composing) {
                    return;
                }
                let text = match (cut, reply) {
                    (true, ClipboardValue::Written) => String::new(),
                    (false, ClipboardValue::Text(s)) if !s.is_empty() => s,
                    _ => return,
                };
                if node.send_text_event(xrack_runtime::TextClientEvent::Commit(&text)) {
                    self.refresh_scene();
                }
            }
            (ClipboardContext::Paste(context), ClipboardValue::Formatted { plain, fragment })
                if context.is_current(&self.input, self.frame.scene()) =>
            {
                if context.wants_formatted_paste(self.frame.scene()) {
                    self.edit_with_fragment(
                        EditAction::Insert(fragment.text()),
                        EditSource::Atomic,
                        Some(&fragment),
                    );
                } else {
                    self.edit_text_from(EditAction::Insert(&plain), EditSource::Paste);
                }
            }
            (ClipboardContext::Paste(context), ClipboardValue::Text(text))
                if !text.is_empty() && context.is_current(&self.input, self.frame.scene()) =>
            {
                self.edit_text_from(EditAction::Insert(&text), EditSource::Paste);
            }
            (ClipboardContext::Cut(context), ClipboardValue::Written)
                if context.is_current(&self.input, self.frame.scene()) =>
            {
                self.edit_text_from(EditAction::Delete, EditSource::Atomic);
            }
            (ClipboardContext::Table { destination, apply }, ClipboardValue::Text(text))
                if !text.is_empty()
                    && self.frame.layout().is_some_and(|layout| {
                        self.input
                            .table_paste_target(self.frame.scene(), layout)
                            .as_ref()
                            == Some(&destination)
                    }) =>
            {
                if apply(&text) {
                    self.refresh_scene();
                }
            }
            _ => {}
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn read_ios_clipboard(&mut self, id: u64) {
        if !self
            .pending_clipboard
            .as_ref()
            .is_some_and(|request| request.id == id)
        {
            return;
        }
        if !self.clipboard_reply_ready() {
            self.pending_clipboard = None;
            return;
        }
        let rich=self.pending_clipboard.as_ref().is_some_and(|pending|matches!(&pending.context,ClipboardContext::Paste(context) if context.wants_formatted_paste(self.frame.scene())));
        let result = clipboard::perform_ios(if rich {
            clipboard::Operation::ReadFormatted
        } else {
            clipboard::Operation::Read
        });
        if let Some(events) = self.state.as_ref().map(|state| &state.host.events) {
            events.post(UserEvent::Clipboard(ClipboardReply { id, result }));
        }
    }

    pub(crate) fn finish_deferred_paste(&mut self) {
        if !self.clipboard_reply_ready() {
            return;
        }
        if let Some(request) = &mut self.pending_clipboard
            && let Some(text) = request.deferred_text.take()
        {
            let reply = ClipboardReply {
                id: request.id,
                result: Ok(ClipboardValue::Text(text)),
            };
            self.finish_clipboard(reply);
        }
    }

    pub(super) fn table_clipboard_key(&mut self, event: &KeyEvent) -> bool {
        if !(self.modifiers.control_key() || self.modifiers.super_key()) || self.modifiers.alt_key()
        {
            return false;
        }
        let Key::Character(key) = &event.logical_key else {
            return false;
        };
        let pressed = event.state == ElementState::Pressed && !event.repeat;
        let shift = self.modifiers.shift_key();
        let undo_key = key.eq_ignore_ascii_case("z");
        let redo_key = !shift && key.eq_ignore_ascii_case("y");
        if undo_key || redo_key {
            return self.table_history_key(pressed, shift || redo_key);
        }
        if shift {
            return false;
        }
        if let Some((destination, direction)) = self.frame.layout().and_then(|layout| {
            self.input.table_fill_key(
                self.frame.scene(),
                layout,
                key.as_str(),
                self.input_modifiers(),
            )
        }) {
            if pressed {
                self.pending_clipboard = None;
                if destination.fill(&self.component, self.frame.scene(), direction)
                    || self.component.scene_dirty()
                {
                    self.refresh_scene();
                }
            }
            return true;
        }
        if key.eq_ignore_ascii_case("v") {
            return self.table_paste_key(pressed);
        }
        if !key.eq_ignore_ascii_case("c") {
            return false;
        }
        let Some((path, columns)) = self
            .frame
            .layout()
            .and_then(|layout| self.input.table_copy_target(self.frame.scene(), layout))
        else {
            return false;
        };
        if pressed {
            self.pending_clipboard = None;
            if let (Some(clipboard), Some(events)) = (
                &self.clipboard,
                self.state.as_ref().map(|state| &state.host.events),
            ) && let Some(text) =
                self.component
                    .copy_table_at(self.frame.scene(), &path, &columns)
                && let Err(error) = clipboard
                    .borrow_mut()
                    .request(events, clipboard::Operation::Write(text))
            {
                eprintln!("XRack clipboard: {error}");
            }
        }
        true
    }

    fn table_history_key(&mut self, pressed: bool, redo: bool) -> bool {
        let Some(path) = self.frame.layout().and_then(|layout| {
            self.input
                .table_edit_history_target(self.frame.scene(), layout)
        }) else {
            return false;
        };
        if pressed {
            self.pending_clipboard = None;
            if self
                .component
                .replay_table_edit_at(self.frame.scene(), path, redo)
                || self.component.scene_dirty()
            {
                self.refresh_scene();
            }
        }
        true
    }

    fn table_paste_key(&mut self, pressed: bool) -> bool {
        let Some(destination) = self
            .frame
            .layout()
            .and_then(|layout| self.input.table_paste_target(self.frame.scene(), layout))
        else {
            return false;
        };
        if pressed {
            self.pending_clipboard = None;
            if let (Some(clipboard), Some(events)) = (
                &self.clipboard,
                self.state.as_ref().map(|state| &state.host.events),
            ) && let Some(apply) = destination.prepare(&self.component, self.frame.scene())
            {
                match clipboard
                    .borrow_mut()
                    .request(events, clipboard::Operation::Read)
                {
                    Ok(id) => {
                        self.pending_clipboard = Some(PendingClipboard::new(
                            id,
                            ClipboardContext::Table { destination, apply },
                        ));
                    }
                    Err(error) => eprintln!("XRack clipboard: {error}"),
                }
            }
        }
        true
    }

    pub(super) fn text_shortcut(&mut self, key: &str, shift: bool, repeat: bool) -> bool {
        let clipboard = if key.eq_ignore_ascii_case("c") {
            Some(ClipboardShortcut::Copy)
        } else if key.eq_ignore_ascii_case("x") {
            Some(ClipboardShortcut::Cut)
        } else if key.eq_ignore_ascii_case("v") {
            Some(ClipboardShortcut::Paste)
        } else {
            None
        };
        if let Some(shortcut) = clipboard {
            if !repeat {
                self.request_clipboard(shortcut);
            }
            return true;
        }
        if key.eq_ignore_ascii_case("z") || key.eq_ignore_ascii_case("y") {
            let redo = shift || key.eq_ignore_ascii_case("y");
            if self.replay_text_edit(redo) {
                self.refresh_scene();
            }
            return true;
        }
        false
    }

    pub(super) fn replay_text_edit(&mut self, redo: bool) -> bool {
        self.pending_clipboard = None;
        self.input
            .replay_text_edit(&mut self.component, self.frame.scene(), redo)
    }
}

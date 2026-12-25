use super::*;

impl<C: Component> Application<C> {
    #[cfg(any(target_os = "android", target_os = "ios", test))]
    pub(crate) fn commit_text_preedit(&mut self) {
        let Some(target) = self.input.focused.clone() else {
            return;
        };
        let Some(node) = self.frame.scene().at_path(&target.path) else {
            return;
        };
        let Some(editor) = self
            .input
            .editor
            .as_ref()
            .filter(|editor| !editor.preedit.is_empty())
        else {
            return;
        };
        let value = self.input.editor_value(node);
        let selection = editor.selection(&value);
        let position = selection.start + editor.preedit_cursor.unwrap_or(editor.preedit.len());
        let preedit = editor.preedit.clone();
        let changes_value = value[selection] != preedit;
        if let Some(editor) = self.input.editor.as_mut() {
            editor.set_preedit(String::new(), None);
        }
        if changes_value {
            self.edit_text_from(EditAction::Insert(&preedit), EditSource::Ime);
        }
        if self.input.focused.as_ref() == Some(&target)
            && let Some(value) = self
                .frame
                .scene()
                .at_path(&target.path)
                .map(|node| self.input.editor_value(node).into_owned())
            && let Some(editor) = self.input.editor.as_mut()
        {
            editor.place_caret(
                &value,
                xrack_layout::TextPosition {
                    offset: position.min(value.len()),
                    trailing: false,
                },
                false,
            );
            self.update_editor();
        }
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn finish_committed_suggestion(&mut self) -> bool {
        let same_text = self
            .input
            .focused
            .as_ref()
            .and_then(|target| {
                let node = self.frame.scene().at_path(&target.path)?;
                let editor = self.input.editor.as_ref()?;
                let value = self.input.editor_value(node);
                Some(editor.has_committed_suggestion(&value))
            })
            .unwrap_or(false);
        if same_text {
            self.commit_text_preedit();
        }
        same_text
    }

    pub(super) fn text_key(&mut self, event: &KeyEvent) -> bool {
        if event.state == ElementState::Pressed
            && (self.modifiers.control_key() || self.modifiers.super_key())
            && !self.modifiers.alt_key()
            && let Key::Character(key) = &event.logical_key
            && matches!(key.to_ascii_lowercase().as_str(), "x" | "c" | "v")
            && self.input.focused_text_client(self.frame.scene()).is_some()
        {
            return self.text_shortcut(key, self.modifiers.shift_key(), event.repeat);
        }
        // NativeActivity also delivers keys left unconsumed by the input method.
        // Finish its suggestion region before applying those editing keys.
        #[cfg(target_os = "android")]
        if event.state == ElementState::Pressed
            && matches!(
                event.logical_key,
                Key::Character(_)
                    | Key::Named(
                        NamedKey::Space
                            | NamedKey::Enter
                            | NamedKey::Backspace
                            | NamedKey::Delete
                            | NamedKey::ArrowLeft
                            | NamedKey::ArrowRight
                            | NamedKey::ArrowUp
                            | NamedKey::ArrowDown
                            | NamedKey::Home
                            | NamedKey::End
                            | NamedKey::PageUp
                            | NamedKey::PageDown
                    )
            )
        {
            let focused = self.input.focused.clone();
            self.commit_text_preedit();
            if self.input.focused != focused {
                return true;
            }
        }
        let Some(target) = self.input.focused.clone() else {
            return false;
        };
        let Some(node) = self
            .frame
            .scene()
            .at_path(&target.path)
            .filter(|node| self.input.is_text_editor(node, &target) || spin_editable(node))
        else {
            return false;
        };
        if target.text_link_index().is_some()
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Enter | NamedKey::Space)
            )
        {
            return false;
        }
        let spin = is_spin_box(node.kind);
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|edit| edit.is_composing())
        {
            return true;
        }
        if event.state != ElementState::Pressed {
            return false;
        }
        if combo_editable(node)
            && (match event.logical_key {
                Key::Named(NamedKey::ArrowLeft) => Some(NavigationKey::Left),
                Key::Named(NamedKey::ArrowRight) => Some(NavigationKey::Right),
                _ => None,
            })
            .is_some_and(|key| self.input.combo_completion_accepts(key))
            && self.modifiers.is_empty()
            && !event.repeat
            && self.input.accept_combo_completion(
                &mut self.component,
                self.frame.scene(),
                Instant::now(),
            )
        {
            self.pending_clipboard = None;
            self.refresh_scene();
            return true;
        }
        let shift = self.modifiers.shift_key();
        let shortcut = (self.modifiers.control_key() || self.modifiers.super_key())
            && !self.modifiers.alt_key();
        let multiline = is_multiline_text_input(node.kind);
        if shortcut
            && let Key::Character(key) = &event.logical_key
            && self.text_shortcut(key, shift, event.repeat)
        {
            return true;
        }
        let word_key = match event.logical_key {
            Key::Named(NamedKey::ArrowLeft) => Some("ArrowLeft"),
            Key::Named(NamedKey::ArrowRight) => Some("ArrowRight"),
            Key::Named(NamedKey::Backspace) => Some("Backspace"),
            Key::Named(NamedKey::Delete) => Some("Delete"),
            _ => None,
        };
        if let Some(action) = word_key.and_then(|key| {
            EditAction::word_shortcut(
                key,
                self.input_modifiers(),
                cfg!(any(target_os = "macos", target_os = "ios")),
            )
        }) {
            if let Some((motion, selecting)) = TextAreaMotion::from_word_action(action)
                && self.move_text_caret(motion, selecting)
            {
                return true;
            }
            self.edit_text(action);
            return true;
        }
        if let Some(motion) = navigation_key_value(&event.logical_key).and_then(|key| {
            TextAreaMotion::from_platform_navigation(
                key,
                self.input_modifiers(),
                cfg!(any(target_os = "macos", target_os = "ios")),
            )
        }) && self.move_text_caret(motion, shift)
        {
            return true;
        }
        let action = match &event.logical_key {
            Key::Named(NamedKey::Backspace) => Some(EditAction::Backspace),
            Key::Named(NamedKey::Delete) => Some(EditAction::Delete),
            Key::Named(NamedKey::ArrowLeft) => Some(EditAction::Left(shift)),
            Key::Named(NamedKey::ArrowRight) => Some(EditAction::Right(shift)),
            Key::Named(NamedKey::Home) => Some(EditAction::Home(shift)),
            Key::Named(NamedKey::End) => Some(EditAction::End(shift)),
            Key::Character(key) if shortcut && key.eq_ignore_ascii_case("a") => {
                Some(EditAction::SelectAll)
            }
            Key::Named(NamedKey::Escape) if spin => {
                self.input.discard_spin_draft();
                self.update_editor();
                return true;
            }
            Key::Named(NamedKey::Enter) if spin => {
                self.commit_spin();
                self.update_editor();
                return true;
            }
            Key::Named(NamedKey::Enter) if multiline => Some(EditAction::Insert("\n")),
            Key::Named(NamedKey::Enter) => {
                if !event.repeat {
                    self.submit_text(&target, true);
                }
                return true;
            }
            _ if !shortcut
                && !matches!(event.logical_key, Key::Named(key) if key != NamedKey::Space) =>
            {
                event.text.as_deref().map(EditAction::Insert)
            }
            _ => None,
        };
        if let Some(action) = action {
            self.edit_text(action);
            true
        } else {
            false
        }
    }
}

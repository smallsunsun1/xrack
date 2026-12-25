use super::*;

impl<C: Component> Application<C> {
    pub(super) fn commit_table_edit(&mut self) -> TableEditCommit {
        self.pending_clipboard = None;
        let result = self
            .input
            .finish_table_edit(&mut self.component, self.frame.scene());
        if result == TableEditCommit::Changed {
            self.refresh_scene();
        } else {
            self.update_editor();
        }
        result
    }

    pub(crate) fn cancel_table_edit(&mut self) {
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return;
        }
        if self.input.cancel_table_edit() {
            self.pending_clipboard = None;
            self.update_editor();
        }
    }

    pub(super) fn continue_table_edit(&mut self, origin: &TableEditTarget, backward: bool) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        let Some(target) = self.input.next_table_edit_target(
            &self.component,
            self.frame.scene(),
            layout,
            origin,
            backward,
        ) else {
            return false;
        };
        if self
            .input
            .apply_scroll_requests(self.frame.scene(), layout, [target.scroll_request()])
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        let opened = self.frame.layout().is_some_and(|layout| {
            self.input
                .begin_table_edit_target(self.frame.scene(), layout, &target)
        });
        if opened {
            self.update_editor();
        }
        opened
    }

    pub(super) fn table_edit_key(&mut self, event: &KeyEvent) -> bool {
        let active = self
            .input
            .focused
            .as_ref()
            .is_some_and(|target| self.input.table_cell_editing(&target.path));
        if active
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Escape | NamedKey::Enter)
            )
        {
            if event.state == ElementState::Pressed
                && !event.repeat
                && self
                    .input
                    .editor
                    .as_ref()
                    .is_none_or(|editor| editor.preedit.is_empty())
            {
                if event.logical_key == Key::Named(NamedKey::Enter) {
                    self.commit_table_edit();
                } else {
                    self.cancel_table_edit();
                }
            }
            return true;
        }
        if active || event.state != ElementState::Pressed || event.repeat {
            return false;
        }
        let edit_key = match event.logical_key {
            Key::Named(NamedKey::F2) => true,
            Key::Named(NamedKey::Enter) => self
                .input
                .focused
                .as_ref()
                .and_then(|target| self.frame.scene().at_path(&target.path))
                .is_some_and(|node| matches!(node.kind, ItemKind::TableView | ItemKind::TableCell)),
            _ => false,
        };
        let shortcut = (self.modifiers.control_key() || self.modifiers.super_key())
            && !self.modifiers.alt_key();
        let typed = event.text.as_deref().filter(|text| {
            !shortcut
                && matches!(
                    event.logical_key,
                    Key::Character(_) | Key::Named(NamedKey::Space)
                )
                && !text.is_empty()
                && text.chars().all(|ch| !ch.is_control())
        });
        let started = self.frame.layout().is_some_and(|layout| {
            if edit_key {
                self.input.begin_table_edit(self.frame.scene(), layout)
            } else {
                typed.is_some() && self.input.begin_table_typing(self.frame.scene(), layout)
            }
        });
        if started {
            self.pending_clipboard = None;
            if let Some(text) = typed {
                self.edit_text(EditAction::Insert(text));
            } else {
                self.update_editor();
            }
            return true;
        }
        false
    }

    pub(super) fn spin_key(&mut self, event: &KeyEvent) -> bool {
        let Some(target) = self.input.focused.as_ref() else {
            return false;
        };
        let Some(node) = self
            .frame
            .scene()
            .interactive_at_path(&target.path)
            .filter(|node| is_spin_box(node.kind))
        else {
            return false;
        };
        let action = match event.logical_key {
            Key::Named(NamedKey::ArrowUp) => SpinAction::Increase,
            Key::Named(NamedKey::ArrowDown) => SpinAction::Decrease,
            Key::Named(NamedKey::Home) if !spin_editable(node) => SpinAction::Minimum,
            Key::Named(NamedKey::End) if !spin_editable(node) => SpinAction::Maximum,
            _ => return false,
        };
        if event.state == ElementState::Pressed
            && !node.text_read_only()
            && !self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
        {
            self.apply_control(ControlInput {
                path: target.path.clone(),
                action: ControlAction::Spin(action),
            });
        }
        true
    }

    pub(super) fn context_menu_key(&mut self, event: &KeyEvent) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        if event.state == ElementState::Pressed
            && !event.repeat
            && (event.logical_key == Key::Named(NamedKey::ContextMenu)
                || event.logical_key == Key::Named(NamedKey::F10)
                    && self.modifiers == ModifiersState::SHIFT)
            && self
                .input
                .open_context_menu(self.frame.scene(), layout, true)
        {
            self.pending_clipboard = None;
            self.update_editor();
            return true;
        }
        false
    }

    pub(super) fn shortcut_key(&mut self, event: &KeyEvent) -> bool {
        if event.state != ElementState::Pressed || self.frame.layout().is_none() {
            return false;
        }
        let key = event.unmodified_key.clone();
        let key = match key {
            Key::Character(text) => {
                let mut chars = text.chars();
                let Some(ch) = chars.next().filter(|_| chars.next().is_none()) else {
                    self.input.cancel_shortcut_sequence();
                    return false;
                };
                ShortcutKey::Character(ch.to_ascii_uppercase())
            }
            Key::Named(NamedKey::F1) => ShortcutKey::Function(1),
            Key::Named(NamedKey::F2) => ShortcutKey::Function(2),
            Key::Named(NamedKey::F3) => ShortcutKey::Function(3),
            Key::Named(NamedKey::F4) => ShortcutKey::Function(4),
            Key::Named(NamedKey::F5) => ShortcutKey::Function(5),
            Key::Named(NamedKey::F6) => ShortcutKey::Function(6),
            Key::Named(NamedKey::F7) => ShortcutKey::Function(7),
            Key::Named(NamedKey::F8) => ShortcutKey::Function(8),
            Key::Named(NamedKey::F9) => ShortcutKey::Function(9),
            Key::Named(NamedKey::F10) => ShortcutKey::Function(10),
            Key::Named(NamedKey::F11) => ShortcutKey::Function(11),
            Key::Named(NamedKey::F12) => ShortcutKey::Function(12),
            Key::Named(NamedKey::Escape) => ShortcutKey::Escape,
            Key::Named(NamedKey::Tab) => ShortcutKey::Tab,
            Key::Named(
                NamedKey::Control
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Shift
                | NamedKey::Super
                | NamedKey::Meta
                | NamedKey::Hyper,
            ) => return false,
            _ => {
                self.input.cancel_shortcut_sequence();
                return false;
            }
        };
        let modifiers = ShortcutModifiers {
            ctrl: self.modifiers.control_key(),
            alt: self.modifiers.alt_key(),
            shift: self.modifiers.shift_key(),
            super_key: self.modifiers.super_key(),
        };
        if self.input.editor.is_some() && !self.input.menu_open() {
            let editing_shortcut = (modifiers.ctrl || modifiers.super_key)
                && !modifiers.alt
                && matches!(
                    key,
                    ShortcutKey::Character('A' | 'C' | 'V' | 'X' | 'Y' | 'Z')
                );
            // Some layouts report AltGr as Ctrl+Alt while producing ordinary text.
            let text_entry = modifiers.ctrl
                && modifiers.alt
                && event
                    .text
                    .as_ref()
                    .is_some_and(|text| text.chars().any(|ch| !ch.is_control()));
            if editing_shortcut || text_entry {
                self.input.cancel_shortcut_sequence();
                return false;
            }
        }
        let Some(key) = MenuShortcut::new(key, modifiers) else {
            self.input.cancel_shortcut_sequence();
            return false;
        };
        self.route_shortcut(key, event.repeat)
    }

    pub(super) fn route_shortcut(&mut self, key: MenuShortcut, repeat: bool) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        match self
            .input
            .shortcut_press(self.frame.scene(), layout, key, repeat, Instant::now())
        {
            ShortcutOutcome::Unmatched => false,
            ShortcutOutcome::Consumed => true,
            ShortcutOutcome::Activate(action) => {
                self.pending_clipboard = None;
                self.input.close_menu(self.frame.scene(), layout);
                self.apply_control(action);
                true
            }
            ShortcutOutcome::Ambiguous(actions) => {
                let mut handled = false;
                for action in actions {
                    handled |=
                        self.component
                            .control_at(self.frame.scene(), &action.path, action.action);
                }
                if handled {
                    self.refresh_scene();
                }
                true
            }
        }
    }

    pub(super) fn menu_key(&mut self, event: &KeyEvent) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        let open = self.input.menu_open();
        if event.state != ElementState::Pressed {
            return open;
        }
        let key = match event.logical_key {
            Key::Named(NamedKey::ArrowUp) => MenuKey::Up,
            Key::Named(NamedKey::ArrowDown) => MenuKey::Down,
            Key::Named(NamedKey::ArrowLeft) => MenuKey::Left,
            Key::Named(NamedKey::ArrowRight) => MenuKey::Right,
            Key::Named(NamedKey::Home) => MenuKey::Home,
            Key::Named(NamedKey::End) => MenuKey::End,
            Key::Named(NamedKey::Enter | NamedKey::Space) => MenuKey::Accept,
            Key::Named(NamedKey::Escape) => MenuKey::Escape,
            _ => return open,
        };
        let header = self
            .input
            .focused
            .as_ref()
            .and_then(|target| self.frame.scene().at_path(&target.path))
            .is_some_and(|node| node.kind == ItemKind::Menu);
        if !open && (!header || matches!(key, MenuKey::Escape | MenuKey::Home | MenuKey::End)) {
            return false;
        }
        self.pending_clipboard = None;
        if let Some(action) = self.input.menu_key(self.frame.scene(), layout, key) {
            self.apply_control(action);
        } else {
            self.update_editor();
        }
        true
    }

    pub(super) fn list_typeahead_key(&mut self, event: &KeyEvent) -> bool {
        // Match preview precedence when a branch also supports type-ahead.
        if let Key::Character(key) = &event.logical_key
            && matches!(key.as_str(), "+" | "-" | "*" | "/")
            && self.selection_key(event)
        {
            return true;
        }
        if event.state == ElementState::Pressed
            && !event.repeat
            && !(self.modifiers.control_key()
                || self.modifiers.super_key()
                || self.modifiers.alt_key())
            && let Key::Character(text) = &event.logical_key
        {
            return self.list_typeahead_text(event.text.as_deref().unwrap_or(text));
        }
        false
    }

    pub(super) fn list_typeahead_text(&mut self, text: &str) -> bool {
        let Some(action) = self.frame.layout().and_then(|layout| {
            self.input
                .list_typeahead(self.frame.scene(), layout, text, Instant::now())
        }) else {
            return false;
        };
        self.apply_control(action);
        true
    }

    pub(crate) fn choice_key(&mut self, event: &KeyEvent) -> bool {
        let open = self.input.choice_open();
        let focused = self
            .input
            .focused
            .as_ref()
            .and_then(|target| self.frame.scene().at_path(&target.path));
        let search = focused.is_some_and(|node| node.kind == ItemKind::SearchField);
        let editing = search || focused.is_some_and(combo_editable);
        if event.state != ElementState::Pressed {
            return open;
        }
        if !editing
            && focused.is_some_and(|node| node.kind == ItemKind::ComboBox)
            && !(self.modifiers.control_key()
                || self.modifiers.super_key()
                || self.modifiers.alt_key())
            && let Key::Character(text) = &event.logical_key
            && let Some(layout) = self.frame.layout()
        {
            if let Some(action) =
                self.input
                    .choice_typeahead(self.frame.scene(), layout, text, Instant::now())
            {
                self.apply_control(action);
            } else if open {
                self.update_editor();
            }
            return true;
        }
        if editing
            && self
                .input
                .editor
                .as_ref()
                .is_some_and(|edit| !edit.preedit.is_empty())
        {
            return false;
        }
        if !open
            && event.logical_key == Key::Named(NamedKey::Escape)
            && self.input.dismiss_combo_completion(self.frame.scene())
        {
            self.update_editor();
            return true;
        }
        if search
            && matches!(
                event.logical_key,
                Key::Named(NamedKey::Home | NamedKey::End)
            )
            && (self.modifiers.shift_key()
                || self.modifiers.control_key()
                || self.modifiers.super_key()
                || self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.choice_menu(self.frame.scene(), layout))
                    .is_none_or(|menu| menu.highlighted.is_none()))
        {
            return false;
        }
        let key = match event.logical_key {
            Key::Named(NamedKey::F4) if !event.repeat => ChoiceKey::Open,
            Key::Named(NamedKey::ArrowDown) if self.modifiers.alt_key() => {
                if event.repeat {
                    return open;
                }
                ChoiceKey::Open
            }
            Key::Named(NamedKey::ArrowUp) => ChoiceKey::Up,
            Key::Named(NamedKey::ArrowDown) => ChoiceKey::Down,
            Key::Named(NamedKey::Home) => ChoiceKey::Home,
            Key::Named(NamedKey::End) => ChoiceKey::End,
            Key::Named(NamedKey::PageUp) => ChoiceKey::PageUp,
            Key::Named(NamedKey::PageDown) => ChoiceKey::PageDown,
            Key::Named(NamedKey::Enter) => ChoiceKey::Accept,
            Key::Named(NamedKey::Space) if !editing => ChoiceKey::Accept,
            Key::Named(NamedKey::Escape) => ChoiceKey::Escape,
            _ if open
                && editing
                && (event.text.is_some()
                    || matches!(
                        event.logical_key,
                        Key::Named(
                            NamedKey::Backspace
                                | NamedKey::Delete
                                | NamedKey::ArrowLeft
                                | NamedKey::ArrowRight
                        )
                    )) =>
            {
                if !search {
                    self.input.dismiss_choice();
                    self.update_editor();
                }
                return false;
            }
            _ => return open && !search,
        };
        if let Some(input) = self
            .frame
            .layout()
            .and_then(|layout| self.input.choice_key(self.frame.scene(), layout, key))
        {
            if !event.repeat
                || !matches!(
                    input.action,
                    ControlAction::AcceptComboText | ControlAction::SubmitSearch
                )
            {
                self.apply_control(input);
            }
            true
        } else if open || self.input.choice_open() {
            self.update_editor();
            true
        } else {
            false
        }
    }

    pub(super) fn adjust_range(&mut self, input: RangeInput) {
        if self
            .component
            .adjust_range_at(self.frame.scene(), &input.path, input.action)
        {
            self.refresh_scene();
        } else if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    pub(super) fn apply_scroll_bar(&mut self, update: ScrollBarUpdate, refresh_focus: bool) {
        match update {
            ScrollBarUpdate::ViewportMoved => self.relayout_with_caret(false),
            ScrollBarUpdate::Range(input) => self.adjust_range(input),
            ScrollBarUpdate::Unchanged if refresh_focus => self.refresh_editor(false),
            ScrollBarUpdate::Unchanged => {}
        }
    }
}

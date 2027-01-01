//! Resolve shortcuts, key targets, selection, and popup navigation.

use super::*;

impl PreviewScene {
    #[doc(hidden)]
    pub fn keyboard_for_platform(
        &mut self,
        renderer: &mut Renderer,
        event: &KeyEvent,
        pressed: bool,
        macos: bool,
    ) -> bool {
        self.flush_pointer_carets(renderer, Instant::now());
        if pressed {
            self.input.clear_editor_click();
        }
        if self.input.composition_owns_key(&event.key) {
            if pressed && event.key == "Escape" {
                self.cancel_composition_session(None);
            }
            return true;
        }
        let cancelled = pressed && self.cancel_composition_session(None);
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let tooltip = pressed && event.key != "Tab" && self.input.dismiss_tooltip();
        if tooltip && event.key == "Escape" {
            return true;
        }
        let route = self.input.key_route(scene, layout);
        let (capture, bubble) = if pressed {
            (KeyPhase::CapturePressed, KeyPhase::Pressed)
        } else {
            (KeyPhase::CaptureReleased, KeyPhase::Released)
        };
        let captured = route
            .as_ref()
            .and_then(|route| route.dispatch(&mut self.component, scene, layout, capture, event));
        if captured == Some(EventResult::Accept) {
            self.input.cancel_shortcut_sequence();
            if !pressed {
                if let Some(key) = activation_key(&event.key) {
                    self.cancel_delay_key();
                    self.input.key_release_target(key);
                }
                if let Some(key) = navigation_key(&event.key) {
                    self.input.discard_range_key(key);
                }
            }
            return true;
        }
        if captured.is_some()
            && (self.component.scene_dirty() || !self.focus.is_empty() || !self.scroll.is_empty())
        {
            self.refresh_input_frame(renderer);
        }
        if route
            .as_ref()
            .is_some_and(|route| self.input.focused.as_ref() != Some(route.focused()))
        {
            return true;
        }
        if pressed
            && event.key == "Enter"
            && !event.modifiers.alt
            && !event.modifiers.control
            && !event.modifiers.meta
            && self.frame.as_ref().is_some_and(|frame| {
                self.input
                    .focused
                    .as_ref()
                    .and_then(|target| target.node_in(frame.scene()))
                    .is_some_and(|node| node.return_key() != ReturnKey::Auto)
            })
        {
            if !self.shortcut_key(event) && !self.menu_key(&event.key) && !event.repeat {
                self.native_editor_action(renderer, EmbeddedEditorAction::Submit);
            }
            return true;
        }
        if self.default_key(event, pressed, Some(&renderer.text), macos) {
            return true;
        }
        let bubbled = route.as_ref().and_then(|route| {
            let (scene, layout) = self.frame.as_ref().map(PreparedFrame::parts)?;
            route.dispatch(&mut self.component, scene, layout, bubble, event)
        });
        cancelled || tooltip || captured.is_some() || bubbled.is_some()
    }

    pub(super) fn default_key(
        &mut self,
        event: &KeyEvent,
        pressed: bool,
        text: Option<&TextSystem>,
        macos: bool,
    ) -> bool {
        let activation = activation_key(&event.key);
        if !pressed {
            return self.selection_key(event, false)
                || navigation_key(&event.key)
                    .is_some_and(|key| self.navigation_control_key(key, event.modifiers, false))
                || activation.is_some_and(|key| {
                    self.release_delay_key(key) || self.activate_key_target(key, false)
                });
        }
        if event.key == "Tab"
            && (event.modifiers.control || event.modifiers.alt || event.modifiers.meta)
            && self.shortcut_key(event)
        {
            return true;
        }
        if matches!(event.key.as_str(), "Tab" | "Escape") {
            self.input.cancel_shortcut_sequence();
        }
        if event.key == "Tab" && !event.repeat {
            if self.table_tab_enabled() {
                self.table_tab(event.modifiers.shift);
                return true;
            }
            let popup = self.input.menu_open() || self.input.choice_open();
            self.input.dismiss_choice();
            self.input.dismiss_menu();
            if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
                let before = self.input.focused.clone();
                return self.input.focus_next(scene, layout, event.modifiers.shift)
                    || self.input.focused != before
                    || popup;
            }
        }
        if event.key == "Escape" && self.cancel_pointer_or_delay() {
            return true;
        }
        if (event.key == "ContextMenu" || event.key == "F10" && event.modifiers.shift)
            && !event.repeat
            && self.open_context_menu(None)
        {
            return true;
        }
        if self.shortcut_key(event) || self.menu_key(&event.key) || self.choice_key(event) {
            return true;
        }
        if event.key == "F2"
            && !event.repeat
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && self.input.begin_table_edit(scene, layout)
        {
            self.clipboard_edit = None;
            self.reveal_editor_caret = true;
            return true;
        }
        if self.selection_key(event, true) {
            return true;
        }
        if event.key == "Escape" {
            self.input.reset_list_typeahead();
            return !event.repeat && self.escape_focused();
        }
        if let Some(key) = activation
            && (self.delay_keyboard_enabled() || self.delay_key.is_some())
        {
            if !event.repeat {
                self.press_delay_key(key);
            }
            return true;
        }
        let shift = event.modifiers.shift;
        if (event.modifiers.control || event.modifiers.meta) && !event.modifiers.alt {
            match event.key.to_ascii_lowercase().as_str() {
                "z" => {
                    self.replay_edit(shift);
                    return true;
                }
                "y" => {
                    self.replay_edit(true);
                    return true;
                }
                "d" | "r" if !shift => {
                    if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                        && let Some((target, direction)) =
                            self.input
                                .table_fill_key(scene, layout, &event.key, event.modifiers)
                    {
                        if !event.repeat {
                            self.clipboard_edit = None;
                            target.fill(&*self.component, scene, direction);
                        }
                        return true;
                    }
                }
                key @ ("c" | "x" | "v") => {
                    let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                    else {
                        return false;
                    };
                    let command = match key {
                        "c" => TextCommand::Copy,
                        "x" => TextCommand::Cut,
                        _ => TextCommand::Paste,
                    };
                    let scene = scene.clone();
                    if command == TextCommand::Copy
                        && !shift
                        && let Some((path, columns)) = self.input.table_copy_target(&scene, layout)
                    {
                        self.clipboard_edit = None;
                        if let Some(text) = self.component.copy_table_at(&scene, &path, &columns) {
                            self.queue_clipboard(Some(text), None, None);
                        }
                        return true;
                    }
                    if command == TextCommand::Paste
                        && !shift
                        && let Some(destination) = self.input.table_paste_target(&scene, layout)
                        && let Some(apply) = destination.prepare(&*self.component, &scene)
                    {
                        self.queue_clipboard(
                            None,
                            None,
                            Some(ClipboardEdit::Table { destination, apply }),
                        );
                        return true;
                    }
                    return self.request_text_clipboard(&scene, command);
                }
                "a" if self.input.editor.is_some() => {
                    self.edit(EditAction::SelectAll);
                    return true;
                }
                _ => {}
            }
        }
        let modifiers = event.modifiers;
        if event.key == "Delete"
            && !event.repeat
            && !(modifiers.shift || modifiers.control || modifiers.alt || modifiers.meta)
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(ControlInput { path, action }) = self.input.focused_tab_close(scene, layout)
        {
            self.component.control_at(scene, &path, action);
            return true;
        }
        if self.spin_key(&event.key) {
            return true;
        }
        if navigation_key(&event.key).is_some_and(|key| self.input.combo_completion_accepts(key))
            && !event.repeat
            && !(modifiers.shift || modifiers.control || modifiers.alt || modifiers.meta)
            && let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts)
            && self
                .input
                .accept_combo_completion(&mut self.component, scene, Instant::now())
        {
            self.clipboard_edit = None;
            return true;
        }
        if let Some(action) = EditAction::word_shortcut(&event.key, modifiers, macos)
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(target) = &self.input.focused
            && scene.interactive_at_path(&target.path).is_some_and(|node| {
                self.input.is_text_editor(node, target) || xrack_runtime::spin_editable(node)
            })
        {
            if let Some(text) = text
                && let Some((motion, selecting)) = TextAreaMotion::from_word_action(action)
                && text.move_editor_caret(&mut self.input, scene, layout, motion, selecting)
            {
                self.clipboard_edit = None;
            } else {
                self.edit(action);
            }
            return true;
        }
        if let Some(text) = text
            && let Some(key) = navigation_key(&event.key)
            && let Some(motion) = TextAreaMotion::from_platform_navigation(key, modifiers, macos)
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && text.move_editor_caret(&mut self.input, scene, layout, motion, shift)
        {
            self.clipboard_edit = None;
            return true;
        }
        if (event.key == "BrowserBack" || event.key == "ArrowLeft" && event.modifiers.alt)
            && !event.repeat
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(ControlInput { path, action }) = self.input.stack_back(scene, layout)
        {
            self.component.control_at(scene, &path, action);
            return true;
        }
        if navigation_key(&event.key)
            .is_some_and(|key| self.navigation_control_key(key, modifiers, true))
            || (!event.repeat && activation.is_some_and(|key| self.activate_key_target(key, true)))
        {
            return true;
        }
        if !event.repeat
            && !(modifiers.control || modifiers.alt || modifiers.meta)
            && self.list_typeahead_text(&event.text)
        {
            return true;
        }
        if self.input.editor.is_none() && !self.focused_accepts_text() {
            return false;
        }
        let action = match event.key.as_str() {
            "Backspace" => EditAction::Backspace,
            "Delete" => EditAction::Delete,
            "ArrowLeft" => EditAction::Left(shift),
            "ArrowRight" => EditAction::Right(shift),
            "Home" => EditAction::Home(shift),
            "End" => EditAction::End(shift),
            "Enter" => EditAction::Insert("\n"),
            _ if !event.text.is_empty() => EditAction::Insert(&event.text),
            _ => return false,
        };
        self.edit(action);
        true
    }

    fn spin_key(&mut self, key: &str) -> bool {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(target) = self.input.focused.as_ref() else {
            return false;
        };
        let Some(node) = scene
            .interactive_at_path(&target.path)
            .filter(|node| xrack_runtime::is_spin_box(node.kind))
        else {
            return false;
        };
        let action = match key {
            "ArrowUp" => SpinAction::Increase,
            "ArrowDown" => SpinAction::Decrease,
            "Home" if !xrack_runtime::spin_editable(node) => SpinAction::Minimum,
            "End" if !xrack_runtime::spin_editable(node) => SpinAction::Maximum,
            _ => return false,
        };
        if !node.text_read_only() {
            let scene = scene.clone();
            let path = target.path.clone();
            self.apply_control(
                &scene,
                ControlInput {
                    path,
                    action: ControlAction::Spin(action),
                },
            );
        }
        true
    }

    fn selection_key(&mut self, event: &KeyEvent, pressed: bool) -> bool {
        if self.input.menu_open() || self.input.choice_open() {
            return false;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(ControlInput { path, action }) =
            self.input
                .selection_key_action(scene, layout, &event.key, event.modifiers)
        else {
            return false;
        };
        if pressed && !event.repeat {
            self.component.control_at(scene, &path, action);
        }
        true
    }

    pub(super) fn navigation_control_key(
        &mut self,
        key: NavigationKey,
        modifiers: xrack_runtime::KeyModifiers,
        pressed: bool,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(action) = self.input.navigate(scene, layout, key, modifiers, pressed) else {
            return false;
        };
        action.apply(&mut self.component, scene);
        true
    }

    fn activate_key_target(&mut self, key: ActivationKey, pressed: bool) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let focused = self
            .input
            .focused
            .as_ref()
            .and_then(|target| scene.interactive_at_path(&target.path));
        let link = matches!(key, ActivationKey::Enter)
            && self.input.focused.as_ref().is_some_and(|target| {
                self.input
                    .text_link_activation(scene, layout, target)
                    .is_some()
            });
        if !link
            && !focused.is_some_and(|node| {
                xrack_runtime::is_calendar_control(node.kind)
                    || xrack_runtime::is_button(node.kind)
                    || node.kind == ItemKind::Expander
                    || xrack_runtime::is_toggle(node.kind)
                    || matches!(
                        node.kind,
                        ItemKind::RadioButton | ItemKind::Tab | ItemKind::TabButton
                    )
            })
        {
            return false;
        }
        if pressed {
            self.input.key_press_with_scene(scene, key);
            self.input
                .begin_key_button_hold(scene, layout, key, Instant::now());
        } else {
            let target = self.input.key_release_with_scene(scene, key);
            let lifecycle =
                self.input
                    .dispatch_button_press_events(&mut self.component, scene, layout);
            let Some(target) = target else {
                return true;
            };
            self.last_button_click = None;
            let input = self
                .input
                .dialog_button(scene, layout, &target)
                .or_else(|| self.input.calendar_activate(scene, layout, &target))
                .or_else(|| self.input.select_group_option(scene, layout, &target))
                .or_else(|| self.input.text_link_activation(scene, layout, &target));
            if let Some(ControlInput { path, action }) = input {
                self.component.control_at(scene, &path, action);
            } else if lifecycle {
                self.pending_button_click = Some(target);
            } else {
                self.component.dispatch_at(scene, &target.path, "clicked");
            }
        }
        true
    }

    pub fn control_navigation_enabled(&self) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|frame| self.input.accepts_navigation(frame.scene(), frame.layout()))
    }

    fn focused_accepts_text(&self) -> bool {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        self.input.focused.as_ref().is_some_and(|target| {
            scene.interactive_at_path(&target.path).is_some_and(|node| {
                self.input.is_text_editor(node, target)
                    || xrack_runtime::spin_editable(node)
                    || matches!(
                        node.kind,
                        ItemKind::TreeView | ItemKind::TableView | ItemKind::TableCell
                    )
            })
        })
    }

    fn shortcut_key(&mut self, event: &KeyEvent) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let modifiers = event.modifiers;
        if matches!(
            event.key.as_str(),
            "Control" | "Alt" | "AltGraph" | "Shift" | "Meta" | "Super"
        ) {
            return false;
        }
        let editing_shortcut = self.input.editor.is_some()
            && !self.input.menu_open()
            && (((modifiers.control || modifiers.meta)
                && !modifiers.alt
                && matches!(
                    event.key.to_ascii_lowercase().as_str(),
                    "a" | "c" | "v" | "x" | "y" | "z"
                ))
                || (modifiers.control && modifiers.alt && !event.text.is_empty()));
        let key = (!editing_shortcut)
            .then(|| {
                let key = if event.key == "Escape" {
                    ShortcutKey::Escape
                } else if event.key == "Tab" {
                    ShortcutKey::Tab
                } else if let Some(function) =
                    event.key.strip_prefix('F').filter(|_| event.key.len() > 1)
                {
                    ShortcutKey::Function(function.parse().ok()?)
                } else {
                    let mut chars = event.key.chars();
                    ShortcutKey::Character(chars.next().filter(|_| chars.next().is_none())?)
                };
                MenuShortcut::new(
                    key,
                    ShortcutModifiers {
                        ctrl: modifiers.control,
                        alt: modifiers.alt,
                        shift: modifiers.shift,
                        super_key: modifiers.meta,
                    },
                )
            })
            .flatten();
        let Some(key) = key else {
            self.input.cancel_shortcut_sequence();
            return false;
        };
        let outcome = self
            .input
            .shortcut_press(scene, layout, key, event.repeat, Instant::now());
        let scene = scene.clone();
        match outcome {
            ShortcutOutcome::Unmatched => false,
            ShortcutOutcome::Consumed => true,
            ShortcutOutcome::Activate(input) => {
                self.apply_control(&scene, input);
                true
            }
            ShortcutOutcome::Ambiguous(inputs) => {
                for input in inputs {
                    self.apply_control(&scene, input);
                }
                true
            }
        }
    }

    pub fn menu_open(&self) -> bool {
        self.input.menu_open()
    }

    pub fn open_context_menu(&mut self, point: Option<Point>) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        if let Some(point) = point {
            self.input.pointer_move(scene, layout, point);
        }
        self.input.open_context_menu(scene, layout, point.is_none())
    }

    pub fn hover(&mut self, point: Point) -> bool {
        self.hover_pointer = Some(point);
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let deadline = self.input.tooltip_deadline();
        let moved = self.input.pointer_move(scene, layout, point);
        let tooltip = self.input.update_tooltip(scene, layout, Instant::now())
            || self.input.tooltip_deadline() != deadline;
        self.sync_current_hover() || moved || tooltip
    }

    pub fn leave(&mut self) -> bool {
        self.hover_pointer = None;
        let left = self.input.pointer_leave();
        self.sync_current_hover() || left
    }

    fn sync_current_hover(&mut self) -> bool {
        let Some(frame) = self.frame.take() else {
            return false;
        };
        let (scene, layout) = frame.parts();
        let changed = self.sync_hover(scene, layout) || self.component.scene_dirty();
        self.frame = Some(frame);
        changed
    }

    pub fn cursor_shape(&self) -> xrack_runtime::CursorShape {
        self.hover_observers.cursor_shape()
    }

    pub(super) fn sync_hover(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let dirty_on_entry = self.component.scene_dirty();
        let previous = self.hover_observers.cursor_shape();
        let pointer = self.hover_pointer.filter(|_| self.window_status.active);
        let events = self
            .hover_observers
            .sync(&self.input, scene, layout, pointer);
        let has_events = !events.is_empty();
        let mut delivered = false;
        for event in events {
            delivered |= event.apply(&mut self.component, scene);
        }
        delivered
            || previous != self.cursor_shape()
            || ((!dirty_on_entry || has_events) && self.component.scene_dirty())
            || !self.scroll.is_empty()
            || !self.focus.is_empty()
    }

    pub(super) fn menu_key(&mut self, name: &str) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let open = self.input.menu_open();
        let key = match name {
            "ArrowUp" => MenuKey::Up,
            "ArrowDown" => MenuKey::Down,
            "ArrowLeft" => MenuKey::Left,
            "ArrowRight" => MenuKey::Right,
            "Home" => MenuKey::Home,
            "End" => MenuKey::End,
            "Enter" | " " => MenuKey::Accept,
            "Escape" => MenuKey::Escape,
            _ => return open,
        };
        let header = self
            .input
            .focused
            .as_ref()
            .and_then(|target| scene.at_path(&target.path))
            .is_some_and(|node| node.kind == ItemKind::Menu);
        if !open && (!header || matches!(key, MenuKey::Escape | MenuKey::Home | MenuKey::End)) {
            return false;
        }
        if let Some(input) = self.input.menu_key(scene, layout, key) {
            let scene = scene.clone();
            self.apply_control(&scene, input);
        }
        true
    }

    pub(super) fn choice_key(&mut self, event: &KeyEvent) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(node) = self
            .input
            .focused
            .as_ref()
            .and_then(|target| scene.interactive_at_path(&target.path))
            .filter(|node| matches!(node.kind, ItemKind::ComboBox | ItemKind::SearchField))
        else {
            return false;
        };
        let search = node.kind == ItemKind::SearchField;
        let editing = search || xrack_runtime::combo_editable(node);
        let open = self.input.choice_open();
        if search
            && matches!(event.key.as_str(), "Home" | "End")
            && (event.modifiers.shift
                || event.modifiers.control
                || event.modifiers.meta
                || self
                    .input
                    .choice_menu(scene, layout)
                    .is_none_or(|menu| menu.highlighted.is_none()))
        {
            return false;
        }
        let key = match event.key.as_str() {
            "F4" if !event.repeat => ChoiceKey::Open,
            "ArrowDown" if event.modifiers.alt && !event.repeat => ChoiceKey::Open,
            "ArrowUp" => ChoiceKey::Up,
            "ArrowDown" => ChoiceKey::Down,
            "Home" => ChoiceKey::Home,
            "End" => ChoiceKey::End,
            "PageUp" => ChoiceKey::PageUp,
            "PageDown" => ChoiceKey::PageDown,
            "Enter" => ChoiceKey::Accept,
            " " if !editing => ChoiceKey::Accept,
            "Escape" => ChoiceKey::Escape,
            _ => return false,
        };
        if let Some(input) = self.input.choice_key(scene, layout, key) {
            if !event.repeat
                || !matches!(
                    input.action,
                    ControlAction::AcceptComboText | ControlAction::SubmitSearch
                )
            {
                let scene = scene.clone();
                self.apply_control(&scene, input);
            }
            true
        } else {
            open || self.input.choice_open()
        }
    }
}

fn navigation_key(key: &str) -> Option<NavigationKey> {
    Some(match key {
        "ArrowLeft" => NavigationKey::Left,
        "ArrowRight" => NavigationKey::Right,
        "ArrowUp" => NavigationKey::Up,
        "ArrowDown" => NavigationKey::Down,
        "Home" => NavigationKey::Home,
        "End" => NavigationKey::End,
        "PageUp" => NavigationKey::PageUp,
        "PageDown" => NavigationKey::PageDown,
        _ => return None,
    })
}

fn activation_key(key: &str) -> Option<ActivationKey> {
    match key {
        "Enter" => Some(ActivationKey::Enter),
        " " => Some(ActivationKey::Space),
        _ => None,
    }
}

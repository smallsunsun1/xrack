use super::*;

impl<C: Component> xrack_layout::FrameHost for Application<C> {
    type Ui = C;
    fn refresh_frame(&mut self) {
        self.sync_base_scene();
        self.prepare_frame(self.transition_epoch.elapsed());
    }
    fn delivery(&mut self) -> (&mut WindowSession, &mut C, &Node) {
        (&mut self.session, &mut self.component, self.frame.scene())
    }
}

impl<C: Component> Application<C> {
    pub(super) fn refresh_editor(&mut self, follow_caret: bool) {
        let reveal = if follow_caret {
            CaretFollow::Viewports
        } else {
            CaretFollow::None
        };
        self.refresh_editor_with_caret(reveal, Window::request_redraw);
    }

    pub(super) fn refresh_editor_with_caret(
        &mut self,
        reveal: CaretFollow,
        request_redraw: fn(&Window),
    ) {
        self.flush_swipe_events(None);
        self.reconcile_native_ime();
        if self.frame.layout().is_some()
            && self.loader_events_scene.as_ptr() != Rc::as_ptr(self.frame.scene())
        {
            let _focus = self.focus_requests.enter();
            let _scroll = self.scroll_requests.enter();
            let result = xrack_layout::FrameDriver::settle(self);
            if result.settled {
                self.loader_events_scene = Rc::downgrade(self.frame.scene());
            } else if result.pending_events
                && let Some(state) = &self.state
            {
                request_redraw(&state.window);
            }
        }
        // Capture the result of input before applying queued programmatic moves.
        let scrolled = self.frame.layout().map_or_else(Vec::new, |layout| {
            self.input.take_scroll_events(self.frame.scene(), layout)
        });
        let scroll = self.scroll_requests.drain_pending();
        if !scroll.is_empty()
            && let Some(layout) = self.frame.layout()
        {
            if self.input.apply_pending_scroll_requests(
                self.frame.scene(),
                layout,
                scroll,
                |node, item| {
                    self.state
                        .as_ref()?
                        .renderer
                        .text
                        .measure_styled_text(node, item)
                },
            ) {
                self.prepare_frame(self.transition_epoch.elapsed());
            } else {
                if let Some(frame) = self.frame.prepared() {
                    self.session.observers.sync_frame(frame);
                } else {
                    self.session.observers.sync(self.frame.scene(), layout);
                }
            }
        }
        let edited_focused = self.apply_focus_and_text_requests();
        if let Some(layout) = self.frame.layout() {
            self.input.remember_focus_scope(self.frame.scene(), layout);
        }
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let custom_changed = self.state.as_mut().is_some_and(|state| {
            state
                .host
                .editor
                .synchronize(&self.input, self.frame.scene())
        });
        #[cfg(target_os = "android")]
        if custom_changed
            && let Some(native) = self
                .state
                .as_mut()
                .and_then(|state| state.android_text.as_mut())
        {
            native.invalidate_client();
            self.pending_clipboard = None;
        }
        #[cfg(target_os = "ios")]
        if let Some(target) = &self.input.focused
            && let Some(node) = target.node_in(self.frame.scene())
            && let Some(native) = self
                .state
                .as_mut()
                .and_then(|state| state.ios_text.as_mut())
            && (if node.text_client().is_some() {
                custom_changed && native.discard_stale_edits(target, None)
            } else {
                native.discard_stale_edits(target, Some(&self.input.editor_value(node)))
            })
        {
            self.pending_clipboard = None;
            if let Some(editor) = &mut self.input.editor {
                editor.set_preedit(String::new(), None);
            }
        }
        #[cfg(target_os = "ios")]
        if ((reveal == CaretFollow::Viewports || edited_focused)
            && self.reveal_ios_keyboard_caret())
            || self.state.as_ref().is_some_and(|state| {
                matches!(
                    state.ios_keyboard_occlusion,
                    ios::KeyboardOcclusion::Floating(_)
                )
            })
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        self.publish_focus();
        self.publish_hover();
        self.reconcile_pointer();
        for event in scrolled {
            event.apply(&mut self.component, self.frame.scene());
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        self.sync_file_drop();
        self.input.sync_editor(self.frame.scene());
        if let Some(layout) = self.frame.layout() {
            self.input.reconcile_text_menu(self.frame.scene(), layout);
        }
        let Some(state) = &mut self.state else {
            return;
        };
        let focused = self.input.focused.clone();
        let field = focused.as_ref().and_then(|target| {
            self.frame
                .scene()
                .at_path(&target.path)
                .filter(|node| self.input.is_text_editor(node, target) || spin_editable(node))
        });
        #[cfg(not(target_os = "android"))]
        {
            let purpose = if field.is_some_and(Node::is_password) {
                ImePurpose::Password
            } else {
                ImePurpose::Normal
            };
            if state.ime_purpose != purpose {
                state.window.set_ime_purpose(purpose);
                state.ime_purpose = purpose;
            }
        }
        let list_caret = self.frame.layout().and_then(|layout| {
            self.input
                .list_typeahead_ime_area(self.frame.scene(), layout)
        });
        let custom = self
            .input
            .focused_text_client(self.frame.scene())
            .and_then(Node::text_client);
        let ime_allowed = (custom.as_ref().is_some_and(|c| !c.read_only)
            || field.is_some_and(|node| !node.text_read_only())
            || list_caret.is_some())
            && state.window.has_focus()
            && !self.input.menu_open()
            && self.selection_handle_drag.is_none();
        #[cfg(target_os = "android")]
        let ime_allowed = {
            if state.android_spin_step_focus != focused {
                state.android_spin_step_focus = None;
            }
            ime_allowed && state.android_spin_step_focus.is_none()
        };
        #[cfg(target_os = "ios")]
        let ime_allowed = {
            if state.ios_spin_step_focus != focused {
                state.ios_spin_step_focus = None;
            }
            if state.ios_keyboard_dismissed_focus != focused {
                state.ios_keyboard_dismissed_focus = None;
            }
            ime_allowed
                && self.ios_application_active
                && state.ios_spin_step_focus.is_none()
                && state.ios_keyboard_dismissed_focus.is_none()
        };
        #[cfg(target_os = "ios")]
        if ime_allowed && state.ios_text.is_none() {
            state.ios_text = ios::text::TextInput::new(&state.window, &state.host.events);
        }
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let native_active = false;
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let (return_key, fields) = field
            .zip(self.frame.layout())
            .map_or((ReturnKey::Auto, None), |(node, layout)| {
                self.input.editor_actions(self.frame.scene(), layout, node)
            });
        #[cfg(target_os = "ios")]
        let keyboard = ios::text::EditorKeyboard { return_key, fields };
        #[cfg(target_os = "android")]
        let native_active = if ime_allowed
            && let Some(((target, client), native)) = focused
                .as_ref()
                .zip(custom.as_ref())
                .zip(state.android_text.as_mut())
            && let Some(node) = target.node_in(self.frame.scene())
        {
            native.focus(
                target,
                node,
                (return_key, fields),
                &client.text,
                client.anchor..client.focus,
                client.composing,
            )
        } else if ime_allowed
            && let Some((target, node)) = focused.as_ref().zip(field)
            && let Some(editor) = self.input.editor.as_ref()
            && let Some(native) = state.android_text.as_mut()
        {
            let value = self.input.editor_value(node);
            native.focus(
                target,
                node,
                (return_key, fields),
                &value,
                editor.anchor(&value)..editor.caret(&value),
                !editor.preedit.is_empty(),
            )
        } else {
            if let Some(native) = state.android_text.as_mut() {
                let keep_editor = !state.window.has_focus()
                    && field.is_some_and(|node| !node.text_read_only())
                    && focused
                        .as_ref()
                        .is_some_and(|target| native.retains_editor(target));
                if !keep_editor {
                    native.clear_focus();
                }
            }
            if let Some(editor) = self.input.editor.as_mut() {
                editor.set_preedit(String::new(), None);
            }
            false
        };
        #[cfg(target_os = "android")]
        if state.window.has_focus()
            && let Some(native) = &mut state.android_text
            && let Some(layout) = self.frame.layout()
        {
            native.sync_autofill(&self.input, self.frame.scene(), layout);
        }
        #[cfg(target_os = "ios")]
        let native_active = if ime_allowed
            && let Some(((target, client), native)) = focused
                .as_ref()
                .zip(custom.as_ref())
                .zip(state.ios_text.as_mut())
            && let Some(node) = target.node_in(self.frame.scene())
        {
            let selection = client.anchor.min(client.focus)..client.anchor.max(client.focus);
            let commands = self.input.text_command_availability(
                self.frame.scene(),
                target,
                node,
                &client.text,
                !selection.is_empty(),
            );
            native.focus(target, node, keyboard, &client.text, selection, commands)
        } else if ime_allowed
            && let Some((target, node)) = focused.as_ref().zip(field)
            && (is_multiline_text_input(node.kind)
                || combo_editable(node)
                || spin_editable(node)
                || matches!(
                    node.kind,
                    ItemKind::TextInput | ItemKind::LineEdit | ItemKind::SearchField
                )
                || self.input.table_cell_editing(&target.path))
            && let Some(editor) = self.input.editor.as_ref()
        {
            if let Some(native) = &mut state.ios_text {
                let value = self.input.editor_value(node);
                let selection = editor.selection(&value);
                let commands = self.input.text_command_availability(
                    self.frame.scene(),
                    target,
                    node,
                    &value,
                    !selection.is_empty(),
                );
                native.focus(target, node, keyboard, &value, selection, commands)
            } else {
                false
            }
        } else {
            if let Some(native) = &mut state.ios_text {
                native.clear_focus();
            }
            false
        };
        #[cfg(target_os = "android")]
        {
            // The Kotlin editor owns its IME. Only hide the native-activity
            // fallback when it actually showed the keyboard (e.g. typeahead).
            // A late fallback hide can otherwise race a new surface's editor.
            let fallback = ime_allowed && !native_active;
            if !native_active && state.android_fallback_ime != fallback {
                state.window.set_ime_allowed(fallback);
            }
            state.android_fallback_ime = fallback;
        }
        #[cfg(not(target_os = "android"))]
        if !native_active {
            let next = focused.as_ref().filter(|_| ime_allowed);
            if state.ime_backend.requires_reset(next) {
                state.window.set_ime_allowed(false);
            }
            if state.ime_backend.should_set_allowed(ime_allowed) {
                state.window.set_ime_allowed(ime_allowed);
            }
        }
        #[cfg(target_os = "ios")]
        if let Some(keyboard) = &state.ios_keyboard {
            keyboard.focus(self.focus_active && self.ios_application_active && !ime_allowed);
        }
        let caret = self.frame.layout().and_then(|layout| {
            state
                .renderer
                .text
                .editor_ime_area(
                    &mut self.input,
                    self.frame.scene(),
                    layout,
                    reveal != CaretFollow::None || edited_focused,
                )
                .or_else(|| self.input.custom_ime_area(self.frame.scene(), layout))
                .or(list_caret)
        });
        #[cfg(not(target_os = "android"))]
        if ime_allowed
            && self.focus_active
            && let Some(caret) = caret
        {
            // An inactive window can retain a selection and relayout while
            // another window on this thread owns the native IME.
            state.window.set_ime_cursor_area(
                state.ime_backend.origin(caret),
                LogicalSize::new(caret.width, caret.height),
            );
        }
        #[cfg(target_os = "ios")]
        if native_active
            && self.focus_active
            && let Some(native) = &state.ios_text
        {
            native.place_cursor(caret);
        }
        #[cfg(target_os = "android")]
        if native_active
            && self.focus_active
            && let Some(native) = &mut state.android_text
        {
            native.place_cursor(caret, state.window.scale_factor());
        }
        if let Some(frame) = self.frame.prepared() {
            self.session
                .observers
                .sync_text(frame, &self.input, &mut state.renderer.text);
        }
        #[cfg(target_os = "ios")]
        if let Some(menu) = &state.ios_edit_menu {
            menu.sync_anchor(|menu| {
                let layout = self.frame.layout()?;
                if !self.ios_application_active
                    || !state.window.has_focus()
                    || self.selection_handle_drag.is_some()
                    || !self
                        .input
                        .native_text_menu_is_current(menu, self.frame.scene(), layout)
                {
                    return None;
                }
                state.renderer.text.editor_menu_anchor(
                    self.frame.scene(),
                    layout,
                    &mut self.input,
                    state.ios_keyboard_occlusion.floating(),
                )
            });
        }
        request_redraw(&state.window);
        #[cfg(target_os = "ios")]
        self.sync_ios_text_drag();
    }

    #[cfg(target_os = "ios")]
    fn reveal_ios_keyboard_caret(&mut self) -> bool {
        let (Some(state), Some(layout)) = (&self.state, self.frame.layout()) else {
            return false;
        };
        if matches!(state.ios_keyboard_occlusion, ios::KeyboardOcclusion::None)
            || state.ios_keyboard_dismissed_focus.is_some()
            || !self.ios_application_active
            || !state.window.has_focus()
            || !self
                .input
                .focused
                .as_ref()
                .and_then(|target| target.node_in(self.frame.scene()))
                .is_some_and(|node| is_multiline_text_input(node.kind) && !node.text_read_only())
        {
            return false;
        }
        self.input.sync_editor(self.frame.scene());
        let caret = state.renderer.text.editor_caret_rect(
            &mut self.input,
            self.frame.scene(),
            layout,
            true,
        );
        // Floating keyboards move the viewport's contents temporarily in
        // prepare_frame. Only a docked keyboard changes normal scroll offsets.
        matches!(state.ios_keyboard_occlusion, ios::KeyboardOcclusion::Docked)
            && caret.is_some_and(|caret| {
                self.input
                    .reveal_focused_editor_caret(self.frame.scene(), layout, caret)
            })
    }

    pub(crate) fn apply_focus_and_text_requests(&mut self) -> bool {
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if let Some(layout) = self.frame.layout()
            && self.scene_touches.reconcile(
                &mut self.input,
                &mut self.component,
                self.frame.scene(),
                layout,
            )
        {
            self.refresh_scene_touch_frame();
        }
        let mut edited_focused = false;
        for request in self.focus_requests.drain_commands() {
            use xrack_layout::FrameRequestOutcome;
            let Some(frame) = self.frame.prepared() else {
                break;
            };
            let focused = self.input.focused.clone();
            let was_editing = focused
                .as_ref()
                .is_some_and(|target| self.input.table_cell_editing(&target.path));
            let (command, scrolled) = match frame.apply_input_request(
                &mut self.component,
                &mut self.input,
                &mut self.scene_touches,
                request,
            ) {
                FrameRequestOutcome::Skipped => continue,
                FrameRequestOutcome::Focus { command, scrolled } => (command, scrolled),
                FrameRequestOutcome::SceneTouch => {
                    self.refresh_scene_touch_frame();
                    continue;
                }
                FrameRequestOutcome::TextEdited { focused } => {
                    edited_focused |= focused;
                    if self.sync_base_scene() {
                        self.prepare_frame(self.transition_epoch.elapsed());
                    }
                    continue;
                }
            };
            if scrolled {
                self.sync_base_scene();
                self.prepare_frame(self.transition_epoch.elapsed());
            }
            let editing = self
                .input
                .focused
                .as_ref()
                .is_some_and(|target| self.input.table_cell_editing(&target.path));
            if self.input.focused != focused || was_editing != editing {
                self.pending_clipboard = None;
            }
            if command.is_some_and(|command| self.run_text_command(command))
                && self.sync_base_scene()
            {
                // Later requests from this callback see the committed value and layout.
                self.prepare_frame(self.transition_epoch.elapsed());
            }
        }
        edited_focused
    }

    fn refresh_scene_touch_frame(&mut self) {
        if self.sync_base_scene()
            || (self.state.is_some() && self.session.cache().slider_preview_changed(&self.input))
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    pub(super) fn run_text_command(&mut self, command: TextCommand) -> bool {
        self.pending_clipboard = None;
        match command {
            TextCommand::SelectAll
            | TextCommand::SelectWord
            | TextCommand::ClearSelection
            | TextCommand::SetSelection { .. } => {
                self.input.apply_text_selection(self.frame.scene(), command);
            }
            TextCommand::Undo | TextCommand::Redo => {
                return self.replay_text_edit(command == TextCommand::Redo);
            }
            TextCommand::Cut => self.request_clipboard(ClipboardShortcut::Cut),
            TextCommand::Copy => self.request_clipboard(ClipboardShortcut::Copy),
            TextCommand::Paste => self.request_clipboard(ClipboardShortcut::Paste),
        }
        false
    }

    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
    pub(crate) fn update_native_file_drag(
        &mut self,
        window: WindowId,
        input: xrack_layout::FileDragInput,
    ) -> bool {
        let Some(layout) = self.frame.layout().filter(|_| {
            self.state
                .as_ref()
                .is_some_and(|state| state.window.id() == window)
        }) else {
            return false;
        };
        let update = self
            .input
            .file_drag_event(self.frame.scene(), layout, input);
        let dropped = update
            .events
            .iter()
            .any(|event| matches!(event.event, xrack_runtime::DragEvent::FilesDropped(_)));
        if !update.events.is_empty() {
            self.dispatch_drag(update);
            self.refresh_scene();
        }
        dropped
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub(super) fn install_file_drop(&mut self) {
        let Some(state) = self
            .state
            .as_mut()
            .filter(|state| state.file_drop.is_none())
        else {
            return;
        };
        if crate::host::capabilities().needs_drop_bridge(self.frame.scene()) {
            match file_drop::FileDropBridge::new(&state.window, state.host.events.clone()) {
                Ok(bridge) => state.file_drop = Some(bridge),
                Err(error) => self.fail(error),
            }
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn sync_file_drop(&mut self) {
        if let Some(bridge) = self
            .state
            .as_ref()
            .and_then(|state| state.file_drop.as_ref())
            && let Some(frame) = self.frame.prepared()
        {
            let scope = self.input.file_drop_scope(frame.layout());
            #[cfg(target_os = "ios")]
            self.pending_text_drop.take_if(|(_, drop)| {
                drop.destination(&self.input, frame.scene(), frame.layout(), &scope)
                    .is_none()
            });
            bridge.sync(frame, scope);
        }
    }
}

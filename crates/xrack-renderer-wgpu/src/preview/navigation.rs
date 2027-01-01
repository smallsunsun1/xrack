//! Coordinate back, escape, and click actions with focused controls.

use super::*;

impl PreviewScene {
    pub fn escape(&mut self) {
        if self.cancel_composition_session(None) || self.input.dismiss_tooltip() {
            return;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.default_key(
            &KeyEvent {
                key: "Escape".into(),
                ..KeyEvent::default()
            },
            true,
            None,
            cfg!(target_os = "macos"),
        );
    }

    pub(super) fn cancel_pointer_or_delay(&mut self) -> bool {
        if self.input.button_hold_deadline().is_some() {
            self.cancel_pointer();
            self.input.cancel_press();
            return true;
        }
        if matches!(self.pointer_capture, Some(PointerCapture::Delay)) {
            self.input.cancel_delay();
            return true;
        }
        self.cancel_pointer() || self.cancel_delay_key()
    }

    fn back_action(&self) -> Option<EmbeddedBack> {
        if !self.window_status.active {
            return None;
        }
        let (scene, layout) = self.prepared_frame()?.parts();
        if let Some(menu) = &self.embedded_text_menu
            && self.embedded_text_menu_is_current(menu.session())
        {
            return Some(EmbeddedBack::NativeTextMenu(menu.session()));
        }
        if self.input.menu_open() {
            let panels = self.input.menu_panels(scene, layout);
            return Some(
                panels
                    .last()
                    .map_or(EmbeddedBack::Blocked, |panel| EmbeddedBack::Menu {
                        session: panel.session(),
                        path: panel.path().to_vec(),
                    }),
            );
        }
        if self.input.choice_open() {
            // Reopening a choice on the same focused control starts a new
            // session. A gesture captured on the old one must not close it.
            let Some(menu) = self.input.choice_menu(scene, layout) else {
                return Some(EmbeddedBack::Blocked);
            };
            let Some(target) = self
                .input
                .focused
                .as_ref()
                .filter(|t| self.input.choice_is_open_for(&t.path))
            else {
                return Some(EmbeddedBack::Blocked);
            };
            return Some(EmbeddedBack::Choice {
                target: target.clone(),
                session: menu.session(),
            });
        }
        if let Some(target) = self.input.focused.as_ref()
            && self.input.table_cell_editing(&target.path)
        {
            return Some(EmbeddedBack::CellEdit(target.clone()));
        }
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return Some(EmbeddedBack::Blocked);
        }
        if let Some(action) = self
            .input
            .dismiss_focused_swipe(scene, layout)
            .or_else(|| self.input.dialog_escape(scene, layout))
        {
            return Self::back_control(scene, action);
        }
        if self
            .input
            .overlay_layers(layout)
            .any(|path| self.input.allows_popup(layout, path))
        {
            return Some(EmbeddedBack::Blocked);
        }
        match self.input.window_stack_back(scene, layout) {
            WindowStackBack::None => None,
            WindowStackBack::Ambiguous => Some(EmbeddedBack::Blocked),
            WindowStackBack::Pop(action) => Self::back_control(scene, action),
        }
    }

    fn back_control(scene: &Node, action: ControlInput) -> Option<EmbeddedBack> {
        let node = scene.at_path(&action.path)?;
        let target = Target::from_node(
            action.path.clone(),
            node,
            false,
            scene.row_key_at(&action.path),
        );
        Some(EmbeddedBack::Control(target, action))
    }

    pub(crate) fn can_handle_back(&self) -> bool {
        self.back_action().is_some()
    }

    pub(crate) fn back_mode(&self) -> i32 {
        match self.back_action() {
            Some(EmbeddedBack::Control(
                _,
                ControlInput {
                    action: ControlAction::StackBack { .. },
                    ..
                },
            )) => 2,
            Some(_) => 1,
            None => 0,
        }
    }

    pub(crate) fn begin_back_gesture(&mut self) {
        self.discard_back_gesture();
        self.embedded_back_gesture = self.back_action();
    }

    pub(crate) fn edge_back_direction(&self) -> Option<xrack_runtime::LayoutDirection> {
        let (scene, layout) = self.prepared_frame()?.parts();
        let target = self.back_action()?;
        if matches!(
            target,
            EmbeddedBack::Control(
                _,
                ControlInput {
                    action: ControlAction::StackBack { .. },
                    ..
                }
            )
        ) && layout.has_leading_edge_drawer(scene)
        {
            return None;
        }
        Some(layout.layout_direction)
    }

    pub(crate) fn update_back_progress(&mut self, progress: f32) -> bool {
        let Some(EmbeddedBack::Control(target, _)) = self.embedded_back_gesture.as_ref() else {
            return false;
        };
        let Some(item) = self
            .frame
            .as_ref()
            .and_then(|frame| frame.layout().at_path(&target.path))
        else {
            return self.input.discard_system_back();
        };
        self.update_back_gesture(item.bounds.width * progress)
    }

    pub(crate) fn update_back_gesture(&mut self, displacement: f32) -> bool {
        if let Some(EmbeddedBack::Control(target, action)) = self.embedded_back_gesture.as_ref()
            && matches!(action.action, ControlAction::StackBack { .. })
            && self.back_action().as_ref() == self.embedded_back_gesture.as_ref()
            && let Some(frame) = &self.frame
        {
            return self
                .input
                .follow_system_back(frame.scene(), &target.path, displacement);
        }
        self.input.discard_system_back()
    }

    pub(crate) fn cancel_back_gesture(&mut self) {
        self.embedded_back_gesture = None;
        self.input.finish_system_back(false);
    }

    pub(super) fn discard_back_gesture(&mut self) {
        self.embedded_back_gesture = None;
        self.input.discard_system_back();
    }

    // Invalidate as soon as a different target is presented. Comparing only
    // on release would let a gesture survive switching away and back.
    pub(super) fn reconcile_back_gesture(&mut self) {
        if self.embedded_back_gesture.is_some() && self.back_action() != self.embedded_back_gesture
        {
            self.discard_back_gesture();
        }
    }

    pub(crate) fn commit_back_gesture(&mut self, renderer: &mut Renderer) {
        if let Some(target) = self.embedded_back_gesture.take() {
            self.perform_back(renderer, Some(target));
        }
    }

    pub(crate) fn handle_back(&mut self, renderer: &mut Renderer) -> bool {
        self.perform_back(renderer, None)
    }

    fn perform_back(&mut self, renderer: &mut Renderer, gesture: Option<EmbeddedBack>) -> bool {
        if !self.window_status.active {
            return false;
        }
        self.refresh_native_editor(renderer);
        let _canvas = self.canvas_callback_scope(renderer);
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let action = self.back_action();
        if let Some(gesture) = gesture {
            let current = action.as_ref() == Some(&gesture);
            if !current {
                self.input.discard_system_back();
                return true;
            }
            self.input.finish_system_back(true);
        }
        match action {
            Some(EmbeddedBack::NativeTextMenu(session)) => {
                self.dismiss_embedded_text_menu(session);
                self.input.set_touch_selection_handles(false);
            }
            Some(
                EmbeddedBack::Menu { .. } | EmbeddedBack::Choice { .. } | EmbeddedBack::CellEdit(_),
            ) => {
                self.escape_focused();
            }
            Some(EmbeddedBack::Control(_, action)) => {
                if let Some(frame) = &self.frame {
                    let scene = frame.scene().clone();
                    self.apply_control(&scene, action);
                }
            }
            Some(EmbeddedBack::Blocked) => {}
            None => return false,
        }
        true
    }

    pub(super) fn escape_focused(&mut self) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        // A context menu can sit above a live table draft. Keep Back and
        // keyboard Escape in the same order as back_action.
        let was_open = self.input.menu_open() || self.input.choice_open();
        let action = if self.input.menu_open() {
            self.input
                .menu_key(scene, layout, xrack_layout::MenuKey::Escape)
        } else if self.input.choice_open() {
            self.input
                .choice_key(scene, layout, xrack_layout::ChoiceKey::Escape)
        } else if self.input.cancel_table_edit() || self.input.dismiss_combo_completion(scene) {
            return true;
        } else {
            self.input
                .dismiss_focused_swipe(scene, layout)
                .or_else(|| self.input.dialog_escape(scene, layout))
        };
        if let Some(ControlInput { path, action }) = action {
            self.component.control_at(scene, &path, action);
            return true;
        }
        was_open
    }

    pub fn click(&mut self, point: Point) {
        let previous = self.last_button_click.take();
        self.click_with_modifiers(point, Default::default(), false, previous, false);
    }

    pub(super) fn click_with_modifiers(
        &mut self,
        point: Point,
        modifiers: xrack_runtime::KeyModifiers,
        touch: bool,
        previous: Option<ButtonClick<bool>>,
        replay: bool,
    ) {
        self.cancel_composition_session(None);
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.input.pointer_move(scene, layout, point);
        if !self.input.menu_open()
            && !self.input.choice_open()
            && let Some(ControlInput { path, action }) =
                self.input.popup_outside_press(scene, layout)
        {
            self.component.control_at(scene, &path, action);
        }
        if let Some(update) = self.input.scroll_bar_press(scene, layout) {
            for update in [Some(update), self.input.release_scroll_bar(scene, layout)]
                .into_iter()
                .flatten()
            {
                if let ScrollBarUpdate::Range(RangeInput { path, action }) = update {
                    self.component.adjust_range_at(scene, &path, action);
                }
            }
            return;
        }
        let action = if self.input.menu_press(scene, layout) {
            self.input.menu_release(scene, layout)
        } else if self.input.choice_press(scene, layout) {
            self.input.choice_release(scene, layout)
        } else if self.input.dialog_pointer_press(layout) {
            self.input.dialog_pointer_release(scene, layout)
        } else {
            let lifecycle = if replay {
                self.input.replay_tap_in_scene(scene, layout);
                false
            } else {
                self.input.pointer_press_in_scene(scene, layout);
                self.input
                    .dispatch_button_press_events(&mut self.component, scene, layout)
            };
            let pressed = self.input.slider_press(scene, layout);
            if let Some(RangeInput { path, action }) = &pressed {
                self.component.adjust_range_at(scene, path, *action);
            }
            let released = self.input.slider_release(scene, layout);
            if let Some(RangeInput { path, action }) = &released {
                self.component.adjust_range_at(scene, path, *action);
            }
            if pressed.is_some() || released.is_some() {
                self.input.pointer_release_target();
                return;
            }
            if let Some(caret) =
                PointerCaret::from_pressed(&self.input, scene, layout, point, modifiers.shift)
            {
                let caret = if touch || replay {
                    caret
                } else {
                    caret.mouse_press(&mut self.input, Instant::now())
                };
                self.pointer_carets.clear();
                self.pointer_carets.push(caret);
                self.clipboard_edit = None;
            }
            self.input.spin_press(scene, layout);
            self.release_pressed_click(modifiers, touch, previous, lifecycle);
            if touch {
                self.note_text_editor_tap(point);
            }
            return;
        };
        if let Some(input) = action {
            let scene = scene.clone();
            self.apply_control(&scene, input);
        }
    }

    pub(super) fn release_pressed_click(
        &mut self,
        modifiers: xrack_runtime::KeyModifiers,
        touch: bool,
        previous: Option<ButtonClick<bool>>,
        pressed_handler_ran: bool,
    ) {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let selection = RowSelection::from_modifiers(modifiers, false);
        let action = self
            .input
            .spin_release(scene, layout)
            .or_else(|| self.input.control_part_release(scene, layout))
            .or_else(|| {
                self.input
                    .table_header_release(scene, selection, modifiers.alt)
            })
            .or_else(|| {
                let target = self.input.pointer_release_target();
                let lifecycle =
                    self.input
                        .dispatch_button_press_events(&mut self.component, scene, layout);
                let target = target?;
                if let Some(node) = scene.interactive_at_path(&target.path)
                    && node.kind == ItemKind::DelayButton
                {
                    return node.boolean("checked", false).then_some(ControlInput {
                        path: target.path,
                        action: xrack_runtime::ControlAction::DelayButton(false),
                    });
                }
                if let Some(change) = self
                    .input
                    .list_item_delegate_selection(scene, layout, &target)
                    && let Some(row) = target.row_key
                {
                    let change = change.with_row_selection(scene, selection);
                    let selection_only = selection != RowSelection::Replace
                        && matches!(change.action, ControlAction::TableSelection(_));
                    let changed = self
                        .component
                        .control_at(scene, &change.path, change.action);
                    if selection_only {
                        return None;
                    }
                    if changed {
                        self.list_item_click = Some((change.path, row));
                        return None;
                    }
                }
                if let Some(update) = self
                    .input
                    .table_delegate_selection(scene, layout, &target, selection)
                {
                    self.component
                        .control_at(scene, &update.path, update.action);
                    self.table_cell_click = Some(target);
                    return None;
                }
                self.input
                    .table_cell_click(scene, layout, Some(&target), Instant::now());
                let action = self
                    .input
                    .dialog_button(scene, layout, &target)
                    .or_else(|| self.input.tree_pointer_action(scene, layout, &target))
                    .or_else(|| {
                        self.input
                            .select_group_option_with_selection(scene, layout, &target, selection)
                    })
                    .or_else(|| self.input.text_link_activation(scene, layout, &target));
                if action.is_none()
                    && !self.input.open_menu_bar(scene, layout, target.clone())
                    && !self
                        .input
                        .open_choice_at_pointer(scene, layout, target.clone())
                {
                    if let Some(point) = self.input.pointer_position()
                        && let Some(candidate) =
                            ButtonClick::new(scene, &target, touch, (point, Instant::now()))
                    {
                        if previous.is_some_and(|previous| candidate.follows(&previous)) {
                            self.pending_button_double_click = Some(candidate);
                        } else {
                            self.last_button_click = Some(candidate);
                        }
                    }
                    if lifecycle || pressed_handler_ran {
                        self.pending_button_click = Some(target);
                    } else {
                        self.component.dispatch_at(scene, &target.path, "clicked");
                    }
                }
                action
            });
        if let Some(input) = action {
            let scene = scene.clone();
            self.apply_control(&scene, input);
        }
    }

    pub fn render(&mut self, renderer: &mut Renderer) -> Result<&[u8], String> {
        self.render_scaled(renderer, 1.0)
    }

    /// Encode one native-size preview for a local pipe. Stored DEFLATE blocks
    /// trade bandwidth for latency and bound growth on high-detail scenes.
    /// Screenshot and file export callers should use `render` instead.
    pub fn render_local_png(&mut self, renderer: &mut Renderer) -> Result<Vec<u8>, String> {
        self.advance(renderer);
        self.encode_local_frame(renderer, self.logical_size())
    }

    /// Render a high-density local frame without changing logical layout.
    pub fn render_local_png_at(
        &mut self,
        renderer: &mut Renderer,
        size: [u32; 2],
    ) -> Result<Vec<u8>, String> {
        self.advance(renderer);
        self.encode_local_frame(renderer, size)
    }
}

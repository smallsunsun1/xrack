use super::*;

impl<C: Component> Application<C> {
    pub(crate) fn activate(
        &mut self,
        target: Option<Target>,
        origin: xrack_runtime::action_trace::Origin,
    ) {
        self.activate_with_double_click(target, None, origin);
    }

    pub(super) fn activate_with_double_click(
        &mut self,
        mut target: Option<Target>,
        double_click: Option<PointerHandle>,
        origin: xrack_runtime::action_trace::Origin,
    ) {
        let touch = origin == xrack_runtime::action_trace::Origin::Touch;
        if self.flush_button_press_events() {
            self.refresh_scene();
            target = target.filter(|target| {
                self.frame.layout().is_some_and(|layout| {
                    self.input
                        .accessibility_target(self.frame.scene(), layout, &target.path)
                        .as_ref()
                        == Some(target)
                })
            });
        }
        if let (Some(delegate_target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(selection) =
                self.input
                    .list_item_delegate_selection(self.frame.scene(), layout, delegate_target)
        {
            let row = delegate_target.row_key;
            let view = selection.path.clone();
            let operation = self.row_selection(false);
            let selection = selection.with_row_selection(self.frame.scene(), operation);
            let selection_only = operation != RowSelection::Replace
                && matches!(selection.action, ControlAction::TableSelection(_));
            self.apply_control(selection);
            if selection_only {
                return;
            }
            let resolved = row.zip(self.frame.layout()).and_then(|(row, layout)| {
                self.input
                    .resolve_item_delegate(self.frame.scene(), layout, &view, row)
            });
            if resolved.is_none() {
                return;
            }
            // Selecting a partially visible row can move it to a different slot.
            target = resolved;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(selection) = self.input.table_delegate_selection(
                self.frame.scene(),
                layout,
                target,
                self.row_selection(false),
            )
        {
            self.apply_control(selection);
            // A selection handler can sort, replace, or remove the clicked row.
            if self.frame.scene().row_key_at(&target.path) != target.row_key {
                return;
            }
        }
        if let Some(target) = target
            .as_ref()
            .filter(|target| target.text_link_index().is_some())
        {
            if let Some(action) = self.frame.layout().and_then(|layout| {
                self.input
                    .text_link_activation(self.frame.scene(), layout, target)
            }) {
                self.apply_control(action);
            }
            return;
        }
        if let Some(target) = &target
            && let Some(node) = self.frame.scene().interactive_at_path(&target.path)
            && node.kind == ItemKind::DelayButton
        {
            if node.boolean("checked", false) {
                self.apply_control(ControlInput {
                    path: target.path.clone(),
                    action: ControlAction::DelayButton(false),
                });
            }
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && self.input.open_menu_bar_with_touch(
                self.frame.scene(),
                layout,
                target.clone(),
                touch,
            )
        {
            self.pending_clipboard = None;
            self.update_editor();
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self
                .input
                .calendar_activate(self.frame.scene(), layout, target)
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self.input.dialog_button(self.frame.scene(), layout, target)
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self
                .input
                .tree_pointer_action(self.frame.scene(), layout, target)
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && let Some(action) = self.input.select_group_option_with_selection(
                self.frame.scene(),
                layout,
                target,
                self.row_selection(false),
            )
        {
            self.apply_control(action);
            return;
        }
        if let (Some(target), Some(layout)) = (target.as_ref(), self.frame.layout())
            && self
                .input
                .open_choice_at_pointer(self.frame.scene(), layout, target.clone())
        {
            self.update_editor();
            return;
        }
        let mut dispatched = false;
        if let Some(target) = target {
            let node = self.frame_profiler.as_ref().and_then(|profiler| {
                let node = match self.frame.prepared() {
                    Some(frame) => frame.resolve_target(&target).map(|item| item.node),
                    None => target.node_in(self.frame.scene()),
                }?;
                Some((
                    profiler.actions.clone(),
                    node.clone(),
                    self.component.source_generation(),
                ))
            });
            let input_at = match origin {
                xrack_runtime::action_trace::Origin::Mouse
                | xrack_runtime::action_trace::Origin::Touch
                | xrack_runtime::action_trace::Origin::Keyboard => self.profile_input_at,
                _ => None,
            };
            let inspector = self
                .component
                .window_inspector(&self.base_scene)
                .filter(|i| i.profiling());
            let mut dispatch = || match self.frame.prepared() {
                Some(frame) => frame.dispatch(
                    &mut self.component,
                    &target,
                    xrack_runtime::RoutedEvent::Dispatch("clicked"),
                ),
                None => self
                    .component
                    .dispatch_at(self.frame.scene(), &target.path, "clicked"),
            };
            let invoke = || {
                if let Some((recorder, node, generation)) = node {
                    recorder.dispatch_click(
                        &node,
                        target.row_key,
                        xrack_runtime::action_trace::Activation { origin, input_at },
                        generation,
                        dispatch,
                    )
                } else {
                    dispatch()
                }
            };
            let clicked = if inspector.is_some() || self.frame_profiler.is_some() {
                let mut result = false;
                let click = || {
                    xrack_runtime::update_profile::record(
                        "click",
                        target.element_id().unwrap_or("<unnamed>"),
                        None,
                    );
                    result = invoke();
                };
                let sample = if let Some(inspector) = &inspector {
                    inspector.measured_sample(
                        self.frame_profiler.as_ref().map(|p| p.next_frame()),
                        click,
                    )
                } else {
                    xrack_runtime::update_profile::measure(click)
                };
                if let Some(sample) = sample {
                    if let Some(profiler) = &mut self.frame_profiler {
                        profiler.observe("input", &sample);
                    }
                    if let Some(inspector) = inspector {
                        inspector.push_sample(sample);
                    }
                }
                result
            } else {
                invoke()
            };
            if clicked {
                self.refresh_scene();
                dispatched = true;
            }
            if let Some(handle) = double_click
                && target.node_in(self.frame.scene()).is_some()
                && self
                    .frame
                    .scene()
                    .interactive_at_path(&target.path)
                    .is_some_and(|node| node.pointer_handle().as_ref() == Some(&handle))
                && self
                    .component
                    .dispatch_at(self.frame.scene(), &target.path, "double-clicked")
            {
                self.refresh_scene();
                dispatched = true;
            }
        }
        if !dispatched && let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    pub(super) fn dialog_key(&mut self, event: &KeyEvent) -> bool {
        let Some(layout) = self.frame.layout() else {
            return false;
        };
        if event.logical_key != Key::Named(NamedKey::Escape)
            || self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return false;
        }
        if event.state == ElementState::Pressed
            && !event.repeat
            && let Some(action) = self.input.dismiss_focused_swipe(self.frame.scene(), layout)
        {
            self.apply_control(action);
            return true;
        }
        let action = self.input.dialog_escape(self.frame.scene(), layout);
        if layout.dialog_paths().is_empty() && action.is_none() {
            return false;
        }
        if event.state == ElementState::Pressed
            && !event.repeat
            && let Some(action) = action
        {
            self.apply_control(action);
        }
        true
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    pub(crate) fn accessibility_escape(&self) -> Option<AccessibilityEscape> {
        #[cfg(target_os = "ios")]
        let native_menu = self.ios_edit_menu_session();
        #[cfg(not(target_os = "ios"))]
        let native_menu = None;
        self.accessibility_escape_with_native_menu(native_menu)
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    pub(crate) fn accessibility_escape_with_native_menu(
        &self,
        native_menu: Option<u64>,
    ) -> Option<AccessibilityEscape> {
        let layout = self.frame.layout().map(Rc::as_ref)?;
        if let Some(session) = native_menu {
            return Some(AccessibilityEscape::NativeTextMenu(session));
        }
        if self.input.menu_open() {
            let panels = self.input.menu_panels(self.frame.scene(), layout);
            let panel = panels.last()?;
            return Some(AccessibilityEscape::Menu {
                session: panel.session(),
                path: panel.path().to_vec(),
            });
        }
        if self.input.choice_open() {
            let session = self
                .input
                .choice_menu(self.frame.scene(), layout)?
                .session();
            return self
                .input
                .focused
                .as_ref()
                .filter(|target| self.input.choice_is_open_for(&target.path))
                .cloned()
                .map(|target| AccessibilityEscape::Choice { target, session });
        }
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return None;
        }
        if let Some(target) = self.input.focused.as_ref()
            && self.input.table_cell_editing(&target.path)
        {
            return Some(AccessibilityEscape::CellEdit(target.clone()));
        }
        let next = self
            .input
            .dialog_escape(self.frame.scene(), layout)
            .or_else(|| {
                if layout
                    .overlay_paths()
                    .iter()
                    .any(|path| self.input.allows_popup(layout, path))
                {
                    return None;
                }
                self.input.stack_back_in_window(self.frame.scene(), layout)
            })?;
        self.escape_control(next)
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    pub(super) fn escape_control(&self, next: ControlInput) -> Option<AccessibilityEscape> {
        let node = self.frame.scene().at_path(&next.path)?;
        let row = self.frame.scene().row_key_at(&next.path);
        Some(AccessibilityEscape::Control {
            target: Target::from_node(next.path, node, false, row),
            action: next.action,
        })
    }

    #[cfg(any(target_os = "ios", target_os = "android", test))]
    pub(crate) fn perform_accessibility_escape(&mut self, request: AccessibilityEscape) {
        if self.accessibility_escape().as_ref() != Some(&request) {
            return;
        }
        let key = KeyEvent {
            logical_key: Key::Named(NamedKey::Escape),
            unmodified_key: Key::Named(NamedKey::Escape),
            text: None,
            state: ElementState::Pressed,
            repeat: false,
        };
        match request {
            AccessibilityEscape::NativeTextMenu(_session) => {
                #[cfg(target_os = "ios")]
                self.dismiss_ios_edit_menu(_session);
            }
            AccessibilityEscape::Menu { .. } => {
                self.menu_key(&key);
            }
            AccessibilityEscape::Choice { .. } => {
                self.choice_key(&key);
            }
            AccessibilityEscape::CellEdit(_) => self.cancel_table_edit(),
            AccessibilityEscape::Control { target, action } => {
                self.apply_control(ControlInput {
                    path: target.path,
                    action,
                });
            }
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn ios_edit_menu_session(&self) -> Option<u64> {
        self.state.as_ref()?.ios_edit_menu.as_ref()?.session()
    }

    #[cfg(target_os = "ios")]
    pub(super) fn dismiss_ios_edit_menu(&mut self, session: u64) {
        if let Some(menu) = self
            .state
            .as_ref()
            .and_then(|state| state.ios_edit_menu.as_ref())
            && menu.session() == Some(session)
        {
            menu.dismiss();
            self.update_accessibility();
        }
    }
}

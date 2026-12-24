use super::*;

impl<C: Component> Application<C> {
    pub(super) fn update_accessibility(&mut self) {
        #[cfg(target_os = "ios")]
        let escape = self.accessibility_escape();
        #[cfg(target_os = "android")]
        let back_target = self.android_back_target();
        #[cfg(target_os = "android")]
        if let Some(gesture) = &self.android_back_gesture
            && Some(&gesture.target) != back_target.as_ref()
        {
            self.discard_android_back_gesture();
        }
        #[cfg(target_os = "android")]
        let back_mode = match back_target {
            Some(AndroidBackTarget::Escape(AccessibilityEscape::Control {
                action: ControlAction::StackBack { .. },
                ..
            })) => 2,
            Some(_) => 1,
            None => 0,
        };
        let (Some(state), Some(frame)) = (&mut self.state, self.frame.prepared()) else {
            return;
        };
        let (scene, layout) = frame.parts();
        #[cfg(target_os = "android")]
        if let Some(input) = &mut state.android_text
            && let Err(error) = input.update_system_back(back_mode)
        {
            eprintln!("XRack Android back mode: {error}");
        }
        let scale_factor = state.window.scale_factor();
        #[cfg(target_os = "ios")]
        if let Some(back) = &state.ios_edge_back {
            let request = escape.clone().filter(|request| {
                self.ios_application_active
                    && (!matches!(
                        request,
                        AccessibilityEscape::Control {
                            action: ControlAction::StackBack { .. },
                            ..
                        }
                    ) || !layout.has_leading_edge_drawer(scene))
            });
            back.prepare(layout.layout_direction, request);
        }
        #[cfg(target_os = "ios")]
        state.accessibility.prepare(scale_factor, escape);
        if state.accessibility_active
            && let Some(update) = state.projection.update(
                scene,
                layout,
                &self.input,
                scale_factor,
                Some(&state.renderer.text),
            )
        {
            #[cfg(target_os = "android")]
            state
                .accessibility
                .update_if_active(&state.projection, update);
            #[cfg(not(target_os = "android"))]
            state.accessibility.update_if_active(|| update);
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn apply_android_accessibility_selection(
        &mut self,
        request: android::accessibility::SelectionRequest,
    ) {
        let Some(state) = self.state.as_ref().filter(|state| {
            state.accessibility_active && state.accessibility.owns_token(request.token)
        }) else {
            return;
        };
        let action = AccessibleAction::SetTextSelection;
        if let Some(route) = state.projection.route_for_action(request.node, action)
            && let Some(selection) = state.projection.text_selection_from_utf16(
                request.node,
                &request.value,
                request.anchor,
                request.focus,
            )
        {
            let target = match &route {
                Route::Element { target, .. } => target.clone(),
                _ => return,
            };
            if self.input.focused.as_ref() == Some(&target)
                && let Some(node) = target.node_in(self.frame.scene())
                && accessibility_text::accessible_text_value(node, &self.input, &target.path)
                    == request.value
                && let Some(editor) = self.input.editor.as_mut()
                && editor.has_committed_suggestion(&request.value)
            {
                // Replace the unchanged suggestion and select in one update.
                editor.set_preedit(String::new(), None);
            }
            self.accessibility_action(
                route,
                ActionRequest {
                    action,
                    target_tree: TreeId::ROOT,
                    target_node: request.node,
                    data: Some(ActionData::SetTextSelection(selection)),
                },
            );
            if let Some(traversal) = request.traversal
                && self.input.focused.as_ref() == Some(&target)
                && self.android_editor_selection(&target, &request.value)
                    == Some(traversal.selection)
            {
                self.update_accessibility();
                if let Some(state) = self
                    .state
                    .as_ref()
                    .filter(|state| state.accessibility.owns_token(request.token))
                {
                    state
                        .accessibility
                        .publish_traversal(request.node, &traversal);
                }
            }
        }
    }

    #[cfg(target_os = "android")]
    fn android_editor_selection(&self, target: &Target, value: &str) -> Option<[usize; 2]> {
        let node = target.node_in(self.frame.scene())?;
        if accessibility_text::accessible_text_value(node, &self.input, &target.path) != value {
            return None;
        }
        let editor = self.input.displayed_editor(node, &target.path)?;
        let (anchor, focus) = accessibility_text::selection_positions(editor, value);
        Some([
            value.get(..anchor)?.encode_utf16().count(),
            value.get(..focus.offset)?.encode_utf16().count(),
        ])
    }

    pub(super) fn accessibility_event(&mut self, event: accesskit_winit::Event) {
        use accesskit_winit::WindowEvent as AccessEvent;
        let Some(state) = self
            .state
            .as_mut()
            .filter(|state| state.window.id() == event.window_id)
        else {
            return;
        };
        match event.window_event {
            AccessEvent::InitialTreeRequested => {
                state.accessibility_active = true;
                state.projection.clear();
                self.update_accessibility();
            }
            AccessEvent::AccessibilityDeactivated => {
                state.accessibility_active = false;
                #[cfg(target_os = "ios")]
                {
                    state.accessibility.clear_actions();
                    state.ios_scroll_announcement = None;
                }
                state.projection.clear();
            }
            AccessEvent::ActionRequested(request) if request.target_tree == TreeId::ROOT => {
                #[cfg(target_os = "ios")]
                if request.action == AccessibleAction::CustomAction
                    && matches!(
                        request.data,
                        Some(ActionData::CustomAction(
                            accessibility::REFRESH_VIEWPORT_ACTION
                        ))
                    )
                {
                    let viewport = state.projection.refresh_owner(request.target_node).cloned();
                    if let Some(viewport) = viewport
                        && let Some(layout) = self.frame.layout()
                        && self.input.request_viewport_refresh(
                            self.frame.scene(),
                            layout,
                            &viewport,
                        )
                    {
                        self.refresh_editor(false);
                        self.refresh_after_update_with_caret(false, false);
                    }
                    return;
                }
                if let Some(route) = state
                    .projection
                    .route_for_action(request.target_node, request.action)
                {
                    self.accessibility_action(route, request);
                }
            }
            AccessEvent::ActionRequested(_) => {}
        }
    }

    pub(crate) fn accessibility_action(&mut self, route: Route, request: ActionRequest) {
        let Some(layout) = self.frame.layout() else {
            return;
        };
        let target = match &route {
            Route::Element { target, .. }
            | Route::SplitHandle { target, .. }
            | Route::Choice { target, .. }
            | Route::ControlPart { target, .. }
            | Route::TableColumnHeader { target, .. }
            | Route::TableRowHeader(target) => target,
            Route::TabClose(target) => {
                if request.action == AccessibleAction::Click
                    && let Some(action) =
                        self.input
                            .tab_close_action(self.frame.scene(), layout, target)
                {
                    if cfg!(target_os = "ios")
                        && self
                            .frame
                            .scene()
                            .at_path(&action.path)
                            .and_then(xrack_runtime::group_index)
                            == target.path.last().copied()
                        && self
                            .input
                            .focused
                            .as_ref()
                            .is_none_or(|focus| !focus.path.starts_with(&target.path))
                        && let Some(header) = self.input.accessibility_target(
                            self.frame.scene(),
                            layout,
                            &target.path,
                        )
                    {
                        self.input.accessibility_focus(header);
                    }
                    self.apply_control(action);
                }
                return;
            }
            Route::TextLink(target) => {
                let Some(action) =
                    self.input
                        .text_link_activation(self.frame.scene(), layout, target)
                else {
                    return;
                };
                match request.action {
                    AccessibleAction::Focus => {
                        self.input
                            .focus_target(self.frame.scene(), layout, target.clone());
                        self.update_editor();
                    }
                    AccessibleAction::Click => {
                        self.input
                            .focus_target(self.frame.scene(), layout, target.clone());
                        self.apply_control(action);
                    }
                    _ => {}
                }
                return;
            }
            Route::MenuEntry { trigger, entry } => {
                let activate = match request.action {
                    AccessibleAction::Focus => false,
                    AccessibleAction::Click => true,
                    AccessibleAction::Expand if entry.kind == ItemKind::Menu => true,
                    _ => return,
                };
                if let Some(action) = self.input.accessibility_menu_entry(
                    self.frame.scene(),
                    layout,
                    trigger,
                    entry,
                    activate,
                ) {
                    self.apply_control(action);
                } else {
                    self.update_editor();
                }
                return;
            }
            Route::MenuPanel {
                trigger,
                path,
                session,
            } => {
                if request.action == AccessibleAction::Collapse {
                    self.input.accessibility_close_menu(
                        self.frame.scene(),
                        layout,
                        trigger,
                        path,
                        *session,
                    );
                    self.update_editor();
                    return;
                }
                #[cfg(target_os = "ios")]
                if matches!(
                    request.action,
                    AccessibleAction::ScrollUp | AccessibleAction::ScrollDown
                ) && self.input.accessibility_menu_page(
                    self.frame.scene(),
                    layout,
                    trigger,
                    path,
                    *session,
                    request.action == AccessibleAction::ScrollUp,
                ) {
                    self.update_editor();
                    if let Some(layout) = self.frame.layout()
                        && let Some(panel) = self
                            .input
                            .menu_panels(self.frame.scene(), layout)
                            .into_iter()
                            .find(|panel| panel.session() == *session && panel.path() == path)
                    {
                        let range = panel.visible_range();
                        ios::announce_accessibility_scroll(&format!(
                            "Menu rows {} to {} of {}",
                            range.start + 1,
                            range.end,
                            panel.row_count(),
                        ));
                    }
                }
                return;
            }
        };
        let Some((layout, node)) = self.frame.accessibility_target(&self.input, target) else {
            return;
        };
        #[cfg(any(target_os = "android", target_os = "ios", test))]
        let (layout, node) = if request.action == AccessibleAction::Click
            && target.focusable
            && node.boolean("focus-on-click", true)
            && self
                .input
                .focused
                .as_ref()
                .is_some_and(|focused| focused != target)
            && self
                .input
                .editor
                .as_ref()
                .is_some_and(|editor| !editor.preedit.is_empty())
            && matches!(
                &route,
                Route::Element { kind, standard_kind, .. }
                    if *kind == node.kind
                        && *standard_kind == node.standard_button_kind()
                        && accessibility::supports_click(node)
            ) {
            if !layout
                .at_path(&target.path)
                .is_some_and(|item| item.enabled)
            {
                return;
            }
            self.commit_text_preedit();
            // The edited callback may have replaced or disabled the clicked control.
            let Some((layout, node)) = self.frame.accessibility_target(&self.input, target) else {
                return;
            };
            if !layout
                .at_path(&target.path)
                .is_some_and(|item| item.enabled)
            {
                return;
            }
            (layout, node)
        } else {
            (layout, node)
        };
        match route {
            Route::SplitHandle {
                target,
                trailing_pane,
                orientation,
            } => {
                let Some(range) = layout.split_handle_range(&target.path).filter(|range| {
                    range.trailing_pane == trailing_pane && range.orientation == orientation
                }) else {
                    return;
                };
                let value = match (request.action, request.data) {
                    (AccessibleAction::Focus, _) => {
                        self.input.focus_target(self.frame.scene(), layout, target);
                        self.update_editor();
                        return;
                    }
                    (AccessibleAction::Increment, _) => {
                        Some(range.value + xrack_layout::SplitHandleRange::STEP)
                    }
                    (AccessibleAction::Decrement, _) => {
                        Some(range.value - xrack_layout::SplitHandleRange::STEP)
                    }
                    (AccessibleAction::SetValue, Some(ActionData::NumericValue(value))) => {
                        Some(value)
                    }
                    (AccessibleAction::SetValue, Some(ActionData::Value(value))) => {
                        value.parse().ok()
                    }
                    _ => None,
                };
                if let Some(resize) = value.and_then(|value| {
                    self.input
                        .split_set_value(self.frame.scene(), layout, &target, value)
                }) {
                    self.apply_split_resize(resize);
                }
            }
            Route::TableRowHeader(target) => {
                let action = match (request.action, request.data) {
                    (AccessibleAction::Click, _) => self.input.table_row_header_selection(
                        self.frame.scene(),
                        layout,
                        &target,
                        RowSelection::Replace,
                    ),
                    (AccessibleAction::CustomAction, Some(ActionData::CustomAction(id))) => {
                        if let Some((_, increase, _)) = accessibility::TABLE_ROW_RESIZE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                        {
                            if let Some(action) = self.input.table_row_header_resize(
                                self.frame.scene(),
                                layout,
                                &target,
                                *increase,
                            ) {
                                self.apply_accessible_layout_change(action, |_, _, _, _| false);
                            }
                            return;
                        }
                        accessibility::TABLE_ROW_MOVE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                            .and_then(|(_, direction, _)| {
                                self.input.table_row_header_move(
                                    self.frame.scene(),
                                    layout,
                                    &target,
                                    *direction,
                                )
                            })
                    }
                    _ => None,
                };
                if let Some(action) = action
                    && let Some(table) =
                        self.input
                            .accessibility_target(self.frame.scene(), layout, &action.path)
                {
                    self.input.accessibility_focus(table);
                    self.apply_control(action);
                }
            }
            Route::TableColumnHeader { target, column } => match (request.action, request.data) {
                (AccessibleAction::Click, _)
                    if node
                        .table_header
                        .as_ref()
                        .and_then(|header| header.next_sort(column))
                        .is_some()
                        && layout.at_path(&target.path).is_some_and(|item| {
                            item.table.as_ref().is_some_and(|table| {
                                table
                                    .header_cell_bounds(column, item.clip_rect(table.header))
                                    .is_some()
                            })
                        }) =>
                {
                    self.input.accessibility_focus(target.clone());
                    self.apply_control(ControlInput {
                        path: target.path,
                        action: ControlAction::SortColumn(column),
                    });
                }
                (AccessibleAction::CustomAction, Some(ActionData::CustomAction(id))) => {
                    let action = accessibility::TABLE_COLUMN_MOVE_ACTIONS
                        .iter()
                        .find(|action| action.0 == id)
                        .and_then(|(_, direction, _)| {
                            self.input.table_column_header_move(
                                self.frame.scene(),
                                layout,
                                &target,
                                column,
                                *direction,
                            )
                        })
                        .or_else(|| {
                            let (_, increase, _) = accessibility::TABLE_COLUMN_RESIZE_ACTIONS
                                .iter()
                                .find(|action| action.0 == id)?;
                            self.input.table_column_header_resize(
                                self.frame.scene(),
                                layout,
                                &target,
                                column,
                                *increase,
                            )
                        });
                    if let Some(action) = action {
                        self.apply_accessible_layout_change(
                            action,
                            |input, scene, layout, path| {
                                target.node_in(scene).zip(layout.at_path(path)).is_some_and(
                                    |(_, item)| input.reveal_table_column(path, item, column),
                                )
                            },
                        );
                    }
                }
                _ => {}
            },
            Route::ControlPart { target, action } => {
                if request.action == AccessibleAction::Click
                    && let Some(item) = layout.at_path(&target.path)
                    && match action {
                        ControlAction::Calendar(action) if is_calendar_control(node.kind) => {
                            xrack_layout::CalendarGeometry::for_layout(node, item)
                                .action_bounds(action)
                        }
                        ControlAction::PickTumbler { .. }
                            if matches!(
                                node.kind.behavior(),
                                xrack_runtime::ControlBehavior::WheelSelection
                            ) =>
                        {
                            item.tumbler.as_ref().and_then(|wheel| {
                                wheel
                                    .rows
                                    .iter()
                                    .find(|entry| entry.action() == action)
                                    .map(|entry| entry.bounds.intersect(item.bounds))
                            })
                        }
                        ControlAction::SubmitSearch | ControlAction::ClearSearch
                            if node.kind == ItemKind::SearchField =>
                        {
                            xrack_layout::SearchGeometry::for_layout(item)
                                .actions(node)
                                .find_map(|(rect, candidate)| (candidate == action).then_some(rect))
                        }
                        ControlAction::SwipeDelegate(_) if node.kind == ItemKind::SwipeDelegate => {
                            item.swipe_delegate
                                .as_deref()
                                .and_then(xrack_layout::SwipeDelegateGeometry::toggle)
                                .and_then(|(rect, candidate)| (candidate == action).then_some(rect))
                        }
                        _ => None,
                    }
                    .is_some_and(|rect| {
                        let rect = rect.intersect(item.clip);
                        rect.width > 0.0 && rect.height > 0.0
                    })
                {
                    self.input.accessibility_focus(target.clone());
                    self.apply_control(ControlInput {
                        path: target.path,
                        action,
                    });
                }
            }
            Route::Choice {
                target,
                session,
                index,
                value,
                record,
            } => {
                if self.input.choice_is_open_for(&target.path)
                    && let Some(menu) = self.input.choice_menu(self.frame.scene(), layout)
                    && menu.session() == session
                    && let Some(offset) = index.checked_sub(menu.first)
                    && menu.rows.get(offset) == Some(&value)
                    && xrack_runtime::choice_identity(node, index)
                        .is_some_and(|current| current.record == record)
                {
                    match request.action {
                        AccessibleAction::Click if menu.row_enabled(offset) => {
                            self.input.dismiss_choice();
                            if node.kind != ItemKind::SearchField {
                                self.input.editor = None;
                            }
                            self.apply_control(ControlInput {
                                path: target.path,
                                action: ControlAction::Select(index),
                            });
                        }
                        #[cfg(target_os = "ios")]
                        AccessibleAction::ScrollUp | AccessibleAction::ScrollDown => {
                            if self.input.choice_page(
                                self.frame.scene(),
                                layout,
                                request.action == AccessibleAction::ScrollUp,
                            ) {
                                self.update_editor();
                                if let Some(layout) = self.frame.layout()
                                    && let Some(menu) =
                                        self.input.choice_menu(self.frame.scene(), layout)
                                    && menu.session() == session
                                {
                                    ios::announce_accessibility_scroll(&format!(
                                        "Options {} to {} of {}",
                                        menu.first + 1,
                                        menu.first + menu.rows.len(),
                                        menu.row_count(),
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Route::Element {
                target,
                kind,
                standard_kind,
            } if kind == node.kind && standard_kind == node.standard_button_kind() => match request
                .action
            {
                AccessibleAction::Focus => {
                    self.input.focus_target(self.frame.scene(), layout, target);
                    self.update_editor();
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::CustomAction if kind == ItemKind::SwipeDelegate => {
                    if let Some(ActionData::CustomAction(id)) = request.data
                        && let Some((_, side, _)) = accessibility::SWIPE_DELEGATE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                        && let Some(action) = self.input.swipe_delegate_accessibility_side(
                            self.frame.scene(),
                            layout,
                            &target,
                            *side,
                        )
                    {
                        self.input.accessibility_focus(target);
                        self.apply_control(action);
                    }
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::CustomAction
                    if matches!(kind, ItemKind::Tab | ItemKind::TabButton) =>
                {
                    if let Some(row) = target.row_key
                        && let Some(ActionData::CustomAction(id)) = request.data
                        && let Some((_, direction, _)) = accessibility::TAB_MOVE_ACTIONS
                            .iter()
                            .find(|action| action.0 == id)
                        && let Some(action) = self
                            .input
                            .tab_move_target(self.frame.scene(), layout, &target, *direction)
                            .flatten()
                    {
                        self.apply_accessible_layout_change(
                            action,
                            |input, scene, layout, path| {
                                let Some((bar, item)) =
                                    scene.interactive_at_path(path).zip(layout.at_path(path))
                                else {
                                    return false;
                                };
                                bar.children
                                    .iter()
                                    .position(|tab| tab.row_key == Some(row))
                                    .is_some_and(|index| input.reveal_tab(bar, item, path, index))
                            },
                        );
                    }
                }
                #[cfg(target_os = "android")]
                AccessibleAction::CustomAction => {
                    if self.input.focused.as_ref() == Some(&target)
                        && let Some(ActionData::CustomAction(id)) = request.data
                        && let Some(shortcut) = android::accessibility::clipboard_shortcut(id)
                    {
                        self.finish_committed_suggestion();
                        self.request_clipboard(shortcut);
                    }
                }
                AccessibleAction::Expand | AccessibleAction::Collapse
                    if kind == ItemKind::Expander =>
                {
                    let expanded = request.action == AccessibleAction::Expand;
                    let path = target.path.clone();
                    self.input.accessibility_focus(target);
                    self.apply_control(ControlInput {
                        path,
                        action: ControlAction::Expander(expanded),
                    });
                }
                AccessibleAction::Expand | AccessibleAction::Collapse
                    if kind == ItemKind::ListRow =>
                {
                    if let Some(action) = self.input.tree_row_expansion(
                        self.frame.scene(),
                        layout,
                        &target,
                        request.action == AccessibleAction::Expand,
                    ) {
                        self.input.accessibility_focus(target);
                        self.apply_control(action);
                    }
                }
                AccessibleAction::Expand | AccessibleAction::Collapse
                    if kind == ItemKind::SwipeDelegate =>
                {
                    let expand = request.action == AccessibleAction::Expand;
                    if let Some(action) = self.input.swipe_delegate_accessibility(
                        self.frame.scene(),
                        layout,
                        &target,
                        expand,
                    ) {
                        self.input.accessibility_focus(target);
                        self.apply_control(action);
                    }
                }
                AccessibleAction::Click if kind == ItemKind::DelayButton => {
                    if let Some(action) = self.input.accessibility_delay_click(
                        self.frame.scene(),
                        layout,
                        target,
                        Instant::now(),
                    ) {
                        self.apply_control(action);
                    } else {
                        self.update_editor();
                    }
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::CustomAction => {
                    let Some(ActionData::CustomAction(id)) = request.data else {
                        return;
                    };
                    if let Some((_, command, _)) = accessibility::IOS_TEXT_ACTIONS
                        .iter()
                        .find(|action| action.0 == id)
                    {
                        if self.ios_application_active
                            && self.input.focused.as_ref() == Some(&target)
                            && accessibility_text::IosTextActions::focused(
                                self.frame.scene(),
                                &self.input,
                            )
                            .is_some_and(|actions| actions.allows(*command))
                        {
                            if self.run_text_command(*command) {
                                self.refresh_scene();
                            } else {
                                self.update_editor();
                            }
                        }
                    } else if xrack_runtime::editable_table_cell(node) {
                        let editing = self.input.table_cell_editing(&target.path);
                        match id {
                            accessibility::EDIT_CELL_ACTION => {
                                if self.input.begin_accessible_table_edit(
                                    self.frame.scene(),
                                    layout,
                                    target,
                                ) {
                                    self.update_editor();
                                }
                            }
                            accessibility::SAVE_CELL_ACTION if editing => {
                                self.commit_table_edit();
                            }
                            accessibility::CANCEL_CELL_ACTION if editing => {
                                self.cancel_table_edit()
                            }
                            _ => {}
                        }
                    }
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::Click if accessibility::supports_ios_edit_activation(node) => {
                    if self.input.focused.as_ref() != Some(&target) {
                        self.commit_spin();
                    }
                    let Some(layout) = self.frame.layout() else {
                        return;
                    };
                    if !target
                        .node_in(self.frame.scene())
                        .is_some_and(accessibility::supports_ios_edit_activation)
                    {
                        return;
                    }
                    self.input
                        .focus_target(self.frame.scene(), layout, target.clone());
                    if self.input.focused.as_ref() == Some(&target)
                        && let Some(state) = &mut self.state
                    {
                        state.ios_keyboard_dismissed_focus = None;
                        state.ios_spin_step_focus = None;
                    }
                    self.update_editor();
                }
                AccessibleAction::Click if accessibility::supports_click(node) => {
                    if node.boolean("focus-on-click", true) {
                        let focus = target
                            .path
                            .split_last()
                            .filter(|(_, parent)| {
                                kind == ItemKind::ListRow
                                    && self
                                        .frame
                                        .scene()
                                        .at_path(parent)
                                        .is_some_and(|node| node.kind == ItemKind::GridView)
                            })
                            .and_then(|(_, parent)| {
                                self.input
                                    .accessibility_target(self.frame.scene(), layout, parent)
                            })
                            .unwrap_or_else(|| target.clone());
                        self.input.accessibility_focus(focus);
                    }
                    if kind == ItemKind::ComboBox {
                        if self.input.choice_is_open_for(&target.path) {
                            self.input.dismiss_choice();
                        } else {
                            self.input.open_choice(self.frame.scene(), layout, target);
                        }
                        self.update_editor();
                    } else {
                        self.activate(
                            Some(target),
                            xrack_runtime::action_trace::Origin::Accessibility,
                        );
                    }
                }
                AccessibleAction::SetValue if accessibility::supports_text_value(node) => {
                    if let Some(ActionData::Value(value)) = request.data {
                        if let Some(client) = node.text_client() {
                            if node.send_text_event(xrack_runtime::TextClientEvent::Replace {
                                start: 0,
                                end: client.text.len(),
                                text: &value,
                            }) {
                                self.refresh_scene();
                            }
                            return;
                        }
                        if node.table_cell_editor.is_some()
                            && !self.input.table_cell_editing(&target.path)
                        {
                            let original = node.text("text").unwrap_or_default();
                            if self.component.commit_table_cell(
                                self.frame.scene(),
                                &target.path,
                                original,
                                value.into(),
                            ) {
                                self.refresh_scene();
                            }
                        } else {
                            self.input.accessibility_focus(target);
                            self.edit_text_from(EditAction::ReplaceAll(&value), EditSource::Atomic);
                        }
                    }
                }
                AccessibleAction::SetTextSelection
                    if target.focusable
                        && (accessibility_text::supports_ranges(node)
                            || self.input.table_cell_editing(&target.path))
                        && self
                            .input
                            .editor
                            .as_ref()
                            .is_none_or(|edit| edit.preedit.is_empty()) =>
                {
                    let value =
                        accessibility_text::accessible_text_value(node, &self.input, &target.path)
                            .into_owned();
                    if let Some(ActionData::SetTextSelection(selection)) = request.data
                        && let Some((anchor, focus)) = self.state.as_ref().and_then(|state| {
                            state
                                .projection
                                .text_selection(request.target_node, selection, &value)
                        })
                    {
                        self.pending_clipboard = None;
                        self.input.accessibility_focus(target);
                        if node.text_client().is_some() {
                            if node.send_text_event(xrack_runtime::TextClientEvent::Select {
                                anchor,
                                focus: focus.offset,
                            }) {
                                self.refresh_scene();
                            }
                            return;
                        }
                        self.input.break_text_edit_group();
                        self.input
                            .editor
                            .get_or_insert_with(|| xrack_layout::TextEdit::at_end(&value))
                            .set_selection(&value, anchor, focus);
                        self.update_editor();
                    }
                }
                AccessibleAction::SetValue
                    if node.kind == ItemKind::DoubleSpinBox && spin_editable(node) =>
                {
                    let value = match request.data {
                        Some(ActionData::NumericValue(value)) => SpinDecimal::new(value),
                        Some(ActionData::Value(text)) => {
                            SpinDecimal::parse(&text, decimal_separator(node))
                        }
                        _ => None,
                    };
                    if let Some(value) = value {
                        self.input.accessibility_focus(target.clone());
                        self.apply_control(ControlInput {
                            path: target.path,
                            action: ControlAction::Spin(SpinAction::CommitDecimal(value)),
                        });
                    }
                }
                AccessibleAction::ShowContextMenu
                    if target.focusable
                        && self.input.supports_context_menu(
                            self.frame.scene(),
                            layout,
                            &target,
                        ) =>
                {
                    self.input.accessibility_focus(target);
                    self.input
                        .open_context_menu(self.frame.scene(), layout, true);
                    self.pending_clipboard = None;
                    self.update_editor();
                }
                AccessibleAction::SetValue
                    if matches!(
                        kind,
                        ItemKind::Slider | ItemKind::Dial | ItemKind::RangeThumb
                    ) || node.custom_range().is_some() =>
                {
                    let value = match request.data {
                        Some(ActionData::NumericValue(value)) => Some(value),
                        Some(ActionData::Value(text)) => text.parse::<f64>().ok(),
                        _ => None,
                    };
                    if let Some(value) = value.filter(|value| value.is_finite()) {
                        self.adjust_range(RangeInput {
                            path: target.path,
                            action: RangeAction::SetValue(value),
                        });
                    }
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if matches!(
                        kind,
                        ItemKind::Slider | ItemKind::Dial | ItemKind::RangeThumb
                    ) || node.custom_range().is_some() =>
                {
                    self.adjust_range(RangeInput {
                        path: target.path,
                        action: if request.action == AccessibleAction::Increment {
                            RangeAction::Increase
                        } else {
                            RangeAction::Decrease
                        },
                    });
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if matches!(
                        kind.behavior(),
                        xrack_runtime::ControlBehavior::WheelSelection
                    ) =>
                {
                    let wheel = xrack_runtime::Tumbler::from_node(node);
                    let delta = if request.action == AccessibleAction::Increment {
                        1
                    } else {
                        -1
                    };
                    if let Some(action) = wheel.step(delta).and_then(|index| wheel.select(index)) {
                        self.apply_control(ControlInput {
                            path: target.path,
                            action,
                        });
                    }
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if kind == ItemKind::PageIndicator =>
                {
                    if let Some(index) = xrack_runtime::page_indicator_step(
                        node,
                        request.action == AccessibleAction::Increment,
                    ) {
                        self.apply_control(ControlInput {
                            path: target.path,
                            action: ControlAction::Select(index),
                        });
                    }
                }
                AccessibleAction::Increment | AccessibleAction::Decrement
                    if is_spin_box(kind) && !node.text_read_only() =>
                {
                    self.apply_control(ControlInput {
                        path: target.path,
                        action: ControlAction::Spin(
                            if request.action == AccessibleAction::Increment {
                                SpinAction::Increase
                            } else {
                                SpinAction::Decrease
                            },
                        ),
                    });
                }
                #[cfg(target_os = "ios")]
                AccessibleAction::ScrollUp
                | AccessibleAction::ScrollDown
                | AccessibleAction::ScrollLeft
                | AccessibleAction::ScrollRight
                    if kind == ItemKind::SwipeView =>
                {
                    if let Some(index) = layout.at_path(&target.path).and_then(|item| {
                        accessibility::swipe_scroll_selection(request.action, node, item)
                    }) {
                        let announcement =
                            ios::ScrollAnnouncement::page(target.clone(), node, index);
                        self.apply_control(ControlInput {
                            path: target.path,
                            action: ControlAction::Select(index),
                        });
                        if let Some(state) = &mut self.state {
                            state.ios_scroll_announcement = announcement;
                        }
                    }
                }
                AccessibleAction::ScrollUp
                | AccessibleAction::ScrollDown
                | AccessibleAction::ScrollLeft
                | AccessibleAction::ScrollRight
                | AccessibleAction::SetScrollOffset
                | AccessibleAction::SetValue
                | AccessibleAction::Increment
                | AccessibleAction::Decrement => {
                    if kind == ItemKind::ScrollBar && node.scroll_target().is_none() {
                        if let Some(action) = accessibility::requested_standalone_scroll(
                            request.action,
                            request.data.as_ref(),
                            node,
                        ) {
                            self.adjust_range(RangeInput {
                                path: target.path,
                                action,
                            });
                        }
                        return;
                    }
                    let Some(item) = layout.at_path(&target.path) else {
                        return;
                    };
                    let scale = self
                        .state
                        .as_ref()
                        .map_or(1.0, |state| state.window.scale_factor());
                    let offsets = accessibility::requested_scroll(
                        request.action,
                        request.data.as_ref(),
                        node,
                        item,
                        scale,
                    );
                    let mut moved = false;
                    for (axis, offset) in [Orientation::Horizontal, Orientation::Vertical]
                        .into_iter()
                        .zip(offsets)
                    {
                        if let Some(offset) = offset {
                            moved |= self.input.accessibility_scroll_to(
                                layout,
                                &target.path,
                                axis,
                                offset,
                            );
                        }
                    }
                    if moved {
                        #[cfg(target_os = "ios")]
                        if let Some(announcement) =
                            ios::ScrollAnnouncement::viewport(&target, item, request.action)
                            && let Some(state) = &mut self.state
                        {
                            state.ios_scroll_announcement = Some(announcement);
                            state.projection.follow_ios_list_scroll(
                                request.target_node,
                                request.action,
                                item,
                            );
                        }
                        self.relayout_with_caret(false);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

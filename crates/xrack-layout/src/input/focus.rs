use super::*;

impl Target {
    // Pointer and accessibility actions retain an exact link identity.
    // Editing, selection, and IME sessions belong to the editor itself.
    fn focus_owner(mut self) -> Self {
        if matches!(
            self.source_kind,
            Some(ItemKind::TextEdit | ItemKind::TextArea)
        ) {
            self.text_link = None;
        }
        self
    }
}

impl Interaction {
    pub(super) fn set_focus(&mut self, focus: Option<Target>) {
        self.set_focus_with_reason(focus, xrack_runtime::FocusReason::KeyboardNavigation);
    }

    #[doc(hidden)]
    pub fn clear_focus(&mut self) {
        self.set_focus(None);
    }

    pub(super) fn set_focus_with_reason(
        &mut self,
        focus: Option<Target>,
        reason: xrack_runtime::FocusReason,
    ) {
        let focus = focus.map(Target::focus_owner);
        // Switching input modality on the same control must not reset its
        // selection, draft or popup, or emit a second focus-gained event.
        if self.focused == focus
            && focus.is_some()
            && matches!(
                reason,
                xrack_runtime::FocusReason::PointerClick
                    | xrack_runtime::FocusReason::TabNavigation
                    | xrack_runtime::FocusReason::Accessibility
            )
        {
            self.focus_reason = reason;
        }
        if self.focused != focus {
            self.set_touch_selection_handles(false);
            self.calendar_page_focus = None;
            self.text_selection_scroll = None;
            self.retain_editor_selection();
            self.editor_press = None;
            self.last_editor_click = None;
            self.focus_reason = reason;
            self.cancel_shortcut_sequence();
            self.cancel_delay();
            self.button_hold = None;
            self.history.break_group();
            self.spin_draft = None;
            self.table_edit = None;
            self.last_table_click = None;
            Self::clear_choice(&mut self.choice);
            self.search_query = None;
            self.choice_typeahead = Typeahead::default();
            self.reset_list_typeahead();
            self.list_composition = None;
            self.painted_combo_completion = None;
            self.dismissed_combo_draft = None;
            self.menu = None;
            self.range_keys.clear();
            self.focused = focus;
        }
    }

    pub(super) fn restore_stack_focus(
        &mut self,
        outgoing: &Target,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<Target> {
        let scope = self.active_dialog(layout).unwrap_or_default();
        let (path, view) = (scope.len()..outgoing.path.len()).rev().find_map(|depth| {
            let path = &outgoing.path[..depth];
            let view = scene.interactive_at_path(path)?;
            (view.kind == ItemKind::StackView
                && path.starts_with(scope)
                && layout
                    .at_path(path)
                    .is_some_and(|item| eligible(view, item)))
            .then_some((path, view))
        })?;
        let from = outgoing.path[path.len()];
        let to = view.stack_page_index()?;
        if from == to {
            return None;
        }
        let row = scene.row_key_at(path);
        let key = |page| StackFocusKey {
            path: path.to_vec(),
            row,
            page,
        };
        self.stack_focus.insert(key(from), outgoing.clone());
        if let Some(target) = self.stack_focus.remove(&key(to))
            && valid(&target, scene, layout)
        {
            return Some(target);
        }
        let mut page = path.to_vec();
        page.push(to);
        focus_targets(scene, layout, &page)
            .into_iter()
            .next()
            .or_else(|| Some(Target::from_node(path.to_vec(), view, true, row)))
    }

    pub(super) fn reconcile_dialogs(&mut self, scene: &Node, layout: &LayoutNode) {
        let key = |entry: &DialogFocus| (entry.path.clone(), entry.row_key, entry.modal);
        let previous_top = self.dialogs.last().map(key);
        let previous_modal = self.dialogs.iter().rfind(|entry| entry.modal).map(key);
        let mut focus = self.focused.clone();
        let mut index = 0;
        while index < self.dialogs.len() {
            let dialog = &mut self.dialogs[index];
            if layout.overlay_paths().contains(&dialog.path)
                && scene.row_key_at(&dialog.path) == dialog.row_key
            {
                dialog.modal = is_modal_path(layout, &dialog.path);
                index += 1;
                continue;
            }
            let removed = self.dialogs.remove(index);
            let falls_inside = |target: &Option<Target>| {
                target
                    .as_ref()
                    .is_some_and(|target| target.path.starts_with(&removed.path))
            };
            if falls_inside(&focus) {
                focus = removed.return_focus.clone();
            }
            for dialog in &mut self.dialogs {
                if falls_inside(&dialog.return_focus) {
                    dialog.return_focus = removed.return_focus.clone();
                }
            }
        }
        for path in layout.overlay_paths() {
            if self.dialogs.iter().any(|dialog| dialog.path == *path) {
                continue;
            }
            let modal = is_modal_path(layout, path);
            self.dialogs.push(DialogFocus {
                path: path.clone(),
                row_key: scene.row_key_at(path),
                modal,
                return_focus: focus.clone(),
            });
            if modal
                || self.allows_popup(layout, path)
                    && scene
                        .at_path(path)
                        .is_some_and(|node| node.boolean("focus", true))
            {
                focus = dialog_entry_focus(scene, layout, path);
            }
        }
        if previous_top == self.dialogs.last().map(key)
            && previous_modal == self.dialogs.iter().rfind(|entry| entry.modal).map(key)
            && focus == self.focused
        {
            return;
        }
        let active = self.active_dialog(layout);
        let scope = active.unwrap_or_default();
        let focus = focus
            .filter(|target| target.path.starts_with(scope) && valid(target, scene, layout))
            .or_else(|| active.and_then(|path| dialog_entry_focus(scene, layout, path)));
        self.dismiss_choice();
        self.dismiss_menu();
        self.cancel_press();
        self.cancel_shortcut_sequence();
        self.set_focus_with_reason(focus, xrack_runtime::FocusReason::PopupActivation);
    }
    /// Move focus, returning whether revealing the focused tab requires layout.
    pub fn focus_next(&mut self, scene: &Node, layout: &LayoutNode, reverse: bool) -> bool {
        self.remember_focus_scope(scene, layout);
        self.tooltip.focus_source();
        let scope = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default();
        let boundary = scope.len();
        let within = self
            .focused
            .as_ref()
            .is_some_and(|target| target.path.starts_with(scope) && valid(target, scene, layout));
        let targets = focus_targets_with_reveal(scene, layout, scope, true);
        self.key_pressed = None;
        if within && self.move_text_cell(scene, reverse) {
            return false;
        }
        if targets.is_empty() {
            self.set_focus_with_reason(None, xrack_runtime::FocusReason::TabNavigation);
            return false;
        }
        let current = self.focused.as_ref().and_then(|target| {
            targets
                .iter()
                .position(|entry| entry == target)
                .or_else(|| attached_radio_tab_stop(scene, &target.path, &targets))
                .or_else(|| {
                    let (&index, path) = target.path.split_last()?;
                    let group = scene.at_path(path).filter(|node| {
                        matches!(
                            node.kind,
                            ItemKind::TabWidget | ItemKind::TabBar | ItemKind::RadioGroup
                        )
                    })?;
                    group_item(group, index)?;
                    targets.iter().position(|entry| {
                        entry
                            .path
                            .split_last()
                            .is_some_and(|(_, parent)| parent == path)
                    })
                })
                .or_else(|| {
                    let (view, _) = tree_cell_row(scene, &target.path).or_else(|| {
                        table_cell_row(scene, &target.path).filter(|(table, _)| {
                            scene
                                .at_path(table)
                                .is_some_and(|node| node.boolean("__standard-table", false))
                        })
                    })?;
                    targets.iter().position(|entry| entry.path == view)
                })
        });
        // Keep skipped targets as anchors. A click or focus() may have
        // placed focus on one, and Tab must continue from that position.
        let start = current.unwrap_or(if reverse { 0 } else { targets.len() - 1 });
        let Some(index) = (1..=targets.len())
            .map(|step| {
                let offset = if reverse { targets.len() - step } else { step };
                (start + offset) % targets.len()
            })
            .find(|&i| tab_stop_enabled(scene, &targets[i]))
        else {
            return false;
        };
        let next = self
            .page_focus
            .tab_entry(
                scene,
                layout,
                self.focused.as_ref(),
                &targets[index],
                boundary,
                &targets,
            )
            .unwrap_or_else(|| targets[index].clone());
        let next = self
            .scope_focus
            .entered_scope(
                scene,
                layout,
                self.focused.as_ref(),
                &next,
                boundary,
                true,
                true,
            )
            .map_or(next, |scope| {
                self.scope_focus.choose(scene, layout, scope, reverse, true)
            });
        let revealed = next.path.split_last().is_some_and(|(&index, path)| {
            scene
                .at_path(path)
                .zip(layout.at_path(path))
                .is_some_and(|(group, item)| self.reveal_tab(group, item, path, index))
        });
        let revealed = self.reveal_focus_target(scene, layout, &next) || revealed;
        self.set_focus_with_reason(Some(next), xrack_runtime::FocusReason::TabNavigation);
        self.remember_focus_scope(scene, layout);
        revealed
    }

    /// Resolve the advertised key and optional toolbar in the current focus scope.
    #[doc(hidden)]
    pub fn editor_actions(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        node: &Node,
    ) -> (xrack_runtime::ReturnKey, Option<[bool; 2]>) {
        let key = node.return_key();
        let toolbar = node.keyboard_navigation();
        if !toolbar && key.reverse_navigation().is_none() {
            return (key, None);
        }
        let neighbors = self
            .adjacent_text_fields(scene, layout)
            .map(|field| field.is_some());
        (key.with_neighbors(neighbors), toolbar.then_some(neighbors))
    }

    /// The next editable field in the current popup or window's tab order.
    #[doc(hidden)]
    pub fn next_text_field(&self, scene: &Node, layout: &LayoutNode) -> Option<Target> {
        let [_, next] = self.adjacent_text_fields(scene, layout);
        next
    }

    /// The preceding and following editable fields in the same focus boundary.
    #[doc(hidden)]
    pub fn adjacent_text_fields(&self, scene: &Node, layout: &LayoutNode) -> [Option<Target>; 2] {
        let Some(current) = self.focused.as_ref() else {
            return [None, None];
        };
        let scope = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default();
        let targets = focus_targets_with_reveal(scene, layout, scope, true);
        let Some(index) = targets.iter().position(|target| target == current) else {
            return [None, None];
        };
        let editable = |target: &&Target| {
            tab_stop_enabled(scene, target)
                && target.node_in(scene).is_some_and(|node| {
                    !node.text_read_only()
                        && (is_text_input(node.kind) || combo_editable(node) || spin_editable(node))
                })
        };
        [
            targets[..index].iter().rev().find(editable).cloned(),
            targets[index + 1..].iter().find(editable).cloned(),
        ]
    }

    /// Focusable fields in the active form, in tab order.
    #[doc(hidden)]
    pub fn autofill_targets(&self, scene: &Node, layout: &LayoutNode) -> Vec<Target> {
        if self.menu_open() {
            return Vec::new();
        }
        let scope = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default();
        focus_targets(scene, layout, scope)
            .into_iter()
            .filter(|target| {
                target.node_in(scene).is_some_and(|node| {
                    !node.text_read_only()
                        && (matches!(
                            node.kind.behavior(),
                            xrack_runtime::ControlBehavior::TextEntry
                        ) || combo_editable(node))
                })
            })
            .collect()
    }

    /// Move to the next editor and report whether its scroll position changed.
    #[doc(hidden)]
    pub fn focus_next_text_field(&mut self, scene: &Node, layout: &LayoutNode) -> Option<bool> {
        self.focus_adjacent_text_field(scene, layout, false)
    }

    #[doc(hidden)]
    pub fn focus_adjacent_text_field(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        reverse: bool,
    ) -> Option<bool> {
        let [previous, next] = self.adjacent_text_fields(scene, layout);
        let target = (if reverse { previous } else { next })?;
        self.remember_focus_scope(scene, layout);
        self.dismiss_choice();
        self.tooltip.focus_source();
        let revealed = self.reveal_focus_target(scene, layout, &target);
        self.set_focus_with_reason(Some(target), xrack_runtime::FocusReason::KeyboardNavigation);
        self.remember_focus_scope(scene, layout);
        Some(revealed)
    }

    /// Resolve an accessibility action through the current modal and layout scope.
    pub fn accessibility_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        path: &[usize],
    ) -> Option<Target> {
        if self
            .active_dialog(layout)
            .is_some_and(|scope| !path.starts_with(scope))
        {
            return None;
        }
        let node = scene.interactive_at_path(path)?;
        let item = layout.at_path(path)?;
        let scrollable = scroll_target_visible(item)
            && [Orientation::Horizontal, Orientation::Vertical]
                .into_iter()
                .any(|axis| {
                    item.scroll_on(axis)
                        .is_some_and(|scroll| scroll.max_offset > 0.0)
                });
        if !eligible(node, item) && !scrollable {
            return None;
        }
        Some(Target::from_node(
            path.to_vec(),
            node,
            focusable(node),
            scene.row_key_at(path),
        ))
    }

    /// Return an active vertical viewport that can accept a refresh request.
    #[doc(hidden)]
    pub fn refresh_viewport(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        path: &[usize],
    ) -> Option<ViewportHandle> {
        if self.menu_open() || self.choice_open() || !self.allows_popup(layout, path) {
            return None;
        }
        let item = layout
            .at_path(path)
            .filter(|item| scroll_target_visible(item))?;
        item.scroll_on(Orientation::Vertical)?;
        let node = scene
            .interactive_at_path(path)
            .filter(|node| node.can_pull_to_refresh())?;
        node.viewport_handle()
    }

    pub(crate) fn focus_reason(&self) -> xrack_runtime::FocusReason {
        self.focus_reason
    }

    pub(crate) fn focus_entries(
        &self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Vec<crate::focus_observers::FocusEntry> {
        let Some(focus) = self
            .focused
            .as_ref()
            .filter(|target| valid(target, scene, layout))
        else {
            return Vec::new();
        };
        let boundary = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default();
        if !focus.path.starts_with(boundary) {
            return Vec::new();
        }
        (boundary.len()..=focus.path.len())
            .filter_map(|depth| {
                let path = &focus.path[..depth];
                let node = scene.at_path(path)?;
                Some(crate::focus_observers::FocusEntry {
                    focus: node.focus_target()?.clone(),
                    direct: depth == focus.path.len(),
                    target: Target::from_node(path.to_vec(), node, true, scene.row_key_at(path)),
                })
            })
            .collect()
    }

    pub fn remember_focus_scope(&mut self, scene: &Node, layout: &LayoutNode) {
        let Some(focus) = self.focused.as_ref() else {
            return;
        };
        let Some(item) = valid_item(focus, scene, layout) else {
            return;
        };
        self.scope_focus.remember(scene, layout, focus);
        self.page_focus.remember(scene, item.node, focus);
    }

    pub(crate) fn game_keys_allowed(&self) -> bool {
        self.editor.is_none() && !self.menu_open() && !self.choice_open()
    }

    pub fn key_route(&self, scene: &Node, layout: &LayoutNode) -> Option<crate::KeyRoute> {
        if self.menu_open() || self.text_composition_active() {
            return None;
        }
        let focus = self
            .focused
            .as_ref()
            .filter(|target| valid(target, scene, layout))?;
        let boundary = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default();
        if !focus.path.starts_with(boundary) {
            return None;
        }
        let game_keys_allowed = self.game_keys_allowed();
        let scopes = (boundary.len()..=focus.path.len())
            .filter_map(|depth| {
                let path = &focus.path[..depth];
                let node = scene.at_path(path)?;
                if node.kind == ItemKind::CustomItem && path == focus.path {
                    return Some(focus.clone());
                }
                if !matches!(item_paint(node), ItemPaint::FocusScope) {
                    return None;
                }
                let game = game_keys_allowed
                    && node
                        .focus_handle()
                        .is_some_and(|handle| handle.has_active_game_actions());
                if node.key_handlers() == 0 && !game {
                    return None;
                }
                crate::focus_scope::target_at(scene, layout, path)
            })
            .collect();
        crate::KeyRoute::new(focus.clone(), scopes, game_keys_allowed)
    }

    pub fn discard_range_key(&mut self, key: SliderKey) {
        self.range_keys.remove(&key);
    }

    /// A focus request uses the same scene eligibility and modal gate as native input.
    pub fn focus_target(&mut self, scene: &Node, layout: &LayoutNode, target: Target) {
        self.focus_target_with_reason(
            scene,
            layout,
            target,
            xrack_runtime::FocusReason::Accessibility,
        );
    }

    #[doc(hidden)]
    pub fn focus_text_from_touch(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
    ) -> bool {
        self.focus_target_with_reason(
            scene,
            layout,
            target.clone(),
            xrack_runtime::FocusReason::PointerClick,
        );
        self.focused.as_ref() == Some(&target.focus_owner())
    }

    pub(super) fn focus_target_with_reason(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        reason: xrack_runtime::FocusReason,
    ) -> bool {
        let reveal = reason == xrack_runtime::FocusReason::Programmatic;
        let target = if target
            .node_in(scene)
            .is_some_and(|node| node.kind == ItemKind::RadioGroup)
        {
            let Some(target) = radio_group_focus(scene, layout, &target.path, reveal) else {
                return false;
            };
            target
        } else {
            target
        };
        if !focus_reachable(&target, scene, layout, reveal)
            || self
                .active_dialog(layout)
                .is_some_and(|modal| !target.path.starts_with(modal))
        {
            return false;
        }
        self.remember_focus_scope(scene, layout);
        let target = self
            .scope_focus
            .choose_with_reveal(scene, layout, target, false, false, reveal);
        let scrolled = reveal && self.reveal_focus_target(scene, layout, &target);
        self.tooltip.focus_source();
        self.set_focus_with_reason(Some(target), reason);
        self.remember_focus_scope(scene, layout);
        scrolled
    }

    /// Reveal the active editor before reconciling focus after a viewport change.
    #[doc(hidden)]
    pub fn reveal_focused_editor(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let Some(target) = self.focused_editor_in(scene, layout).cloned() else {
            return false;
        };
        self.reveal_focus_target(scene, layout, &target)
    }

    /// Reveal a multiline insertion caret through the editor's enclosing viewports.
    #[doc(hidden)]
    pub fn reveal_focused_editor_caret(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        caret: Rect,
    ) -> bool {
        let Some(target) = self.focused_editor_in(scene, layout).cloned() else {
            return false;
        };
        self.reveal_focus_in_viewports(scene, layout, &target.path, caret)
    }

    #[doc(hidden)]
    pub fn keyboard_avoidance(&self) -> Option<(&[usize], f32)> {
        self.keyboard_avoidance
            .as_ref()
            .map(|(path, shift)| (path.as_slice(), *shift))
    }
}

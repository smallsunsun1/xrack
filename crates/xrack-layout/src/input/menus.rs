use super::*;

impl Interaction {
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    #[doc(hidden)]
    pub fn set_touch_selection_handles(&mut self, visible: bool) {
        self.finish_touch_selection_scroll();
        self.touch_selection_handles = self
            .focused
            .clone()
            .filter(|_| visible && !self.editor_window_inactive && !self.text_composition_active());
    }

    #[doc(hidden)]
    pub fn touch_selection_target(&self) -> Option<&Target> {
        self.touch_selection_handles.as_ref().filter(|target| {
            self.focused.as_ref() == Some(*target)
                && !self.editor_window_inactive
                && !self.text_composition_active()
        })
    }

    /// Publish the handle gesture for hosts that drive the renderer directly.
    #[doc(hidden)]
    pub fn begin_touch_editor_drag(&mut self, selecting: bool) {
        self.touch_drag_selecting = self.touch_selection_target().map(|_| selecting);
    }

    #[doc(hidden)]
    pub fn touch_editor_drag_selecting(&self) -> Option<bool> {
        self.touch_selection_target()?;
        self.touch_drag_selecting
    }

    pub fn dismiss_menu(&mut self) {
        if self.menu.take().is_some() {
            self.cancel_shortcut_sequence();
        }
    }

    pub fn close_menu(&mut self, scene: &Node, layout: &LayoutNode) {
        self.dismiss_menu();
        if let Some(point) = self.pointer {
            self.pointer_move(scene, layout, point);
        }
    }

    pub fn menu_panels<'a>(&'a self, scene: &'a Node, layout: &LayoutNode) -> Vec<MenuPanel<'a>> {
        self.menu
            .as_ref()
            .filter(|menu| self.menu_is_current(menu, scene, layout))
            .map_or_else(Vec::new, |menu| menu.panels(scene, layout))
    }

    pub fn menu_trigger(&self) -> Option<&Target> {
        self.menu.as_ref().map(|popup| &popup.trigger)
    }

    pub fn accessibility_menu_entry(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        trigger: &Target,
        entry: &MenuEntry,
        activate: bool,
    ) -> Option<ControlInput> {
        if !self.reconcile_text_menu(scene, layout) {
            return None;
        }
        let path = self
            .menu
            .as_mut()?
            .accessibility_entry(scene, layout, trigger, entry, activate)?;
        self.finish_menu_action(scene, layout, path)
    }

    pub fn menu_header_open(&self, path: &[usize]) -> bool {
        self.menu.as_ref().and_then(MenuPopup::bar_header) == Some(path)
    }

    pub fn accessibility_close_menu(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        trigger: &Target,
        path: &[usize],
        session: u64,
    ) {
        if self
            .menu
            .as_mut()
            .and_then(|popup| popup.accessibility_close(scene, layout, trigger, path, session))
            == Some(true)
        {
            self.close_menu(scene, layout);
        }
    }

    /// Scroll a displayed menu panel without activating a command.
    #[doc(hidden)]
    pub fn accessibility_menu_page(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        trigger: &Target,
        path: &[usize],
        session: u64,
        backward: bool,
    ) -> bool {
        self.reconcile_text_menu(scene, layout)
            && self.menu.as_mut().is_some_and(|popup| {
                popup.accessibility_page(scene, layout, trigger, path, session, backward)
            })
    }

    pub fn menu_shortcut(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: MenuShortcut,
    ) -> Option<ControlInput> {
        if self.shortcuts_blocked() {
            return None;
        }
        if let Some(menu) = self.menu.as_ref().filter(|menu| menu.text.is_some()) {
            return self
                .menu_is_current(menu, scene, layout)
                .then(|| menu.text_shortcut(key))
                .flatten();
        }
        let scope = self.shortcut_scope(layout);
        shortcut::single_action(
            shortcut::bindings(
                scene,
                layout,
                scope,
                self.menu.as_ref(),
                self.focused.as_ref(),
            ),
            key,
        )
    }

    pub fn shortcut_press(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: MenuShortcut,
        repeat: bool,
        now: Instant,
    ) -> ShortcutOutcome {
        let mut pending = self.pending_shortcut.take();
        if key.is_escape() && (self.menu_open() || self.choice_open()) {
            return ShortcutOutcome::Unmatched;
        }
        if self.menu.as_ref().is_some_and(|menu| menu.text.is_some()) {
            if repeat || !self.reconcile_text_menu(scene, layout) {
                return ShortcutOutcome::Consumed;
            }
            return self
                .menu
                .as_ref()
                .and_then(|menu| menu.text_shortcut(key))
                .map_or(ShortcutOutcome::Consumed, ShortcutOutcome::Activate);
        }
        if self.shortcuts_blocked() {
            return ShortcutOutcome::Unmatched;
        }
        let scope = self.shortcut_scope(layout);
        let bindings = shortcut::bindings(
            scene,
            layout,
            scope,
            self.menu.as_ref(),
            self.focused.as_ref(),
        );
        let outcome = shortcut::press(&mut pending, bindings, scope, key, repeat, now);
        self.pending_shortcut = pending;
        outcome
    }

    pub fn cancel_shortcut_sequence(&mut self) {
        self.pending_shortcut = None;
    }

    pub(super) fn shortcuts_blocked(&self) -> bool {
        self.choice_open() || self.text_composition_active()
    }

    pub(super) fn shortcut_scope<'a>(&'a self, layout: &'a LayoutNode) -> &'a [usize] {
        self.focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default()
    }

    pub fn open_menu_bar(&mut self, scene: &Node, layout: &LayoutNode, target: Target) -> bool {
        self.open_menu_bar_with_touch(scene, layout, target, false)
    }

    #[doc(hidden)]
    pub fn open_menu_bar_with_touch(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        touch: bool,
    ) -> bool {
        let Some((_, parent)) = target.path.split_last() else {
            return false;
        };
        let scope = self.active_dialog(layout).unwrap_or_default();
        if !target.path.starts_with(scope)
            || !scene
                .at_path(parent)
                .is_some_and(|bar| menu_role(bar) == Some(MenuRole::Bar))
            || !scene
                .at_path(&target.path)
                .is_some_and(|node| menu_role(node) == Some(MenuRole::Menu))
        {
            return false;
        }
        let Some(popup) = MenuPopup::open(
            target.clone(),
            target.path.clone(),
            None,
            scene,
            layout,
            None,
            touch,
        ) else {
            return false;
        };
        self.dismiss_choice();
        self.set_focus(Some(target));
        self.cancel_shortcut_sequence();
        self.set_split_hover(None);
        self.menu = Some(popup);
        true
    }

    pub fn open_context_menu(&mut self, scene: &Node, layout: &LayoutNode, keyboard: bool) -> bool {
        let target = if keyboard {
            self.focused.clone()
        } else {
            self.pointer.and_then(|point| {
                self.target_at_for(
                    scene,
                    layout,
                    point,
                    HitPurpose::Button(xrack_runtime::PointerButton::Secondary),
                )
            })
        };
        let Some(target) = target else {
            return false;
        };
        self.open_context_menu_at(
            scene,
            layout,
            target,
            if keyboard { None } else { self.pointer },
            false,
        )
    }

    #[doc(hidden)]
    pub fn touch_context_menu_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<Target> {
        if self.menu_open() || self.choice_open() {
            return None;
        }
        let hit = self.target_at(scene, layout, point)?;
        let scope = self.active_dialog(layout).unwrap_or_default();
        let (path, area, _) = context_menu_area(scene, &hit.path, scope)?;
        Some(Target::from_node(
            path.to_vec(),
            area,
            true,
            scene.row_key_at(path),
        ))
    }

    #[doc(hidden)]
    pub fn open_touch_context_menu(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        point: Point,
    ) -> bool {
        self.touch_context_menu_target(scene, layout, point)
            .as_ref()
            == Some(&target)
            && self.open_context_menu_at(scene, layout, target, Some(point), true)
    }

    #[doc(hidden)]
    pub fn touch_text_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<Target> {
        if self.menu_open() {
            return None;
        }
        let target = self.target_at_for(
            scene,
            layout,
            point,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary),
        )?;
        let node = self.context_editor(scene, layout, &target)?;
        if !target.focusable || !(self.is_text_editor(node, &target) || spin_editable(node)) {
            return None;
        }
        if is_spin_box(node.kind) {
            let item = layout.at_path(&target.path)?;
            let point = item.map_from_window(point)?;
            if !SpinGeometry::for_layout(item, node).text.contains(point) {
                return None;
            }
        }
        if self.focused.as_ref() == Some(&target)
            && self.editor.as_ref().is_some_and(TextEdit::is_composing)
        {
            return None;
        }
        Some(target)
    }

    #[doc(hidden)]
    pub fn open_touch_text_menu(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        point: Point,
    ) -> bool {
        self.open_context_menu_at(scene, layout, target, Some(point), true)
    }

    #[doc(hidden)]
    pub fn take_native_text_menu(&mut self) -> Option<NativeTextMenu> {
        self.menu
            .take_if(|menu| menu.touch && menu.text.is_some())
            .map(NativeTextMenu)
    }

    #[doc(hidden)]
    pub fn native_text_menu_is_current(
        &self,
        menu: &NativeTextMenu,
        scene: &Node,
        layout: &LayoutNode,
    ) -> bool {
        self.menu.is_none() && self.menu_is_current(&menu.0, scene, layout)
    }

    #[doc(hidden)]
    pub fn native_text_menu_input(
        &self,
        menu: NativeTextMenu,
        scene: &Node,
        layout: &LayoutNode,
        entry: usize,
    ) -> Option<ControlInput> {
        if !self.native_text_menu_is_current(&menu, scene, layout)
            || !menu.entries().any(|(index, _)| index == entry)
        {
            return None;
        }
        let mut path = menu.0.trigger.path.clone();
        path.push(entry);
        menu.0.input(path)
    }

    fn open_context_menu_at(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        target: Target,
        point: Option<Point>,
        touch: bool,
    ) -> bool {
        let scope = self.active_dialog(layout).unwrap_or_default();
        if !target.path.starts_with(scope) {
            return false;
        }
        let context = context_menu_area(scene, &target.path, scope);
        let keyboard = point.is_none();
        let point = if let Some(point) = point {
            point
        } else {
            let Some(item) = layout.at_path(&target.path) else {
                return false;
            };
            let direction = context
                .and_then(|(path, area, index)| {
                    area.child_at(index)
                        .and_then(Node::layout_direction)
                        .or_else(|| layout.at_path(path).map(|area| area.layout_direction))
                })
                .unwrap_or(item.layout_direction);
            let anchor = item.visible_window_bounds(item.bounds);
            Point {
                x: anchor.x
                    + if direction == LayoutDirection::RightToLeft {
                        anchor.width
                    } else {
                        0.0
                    },
                y: anchor.y + anchor.height,
            }
        };
        let popup = if let Some((path, area, index)) = context {
            let trigger = Target::from_node(path.to_vec(), area, true, scene.row_key_at(path));
            let mut path = path.to_vec();
            path.push(index);
            MenuPopup::open(trigger, path, Some(point), scene, layout, None, touch)
        } else {
            let Some(node) = self.context_editor(scene, layout, &target) else {
                return false;
            };
            if self.focused.as_ref() == Some(&target)
                && self.editor.as_ref().is_some_and(TextEdit::is_composing)
            {
                return false;
            }
            if !keyboard {
                self.set_focus_with_reason(
                    Some(target.clone()),
                    xrack_runtime::FocusReason::PointerClick,
                );
            }
            self.sync_editor(scene);
            self.break_text_edit_group();
            let value = self.editor_value(node);
            let Some(editor) = &self.editor else {
                return false;
            };
            let selection = editor.selection_state(&value);
            let commands = self.text_command_availability(
                scene,
                &target,
                node,
                &value,
                !selection.collapsed(),
            );
            let menu = TextMenu::new(node, value.into_owned(), selection, commands);
            MenuPopup::open(
                target.clone(),
                target.path,
                Some(point),
                scene,
                layout,
                Some(menu),
                touch,
            )
        };
        let Some(popup) = popup else {
            return false;
        };
        self.dismiss_choice();
        self.cancel_press();
        self.cancel_shortcut_sequence();
        self.set_split_hover(None);
        self.menu = Some(popup);
        true
    }

    pub fn supports_context_menu(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> bool {
        let scope = self.active_dialog(layout).unwrap_or_default();
        target.path.starts_with(scope)
            && (context_menu_area(scene, &target.path, scope).is_some()
                || self.context_editor(scene, layout, target).is_some())
    }

    fn context_editor<'a>(
        &self,
        scene: &'a Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<&'a Node> {
        scene.interactive_at_path(&target.path).filter(|node| {
            node.boolean("context-menu-enabled", true)
                && (self.is_text_editor(node, target) || spin_editable(node))
                && self.spin_draft.as_ref().is_none_or(|draft| {
                    self.focused.as_ref() != Some(target) || draft.mode.is_current(node)
                })
                && self.table_edit.as_ref().is_none_or(|draft| {
                    &draft.target != target || node.text("text").unwrap_or("") == draft.original
                })
                && valid(target, scene, layout)
        })
    }

    fn editor_history(&self, scene: &Node, target: &Target, node: &Node) -> Option<&TextHistory> {
        if is_spin_box(node.kind) {
            self.spin_draft.as_ref().map(|draft| &draft.history)
        } else if let Some(draft) = self
            .table_edit
            .as_ref()
            .filter(|draft| &draft.target == target)
        {
            Some(&draft.history)
        } else {
            self.history.get(&EditorKey::new(scene, target))
        }
    }

    #[doc(hidden)]
    pub fn text_command_availability(
        &self,
        scene: &Node,
        target: &Target,
        node: &Node,
        value: &str,
        selected: bool,
    ) -> TextCommandAvailability {
        if self.editor.as_ref().is_some_and(TextEdit::is_composing) {
            return TextCommandAvailability::default();
        }
        let writable = !node.text_read_only();
        let copy = selected && !node.is_password();
        let (undo, redo) = self
            .editor_history(scene, target, node)
            .filter(|_| writable)
            .map_or((false, false), |history| {
                history.availability(value, node.editable_styled_text())
            });
        TextCommandAvailability {
            undo,
            redo,
            copy,
            cut: copy && writable,
        }
    }

    fn menu_is_current(&self, menu: &MenuPopup, scene: &Node, layout: &LayoutNode) -> bool {
        if !menu
            .trigger
            .path
            .starts_with(self.active_dialog(layout).unwrap_or_default())
        {
            return false;
        }
        let Some(text) = &menu.text else {
            return true;
        };
        self.focused.as_ref() == Some(&menu.trigger)
            && menu.trigger.text_node_in(scene).is_some()
            && self
                .context_editor(scene, layout, &menu.trigger)
                .is_some_and(|node| {
                    let value = self.editor_value(node);
                    text.kind == node.kind
                        && text.password == node.is_password()
                        && text.writable == !node.text_read_only()
                        && text.value == value
                        && self.editor.as_ref().is_some_and(|editor| {
                            !editor.is_composing()
                                && editor.selection_state(&value) == text.selection
                        })
                        && text.commands
                            == self.text_command_availability(
                                scene,
                                &menu.trigger,
                                node,
                                &value,
                                !text.selection.collapsed(),
                            )
                })
    }

    pub fn reconcile_text_menu(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let current = self
            .menu
            .as_ref()
            .is_none_or(|menu| self.menu_is_current(menu, scene, layout));
        if !current {
            self.close_menu(scene, layout);
        }
        current
    }

    pub fn pointer_context_menu_changes_focus(&self, scene: &Node, layout: &LayoutNode) -> bool {
        self.pointer
            .and_then(|point| {
                self.target_at_for(
                    scene,
                    layout,
                    point,
                    HitPurpose::Button(xrack_runtime::PointerButton::Secondary),
                )
            })
            .is_some_and(|target| {
                let scope = self.active_dialog(layout).unwrap_or_default();
                self.focused.as_ref() != Some(&target)
                    && target.path.starts_with(scope)
                    && context_menu_area(scene, &target.path, scope).is_none()
                    && self.context_editor(scene, layout, &target).is_some()
            })
    }

    fn finish_menu_action(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        path: Vec<usize>,
    ) -> Option<ControlInput> {
        let action = self.menu.as_ref()?.input(path)?;
        self.close_menu(scene, layout);
        Some(action)
    }

    pub fn menu_press(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        if !self.menu_open() {
            return false;
        }
        if !self.reconcile_text_menu(scene, layout) {
            return true;
        }
        let touch = self.menu.as_ref().is_some_and(|menu| menu.touch);
        self.cancel_press();
        if let Some(point) = self.pointer {
            if self
                .menu
                .as_mut()
                .is_some_and(|menu| menu.press(scene, layout, point))
            {
                return true;
            }
            if let Some(header) = self.target_at(scene, layout, point)
                && !self.menu_header_open(&header.path)
                && self.open_menu_bar_with_touch(scene, layout, header, touch)
            {
                return true;
            }
        }
        self.close_menu(scene, layout);
        true
    }

    pub fn menu_release(&mut self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        if !self.reconcile_text_menu(scene, layout) {
            return None;
        }
        let path = self.menu.as_mut()?.release(scene, layout, self.pointer?)?;
        self.finish_menu_action(scene, layout, path)
    }

    pub fn menu_scroll(&mut self, scene: &Node, layout: &LayoutNode, rows: isize) -> bool {
        let Some(popup) = &mut self.menu else {
            return false;
        };
        popup.scroll(scene, layout, self.pointer, rows);
        true
    }

    pub fn menu_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: MenuKey,
    ) -> Option<ControlInput> {
        if !self.reconcile_text_menu(scene, layout) {
            return None;
        }
        let Some(popup) = self.menu.as_mut() else {
            let target = self.focused.clone()?;
            let node = scene.at_path(&target.path)?;
            match menu_item(node)?.header_key(key)? {
                MenuHeaderAction::Open => {
                    self.open_menu_bar(scene, layout, target);
                }
                MenuHeaderAction::FocusSibling => {
                    if let Some(next) = sibling_menu(scene, layout, &target, key) {
                        self.set_focus(Some(next));
                    }
                }
            }
            return None;
        };
        if key == MenuKey::Escape && popup.at_root() {
            self.close_menu(scene, layout);
            return None;
        }
        if key == popup.forward_key(scene, layout) && popup.enter_submenu(scene, layout) {
            return None;
        }
        if matches!(key, MenuKey::Left | MenuKey::Right)
            && popup.at_root()
            && popup.bar_header().is_some()
            && let Some(next) = sibling_menu(scene, layout, &popup.trigger, key)
        {
            let touch = popup.touch;
            self.open_menu_bar_with_touch(scene, layout, next, touch);
            return None;
        }
        let path = popup.key(scene, layout, key)?;
        self.finish_menu_action(scene, layout, path)
    }
}

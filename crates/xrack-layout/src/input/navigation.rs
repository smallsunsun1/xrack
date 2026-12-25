use super::*;
use xrack_runtime::ControlBehavior as B;

impl Interaction {
    pub fn slider_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: SliderKey,
        pressed: bool,
    ) -> Option<RangeInput> {
        if !pressed {
            let target = self.range_keys.remove(&key)?;
            if self.focused.as_ref() != Some(&target) {
                return None;
            }
            slider_target(&target, scene, layout)?;
            return Some(RangeInput {
                path: target.path,
                action: RangeAction::Release,
            });
        }
        let target = self.focused.as_ref()?;
        if !valid(target, scene, layout) {
            return None;
        }
        let (path, node) = slider_target(target, scene, layout).or_else(|| {
            let node = scene.at_path(&target.path)?;
            (node.kind == ItemKind::CustomItem).then_some((target.path.as_slice(), node))
        })?;
        let placed = ItemRef {
            node,
            layout: layout.at_path(path)?,
        };
        let ItemAction::Range(action) = placed.event(ItemEvent::Navigate(key))? else {
            return None;
        };
        if node.kind != ItemKind::CustomItem {
            self.range_keys.entry(key).or_insert_with(|| target.clone());
        }
        Some(RangeInput {
            path: target.path.clone(),
            action,
        })
    }

    /// Resolve a close affordance against the current scene and clipped header.
    /// Capture the offered tab and model revision for a native close button.
    pub fn accessibility_tab_close_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        path: &[usize],
    ) -> Option<Target> {
        let mut target = self.accessibility_target(scene, layout, path)?;
        target.tab_close = Some(tab_close_identity(scene, path)?);
        self.tab_close_action(scene, layout, &target)?;
        Some(target)
    }

    pub fn tab_close_action(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<ControlInput> {
        if !valid(target, scene, layout)
            || self.menu_open()
            || self.choice_open()
            || self
                .active_dialog(layout)
                .is_some_and(|scope| !target.path.starts_with(scope))
        {
            return None;
        }
        let (&index, parent) = target.path.split_last()?;
        let item = layout.at_path(&target.path)?;
        let rect = item.clip_rect(item.tab_close?);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let request = scene.at_path(parent)?.tab_close(index)?;
        if let Some((captured, value)) = &target.tab_close
            && (*captured != request
                || value != scene.at_path(&target.path)?.text("value").unwrap_or(""))
        {
            return None;
        }
        Some(ControlInput {
            path: parent.to_vec(),
            action: ControlAction::CloseTab(request),
        })
    }

    pub fn focused_tab_close(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        self.tab_close_action(scene, layout, self.focused.as_ref()?)
    }

    pub fn tab_close_hovered(&self, path: &[usize]) -> bool {
        self.hovered
            .as_ref()
            .is_some_and(|target| target.tab_close.is_some() && target.path == path)
    }

    pub fn select_group_option(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<ControlInput> {
        if target.tab_close.is_some() {
            return self.tab_close_action(scene, layout, target);
        }
        if !valid(target, scene, layout) {
            return None;
        }
        if attached_radio(scene, &target.path).is_some()
            && scene.at_path(&target.path)?.kind == ItemKind::RadioButton
        {
            return Some(ControlInput {
                path: target.path.clone(),
                action: ControlAction::ActivateRadioOption,
            });
        }
        if let Some((view, slot)) =
            table_cell_row(scene, &target.path).or_else(|| tree_cell_row(scene, &target.path))
        {
            if scene.at_path(&target.path)?.boolean("table-editor", false) {
                return None;
            }
            let index = scene.at_path(view)?.list?.first_row.checked_add(slot)?;
            return Some(ControlInput {
                path: view.to_vec(),
                action: ControlAction::Select(index),
            });
        }
        let (&index, path) = target.path.split_last()?;
        let action = if let Some(row) = list_row(scene, target) {
            ControlAction::Select(row.index)
        } else {
            let group = scene.at_path(path)?;
            group_item(group, index)?;
            if (group.kind.behavior() == B::TabGroup) && group_index(group) == Some(index) {
                ControlAction::ReselectTab(index)
            } else {
                ControlAction::Select(index)
            }
        };
        Some(ControlInput {
            path: path.to_vec(),
            action,
        })
    }

    pub fn tree_pointer_action(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<ControlInput> {
        let point = self.pointer?;
        let node = scene.at_path(&target.path)?;
        let item = layout.at_path(&target.path)?;
        if !self.hovered_tree_indicator || !tree_indicator_hit(node, item, point) {
            return None;
        }
        self.tree_row_expansion(scene, layout, target, !node.boolean("tree-expanded", false))
    }

    #[doc(hidden)]
    pub fn tree_row_expansion(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        expanded: bool,
    ) -> Option<ControlInput> {
        if !valid(target, scene, layout) {
            return None;
        }
        let (&slot, path) = target.path.split_last()?;
        let node = scene.at_path(path)?;
        let index = node.list?.first_row.checked_add(slot)?;
        let tree = node.tree.as_ref()?;
        if tree.is_filtering() {
            return None;
        }
        let item = tree.rows().get(index)?;
        (item.has_children
            && item.expanded != expanded
            && node.children.get(slot)?.row_key == Some(item.row))
        .then_some(ControlInput {
            path: path.to_vec(),
            action: ControlAction::Tree(TreeAction::SetExpanded {
                key: item.key,
                row: item.row,
                expanded,
            }),
        })
    }

    pub fn tree_has_focus(&self, scene: &Node, layout: &LayoutNode) -> bool {
        self.focused_tree(scene, layout).is_some()
    }

    pub(super) fn focused_tree<'a>(
        &'a self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<&'a [usize]> {
        let target = self.focused.as_ref()?;
        if self.table_edit.is_some()
            || !valid(target, scene, layout)
            || scene.at_path(&target.path)?.boolean("table-editor", false)
        {
            return None;
        }
        let path =
            tree_cell_row(scene, &target.path).map_or(target.path.as_slice(), |(path, _)| path);
        (scene.at_path(path)?.kind == ItemKind::TreeView).then_some(path)
    }

    pub fn tree_toggle(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let path = self.focused_tree(scene, layout)?;
        let item = ItemRef {
            node: scene.at_path(path)?,
            layout: layout.at_path(path)?,
        };
        let ItemAction::Control(action) = item.event(ItemEvent::Activate)? else {
            return None;
        };
        Some(ControlInput {
            path: path.to_vec(),
            action,
        })
    }

    /// Explicit expand/collapse never toggles an already matching branch.
    pub fn tree_expansion_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        expand: bool,
    ) -> Option<ControlInput> {
        if self.editor.is_some()
            || self.menu_open()
            || self.choice_open()
            || self.text_composition_active()
        {
            return None;
        }
        let mut change = self.tree_toggle(scene, layout)?;
        let ControlAction::Tree(TreeAction::SetExpanded { expanded, .. }) = &mut change.action
        else {
            return None;
        };
        // The runtime rejects an unchanged state. Keep the shortcut consumed
        // even then, so a second '+' cannot leak into list type-ahead.
        *expanded = expand;
        Some(change)
    }

    pub fn tree_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        if !matches!(key, NavigationKey::Left | NavigationKey::Right) {
            return None;
        }
        let path = self.focused_tree(scene, layout)?.to_vec();
        let node = scene.at_path(&path)?;
        let view = layout.at_path(&path)?;
        let item = ItemRef { node, layout: view };
        let ItemAction::Control(action) = item.event(ItemEvent::Navigate(key))? else {
            return None;
        };
        if let ControlAction::Select(next) = action {
            self.reveal_row(&path, node, view, next);
            self.set_focus(Some(Target::from_node(
                path.clone(),
                node,
                true,
                scene.row_key_at(&path),
            )));
        }
        Some(ControlInput { path, action })
    }

    pub fn tree_key_with_selection(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
        operation: RowSelection,
    ) -> Option<ControlInput> {
        Some(
            self.tree_key(scene, layout, key)?
                .with_row_selection(scene, operation),
        )
    }

    pub fn select_group_option_with_selection(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        operation: RowSelection,
    ) -> Option<ControlInput> {
        let mut input = self.select_group_option(scene, layout, target)?;
        let node = scene.at_path(&input.path)?;
        let ControlAction::Select(row) = input.action else {
            return Some(input);
        };
        if let Some(selection) = &node.table_selection {
            if self.pointer.is_some_and(|point| {
                layout.at_path(&input.path).is_some_and(|item| {
                    item.table
                        .as_ref()
                        .zip(item.map_from_window(point))
                        .is_some_and(|(table, point)| table.row_header.contains(point))
                })
            }) && let Some(action) =
                self.table_row_header_selection(scene, layout, target, operation)
            {
                return Some(action);
            }
            let column = if table_cell_row(scene, &target.path).is_some() {
                target.path.last().copied()
            } else {
                self.hovered_body_column
            };
            let action = match selection.target() {
                SelectionTarget::Rows => TableSelectionAction::Row {
                    index: row,
                    operation,
                },
                SelectionTarget::Cells => TableSelectionAction::Cell {
                    row,
                    column: column?,
                    operation,
                },
                SelectionTarget::Columns => TableSelectionAction::Column {
                    column: column?,
                    operation,
                },
            };
            input.action = ControlAction::TableSelection(action);
        } else if let Some(action) = tree_row_action(node, row, operation) {
            input.action = action;
        }
        Some(input)
    }

    pub fn list_item_delegate_selection(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<ControlInput> {
        if !valid(target, scene, layout) {
            return None;
        }
        target.row_key?;
        let (path, slot) = list_item_delegate_row(scene, &target.path)?;
        let view = scene.interactive_at_path(path)?;
        let row = view.list?.first_row.checked_add(slot)?;
        (view.table_selection.is_some() || view.int("current-index") != Some(row as i64)).then_some(
            ControlInput {
                path: path.to_vec(),
                action: ControlAction::Select(row),
            },
        )
    }

    pub fn current_item_delegate(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        view: &Target,
    ) -> Option<Target> {
        let node = scene.at_path(&view.path)?;
        if !matches!(node.kind, ItemKind::ListView | ItemKind::GridView) {
            return None;
        }
        let slot = current_list_slot(node)?;
        self.item_delegate_at_slot(scene, layout, &view.path, slot)
    }

    pub fn resolve_item_delegate(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        view: &[usize],
        row: RowKey,
    ) -> Option<Target> {
        let node = scene.at_path(view)?;
        let slot = node
            .children
            .iter()
            .position(|candidate| candidate.routing_row_key() == Some(row))?;
        self.item_delegate_at_slot(scene, layout, view, slot)
    }

    fn item_delegate_at_slot(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        view: &[usize],
        slot: usize,
    ) -> Option<Target> {
        let mut path = view.to_vec();
        path.extend([slot, 0]);
        list_item_delegate_row(scene, &path)?;
        self.accessibility_target(scene, layout, &path)
    }

    pub fn list_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        let target = self.focused.as_ref()?;
        let cell_view = table_cell_row(scene, &target.path)
            .or_else(|| tree_cell_row(scene, &target.path))
            .or_else(|| list_item_delegate_row(scene, &target.path))
            .map(|(view, _)| view);
        let focused_cell = cell_view.is_some();
        let path = cell_view.unwrap_or(&target.path);
        let node = scene.at_path(path)?;
        let layout = layout.at_path(path)?;
        let item = ItemRef { node, layout };
        let ItemAction::Control(ControlAction::Select(index)) =
            item.event(ItemEvent::NavigateRow(key))?
        else {
            return None;
        };
        let action = ControlInput {
            path: path.to_vec(),
            action: ControlAction::Select(index),
        };
        self.reset_list_typeahead();
        self.reveal_row(&action.path, node, layout, index);
        if focused_cell {
            self.set_focus(Some(Target::from_node(
                action.path.clone(),
                node,
                true,
                scene.row_key_at(&action.path),
            )));
        }
        Some(action)
    }

    /// An outer `Some` consumes the shortcut even at the first or last movable tab.
    pub fn tab_move_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<Option<ControlInput>> {
        self.tab_move_target(scene, layout, self.focused.as_ref()?, key)
    }

    /// Resolve an adjacent move from the given tab's current model identity.
    #[doc(hidden)]
    pub fn tab_move_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        key: NavigationKey,
    ) -> Option<Option<ControlInput>> {
        let (&from, path) = target.path.split_last()?;
        let bar = scene.at_path(path)?;
        let item = layout.at_path(path)?;
        if bar.kind.behavior() != B::TabGroup
            || !bar.boolean("reorderable", false)
            || !valid(target, scene, layout)
            || !self.allows_popup(layout, &target.path)
        {
            return None;
        }
        let (previous, following) = navigation_axis(
            bar.orientation() == Orientation::Vertical,
            item.layout_direction,
        );
        let available = |slot| group_item(bar, slot).is_some();
        let to = if key == previous {
            (0..from).rev().find(|&slot| available(slot))
        } else if key == following {
            (from + 1..bar.children.len()).find(|&slot| available(slot))
        } else {
            return None;
        };
        Some(to.and_then(|to| {
            Some(ControlInput {
                path: path.to_vec(),
                action: ControlAction::MoveTab(bar.tab_move(from, to)?),
            })
        }))
    }

    pub fn group_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        let target = self.focused.as_ref()?;
        if let Some((member, component)) = attached_radio(scene, &target.path) {
            let scope = self
                .focused_popup(layout)
                .or_else(|| self.active_dialog(layout))
                .unwrap_or_default();
            let choices: Vec<_> = member
                .group
                .paths()
                .filter_map(|path| {
                    let path = [component, path].concat();
                    if !path.starts_with(scope) {
                        return None;
                    }
                    let node = scene.interactive_at_path(&path)?;
                    let item = layout.at_path(&path)?;
                    let row_key = scene.row_key_at(&path);
                    eligible(node, item).then(|| Target::from_node(path, node, true, row_key))
                })
                .collect();
            let position = choices.iter().position(|choice| choice == target)?;
            let len = choices.len();
            let index = match key {
                NavigationKey::Home => 0,
                NavigationKey::End => len - 1,
                NavigationKey::Up | NavigationKey::Left => (position + len - 1) % len,
                NavigationKey::Down | NavigationKey::Right => (position + 1) % len,
                _ => return None,
            };
            let next = choices[index].clone();
            let action = ControlInput {
                path: next.path.clone(),
                action: ControlAction::ActivateRadioOption,
            };
            self.set_focus(Some(next));
            return Some(action);
        }
        let (&current, path) = target.path.split_last()?;
        let group = scene.at_path(path)?;
        group_item(group, current)?;
        let vertical = if group.kind.behavior() == B::RadioGroup
            && !group.properties.contains_key("orientation")
        {
            true
        } else {
            group.orientation() == Orientation::Vertical
        };
        let group_layout = layout.at_path(path)?;
        let choices: Vec<_> = group_targets(group, group_layout, path, false).collect();
        let position = choices.iter().position(|(index, _)| *index == current)?;
        let len = choices.len();
        let (previous, next) = navigation_axis(vertical, group_layout.layout_direction);
        let next = match key {
            NavigationKey::Home => 0,
            NavigationKey::End => len - 1,
            key if key == previous => (position + len - 1) % len,
            key if key == next => (position + 1) % len,
            _ => return None,
        };
        let (index, next) = &choices[next];
        let action = ControlInput {
            path: path.to_vec(),
            action: ControlAction::Select(*index),
        };
        let mut next = next.clone();
        next.row_key = scene.row_key_at(&next.path);
        self.reveal_tab(group, group_layout, &action.path, *index);
        self.set_focus(Some(next));
        Some(action)
    }

    #[doc(hidden)]
    pub fn reveal_tab(
        &mut self,
        group: &Node,
        item: &LayoutNode,
        path: &[usize],
        index: usize,
    ) -> bool {
        if group.kind.behavior() != B::TabGroup {
            return false;
        }
        let orientation = group.orientation();
        let Some(scroll) = item.scroll_on(orientation) else {
            return false;
        };
        let Some(header) = item.tab_item_rect(index) else {
            return false;
        };
        let offset = crate::selection::tab_reveal_offset(
            item.tab_viewport(),
            header,
            orientation,
            item.layout_direction,
            scroll.offset,
        )
        .clamp(0.0, scroll.max_offset);
        if offset == scroll.offset {
            return false;
        }
        let offsets = match orientation {
            Orientation::Horizontal => &mut self.horizontal_scroll_offsets,
            Orientation::Vertical => &mut self.scroll_offsets,
        };
        offsets.insert(path.to_vec(), offset);
        true
    }

    pub fn swipe_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        let target = self.focused.as_ref()?;
        if !valid(target, scene, layout) {
            return None;
        }
        let (path, view) = (0..=target.path.len()).rev().find_map(|depth| {
            let path = &target.path[..depth];
            let view = scene.interactive_at_path(path)?;
            (matches!(item_paint(view), ItemPaint::SwipeView) && view.boolean("interactive", true))
                .then_some((path, view))
        })?;
        let item = ItemRef {
            node: view,
            layout: layout.at_path(path)?,
        };
        let ItemAction::Control(action) = item.event(ItemEvent::Navigate(key))? else {
            return None;
        };
        Some(ControlInput {
            path: path.to_vec(),
            action,
        })
    }

    pub fn swipe_delegate_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        let focused = self.focused.as_ref()?;
        let scope = self.active_dialog(layout).unwrap_or_default();
        if !focused.path.starts_with(scope) || !valid(focused, scene, layout) {
            return None;
        }
        let path = (scope.len()..=focused.path.len()).rev().find_map(|depth| {
            let path = &focused.path[..depth];
            layout.at_path(path)?.swipe_delegate.as_deref()?;
            Some(path)
        })?;
        let target = self.accessibility_target(scene, layout, path)?;
        let geometry = layout.at_path(path)?.swipe_delegate.as_deref()?;
        let side = match (key, geometry.side) {
            (NavigationKey::Left, SwipeSide::Left) | (NavigationKey::Right, SwipeSide::Right) => {
                SwipeSide::Closed
            }
            (NavigationKey::Left, _) => SwipeSide::Right,
            (NavigationKey::Right, _) => SwipeSide::Left,
            _ => return None,
        };
        self.swipe_delegate_action(scene, layout, &target, side)
    }
}

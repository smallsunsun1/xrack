use super::*;

impl Interaction {
    pub(super) fn swipe_delegate_action(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        side: SwipeSide,
    ) -> Option<ControlInput> {
        let geometry = layout.at_path(&target.path)?.swipe_delegate.as_deref()?;
        (valid(target, scene, layout) && geometry.side != side && geometry.supports(side)).then(
            || ControlInput {
                path: target.path.clone(),
                action: ControlAction::SwipeDelegate(side),
            },
        )
    }

    pub fn swipe_delegate_accessibility(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        expand: bool,
    ) -> Option<ControlInput> {
        let geometry = layout.at_path(&target.path)?.swipe_delegate.as_deref()?;
        if expand == (geometry.side != SwipeSide::Closed) {
            return None;
        }
        let side = if !expand {
            SwipeSide::Closed
        } else if geometry.supports(SwipeSide::Right) {
            SwipeSide::Right
        } else {
            SwipeSide::Left
        };
        self.swipe_delegate_accessibility_side(scene, layout, target, side)
    }

    /// Resolve an accessibility action for one side of the current swipe row.
    #[doc(hidden)]
    pub fn swipe_delegate_accessibility_side(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
        side: SwipeSide,
    ) -> Option<ControlInput> {
        if self.menu_open()
            || self.choice_open()
            || !self.allows_popup(layout, &target.path)
            || !layout
                .at_path(&target.path)?
                .swipe_delegate
                .as_deref()?
                .actions_available()
        {
            return None;
        }
        self.swipe_delegate_action(scene, layout, target, side)
    }

    pub fn dismiss_focused_swipe(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let focused = self.focused.as_ref()?;
        (0..=focused.path.len()).rev().find_map(|depth| {
            let path = &focused.path[..depth];
            let geometry = layout.at_path(path)?.swipe_delegate.as_deref()?;
            if geometry.side == SwipeSide::Closed {
                return None;
            }
            let target = self.accessibility_target(scene, layout, path)?;
            self.swipe_delegate_action(scene, layout, &target, SwipeSide::Closed)
        })
    }

    pub fn stack_back(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let focused = self.focused.as_ref()?;
        let scope = self.active_dialog(layout).unwrap_or_default();
        if !focused.path.starts_with(scope) || !valid(focused, scene, layout) {
            return None;
        }
        (scope.len()..=focused.path.len()).rev().find_map(|depth| {
            let path = &focused.path[..depth];
            let stack = scene.interactive_at_path(path)?.stack.as_ref()?;
            (stack.depth() > 1).then(|| ControlInput {
                path: path.to_vec(),
                action: ControlAction::StackBack {
                    revision: stack.revision(),
                },
            })
        })
    }

    /// Resolve window-level Back when focus is outside a navigation stack.
    /// A focused stack wins; otherwise require one visible innermost candidate.
    pub fn stack_back_in_window(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        match self.window_stack_back(scene, layout) {
            WindowStackBack::Pop(action) => Some(action),
            WindowStackBack::None | WindowStackBack::Ambiguous => None,
        }
    }

    /// Distinguish the root from a window with no unique stack to navigate.
    pub fn window_stack_back(&self, scene: &Node, layout: &LayoutNode) -> WindowStackBack {
        if let Some(action) = self.stack_back(scene, layout) {
            return WindowStackBack::Pop(action);
        }
        fn collect(
            node: &Node,
            layout: &LayoutNode,
            path: &mut Vec<usize>,
            candidates: &mut Vec<ControlInput>,
        ) {
            if !layout.visible || !layout.enabled || candidates.len() > 1 {
                return;
            }
            let before = candidates.len();
            // Inspect the prepared scene, including only materialized list rows.
            for (slot, child, item) in layout.children_in_scene_order(node) {
                path.push(slot);
                collect(child, item, path, candidates);
                path.pop();
                if candidates.len() > 1 {
                    return;
                }
            }
            let visible = layout.bounds.intersect(layout.clip);
            if candidates.len() == before
                && visible.width > 0.0
                && visible.height > 0.0
                && let Some(stack) = node.stack.as_ref().filter(|stack| stack.depth() > 1)
            {
                candidates.push(ControlInput {
                    path: path.clone(),
                    action: ControlAction::StackBack {
                        revision: stack.revision(),
                    },
                });
            }
        }
        let scope = self.active_dialog(layout).unwrap_or_default();
        let mut path = scope.to_vec();
        let mut candidates = Vec::new();
        if let Some((node, layout)) = scene.at_path(scope).zip(layout.at_path(scope)) {
            collect(node, layout, &mut path, &mut candidates);
        }
        match candidates.len() {
            0 => WindowStackBack::None,
            1 => WindowStackBack::Pop(candidates.swap_remove(0)),
            _ => WindowStackBack::Ambiguous,
        }
    }

    pub fn pointer_release(&mut self) -> Option<&'static str> {
        self.pointer_release_target().and_then(|target| target.id)
    }

    pub fn page_marker_release(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ControlInput> {
        matches!(self.pressed_control_part, Some(ControlAction::Select(_))).then_some(())?;
        self.control_part_release(scene, layout)
    }

    pub fn control_part_release(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
    ) -> Option<ControlInput> {
        let action = self.pressed_control_part?;
        let pressed = self.pointer_release_target()?;
        let Hit::ControlPart(target, current) = self.hit_at(scene, layout, self.pointer?) else {
            return None;
        };
        (pressed == target && action == current).then_some(ControlInput {
            path: target.path,
            action,
        })
    }

    pub fn page_marker_hovered(&self, path: &[usize], index: usize) -> bool {
        self.hovered_control_part == Some(ControlAction::Select(index)) && self.is_hovered(path)
    }

    pub fn page_indicator_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        let target = self.focused.as_ref()?;
        let placed = valid_item(target, scene, layout)?;
        let ItemAction::Control(action @ ControlAction::Select(_)) =
            placed.event(ItemEvent::Navigate(key))?
        else {
            return None;
        };
        Some(ControlInput {
            path: target.path.clone(),
            action,
        })
    }

    /// Page between the fixed month grids in a virtual list, leaving its date and row selection alone.
    #[doc(hidden)]
    pub fn calendar_page_key(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> bool {
        let step = match key {
            NavigationKey::PageUp => -1,
            NavigationKey::PageDown => 1,
            _ => return false,
        };
        let Some(from) = self
            .focused
            .as_ref()
            .filter(|target| valid(target, scene, layout))
        else {
            return false;
        };
        if !from.node_in(scene).is_some_and(|node| {
            node.kind == ItemKind::MonthGrid && node.boolean("fixed-month", false)
        }) {
            return false;
        }
        let Some((view, node, item, index, order)) = (0..from.path.len()).rev().find_map(|depth| {
            let view = &from.path[..depth];
            let node = scene
                .interactive_at_path(view)
                .filter(|node| crate::item::layout(node) == ItemLayout::Rows(RowLayout::List))?;
            let item = layout
                .at_path(view)
                .filter(|item| item.enabled && item.scroll.is_some())?;
            let list = node.list?;
            let slot = from.path[depth];
            let row = node
                .child_at(slot)
                .filter(|child| matches!(item_paint(child), ItemPaint::ListRow))?
                .routing_row_key()?;
            let index = list
                .first_row
                .checked_add(slot)
                .filter(|&index| index < list.row_count)?;
            let order = node.standard_list_stamp?;
            (from.row_key == Some(row)).then_some((view, node, item, index, order))
        }) else {
            return false;
        };
        if let Some(index) = index
            .checked_add_signed(step)
            .filter(|&index| node.list.is_some_and(|list| index < list.row_count))
        {
            let page = CalendarPageFocus {
                from: from.clone(),
                view: Target::from_node(view.to_vec(), node, true, scene.row_key_at(view)),
                viewport: node.viewport_handle(),
                order,
                index,
            };
            self.reveal_row(&page.view.path, node, item, index);
            self.calendar_page_focus = Some(page);
        }
        true
    }

    pub(super) fn finish_calendar_page_focus(&mut self, scene: &Node, layout: &LayoutNode) {
        let Some(page) = self
            .calendar_page_focus
            .take()
            .filter(|page| self.focused.as_ref() == Some(&page.from))
        else {
            return;
        };
        // The view can recycle slots after scrolling. Resolve the destination only
        // against the same model order that supplied the previous focused row.
        let Some(view) = page.view.node_in(scene).filter(|view| {
            crate::item::layout(view) == ItemLayout::Rows(RowLayout::List)
                && view.viewport_handle() == page.viewport
                && view.standard_list_stamp == Some(page.order)
        }) else {
            return;
        };
        let Some(slot) = view
            .list
            .and_then(|list| page.index.checked_sub(list.first_row))
        else {
            return;
        };
        let Some(row) = view
            .child_at(slot)
            .filter(|row| matches!(item_paint(row), ItemPaint::ListRow))
            .and_then(Node::routing_row_key)
        else {
            return;
        };
        let mut path = page.view.path;
        let tail = &page.from.path[path.len() + 1..];
        path.push(slot);
        path.extend_from_slice(tail);
        let Some(target) = self
            .accessibility_target(scene, layout, &path)
            .filter(|target| {
                target.focusable
                    && target.row_key == Some(row)
                    && target.element_id() == page.from.element_id()
                    && target.node_in(scene).is_some_and(|node| {
                        node.kind == ItemKind::MonthGrid && node.boolean("fixed-month", false)
                    })
            })
        else {
            return;
        };
        self.set_focus(Some(target));
        self.remember_focus_scope(scene, layout);
    }

    pub fn calendar_key(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        key: NavigationKey,
    ) -> Option<ControlInput> {
        let target = self.focused.as_ref()?;
        let placed = valid_item(target, scene, layout)?;
        let ItemAction::Control(action @ ControlAction::Calendar(_)) =
            placed.event(ItemEvent::Navigate(key))?
        else {
            return None;
        };
        Some(ControlInput {
            path: target.path.clone(),
            action,
        })
    }

    pub fn text_link_target(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        path: &[usize],
        index: usize,
    ) -> Option<Target> {
        let node = scene.at_path(path)?;
        let mut target = Target::for_text_link(node, path, index)?;
        target.row_key = scene.row_key_at(path);
        self.text_link_activation(scene, layout, &target)
            .map(|_| target)
    }

    pub fn text_link_activation(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<ControlInput> {
        let index = target.text_link_index()?;
        let scope = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout));
        (self.menu.is_none()
            && self.choice.is_none()
            && scope.is_none_or(|scope| target.path.starts_with(scope))
            && valid(target, scene, layout))
        .then(|| ControlInput {
            path: target.path.clone(),
            action: ControlAction::ActivateTextLink(index),
        })
    }

    pub fn calendar_activate(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        target: &Target,
    ) -> Option<ControlInput> {
        let placed = valid_item(target, scene, layout)?;
        let ItemAction::Control(action @ ControlAction::Calendar(_)) =
            placed.event(ItemEvent::Activate)?
        else {
            return None;
        };
        Some(ControlInput {
            path: target.path.clone(),
            action,
        })
    }
}

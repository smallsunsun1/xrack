//! Expose activation, focus, edit, and expansion actions.

use super::*;

impl Builder<'_> {
    pub(super) fn register_actions(&mut self, element: AccessibleItem<'_>, actions: Actions<'_>) {
        let AccessibleItem {
            node,
            item,
            path,
            row,
            role,
            split,
            id,
        } = element;
        let Actions {
            accessible,
            children,
            siblings,
            text_editor,
            ios_container,
            ios_cell_editing,
            page_adjustments,
        } = actions;
        if matches!(node.kind, ItemKind::GroupBox | ItemKind::Expander)
            || self.input.menu_open() && node.kind != ItemKind::Menu
        {
            return;
        }
        let Some(target) = self
            .input
            .accessibility_target(self.scene, self.layout, path)
        else {
            return;
        };
        self.focus_actions(
            element,
            &target,
            accessible,
            ios_container,
            ios_cell_editing,
        );
        self.expand_actions(element, &target, accessible, children, siblings);
        if role == Role::Slider && split.is_none()
            || supports_text_value(node)
            || spin_editable(node)
        {
            accessible.add_action(Action::SetValue);
        }
        if text_editor && target.focusable {
            accessible.add_action(Action::SetTextSelection);
        }
        if role == Role::Slider && split.is_none() || is_spin_box(node.kind) {
            for action in [Action::Increment, Action::Decrement] {
                if adjustment(self.input, self.scene, path, node, action).is_some() {
                    accessible.add_action(action);
                }
            }
        }
        for (available, action) in page_adjustments
            .into_iter()
            .zip([Action::Increment, Action::Decrement])
        {
            if available {
                accessible.add_action(action);
            }
        }
        if role == Role::ScrollBar {
            accessible.add_action(Action::SetValue);
            if let (Some(value), Some(maximum), Some(step)) = (
                accessible.numeric_value(),
                accessible.max_numeric_value(),
                accessible.numeric_value_step(),
            ) && maximum > 0.0
                && step > 0.0
                && !accessible.is_read_only()
            {
                // The slider role exposes UIKit's Adjustable trait.
                if self.ios {
                    accessible.set_role(Role::Slider);
                    accessible.set_role_description("scroll bar");
                }
                if value < maximum {
                    accessible.add_action(Action::Increment);
                }
                if value > 0.0 {
                    accessible.add_action(Action::Decrement);
                }
            }
        }
        scroll_actions(accessible, item, self.scale);
        if self.ios && node.kind == ItemKind::SwipeView {
            for action in SCROLL_DIRECTIONS {
                if swipe_scroll_selection(action, node, item).is_some() {
                    accessible.add_action(action);
                }
            }
        }
        if !ios_container && self.input.focused.as_ref() == Some(&target) {
            self.focus = id;
        }
        if node.kind == ItemKind::SearchField {
            let parts = self.search_parts(node, item, &target, row);
            if self.ios && !parts.is_empty() {
                // UIKit traverses the editor and its buttons as siblings.
                let entry = SearchGeometry::for_layout(item).entry;
                accessible.set_bounds(bounds(item.visible_window_bounds(entry), self.scale));
                *siblings = parts;
            } else {
                children.extend(parts);
            }
        }
        if let Some(wheel) = &item.tumbler {
            let selection = Tumbler::from_node(node);
            if let Some(index) = wheel.selected {
                if selection.step(-1) != Some(index) {
                    accessible.add_action(Action::Decrement);
                }
                if selection.step(1) != Some(index) {
                    accessible.add_action(Action::Increment);
                }
            }
            if !self.ios {
                children.extend(self.tumbler_parts(node, item, &target, row));
            }
        }
        if matches!(node.kind, ItemKind::ComboBox | ItemKind::SearchField)
            && self.input.choice_is_open_for(path)
            && let Some((options, highlight)) = self.choice_popup(node, &target, row)
        {
            if self.ios {
                self.ios_overlay.extend(options.iter().copied());
            } else {
                children.extend(options.iter().copied());
            }
            accessible.set_controls(options);
            if let Some(highlight) = highlight {
                if node.kind == ItemKind::SearchField {
                    accessible.set_active_descendant(highlight);
                } else {
                    self.focus = highlight;
                }
            }
        }
        let route = if let Some(split) = split {
            accessible.add_action(Action::SetValue);
            if split.can_increase() {
                accessible.add_action(Action::Increment);
            }
            if split.can_decrease() {
                accessible.add_action(Action::Decrement);
            }
            Route::SplitHandle {
                target,
                trailing_pane: split.trailing_pane,
                orientation: split.orientation,
            }
        } else {
            Route::Element {
                target,
                kind: node.kind,
                standard_kind: node.standard_button_kind(),
            }
        };
        self.routes.insert(id, route);
    }

    fn focus_actions(
        &self,
        element: AccessibleItem<'_>,
        target: &Target,
        accessible: &mut AccessibleNode,
        ios_container: bool,
        ios_cell_editing: bool,
    ) {
        let AccessibleItem { node, role, .. } = element;
        if target.focusable && !ios_container {
            accessible.add_action(Action::Focus);
            if self
                .input
                .supports_context_menu(self.scene, self.layout, target)
            {
                accessible.add_action(Action::ShowContextMenu);
            }
        }
        if self.ios && xrack_runtime::editable_table_cell(node) {
            let actions: &[(i32, &str)] = if ios_cell_editing {
                &[
                    (SAVE_CELL_ACTION, "Save edit"),
                    (CANCEL_CELL_ACTION, "Cancel edit"),
                ]
            } else if self
                .input
                .focused
                .as_ref()
                .is_some_and(|focus| self.input.table_cell_editing(&focus.path))
            {
                &[]
            } else {
                &[(EDIT_CELL_ACTION, "Edit cell")]
            };
            if !actions.is_empty() {
                accessible.add_action(Action::CustomAction);
                for &(id, description) in actions {
                    accessible.push_custom_action(CustomAction {
                        id,
                        description: description.into(),
                    });
                }
            }
        }
        if !ios_container
            && (supports_click(node) || self.ios && supports_ios_edit_activation(node))
        {
            accessible.add_action(Action::Click);
        }
        if self.input.focused.as_ref() == Some(target)
            && let Some(actions) = self.ios_text_actions
        {
            for (id, command, description) in IOS_TEXT_ACTIONS {
                if actions.allows(command) {
                    accessible.add_action(Action::CustomAction);
                    accessible.push_custom_action(CustomAction {
                        id,
                        description: description.into(),
                    });
                }
            }
        }
        if self.ios && role == Role::Tab {
            for (id, direction, description) in TAB_MOVE_ACTIONS {
                if self
                    .input
                    .tab_move_target(self.scene, self.layout, target, direction)
                    .flatten()
                    .is_some()
                {
                    accessible.add_action(Action::CustomAction);
                    accessible.push_custom_action(CustomAction {
                        id,
                        description: description.into(),
                    });
                }
            }
        }
        #[cfg(target_os = "android")]
        if self.input.focused.as_ref() == Some(target)
            && (self.input.is_text_editor(node, target) || spin_editable(node))
            && let Some(editor) = self.input.editor.as_ref()
        {
            let value = self.input.editor_value(node);
            let settled = editor.preedit.is_empty();
            if settled || editor.has_committed_suggestion(&value) {
                let selected = settled && !editor.selection(&value).is_empty();
                for (id, command, description) in crate::android::accessibility::CLIPBOARD_ACTIONS {
                    if xrack_layout::TextEditContext::clipboard_allowed(node, command, selected) {
                        accessible.add_action(Action::CustomAction);
                        accessible.push_custom_action(CustomAction {
                            id,
                            description: description.into(),
                        });
                    }
                }
            }
        }
    }

    fn expand_actions(
        &mut self,
        element: AccessibleItem<'_>,
        target: &Target,
        accessible: &mut AccessibleNode,
        children: &mut Vec<NodeId>,
        siblings: &mut Vec<NodeId>,
    ) {
        let AccessibleItem {
            node,
            role,
            item,
            path,
            row,
            ..
        } = element;
        if role == Role::TreeItem {
            let expanded = node.boolean("tree-expanded", false);
            if self
                .input
                .tree_row_expansion(self.scene, self.layout, target, !expanded)
                .is_some()
            {
                accessible.add_action(if expanded {
                    Action::Collapse
                } else {
                    Action::Expand
                });
            }
        }
        if let Some(swipe) = item.swipe_delegate.as_deref()
            && (swipe.supports(SwipeSide::Left) || swipe.supports(SwipeSide::Right))
        {
            let expanded = swipe.side != SwipeSide::Closed;
            accessible.set_expanded(expanded);
            accessible.add_action(if expanded {
                Action::Collapse
            } else {
                Action::Expand
            });
            if self.ios {
                for (id, side, description) in SWIPE_DELEGATE_ACTIONS {
                    if self
                        .input
                        .swipe_delegate_accessibility_side(self.scene, self.layout, target, side)
                        .is_some()
                    {
                        accessible.add_action(Action::CustomAction);
                        accessible.push_custom_action(CustomAction {
                            id,
                            description: description.into(),
                        });
                    }
                }
            }
            if let Some((rect, action)) = swipe
                .toggle()
                .map(|(rect, action)| (rect.intersect(item.clip), action))
                .filter(|(rect, _)| rect.width > 0.0 && rect.height > 0.0)
            {
                let label = if expanded {
                    "Hide actions"
                } else {
                    "Show actions"
                };
                let mut key = Key::element(node, path, row);
                key.kind = "SwipeToggle";
                key.option = Some((0, label.to_owned()));
                let id = self.id(key);
                let mut toggle = AccessibleNode::new(Role::Button);
                toggle.set_label(label);
                toggle.set_bounds(bounds(item.visible_window_bounds(rect), self.scale));
                toggle.add_action(Action::Click);
                self.routes.insert(
                    id,
                    Route::ControlPart {
                        target: target.clone(),
                        action,
                    },
                );
                self.nodes.push((id, toggle));
                if self.ios {
                    siblings.push(id);
                } else {
                    children.push(id);
                }
            }
        }
    }
}

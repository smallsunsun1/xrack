//! Expose secondary controls, links, picker choices, and popups.

use super::*;

impl Builder<'_> {
    pub(super) fn tab_close_button(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
    ) -> Option<NodeId> {
        let rect = item.visible_window_bounds(item.tab_close?);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let mut key = Key::element(node, path, row);
        key.kind = "TabClose";
        let id = self.id(key);
        let mut close = AccessibleNode::new(Role::Button);
        let title = node
            .text("accessible-name")
            .or_else(|| {
                node.text(if node.kind == ItemKind::Tab {
                    "title"
                } else {
                    "text"
                })
            })
            .filter(|title| !title.is_empty());
        close.set_label(
            title.map_or_else(|| "Close tab".to_owned(), |title| format!("Close {title}")),
        );
        close.set_bounds(bounds(rect, self.scale));
        if !item.enabled {
            close.set_disabled();
        } else if let Some(target) =
            self.input
                .accessibility_tab_close_target(self.scene, self.layout, path)
        {
            close.add_action(Action::Click);
            self.routes.insert(id, Route::TabClose(target));
        }
        self.nodes.push((id, close));
        Some(id)
    }

    pub(super) fn text_links(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
    ) -> Vec<NodeId> {
        let Some(document) = node.link_document() else {
            return Vec::new();
        };
        let mut regions = BTreeMap::<usize, Rect>::new();
        for (index, rect) in self.input.visible_text_links(node, item, path) {
            regions
                .entry(index)
                .and_modify(|area| {
                    let x = area.x.min(rect.x);
                    let y = area.y.min(rect.y);
                    let right = (area.x + area.width).max(rect.x + rect.width);
                    let bottom = (area.y + area.height).max(rect.y + rect.height);
                    *area = Rect::new(x, y, right - x, bottom - y);
                })
                .or_insert(rect);
        }
        regions
            .into_iter()
            .filter_map(|(index, rect)| {
                let link = document.links().get(index)?;
                let label = &document.text()[link.start..link.end];
                let mut key = Key::element(node, path, row);
                key.kind = "StyledTextLink";
                key.option = Some((index, link.href.to_string()));
                key.text_run = Some((link.start, label.into()));
                let id = self.id(key);
                let mut accessible = AccessibleNode::new(Role::Link);
                accessible.set_bounds(bounds(item.visible_window_bounds(rect), self.scale));
                accessible.set_label(label);
                accessible.set_url(link.href.as_ref());
                if let Some(target) =
                    self.input
                        .text_link_target(self.scene, self.layout, path, index)
                {
                    if node.kind == ItemKind::StyledText {
                        accessible.add_action(Action::Focus);
                    }
                    accessible.add_action(Action::Click);
                    if self.input.focused.as_ref() == Some(&target) {
                        self.focus = id;
                    }
                    self.routes.insert(id, Route::TextLink(target));
                } else {
                    accessible.set_disabled();
                }
                self.nodes.push((id, accessible));
                Some(id)
            })
            .collect()
    }

    pub(super) fn calendar_parts(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
    ) -> Vec<NodeId> {
        let geometry = CalendarGeometry::for_layout(node, item);
        let target = (!self.input.menu_open())
            .then(|| {
                self.input
                    .accessibility_target(self.scene, self.layout, path)
            })
            .flatten();
        let focused = self.ios
            && target
                .as_ref()
                .is_some_and(|target| self.input.focused.as_ref() == Some(target));
        let cursor = if focused { geometry.cursor() } else { None };
        let mut day_focus = None;
        let mut month_focus = None;
        let navigation = geometry
            .navigation()
            .into_iter()
            .zip(["Previous month", "Next month"])
            .map(|((rect, action), label)| {
                (rect, action, label.to_owned(), None, false, None, None)
            });
        let days = geometry.days().map(|day| {
            let range = match (
                day.highlight.start,
                day.highlight.end,
                day.highlight.in_range,
            ) {
                (true, true, _) => Some("Range start and end"),
                (true, false, _) => Some("Range start"),
                (false, true, _) => Some("Range end"),
                (false, false, true) => Some("In range"),
                _ => None,
            };
            (
                day.bounds,
                day.enabled.then_some(geometry.day_action(day.date)),
                day.date.to_string(),
                Some(day.selected),
                day.today,
                range,
                node.calendar_cells()
                    .and_then(|cells| cells.get(day.slot))
                    .and_then(|cell| cell.text("accessible-description"))
                    .filter(|description| !description.is_empty()),
            )
        });
        let children = navigation
            .chain(days)
            .enumerate()
            .filter_map(
                |(index, (rect, action, label, selected, today, range, description))| {
                    let rect = rect.intersect(item.clip);
                    if rect.width <= 0.0 || rect.height <= 0.0 {
                        return None;
                    }
                    let mut key = Key::element(node, path, row);
                    let identity = match action {
                        Some(CalendarAction::Browse(month)) => month.to_string(),
                        _ => label.clone(),
                    };
                    key.option = Some((
                        if node.kind == ItemKind::MonthGrid {
                            0
                        } else {
                            index
                        },
                        identity,
                    ));
                    let id = self.id(key);
                    let mut part = AccessibleNode::new(if selected.is_some() {
                        Role::RadioButton
                    } else {
                        Role::Button
                    });
                    part.set_label(label);
                    let descriptions = [today.then_some("Today"), range, description];
                    if descriptions.iter().any(Option::is_some) {
                        part.set_description(
                            descriptions
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(". "),
                        );
                    }
                    part.set_bounds(bounds(item.visible_window_bounds(rect), self.scale));
                    if let Some(selected) = selected {
                        part.set_toggled(if selected {
                            Toggled::True
                        } else {
                            Toggled::False
                        });
                    }
                    if !item.enabled || action.is_none() {
                        part.set_disabled();
                    } else if let (Some(target), Some(action)) = (&target, action) {
                        part.add_action(Action::Click);
                        if focused {
                            match action {
                                CalendarAction::Select(day) | CalendarAction::Activate(day)
                                    if cursor == Some(day) =>
                                {
                                    day_focus = Some(id)
                                }
                                CalendarAction::Browse(_) => month_focus = Some(id),
                                _ => {}
                            }
                        }
                        self.routes.insert(
                            id,
                            Route::ControlPart {
                                target: target.clone(),
                                action: ControlAction::Calendar(action),
                            },
                        );
                    }
                    self.nodes.push((id, part));
                    Some(id)
                },
            )
            .collect();
        if let Some(id) = day_focus.or(month_focus) {
            self.focus = id;
        }
        children
    }

    pub(super) fn calendar_labels(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
    ) -> Vec<NodeId> {
        let geometry = CalendarGeometry::for_layout(node, item);
        let days = geometry
            .weekdays(node)
            .map(|(rect, name)| (rect, name.to_owned()));
        let weeks = geometry.weeks().map(|week| {
            (
                week.bounds,
                format!("Week {} of {}", week.number, week.year),
            )
        });
        days.chain(weeks)
            .enumerate()
            .filter_map(|(index, (rect, label))| {
                let rect = item.visible_window_bounds(rect);
                if rect.width <= 0.0 || rect.height <= 0.0 {
                    return None;
                }
                let mut key = Key::element(node, path, row);
                key.option = Some((index, label.clone()));
                let id = self.id(key);
                let mut part = AccessibleNode::new(Role::Label);
                part.set_value(label);
                part.set_bounds(bounds(rect, self.scale));
                self.nodes.push((id, part));
                Some(id)
            })
            .collect()
    }

    pub(super) fn tumbler_parts(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        target: &Target,
        row: Option<(RowKey, usize)>,
    ) -> Vec<NodeId> {
        let Some(wheel) = &item.tumbler else {
            return Vec::new();
        };
        wheel
            .rows
            .iter()
            .filter_map(|entry| {
                let rect = item.clip_rect(entry.bounds.intersect(item.bounds));
                if rect.width <= 0.0 || rect.height <= 0.0 {
                    return None;
                }
                let mut key = Key::element(node, &target.path, row);
                key.kind = if node.kind == ItemKind::PathView {
                    "PathViewOption"
                } else {
                    "TumblerOption"
                };
                key.row_option = Some(entry.key);
                let id = self.id(key);
                let mut option = AccessibleNode::new(Role::ListBoxOption);
                option.set_label(entry.label.as_str());
                option.set_bounds(bounds(item.visible_window_bounds(rect), self.scale));
                option.set_selected(wheel.selected == Some(entry.index));
                option.add_action(Action::Click);
                self.nodes.push((id, option));
                self.routes.insert(
                    id,
                    Route::ControlPart {
                        target: target.clone(),
                        action: entry.action(),
                    },
                );
                Some(id)
            })
            .collect()
    }

    pub(super) fn search_parts(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        target: &Target,
        row: Option<(RowKey, usize)>,
    ) -> Vec<NodeId> {
        SearchGeometry::for_layout(item)
            .actions(node)
            .filter_map(|(rect, action)| {
                let rect = rect.intersect(item.clip);
                if rect.width <= 0.0 || rect.height <= 0.0 {
                    return None;
                }
                let mut key = Key::element(node, &target.path, row);
                key.kind = if action == ControlAction::ClearSearch {
                    "ClearSearchButton"
                } else {
                    "SubmitSearchButton"
                };
                let id = self.id(key);
                let mut part = AccessibleNode::new(Role::Button);
                part.set_bounds(bounds(item.visible_window_bounds(rect), self.scale));
                part.set_label(match action {
                    ControlAction::ClearSearch => "Clear search",
                    _ if self.ios => "Submit search",
                    _ => "Search",
                });
                part.add_action(Action::Click);
                self.nodes.push((id, part));
                self.routes.insert(
                    id,
                    Route::ControlPart {
                        target: target.clone(),
                        action,
                    },
                );
                Some(id)
            })
            .collect()
    }

    pub(super) fn choice_popup(
        &mut self,
        node: &Node,
        target: &Target,
        row: Option<(RowKey, usize)>,
    ) -> Option<(Vec<NodeId>, Option<NodeId>)> {
        let menu = self.input.choice_menu(self.scene, self.layout)?;
        let mut options = Vec::new();
        let mut highlight = None;
        for (offset, value) in menu.rows.iter().enumerate() {
            let index = menu.first + offset;
            let mut key = Key::element(node, &target.path, row);
            key.kind = "ChoiceOption";
            key.popup_session = Some(menu.session());
            let choice = choice_identity(node, index);
            let identity = if let Some((row, key)) =
                choice.as_ref().and_then(|choice| choice.record.as_ref())
            {
                (0, format!("{row:?}\0{key:?}\0{value}"))
            } else if node.kind == ItemKind::SearchField {
                (index, format!("{}\0{value}", text_input_value(node)))
            } else {
                (index, value.clone())
            };
            key.option = Some(identity);
            let id = self.id(key);
            let mut option = AccessibleNode::new(Role::ListBoxOption);
            option.set_label(value.as_str());
            option.set_bounds(bounds(menu.row_bounds(offset), self.scale));
            option.set_selected(menu.selected == Some(index));
            option.set_position_in_set(index);
            option.set_size_of_set(menu.row_count());
            if menu.row_enabled(offset) {
                option.add_action(Action::Click);
            } else {
                option.set_disabled();
            }
            if self.ios {
                if menu.can_scroll(true) {
                    option.add_action(Action::ScrollUp);
                }
                if menu.can_scroll(false) {
                    option.add_action(Action::ScrollDown);
                }
            }
            if let Some(choice) = choice.filter(|_| menu.row_enabled(offset) || self.ios) {
                self.routes.insert(
                    id,
                    Route::Choice {
                        target: target.clone(),
                        session: menu.session(),
                        index,
                        value: choice.label,
                        record: choice.record,
                    },
                );
            }
            self.nodes.push((id, option));
            if menu.highlighted == Some(index) {
                highlight = Some(id);
            }
            options.push(id);
        }
        // A page can consist entirely of disabled options. Keep the reading
        // cursor in the popup without creating a keyboard selection.
        if self.ios && node.kind == ItemKind::ComboBox && highlight.is_none() {
            highlight = options.first().copied();
        }
        // UIKit treats the combo box as a leaf. Its popup rows are exposed
        // directly under the window so each row is reachable through UIKit.
        #[cfg(not(target_os = "ios"))]
        let options = {
            let mut key = Key::element(node, &target.path, row);
            key.kind = "ChoicePopup";
            let id = self.id(key);
            let mut popup = AccessibleNode::new(Role::ListBox);
            popup.set_bounds(bounds(menu.bounds, self.scale));
            popup.set_children(options);
            self.nodes.push((id, popup));
            vec![id]
        };
        Some((options, highlight))
    }

    pub(super) fn menu_popup(&mut self, panels: &[MenuPanel<'_>], trigger: &Target) -> Vec<NodeId> {
        let row = (1..=trigger.path.len()).rev().find_map(|depth| {
            self.scene
                .at_path(&trigger.path[..depth])?
                .row_key
                .map(|key| (key, depth))
        });
        let mut nested: Option<(&[usize], NodeId)> = None;
        let mut focus = None;
        let mut exposed_panels = Vec::new();
        for panel in panels.iter().rev() {
            let mut rows = Vec::new();
            let mut highlight = None;
            for (slot, row_data) in panel.rows.iter().enumerate() {
                if row_data.separator {
                    continue;
                }
                let entry = panel.entry(slot);
                let node = row_data.node;
                let mut key = Key::element(node, &entry.path, row);
                key.kind = "PopupMenuRow";
                key.popup_session = Some(panel.session());
                key.option = Some((panel.row_index(slot), entry.label.clone()));
                let id = self.id(key);
                let role = if row_data.checked.is_some() {
                    Role::MenuItemCheckBox
                } else {
                    Role::MenuItem
                };
                let mut accessible = AccessibleNode::new(role);
                accessible.set_bounds(bounds(panel.row_bounds(slot), self.scale));
                accessible.set_label(node.text("accessible-name").unwrap_or(&entry.label));
                if let Some(shortcut) = &row_data.shortcut {
                    accessible.set_keyboard_shortcut(shortcut.as_str());
                }
                if let Some(checked) = row_data.checked {
                    accessible.set_toggled(if checked {
                        Toggled::True
                    } else {
                        Toggled::False
                    });
                }
                if row_data.enabled {
                    accessible.add_action(Action::Click);
                    accessible.add_action(Action::Focus);
                    if row_data.submenu {
                        accessible.add_action(Action::Expand);
                    }
                    self.routes.insert(
                        id,
                        Route::MenuEntry {
                            trigger: trigger.clone(),
                            entry: entry.clone(),
                        },
                    );
                } else {
                    accessible.set_disabled();
                }
                if row_data.submenu {
                    accessible.set_has_popup(HasPopup::Menu);
                    let child = nested
                        .filter(|(path, _)| *path == entry.path)
                        .map(|(_, id)| id);
                    accessible.set_expanded(child.is_some());
                    if let Some(child) = child {
                        if self.ios {
                            accessible.set_controls(vec![child]);
                        } else {
                            accessible.set_children(vec![child]);
                        }
                    }
                }
                if panel.row_highlighted(slot) && row_data.enabled {
                    highlight = Some(id);
                }
                rows.push(id);
                self.nodes.push((id, accessible));
            }
            let menu = panel.menu;
            let mut key = Key::element(menu, panel.path(), row);
            key.kind = "PopupMenu";
            key.popup_session = Some(panel.session());
            let id = self.id(key);
            let mut popup = AccessibleNode::new(Role::Menu);
            popup.set_label(menu.text("title").unwrap_or("Context menu"));
            popup.set_bounds(bounds(panel.bounds, self.scale));
            if self.ios {
                for (action, backward) in [(Action::ScrollUp, true), (Action::ScrollDown, false)] {
                    if panel.can_scroll(backward) {
                        popup.add_action(action);
                        for (row_id, row) in self.nodes.iter_mut().rev().take(rows.len()) {
                            row.add_action(action);
                            self.scroll_owners.insert((*row_id, action), id);
                        }
                    }
                }
                // UIKit treats the actionable panel as a leaf. Its rows remain individually reachable.
                exposed_panels.push((id, rows));
            } else {
                popup.set_children(rows);
            }
            popup.add_action(Action::Collapse);
            self.routes.insert(
                id,
                Route::MenuPanel {
                    trigger: trigger.clone(),
                    path: panel.path().to_vec(),
                    session: panel.session(),
                },
            );
            self.nodes.push((id, popup));
            focus.get_or_insert(highlight.unwrap_or(id));
            nested = Some((panel.path(), id));
        }
        if let Some(focus) = focus {
            self.focus = focus;
        }
        if self.ios {
            exposed_panels
                .into_iter()
                .rev()
                .flat_map(|(id, rows)| std::iter::once(id).chain(rows))
                .collect()
        } else {
            nested.into_iter().map(|(_, id)| id).collect()
        }
    }
}

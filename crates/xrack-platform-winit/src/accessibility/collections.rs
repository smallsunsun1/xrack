//! Expose list, table, and tree entries with their scroll and selection state.

use super::*;

impl Builder<'_> {
    pub(super) fn forward_tab_scroll(
        &mut self,
        first_child: usize,
        strip: NodeId,
        path: &[usize],
        accessible: &AccessibleNode,
    ) {
        let actions: Vec<_> = SCROLL_DIRECTIONS
            .into_iter()
            .filter(|&action| accessible.supports_action(action))
            .collect();
        if actions.is_empty() {
            return;
        }
        for (id, node) in &mut self.nodes[first_child..] {
            let target = match self.routes.get(id) {
                Some(Route::Element { target, .. }) if node.role() == Role::Tab => target,
                Some(Route::TabClose(target)) => target,
                _ => continue,
            };
            if target
                .path
                .split_last()
                .is_some_and(|(_, parent)| parent == path)
            {
                for &action in &actions {
                    node.add_action(action);
                    self.scroll_owners.insert((*id, action), strip);
                }
            }
        }
    }

    fn expose_list_items(&mut self, window: &mut Vec<NodeId>) {
        if self.lists.is_empty() {
            return;
        }
        // UIKit accessibility elements with their own focus or activation
        // actions are leaves. Publish visible items as window children and
        // keep the list as the owner of scrolling.
        let mut nodes: BTreeMap<_, _> = std::mem::take(&mut self.nodes).into_iter().collect();
        let lists = std::mem::take(&mut self.lists);
        let mut items_by_list = BTreeMap::new();
        for &id in &lists {
            let Some(list) = nodes.get_mut(&id) else {
                continue;
            };
            let children = list.children().to_vec();
            let size = list.size_of_set();
            list.set_children(Vec::new());
            let mut items = Vec::new();
            for child in children {
                self.expose_list_child(&mut nodes, child, &mut items);
            }
            if let Some(list) = nodes.get_mut(&id) {
                list.set_controls(items.clone());
            }
            for &item in &items {
                let Some(node) = nodes.get_mut(&item) else {
                    continue;
                };
                if let Some(size) = size
                    && node.position_in_set().is_some()
                {
                    node.set_size_of_set(size);
                }
            }
            if !items.is_empty() {
                items_by_list.insert(id, items);
            }
        }
        let parents: BTreeMap<_, _> = nodes
            .iter()
            .flat_map(|(&parent, node)| node.children().iter().map(move |&child| (child, parent)))
            .collect();
        let mut list_ancestors = BTreeSet::new();
        for id in items_by_list.keys() {
            let mut current = *id;
            while let Some(&parent) = parents.get(&current) {
                if !list_ancestors.insert(parent) {
                    break;
                }
                current = parent;
            }
        }
        for id in std::mem::take(window) {
            place_list_items(id, &mut nodes, &mut items_by_list, &list_ancestors, window);
        }
        self.routes.retain(|id, _| nodes.contains_key(id));
        self.scroll_owners
            .retain(|(source, _), target| nodes.contains_key(source) && nodes.contains_key(target));
        self.nodes = nodes.into_iter().collect();
    }

    pub(super) fn expose_ios_scroll_actions(
        &mut self,
        roots: &mut Vec<NodeId>,
    ) -> BTreeMap<NodeId, ViewportHandle> {
        // UIKit starts scrolling at the focused element, including static text.
        // Walk the hierarchy before list items are reparented for UIKit.
        let by_id: BTreeMap<_, _> = self.nodes.iter().map(|(id, node)| (*id, node)).collect();
        let mut refresh_owners = BTreeMap::new();
        let mut pending: Vec<_> = roots.iter().map(|&id| (id, [None; 4], None)).collect();
        while let Some((id, mut parents, inherited_refresh)) = pending.pop() {
            let Some(node) = by_id.get(&id) else {
                continue;
            };
            let viewport = matches!(self.routes.get(&id), Some(Route::Element { kind, .. })
                if !matches!(*kind, ItemKind::TabBar | ItemKind::TabWidget));
            for (action, parent) in SCROLL_DIRECTIONS.into_iter().zip(&mut parents) {
                if node.supports_action(action) {
                    if viewport && !self.scroll_owners.contains_key(&(id, action)) {
                        *parent = Some(id);
                    }
                } else if let Some(owner) = *parent {
                    self.scroll_owners.insert((id, action), owner);
                }
            }
            let refresh = self
                .refresh_viewports
                .get(&id)
                .map_or(inherited_refresh, Option::as_ref);
            if let Some(refresh) = refresh {
                refresh_owners.insert(id, refresh.clone());
            }
            pending.extend(
                node.children()
                    .iter()
                    .map(|&child| (child, parents, refresh)),
            );
        }

        self.expose_list_items(roots);
        let mut exposed_refreshes = BTreeMap::new();
        for (id, node) in &mut self.nodes {
            for action in SCROLL_DIRECTIONS {
                if self.scroll_owners.contains_key(&(*id, action)) {
                    node.add_action(action);
                }
            }
            // A UIKit element with its own custom action hides its descendants.
            // Attach Refresh to leaves and controls that already act as leaves.
            if let Some(owner) = refresh_owners.remove(id)
                && !node.is_disabled()
                && node.role() != Role::TextRun
                && (node.supports_action(Action::Focus)
                    || node.supports_action(Action::Click)
                    || node.supports_action(Action::CustomAction)
                    || node.children().is_empty()
                        && (node.label().is_some() || node.value().is_some()))
            {
                node.add_action(Action::CustomAction);
                node.push_custom_action(CustomAction {
                    id: REFRESH_VIEWPORT_ACTION,
                    description: "Refresh".into(),
                });
                exposed_refreshes.insert(*id, owner);
            }
        }
        exposed_refreshes
    }

    fn expose_list_child(
        &mut self,
        nodes: &mut BTreeMap<NodeId, AccessibleNode>,
        id: NodeId,
        exposed: &mut Vec<NodeId>,
    ) {
        let Some(node) = nodes.get_mut(&id) else {
            return;
        };
        if !matches!(node.role(), Role::ListItem | Role::Group) {
            exposed.push(id);
            return;
        }
        let children = node.children().to_vec();
        let position = node.position_in_set();
        let selected = node.is_selected();
        let keep = node.label().is_some() || node.description().is_some();
        if keep {
            node.set_children(Vec::new());
            exposed.push(id);
        } else {
            nodes.remove(&id);
        }
        let first = exposed.len();
        for child in children {
            self.expose_list_child(nodes, child, exposed);
        }
        if !keep && self.focus == id {
            self.focus = exposed.get(first).copied().unwrap_or(ROOT);
        }
        if !keep && let Some(&first) = exposed.get(first) {
            if let Some(node) = nodes.get_mut(&first) {
                if let Some(position) = position {
                    node.set_position_in_set(position);
                }
                if selected == Some(true) {
                    node.set_selected(true);
                }
            }
        }
    }

    pub(super) fn table_headers(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
    ) -> Vec<NodeId> {
        let (Some(header), Some(geometry)) = (&node.table_view().header, &item.table) else {
            return Vec::new();
        };
        let target = self
            .input
            .accessibility_target(self.scene, self.layout, path);
        let clip = item.clip_rect(geometry.header);
        geometry
            .visible_columns()
            .enumerate()
            .filter_map(|(visual, index)| {
                let column = &header.columns[index];
                let rect = geometry.header_cell_bounds(index, clip)?;
                let mut key = Key::element(node, path, row);
                key.kind = "TableHeader";
                key.option = Some((index, String::new()));
                let id = self.id(key);
                let next_sort = header.next_sort(index);
                let current_sort = header.sort.filter(|sort| sort.column == index);
                let mut part = AccessibleNode::new(if self.ios && next_sort.is_some() {
                    Role::Button
                } else {
                    Role::ColumnHeader
                });
                part.set_bounds(bounds(item.visible_window_bounds(rect), self.scale));
                part.set_column_index(visual);
                if let Some(title) = column.text("title") {
                    part.set_label(title);
                }
                if let Some(sort) = current_sort {
                    part.set_sort_direction(if sort.descending {
                        SortDirection::Descending
                    } else {
                        SortDirection::Ascending
                    });
                }
                if self.ios && (next_sort.is_some() || current_sort.is_some()) {
                    part.set_value(match current_sort {
                        Some(sort) if sort.descending => "Sorted descending",
                        Some(_) => "Sorted ascending",
                        None => "Unsorted",
                    });
                }
                if !item.enabled {
                    part.set_disabled();
                }
                if let Some(target) = &target {
                    if let Some(next_sort) = next_sort {
                        part.add_action(Action::Click);
                        if self.ios {
                            part.set_description(if next_sort.descending {
                                "Sort descending"
                            } else {
                                "Sort ascending"
                            });
                        }
                    }
                    if self.ios {
                        for (id, direction, description) in TABLE_COLUMN_MOVE_ACTIONS {
                            if self
                                .input
                                .table_column_header_move(
                                    self.scene,
                                    self.layout,
                                    target,
                                    index,
                                    direction,
                                )
                                .is_some()
                            {
                                part.add_action(Action::CustomAction);
                                part.push_custom_action(CustomAction {
                                    id,
                                    description: description.into(),
                                });
                            }
                        }
                        let mut can_resize = false;
                        for (id, increase, description) in TABLE_COLUMN_RESIZE_ACTIONS {
                            if self
                                .input
                                .table_column_header_resize(
                                    self.scene,
                                    self.layout,
                                    target,
                                    index,
                                    increase,
                                )
                                .is_some()
                            {
                                can_resize = true;
                                part.add_action(Action::CustomAction);
                                part.push_custom_action(CustomAction {
                                    id,
                                    description: description.into(),
                                });
                            }
                        }
                        if can_resize {
                            let width =
                                format!("Width {:.0} points", geometry.columns[index].width);
                            let value = part
                                .value()
                                .map_or_else(|| width.clone(), |sort| format!("{width}. {sort}"));
                            part.set_value(value);
                        }
                    }
                    if part.supports_action(Action::Click)
                        || part.supports_action(Action::CustomAction)
                    {
                        self.routes.insert(
                            id,
                            Route::TableColumnHeader {
                                target: target.clone(),
                                column: index,
                            },
                        );
                    }
                }
                self.nodes.push((id, part));
                Some(id)
            })
            .collect()
    }

    pub(super) fn table_row_header(
        &mut self,
        node: &Node,
        path: &[usize],
        row: Option<(RowKey, usize)>,
        index: usize,
    ) -> Option<NodeId> {
        let (&slot, parent) = path.split_last()?;
        let table = self.scene.at_path(parent)?;
        let item = self.layout.at_path(parent)?;
        let geometry = item.table.as_ref()?;
        let label = node.text("row-header-text")?;
        let row_bounds = item.children.get(slot)?.bounds;
        let rect = item.visible_window_bounds(
            geometry
                .row_header_cell(row_bounds)
                .intersect(geometry.row_header),
        );
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let mut key = Key::element(node, path, row);
        key.kind = "TableRowHeader";
        let id = self.id(key);
        let mut part = AccessibleNode::new(Role::RowHeader);
        part.set_bounds(bounds(rect, self.scale));
        part.set_row_index(index);
        part.set_label(label);
        if let Some((row, view)) = node.row_key.zip(table.list_view().selection.as_deref()) {
            part.set_selected(view.row_header_selected(row));
        }
        if !item.enabled {
            part.set_disabled();
        } else if let Some(target) = self
            .input
            .accessibility_target(self.scene, self.layout, path)
        {
            part.add_action(Action::Click);
            for (id, direction, description) in TABLE_ROW_MOVE_ACTIONS {
                if self
                    .input
                    .table_row_header_move(self.scene, self.layout, &target, direction)
                    .is_some()
                {
                    part.add_action(Action::CustomAction);
                    part.push_custom_action(CustomAction {
                        id,
                        description: description.into(),
                    });
                }
            }
            if self.ios {
                for (id, increase, description) in TABLE_ROW_RESIZE_ACTIONS {
                    if self
                        .input
                        .table_row_header_resize(self.scene, self.layout, &target, increase)
                        .is_some()
                    {
                        part.add_action(Action::CustomAction);
                        part.push_custom_action(CustomAction {
                            id,
                            description: description.into(),
                        });
                        part.set_value(format!("Height {:.0} points", row_bounds.height));
                    }
                }
            }
            self.routes.insert(id, Route::TableRowHeader(target));
        }
        self.nodes.push((id, part));
        Some(id)
    }

    pub(super) fn group_toggle(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
    ) -> Option<NodeId> {
        let rect = item.group_header(node).intersect(item.clip);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let mut key = Key::element(node, path, row);
        let expander = node.kind == ItemKind::Expander;
        key.kind = if expander {
            "ExpanderHeader"
        } else {
            "GroupBoxToggle"
        };
        let id = self.id(key);
        let mut toggle = AccessibleNode::new(match (expander, self.ios) {
            (true, true) => Role::DisclosureTriangle,
            (true, false) => Role::Button,
            (false, _) => Role::CheckBox,
        });
        toggle.set_bounds(bounds(item.visible_window_bounds(rect), self.scale));
        toggle.set_label(
            node.text("accessible-name")
                .or_else(|| node.text("title"))
                .filter(|label| !label.is_empty())
                .unwrap_or(if expander { "Details" } else { "Enable group" }),
        );
        if self.ios
            && let Some(description) = node.text("accessible-description")
        {
            toggle.set_description(description);
        }
        if expander {
            let expanded = !node.expander_collapsed();
            toggle.set_expanded(expanded);
            if self.ios {
                toggle.set_value(if expanded { "Expanded" } else { "Collapsed" });
            }
        } else {
            toggle.set_toggled(if node.boolean("checked", true) {
                Toggled::True
            } else {
                Toggled::False
            });
        }
        if !item.enabled {
            toggle.set_disabled();
        } else if !self.input.menu_open()
            && let Some(target) = self
                .input
                .accessibility_target(self.scene, self.layout, path)
        {
            toggle.add_action(Action::Click);
            if expander {
                toggle.add_action(if node.expander_collapsed() {
                    Action::Expand
                } else {
                    Action::Collapse
                });
            }
            toggle.add_action(Action::Focus);
            if self.input.focused.as_ref() == Some(&target) {
                self.focus = id;
            }
            self.routes.insert(
                id,
                Route::Element {
                    target,
                    kind: node.kind,
                    standard_kind: None,
                },
            );
        }
        self.nodes.push((id, toggle));
        Some(id)
    }
}

fn place_list_items(
    id: NodeId,
    nodes: &mut BTreeMap<NodeId, AccessibleNode>,
    items: &mut BTreeMap<NodeId, Vec<NodeId>>,
    ancestors: &BTreeSet<NodeId>,
    window: &mut Vec<NodeId>,
) {
    let flatten = ancestors.contains(&id)
        && nodes.get(&id).is_some_and(|node| {
            node.role() == Role::Group
                && node.label().is_none()
                && node.description().is_none()
                && ![Action::Focus, Action::Click]
                    .into_iter()
                    .chain(SCROLL_DIRECTIONS)
                    .any(|action| node.supports_action(action))
        });
    if flatten && let Some(node) = nodes.remove(&id) {
        for &child in node.children() {
            place_list_items(child, nodes, items, ancestors, window);
        }
    } else {
        prepend_list_items(id, nodes, items, ancestors, window);
        window.push(id);
    }
}

fn prepend_list_items(
    id: NodeId,
    nodes: &mut BTreeMap<NodeId, AccessibleNode>,
    items: &mut BTreeMap<NodeId, Vec<NodeId>>,
    ancestors: &BTreeSet<NodeId>,
    window: &mut Vec<NodeId>,
) {
    if let Some(children) = items.remove(&id) {
        // UIKit's point query must encounter each row before the overlapping
        // list viewport. Keep the viewport itself available for scrolling.
        for child in children {
            place_list_items(child, nodes, items, ancestors, window);
        }
    }
    if ancestors.contains(&id) {
        let children = nodes
            .get(&id)
            .map_or_else(Vec::new, |node| node.children().to_vec());
        for child in children {
            prepend_list_items(child, nodes, items, ancestors, window);
        }
    }
}

pub(super) fn bounds(rect: Rect, scale: f64) -> accesskit::Rect {
    accesskit::Rect::new(
        f64::from(rect.x) * scale,
        f64::from(rect.y) * scale,
        f64::from(rect.x + rect.width) * scale,
        f64::from(rect.y + rect.height) * scale,
    )
}

pub(super) fn visible_tree_label<'a>(node: &'a Node, item: &LayoutNode) -> Option<&'a str> {
    if !item.visible || node.is_control_part() {
        return None;
    }
    ["accessible-name", "text"]
        .into_iter()
        .filter_map(|name| node.text(name))
        .find(|text| !text.is_empty())
        .or_else(|| {
            node.materialized_children()
                .find_map(|(index, child)| visible_tree_label(child, item.child_at(index)?))
        })
}

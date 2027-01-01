//! Traverse visible scene nodes and derive accessible parent and child relationships.

use super::*;

impl Builder<'_> {
    pub(super) fn focus_calendar_cancel_if_needed(&mut self) {
        let Some(target) = self.input.focused.as_ref() else {
            return;
        };
        if !target
            .node_in(self.scene)
            .is_some_and(|node| is_calendar_control(node.kind))
            || self
                .input
                .dialog_layers(self.layout)
                .next_back()
                .is_none_or(|path| !target.path.starts_with(path))
        {
            return;
        }
        // A bounded calendar can have neither an enabled date nor a month button.
        if let Some((id, _)) = self.nodes.iter().find(|(id, node)| {
            node.supports_action(Action::Click)
                && matches!(self.routes.get(id), Some(Route::Element { target, .. })
                    if self.input.dialog_button(self.scene, self.layout, target)
                        .is_some_and(|input| input.action == ControlAction::Dialog(DialogRole::Reject)))
        }) {
            self.focus = *id;
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "accessibility IDs must remain distinct across rebuilds so stale actions cannot target new nodes"
    )]
    pub(super) fn id(&mut self, key: Key) -> NodeId {
        let id = self.previous_ids.get(&key).copied().unwrap_or_else(|| {
            *self.next_id = self
                .next_id
                .checked_add(1)
                .expect("accessibility node IDs exhausted");
            NodeId(*self.next_id)
        });
        self.ids.insert(key, id);
        id
    }

    fn attached_button_group(
        &mut self,
        node: &Node,
        path: &[usize],
        row: Option<(RowKey, usize)>,
    ) -> Option<NodeId> {
        let member = node.button_view().group.as_ref()?;
        let component = member.component_path(path)?;
        let mut key = Key::element(
            node,
            component,
            row.filter(|(_, depth)| *depth <= component.len()),
        );
        key.mounted_item = self
            .scene
            .at_path(component)
            .and_then(Node::mounted_item)
            .map(xrack_runtime::MountedItem::id);
        key.kind = "AttachedButtonGroup";
        key.id = Some(member.group.key.clone());
        if let Some(&id) = self.ids.get(&key) {
            return Some(id);
        }
        let id = self.id(key);
        let mut group = AccessibleNode::new(if member.group.exclusive {
            Role::RadioGroup
        } else {
            Role::Group
        });
        if !member.group.name.is_empty() {
            group.set_label(member.group.name.as_str());
        }
        if !member.group.enabled {
            group.set_disabled();
        }
        self.nodes.push((id, group));
        self.radio_groups.push(id);
        Some(id)
    }

    pub(super) fn children(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &mut Vec<usize>,
        row: Option<(RowKey, usize)>,
        view: Option<ItemKind>,
        siblings: &mut Vec<NodeId>,
    ) -> Vec<NodeId> {
        if node.kind == ItemKind::SplitHandle {
            return Vec::new();
        }
        let mut headings = item.list_section_headers().iter().peekable();
        let mut children = Vec::new();
        for index in xrack_layout::child_reading_order(node) {
            while let Some(heading) = headings.next_if(|heading| {
                node.list_view()
                    .metrics
                    .is_some_and(|list| heading.first_row <= list.first_row + index)
            }) {
                children.extend(self.list_section_heading(node, item, path, row, heading));
            }
            let Some((child, layout)) = node.child_at(index).zip(item.child_at(index)) else {
                continue;
            };
            if is_window_overlay(child.kind)
                || child.kind == ItemKind::CalendarCells
                || child.is_control_part()
            {
                continue;
            }
            path.push(index);
            let mut id = self.visit(child, layout, path, row, view);
            if let Some(content) = id
                && node.kind == ItemKind::TableRow
                && child.boolean("table-delegate-cell", false)
            {
                id = self
                    .table_delegate_cell(child, layout, path, row, content)
                    .or(id);
            }
            path.pop();
            if self.ios
                && node.kind == ItemKind::SwipeDelegate
                && matches!(child.kind, ItemKind::SwipeLeft | ItemKind::SwipeRight)
            {
                siblings.extend(id);
            } else {
                children.extend(id);
            }
        }
        for heading in headings {
            children.extend(self.list_section_heading(node, item, path, row, heading));
        }
        children
    }

    fn list_section_heading(
        &mut self,
        node: &Node,
        layout: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
        heading: &xrack_layout::ListSectionHeader,
    ) -> Option<NodeId> {
        let rect = layout.visible_window_bounds(heading.bounds.intersect(layout.bounds));
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let mut key = Key::element(node, path, row);
        key.kind = "ListSectionHeading";
        key.row_option = Some(heading.key);
        let id = self.id(key);
        let mut accessible = AccessibleNode::new(Role::Heading);
        let label = heading
            .content()
            .and_then(|(node, _)| node.text("accessible-name"))
            .filter(|label| !label.is_empty())
            .unwrap_or(&heading.label);
        accessible.set_label(label);
        accessible.set_bounds(bounds(rect, self.scale));
        self.nodes.push((id, accessible));
        Some(id)
    }

    fn table_delegate_cell(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        row: Option<(RowKey, usize)>,
        content: NodeId,
    ) -> Option<NodeId> {
        let [table @ .., slot, 0, column] = path else {
            return None;
        };
        let row_index = self.scene.at_path(table)?.row_for_slot(*slot)?;
        let visual = self
            .layout
            .at_path(table)?
            .table
            .as_ref()?
            .visual_index(*column)?;
        let mut key = Key::element(node, path, row);
        key.kind = "TableDelegateCell";
        let id = self.id(key);
        let mut cell = AccessibleNode::new(Role::Cell);
        cell.set_bounds(bounds(item.visible_window_bounds(item.bounds), self.scale));
        cell.set_row_index(row_index);
        cell.set_column_index(visual);
        cell.set_selected(node.boolean("table-selected", false));
        cell.set_children(vec![content]);
        self.nodes.push((id, cell));
        Some(id)
    }

    pub(super) fn visit(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &mut Vec<usize>,
        row: Option<(RowKey, usize)>,
        view: Option<ItemKind>,
    ) -> Option<NodeId> {
        if !node.scene_texture_only() || (node.kind.is_spatial() && node.kind != ItemKind::Item2D) {
            return self.visit_node(node, item, path, row, view);
        }
        let active = if node.kind == ItemKind::Item2D {
            xrack_layout::spatial_item_active(self.scene, self.layout, path)
        } else {
            let name = node.text("texture-source")?;
            xrack_layout::scene_texture_source_active(self.scene, self.layout, path, name)
        };
        if !active {
            return None;
        }
        // Keep the controls' semantics and actions. Their layout rectangles
        // are in texture coordinates and have no single window location.
        let start = self.nodes.len();
        let result = self.visit_node(node, item, path, row, view);
        for (_, accessible) in &mut self.nodes[start..] {
            accessible.clear_bounds();
        }
        result
    }

    fn visit_node(
        &mut self,
        node: &Node,
        item: &LayoutNode,
        path: &mut Vec<usize>,
        row: Option<(RowKey, usize)>,
        view: Option<ItemKind>,
    ) -> Option<NodeId> {
        if semantics::ignored(node) {
            return None;
        }
        let rect = item.visible_window_bounds(
            item.tab_header
                .or_else(|| item.visible.then_some(item.bounds))?,
        );
        let has_bounds = rect.width > 0.0 && rect.height > 0.0;
        if !has_bounds
            && !node.kind.is_spatial()
            && !item.allows_overflow()
            && !(node.kind == ItemKind::Tab && item.visible)
            || matches!(
                node.kind,
                ItemKind::Tooltip | ItemKind::StandardListItem | ItemKind::ScrollIndicator
            )
            || node.kind == ItemKind::ScrollBar && item.scroll_control_geometry(node).is_none()
            || matches!(node.kind, ItemKind::SwipeLeft | ItemKind::SwipeRight) && !item.enabled
        {
            return None;
        }
        let row = node
            .routing_row_key()
            .filter(|_| !path.is_empty())
            .map(|key| (key, path.len()))
            .or(row);
        let split = (node.kind == ItemKind::SplitHandle)
            .then(|| self.layout.split_handle_range(path))
            .flatten();
        let page_count = node
            .kind
            .is_indexed_selector()
            .then(|| page_indicator_count(node));
        if page_count == Some(0) {
            return None;
        }
        let page_adjustments = [Action::Increment, Action::Decrement].map(|action| {
            page_count.is_some()
                && item.enabled
                && adjustment(self.input, self.scene, path, node, action).is_some()
        });
        let heading = match node.kind {
            ItemKind::Text | ItemKind::Label => node
                .int("accessible-heading-level")
                .filter(|level| (1..=6).contains(level))
                .and_then(|level| {
                    ["accessible-name", "text"]
                        .into_iter()
                        .filter_map(|name| node.text(name))
                        .find(|text| !text.trim().is_empty())
                        // AccessKit levels are zero-based.
                        .map(|text| ((level - 1) as usize, text))
                }),
            _ => None,
        };
        let role = match (self.ios, node.kind) {
            _ if heading.is_some() => Role::Heading,
            (true, ItemKind::Tumbler) => Role::SpinButton,
            (_, kind) if kind.is_indexed_selector() && page_adjustments.contains(&true) => {
                Role::SpinButton
            }
            // AccessKit maps SpinButton to UIKit's Adjustable trait.
            (true, ItemKind::PathView)
                if item
                    .tumbler
                    .as_ref()
                    .is_some_and(|wheel| wheel.selected.is_some()) =>
            {
                Role::SpinButton
            }
            // UIKit's AccessKit adapter derives Adjustable from the slider role.
            (true, ItemKind::SplitHandle)
                if item.enabled
                    && split.is_some_and(|range| range.can_increase() || range.can_decrease()) =>
            {
                Role::Slider
            }
            (true, ItemKind::SplitHandle) => Role::Splitter,
            _ => role(node, view),
        };
        let primary_pane = split.and_then(|split| {
            let mut pane_path = path.clone();
            *pane_path.last_mut()? = split.leading_pane;
            Some((self.scene.at_path(&pane_path)?, pane_path))
        });
        let child_view = match node.kind {
            ItemKind::ListView
            | ItemKind::GridView
            | ItemKind::StandardListView
            | ItemKind::TreeView
            | ItemKind::TableView => Some(node.kind),
            _ => view,
        };
        let first_child_node = self.nodes.len();
        let mut siblings = Vec::new();
        let mut children = self.children(node, item, path, row, child_view, &mut siblings);
        let ios_context_container = self.ios
            && node.kind == ItemKind::ContextMenuArea
            && self.nodes[first_child_node..]
                .iter()
                .any(|(_, child)| child.supports_action(Action::ShowContextMenu));
        if node.link_document().is_some() {
            children.extend(self.text_links(node, item, path, row));
        }
        let ios_tree_controls = self.ios
            && role == Role::TreeItem
            && self.nodes[first_child_node..].iter().any(|(_, child)| {
                [Action::Focus, Action::Click, Action::CustomAction]
                    .into_iter()
                    .any(|action| child.supports_action(action))
            });
        let label = heading
            .map(|(_, label)| label)
            .or_else(|| node.text("accessible-name"))
            .or_else(|| {
                primary_pane
                    .as_ref()
                    .and_then(|(pane, _)| pane.text("accessible-name"))
            })
            .or_else(|| match role {
                Role::Button | Role::CheckBox | Role::Switch | Role::RadioButton => {
                    Some(button_text(node))
                }
                Role::Tab if node.kind == ItemKind::TabButton => node.text("text"),
                Role::Group if node.kind == ItemKind::Calendar => Some("Calendar"),
                Role::Group if self.ios && node.kind == ItemKind::SwipeView => Some("Pages"),
                _ if page_count.is_some() => Some("Pages"),
                Role::Group if node.kind == ItemKind::MonthGrid => Some("Month grid"),
                Role::Group if node.kind == ItemKind::DayOfWeekRow => Some("Days of week"),
                Role::Group if node.kind == ItemKind::WeekNumberColumn => Some("Week numbers"),
                Role::Group if node.kind == ItemKind::StyledText => node.text("text"),
                Role::Group
                    if matches!(
                        node.kind,
                        ItemKind::GroupBox | ItemKind::Expander | ItemKind::Page
                    ) =>
                {
                    node.text("title")
                }
                Role::ProgressIndicator if node.kind == ItemKind::BusyIndicator => Some("Loading"),
                Role::ProgressIndicator => Some("Progress"),
                Role::ScrollBar => Some("Scroll bar"),
                Role::SpinButton if node.kind == ItemKind::PathView => Some("Path selection"),
                Role::ListBoxOption if view == Some(ItemKind::StandardListView) => {
                    node.children.first().and_then(|label| label.text("text"))
                }
                Role::ListItem if view == Some(ItemKind::GridView) => node
                    .children
                    .first()
                    .and_then(|delegate| delegate.text("accessible-name")),
                Role::Dialog | Role::MenuItem | Role::RadioGroup | Role::Tab => node.text("title"),
                Role::TreeItem if self.ios || cfg!(target_os = "android") => {
                    visible_tree_label(node, item)
                }
                Role::Cell => node.text("text"),
                _ => None,
            })
            .filter(|label| !label.is_empty());
        let description = node.text("accessible-description");
        if role == Role::Group
            && children.is_empty()
            && label.is_none()
            && description.is_none()
            && !node.group_checkable()
            && node.kind != ItemKind::Expander
        {
            return None;
        }

        let mut key = Key::element(node, path, row);
        // A divider can keep its scene slot when its neighbor or axis changes.
        key.split_handle = split.map(|split| {
            (
                split.trailing_pane,
                split.orientation == Orientation::Vertical,
            )
        });
        let id = self.id(key);
        let mut accessible = AccessibleNode::new(role);
        if matches!(
            node.kind.behavior(),
            xrack_runtime::ControlBehavior::ListSelection
        ) && node.list_view().selection.is_some()
        {
            accessible.set_multiselectable();
        }
        if let Some(group) = self.attached_button_group(node, path, row) {
            accessible.set_member_of(group);
        }
        if has_bounds {
            accessible.set_bounds(bounds(rect, self.scale));
        }
        if let Some(label) = label {
            accessible.set_label(label);
        } else if let Some(split) = split {
            accessible.set_label(format!("Pane divider {}", split.leading_pane + 1));
        }
        if let Some(description) = description {
            accessible.set_description(description);
        }
        if !item.enabled {
            accessible.set_disabled();
        }
        if self.ios
            && role == Role::Dialog
            && let Some(label) = label
        {
            let title = item.visible_window_bounds(Rect {
                height: item.dialog_title_height(node),
                ..item.bounds
            });
            if title.width > 0.0 && title.height > 0.0 {
                let mut key = Key::element(node, path, row);
                key.kind = "ModalTitle";
                let title_id = self.id(key);
                let mut heading = AccessibleNode::new(Role::Heading);
                heading.set_label(label);
                heading.set_bounds(bounds(title, self.scale));
                if let Some(description) = description {
                    heading.set_description(description);
                }
                accessible.clear_label();
                accessible.clear_description();
                self.nodes.push((title_id, heading));
                children.insert(0, title_id);
            }
        }
        if is_calendar_control(node.kind) {
            let calendar = CalendarState::from_node(node);
            if !self.ios && (!calendar.fixed_month || calendar.allows(calendar.selected)) {
                accessible.set_value(calendar.selected.to_string());
            }
            children.extend(self.calendar_parts(node, item, path, row));
        } else if matches!(
            node.kind,
            ItemKind::DayOfWeekRow | ItemKind::WeekNumberColumn
        ) {
            children.extend(self.calendar_labels(node, item, path, row));
        }

        let element = AccessibleItem {
            node,
            item,
            path,
            row,
            role,
            split,
            id,
        };
        let has_row_header = self.describe_role(
            element,
            RoleInfo {
                view,
                heading,
                description,
                page_count,
                primary_pane,
            },
            &mut accessible,
            &mut children,
        );

        if let Some(hint) = self.input.table_cell_validation_hint(node, path) {
            accessible.set_invalid(Invalid::True);
            if accessible.description().is_none() {
                accessible.set_description(hint);
            }
        }
        let ios_cell_editing = self.ios && self.input.table_cell_editing(path);
        if ios_cell_editing {
            accessible.set_role(Role::TextInput);
            accessible.set_value(self.input.editor_value(node).as_ref());

            if node.text("accessible-name").is_none() {
                let column_title = if let [table @ .., _, 0, column] = path.as_slice() {
                    self.scene
                        .at_path(table)
                        .and_then(|node| node.table_view().header.as_ref())
                        .and_then(|header| header.columns.get(*column))
                        .and_then(|column| column.text("title"))
                        .filter(|title| !title.is_empty())
                } else {
                    None
                };
                accessible.set_label(
                    column_title
                        .map_or_else(|| "Cell editor".into(), |title| format!("{title} editor")),
                );
            }
        }

        let text_editor = if supports_ranges(node) || ios_cell_editing {
            let editor = self.input.displayed_editor(node, path);
            let scale = self.scale;
            let text_system = self.text_system;
            let input = self.input;
            let allocate = |start, value: &str| {
                let mut key = Key::element(node, path, row);
                key.text_run = Some((start, value.into()));
                self.id(key)
            };
            let (document, runs) = if node.selectable_styled_text() {
                project_styled_text(node, item, path, scale, text_system, allocate)
            } else {
                project_text(
                    node,
                    item.bounds,
                    path,
                    input,
                    (
                        scale,
                        item.world_transform(),
                        item.layout_direction_override(),
                        item.clip,
                    ),
                    text_system,
                    allocate,
                )
            };
            children.extend(runs.iter().map(|(id, _)| *id));
            self.nodes.extend(runs);
            let selection_available = if let Some(client) = node.text_client() {
                accessible.set_text_selection(document.selection_at(
                    client.anchor,
                    xrack_layout::TextPosition {
                        offset: client.focus,
                        trailing: false,
                    },
                ));
                !client.composing
            } else if let Some(editor) = editor {
                let text = accessible_text_value(node, input, path);
                accessible.set_text_selection(document.selection(editor, &text));
                editor.preedit.is_empty()
                    || cfg!(target_os = "android") && editor.has_committed_suggestion(&text)
            } else {
                true
            };
            self.documents.insert(id, document);
            selection_available
        } else {
            false
        };
        if node.group_checkable() || node.kind == ItemKind::Expander {
            if self.ios {
                // The header carries the group name and UIKit traverses the controls below it.
                accessible.clear_label();
                accessible.clear_description();
            }
            if let Some(toggle) = self.group_toggle(node, item, path, row) {
                children.insert(0, toggle);
            }
        }
        // UIKit traverses controls inside these containers individually.
        let ios_container = self.ios
            && (matches!(role, Role::Dialog | Role::Table | Role::TabList)
                || matches!(
                    node.kind,
                    ItemKind::FocusScope
                        | ItemKind::Loader
                        | ItemKind::StackView
                        | ItemKind::SwipeView
                )
                || is_calendar_control(node.kind)
                || ios_context_container
                || has_row_header)
            && !children.is_empty();

        self.register_actions(
            element,
            Actions {
                accessible: &mut accessible,
                children: &mut children,
                siblings: &mut siblings,
                text_editor,
                ios_container,
                ios_cell_editing,
                page_adjustments,
            },
        );
        if self.ios
            && matches!(accessible.role(), Role::Slider | Role::SpinButton)
            && !accessible.supports_action(Action::Increment)
            && !accessible.supports_action(Action::Decrement)
        {
            // UIKit derives its Adjustable trait from the role. The element
            // keeps its name, value and any independent editing actions.
            accessible.set_role(Role::Group);
        }
        if self.ios && role == Role::TabList {
            self.forward_tab_scroll(first_child_node, id, path, &accessible);
        }
        if let Some(close) = self.tab_close_button(node, item, path, row) {
            children.insert(0, close);
        }
        if self.ios
            && (matches!(role, Role::Table | Role::TabList | Role::Tab)
                || role == Role::Row && view == Some(ItemKind::TableView) && !has_row_header
                || ios_tree_controls)
        {
            // UIKit traverses the controls alongside their selectable container.
            siblings.append(&mut children);
        }
        let spoken_label = match role {
            Role::Label => accessible.value().or_else(|| accessible.label()),
            _ => accessible.label(),
        }
        .map(str::trim);
        if self.ios
            && has_bounds
            && accessible.description().is_none()
            && (spoken_label.is_some_and(|label| !label.is_empty())
                || accessible.supports_action(Action::Focus)
                || accessible.supports_action(Action::Click))
            && let Some(hint) = tooltip_text(node)
            && spoken_label != Some(hint)
        {
            accessible.set_description(hint);
        }
        accessible.set_children(children);
        if ios_list_kind(node.kind) && node.list_view().metrics.is_some() {
            self.lists.push(id);
        }
        self.labels.record(node, self.nodes.len());
        self.nodes.push((id, accessible));
        let refresh = (self.ios && node.boolean("pull-to-refresh", false))
            .then(|| self.input.refresh_viewport(self.scene, self.layout, path));
        if siblings.is_empty() {
            if let Some(refresh) = refresh {
                self.refresh_viewports.insert(id, refresh);
            }
            return Some(id);
        }
        let mut key = Key::element(node, path, row);
        key.kind = match role {
            Role::Table => "TableGroup",
            Role::Row => "TableRowGroup",
            Role::TreeItem => "TreeRowGroup",
            Role::TabList => "TabListGroup",
            Role::Tab => "TabGroup",
            Role::Button if node.kind == ItemKind::SwipeDelegate => "SwipeDelegateGroup",
            _ => "SearchFieldGroup",
        };
        let group_id = self.id(key);
        let mut group = AccessibleNode::new(Role::Group);
        siblings.insert(0, id);
        group.set_children(siblings);
        self.nodes.push((group_id, group));
        if let Some(refresh) = refresh {
            self.refresh_viewports.insert(group_id, refresh);
        }
        Some(group_id)
    }
}

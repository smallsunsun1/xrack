//! Report roles, descriptions, and accessible control values.

use super::*;

impl Builder<'_> {
    /// Return whether a table row has a dedicated spoken header.
    pub(super) fn describe_role(
        &mut self,
        element: AccessibleItem<'_>,
        info: RoleInfo<'_>,
        accessible: &mut AccessibleNode,
        children: &mut Vec<NodeId>,
    ) -> bool {
        let AccessibleItem {
            node,
            item,
            path,
            row,
            role,
            split,
            ..
        } = element;
        let RoleInfo {
            view,
            heading,
            description,
            page_count,
            primary_pane,
        } = info;

        let mut has_row_header = false;
        if node.boolean("pull-to-refresh", false) && node.boolean("refreshing", false) {
            accessible.set_busy();
        }
        match role {
            Role::Group | Role::SpinButton if let Some(count) = page_count => {
                if let Some(index) = page_indicator_index(node) {
                    accessible.set_value(format!("Page {} of {count}", index + 1));
                    if role == Role::SpinButton {
                        accessible.set_numeric_value((index + 1) as f64);
                    }
                } else {
                    accessible.set_value("No page selected");
                }
                if role == Role::SpinButton {
                    accessible.set_min_numeric_value(1.0);
                    accessible.set_max_numeric_value(count as f64);
                    accessible.set_numeric_value_step(1.0);
                }
            }
            Role::Label | Role::Heading => {
                let text = if let Some((level, label)) = heading {
                    accessible.set_level(level);
                    label
                } else {
                    let text = node.text("text").unwrap_or_default();
                    accessible.set_value(text);
                    text
                };
                if !text.trim().is_empty() {
                    match node.properties.get("accessible-live") {
                        Some(xrack_runtime::PropertyRef::AccessibleLive(
                            AccessibleLive::Polite,
                        )) => {
                            accessible.set_live(Live::Polite);
                        }
                        Some(xrack_runtime::PropertyRef::AccessibleLive(
                            AccessibleLive::Assertive,
                        )) => {
                            accessible.set_live(Live::Assertive);
                        }
                        _ => {}
                    }
                }
            }
            Role::CheckBox | Role::Switch | Role::RadioButton | Role::Button => {
                let state = xrack_layout::semantics::checked(self.scene, path, node);
                if let Some(value) = state {
                    accessible.set_toggled(match value {
                        CheckState::Unchecked => Toggled::False,
                        CheckState::PartiallyChecked => Toggled::Mixed,
                        CheckState::Checked => Toggled::True,
                    });
                }
                let checked = state == Some(CheckState::Checked);
                if node.kind == ItemKind::DelayButton {
                    let confirmation = self
                        .input
                        .delay_accessibility()
                        .filter(|(target, _)| target.path.as_slice() == path)
                        .map(|(_, ready)| ready);
                    let hint = match (checked, confirmation) {
                        (true, _) => "Activate to reset.",
                        (false, Some(true)) => "Ready. Activate again to confirm.",
                        (false, Some(false)) => {
                            "Waiting for the confirmation delay. An early activation cancels."
                        }
                        (false, None) => "Activate to start the confirmation delay.",
                    };
                    accessible.set_description(
                        description
                            .map_or_else(|| hint.to_owned(), |text| format!("{text} {hint}")),
                    );
                    if confirmation.is_some() && !checked {
                        let mut key = Key::element(node, path, row);
                        key.kind = "DelayConfirmationStatus";
                        let id = self.id(key);
                        let mut status = AccessibleNode::new(Role::Status);
                        status.set_label(hint);
                        status.set_live(Live::Polite);
                        self.nodes.push((id, status));
                        children.push(id);
                    }
                }
            }
            Role::Dialog if node.is_modal() => accessible.set_modal(),
            Role::MenuItem => accessible.set_expanded(self.input.menu_header_open(path)),
            Role::Tab if node.kind == ItemKind::TabButton => {
                accessible.set_selected(path.split_last().is_some_and(|(&index, parent)| {
                    self.scene.at_path(parent).and_then(group_index) == Some(index)
                }));
            }
            Role::Tab => accessible.set_selected(item.visible),
            Role::TabList if node.kind == ItemKind::TabBar => accessible.set_clips_children(),
            Role::ListBox | Role::List
                if matches!(
                    node.kind.behavior(),
                    xrack_runtime::ControlBehavior::ListSelection
                ) =>
            {
                if let Some(list) = node.list_view().metrics {
                    accessible.set_size_of_set(list.row_count);
                    if node.kind == ItemKind::GridView {
                        let columns = item.grid_view_columns(node);
                        accessible.set_row_count(list.row_count.div_ceil(columns));
                        accessible.set_column_count(columns);
                    }
                }
            }
            Role::ListBoxOption | Role::ListItem
                if matches!(view, Some(ItemKind::StandardListView | ItemKind::GridView)) =>
            {
                accessible.set_selected(node.boolean("selected", false));
                if let Some((&slot, parent)) = path.split_last()
                    && let Some(list) = self
                        .scene
                        .at_path(parent)
                        .and_then(|node| node.list_view().metrics)
                {
                    let index = list.first_row + slot;
                    accessible.set_position_in_set(index);
                    if view == Some(ItemKind::GridView)
                        && let Some(columns) = self
                            .layout
                            .at_path(parent)
                            .zip(self.scene.at_path(parent))
                            .map(|(layout, view)| layout.grid_view_columns(view))
                    {
                        accessible.set_row_index(index / columns);
                        accessible.set_column_index(index % columns);
                    }
                }
            }
            Role::Tree => {
                if node.boolean("multi-select", false) {
                    accessible.set_multiselectable();
                }
                if let Some(list) = node.list_view().metrics {
                    accessible.set_size_of_set(list.row_count);
                }
            }
            Role::ListItem | Role::TreeItem | Role::Row => {
                accessible.set_selected(node.boolean("selected", false));
                if let Some((&slot, parent)) = path.split_last()
                    && let Some(row_index) = self
                        .scene
                        .at_path(parent)
                        .and_then(|view| view.row_for_slot(slot))
                {
                    if role == Role::Row && view == Some(ItemKind::TableView) {
                        accessible.set_row_index(row_index);
                        if let Some(header) = self.table_row_header(node, path, row, row_index) {
                            children.insert(0, header);
                            has_row_header = true;
                        }
                    } else if role == Role::TreeItem
                        || role == Role::ListItem && view == Some(ItemKind::ListView)
                    {
                        accessible.set_position_in_set(row_index);
                    }
                }
                if node.boolean("tree-has-children", false) {
                    let expanded = node.boolean("tree-expanded", false);
                    accessible.set_expanded(expanded);
                    if self.ios && role == Role::TreeItem {
                        accessible.set_value(if expanded { "Expanded" } else { "Collapsed" });
                    }
                }
            }
            Role::Table => {
                if node.boolean("multi-select", false) {
                    accessible.set_multiselectable();
                }
                if let Some(list) = node.list_view().metrics {
                    accessible.set_row_count(list.row_count);
                }
                if let Some(geometry) = &item.table {
                    accessible.set_column_count(geometry.visible_column_count());
                    children.splice(..0, self.table_headers(node, item, path, row));
                }
            }
            Role::Cell if view == Some(ItemKind::TableView) => {
                if let [table @ .., slot, 0, column] = path
                    && let Some(row_index) = self
                        .scene
                        .at_path(table)
                        .and_then(|table| table.row_for_slot(*slot))
                {
                    accessible.set_row_index(row_index);
                    if let Some(visual) = self
                        .layout
                        .at_path(table)
                        .and_then(|item| item.table.as_ref())
                        .and_then(|geometry| geometry.visible_column_index(*column))
                    {
                        accessible.set_column_index(visual);
                    }
                }
                accessible.set_selected(node.boolean("table-selected", false));
                if node.cell_view().editor.is_some() {
                    if self.input.table_cell_editing(path) {
                        accessible.set_value(self.input.editor_value(node).into_owned());
                    } else {
                        accessible.set_value(node.text("text").unwrap_or_default());
                    }
                }
            }
            Role::Splitter | Role::Slider if node.kind == ItemKind::SplitHandle => {
                if let Some(split) = split {
                    if role == Role::Slider {
                        accessible.set_role_description("splitter");
                    }
                    // The splitter itself runs perpendicular to the resize axis.
                    accessible.set_orientation(match split.orientation {
                        Orientation::Horizontal => accesskit::Orientation::Vertical,
                        Orientation::Vertical => accesskit::Orientation::Horizontal,
                    });
                    accessible.set_numeric_value(split.value);
                    accessible.set_min_numeric_value(split.minimum);
                    accessible.set_max_numeric_value(split.maximum);
                    accessible.set_numeric_value_step(SplitHandleRange::STEP);
                    if !item.enabled {
                        accessible.set_read_only();
                    }
                    if let Some((pane, path)) = &primary_pane
                        && let Some(&id) =
                            self.ids
                                .get(&Key::element(pane, path, overlay_row(self.scene, path)))
                    {
                        accessible.set_controls(vec![id]);
                    }
                }
            }
            _ => self.describe_control_value(role, node, item, path, accessible),
        }

        has_row_header
    }

    // Keep value formatting independent from focus, routes and child order.
    fn describe_control_value(
        &self,
        role: Role,
        node: &Node,
        item: &LayoutNode,
        path: &[usize],
        accessible: &mut AccessibleNode,
    ) {
        match role {
            Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::PasswordInput => {
                if let Some(client) = node.text_client() {
                    accessible.set_value(client.text.to_string());
                    if client.read_only {
                        accessible.set_read_only();
                    }
                    return;
                }
                if role != Role::PasswordInput {
                    accessible.set_value(text_input_value(node));
                }
                if let Some(placeholder) = node.text("placeholder-text") {
                    accessible.set_placeholder(placeholder);
                }
                if node.text_read_only() {
                    accessible.set_read_only();
                }
                if node.kind == ItemKind::SearchField {
                    accessible.set_has_popup(HasPopup::Listbox);
                    accessible.set_expanded(self.input.choice_is_open_for(path));
                }
            }
            Role::ComboBox | Role::EditableComboBox => {
                if !node.is_password() {
                    accessible.set_value(if combo_editable(node) {
                        text_input_value(node)
                    } else {
                        combo_text(node)
                    });
                }
                accessible.set_expanded(self.input.choice_is_open_for(path));
            }
            Role::ProgressIndicator => {
                let bounds = (node.kind == ItemKind::ProgressIndicator)
                    .then(|| xrack_runtime::ProgressRange::from_node(node));
                accessible.set_min_numeric_value(bounds.map_or(0.0, |bounds| bounds.minimum));
                accessible.set_max_numeric_value(bounds.map_or(1.0, |bounds| bounds.maximum));
                match indicator_state(node) {
                    Some(IndicatorState::Determinate(position)) => {
                        accessible
                            .set_numeric_value(bounds.map_or(position, |bounds| bounds.value));
                        if self.ios {
                            #[cfg(target_os = "ios")]
                            let value = crate::ios::progress_value(position);
                            #[cfg(not(target_os = "ios"))]
                            let value = format!("{:.0}%", position * 100.0);
                            accessible.set_value(value);
                        }
                    }
                    Some(IndicatorState::Indeterminate) => accessible.set_busy(),
                    _ => {}
                }
            }
            Role::ListBox | Role::SpinButton
                if matches!(
                    node.kind.behavior(),
                    xrack_runtime::ControlBehavior::WheelSelection
                ) =>
            {
                let wheel = Tumbler::from_node(node);
                if let Some(value) = wheel.selected().and_then(|index| wheel.label(index)) {
                    accessible.set_value(value);
                }
            }
            Role::SpinButton => {
                if node.kind == ItemKind::DoubleSpinBox {
                    let range = DecimalSpinRange::from_node(node);
                    let (min, max) = range.limits();
                    accessible.set_min_numeric_value(min);
                    accessible.set_max_numeric_value(max);
                    accessible.set_numeric_value(range.value());
                    accessible.set_numeric_value_step(range.step());
                } else {
                    let min = node.int("minimum").unwrap_or(0);
                    let max = node.int("maximum").unwrap_or(100).max(min);
                    let value = SpinRange::from_node(node).value();
                    let step = node.int("step-size").unwrap_or(1).max(0);
                    // Numeric fields in AccessKit are f64. Never expose a
                    // rounded integer in place of the actual value or limit.
                    if let Some(n) = exact_numeric(min) {
                        accessible.set_min_numeric_value(n);
                    }
                    if let Some(n) = exact_numeric(max) {
                        accessible.set_max_numeric_value(n);
                    }
                    if let Some(n) = exact_numeric(value) {
                        accessible.set_numeric_value(n);
                    }
                    if let Some(n) = exact_numeric(step) {
                        accessible.set_numeric_value_step(n);
                    }
                }
                if spin_editable(node) && self.input.is_focused(path) {
                    accessible.set_value(self.input.editor_value(node).into_owned());
                } else if self.ios || accessible.numeric_value().is_none() {
                    accessible.set_value(spin_text(node));
                }
                if node.boolean("read-only", false) {
                    accessible.set_read_only();
                }
            }
            Role::ScrollBar => {
                if let Some(bar) = item.scroll_control_geometry(node) {
                    let (value, maximum, step, page) = if node.scroll_target().is_none() {
                        let range = ScrollBarRange::from_node(node);
                        (range.position, range.maximum(), range.step, range.size)
                    } else {
                        (
                            f64::from(bar.scroll.offset),
                            f64::from(bar.scroll.max_offset),
                            f64::from(bar.step),
                            f64::from(bar.page),
                        )
                    };
                    accessible.set_orientation(match bar.orientation {
                        Orientation::Horizontal => accesskit::Orientation::Horizontal,
                        Orientation::Vertical => accesskit::Orientation::Vertical,
                    });
                    accessible.set_min_numeric_value(0.0);
                    accessible.set_max_numeric_value(maximum);
                    accessible.set_numeric_value(value);
                    accessible.set_numeric_value_step(step);
                    accessible.set_numeric_value_jump(page);
                    if self.ios && node.scroll_target().is_some() {
                        // Format viewport offsets at their original layout precision.
                        accessible.set_value(bar.scroll.offset.to_string());
                    }
                    if !node.boolean("interactive", true) || maximum == 0.0 {
                        accessible.set_read_only();
                    }
                }
            }
            Role::Slider if node.kind == ItemKind::CustomItem => {
                let range = SliderRange::from_node(node);
                accessible.set_min_numeric_value(range.minimum());
                accessible.set_max_numeric_value(range.maximum());
                accessible.set_numeric_value(range.value());
                accessible.set_numeric_value_step(range.step());
            }
            Role::Slider => {
                let range_node = if node.kind == ItemKind::RangeThumb {
                    self.scene
                        .at_path(&path[..path.len().saturating_sub(1)])
                        .unwrap_or(node)
                } else {
                    node
                };
                let min = range_node.number("minimum").unwrap_or(0.0);
                let max = range_node.number("maximum").unwrap_or(100.0).max(min);
                let (min, max, value) = if node.kind == ItemKind::RangeThumb {
                    let index = path.last().copied().unwrap_or(0).min(1);
                    accessible.set_label(if index == 0 {
                        "Lower value"
                    } else {
                        "Upper value"
                    });
                    let [lower, upper] = SliderInterval::from_node(range_node).values();
                    if index == 0 {
                        (min, upper, lower)
                    } else {
                        (lower, max, upper)
                    }
                } else {
                    (min, max, SliderRange::from_node(node).value())
                };
                accessible.set_min_numeric_value(min);
                accessible.set_max_numeric_value(max);
                accessible.set_numeric_value(value);
                accessible
                    .set_numeric_value_step(range_node.number("step").unwrap_or(1.0).max(0.0));
            }
            _ => {}
        }
    }
}

pub(super) fn role(node: &Node, view: Option<ItemKind>) -> Role {
    use xrack_layout::semantics::Role as ItemRole;
    match semantics::role(node, view) {
        // AccessKit's Windows range provider treats Splitter as read-only.
        ItemRole::Splitter if cfg!(target_os = "windows") => Role::Slider,
        ItemRole::Button => Role::Button,
        ItemRole::Cell => Role::Cell,
        ItemRole::CheckBox => Role::CheckBox,
        ItemRole::ComboBox => Role::ComboBox,
        ItemRole::Dialog => Role::Dialog,
        ItemRole::EditableComboBox => Role::EditableComboBox,
        ItemRole::Group => Role::Group,
        ItemRole::Image => Role::Image,
        ItemRole::Label => Role::Label,
        ItemRole::List => Role::List,
        ItemRole::ListBox => Role::ListBox,
        ItemRole::ListBoxOption => Role::ListBoxOption,
        ItemRole::ListItem => Role::ListItem,
        ItemRole::MenuBar => Role::MenuBar,
        ItemRole::MenuItem => Role::MenuItem,
        ItemRole::MultilineTextInput => Role::MultilineTextInput,
        ItemRole::PasswordInput => Role::PasswordInput,
        ItemRole::ProgressIndicator => Role::ProgressIndicator,
        ItemRole::RadioButton => Role::RadioButton,
        ItemRole::RadioGroup => Role::RadioGroup,
        ItemRole::Row => Role::Row,
        ItemRole::ScrollBar => Role::ScrollBar,
        ItemRole::ScrollView => Role::ScrollView,
        ItemRole::SearchInput => Role::SearchInput,
        ItemRole::Slider => Role::Slider,
        ItemRole::SpinButton => Role::SpinButton,
        ItemRole::Splitter => Role::Splitter,
        ItemRole::Switch => Role::Switch,
        ItemRole::Tab => Role::Tab,
        ItemRole::TabList => Role::TabList,
        ItemRole::Table => Role::Table,
        ItemRole::TextInput => Role::TextInput,
        ItemRole::Toolbar => Role::Toolbar,
        ItemRole::Tree => Role::Tree,
        ItemRole::TreeItem => Role::TreeItem,
    }
}

pub(super) fn mirrored_scroll(item: &LayoutNode) -> bool {
    item.attached_scroll_geometry()
        .is_some_and(|bar| bar.reversed())
        || item.scroll_axis_reversed(Orientation::Horizontal)
}

use super::*;
use xrack_syntax::property::PropertyId as Prop;

pub(super) fn element_children(op: OperationRef<'_>) -> impl Iterator<Item = OperationRef<'_>> {
    op.children()
        .filter(|op| matches!(op.kind(), OperationKind::Element | OperationKind::Instance))
}

pub(super) fn has_virtual_rows(element: OperationRef<'_>) -> bool {
    matches!(
        element.item_kind(),
        Some(
            ItemKind::ListView
                | ItemKind::GridView
                | ItemKind::StandardListView
                | ItemKind::TableView
                | ItemKind::StandardTableView
                | ItemKind::TreeView
        )
    )
}

pub(super) fn has_list_visibility(element: OperationRef<'_>) -> bool {
    matches!(
        element.item_kind(),
        Some(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
    ) && element
        .children_of(OperationKind::Bind)
        .any(|binding| binding.property_id() == Some(Prop::ROW_VISIBLE_FIELD))
}

pub(super) fn visible_list_model(key: &str) -> Ident {
    format_ident!("__visible_list_model_{}", rust_key(key))
}

pub(super) fn list_key_index_method(key: &str) -> Ident {
    format_ident!("__list_index_for_key_{}", rust_key(key))
}

pub(super) fn list_select_key_method(key: &str) -> Ident {
    format_ident!("__list_select_key_{}", rust_key(key))
}

pub(super) fn list_key_locator_method(key: &str) -> Ident {
    format_ident!("__list_key_locator_{}", rust_key(key))
}

pub(super) fn list_selected_index_method(key: &str) -> Ident {
    format_ident!("__list_selected_index_{}", rust_key(key))
}

pub(super) fn list_selection_key_method(key: &str) -> Ident {
    format_ident!("__list_selection_key_{}", rust_key(key))
}

pub(super) fn list_selection_index_method(key: &str) -> Ident {
    format_ident!("__list_selection_index_{}", rust_key(key))
}

pub(super) fn list_multi_selection(element: OperationRef<'_>) -> bool {
    matches!(
        element.require_item_kind(),
        Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
    ) && element
        .children_of(OperationKind::Bind)
        .any(|binding| binding.property_id() == Some(Prop::MULTI_SELECT))
}

pub(super) fn list_selection_field(key: &str) -> Ident {
    format_ident!("__list_selection_{}", rust_key(key))
}

pub(super) fn list_selection_command_method(key: &str) -> Ident {
    format_ident!("__list_selection_command_{}", rust_key(key))
}

pub(super) fn list_selection_info_method(key: &str) -> Ident {
    format_ident!("__list_selection_info_{}", rust_key(key))
}

pub(super) fn list_selection_keys_method(key: &str) -> Ident {
    format_ident!("__list_selection_keys_{}", rust_key(key))
}

pub(super) fn list_replace_selection_method(key: &str) -> Ident {
    format_ident!("__list_replace_selection_{}", rust_key(key))
}

pub(super) fn view_count_method(key: &str) -> Ident {
    format_ident!("__view_count_{}", rust_key(key))
}

pub(super) fn view_index_method(key: &str) -> Ident {
    format_ident!("__view_index_{}", rust_key(key))
}

pub(super) fn source_selection_method(key: &str) -> Ident {
    format_ident!("__select_source_{}", rust_key(key))
}

pub(super) fn list_renderer_field(key: &str) -> Ident {
    format_ident!("__list_renderer_{}", rust_key(key))
}

pub(super) fn section_renderer_field(key: &str) -> Ident {
    format_ident!("__section_renderer_{}", rust_key(key))
}

pub(super) fn section_header_method(key: &str) -> Ident {
    format_ident!("__section_header_{}", rust_key(key))
}

pub(super) fn combo_option_method(key: &str) -> Ident {
    format_ident!("__combo_option_{}", rust_key(key))
}

pub(super) fn list_rows_method(key: &str) -> Ident {
    format_ident!("__list_rows_{}", rust_key(key))
}

pub(super) fn day_cell_template(element: OperationRef<'_>) -> Option<OperationRef<'_>> {
    element
        .children_of(OperationKind::Element)
        .find(|child| child.require_item_kind() == Ok(ItemKind::DayCell))
}

pub(super) fn calendar_cells_field(key: &str) -> Ident {
    format_ident!("__calendar_cells_{}", rust_key(key))
}

pub(super) fn child_slots(op: OperationRef<'_>) -> impl Iterator<Item = (usize, OperationRef<'_>)> {
    // The first two RangeSlider children are the generated handles.
    let first = if op.require_item_kind() == Ok(ItemKind::RangeSlider) {
        xrack_runtime::Node::RANGE_THUMBS
    } else {
        0
    };
    scene_children(op)
        .enumerate()
        .map(move |(index, child)| (first + index, child))
}

pub(super) fn empty_state(view: OperationRef<'_>) -> Option<OperationRef<'_>> {
    element_children(view).find(|child| child.item_kind() == Some(ItemKind::EmptyState))
}

pub(super) fn static_children(
    op: OperationRef<'_>,
) -> impl Iterator<Item = (usize, OperationRef<'_>)> {
    let has_empty_state = has_virtual_rows(op) && empty_state(op).is_some();
    child_slots(op).filter_map(move |(index, child)| {
        if has_empty_state {
            (child.item_kind() == Some(ItemKind::EmptyState)).then_some((0, child))
        } else {
            child
                .children_of(OperationKind::Repeat)
                .next()
                .is_none()
                .then_some((index, child))
        }
    })
}

pub(super) fn has_repeated_check_state(element: OperationRef<'_>) -> bool {
    element.require_item_kind() == Ok(ItemKind::GroupBox) || has_button_check_state(element)
}

pub(super) type GroupMembers<'a> = BTreeMap<&'a str, Vec<(Vec<usize>, OperationRef<'a>)>>;

pub(super) fn button_group_members(root: OperationRef<'_>) -> GroupMembers<'_> {
    fn collect<'a>(
        element: OperationRef<'a>,
        path: &mut Vec<usize>,
        groups: &mut GroupMembers<'a>,
    ) {
        if let Some(group) = radio_group_ref(element).or_else(|| check_group_ref(element)) {
            groups
                .entry(group)
                .or_default()
                .push((path.clone(), element));
        }
        for (index, child) in static_children(element) {
            path.push(index);
            collect(child, path, groups);
            path.pop();
        }
    }
    let mut groups = BTreeMap::new();
    collect(root, &mut Vec::new(), &mut groups);
    groups
}

pub(super) fn row_editor_paths<'a>(
    row: OperationRef<'a>,
    path: &mut Vec<usize>,
    editors: &mut Vec<(Vec<usize>, OperationRef<'a>, OperationRef<'a>)>,
) {
    for (index, child) in static_children(row) {
        path.push(index);
        if let Some(link) = child.children_of(OperationKind::RowLink).next() {
            editors.push((path.clone(), child, link));
        } else {
            row_editor_paths(child, path, editors);
        }
        path.pop();
    }
}

pub(super) fn row_delegate_paths<'a>(
    node: OperationRef<'a>,
    path: &mut Vec<usize>,
    delegates: &mut Vec<(Vec<usize>, OperationRef<'a>)>,
) {
    if node.kind() == OperationKind::Instance {
        delegates.push((path.clone(), node));
        return;
    }
    for (index, child) in static_children(node) {
        path.push(index);
        row_delegate_paths(child, path, delegates);
        path.pop();
    }
}

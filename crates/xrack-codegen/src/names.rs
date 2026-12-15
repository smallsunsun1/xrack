use super::*;
use xrack_syntax::property::PropertyId as Prop;

pub(super) fn rust_key(key: &str) -> String {
    // Keep private keys injective and snake-case even for generated IDs.
    // Escape the escape character as well as underscores and hyphens.
    use std::fmt::Write;
    let mut encoded = String::with_capacity(key.len());
    for byte in key.bytes() {
        match byte {
            b'z' => encoded.push_str("zz"),
            b'-' => encoded.push_str("zh"),
            b'_' => encoded.push_str("zu"),
            b'a'..=b'y' | b'0'..=b'9' => encoded.push(char::from(byte)),
            _ => {
                let _ = write!(encoded, "z{byte:02x}");
            }
        }
    }
    encoded
}

pub(super) fn parameter_ident(name: &str) -> Ident {
    format_ident!("__xr_param_{}", rust_key(name))
}

pub(super) fn control_field(key: &str, property: &str) -> Ident {
    format_ident!("__control_{}_{}", rust_key(key), rust_key(property))
}

pub(super) fn timer_member(key: &str, member: &str) -> Ident {
    format_ident!("__timer_{}_{}", member, rust_key(key))
}

pub(super) fn media_slot(key: &str) -> Ident {
    format_ident!("__media_{}", rust_key(key))
}

pub(super) fn playback_slot(key: &str) -> Ident {
    format_ident!("__image_playback_{}", rust_key(key))
}

pub(super) fn native_dialog_member(key: &str, member: &str) -> Ident {
    format_ident!("__native_dialog_{}_{}", member, rust_key(key))
}

pub(super) fn native_dialog(element: OperationRef<'_>) -> bool {
    matches!(
        element.require_item_kind(),
        Ok(ItemKind::FileDialog | ItemKind::MessageDialog)
    )
}

pub(super) fn secondary_window_member(key: &str, member: &str) -> Ident {
    format_ident!("__secondary_window_{}_{}", member, rust_key(key))
}

pub(super) fn popup_method(key: &str) -> Ident {
    format_ident!("__popup_{}", rust_key(key))
}

pub(super) fn picker_field(key: &str) -> Ident {
    format_ident!("__picker_{}", rust_key(key))
}

pub(super) fn table_selection_method(key: &str) -> Ident {
    format_ident!("__table_select_{}", rust_key(key))
}

pub(super) fn table_selection_command_method(key: &str) -> Ident {
    format_ident!("__table_select_command_{}", rust_key(key))
}

pub(super) fn table_selection_input_method(key: &str) -> Ident {
    format_ident!("__table_select_input_{}", rust_key(key))
}

pub(super) fn table_selection_snapshot_method(key: &str) -> Ident {
    format_ident!("__table_selection_snapshot_{}", rust_key(key))
}

pub(super) fn table_sort_method(key: &str) -> Ident {
    format_ident!("__table_sort_by_{}", rust_key(key))
}

pub(super) fn table_sort_field(key: &str) -> Ident {
    format_ident!("__table_sort_{}", rust_key(key))
}

pub(super) fn table_widths_field(key: &str) -> Ident {
    format_ident!("__table_widths_{}", rust_key(key))
}

pub(super) fn table_selection_field(key: &str) -> Ident {
    format_ident!("__table_selection_{}", rust_key(key))
}

pub(super) fn table_order_field(key: &str) -> Ident {
    format_ident!("__table_order_{}", rust_key(key))
}

pub(super) fn table_move_method(key: &str) -> Ident {
    format_ident!("__table_move_column_{}", rust_key(key))
}

pub(super) fn table_rows_model_method(key: &str) -> Ident {
    format_ident!("__table_rows_model_{}", rust_key(key))
}

pub(super) fn table_row_order_field(key: &str) -> Ident {
    format_ident!("__table_row_order_{}", rust_key(key))
}

pub(super) fn table_row_cache_field(key: &str) -> Ident {
    format_ident!("__table_row_cache_{}", rust_key(key))
}

pub(super) fn table_move_row_method(key: &str) -> Ident {
    format_ident!("__table_move_row_{}", rust_key(key))
}

pub(super) fn table_row_heights_field(key: &str) -> Ident {
    format_ident!("__table_row_heights_{}", rust_key(key))
}

pub(super) fn table_row_height_method(key: &str) -> Ident {
    format_ident!("__table_set_row_height_{}", rust_key(key))
}

pub(super) fn row_height_projection_field(key: &str) -> Ident {
    format_ident!("__row_height_projection_{}", rust_key(key))
}

pub(super) fn split_state_field(key: &str) -> Ident {
    format_ident!("__split_state_{}", rust_key(key))
}

pub(super) fn split_save_method(key: &str) -> Ident {
    format_ident!("__split_save_{}", rust_key(key))
}

pub(super) fn split_restore_method(key: &str) -> Ident {
    format_ident!("__split_restore_{}", rust_key(key))
}

pub(super) fn tree_state_field(key: &str) -> Ident {
    format_ident!("__tree_state_{}", rust_key(key))
}

pub(super) fn tree_snapshot_method(key: &str) -> Ident {
    format_ident!("__tree_snapshot_{}", rust_key(key))
}

pub(super) fn tree_projection_method(key: &str) -> Ident {
    format_ident!("__tree_projection_{}", rust_key(key))
}

pub(super) fn tree_command_method(key: &str) -> Ident {
    format_ident!("__tree_command_{}", rust_key(key))
}

pub(super) fn tree_selection_method(key: &str) -> Ident {
    format_ident!("__tree_selection_{}", rust_key(key))
}

pub(super) fn tree_selection_info_method(key: &str) -> Ident {
    format_ident!("__tree_selection_info_{}", rust_key(key))
}

pub(super) fn tree_selection_keys_method(key: &str) -> Ident {
    format_ident!("__tree_selection_keys_{}", rust_key(key))
}

pub(super) fn tree_replace_selection_method(key: &str) -> Ident {
    format_ident!("__tree_replace_selection_{}", rust_key(key))
}

pub(super) fn tree_input_method(key: &str) -> Ident {
    format_ident!("__tree_input_{}", rust_key(key))
}

pub(super) fn search_method(key: &str, name: &str) -> Ident {
    format_ident!("__search_{}_{}", name, rust_key(key))
}

pub(super) fn visual_field(value: usize) -> Ident {
    format_ident!("__visual_{value}")
}

pub(super) fn dynamic_children(owner: &str) -> Ident {
    format_ident!("__dynamic_children_{}", rust_key(owner))
}

pub(super) fn mesh_loader_slot(owner: &str) -> Ident {
    format_ident!("__mesh_loader_{}", rust_key(owner))
}

pub(super) fn external_loader_slot(owner: &str) -> Ident {
    format_ident!("__external_loader_{}", rust_key(owner))
}

pub(super) fn loader_slot(owner: &str) -> Ident {
    format_ident!("__loader_{}", rust_key(owner))
}

pub(super) fn repeat_field(index: usize) -> Ident {
    format_ident!("__repeat_{index}")
}

pub(super) fn row_local(index: usize) -> Ident {
    format_ident!("__xr_row_{index}")
}

pub(super) fn model_binding(element: OperationRef<'_>) -> Option<OperationRef<'_>> {
    element
        .children_of(OperationKind::Bind)
        .find(|binding| binding.property_id() == Some(Prop::MODEL))
}

pub(super) fn row_height_binding(element: OperationRef<'_>) -> Option<OperationRef<'_>> {
    element
        .children_of(OperationKind::Bind)
        .find(|binding| binding.property_id() == Some(Prop::ROW_HEIGHT_FIELD))
}

pub(super) fn combo_items_field(key: &str) -> Ident {
    format_ident!("__combo_items_{}", rust_key(key))
}

pub(super) fn combo_state_method(key: &str, property: &str) -> Ident {
    format_ident!("__combo_{}_{}", rust_key(key), rust_name(property))
}

pub(super) fn combo_value_variant(ty: &Type) -> Result<Ident, String> {
    let name = match ty {
        Type::String => "String",
        Type::Int => "Int",
        Type::Float => "Float",
        Type::Bool => "Bool",
        Type::Date => "Date",
        Type::Time => "Time",
        _ => return Err("unsupported ComboBox value-role type".into()),
    };
    Ok(format_ident!("{name}"))
}

pub(super) fn table_has_managed_columns(element: OperationRef<'_>) -> bool {
    table_columns(element).any(|column| {
        column
            .children_of(OperationKind::Bind)
            .any(|binding| binding.attribute("name") == Some("__column-rank"))
    })
}

pub(super) fn table_columns(element: OperationRef<'_>) -> impl Iterator<Item = OperationRef<'_>> {
    scene_children(element).filter(|column| column.require_item_kind() == Ok(ItemKind::TableColumn))
}

pub(super) fn table_history_field(key: &str) -> Ident {
    format_ident!("__xr_table_history_{}", rust_key(key))
}

pub(super) fn table_history_method(key: &str, action: &str) -> Ident {
    format_ident!("__xr_table_history_{}_{}", action, rust_key(key))
}

pub(super) fn has_read_only_binding(element: OperationRef<'_>, property: &str) -> bool {
    element.children().any(|binding| {
        matches!(
            binding.kind(),
            OperationKind::Bind | OperationKind::StateSet
        ) && binding.attribute("name") == Some(property)
            && binding.attribute("initial") != Some("true")
    })
}

pub(super) fn viewport_bindings(element: OperationRef<'_>) -> impl Iterator<Item = &'static str> {
    ["content-x", "content-y"]
        .into_iter()
        .filter(move |property| {
            control_link(element, property).is_some()
                || element
                    .children_of(OperationKind::Bind)
                    .any(|binding| binding.attr("name") == Ok(*property))
        })
}

pub(super) fn key_phase(name: &str) -> Option<Ident> {
    let phase = xrack_runtime::KeyPhase::ALL
        .into_iter()
        .find(|phase| phase.handler() == name)?;
    Some(format_ident!("{}", format!("{phase:?}")))
}

pub(super) fn instance_field(key: &str) -> Ident {
    format_ident!("__instance_{}", rust_key(key))
}

pub(super) fn radio_group_ref(element: OperationRef<'_>) -> Option<&str> {
    element
        .children_of(OperationKind::RadioGroupRef)
        .next()?
        .attribute("group")
}

pub(super) fn check_group_ref(element: OperationRef<'_>) -> Option<&str> {
    element
        .children_of(OperationKind::CheckGroupRef)
        .next()?
        .attribute("group")
}

pub(super) fn action_group_method(group: &str, operation: &str) -> Ident {
    format_ident!("__xr_action_group_{}_{}", rust_key(group), operation)
}

pub(super) fn check_group_method(group: &str, operation: &str) -> Ident {
    format_ident!("__xr_check_group_{}_{}", rust_key(group), operation)
}

pub(super) fn action_key_field(key: &str) -> Ident {
    format_ident!("__action_key_{}", rust_key(key))
}

pub(super) fn action_render_method(key: &str) -> Ident {
    format_ident!("__render_action_{}", rust_key(key))
}

pub(super) fn action_checked_method(key: &str) -> Ident {
    format_ident!("__action_checked_{}", rust_key(key))
}

pub(super) fn button_checked_method(key: &str) -> Ident {
    format_ident!("__button_checked_{}", rust_key(key))
}

pub(super) fn toggle_state_method(key: &str) -> Ident {
    format_ident!("__toggle_state_{}", rust_key(key))
}

pub(super) fn numeric_value_method(key: &str, property: &str) -> Ident {
    format_ident!("__numeric_{}_{}", rust_key(key), rust_name(property))
}

pub(super) fn range_position_handle(key: &str) -> Ident {
    format_ident!("__range_position_handle_{}", rust_key(key))
}

pub(super) fn combo_popup_handle(key: &str) -> Ident {
    format_ident!("__combo_popup_handle_{}", rust_key(key))
}

pub(super) fn range_position_method(key: &str, property: &str) -> Ident {
    format_ident!("__range_position_{}_{}", rust_key(key), rust_name(property))
}

pub(super) fn radio_choice_method(key: &str) -> Ident {
    format_ident!("__radio_choice_{}", rust_key(key))
}

pub(super) fn repeated_navigation_page(
    view: OperationRef<'_>,
) -> Option<(OperationRef<'_>, OperationRef<'_>)> {
    if !matches!(
        view.item_kind(),
        Some(ItemKind::TabWidget | ItemKind::SwipeView | ItemKind::StackLayout)
    ) {
        return None;
    }
    let page = scene_children(view).next()?;
    let repeat = page.children_of(OperationKind::Repeat).next()?;
    Some((page, repeat))
}

pub(super) fn navigation_selects_by_value(element: OperationRef<'_>) -> bool {
    element
        .item_kind()
        .is_some_and(ItemKind::is_navigation_group)
        && controlled_property(element).is_some_and(|(name, _)| name == "current-value")
}

pub(super) fn navigation_choice_method(key: &str) -> Ident {
    format_ident!("__navigation_choice_{}", rust_key(key))
}

pub(super) fn row_button_binding(key: &str, name: &str) -> Ident {
    let encoded: String = key.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__row_button_{name}_{encoded}")
}

pub(super) fn action_activate_method(key: &str) -> Ident {
    format_ident!("__activate_action_{}", rust_key(key))
}

pub(super) fn action_state_flag_method(key: &str, flag: &str) -> Ident {
    format_ident!("__action_state_{}_{}", rust_key(key), rust_name(flag))
}

pub(super) fn stack_field(key: &str) -> Ident {
    format_ident!("__stack_{}", rust_key(key))
}

pub(super) fn stack_snapshot_method(key: &str) -> Ident {
    format_ident!("__stack_snapshot_{}", rust_key(key))
}

pub(super) fn stack_navigate_method(key: &str) -> Ident {
    format_ident!("__stack_navigate_{}", rust_key(key))
}

pub(super) fn global_accessor(name: &str) -> Ident {
    format_ident!("global_{}", rust_name(name))
}

pub(super) fn property_field(owner: &str, name: &str) -> Ident {
    format_ident!(
        "__p_{}_{}_{}",
        owner.len(),
        rust_key(owner),
        rust_name(name)
    )
}

// Keep ordinary property names recognizable. Internal loader properties
// start with underscores, so reserve the escape prefix for them as well.
pub(super) fn private_property_key(name: &str) -> String {
    if name.starts_with('_') || name.starts_with('z') {
        rust_key(name)
    } else {
        rust_name(name).to_string()
    }
}

pub(super) fn property_method(action: &str, owner: &str, name: &str) -> Ident {
    format_ident!(
        "__xr_{}_{}_{}_{}",
        action,
        owner.len(),
        rust_key(owner),
        private_property_key(name)
    )
}

pub(super) fn callback_method(action: &str, owner: &str, name: &str) -> Ident {
    let owner: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_{}_{}_{}", action, owner, rust_name(name))
}

pub(super) fn callback_input_field(name: &str) -> Ident {
    format_ident!("__cb_{}", rust_name(name))
}

pub(super) fn state_selector_name(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_state_{encoded}")
}

pub(super) fn has_editing_finished(element: OperationRef<'_>) -> bool {
    element
        .children_of(OperationKind::Handler)
        .any(|handler| handler.attr("name") == Ok("editing-finished"))
}

pub(super) fn focus_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_focus_{encoded}")
}

pub(super) fn area_2d_method(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_area_2d_{encoded}")
}

pub(super) fn button_press_handle(owner: &str) -> Ident {
    format_ident!("__button_press_{}", rust_key(owner))
}

pub(super) fn scale_rotate_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_scale_rotate_{encoded}")
}

pub(super) fn swipe_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_swipe_{encoded}")
}

pub(super) fn hover_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_hover_{encoded}")
}

pub(super) fn pointer_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_pointer_{encoded}")
}

pub(super) fn swipe_preview_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_swipe_preview_{encoded}")
}

pub(super) fn viewport_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_viewport_{encoded}")
}

pub(super) fn observed_scroll_read(op: OperationRef<'_>) -> bool {
    matches!(
        op.attribute("value"),
        Some("visual-position" | "visual-size" | "active" | "pressed" | "hovered")
    )
}

pub(super) fn scroll_control_getter(owner: &str, property: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_scroll_{encoded}_{property}")
}

pub(super) fn geometry_handle(owner: &str) -> Ident {
    let encoded: String = owner.bytes().map(|byte| format!("{byte:02x}")).collect();
    format_ident!("__xr_geometry_{encoded}")
}

use super::*;

pub fn table_selection_property(kind: &str, name: &str) -> Option<Type> {
    item_table_selection_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_table_selection_property(kind: ItemKind, name: &str) -> Option<Type> {
    if !item_table_view(kind) && !item_row_selection_view(kind) {
        return None;
    }
    match name {
        "current-column" if item_table_view(kind) => Some(Type::Int),
        "selection-count" => Some(Type::Int),
        "has-selection" => Some(Type::Bool),
        "selection-active" | "selection-dragging" if item_table_view(kind) => Some(Type::Bool),
        "selected-keys" => Some(Type::IntList),
        _ => None,
    }
}

pub fn table_sort_property(kind: &str, name: &str) -> Option<Type> {
    item_table_sort_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_table_sort_property(kind: ItemKind, name: &str) -> Option<Type> {
    if !item_table_view(kind) {
        return None;
    }
    match name {
        "current-sort-column" => Some(Type::Int),
        "current-sort-descending" => Some(Type::Bool),
        _ => None,
    }
}

pub fn table_history_property(kind: &str, name: &str) -> Option<Type> {
    item_table_history_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_table_history_property(kind: ItemKind, name: &str) -> Option<Type> {
    (item_table_view(kind) && matches!(name, "can-undo" | "can-redo")).then_some(Type::Bool)
}

pub(super) fn stack_read_type(name: &str) -> Option<Type> {
    Some(match name {
        "current-page" => Type::String,
        "route-path" => Type::StringList,
        "depth" => Type::Int,
        "can-go-back" => Type::Bool,
        _ => return None,
    })
}

pub(super) fn stack_page_read_type(name: &str) -> Option<Type> {
    match name {
        "active" => Some(Type::Bool),
        "stack-index" => Some(Type::Int),
        _ => None,
    }
}

pub(super) fn playback_property(name: &str) -> bool {
    matches!(name, "current-frame" | "frame-count")
}

pub fn window_status_property(name: &str) -> bool {
    matches!(
        name,
        "window-active" | "minimized" | "minimized-known" | "maximized" | "full-screen"
    )
}

fn window_geometry_property(name: &str) -> Option<Type> {
    builtins::WindowGeometryProperty::parse(name).map(builtins::WindowGeometryProperty::result)
}

pub(super) fn window_observed_property(name: &str) -> Option<Type> {
    if name == builtins::APPLICATION_STATE_PROPERTY {
        Some(Type::ApplicationState)
    } else {
        window_geometry_property(name)
    }
}

pub fn viewport_kind(kind: &str) -> bool {
    item_viewport_kind(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_viewport_kind(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::ScrollView
            | ItemKind::Flickable
            | ItemKind::ListView
            | ItemKind::GridView
            | ItemKind::StandardListView
            | ItemKind::TreeView
            | ItemKind::TableView
            | ItemKind::StandardTableView
    )
}

pub fn selection_list(kind: &str) -> bool {
    item_selection_list(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_selection_list(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView
    )
}

pub fn row_selection_view(kind: &str) -> bool {
    item_row_selection_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_row_selection_view(kind: ItemKind) -> bool {
    item_selection_list(kind) || kind == ItemKind::TreeView
}

pub fn row_key_view(kind: &str) -> bool {
    item_row_key_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_row_key_view(kind: ItemKind) -> bool {
    item_selection_list(kind) || item_table_view(kind)
}

pub(super) fn keyed_row_view(kind: &str, members: &[ast::Member]) -> bool {
    row_key_view(kind)
        && members.iter().any(
            |member| matches!(member, Member::Binding(binding) if binding.name == "row-key-field"),
        )
}

pub fn list_selection_property(kind: &str, name: &str) -> bool {
    item_list_selection_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_list_selection_property(kind: ItemKind, name: &str) -> bool {
    item_selection_list(kind) && name == "selected-view-index"
}

pub fn content_viewport(kind: &str) -> bool {
    item_content_viewport(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_content_viewport(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::ScrollView | ItemKind::Flickable)
}

pub fn flick_motion_property(kind: &str, name: &str) -> Option<Type> {
    item_flick_motion_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_flick_motion_property(kind: ItemKind, name: &str) -> Option<Type> {
    if matches!(kind, ItemKind::Tumbler | ItemKind::PathView) {
        return matches!(name, "dragging" | "flicking" | "moving").then_some(Type::Bool);
    }
    if kind != ItemKind::Flickable {
        return None;
    }
    match name {
        "dragging" | "flicking" | "moving" | "rebounding" => Some(Type::Bool),
        "horizontal-overshoot" | "vertical-overshoot" => Some(Type::Length),
        _ => None,
    }
}

pub fn scroll_visual_property(kind: &str, name: &str) -> bool {
    item_scroll_visual_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_scroll_visual_property(kind: ItemKind, name: &str) -> bool {
    item_scroll_control(kind) && matches!(name, "visual-position" | "visual-size")
}

pub fn scroll_state_property(kind: &str, name: &str) -> bool {
    item_scroll_state_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_scroll_state_property(kind: ItemKind, name: &str) -> bool {
    item_scroll_control(kind) && name == "active"
        || kind == ItemKind::ScrollBar && matches!(name, "pressed" | "hovered")
}

pub(super) fn scroll_control(kind: &str) -> bool {
    item_scroll_control(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub(super) fn item_scroll_control(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::ScrollBar | ItemKind::ScrollIndicator)
}

pub fn scale_rotate_property(kind: &str, name: &str) -> Option<Type> {
    if kind != "ScaleRotateGestureHandler" {
        return None;
    }
    Some(match name {
        "active" => Type::Bool,
        "scale" | "rotation" => Type::Float,
        "center-x" | "center-y" => Type::Length,
        _ => return None,
    })
}

pub fn swipe_property(kind: &str, name: &str) -> Option<Type> {
    if kind != "SwipeGestureHandler" {
        return None;
    }
    Some(match name {
        "swiping" => Type::Bool,
        "pressed-x" | "pressed-y" | "current-x" | "current-y" => Type::Length,
        _ => return None,
    })
}

pub fn hover_property(kind: &str, name: &str) -> Option<Type> {
    item_hover_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_hover_property(kind: ItemKind, name: &str) -> Option<Type> {
    if kind != ItemKind::HoverHandler {
        return None;
    }
    match name {
        "hovered" => Some(Type::Bool),
        "hover-x" | "hover-y" => Some(Type::Length),
        _ => None,
    }
}

pub fn touch_area_property(kind: &str, name: &str) -> Option<Type> {
    item_touch_area_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_touch_area_property(kind: ItemKind, name: &str) -> Option<Type> {
    if kind != ItemKind::TouchArea {
        return None;
    }
    match name {
        "pressed" | "contains-press" | "has-hover" => Some(Type::Bool),
        "active-touch-count" => Some(Type::Int),
        "touch-points" => Some(Type::TouchPoints),
        "mouse-x" | "mouse-y" | "pressed-x" | "pressed-y" => Some(Type::Length),
        _ => None,
    }
}

pub(super) fn has_scroll_target(members: &[Member]) -> bool {
    members
        .iter()
        .any(|member| matches!(member, Member::Binding(b) if b.name == "target"))
}

pub(super) fn row_height_view(kind: &str) -> bool {
    item_row_height_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub(super) fn item_row_height_view(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::ListView
            | ItemKind::StandardListView
            | ItemKind::TableView
            | ItemKind::StandardTableView
            | ItemKind::TreeView
    )
}

pub(super) fn row_visibility_view(kind: &str) -> bool {
    item_row_visibility_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub(super) fn item_row_visibility_view(kind: ItemKind) -> bool {
    item_table_view(kind)
        || matches!(
            kind,
            ItemKind::ListView
                | ItemKind::GridView
                | ItemKind::StandardListView
                | ItemKind::TreeView
        )
}

pub fn scroll_view_bar_metric(kind: &str, name: &str) -> bool {
    item_scroll_view_bar_metric(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_scroll_view_bar_metric(kind: ItemKind, name: &str) -> bool {
    kind == ItemKind::ScrollView
        && matches!(
            name,
            "effective-scroll-bar-width" | "effective-scroll-bar-height"
        )
}

pub(super) fn viewport_property(kind: &str, name: &str) -> bool {
    item_viewport_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub(super) fn item_viewport_property(kind: ItemKind, name: &str) -> bool {
    item_scroll_view_bar_metric(kind, name)
        || item_viewport_kind(kind)
            && matches!(
                name,
                "content-x" | "content-y" | "visible-width" | "visible-height"
            )
}

pub fn viewport_offset_property(kind: &str, name: &str) -> bool {
    match name {
        "content-y" => viewport_kind(kind),
        "content-x" => content_viewport(kind) || table_view(kind),
        _ => false,
    }
}

pub(super) fn box_shadow_type(name: &str) -> Option<Type> {
    Some(match name {
        "drop-shadow-color" | "inner-shadow-color" => Type::Color,
        "drop-shadow-blur"
        | "drop-shadow-offset-x"
        | "drop-shadow-offset-y"
        | "drop-shadow-spread"
        | "inner-shadow-blur"
        | "inner-shadow-offset-x"
        | "inner-shadow-offset-y"
        | "inner-shadow-spread" => Type::Length,
        _ => return None,
    })
}

pub fn control_part_parents(kind: &str) -> &'static [&'static str] {
    item_control_part_parents(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_control_part_parents(kind: ItemKind) -> &'static [&'static str] {
    match kind {
        ItemKind::ButtonContent => &[
            "Button",
            "ToolButton",
            "RoundButton",
            "DelayButton",
            "TabButton",
        ],
        ItemKind::EmptyState => &[
            "ListView",
            "GridView",
            "StandardListView",
            "TableView",
            "StandardTableView",
            "TreeView",
        ],
        ItemKind::SliderHandle => &["Slider"],
        ItemKind::RangeLowerHandle | ItemKind::RangeUpperHandle => &["RangeSlider"],
        ItemKind::ProgressTrack | ItemKind::ProgressFill => &["ProgressIndicator"],
        ItemKind::ScrollTrack | ItemKind::ScrollThumb => &["ScrollBar", "ScrollIndicator"],
        ItemKind::ToggleIndicator => &["CheckBox", "RadioButton", "Switch"],
        ItemKind::SwitchThumb => &["Switch"],
        ItemKind::SpinUpIndicator | ItemKind::SpinDownIndicator => &["SpinBox", "DoubleSpinBox"],
        ItemKind::ComboContent
        | ItemKind::ComboIndicator
        | ItemKind::ComboOption
        | ItemKind::ComboPopup => &["ComboBox"],
        ItemKind::TumblerOption => &["Tumbler"],
        ItemKind::PathViewOption => &["PathView"],
        ItemKind::TreeDisclosure => &["TreeRow"],
        ItemKind::SectionHeader => &["ListView", "StandardListView"],
        ItemKind::SelectionStartHandle | ItemKind::SelectionEndHandle => {
            &["TableView", "StandardTableView"]
        }
        _ => &[],
    }
}

pub fn delegate_base(kind: &str) -> Option<&'static str> {
    item_delegate_base(ItemKind::from_name(kind).unwrap_or(ItemKind::Other(""))).map(ItemKind::name)
}

pub fn item_delegate_base(kind: ItemKind) -> Option<ItemKind> {
    Some(match kind {
        ItemKind::ItemDelegate => ItemKind::Button,
        ItemKind::CheckDelegate => ItemKind::CheckBox,
        ItemKind::RadioDelegate => ItemKind::RadioButton,
        ItemKind::SwitchDelegate => ItemKind::Switch,
        _ => return None,
    })
}

pub fn is_builtin(kind: &str) -> bool {
    item_is_builtin(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_is_builtin(kind: ItemKind) -> bool {
    kind.builtin_id().is_some() || item_delegate_base(kind).is_some()
}

pub fn media_object_read_type(kind: &str, name: &str) -> Option<Type> {
    item_media_object_read_type(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_media_object_read_type(kind: ItemKind, name: &str) -> Option<Type> {
    match kind {
        ItemKind::MediaPlayer => media_read_type(name),
        ItemKind::SoundEffect if matches!(name, "ready" | "playing" | "status" | "error") => {
            media_read_type(name)
        }
        ItemKind::SoundEffect if name == "loops-remaining" => Some(Type::Int),
        _ => None,
    }
}

pub fn media_read_type(name: &str) -> Option<Type> {
    Some(match name {
        "position" | "duration" | "buffer-progress" | "seek-start" | "seek-end" => Type::Float,
        "playing" | "ready" | "ended" | "seekable" | "has-video" | "has-audio" | "live"
        | "at-live-edge" => Type::Bool,
        "error" | "status" | "media-title" | "subtitle" | "audio-error" | "subtitle-error" => {
            Type::String
        }
        "audio-tracks" | "subtitle-tracks" | "bitrate" => Type::Int,
        _ => return None,
    })
}

pub(super) fn text_input(kind: &str) -> bool {
    item_text_input(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub(super) fn item_text_input(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::TextInput
            | ItemKind::LineEdit
            | ItemKind::SearchField
            | ItemKind::TextEdit
            | ItemKind::TextArea
    )
}

pub(super) fn focus_target_kind(kind: &str) -> bool {
    item_focus_target_kind(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_focus_target_kind(kind: ItemKind) -> bool {
    let kind = item_delegate_base(kind).unwrap_or(kind);
    item_text_input(kind)
        || kind == ItemKind::StyledText
        || item_toggle(kind)
        || matches!(
            kind,
            ItemKind::FocusScope
                | ItemKind::Loader
                | ItemKind::Button
                | ItemKind::ToolButton
                | ItemKind::RoundButton
                | ItemKind::DelayButton
                | ItemKind::DialogButton
                | ItemKind::StandardButton
                | ItemKind::Slider
                | ItemKind::ScrollBar
                | ItemKind::Dial
                | ItemKind::SpinBox
                | ItemKind::DoubleSpinBox
                | ItemKind::ComboBox
                | ItemKind::Calendar
                | ItemKind::MonthGrid
                | ItemKind::RadioButton
                | ItemKind::RadioGroup
                | ItemKind::Tab
                | ItemKind::TabButton
                | ItemKind::SwipeView
                | ItemKind::SwipeDelegate
                | ItemKind::StackView
                | ItemKind::ListView
                | ItemKind::GridView
                | ItemKind::StandardListView
                | ItemKind::TreeView
                | ItemKind::TableView
                | ItemKind::StandardTableView
                | ItemKind::GroupBox
                | ItemKind::Expander
                | ItemKind::PageIndicator
                | ItemKind::Tumbler
                | ItemKind::PathView
        )
}

pub(super) fn item_toggle(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::CheckBox | ItemKind::Switch)
}

pub(super) fn item_has_font(kind: ItemKind) -> bool {
    item_text_input(kind)
        || item_toggle(kind)
        || matches!(
            kind,
            ItemKind::Text
                | ItemKind::Button
                | ItemKind::ToolButton
                | ItemKind::RoundButton
                | ItemKind::DelayButton
                | ItemKind::DialogButton
                | ItemKind::GroupBox
                | ItemKind::Expander
                | ItemKind::Dialog
                | ItemKind::Drawer
                | ItemKind::TableCell
                | ItemKind::TreeCell
                | ItemKind::Tooltip
                | ItemKind::SpinBox
                | ItemKind::DoubleSpinBox
                | ItemKind::ComboBox
                | ItemKind::RadioButton
                | ItemKind::RadioGroup
                | ItemKind::Calendar
                | ItemKind::DatePickerPopup
                | ItemKind::Tumbler
                | ItemKind::PathView
                | ItemKind::Menu
                | ItemKind::MenuItem
        )
}

pub(super) fn picker_popup(kind: &str) -> bool {
    item_picker_popup(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub(super) fn item_picker_popup(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::DatePickerPopup
            | ItemKind::TimePickerPopup
            | ItemKind::ColorPickerPopup
            | ItemKind::FontPickerPopup
    )
}

pub(super) fn item_time_picker(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::TimePicker | ItemKind::TimePickerPopup)
}

pub(super) fn table_view(kind: &str) -> bool {
    item_table_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub(super) fn item_table_view(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::TableView | ItemKind::StandardTableView)
}

pub fn view_count_property(kind: &str, name: &str) -> bool {
    item_view_count_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_view_count_property(kind: ItemKind, name: &str) -> bool {
    item_viewport_kind(kind)
        && !item_content_viewport(kind)
        && builtins::VIEW_COUNT_PROPERTIES.contains(&name)
}

pub fn button_checked_property(kind: &str, property: &str) -> bool {
    property == "checked" && builtins::push_button(kind)
}

pub fn toggle_state_property(kind: &str, property: &str) -> Option<Type> {
    match (delegate_base(kind).unwrap_or(kind), property) {
        ("CheckBox" | "Switch", "checked") => Some(Type::Bool),
        ("CheckBox", "check-state") => Some(Type::CheckState),
        _ => None,
    }
}

pub fn radio_checked_property(kind: &str, property: &str) -> bool {
    property == "checked" && delegate_base(kind).unwrap_or(kind) == "RadioButton"
}

pub fn navigation_active_property(kind: &str, property: &str) -> bool {
    matches!(
        (kind, property),
        ("TabButton", "checked") | ("Tab" | "SwipePage" | "StackItem", "active")
    )
}

pub fn numeric_control_property(kind: &str, property: &str) -> Option<Type> {
    match (kind, property) {
        ("Slider" | "Dial" | "DoubleSpinBox", "value")
        | ("RangeSlider", "lower-value" | "upper-value") => Some(Type::Float),
        ("SpinBox", "value") => Some(Type::Int),
        _ => None,
    }
}

pub fn combo_state_property(kind: &str, property: &str) -> Option<Type> {
    if matches!(kind, "Tumbler" | "PathView") {
        return match property {
            "count" | "current-index" => Some(Type::Int),
            "current-text" | "current-value" => Some(Type::String),
            _ => None,
        };
    }
    if kind != "ComboBox" {
        return None;
    }
    match property {
        "count" | "current-index" => Some(Type::Int),
        "current-text" | "current-value" | "edit-text" => Some(Type::String),
        _ => None,
    }
}

pub fn combo_popup_property(kind: &str, property: &str) -> Option<Type> {
    item_combo_popup_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        property,
    )
}

pub fn item_combo_popup_property(kind: ItemKind, property: &str) -> Option<Type> {
    match (kind, property) {
        (ItemKind::ComboBox, "popup-open") => Some(Type::Bool),
        (ItemKind::ComboBox, "highlighted-index") => Some(Type::Int),
        _ => None,
    }
}

pub fn range_position_property(kind: &str, property: &str) -> bool {
    item_range_position_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        property,
    )
}

pub fn item_range_position_property(kind: ItemKind, property: &str) -> bool {
    matches!(
        (kind, property),
        (
            ItemKind::Slider | ItemKind::Dial | ItemKind::ProgressIndicator,
            "position"
        ) | (
            ItemKind::Slider | ItemKind::ProgressIndicator,
            "visual-position"
        ) | (
            ItemKind::RangeSlider,
            "lower-position" | "upper-position" | "lower-visual-position" | "upper-visual-position"
        )
    )
}

pub fn focus_property(kind: &str, property: &str) -> bool {
    item_focus_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        property,
    )
}

pub fn item_focus_property(kind: ItemKind, property: &str) -> bool {
    (property == "pressed"
        && matches!(
            kind,
            ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
        ))
        || property == "has-focus" && item_focus_target_kind(kind)
        || property == "focus-within" && kind == ItemKind::FocusScope
}

pub fn text_selection_property(kind: &str, name: &str) -> Option<Type> {
    item_text_selection_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_text_selection_property(kind: ItemKind, name: &str) -> Option<Type> {
    if !builtins::item_text_selection_kind(kind) {
        return None;
    }
    if !builtins::TEXT_SELECTION_PROPERTIES.contains(&name) {
        return None;
    }
    Some(if name == "selected-text" {
        Type::String
    } else {
        Type::Int
    })
}

pub fn text_command_property(kind: &str, name: &str) -> bool {
    item_text_command_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

pub fn item_text_command_property(kind: ItemKind, name: &str) -> bool {
    builtins::item_text_editor(kind) && builtins::TEXT_COMMAND_PROPERTIES.contains(&name)
        || kind == ItemKind::StyledText && name == "can-copy"
}

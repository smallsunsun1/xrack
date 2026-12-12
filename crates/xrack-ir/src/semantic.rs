use crate::model as ir;
use std::collections::{BTreeMap, BTreeSet};
use xrack_syntax::builtins::ItemKind;
use xrack_syntax::{
    ast::{self as ast, Diagnostic, ExprKind, Member, Span, Type},
    builtins::{self, FunctionKind, MathFunction},
};

pub use crate::debug_hir::analyze;

type Result<T> = std::result::Result<T, Diagnostic>;

/// Reserved repeat parameter used for the single row of a Loader candidate.
pub const LOADER_REPEAT_ITEM: &str = "_";
pub const LOADER_SELECTED: &str = "__loader_selected";
pub const LOADER_SOURCE: &str = "__loader_source";
pub const LOADER_ASYNC: &str = "__loader_async";
pub(crate) const LOADER3D_SCENE_CALL: &str = "$loader-3d-scene";
pub(crate) const LOADER3D_EXTERNAL_SCENE_CALL: &str = "$loader-3d-external-scene";
pub(crate) const LOADER3D_PROGRESS_CALL: &str = "$loader-3d-progress";
pub(crate) const LOADER_MOUNTED_CALL: &str = "$loader-mounted";
pub(crate) const LOADER_EXTERNAL_STATUS_CALL: &str = "$loader-external-status";
pub(crate) const REPEATER_3D_COUNT_CALL: &str = "$repeater-3d-count";
pub(crate) const REPEATER_3D_SCENE_CALL: &str = "$repeater-3d-scene";
pub(crate) const LOADER_SCENE_CALL: &str = "$loader-scene";
pub(crate) const LOADER_EXTERNAL_SCENE_CALL: &str = "$loader-external-scene";

fn fail<T>(span: Span, message: impl Into<String>) -> Result<T> {
    Err(Diagnostic {
        span,
        message: message.into(),
    })
}

pub fn rust_name(name: &str) -> String {
    name.replace('-', "_")
}

pub fn is_reserved_identifier(name: &str) -> bool {
    matches!(name, "_" | "self" | "Self" | "super" | "crate" | "root") || name.starts_with("__")
}

pub(crate) fn check_name(name: &str, span: Span) -> Result<()> {
    if is_reserved_identifier(&rust_name(name)) {
        return fail(span, format!("reserved identifier `{name}`"));
    }
    Ok(())
}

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

fn stack_read_type(name: &str) -> Option<Type> {
    Some(match name {
        "current-page" => Type::String,
        "depth" => Type::Int,
        "can-go-back" => Type::Bool,
        _ => return None,
    })
}

fn stack_page_read_type(name: &str) -> Option<Type> {
    match name {
        "active" => Some(Type::Bool),
        "stack-index" => Some(Type::Int),
        _ => None,
    }
}

fn playback_property(name: &str) -> bool {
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

fn window_observed_property(name: &str) -> Option<Type> {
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

fn keyed_row_view(kind: &str, members: &[ast::Member]) -> bool {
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

fn scroll_control(kind: &str) -> bool {
    item_scroll_control(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_scroll_control(kind: ItemKind) -> bool {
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

fn has_scroll_target(members: &[Member]) -> bool {
    members
        .iter()
        .any(|member| matches!(member, Member::Binding(b) if b.name == "target"))
}

fn row_height_view(kind: &str) -> bool {
    item_row_height_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_row_height_view(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::ListView
            | ItemKind::StandardListView
            | ItemKind::TableView
            | ItemKind::StandardTableView
            | ItemKind::TreeView
    )
}

fn row_visibility_view(kind: &str) -> bool {
    item_row_visibility_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_row_visibility_view(kind: ItemKind) -> bool {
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

fn viewport_property(kind: &str, name: &str) -> bool {
    item_viewport_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

fn item_viewport_property(kind: ItemKind, name: &str) -> bool {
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

fn box_shadow_type(name: &str) -> Option<Type> {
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

pub fn builtin_property(kind: &str, name: &str) -> Option<Type> {
    item_builtin_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

/// Documented type and binding access of an intrinsic control property.
pub struct BuiltinProperty {
    pub ty: Type,
    pub writable: bool,
}

pub fn builtin_property_info(kind: &str, name: &str) -> Option<BuiltinProperty> {
    // The Canvas module exposes its own API and supplies these host bindings.
    if name.starts_with("canvas-") || (kind == "StackPage" && name == "visible") {
        return None;
    }
    if let Some(ty) = builtin_read_only_property(kind, name) {
        return Some(BuiltinProperty {
            ty,
            writable: false,
        });
    }
    let ty = if name == "action" && (supports_linked_action(kind) || kind == "ItemDelegate") {
        Some(Type::String)
    } else {
        builtin_property(kind, name)
    };
    ty.map(|ty| BuiltinProperty { ty, writable: true })
}

/// Intrinsic state that can be read without declaring a property on the item.
pub fn builtin_read_only_property(kind: &str, name: &str) -> Option<Type> {
    if is_window(kind)
        && let Some(ty) = window_observed_property(name)
    {
        return Some(ty);
    }
    let ty = geometry_property_for(kind, name)
        .or_else(|| (kind == "GameClock" && name == "tick").then_some(Type::Int))
        .or_else(|| builtins::area_2d_occupancy_property(kind, name))
        .or_else(|| media_object_read_type(kind, name))
        .or_else(|| builtins::loader_output_type(kind, name))
        .or_else(|| builtins::mesh_loader_output_type(kind, name))
        .or_else(|| native_dialog_property(kind, name))
        .or_else(|| hover_property(kind, name))
        .or_else(|| touch_area_property(kind, name))
        .or_else(|| scale_rotate_property(kind, name))
        .or_else(|| swipe_property(kind, name))
        .or_else(|| flick_motion_property(kind, name))
        .or_else(|| combo_popup_property(kind, name))
        .or_else(|| text_selection_property(kind, name))
        .or_else(|| table_selection_property(kind, name))
        .or_else(|| table_sort_property(kind, name))
        .or_else(|| table_history_property(kind, name));
    if ty.is_some() {
        return ty;
    }
    if kind == "StackView" {
        return stack_read_type(name);
    }
    if kind == "StackPage" {
        return stack_page_read_type(name);
    }
    if viewport_property(kind, name) && !viewport_offset_property(kind, name) {
        return Some(Type::Length);
    }
    if view_count_property(kind, name)
        || list_selection_property(kind, name)
        || builtins::navigation_group(kind) && name == "count"
        || kind == "StackLayout" && name == "active-index"
        || kind == "AnimatedImage" && playback_property(name)
    {
        return Some(Type::Int);
    }
    if focus_property(kind, name)
        || scroll_state_property(kind, name)
        || text_command_property(kind, name)
        || is_window(kind) && window_status_property(name)
        || navigation_active_property(kind, name)
        || matches!((kind, name), ("SplitView", "resizing"))
    {
        return Some(Type::Bool);
    }
    if scroll_visual_property(kind, name) || range_position_property(kind, name) {
        return Some(Type::Float);
    }
    if builtins::text_submission_editor(kind) {
        return match name {
            "acceptable-input" => Some(Type::Bool),
            "input-validity" => Some(Type::InputValidity),
            _ => None,
        };
    }
    match (kind, name) {
        ("ComboBox", "count" | "current-text") | ("Tumbler" | "PathView", "current-text") => {
            combo_state_property(kind, name)
        }
        ("ButtonGroup", "check-state") => Some(Type::CheckState),
        _ => None,
    }
}

pub fn item_builtin_property(kind: ItemKind, name: &str) -> Option<Type> {
    if kind.is_spatial()
        && (kind != ItemKind::Item2D || builtins::spatial_property(kind, name).is_some())
    {
        return builtins::spatial_property(kind, name);
    }
    if kind == ItemKind::Repeater3D {
        return (name == builtins::SCENE_REPEATER_MODEL_ACCESS)
            .then_some(Type::String)
            .or_else(|| builtins::scene_mount_property(name));
    }
    if name == "preload-model" && item_is_window(kind) {
        return Some(Type::SceneModel3D);
    }
    if name == "preload-meshes" && (item_is_window(kind) || kind == ItemKind::SceneView3D) {
        return Some(Type::StringList);
    }
    if name == "preload-textures" && (item_is_window(kind) || kind == ItemKind::SceneView3D) {
        return Some(Type::RecordList("PreloadTexture3D".into()));
    }
    if !item_geometry_owner(kind) && is_anchor_property(name) {
        return None;
    }
    if name == "accessible-heading-level" {
        return matches!(kind, ItemKind::Text | ItemKind::Label).then_some(Type::Int);
    }
    if name == "accessible-live" {
        return matches!(kind, ItemKind::Text | ItemKind::Label).then_some(Type::AccessibleLive);
    }
    if let Some(ty) = item_flick_motion_property(kind, name) {
        return Some(ty);
    }
    if name == "drag-auto-scroll" {
        return item_selection_list(kind).then_some(Type::Bool);
    }
    if kind == ItemKind::DynamicContainer {
        return item_builtin_property(ItemKind::VerticalLayout, name);
    }
    if kind.is_component_loader() {
        return match name {
            "active" | "asynchronous" => Some(Type::Bool),
            "source" | "source-url" | "status" => Some(Type::String),
            _ if kind == ItemKind::Loader => item_builtin_property(ItemKind::VerticalLayout, name),
            "progress" => Some(Type::Float),
            _ => builtins::scene_mount_property(name),
        };
    }
    if kind == ItemKind::ProgressIndicator && item_range_position_property(kind, name) {
        return Some(Type::Float);
    }
    if let Some(ty) = item_combo_popup_property(kind, name) {
        return Some(ty);
    }
    if kind == ItemKind::ComboPopup {
        return match name {
            "width" | "max-height" | "row-height" | "padding" => Some(Type::Length),
            "background" | "border-color" | "border-width" | "border-radius" => {
                item_builtin_property(ItemKind::Rectangle, name)
            }
            "scroll-indicator" => Some(Type::Bool),
            _ => None,
        };
    }
    if matches!(
        kind,
        ItemKind::TreeDisclosure
            | ItemKind::SectionHeader
            | ItemKind::ComboOption
            | ItemKind::TumblerOption
            | ItemKind::PathViewOption
    ) {
        return match name {
            "background" | "border-color" | "border-width" | "border-radius" | "opacity"
            | "visible" => item_builtin_property(ItemKind::Rectangle, name),
            "accessible-name" if kind == ItemKind::SectionHeader => Some(Type::String),
            _ => None,
        };
    }
    if name == "layout-direction" && item_geometry_owner(kind) {
        return Some(Type::LayoutDirection);
    }
    if matches!(kind, ItemKind::ScrollTrack | ItemKind::ScrollThumb)
        && matches!(
            name,
            "x" | "y"
                | "width"
                | "height"
                | "min-width"
                | "min-height"
                | "preferred-width"
                | "preferred-height"
                | "max-width"
                | "max-height"
                | "horizontal-stretch"
                | "vertical-stretch"
                | "layout-order"
                | "row"
                | "col"
                | "rowspan"
                | "colspan"
                | "cross-axis-self-alignment"
        )
    {
        return None;
    }
    if builtins::TABLE_SELECTION_PARTS.contains(&kind) && matches!(name, "x" | "y") {
        return None;
    }
    if !item_control_part_parents(kind).is_empty() {
        return item_builtin_property(ItemKind::Rectangle, name);
    }
    if matches!(kind, ItemKind::DayCell | ItemKind::SplitHandle) {
        return match name {
            "background" | "border-color" | "border-width" | "border-radius" | "opacity"
            | "visible" => item_builtin_property(ItemKind::Rectangle, name),
            "accessible-description" if kind == ItemKind::DayCell => Some(Type::String),
            _ => None,
        };
    }
    if let Some(base) = item_delegate_base(kind) {
        return if name == "highlighted" {
            Some(Type::Bool)
        } else {
            item_builtin_property(base, name)
        };
    }
    if !item_is_builtin(kind) {
        return None;
    }
    if kind == ItemKind::SystemTrayIcon {
        return match name {
            "icon" => Some(Type::Image),
            "title" | "tooltip" => Some(Type::String),
            "visible" | "icon-template" => Some(Type::Bool),
            _ => None,
        };
    }
    if let Some(ty) = item_geometry_property_for(kind, name) {
        return Some(ty);
    }
    let kind = if kind == ItemKind::ApplicationWindow {
        if matches!(
            name,
            "padding"
                | "padding-left"
                | "padding-right"
                | "padding-top"
                | "padding-bottom"
                | "spacing"
        ) {
            return Some(Type::Length);
        }
        ItemKind::Window
    } else {
        kind
    };
    if item_viewport_property(kind, name) {
        return Some(Type::Length);
    }
    if kind == ItemKind::Window && window_status_property(name) {
        return Some(Type::Bool);
    }
    if kind == ItemKind::Window
        && let Some(ty) = window_observed_property(name)
    {
        return Some(ty);
    }
    if item_content_viewport(kind) && name == "auto-reveal-focus" {
        return Some(Type::Bool);
    }
    if kind == ItemKind::ScrollView && name == "reserve-scroll-bar-space" {
        return Some(Type::Bool);
    }
    if name == "mouse-drag-pan-enabled" && item_viewport_kind(kind) {
        return Some(Type::Bool);
    }
    if matches!(
        name,
        "pull-to-refresh" | "refreshing" | "dismiss-keyboard-on-drag"
    ) && item_viewport_kind(kind)
    {
        return Some(Type::Bool);
    }
    if name == "preserve-scroll-anchor" && item_viewport_kind(kind) && !item_content_viewport(kind)
    {
        return Some(Type::Bool);
    }
    if (name == "transform" || name.starts_with("transform-"))
        && matches!(
            kind,
            ItemKind::Window
                | ItemKind::Dialog
                | ItemKind::Drawer
                | ItemKind::PopupWindow
                | ItemKind::SecondaryWindow
                | ItemKind::TimePickerPopup
                | ItemKind::DatePickerPopup
                | ItemKind::ColorPickerPopup
                | ItemKind::FontPickerPopup
                | ItemKind::Menu
                | ItemKind::MenuItem
                | ItemKind::MenuSeparator
                | ItemKind::Tooltip
                | ItemKind::Tab
                | ItemKind::TabButton
                | ItemKind::TableColumn
        )
    {
        return None;
    }
    if name == "clip" {
        return (matches!(kind, ItemKind::Rectangle | ItemKind::Flickable) || item_pane(kind))
            .then_some(Type::Bool);
    }
    if let Some(ty) = box_shadow_type(name) {
        return (kind == ItemKind::Rectangle).then_some(ty);
    }
    if kind == ItemKind::SecondaryWindow {
        return (name == "visible").then_some(Type::Bool);
    }
    if item_pane(kind) {
        match name {
            "background" | "border-color" => return Some(Type::Brush),
            "content-width"
            | "content-height"
            | "padding"
            | "padding-left"
            | "padding-right"
            | "padding-top"
            | "padding-bottom"
            | "border-width"
            | "border-radius"
            | "border-top-left-radius"
            | "border-top-right-radius"
            | "border-bottom-left-radius"
            | "border-bottom-right-radius" => return Some(Type::Length),
            "enabled" => return Some(Type::Bool),
            _ => {}
        }
    }
    if kind == ItemKind::ToolSeparator {
        match name {
            "orientation" => return Some(Type::Orientation),
            "stroke-width" | "padding" => return Some(Type::Length),
            "color" => return Some(Type::Color),
            _ => {}
        }
    }
    if kind == ItemKind::RoundButton && name == "radius" {
        return Some(Type::Length);
    }
    if kind == ItemKind::ButtonGroup {
        return match name {
            "accessible-name" | "current-value" => Some(Type::String),
            "enabled" | "exclusive" => Some(Type::Bool),
            "current-index" => Some(Type::Int),
            "check-state" => Some(Type::CheckState),
            _ => None,
        };
    }
    if kind == ItemKind::Action {
        return match name {
            "text" | "shortcut" => Some(Type::String),
            "icon" => Some(Type::Image),
            "enabled" | "checkable" | "checked" => Some(Type::Bool),
            _ => None,
        };
    }
    if kind == ItemKind::ActionGroup {
        return match name {
            "enabled" | "exclusive" => Some(Type::Bool),
            "current-value" => Some(Type::String),
            _ => None,
        };
    }
    if kind == ItemKind::MeshLoader3D {
        return builtins::MESH_LOADER_INPUTS
            .iter()
            .find(|(field, _)| *field == name)
            .map(|(_, ty)| ty.clone())
            .or_else(|| builtins::scene_mount_property(name));
    }
    if kind == ItemKind::SoundEffect {
        return match name {
            "source" => Some(Type::String),
            "volume" | "low-pass-cutoff" => Some(Type::Float),
            "muted" => Some(Type::Bool),
            "loops" => Some(Type::Int),
            "spatial" => Some(Type::Bool),
            _ => builtins::SOUND_SPATIAL_FIELDS
                .iter()
                .find(|(field, _)| *field == name)
                .map(|(_, ty)| ty.clone())
                .or_else(|| item_media_object_read_type(kind, name)),
        };
    }
    if kind == ItemKind::GameClock {
        return match name {
            "running" => Some(Type::Bool),
            "steps-per-second" | "max-steps-per-frame" | "initial-tick" | "tick" => Some(Type::Int),
            "time-scale" => Some(Type::Float),
            _ => None,
        };
    }
    if kind == ItemKind::FrameAnimation {
        return matches!(name, "running" | "canvas-offscreen").then_some(Type::Bool);
    }
    if kind == ItemKind::Timer {
        return match name {
            "interval" => Some(Type::Int),
            "running" | "repeat" | "triggered-on-start" => Some(Type::Bool),
            _ => None,
        };
    }
    if kind == ItemKind::FileDialog {
        return match name {
            "mode" => Some(Type::FileDialogMode),
            "title" | "directory" | "file-name" | "export-source" => Some(Type::String),
            "name-filters" => Some(Type::StringList),
            "enabled" => Some(Type::Bool),
            _ => None,
        };
    }
    if kind == ItemKind::MessageDialog {
        return match name {
            "level" => Some(Type::MessageLevel),
            "buttons" => Some(Type::MessageButtons),
            "title" | "text" | "informative-text" => Some(Type::String),
            "enabled" => Some(Type::Bool),
            _ => None,
        };
    }
    if kind == ItemKind::Shortcut {
        return match name {
            "sequence" => Some(Type::String),
            "sequences" => Some(Type::StringList),
            "enabled" | "visible" | "auto-repeat" | "focus-within" => Some(Type::Bool),
            _ => None,
        };
    }
    if matches!(name, "z" | "opacity" | "cache-rendering-hint")
        && matches!(
            kind,
            ItemKind::MenuItem | ItemKind::MenuSeparator | ItemKind::TableColumn
        )
    {
        return None;
    }
    if let Some(ty) = layout_item_property(name) {
        return Some(ty);
    }
    if kind == ItemKind::StandardButton {
        return match name {
            "kind" => Some(Type::StandardButtonKind),
            "primary" => Some(Type::Bool),
            _ => item_builtin_property(ItemKind::Button, name),
        };
    }
    if kind == ItemKind::MediaPlayer {
        match name {
            "source" | "subtitle-file" => return Some(Type::String),
            "autoplay" | "muted" => return Some(Type::Bool),
            "volume" | "playback-rate" => return Some(Type::Float),
            "loops" | "audio-track" | "subtitle-track" | "network-bandwidth" => {
                return Some(Type::Int);
            }
            "image-fit" => return Some(Type::ImageFit),
            _ => {
                if let Some(ty) = media_read_type(name) {
                    return Some(ty);
                }
            }
        }
    }
    if kind == ItemKind::AnimatedImage {
        return match name {
            "playing" | "paused" => Some(Type::Bool),
            "speed" => Some(Type::Float),
            "loops" => Some(Type::Int),
            name if playback_property(name) => Some(Type::Int),
            _ => item_builtin_property(ItemKind::Image, name),
        };
    }
    if kind == ItemKind::Area2D {
        return match name {
            "area-tag" | "area-shape" => Some(Type::String),
            "collision-layer" | "collision-mask" | "area-sweep-epoch" => Some(Type::Int),
            "enabled" | "visible" | "monitoring" | "monitorable" => Some(Type::Bool),
            _ => builtins::area_2d_occupancy_property("Area2D", name),
        };
    }
    if kind == ItemKind::Camera2D {
        return match name {
            "center" | "limit-min" | "limit-max" => Some(Type::Point2D),
            "zoom" | "rotation" => Some(Type::Float),
            "background" => Some(Type::Brush),
            "visible" => Some(Type::Bool),
            "accessible-name" | "accessible-description" => Some(Type::String),
            _ => None,
        };
    }
    if kind == ItemKind::TileMap2D {
        return match name {
            "map-columns" | "frame-columns" | "frame-rows" | "frame-spacing-x"
            | "frame-spacing-y" => Some(Type::Int),
            "tiles" | "tile-transforms" => Some(Type::IntList),
            "tile-width" | "tile-height" => Some(Type::Length),
            "source"
            | "source-clip-x"
            | "source-clip-y"
            | "source-clip-width"
            | "source-clip-height"
            | "visible"
            | "accessible-name"
            | "accessible-description" => item_builtin_property(ItemKind::Image, name),
            _ => None,
        };
    }
    if kind == ItemKind::Sprite2D {
        return match name {
            "texture-input" | "horizontal-tile-mode" | "vertical-tile-mode" => None,
            name => builtins::SPRITE_FRAME_PROPERTIES
                .iter()
                .find(|(field, _)| *field == name)
                .map(|(_, ty)| ty.clone())
                .or_else(|| item_builtin_property(ItemKind::Image, name)),
        };
    }
    if kind == ItemKind::Image {
        return match name {
            "source" => Some(Type::Image),
            "texture-input" => Some(Type::String),
            "image-fit" => Some(Type::ImageFit),
            "colorize" => Some(Type::Brush),
            "source-clip-x" | "source-clip-y" | "source-clip-width" | "source-clip-height" => {
                Some(Type::Int)
            }
            "horizontal-tile-mode" | "vertical-tile-mode" => Some(Type::ImageTileMode),
            "horizontal-alignment" => Some(Type::ImageHorizontalAlignment),
            "vertical-alignment" => Some(Type::ImageVerticalAlignment),
            "image-rendering" => Some(Type::ImageRendering),
            "accessible-name" | "accessible-description" => Some(Type::String),
            "visible" => Some(Type::Bool),
            _ => None,
        };
    }
    if builtins::item_text_selection_kind(kind)
        && matches!(name, "selection-color" | "selected-text-color")
    {
        return Some(Type::Color);
    }
    if kind == ItemKind::StyledText {
        return match name {
            "text" => Some(Type::StyledText),
            "link-color" => Some(Type::Color),
            "enabled" | "selectable" | "persistent-selection" | "has-focus" | "can-copy" => {
                Some(Type::Bool)
            }
            "mouse-selection-mode" => Some(Type::MouseSelectionMode),
            _ => item_text_selection_property(kind, name)
                .or_else(|| item_builtin_property(ItemKind::Text, name)),
        };
    }
    if kind == ItemKind::Label {
        return item_builtin_property(ItemKind::Text, name);
    }
    if item_view_count_property(kind, name) || item_list_selection_property(kind, name) {
        return Some(Type::Int);
    }
    if item_focus_property(kind, name) {
        return Some(Type::Bool);
    }
    if let Some(ty) = item_text_selection_property(kind, name) {
        return Some(ty);
    }
    if item_text_command_property(kind, name) {
        return Some(Type::Bool);
    }
    if let Some(ty) = item_table_selection_property(kind, name) {
        return Some(ty);
    }
    if let Some(ty) = item_table_sort_property(kind, name) {
        return Some(ty);
    }
    if let Some(ty) = item_table_history_property(kind, name) {
        return Some(ty);
    }
    if let Some(ty) =
        item_hover_property(kind, name).or_else(|| item_touch_area_property(kind, name))
    {
        return Some(ty);
    }
    if kind == ItemKind::StackView
        && let Some(ty) = stack_read_type(name)
    {
        return Some(ty);
    }
    if kind == ItemKind::StackPage
        && let Some(ty) = stack_page_read_type(name)
    {
        return Some(ty);
    }
    Some(match name {
        "accessible-name" | "accessible-description" => Type::String,
        "value" if kind == ItemKind::RadioButton || kind.is_push_button() => Type::String,
        "group" if builtins::item_button_group_member(kind) => Type::String,
        "color-scheme" if kind == ItemKind::Window => Type::ColorScheme,
        "accent-color" if kind == ItemKind::Window => Type::Color,
        "no-frame" | "resizable" if kind == ItemKind::Window => Type::Bool,
        "resize-border-width" if kind == ItemKind::Window => Type::Length,
        "initial-focus" if kind == ItemKind::FocusScope => Type::String,
        "game-actions" if kind == ItemKind::FocusScope => Type::RecordList("GameKey".into()),
        "game-enabled" | "game-key-capture" if kind == ItemKind::FocusScope => Type::Bool,
        "focus-on-click" | "auto-repeat"
            if matches!(
                kind,
                ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
            ) =>
        {
            Type::Bool
        }
        "auto-repeat-delay" | "auto-repeat-interval"
            if matches!(
                kind,
                ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton
            ) =>
        {
            Type::Int
        }
        "focus-on-click" | "focus-on-tab-navigation" | "restore-focus" | "enabled"
            if kind == ItemKind::FocusScope =>
        {
            Type::Bool
        }
        "enabled"
            if matches!(
                kind,
                ItemKind::DragArea
                    | ItemKind::DropArea
                    | ItemKind::WindowMoveArea
                    | ItemKind::ScaleRotateGestureHandler
                    | ItemKind::SwipeGestureHandler
                    | ItemKind::WheelHandler
                    | ItemKind::HoverHandler
            ) =>
        {
            Type::Bool
        }
        "blocking" if kind == ItemKind::HoverHandler => Type::Bool,
        "cursor-shape" if matches!(kind, ItemKind::HoverHandler | ItemKind::TouchArea) => {
            Type::CursorShape
        }
        "handle-swipe-left" | "handle-swipe-right" | "handle-swipe-up" | "handle-swipe-down"
            if kind == ItemKind::SwipeGestureHandler =>
        {
            Type::Bool
        }
        "data" | "drag-key" if kind == ItemKind::DragArea => Type::String,
        "touch-drag-delay" if kind == ItemKind::DragArea => Type::Int,
        "allow-copy" | "allow-move" | "allow-link" if kind == ItemKind::DragArea => Type::Bool,
        "keys" if kind == ItemKind::DropArea => Type::StringList,
        "accept-files" if kind == ItemKind::DropArea => Type::Bool,
        "file-extensions" if kind == ItemKind::DropArea => Type::StringList,
        "drop-action" if kind == ItemKind::DropArea => Type::DragAction,
        "default-font" if kind == ItemKind::Window => Type::Font,
        "default-font-family" if kind == ItemKind::Window => Type::String,
        "default-font-size" if kind == ItemKind::Window => Type::Length,
        "default-font-weight" if kind == ItemKind::Window => Type::Int,
        "default-font-italic" if kind == ItemKind::Window => Type::Bool,
        "background"
            if matches!(
                kind,
                ItemKind::Window
                    | ItemKind::Rectangle
                    | ItemKind::FocusScope
                    | ItemKind::Page
                    | ItemKind::PageHeader
                    | ItemKind::PageFooter
                    | ItemKind::SwipeContent
                    | ItemKind::SwipeLeft
                    | ItemKind::SwipeRight
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DelayButton
                    | ItemKind::DialogButton
                    | ItemKind::GroupBox
                    | ItemKind::Expander
                    | ItemKind::ToolBar
                    | ItemKind::MenuBar
                    | ItemKind::TabBar
                    | ItemKind::Tumbler
                    | ItemKind::PathView
                    | ItemKind::Calendar
                    | ItemKind::TimePicker
                    | ItemKind::TimePickerPopup
                    | ItemKind::DatePickerPopup
                    | ItemKind::ColorPickerPopup
                    | ItemKind::FontPickerPopup
                    | ItemKind::Dialog
                    | ItemKind::Drawer
                    | ItemKind::PopupWindow
                    | ItemKind::ListView
                    | ItemKind::GridView
                    | ItemKind::StandardListView
                    | ItemKind::TableView
                    | ItemKind::StandardTableView
                    | ItemKind::TableCell
                    | ItemKind::TreeCell
                    | ItemKind::SplitView
                    | ItemKind::Tooltip
                    | ItemKind::TreeView
            ) || item_text_input(kind) =>
        {
            Type::Brush
        }
        "title"
            if matches!(
                kind,
                ItemKind::Window
                    | ItemKind::Page
                    | ItemKind::Tab
                    | ItemKind::RadioGroup
                    | ItemKind::Dialog
                    | ItemKind::Drawer
                    | ItemKind::Menu
                    | ItemKind::TableColumn
                    | ItemKind::GroupBox
                    | ItemKind::Expander
                    | ItemKind::TimePickerPopup
                    | ItemKind::DatePickerPopup
                    | ItemKind::ColorPickerPopup
                    | ItemKind::FontPickerPopup
            ) =>
        {
            Type::String
        }
        "text"
            if matches!(
                kind,
                ItemKind::Text
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DelayButton
                    | ItemKind::DialogButton
                    | ItemKind::MenuItem
                    | ItemKind::TabButton
                    | ItemKind::TableCell
                    | ItemKind::TreeCell
                    | ItemKind::Tooltip
            ) || item_toggle(kind)
                || item_text_input(kind)
                || kind == ItemKind::RadioButton =>
        {
            Type::String
        }
        "color" if kind == ItemKind::ColorPickerPopup => Type::Color,
        "color"
            if matches!(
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
            ) || item_toggle(kind)
                || item_text_input(kind)
                || matches!(
                    kind,
                    ItemKind::SpinBox | ItemKind::DoubleSpinBox | ItemKind::ComboBox
                )
                || matches!(
                    kind,
                    ItemKind::RadioButton
                        | ItemKind::PageIndicator
                        | ItemKind::Tumbler
                        | ItemKind::PathView
                        | ItemKind::ProgressIndicator
                        | ItemKind::BusyIndicator
                        | ItemKind::Spinner
                ) =>
        {
            Type::Color
        }
        "current-color" if kind == ItemKind::PageIndicator => Type::Color,
        "font" if item_has_font(kind) => Type::Font,
        "font-size" if item_has_font(kind) => Type::Length,
        "font-family" if item_has_font(kind) => Type::String,
        "font-weight" if item_has_font(kind) => Type::Int,
        "font-italic" if item_has_font(kind) => Type::Bool,
        "enabled"
            if matches!(
                kind,
                ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DelayButton
                    | ItemKind::DialogButton
                    | ItemKind::GroupBox
                    | ItemKind::Expander
                    | ItemKind::Dialog
                    | ItemKind::Drawer
                    | ItemKind::DialogButtonBox
                    | ItemKind::PopupWindow
                    | ItemKind::TouchArea
                    | ItemKind::Slider
                    | ItemKind::Dial
                    | ItemKind::RangeSlider
                    | ItemKind::SpinBox
                    | ItemKind::DoubleSpinBox
                    | ItemKind::ComboBox
                    | ItemKind::RadioGroup
                    | ItemKind::RadioButton
                    | ItemKind::TabWidget
                    | ItemKind::Tab
                    | ItemKind::TabBar
                    | ItemKind::TabButton
                    | ItemKind::SwipeView
                    | ItemKind::SwipeDelegate
                    | ItemKind::PageIndicator
                    | ItemKind::Calendar
                    | ItemKind::TimePicker
                    | ItemKind::TimePickerPopup
                    | ItemKind::DatePickerPopup
                    | ItemKind::ColorPickerPopup
                    | ItemKind::FontPickerPopup
                    | ItemKind::Tumbler
                    | ItemKind::PathView
                    | ItemKind::ProgressIndicator
                    | ItemKind::BusyIndicator
                    | ItemKind::Spinner
                    | ItemKind::SwipePage
                    | ItemKind::StackItem
                    | ItemKind::StackLayout
                    | ItemKind::StackView
                    | ItemKind::StackPage
                    | ItemKind::Page
                    | ItemKind::PageHeader
                    | ItemKind::PageFooter
                    | ItemKind::ScrollView
                    | ItemKind::Flickable
                    | ItemKind::ListView
                    | ItemKind::GridView
                    | ItemKind::StandardListView
                    | ItemKind::TableView
                    | ItemKind::StandardTableView
                    | ItemKind::TableCell
                    | ItemKind::TreeCell
                    | ItemKind::MenuBar
                    | ItemKind::ToolBar
                    | ItemKind::Menu
                    | ItemKind::MenuItem
                    | ItemKind::ContextMenuArea
                    | ItemKind::SplitView
                    | ItemKind::TreeView
            ) || item_toggle(kind)
                || item_text_input(kind) =>
        {
            Type::Bool
        }
        "checked" if item_toggle(kind) || kind == ItemKind::DelayButton => Type::Bool,
        "check-state" if kind == ItemKind::CheckBox => Type::CheckState,
        "tristate" if kind == ItemKind::CheckBox => Type::Bool,
        "checked" | "checkable"
            if matches!(kind, ItemKind::MenuItem | ItemKind::GroupBox) || kind.is_push_button() =>
        {
            Type::Bool
        }
        "content-padding" if matches!(kind, ItemKind::GroupBox | ItemKind::Expander) => {
            Type::Length
        }
        "expanded" if kind == ItemKind::Expander => Type::Bool,
        "shortcut" if kind == ItemKind::MenuItem => Type::String,
        "open" | "close-on-escape" | "close-on-outside"
            if matches!(
                kind,
                ItemKind::Dialog | ItemKind::Drawer | ItemKind::PopupWindow
            ) || item_picker_popup(kind) =>
        {
            Type::Bool
        }
        "edge" if kind == ItemKind::Drawer => Type::DrawerEdge,
        "drag-margin" if kind == ItemKind::Drawer => Type::Length,
        "placement" if kind == ItemKind::PopupWindow => Type::PopupPlacement,
        "anchor-gap" if kind == ItemKind::PopupWindow => Type::Length,
        "modal" | "focus" | "dim" if kind == ItemKind::PopupWindow => Type::Bool,
        "role" if kind == ItemKind::DialogButton => Type::DialogRole,
        "primary" | "flat" if item_button_appearance_control(kind) => Type::Bool,
        "value" | "minimum" | "maximum" | "step"
            if matches!(kind, ItemKind::Slider | ItemKind::Dial) =>
        {
            Type::Float
        }
        "start-angle" | "end-angle" if kind == ItemKind::Dial => Type::Float,
        "input-mode" if kind == ItemKind::Dial => Type::DialInputMode,
        "wrap" if kind == ItemKind::Dial => Type::Bool,
        "lower-value" | "upper-value" | "minimum" | "maximum" | "step"
            if kind == ItemKind::RangeSlider =>
        {
            Type::Float
        }
        "orientation"
            if matches!(
                kind,
                ItemKind::Slider
                    | ItemKind::RangeSlider
                    | ItemKind::ScrollBar
                    | ItemKind::ScrollIndicator
                    | ItemKind::RadioGroup
                    | ItemKind::TabWidget
                    | ItemKind::TabBar
                    | ItemKind::SwipeView
                    | ItemKind::WheelHandler
                    | ItemKind::PageIndicator
                    | ItemKind::PathView
                    | ItemKind::SplitView
                    | ItemKind::FlowLayout
                    | ItemKind::ToolBar
            ) =>
        {
            Type::Orientation
        }
        "handle-size" | "handle-hit-size" if kind == ItemKind::SplitView => Type::Length,
        "resizing" if kind == ItemKind::SplitView => Type::Bool,
        "handle-color" if kind == ItemKind::SplitView => Type::Color,
        "delay" if matches!(kind, ItemKind::Tooltip | ItemKind::DelayButton) => Type::Int,
        "press-and-hold-interval"
            if matches!(
                kind,
                ItemKind::TouchArea
                    | ItemKind::CustomItem
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
            ) =>
        {
            Type::Int
        }
        "accepted-buttons" if matches!(kind, ItemKind::TouchArea | ItemKind::CustomItem) => {
            Type::PointerButtons
        }
        "multi-touch" if matches!(kind, ItemKind::TouchArea | ItemKind::CustomItem) => Type::Bool,
        "timeout" if kind == ItemKind::Tooltip => Type::Int,
        "progress-color" if kind == ItemKind::DelayButton => Type::Color,
        "value" | "minimum" | "maximum" | "step-size" if kind == ItemKind::SpinBox => Type::Int,
        "editable"
            if matches!(
                kind,
                ItemKind::SpinBox
                    | ItemKind::DoubleSpinBox
                    | ItemKind::ComboBox
                    | ItemKind::TableColumn
            ) =>
        {
            Type::Bool
        }
        "value" | "minimum" | "maximum" | "step-size" if kind == ItemKind::DoubleSpinBox => {
            Type::Float
        }
        "decimals"
            if kind == ItemKind::DoubleSpinBox
                || builtins::item_text_submission_single_line(kind) =>
        {
            Type::Int
        }
        "minimum-value" | "maximum-value" if builtins::item_text_submission_single_line(kind) => {
            Type::Float
        }
        "decimal-separator"
            if kind == ItemKind::DoubleSpinBox
                || builtins::item_text_submission_single_line(kind) =>
        {
            Type::String
        }
        "wrap"
            if matches!(
                kind,
                ItemKind::SpinBox
                    | ItemKind::DoubleSpinBox
                    | ItemKind::Tumbler
                    | ItemKind::PathView
            ) =>
        {
            Type::Bool
        }
        "wrap"
            if matches!(
                kind,
                ItemKind::Text | ItemKind::TextEdit | ItemKind::TextArea
            ) =>
        {
            Type::TextWrap
        }
        "horizontal-alignment" if kind == ItemKind::Text || item_text_input(kind) => {
            Type::TextHorizontalAlignment
        }
        "vertical-alignment" if kind == ItemKind::Text => Type::TextVerticalAlignment,
        "overflow" if kind == ItemKind::Text => Type::TextOverflow,
        "max-lines" if kind == ItemKind::Text => Type::Int,
        "input-type" if builtins::item_text_submission_single_line(kind) => Type::InputType,
        "input-purpose" if builtins::item_text_submission_single_line(kind) => Type::InputPurpose,
        "return-key" if builtins::item_text_submission_single_line(kind) => Type::ReturnKey,
        "keyboard-capitalization" if builtins::item_text_editor(kind) => {
            Type::KeyboardCapitalization
        }
        "auto-correct" | "spell-check" | "keyboard-navigation"
            if builtins::item_text_editor(kind) =>
        {
            Type::Bool
        }
        "password-visible" if matches!(kind, ItemKind::TextInput | ItemKind::LineEdit) => {
            Type::Bool
        }
        "password-character" if builtins::item_text_submission_single_line(kind) => Type::String,
        "password-mask-delay" if builtins::item_text_submission_single_line(kind) => Type::Int,
        "input-mask" if builtins::item_text_mask_editor(kind) => Type::String,
        "input-pattern" if builtins::item_text_submission_editor(kind) => Type::String,
        "overwrite-mode" | "persistent-selection" if builtins::item_text_editor(kind) => Type::Bool,
        "mouse-selection-mode" if builtins::item_text_editor(kind) => Type::MouseSelectionMode,
        "maximum-length" | "minimum-length" if builtins::item_text_submission_editor(kind) => {
            Type::Int
        }
        "submit-when" | "acceptable-input" if builtins::item_text_submission_editor(kind) => {
            Type::Bool
        }
        "input-validity" if builtins::item_text_submission_editor(kind) => Type::InputValidity,
        "model"
            if matches!(
                kind,
                ItemKind::ComboBox
                    | ItemKind::Tumbler
                    | ItemKind::PathView
                    | ItemKind::StandardListView
            ) =>
        {
            Type::StringList
        }
        "text-role"
            if matches!(
                kind,
                ItemKind::StandardListView
                    | ItemKind::ComboBox
                    | ItemKind::Tumbler
                    | ItemKind::PathView
            ) =>
        {
            Type::String
        }
        "value-role"
            if matches!(
                kind,
                ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView
            ) =>
        {
            Type::String
        }
        "enabled-role" if kind == ItemKind::ComboBox => Type::String,
        "current-text" if matches!(kind, ItemKind::Tumbler | ItemKind::PathView) => Type::String,
        "auto-sort" if kind == ItemKind::StandardTableView => Type::Bool,
        "model" | "columns-model" if kind == ItemKind::StandardTableView => {
            Type::RecordList("Record".into())
        }
        "field" if kind == ItemKind::TableColumn => Type::String,
        "__column-rank" if kind == ItemKind::TableColumn => Type::Int,
        "follow-current"
            if matches!(
                kind,
                ItemKind::StandardListView | ItemKind::GridView | ItemKind::StandardTableView
            ) =>
        {
            Type::Bool
        }
        "cell-width" | "cell-height" | "spacing" if kind == ItemKind::GridView => Type::Length,
        "suggestions" if kind == ItemKind::SearchField => Type::StringList,
        "suggestions-for" if kind == ItemKind::SearchField => Type::String,
        "live"
            if matches!(
                kind,
                ItemKind::SearchField | ItemKind::Slider | ItemKind::RangeSlider
            ) =>
        {
            Type::Bool
        }
        "wheel-enabled"
            if matches!(
                kind,
                ItemKind::Slider
                    | ItemKind::RangeSlider
                    | ItemKind::Dial
                    | ItemKind::SpinBox
                    | ItemKind::DoubleSpinBox
            ) =>
        {
            Type::Bool
        }
        "current-index"
            if matches!(
                kind,
                ItemKind::ComboBox
                    | ItemKind::RadioGroup
                    | ItemKind::TabWidget
                    | ItemKind::StackLayout
                    | ItemKind::TabBar
                    | ItemKind::SwipeView
                    | ItemKind::ListView
                    | ItemKind::GridView
                    | ItemKind::StandardListView
            ) =>
        {
            Type::Int
        }
        "count" if kind.is_navigation_group() => Type::Int,
        "active-index" if kind == ItemKind::StackLayout => Type::Int,
        "reorderable" | "tabs-closable"
            if matches!(kind, ItemKind::TabBar | ItemKind::TabWidget) =>
        {
            Type::Bool
        }
        "closable" if matches!(kind, ItemKind::Tab | ItemKind::TabButton) => Type::Bool,
        "current-index" | "count"
            if matches!(
                kind,
                ItemKind::PageIndicator | ItemKind::Tumbler | ItemKind::PathView
            ) =>
        {
            Type::Int
        }
        "visible-item-count" if matches!(kind, ItemKind::Tumbler | ItemKind::PathView) => Type::Int,
        "flick-deceleration" if matches!(kind, ItemKind::Tumbler | ItemKind::PathView) => {
            Type::Float
        }
        "date" | "minimum-date" | "maximum-date"
            if matches!(
                kind,
                ItemKind::Calendar | ItemKind::MonthGrid | ItemKind::DatePickerPopup
            ) =>
        {
            Type::Date
        }
        "display-month"
            if matches!(
                kind,
                ItemKind::Calendar | ItemKind::MonthGrid | ItemKind::WeekNumberColumn
            ) =>
        {
            Type::Date
        }
        "today" if kind == ItemKind::MonthGrid => Type::Date,
        "highlight-start" | "highlight-end"
            if matches!(kind, ItemKind::Calendar | ItemKind::MonthGrid) =>
        {
            Type::Date
        }
        "fixed-month" if kind == ItemKind::MonthGrid => Type::Bool,
        "disabled-weekdays"
            if matches!(
                kind,
                ItemKind::Calendar | ItemKind::MonthGrid | ItemKind::DatePickerPopup
            ) =>
        {
            Type::IntList
        }
        "disabled-dates"
            if matches!(
                kind,
                ItemKind::Calendar | ItemKind::MonthGrid | ItemKind::DatePickerPopup
            ) =>
        {
            Type::DateList
        }
        "week-start"
            if matches!(
                kind,
                ItemKind::Calendar
                    | ItemKind::MonthGrid
                    | ItemKind::DayOfWeekRow
                    | ItemKind::WeekNumberColumn
                    | ItemKind::DatePickerPopup
            ) =>
        {
            Type::Int
        }
        "weekday-labels"
            if matches!(
                kind,
                ItemKind::Calendar | ItemKind::DayOfWeekRow | ItemKind::DatePickerPopup
            ) =>
        {
            Type::StringList
        }
        "time" if item_time_picker(kind) => Type::Time,
        "minimum-time" | "maximum-time" if kind == ItemKind::TimePickerPopup => Type::Time,
        "use-24-hour-format" | "show-seconds" if item_time_picker(kind) => Type::Bool,
        "accept-text" | "cancel-text" if item_picker_popup(kind) => Type::String,
        "show-alpha" | "show-color-plane" if kind == ItemKind::ColorPickerPopup => Type::Bool,
        "font" if kind == ItemKind::FontPickerPopup => Type::Font,
        "preview-text" if kind == ItemKind::FontPickerPopup => Type::String,
        "interactive" if matches!(kind, ItemKind::SwipeView | ItemKind::PageIndicator) => {
            Type::Bool
        }
        "open-side" if kind == ItemKind::SwipeDelegate => Type::SwipeSide,
        "full-swipe-left" | "full-swipe-right" if kind == ItemKind::SwipeDelegate => Type::Bool,
        "initial-page" if kind == ItemKind::StackView => Type::String,
        "transition-duration" if matches!(kind, ItemKind::StackView | ItemKind::SwipeView) => {
            Type::Int
        }
        "dot-size" | "spacing" if kind == ItemKind::PageIndicator => Type::Length,
        "current-row" | "frozen-columns" if item_table_view(kind) => Type::Int,
        "current-key" if kind == ItemKind::TreeView || item_selection_list(kind) => Type::Int,
        "root-key" if kind == ItemKind::TreeView => Type::Int,
        "row-key-field" if item_row_key_view(kind) => Type::String,
        "typeahead-field" if item_selection_list(kind) => Type::String,
        "typeahead-enabled" if item_selection_list(kind) => Type::Bool,
        "filter-field" | "filter-text"
            if matches!(kind, ItemKind::TreeView | ItemKind::StandardTableView) =>
        {
            Type::String
        }
        "key" | "parent-key" if kind == ItemKind::TreeRow => Type::Int,
        "indentation" if kind == ItemKind::TreeView => Type::Length,
        "row-height"
            if matches!(
                kind,
                ItemKind::ListView | ItemKind::StandardListView | ItemKind::TreeView
            ) || item_table_view(kind) =>
        {
            Type::Length
        }
        "row-height-field" if item_row_height_view(kind) => Type::String,
        "section-field" if matches!(kind, ItemKind::ListView | ItemKind::StandardListView) => {
            Type::String
        }
        "section-height" if matches!(kind, ItemKind::ListView | ItemKind::StandardListView) => {
            Type::Length
        }
        "sticky-section-headers"
            if matches!(kind, ItemKind::ListView | ItemKind::StandardListView) =>
        {
            Type::Bool
        }
        "row-visible-field" if item_row_visibility_view(kind) => Type::String,
        "header-height" | "row-header-width" if item_table_view(kind) => Type::Length,
        "row-header-text" if kind == ItemKind::TableRow => Type::String,
        "row-header-field" if kind == ItemKind::StandardTableView => Type::String,
        "resizable-columns" | "resizable-rows" | "movable-columns" | "movable-rows"
        | "copyable"
            if item_table_view(kind) =>
        {
            Type::Bool
        }
        "pasteable" | "undoable" if item_table_view(kind) => Type::Bool,
        "edit-on-click"
        | "edit-on-selected-click"
        | "edit-on-double-click"
        | "edit-on-key"
        | "edit-on-tab"
        | "edit-on-typing"
            if item_table_view(kind) =>
        {
            Type::Bool
        }
        "multi-select"
            if item_table_view(kind) || item_selection_list(kind) || kind == ItemKind::TreeView =>
        {
            Type::Bool
        }
        "drag-select" if item_table_view(kind) => Type::Bool,
        "selection-gesture" if item_table_view(kind) => Type::SelectionGesture,
        "selection-hold-interval" if item_table_view(kind) => Type::Int,
        "selection-target" if item_table_view(kind) => Type::SelectionTarget,
        "sortable" | "resizable" if kind == ItemKind::TableColumn => Type::Bool,
        "value" if kind.is_navigation_option() => Type::String,
        "current-value" if kind.is_navigation_group() => Type::String,
        "current-value"
            if matches!(
                kind,
                ItemKind::ComboBox | ItemKind::RadioGroup | ItemKind::Tumbler | ItemKind::PathView
            ) =>
        {
            Type::String
        }
        "progress" if matches!(kind, ItemKind::ProgressIndicator | ItemKind::Spinner) => {
            Type::Float
        }
        "minimum" | "maximum" if kind == ItemKind::ProgressIndicator => Type::Float,
        "indeterminate" if matches!(kind, ItemKind::ProgressIndicator | ItemKind::Spinner) => {
            Type::Bool
        }
        "running" if kind == ItemKind::BusyIndicator => Type::Bool,
        "animated"
            if matches!(
                kind,
                ItemKind::ProgressIndicator | ItemKind::Spinner | ItemKind::BusyIndicator
            ) =>
        {
            Type::Bool
        }
        "track-color"
            if matches!(
                kind,
                ItemKind::ProgressIndicator | ItemKind::Spinner | ItemKind::BusyIndicator
            ) =>
        {
            Type::Color
        }
        "edit-text" if kind == ItemKind::ComboBox => Type::String,
        "icon"
            if matches!(
                kind,
                ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DelayButton
                    | ItemKind::MenuItem
            ) =>
        {
            Type::Image
        }
        "icon-size"
            if matches!(
                kind,
                ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DelayButton
            ) =>
        {
            Type::Length
        }
        "display" if kind.is_push_button() || kind == ItemKind::DelayButton => Type::ButtonDisplay,
        "icon-only" | "colorize-icon"
            if matches!(
                kind,
                ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DelayButton
            ) =>
        {
            Type::Bool
        }
        "wrap" if matches!(kind, ItemKind::ToolBar | ItemKind::DialogButtonBox) => Type::Bool,
        "auto-complete" if kind == ItemKind::ComboBox => Type::Bool,
        "placeholder-text" if builtins::item_text_editor(kind) => Type::String,
        "placeholder-text-color" if builtins::item_text_editor(kind) => Type::Color,
        "context-menu-enabled"
            if item_text_input(kind)
                || matches!(
                    kind,
                    ItemKind::ComboBox
                        | ItemKind::SpinBox
                        | ItemKind::DoubleSpinBox
                        | ItemKind::TableCell
                        | ItemKind::TreeCell
                ) =>
        {
            Type::Bool
        }
        "read-only"
            if item_text_input(kind)
                || matches!(
                    kind,
                    ItemKind::SpinBox
                        | ItemKind::DoubleSpinBox
                        | ItemKind::TableCell
                        | ItemKind::TreeCell
                ) =>
        {
            Type::Bool
        }
        "padding"
            if matches!(
                kind,
                ItemKind::TableCell | ItemKind::TreeCell | ItemKind::Tooltip
            ) =>
        {
            Type::Length
        }
        "content-width" | "content-height" if item_content_viewport(kind) => Type::Length,
        "viewport-height" if kind == ItemKind::ScrollView => Type::Length,
        "vertical-scroll-bar-policy"
            if matches!(
                kind,
                ItemKind::ScrollView
                    | ItemKind::ListView
                    | ItemKind::GridView
                    | ItemKind::StandardListView
                    | ItemKind::TableView
                    | ItemKind::StandardTableView
                    | ItemKind::TreeView
                    | ItemKind::TabBar
            ) =>
        {
            Type::ScrollBarPolicy
        }
        "horizontal-scroll-bar-policy"
            if item_table_view(kind) || matches!(kind, ItemKind::ScrollView | ItemKind::TabBar) =>
        {
            Type::ScrollBarPolicy
        }
        "policy" if item_scroll_control(kind) => Type::ScrollBarPolicy,
        "position" | "size" | "minimum-size" if item_scroll_control(kind) => Type::Float,
        name if item_scroll_visual_property(kind, name) => Type::Float,
        name if item_scroll_state_property(kind, name) => Type::Bool,
        "step-size" if kind == ItemKind::ScrollBar => Type::Float,
        "snap-mode"
            if matches!(
                kind,
                ItemKind::ScrollBar | ItemKind::Slider | ItemKind::RangeSlider
            ) =>
        {
            Type::ScrollSnapMode
        }
        "interactive" if matches!(kind, ItemKind::ScrollBar | ItemKind::Flickable) => Type::Bool,
        "flick-direction" if kind == ItemKind::Flickable => Type::FlickDirection,
        "bounds-behavior" if kind == ItemKind::Flickable => Type::FlickBoundsBehavior,
        "bounds-movement" if kind == ItemKind::Flickable => Type::FlickBoundsMovement,
        "rebound-duration" if kind == ItemKind::Flickable => Type::Int,
        "padding" | "padding-left" | "padding-right" | "padding-top" | "padding-bottom"
            if kind == ItemKind::StackLayout =>
        {
            Type::Length
        }
        "spacing" | "padding" | "padding-left" | "padding-right" | "padding-top"
        | "padding-bottom"
            if item_linear_layout(kind)
                || matches!(
                    kind,
                    ItemKind::GridLayout
                        | ItemKind::RadioGroup
                        | ItemKind::Dialog
                        | ItemKind::Drawer
                        | ItemKind::Page
                ) =>
        {
            Type::Length
        }
        "spacing" if kind == ItemKind::TabBar => Type::Length,
        "spacing" if kind.is_push_button() || kind == ItemKind::DelayButton => Type::Length,
        "horizontal-spacing" | "vertical-spacing"
            if matches!(
                kind,
                ItemKind::GridLayout | ItemKind::FlowLayout | ItemKind::ToolBar
            ) =>
        {
            Type::Length
        }
        "padding" | "padding-left" | "padding-right" | "padding-top" | "padding-bottom"
            if builtins::item_text_editor(kind) =>
        {
            Type::Length
        }
        "padding"
            if matches!(
                kind,
                ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DialogButton
                    | ItemKind::DelayButton
            ) =>
        {
            Type::Length
        }
        "alignment" if item_linear_layout(kind) => Type::LayoutAlignment,
        "cross-axis-alignment" if item_linear_layout(kind) => Type::CrossAxisAlignment,
        "flex-direction" if kind == ItemKind::FlexboxLayout => Type::FlexboxLayoutDirection,
        "flex-wrap" if kind == ItemKind::FlexboxLayout => Type::FlexboxLayoutWrap,
        "cross-axis-line-alignment" if kind == ItemKind::FlexboxLayout => Type::LayoutAlignment,
        "spacing-horizontal" | "spacing-vertical" if kind == ItemKind::FlexboxLayout => {
            Type::Length
        }
        "border-radius" | "border-width"
            if matches!(
                kind,
                ItemKind::Rectangle
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DialogButton
                    | ItemKind::Dialog
                    | ItemKind::Drawer
            ) || item_text_input(kind) =>
        {
            Type::Length
        }
        "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-right-radius"
        | "border-bottom-left-radius"
            if matches!(
                kind,
                ItemKind::Rectangle
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DialogButton
                    | ItemKind::Dialog
                    | ItemKind::Drawer
            ) || item_text_input(kind) =>
        {
            Type::Length
        }
        "border-color"
            if matches!(
                kind,
                ItemKind::Rectangle
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DialogButton
                    | ItemKind::Dialog
                    | ItemKind::Drawer
            ) || item_text_input(kind) =>
        {
            Type::Brush
        }
        "renderer" | "fragment-shader" | "texture-input" if kind == ItemKind::CustomRender => {
            Type::String
        }
        "texture-inputs" if kind == ItemKind::CustomRender => Type::StringList,
        "shader-uniforms" if kind == ItemKind::CustomRender => {
            Type::Record("EffectUniforms".into())
        }
        "scene-effect-uniforms" if kind == ItemKind::SceneView3D => {
            Type::Record("EffectUniforms".into())
        }
        "implementation" if kind == ItemKind::CustomItem => Type::String,
        "data" if matches!(kind, ItemKind::CustomRender | ItemKind::CustomItem) => Type::String,
        "revision" if matches!(kind, ItemKind::CustomRender | ItemKind::CustomItem) => Type::Int,
        "focusable" if kind == ItemKind::CustomItem => Type::Bool,
        "texture-source" if matches!(kind, ItemKind::Rectangle | ItemKind::SceneView3D) => {
            Type::String
        }
        "texture-only" | "texture-mipmaps"
            if matches!(kind, ItemKind::Rectangle | ItemKind::SceneView3D) =>
        {
            Type::Bool
        }
        "model" if kind == ItemKind::SceneView3D => Type::RecordList("SceneObject3D".into()),
        "render-models" if kind == ItemKind::SceneView3D => {
            Type::Record("SceneModelSelection".into())
        }
        "preload-model" if kind == ItemKind::SceneView3D => Type::SceneModel3D,
        "camera-fit" if kind == ItemKind::SceneView3D => Type::Bounds3D,
        "auto-camera" if kind == ItemKind::SceneView3D => Type::Bool,
        "section-normal" if kind == ItemKind::SceneView3D => Type::Vector3D,
        "section-point" if kind == ItemKind::SceneView3D => Type::Point3D,
        "section-cap-color" if kind == ItemKind::SceneView3D => Type::Color,
        "physics-world" if kind == ItemKind::SceneView3D => Type::PhysicsWorld3D,
        "physics-debug" if kind == ItemKind::SceneView3D => Type::Bool,
        "physics-debug-body" if kind == ItemKind::SceneView3D => Type::Int,
        "lights" if kind == ItemKind::SceneView3D => Type::RecordList("SceneLight3D".into()),
        "scene-effects" if kind == ItemKind::SceneView3D => {
            Type::RecordList("SceneEffect3D".into())
        }
        "scene-captures" if kind == ItemKind::SceneView3D => {
            Type::RecordList("SceneCapture3D".into())
        }
        "particle-emitters" if kind == ItemKind::SceneView3D => {
            Type::RecordList("ParticleEmitter3D".into())
        }
        "particle-instance-models" if kind == ItemKind::SceneView3D => {
            Type::RecordList("ParticleInstanceModel3D".into())
        }
        "particle-affectors" if kind == ItemKind::SceneView3D => {
            Type::RecordList("ParticleAffector3D".into())
        }
        "section-planes" if kind == ItemKind::SceneView3D => {
            Type::RecordList("SectionPlane3D".into())
        }
        "fog-volumes" if kind == ItemKind::SceneView3D => Type::RecordList("FogVolume3D".into()),
        "reflection-probes" if kind == ItemKind::SceneView3D => {
            Type::RecordList("ReflectionProbe3D".into())
        }
        "scissor-rect" if kind == ItemKind::SceneView3D => Type::Record("SceneScissorRect".into()),
        "environment-sky" | "skybox-sky" if kind == ItemKind::SceneView3D => {
            Type::Record("ProceduralSky3D".into())
        }
        "lens-flare-camera-direction" if kind == ItemKind::SceneView3D => Type::Vector3D,
        "render-extensions" | "selected-nodes" if kind == ItemKind::SceneView3D => Type::StringList,
        "selected-object"
        | "environment"
        | "skybox-source"
        | "skybox-texture"
        | "camera"
        | "temporal-aa-mode"
        | "render-mode"
        | "render-format"
        | "render-overrides"
        | "shadow-map-precision"
        | "oit-method"
        | "bloom-blend-mode"
        | "material-debug"
        | "scene-effect"
        | "scene-color-capture"
        | "scene-depth-capture"
        | "input-capture"
            if kind == ItemKind::SceneView3D =>
        {
            Type::String
        }
        "shadows"
        | "depth-test"
        | "depth-prepass"
        | "debug-wireframe"
        | "collision-debug"
        | "shadow-debug-cascades"
        | "shadow-debug-light-volumes"
        | "shadow-debug-casters"
        | "shadow-debug-receivers"
        | "shadow-debug-intersections"
        | "shadow-freeze-camera"
        | "imported-lights"
        | "environment-skybox"
        | "scene-grid"
        | "scene-grid-axes"
        | "frustum-culling"
        | "cache-rendering"
        | "texture-input"
        | "multisampling"
        | "fxaa"
        | "temporal-aa"
        | "screen-space-reflections"
        | "ssr-clip-depth"
        | "screen-space-global-illumination"
        | "ssgi-indirect-light-enabled"
        | "ssgi-simulated-bounce-enabled"
        | "specular-aa"
        | "order-independent-transparency"
        | "fog-depth-enabled"
        | "fog-height-enabled"
        | "fog-transmit-enabled"
        | "ambient-occlusion"
        | "ao-dither"
        | "scene-hdr"
        | "scene-dithering"
        | "bloom"
        | "bloom-high-quality"
        | "bloom-bicubic-upscale"
        | "lens-flare"
        | "lens-flare-aspect-corrected"
        | "lens-flare-apply-dirt-texture"
        | "lens-flare-apply-starburst-texture"
        | "depth-of-field"
        | "scene-effect-depth"
        | "scene-effect-animate"
            if kind == ItemKind::SceneView3D =>
        {
            Type::Bool
        }
        "reflection-faces-per-frame"
        | "reflection-capture-texels-per-frame"
        | "reflection-filter-passes-per-frame"
        | "reflection-filter-texels-per-frame"
            if item_is_window(kind) || kind == ItemKind::SceneView3D =>
        {
            Type::Int
        }
        "shadow-map-size"
        | "shadow-cascades"
        | "bloom-levels"
        | "bloom-level-mask"
        | "lens-flare-ghost-count"
        | "lens-flare-blur-levels"
        | "texture-width"
        | "texture-height"
        | "multisample-count"
        | "progressive-aa"
        | "fxaa-search-steps"
        | "bake-denoise-passes"
        | "ssr-steps"
        | "ssgi-rays"
        | "ssgi-steps"
        | "ao-sample-rate"
        | "fog-volume-samples"
        | "fog-volume-density-samples"
        | "scene-effect-history-revision"
        | "render-extension-revision"
        | "render-stats-revision"
        | "particle-budget"
            if kind == ItemKind::SceneView3D =>
        {
            Type::Int
        }
        "scene-background"
        | "ambient-color"
        | "fog-color"
        | "scene-vignette-color"
        | "scene-grid-color"
            if kind == ItemKind::SceneView3D =>
        {
            Type::Color
        }
        "dof-blur-radius" | "lod-fade-width" if kind == ItemKind::SceneView3D => Type::Length,
        "lod-fade-distance" if kind == ItemKind::SceneView3D => Type::Float,
        "scene-tone-map" if kind == ItemKind::SceneView3D => Type::SceneToneMap,
        "environment-settings" if kind == ItemKind::SceneView3D => {
            Type::Record("SceneEnvironmentSettings3D".into())
        }
        "scene-lut"
        | "lens-flare-color-map"
        | "lens-flare-dirt-map"
        | "lens-flare-starburst-map"
            if kind == ItemKind::SceneView3D =>
        {
            Type::Image
        }
        "scene-lut-size" | "layer-mask" if kind == ItemKind::SceneView3D => Type::Int,
        "camera-yaw"
        | "camera-pitch"
        | "camera-distance"
        | "camera-fit-margin"
        | "camera-orthographic-height"
        | "camera-orthographic-zoom"
        | "scene-grid-height"
        | "scene-grid-spacing"
        | "light-yaw"
        | "light-elevation"
        | "ambient-intensity"
        | "shadow-bias"
        | "shadow-distance"
        | "shadow-cascade-blend"
        | "shadow-split-balance"
        | "environment-intensity"
        | "environment-yaw"
        | "environment-pitch"
        | "environment-roll"
        | "environment-horizon"
        | "skybox-yaw"
        | "skybox-pitch"
        | "skybox-roll"
        | "skybox-intensity"
        | "skybox-blur"
        | "scene-exposure"
        | "bake-indirect-factor"
        | "scene-effect-strength"
        | "scene-white-point"
        | "scene-brightness"
        | "scene-contrast"
        | "scene-saturation"
        | "scene-vignette-strength"
        | "scene-vignette-radius"
        | "scene-sharpness"
        | "scene-lut-strength"
        | "supersampling"
        | "temporal-aa-strength"
        | "fxaa-edge-threshold"
        | "fxaa-min-threshold"
        | "fxaa-subpixel"
        | "fxaa-strength"
        | "ssr-strength"
        | "ssr-distance"
        | "ssr-thickness"
        | "ssr-roughness-cutoff"
        | "ssr-scale"
        | "ssgi-strength"
        | "ssgi-simulated-bounce-factor"
        | "ssgi-occlusion"
        | "ssgi-radius"
        | "ssgi-thickness"
        | "ssgi-scale"
        | "render-scale"
        | "fog-near"
        | "fog-far"
        | "fog-density"
        | "fog-depth-curve"
        | "fog-height-start"
        | "fog-height-end"
        | "fog-height-curve"
        | "fog-transmit-curve"
        | "fog-volume-scattering"
        | "fog-volume-anisotropy"
        | "particle-time"
        | "ao-strength"
        | "ao-distance"
        | "ao-bias"
        | "ao-softness"
        | "bloom-strength"
        | "bloom-threshold"
        | "bloom-soft-knee"
        | "bloom-hdr-scale"
        | "bloom-bleed"
        | "bloom-hdr-max"
        | "lens-flare-strength"
        | "lens-flare-threshold"
        | "lens-flare-bloom-bias"
        | "lens-flare-bloom-scale"
        | "lens-flare-blur-amount"
        | "lens-flare-stretch-to-aspect"
        | "lens-flare-ghost-dispersal"
        | "lens-flare-halo-width"
        | "lens-flare-halo-strength"
        | "lens-flare-distortion"
        | "lens-flare-rotation"
        | "dof-focus-distance"
        | "dof-focus-range"
            if kind == ItemKind::SceneView3D =>
        {
            Type::Float
        }
        "canvas-commands" | "canvas-request-commands" if kind == ItemKind::Rectangle => {
            Type::RecordList("CanvasCommand".into())
        }
        "canvas-image-requests" if kind == ItemKind::Rectangle => {
            Type::RecordList("CanvasImageRequest".into())
        }
        "canvas-request-sources" if kind == ItemKind::Rectangle => {
            Type::RecordList("CanvasSnapshotSource".into())
        }
        "canvas-viewport-w" | "canvas-viewport-h" | "canvas-item-w" | "canvas-item-h"
        | "canvas-content-w" | "canvas-content-h" | "canvas-view-w" | "canvas-view-h"
        | "canvas-offset-x" | "canvas-offset-y" | "canvas-tile-size" | "canvas-tile-width"
        | "canvas-tile-height"
            if kind == ItemKind::Rectangle =>
        {
            Type::Length
        }
        "canvas-threaded"
        | "canvas-cooperative"
        | "canvas-context-idle"
        | "canvas-no-antialias"
        | "canvas-smooth"
        | "canvas-request-no-antialias"
        | "canvas-request-small-caps"
        | "canvas-request-oblique"
            if kind == ItemKind::Rectangle =>
        {
            Type::Bool
        }
        "canvas-paint-serial"
        | "canvas-request-id"
        | "canvas-request-kind"
        | "canvas-request-x"
        | "canvas-request-y"
        | "canvas-request-w"
        | "canvas-request-h"
            if kind == ItemKind::Rectangle =>
        {
            Type::Int
        }
        "canvas-request-text" | "canvas-request-directory" | "canvas-resource-directory"
            if kind == ItemKind::Rectangle =>
        {
            Type::String
        }
        "canvas-request-font" if kind == ItemKind::Rectangle => Type::Font,
        "canvas-request-scale" if kind == ItemKind::Rectangle => Type::Float,
        "canvas-request-exact-size" | "canvas-request-window-scale"
            if kind == ItemKind::Rectangle =>
        {
            Type::Bool
        }
        "canvas-request-output-w" | "canvas-request-output-h" if kind == ItemKind::Rectangle => {
            Type::Int
        }
        "canvas-request-content-w" | "canvas-request-content-h" | "canvas-request-radius"
            if kind == ItemKind::Rectangle =>
        {
            Type::Length
        }
        "canvas-request-background" if kind == ItemKind::Rectangle => Type::Brush,
        "commands" if kind == ItemKind::Path => Type::String,
        "path" if kind == ItemKind::PathView => Type::String,
        "item-width" | "item-height" if kind == ItemKind::PathView => Type::Length,
        "fill" | "stroke" if kind == ItemKind::Path => Type::Brush,
        "fill-even-odd" if kind == ItemKind::Path => Type::Bool,
        "stroke-line-cap" | "stroke-line-join" if kind == ItemKind::Path => Type::String,
        "stroke-dashes" if kind == ItemKind::Path => Type::IntList,
        "stroke-dash-offset" if kind == ItemKind::Path => Type::Length,
        "stroke-miter-limit" if kind == ItemKind::Path => Type::Float,
        "stroke-width"
            if matches!(
                kind,
                ItemKind::Path | ItemKind::Spinner | ItemKind::BusyIndicator
            ) =>
        {
            Type::Length
        }
        "fit" if kind == ItemKind::Path => Type::ImageFit,
        "viewbox-x" | "viewbox-y" | "viewbox-width" | "viewbox-height"
            if kind == ItemKind::Path =>
        {
            Type::Float
        }
        _ => return None,
    })
}

pub fn geometry_property(name: &str) -> Option<Type> {
    if builtins::scene_texture_size_axis(name).is_some() {
        return Some(Type::Int);
    }
    Some(match name {
        "layout-x"
        | "layout-y"
        | "layout-width"
        | "layout-height"
        | "window-bounds-x"
        | "window-bounds-y"
        | "window-bounds-width"
        | "window-bounds-height"
        | "available-width"
        | "available-height"
        | "baseline-offset" => Type::Length,
        "layout-ready" | "preload-ready" => Type::Bool,
        _ => return None,
    })
}

fn item_pane(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Pane | ItemKind::ControlFrame)
}

pub fn is_window(kind: &str) -> bool {
    item_is_window(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_is_window(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Window | ItemKind::ApplicationWindow)
}

fn content_geometry_owner(kind: &str) -> bool {
    item_content_geometry_owner(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_content_geometry_owner(kind: ItemKind) -> bool {
    item_pane(kind) || kind == ItemKind::ApplicationWindow
}

fn geometry_property_for(kind: &str, name: &str) -> Option<Type> {
    item_geometry_property_for(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
    )
}

fn spatial_pose_property_for(kind: ItemKind, name: &str) -> Option<Type> {
    if kind == ItemKind::Camera2D && name == "screen-center" {
        return Some(Type::Point2D);
    }
    builtins::scene_node_pose_property_for(kind, name)
}

fn item_geometry_property_for(kind: ItemKind, name: &str) -> Option<Type> {
    if let Some(ty) = spatial_pose_property_for(kind, name) {
        return Some(ty);
    }
    if !item_geometry_owner(kind)
        || matches!(name, "available-width" | "available-height")
            && !item_content_geometry_owner(kind)
        || builtins::scene_texture_size_axis(name).is_some() && kind != ItemKind::SceneView3D
        || name == "preload-ready" && !item_is_window(kind) && kind != ItemKind::SceneView3D
    {
        return None;
    }
    geometry_property(name)
}

pub fn geometry_owner(kind: &str) -> bool {
    item_geometry_owner(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_geometry_owner(kind: ItemKind) -> bool {
    !item_nonvisual_element(kind)
        && !matches!(
            kind,
            ItemKind::ComboPopup | ItemKind::TableColumn | ItemKind::SystemTrayIcon
        )
}

const HORIZONTAL_ANCHOR_LINES: &str = "left right horizontal-center";
const VERTICAL_ANCHOR_LINES: &str = "top bottom vertical-center baseline";
const ANCHOR_TARGETS: &[(&str, &str)] = &[
    ("anchor-fill", ""),
    ("anchor-center-in", ""),
    ("anchor-left", HORIZONTAL_ANCHOR_LINES),
    ("anchor-right", HORIZONTAL_ANCHOR_LINES),
    ("anchor-horizontal-center", HORIZONTAL_ANCHOR_LINES),
    ("anchor-top", VERTICAL_ANCHOR_LINES),
    ("anchor-bottom", VERTICAL_ANCHOR_LINES),
    ("anchor-vertical-center", VERTICAL_ANCHOR_LINES),
    ("anchor-baseline", VERTICAL_ANCHOR_LINES),
];

const ANCHOR_MARGINS: &[&str] = &[
    "anchor-margin",
    "anchor-left-margin",
    "anchor-right-margin",
    "anchor-top-margin",
    "anchor-bottom-margin",
];

pub fn is_anchor_property(name: &str) -> bool {
    ANCHOR_MARGINS.contains(&name) || anchor_target_lines(name).is_some()
}

/// An empty line list denotes an anchor to a whole item.
pub fn anchor_target_lines(name: &str) -> Option<&'static str> {
    ANCHOR_TARGETS
        .iter()
        .find_map(|&(property, lines)| (property == name).then_some(lines))
}

/// Warn about authored sizes whose axis is always supplied by parent anchors.
/// Run on source that has already passed semantic validation.
pub fn anchor_size_warnings(document: &ast::Document) -> Vec<Diagnostic> {
    const AXES: [(&str, &str, &str); 2] = [
        ("width", "anchor-left", "anchor-right"),
        ("height", "anchor-top", "anchor-bottom"),
    ];

    fn walk(members: &[Member], visit: &mut impl FnMut(&Member)) {
        for member in members {
            visit(member);
            match member {
                Member::Element(element) => walk(&element.members, visit),
                Member::SlotFill { members, .. } => walk(members, visit),
                _ => {}
            }
        }
    }

    fn parent_anchor(binding: &ast::Binding) -> bool {
        if binding.two_way {
            return false;
        }
        let target = match &binding.value.kind {
            ExprKind::Reference(target) => target.as_str(),
            ExprKind::Literal {
                value,
                ty: Type::String,
            } => {
                let Some(text) = value
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
                else {
                    return false;
                };
                text
            }
            _ => return false,
        };
        if binding.name == "anchor-fill" {
            return target == "parent";
        }
        target.strip_prefix("parent.").is_some_and(|line| {
            anchor_target_lines(&binding.name).is_some_and(|lines| {
                lines
                    .split_ascii_whitespace()
                    .any(|allowed| line == allowed)
            })
        })
    }

    let components: BTreeMap<_, _> = document
        .components
        .iter()
        .map(|component| (component.name.as_str(), component))
        .collect();
    let mut state_axes = BTreeMap::<&str, [bool; 2]>::new();
    for component in &document.components {
        let mut changed = [false; 2];
        walk(&component.members, &mut |member| {
            if let Member::States(block) = member {
                for change in block.states.iter().flat_map(|state| &state.changes) {
                    let name = change.name.rsplit('.').next().unwrap_or_default();
                    for (axis, (_, start, end)) in AXES.iter().enumerate() {
                        changed[axis] |= name == "anchor-fill" || name == *start || name == *end;
                    }
                }
            }
        });
        // A derived component can change anchors declared in a base component.
        let mut current = Some(component);
        while let Some(component) = current {
            let axes = state_axes.entry(component.name.as_str()).or_default();
            let combined = [axes[0] || changed[0], axes[1] || changed[1]];
            if combined == *axes {
                break;
            }
            *axes = combined;
            current = components.get(component.base.as_str()).copied();
        }
    }

    let mut warnings = Vec::new();
    for component in &document.components {
        let changed = state_axes
            .get(component.name.as_str())
            .copied()
            .unwrap_or_default();
        walk(&component.members, &mut |member| {
            let Member::Element(element) = member else {
                return;
            };
            let bindings = &element.members;
            let fill = named_binding(bindings, "anchor-fill").is_some_and(parent_anchor);
            for (axis, (size, start, end)) in AXES.iter().enumerate() {
                let Some(binding) = named_binding(bindings, size) else {
                    continue;
                };
                if changed[axis] || binding.two_way {
                    continue;
                }
                let start_anchor = named_binding(bindings, start);
                let end_anchor = named_binding(bindings, end);
                if start_anchor.map_or(fill, parent_anchor)
                    && end_anchor.map_or(fill, parent_anchor)
                {
                    let anchors = match (start_anchor, end_anchor) {
                        (Some(_), Some(_)) => format!("`{start}` and `{end}`"),
                        _ => "`anchor-fill`".into(),
                    };
                    warnings.push(Diagnostic {
                        span: binding.span,
                        message: format!(
                            "`{size}` does not set the actual layout size because both edges are set by {anchors}"
                        ),
                    });
                }
            }
        });
    }
    warnings
}

pub fn anchor_placement_allowed(parent: &str, child: &str) -> bool {
    if !geometry_owner(child) {
        return false;
    }
    if matches!(parent, "Page" | "ApplicationWindow")
        && matches!(child, "PageHeader" | "PageFooter")
        || parent == "ApplicationWindow" && child == "MenuBar"
    {
        return false;
    }
    !matches!(
        parent,
        "HorizontalLayout"
            | "VerticalLayout"
            | "HorizontalBox"
            | "VerticalBox"
            | "GridLayout"
            | "FlowLayout"
            | "FlexboxLayout"
            | "Row"
            | "StackLayout"
            | "StackView"
            | "SwipeView"
            | "SplitView"
            | "ListView"
            | "StandardListView"
            | "GridView"
            | "TreeView"
            | "TableView"
            | "StandardTableView"
            | "TableRow"
            | "TreeRow"
            | "TabBar"
            | "TabWidget"
            | "Loader"
            | "DynamicContainer"
            | "ToolBar"
            | "MenuBar"
            | "Dialog"
            | "Drawer"
            | "PopupWindow"
            | "Menu"
            | "GroupBox"
            | "Expander"
            | "RadioGroup"
            | "DialogButtonBox"
            | "SwipeContent"
            | "SwipeLeft"
            | "SwipeRight"
            | "PageHeader"
            | "PageFooter"
            | "TimePicker"
            | "SwipeDelegate"
    ) && !matches!(
        child,
        "ButtonContent"
            | "ComboContent"
            | "ComboIndicator"
            | "ProgressTrack"
            | "ProgressFill"
            | "SliderHandle"
            | "RangeLowerHandle"
            | "RangeUpperHandle"
            | "ScrollTrack"
            | "ScrollThumb"
            | "SpinUpIndicator"
            | "SpinDownIndicator"
            | "ToggleIndicator"
            | "SwitchThumb"
            | "SplitHandle"
    )
}

const LAYOUT_ITEM_PROPERTIES: &[(&str, Type)] = &[
    ("x", Type::Length),
    ("y", Type::Length),
    ("width", Type::Length),
    ("height", Type::Length),
    ("min-width", Type::Length),
    ("min-height", Type::Length),
    ("preferred-width", Type::Length),
    ("preferred-height", Type::Length),
    ("max-width", Type::Length),
    ("max-height", Type::Length),
    ("transform-origin-x", Type::Length),
    ("transform-origin-y", Type::Length),
    ("horizontal-stretch", Type::Float),
    ("vertical-stretch", Type::Float),
    ("z", Type::Float),
    ("opacity", Type::Float),
    ("transform-rotation", Type::Float),
    ("transform-scale", Type::Float),
    ("transform-scale-x", Type::Float),
    ("transform-scale-y", Type::Float),
    ("transform", Type::Transform2D),
    ("visible", Type::Bool),
    ("cache-rendering-hint", Type::Bool),
    ("layout-direction", Type::LayoutDirection),
    ("layout-order", Type::Int),
    ("row", Type::Int),
    ("col", Type::Int),
    ("rowspan", Type::Int),
    ("colspan", Type::Int),
    ("cross-axis-self-alignment", Type::CrossAxisAlignment),
];

pub fn layout_item_property_names() -> impl Iterator<Item = &'static str> {
    LAYOUT_ITEM_PROPERTIES
        .iter()
        .map(|(name, _)| *name)
        .chain(ANCHOR_TARGETS.iter().map(|(name, _)| *name))
        .chain(ANCHOR_MARGINS.iter().copied())
}

pub fn layout_item_property(name: &str) -> Option<Type> {
    LAYOUT_ITEM_PROPERTIES
        .iter()
        .find(|(property, _)| *property == name)
        .map(|(_, ty)| ty.clone())
        .or_else(|| ANCHOR_MARGINS.contains(&name).then_some(Type::Length))
        .or_else(|| anchor_target_lines(name).map(|_| Type::String))
}

fn item_linear_layout(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::VerticalBox
            | ItemKind::HorizontalBox
            | ItemKind::VerticalLayout
            | ItemKind::HorizontalLayout
            | ItemKind::FlowLayout
            | ItemKind::FlexboxLayout
            | ItemKind::ToolBar
            | ItemKind::DialogButtonBox
            | ItemKind::PopupWindow
            | ItemKind::SwipeContent
            | ItemKind::SwipeLeft
            | ItemKind::SwipeRight
            | ItemKind::GroupBox
            | ItemKind::Expander
            | ItemKind::TimePicker
            | ItemKind::PageHeader
            | ItemKind::PageFooter
    )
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

fn text_input(kind: &str) -> bool {
    item_text_input(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_text_input(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::TextInput
            | ItemKind::LineEdit
            | ItemKind::SearchField
            | ItemKind::TextEdit
            | ItemKind::TextArea
    )
}

fn focus_target_kind(kind: &str) -> bool {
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

fn item_toggle(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::CheckBox | ItemKind::Switch)
}

fn item_has_font(kind: ItemKind) -> bool {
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

fn picker_popup(kind: &str) -> bool {
    item_picker_popup(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_picker_popup(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::DatePickerPopup
            | ItemKind::TimePickerPopup
            | ItemKind::ColorPickerPopup
            | ItemKind::FontPickerPopup
    )
}

fn item_time_picker(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::TimePicker | ItemKind::TimePickerPopup)
}

fn table_view(kind: &str) -> bool {
    item_table_view(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_table_view(kind: ItemKind) -> bool {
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

fn focus_handler(event: &str) -> bool {
    matches!(
        event,
        "focus-gained" | "focus-lost" | "focus-changed-event" | "focus-within-changed"
    )
}

fn key_handler(event: &str) -> bool {
    matches!(
        event,
        "capture-key-pressed" | "capture-key-released" | "key-pressed" | "key-released"
    )
}

fn control_event(kind: &str, event: &str) -> bool {
    item_control_event(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        event,
    )
}

fn item_control_event(kind: ItemKind, event: &str) -> bool {
    let kind = item_delegate_base(kind).unwrap_or(kind);
    if kind.is_push_button() {
        return matches!(
            event,
            "clicked"
                | "double-clicked"
                | "press-and-hold"
                | "pressed"
                | "released"
                | "canceled"
                | "toggled"
        );
    }
    if kind == ItemKind::SystemTrayIcon {
        return event == "clicked";
    }
    if kind == ItemKind::SwipeGestureHandler {
        return matches!(event, "moved" | "swiped" | "cancelled");
    }
    if kind == ItemKind::HoverHandler {
        return matches!(event, "entered" | "moved" | "exited");
    }
    if kind == ItemKind::ScaleRotateGestureHandler {
        return matches!(event, "started" | "updated" | "ended" | "cancelled");
    }
    if event == "scrolled" {
        return item_viewport_kind(kind) && kind != ItemKind::Flickable;
    }
    if event == "flicked" {
        return kind == ItemKind::Flickable;
    }
    if event == "refresh-requested" {
        return item_viewport_kind(kind);
    }
    if kind == ItemKind::TreeView {
        return matches!(
            event,
            "changed" | "expanded" | "collapsed" | "selection-changed"
        );
    }
    if item_selection_list(kind) && event == "selection-changed" {
        return true;
    }
    if kind == ItemKind::SplitView {
        return event == "resized";
    }
    matches!(kind, ItemKind::TextInput | ItemKind::LineEdit)
        && matches!(event, "edited" | "accepted")
        || builtins::item_editing_finished_editor(kind) && event == "editing-finished"
        || kind == ItemKind::SearchField
            && matches!(
                event,
                "edited" | "accepted" | "selected" | "search-triggered"
            )
        || matches!(kind, ItemKind::TextEdit | ItemKind::TextArea) && event == "edited"
        || (item_toggle(kind) || kind == ItemKind::GroupBox) && event == "toggled"
        || kind == ItemKind::Expander && event == "expanded-changed"
        || kind == ItemKind::CheckBox && event == "check-state-changed"
        || matches!(
            kind,
            ItemKind::Slider | ItemKind::RangeSlider | ItemKind::Dial
        ) && matches!(event, "changed" | "released")
        || kind == ItemKind::ScrollBar && event == "changed"
        || matches!(kind, ItemKind::SpinBox | ItemKind::DoubleSpinBox) && event == "edited"
        || matches!(
            kind,
            ItemKind::ComboBox | ItemKind::RadioGroup | ItemKind::ButtonGroup
        ) && event == "selected"
        || kind == ItemKind::ComboBox && matches!(event, "edited" | "accepted")
        || matches!(
            kind,
            ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView
        ) && event == "value-selected"
        || builtins::item_navigation_move_event(kind) == Some(event)
        || matches!(kind, ItemKind::TabBar | ItemKind::TabWidget) && event == "tab-close-requested"
        || matches!(
            kind,
            ItemKind::TabWidget
                | ItemKind::TabBar
                | ItemKind::SwipeView
                | ItemKind::PageIndicator
                | ItemKind::ListView
                | ItemKind::GridView
                | ItemKind::StandardListView
                | ItemKind::Tumbler
                | ItemKind::PathView
        ) && event == "changed"
        || item_table_view(kind)
            && matches!(
                event,
                "current-row-changed"
                    | "current-cell-changed"
                    | "selection-changed"
                    | "sort-ascending"
                    | "sort-descending"
                    | "column-moved"
                    | "row-moved"
            )
        || kind == ItemKind::Dialog
            && matches!(
                event,
                "accepted" | "rejected" | "applied" | "reset" | "help-requested" | "discarded"
            )
        || matches!(kind, ItemKind::Drawer | ItemKind::PopupWindow)
            && matches!(event, "opened" | "closed")
        || kind == ItemKind::StackView && event == "changed"
        || kind == ItemKind::StackPage
            && matches!(
                event,
                "leave-requested" | "activated" | "deactivated" | "removed"
            )
        || matches!(kind, ItemKind::Calendar | ItemKind::MonthGrid)
            && matches!(event, "changed" | "month-changed")
        || kind == ItemKind::MonthGrid && event == "activated"
        || kind == ItemKind::TimePicker && event == "changed"
        || kind == ItemKind::SwipeDelegate && matches!(event, "clicked" | "changed" | "full-swiped")
        || kind.is_component_loader() && event == "loaded"
        || kind == ItemKind::DynamicContainer && event == "mounted"
        || kind == ItemKind::Repeater3D && builtins::SCENE_REPEATER_EVENTS.contains(&event)
        || kind == ItemKind::StyledText && event == "link-activated"
        || kind == ItemKind::AnimatedImage && event == "finished"
        || kind == ItemKind::Rectangle && event == "canvas-frame-result"
        || matches!(kind, ItemKind::Timer | ItemKind::FrameAnimation) && event == "triggered"
        || kind == ItemKind::GameClock && event == "step"
        || kind == ItemKind::FileDialog
            && matches!(event, "accepted" | "exported" | "canceled" | "failed")
        || kind == ItemKind::MessageDialog
            && matches!(event, "accepted" | "rejected" | "finished" | "failed")
        || item_is_window(kind)
            && matches!(
                event,
                "close-requested" | builtins::GAMEPAD_CHANGED | builtins::APPLICATION_STATE_CHANGED
            )
        || item_picker_popup(kind) && matches!(event, "accepted" | "canceled")
        || matches!(
            kind,
            ItemKind::MenuItem | ItemKind::Action | ItemKind::ActionGroup | ItemKind::DelayButton
        ) && event == "activated"
        || kind == ItemKind::Shortcut && matches!(event, "activated" | "activated-ambiguously")
        || matches!(kind, ItemKind::FocusScope | ItemKind::CustomItem)
            && (key_handler(event) || focus_handler(event))
        || kind == ItemKind::WheelHandler && event == "wheel"
        || kind == ItemKind::TouchArea && event == "hit-test"
        || matches!(kind, ItemKind::TouchArea | ItemKind::CustomItem)
            && matches!(
                event,
                "pointer-event" | "scroll-event" | "moved" | "double-clicked" | "press-and-hold"
            )
        || kind == ItemKind::DragArea && matches!(event, "drag-started" | "drag-finished")
        || kind == ItemKind::DropArea
            && matches!(
                event,
                "entered"
                    | "position-changed"
                    | "exited"
                    | "dropped"
                    | "files-entered"
                    | "files-dropped"
                    | "files-failed"
            )
}

/// Whether an element kind declares an event, independently of instance constraints.
pub fn builtin_event(kind: &str, event: &str) -> bool {
    item_builtin_event(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        event,
    )
}

pub fn supports_linked_action(kind: &str) -> bool {
    matches!(
        kind,
        "Button" | "ToolButton" | "RoundButton" | "MenuItem" | "Shortcut"
    )
}

pub fn linked_action_owns_handler(event: &str) -> bool {
    !matches!(
        event,
        "press-and-hold" | "double-clicked" | "pressed" | "released" | "canceled"
    )
}

pub fn linked_action_owns_property(property: &str) -> bool {
    matches!(property, "checked" | "checkable" | "shortcut")
}

pub fn item_builtin_event(kind: ItemKind, event: &str) -> bool {
    let kind = item_delegate_base(kind).unwrap_or(kind);
    (matches!(
        kind,
        ItemKind::StandardButton | ItemKind::TouchArea | ItemKind::CustomItem
    ) && event == "clicked")
        || item_control_event(kind, event)
        || builtins::spatial_physics_event(kind, event)
        || builtins::area_2d_event(kind, event)
}

fn scene_repeater_delegate(members: &[Member]) -> Option<&str> {
    members.iter().find_map(|member| match member {
        Member::Element(element) => Some(element.ty.as_str()),
        _ => None,
    })
}

pub fn event_parameters<'a>(
    kind: &str,
    event: &str,
    combo_value: Option<&'a Type>,
    span: Span,
) -> Result<&'a [Type]> {
    item_event_parameters(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        event,
        combo_value,
        span,
    )
}

pub fn item_event_parameters<'a>(
    kind: ItemKind,
    event: &str,
    combo_value: Option<&'a Type>,
    span: Span,
) -> Result<&'a [Type]> {
    let kind = item_delegate_base(kind).unwrap_or(kind);
    let scrolled = matches!(event, "scrolled" | "flicked" | "refresh-requested");
    let key_handler =
        matches!(kind, ItemKind::FocusScope | ItemKind::CustomItem) && key_handler(event);
    Ok(match kind {
        kind if event == "body-contact" && builtins::spatial_physics_event(kind, event) => {
            &[Type::Int, Type::PhysicsContact3DList]
        }
        ItemKind::CharacterController3D if event == "shape-hit" => {
            &[Type::Int, Type::Point3D, Type::Vector3D, Type::Vector3D]
        }
        kind if builtins::spatial_physics_event(kind, event) => &[Type::Int],
        kind if builtins::area_2d_event(kind, event) => &[Type::String, Type::Int],
        ItemKind::Rectangle if event == "canvas-frame-result" => &[
            Type::Int,
            Type::TextureData2D,
            Type::String,
            Type::Length,
            Type::String,
            Type::Image,
        ],
        _ if scrolled => &[],
        _ if event == "editing-finished" => &[Type::String, Type::Bool],
        _ if event == "current-cell-changed" => &[Type::Int, Type::Int],
        _ if event == "tab-close-requested" => &[Type::Int, Type::String],
        kind if item_is_window(kind) && event == builtins::GAMEPAD_CHANGED => {
            builtins::GAMEPAD_PARAMETER_TYPES
        }
        _ if matches!(event, "column-moved" | "tab-moved" | "page-moved") => {
            &[Type::Int, Type::Int]
        }
        _ if event == "row-moved" => &[Type::Int, Type::Int, Type::Int],
        _ if event == builtins::APPLICATION_STATE_CHANGED => &[Type::ApplicationState],
        ItemKind::FocusScope | ItemKind::CustomItem if key_handler => &[Type::KeyEvent],
        ItemKind::WheelHandler if event == "wheel" => &[Type::WheelEvent],
        ItemKind::TouchArea if event == "hit-test" => &[Type::Point2D],
        ItemKind::TouchArea | ItemKind::CustomItem if event == "scroll-event" => {
            &[Type::WheelEvent]
        }
        ItemKind::TouchArea | ItemKind::CustomItem if event == "pointer-event" => {
            &[Type::PointerEvent]
        }
        ItemKind::FocusScope | ItemKind::CustomItem if event == "focus-within-changed" => {
            &[Type::Bool, Type::FocusReason]
        }
        ItemKind::FocusScope | ItemKind::CustomItem if focus_handler(&event) => {
            &[Type::FocusReason]
        }
        ItemKind::Slider | ItemKind::Dial | ItemKind::DoubleSpinBox | ItemKind::ScrollBar => {
            &[Type::Float]
        }
        ItemKind::RangeSlider => &[Type::Float, Type::Float],
        ItemKind::Calendar | ItemKind::MonthGrid => &[Type::Date],
        ItemKind::TimePicker => &[Type::Time],
        ItemKind::TimePickerPopup if event == "accepted" => &[Type::Time],
        ItemKind::DatePickerPopup if event == "accepted" => &[Type::Date],
        ItemKind::ColorPickerPopup if event == "accepted" => &[Type::Color],
        ItemKind::FontPickerPopup if event == "accepted" => &[Type::Font],
        ItemKind::FileDialog if event == "accepted" => &[Type::StringList],
        ItemKind::MessageDialog if event == "finished" => &[Type::StandardButtonKind],
        kind if item_native_dialog(kind) && event == "failed" => &[Type::String],
        ItemKind::GroupBox | ItemKind::Expander => &[Type::Bool],
        ItemKind::CheckBox if event == "check-state-changed" => &[Type::CheckState],
        ItemKind::StackView => &[Type::String, Type::Int],
        ItemKind::StackPage if event == "leave-requested" => &[Type::String, Type::Bool],
        ItemKind::SwipeDelegate if matches!(event, "changed" | "full-swiped") => &[Type::SwipeSide],
        ItemKind::StyledText => &[Type::String],
        ItemKind::FrameAnimation | ItemKind::GameClock => &[Type::Float, Type::Float, Type::Int],
        ItemKind::DragArea if event == "drag-finished" => &[Type::DragAction],
        ItemKind::DropArea if matches!(event, "entered" | "dropped") => {
            &[Type::String, Type::DragAction]
        }
        ItemKind::DropArea if event == "position-changed" => &[Type::Length, Type::Length],
        ItemKind::DropArea if matches!(event, "files-entered" | "files-dropped") => {
            &[Type::StringList]
        }
        ItemKind::DropArea if event == "files-failed" => &[Type::String],
        ItemKind::SpinBox
        | ItemKind::TabWidget
        | ItemKind::TabBar
        | ItemKind::SwipeView
        | ItemKind::PageIndicator
        | ItemKind::ListView
        | ItemKind::GridView
        | ItemKind::StandardListView
        | ItemKind::TableView
        | ItemKind::StandardTableView
        | ItemKind::TreeView => &[Type::Int],
        ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView
            if event == "value-selected" =>
        {
            let Some(ty) = combo_value else {
                return fail(
                    span,
                    format!("value-selected requires a record {kind} model"),
                );
            };
            std::slice::from_ref(ty)
        }
        ItemKind::Tumbler | ItemKind::PathView => &[Type::Int],
        ItemKind::ComboBox
        | ItemKind::RadioGroup
        | ItemKind::ButtonGroup
        | ItemKind::ActionGroup
        | ItemKind::SearchField => &[Type::String],
        ItemKind::TextEdit | ItemKind::TextArea => &[Type::String],
        _ => &[],
    })
}

pub fn event_return_type(kind: &str, event: &str) -> Option<Type> {
    item_event_return_type(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        event,
    )
}

pub fn item_event_return_type(kind: ItemKind, event: &str) -> Option<Type> {
    if matches!(
        (kind, event),
        (
            ItemKind::Window | ItemKind::ApplicationWindow,
            "close-requested"
        ) | (ItemKind::StackPage, "leave-requested")
            | (ItemKind::TouchArea, "hit-test")
    ) {
        Some(Type::Bool)
    } else if matches!(kind, ItemKind::FocusScope | ItemKind::CustomItem) && key_handler(event)
        || matches!(
            (kind, event),
            (ItemKind::WheelHandler, "wheel")
                | (ItemKind::TouchArea | ItemKind::CustomItem, "scroll-event")
        )
    {
        Some(Type::EventResult)
    } else {
        None
    }
}

/// The resolved target of a visual element declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoweredElementKind<'a> {
    Builtin(ItemKind),
    Component(&'a str),
}

impl<'a> LoweredElementKind<'a> {
    pub fn name(self) -> &'a str {
        match self {
            Self::Builtin(kind) => kind.name(),
            Self::Component(symbol) => symbol,
        }
    }

    fn builtin(self) -> Option<ItemKind> {
        match self {
            Self::Builtin(kind) => Some(kind),
            Self::Component(_) => None,
        }
    }
}

/// Validated members of one source component, in lowering order.
pub enum LoweredMember<'a> {
    Property(ir::Property),
    Callback(ir::Callback),
    InstanceHandler(ir::Callback),
    ClipboardPaste(ir::ClipboardPaste),
    BeginElement {
        kind: LoweredElementKind<'a>,
        delegate: Option<&'a str>,
        id: Option<&'a str>,
        key: String,
        span: Span,
    },
    Binding(ir::Binding),
    ActionRef {
        owner: String,
        span: Span,
    },
    ActionGroupRef {
        membership: ir::ActionGroupRef,
        span: Span,
    },
    ScrollTarget {
        target: String,
        span: Span,
    },
    SplitFill {
        target: String,
        span: Span,
    },
    RadioGroupRef {
        group: String,
        span: Span,
    },
    CheckGroupRef {
        group: String,
        property: &'static str,
        span: Span,
    },
    InstanceLayout(ir::Binding),
    Condition(ir::Expr),
    ControlLink(ir::Binding),
    InstanceLink(ir::Binding),
    RowLink(ir::Binding),
    Animation(ir::Animation),
    StateSelection(ir::StateSelection),
    StateBinding(ir::StateBinding),
    StateTiming(ir::StateTiming),
    InitialFocus {
        target: String,
        span: Span,
    },
    Repeat {
        model: ir::Expr,
        item: String,
        index: Option<String>,
    },
    Handler(ir::Callback),
    EndElement,
}

/// A source reference resolved by the same rules that lower the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolReference {
    pub usage: Span,
    pub spelling: String,
    /// Index of the referenced identifier in a dotted name.
    pub segment: usize,
    pub declaration: Span,
    pub name: String,
}

type SymbolReferences = std::rc::Rc<std::cell::RefCell<Vec<SymbolReference>>>;

pub fn resolve_symbols(
    doc: &ast::Document,
) -> std::result::Result<Vec<SymbolReference>, Vec<Diagnostic>> {
    let references = SymbolReferences::default();
    let doc = crate::declare_handles(doc);
    analyze_components(&doc, Some(references.clone()), |_, _| {})?;
    Ok(std::rc::Rc::unwrap_or_clone(references).into_inner())
}

/// Hand off each component only after its names, types and bindings are valid.
pub fn for_each_component(
    doc: &ast::Document,
    emit: impl FnMut(&ast::Component, Vec<LoweredMember<'_>>),
) -> std::result::Result<(), Vec<Diagnostic>> {
    analyze_components(doc, None, emit)
}

fn analyze_components(
    doc: &ast::Document,
    references: Option<SymbolReferences>,
    mut emit: impl FnMut(&ast::Component, Vec<LoweredMember<'_>>),
) -> std::result::Result<(), Vec<Diagnostic>> {
    if !doc.imports.is_empty() {
        return Err(vec![Diagnostic {
            span: doc.imports[0].span,
            message: "resolve imports before semantic analysis".into(),
        }]);
    }
    let records = validate_records(doc).map_err(|error| vec![error])?;
    let definitions: BTreeMap<_, _> = doc
        .components
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();
    if let Some(references) = &references {
        for record in &doc.records {
            for field in &record.fields {
                if let Type::Record(name) = &field.ty
                    && let Some(target) = records.get(name.as_ref())
                {
                    references.borrow_mut().push(SymbolReference {
                        usage: field.type_span,
                        spelling: String::new(),
                        segment: 0,
                        declaration: target.span,
                        name: target.name.clone(),
                    });
                }
            }
        }
        for component in &doc.components {
            if let Some(base) = definitions.get(component.base.as_str()) {
                references.borrow_mut().push(SymbolReference {
                    usage: component.base_span,
                    spelling: String::new(),
                    segment: 0,
                    declaration: base.span,
                    name: base.name.clone(),
                });
            }
        }
    }
    let mut inherited = BTreeMap::new();
    let mut active = BTreeSet::new();
    let mut components = doc
        .components
        .iter()
        .map(|c| {
            inherit(
                c,
                &definitions,
                &mut inherited,
                &mut active,
                references.as_ref(),
            )
        })
        .collect::<Result<Vec<_>>>()
        .map_err(|error| vec![error])?;
    let mut names = BTreeSet::new();
    let mut definitions = BTreeMap::new();
    let mut errors = Vec::new();
    for c in &components {
        if !names.insert(rust_name(&c.name)) {
            errors.push(Diagnostic {
                span: c.span,
                message: format!("duplicate component `{}`", c.name),
            });
        } else {
            definitions.insert(c.name.as_str(), c);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    for component in &components {
        crate::spatial::verify(component, &definitions).map_err(|error| vec![error])?;
        crate::loader::verify_scene_components(component, &definitions)
            .map_err(|error| vec![error])?;
    }
    for component in &mut components {
        crate::loader::elaborate(component).map_err(|error| vec![error])?;
    }
    let row_content = specialize_filled_rows(&mut components, &records)?;
    let placed = crate::slots::place(components, row_content).map_err(|error| vec![error])?;
    let definitions: BTreeMap<_, _> = placed
        .iter()
        .map(|placed| (placed.component.name.as_str(), &placed.component))
        .collect();
    let mut scopes = register_placed_scopes(&placed, &definitions, &records, references)?;
    let callbacks = std::rc::Rc::new(resolve_callbacks(&scopes).map_err(|error| vec![error])?);
    let mut validated = Vec::new();
    for placed in &placed {
        let c = &placed.component;
        let Some(mut scope) = scopes.remove(c.name.as_str()) else {
            errors.push(Diagnostic {
                span: c.span,
                message: format!("missing scope for component {}", c.name),
            });
            continue;
        };
        scope.callback_catalog = Some(callbacks.clone());
        match ActionGroups::resolve(&scope.owners) {
            Ok(groups) => scope.action_groups = std::rc::Rc::new(groups),
            Err(error) => {
                errors.push(error);
                continue;
            }
        }
        match component(c, scope) {
            Ok(members) => validated.push((c, members)),
            Err(e) => errors.push(e),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    check_composition(&validated, &doc.source_files).map_err(|error| vec![error])?;
    for (c, members) in validated {
        emit(c, members);
    }
    Ok(())
}

fn register_placed_scopes<'a>(
    placed: &'a [crate::slots::PlacedComponent],
    definitions: &'a BTreeMap<&'a str, &'a ast::Component>,
    records: &BTreeMap<&'a str, &'a ast::RecordDef>,
    references: Option<SymbolReferences>,
) -> std::result::Result<BTreeMap<&'a str, Scope<'a>>, Vec<Diagnostic>> {
    let mut errors = Vec::new();
    let mut scopes = BTreeMap::new();
    for placed in placed {
        let c = &placed.component;
        let mut scope = Scope {
            records: records.clone(),
            definitions: Some(definitions),
            component_name: &c.name,
            global: c.global,
            placement_names: &placed.scopes,
            references: references.clone(),
            ..Scope::default()
        };
        for (&name, definition) in definitions {
            if !definition.global || name == c.name {
                continue;
            }
            let global = format!("__global_{name}");
            if let Err(error) = scope.register(
                definitions,
                &[],
                name,
                &global,
                Some("root"),
                definition.span,
                None,
            ) {
                errors.push(error);
            }
        }
        match scope.register(definitions, &c.members, &c.base, "root", None, c.span, None) {
            Ok(()) => {
                scopes.insert(c.name.as_str(), scope);
            }
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(scopes)
}

fn specialize_filled_rows(
    components: &mut Vec<ast::Component>,
    records: &BTreeMap<&str, &ast::RecordDef>,
) -> std::result::Result<BTreeMap<String, Vec<Member>>, Vec<Diagnostic>> {
    use crate::row_slots;
    if !components
        .iter()
        .any(|component| row_slots::has_specializations(&component.base, &component.members))
    {
        return Ok(BTreeMap::new());
    }
    let originals = components.clone();
    let definitions: BTreeMap<_, _> = originals.iter().map(|c| (c.name.as_str(), c)).collect();
    let preview =
        crate::slots::place(originals.clone(), BTreeMap::new()).map_err(|error| vec![error])?;
    let preview_definitions = preview
        .iter()
        .map(|entry| (entry.component.name.as_str(), &entry.component))
        .collect();
    let mut scopes = register_placed_scopes(&preview, &preview_definitions, records, None)?;
    let callbacks = std::rc::Rc::new(resolve_callbacks(&scopes).map_err(|error| vec![error])?);
    let mut generated = Vec::new();
    let mut names: BTreeSet<_> = components.iter().map(|c| rust_name(&c.name)).collect();
    names.extend(records.keys().map(|name| rust_name(name)));
    for component in components.iter_mut() {
        if !row_slots::has_specializations(&component.base, &component.members) {
            continue;
        }
        let Some(mut scope) = scopes.remove(component.name.as_str()) else {
            return Err(vec![Diagnostic {
                span: component.span,
                message: format!("missing row template scope for {}", component.name),
            }]);
        };
        scope.callback_catalog = Some(callbacks.clone());
        specialize_row_members(
            &component.base,
            &mut component.members,
            &definitions,
            &scope,
            &mut names,
            &mut generated,
        )
        .map_err(|error| vec![error])?;
    }
    let mut row_content = BTreeMap::new();
    for (component, content) in generated {
        row_content.insert(component.name.clone(), content);
        components.push(component);
    }
    Ok(row_content)
}

fn specialize_row_members(
    parent: &str,
    members: &mut [Member],
    definitions: &BTreeMap<&str, &ast::Component>,
    scope: &Scope<'_>,
    names: &mut BTreeSet<String>,
    generated: &mut Vec<(ast::Component, Vec<Member>)>,
) -> Result<()> {
    for member in members {
        let Member::Element(element) = member else {
            continue;
        };
        if crate::row_slots::needs_specialization(parent, element) {
            let definition = definitions
                .get(element.ty.as_str())
                .ok_or_else(|| Diagnostic {
                    span: element.type_span,
                    message: format!("unknown component {}", element.ty),
                })?;
            let caller = scope
                .owners
                .values()
                .find_map(|owner| (owner.span == element.span).then_some(owner.placement?));
            let caller = caller
                .and_then(|placement| placement.caller.as_ref())
                .map(|(_, parent)| parent.as_str())
                .ok_or_else(|| Diagnostic {
                    span: element.span,
                    message: "missing scope for composed row".into(),
                })?;
            let repeat = element.repeat.clone().ok_or_else(|| Diagnostic {
                span: element.span,
                message: "missing row model for composed row".into(),
            })?;
            let row = expression(&repeat.model, scope, caller)?
                .ty
                .repeat_item()
                .ok_or_else(|| Diagnostic {
                    span: repeat.model.span,
                    message: "repeat expects an integer or a list model".into(),
                })?;
            let mut row_scope = scope.clone();
            row_scope.parameters.insert(repeat.item.clone(), row);
            if let Some(index) = repeat.index {
                row_scope.parameters.insert(index, Type::Int);
            }
            let value_type = |name: &str, span| {
                expression(
                    &ast::Expr {
                        kind: ExprKind::Reference(name.into()),
                        span,
                    },
                    &row_scope,
                    caller,
                )
                .map(|value| value.ty)
            };
            let callback = |name: &str, span| {
                let value = name.split_once('.').and_then(|(head, name)| {
                    let owner = scope.receiver(caller, head)?;
                    scope.callback_info(owner, name)
                });
                value
                    .map(|callback| callback.signature.clone())
                    .ok_or_else(|| Diagnostic {
                        span,
                        message: format!("unknown callback {name}"),
                    })
            };
            let symbol = (generated.len()..)
                .find_map(|index| {
                    let symbol = format!("Xrack-Filled-Row-{index}");
                    names.insert(rust_name(&symbol)).then_some(symbol)
                })
                .ok_or_else(|| Diagnostic {
                    span: element.span,
                    message: "cannot name composed row".into(),
                })?;
            generated.push(crate::row_slots::specialize(
                element,
                definition,
                symbol,
                value_type,
                callback,
                &|name| {
                    scope
                        .receiver(caller, name)
                        .is_some_and(|owner| !owner.starts_with("__global_"))
                },
            )?);
        } else {
            specialize_row_members(
                &element.ty,
                &mut element.members,
                definitions,
                scope,
                names,
                generated,
            )?;
        }
    }
    Ok(())
}

fn validate_records(doc: &ast::Document) -> Result<BTreeMap<&str, &ast::RecordDef>> {
    let mut names: BTreeSet<_> = doc.components.iter().map(|c| rust_name(&c.name)).collect();
    let mut records = BTreeMap::new();
    for record in &doc.records {
        check_name(&record.name, record.span)?;
        if Type::parse(&record.name).is_some()
            || is_builtin(&record.name)
            || !names.insert(rust_name(&record.name))
        {
            return fail(
                record.span,
                format!("duplicate or reserved record `{}`", record.name),
            );
        }
        let mut variants = BTreeSet::new();
        for variant in &record.variants {
            check_name(&variant.name, variant.span)?;
            validate_record_fields(&variant.fields)?;
            if let Some(field) = variant
                .fields
                .iter()
                .find(|field| field.name == ast::ENUM_TAG_FIELD)
            {
                return fail(
                    field.span,
                    "enum payload field name discriminant is reserved",
                );
            }
            if !variants.insert(rust_name(&variant.name)) {
                return fail(
                    variant.span,
                    format!("duplicate enum variant {}", variant.name),
                );
            }
        }
        validate_record_fields(&record.fields)?;
        if record.fields.is_empty() {
            return fail(record.span, "record must declare at least one field");
        }
        records.insert(record.name.as_str(), record);
    }
    let mut layouts = Dependencies::new();
    for record in &doc.records {
        let mut fields = Vec::new();
        for field in record
            .fields
            .iter()
            .chain(record.variants.iter().flat_map(|variant| &variant.fields))
        {
            if let Type::Record(name) | Type::RecordList(name) = &field.ty {
                if !records.contains_key(name.as_ref()) {
                    return fail(field.span, format!("unknown record type `{name}`"));
                }
                fields.push(name.to_string());
            }
        }
        layouts.insert(record.name.clone(), (record.span, fields));
    }
    check_cycles(&layouts, "record layout")?;
    Ok(records)
}

fn validate_record_fields(record_fields: &[ast::RecordField]) -> Result<()> {
    let mut fields = BTreeSet::new();
    for field in record_fields {
        check_name(&field.name, field.span)?;
        if !fields.insert(rust_name(&field.name)) {
            return fail(
                field.span,
                format!("duplicate record field `{}`", field.name),
            );
        }
        if matches!(
            field.ty,
            Type::DateList
                | Type::Hit3DList
                | Type::PhysicsContact3DList
                | Type::PhysicsHit3DList
                | Type::TouchPoints
                | Type::GradientStop
                | Type::Percent
        ) {
            return fail(field.span, "unsupported record field type");
        }
    }
    Ok(())
}

fn record_field_type(
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
    path: &str,
) -> Option<Type> {
    let mut fields = path.split('.').peekable();
    let mut schema = *records.get(record)?;
    while let Some(name) = fields.next() {
        if !schema.variants.is_empty() {
            return None;
        }
        let field = schema.fields.iter().find(|field| field.name == name)?;
        if fields.peek().is_none() {
            return Some(field.ty.clone());
        }
        let Type::Record(next) = &field.ty else {
            return None;
        };
        schema = *records.get(next.as_ref())?;
    }
    None
}

fn validate_collision_shapes(ty: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    let schema = match ty {
        Type::RecordList(name) => scope
            .records
            .get(name.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(schema) = schema else {
        return fail(span, "3D collision-shapes requires a list of shape records");
    };
    for (name, expected) in builtins::SCENE_COLLISION_SHAPE_FIELDS {
        let field = schema.fields.iter().find(|field| field.name == *name);
        if (*name == "shape" || field.is_some()) && field.map(|field| &field.ty) != Some(expected) {
            return fail(
                span,
                format!(
                    "3D collision-shapes field `{name}` requires type {}",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

fn validate_instance_channels(ty: Type, scope: &Scope<'_>, span: Span, field: &str) -> Result<()> {
    let Type::Record(data) = ty else {
        return fail(span, format!("3D {field} requires a record"));
    };
    for name in builtins::SCENE_INSTANCE_DATA_FIELDS {
        if record_field_type(&scope.records, &data, name) != Some(Type::Float) {
            return fail(
                span,
                format!("3D {field} field `{name}` requires type float"),
            );
        }
    }
    Ok(())
}

fn validate_random_instance_settings(ty: Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    let Type::Record(random) = ty else {
        return fail(span, "3D random-instances requires a record");
    };
    for (field, expected) in builtins::SCENE_RANDOM_INSTANCE_FIELDS {
        let actual = record_field_type(&scope.records, &random, field);
        if (*field == "count" || actual.is_some()) && actual.as_ref() != Some(expected) {
            return fail(
                span,
                format!(
                    "3D random-instances field `{field}` requires type {}",
                    expected.name()
                ),
            );
        }
    }
    for field in ["data-min", "data-max"] {
        if let Some(ty) = record_field_type(&scope.records, &random, field) {
            validate_instance_channels(ty, scope, span, field)?;
        }
    }
    Ok(())
}

fn validate_animation_layers(ty: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    let schema = match ty {
        Type::RecordList(name) => scope
            .records
            .get(name.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(schema) = schema else {
        return fail(span, "3D animation-layers requires a list of layer records");
    };
    for (name, expected) in builtins::SCENE_ANIMATION_LAYER_FIELDS {
        let field = schema.fields.iter().find(|field| field.name == *name);
        if (*name == "clip" || field.is_some()) && field.map(|field| &field.ty) != Some(expected) {
            return fail(
                span,
                format!(
                    "3D animation-layers field `{name}` requires type {}",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

fn validate_skin_joints(joints: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    validate_scene_record_list_type(
        joints,
        span,
        scope,
        "3D skin-joints",
        &[("node", Type::String)],
        &[],
    )?;
    if let Type::RecordList(joint) = joints
        && let Some(bind) = record_field_type(&scope.records, joint, "inverse-bind")
    {
        let Type::Record(bind) = bind else {
            return fail(span, "3D inverse-bind requires a matrix record");
        };
        for row in 1..=4 {
            for column in 1..=4 {
                let name = format!("m{row}{column}");
                if record_field_type(&scope.records, &bind, &name) != Some(Type::Float) {
                    return fail(
                        span,
                        format!("3D inverse-bind requires a float field named `{name}`"),
                    );
                }
            }
        }
    }
    Ok(())
}

fn validate_camera_projection(ty: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    let Type::Record(matrix) = ty else {
        return fail(span, "3D camera-projection requires a matrix record");
    };
    for row in 1..=4 {
        for column in 1..=4 {
            let name = format!("m{row}{column}");
            if record_field_type(&scope.records, matrix, &name) != Some(Type::Float) {
                return fail(
                    span,
                    format!("3D camera-projection requires a float field named `{name}`"),
                );
            }
        }
    }
    Ok(())
}

fn validate_scene_model(value: &ir::Expr, scope: &Scope<'_>) -> Result<()> {
    if value.ty == Type::SceneModel3D {
        return Ok(());
    }
    validate_scene_records(
        value,
        scope,
        "3D model",
        builtins::SCENE_OBJECT_FIELDS,
        builtins::SCENE_OBJECT_OPTIONAL_FIELDS,
    )?;
    let Type::RecordList(record) = &value.ty else {
        return Ok(());
    };
    if let Some(ty) = record_field_type(&scope.records, record, "camera-projection") {
        validate_camera_projection(&ty, value.span, scope)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "instance-data") {
        validate_instance_channels(ty, scope, value.span, "instance-data")?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "random-instances") {
        validate_random_instance_settings(ty, value.span, scope)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "animation-layers") {
        validate_animation_layers(&ty, value.span, scope)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "animation-node-overrides") {
        validate_scene_record_list_type(
            &ty,
            value.span,
            scope,
            "3D animation-node-overrides",
            &[("node", Type::String)],
            builtins::SCENE_ANIMATION_NODE_OVERRIDE_OPTIONAL_FIELDS,
        )?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "imported-camera-overrides") {
        validate_scene_record_list_type(
            &ty,
            value.span,
            scope,
            "3D imported-camera-overrides",
            &[("node", Type::String)],
            builtins::SCENE_IMPORTED_CAMERA_OVERRIDE_OPTIONAL_FIELDS,
        )?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "imported-light-overrides") {
        validate_scene_record_list_type(
            &ty,
            value.span,
            scope,
            "3D imported-light-overrides",
            &[("node", Type::String)],
            builtins::SCENE_IMPORTED_LIGHT_OVERRIDE_OPTIONAL_FIELDS,
        )?;
    }
    let collision_shapes = record_field_type(&scope.records, record, "collision-shapes");
    if let Some(ty) = &collision_shapes {
        validate_collision_shapes(ty, value.span, scope)?;
    }
    let joints = record_field_type(&scope.records, record, "skin-joints");
    if let Some(joints) = &joints {
        validate_skin_joints(joints, value.span, scope)?;
    }
    let mut weighted_geometry = false;
    if let Some(ty) = record_field_type(&scope.records, record, "geometry") {
        weighted_geometry =
            validate_scene_geometry_record(&ty, value.span, scope, joints.is_some())?;
    } else if record_field_type(&scope.records, record, "mesh").is_none()
        && record_field_type(&scope.records, record, "mesh-asset").is_none()
        && collision_shapes.is_none()
    {
        return fail(
            value.span,
            format!(
                "3D model record `{record}` requires `mesh`, `mesh-asset`, a geometry record, or a collision-shapes list",
            ),
        );
    }
    if joints.is_some()
        && !weighted_geometry
        && record_field_type(&scope.records, record, "instance-of").is_none()
    {
        return fail(
            value.span,
            "3D skin-joints requires geometry.skin-weights or instance-of",
        );
    }
    if let Some(ty) = record_field_type(&scope.records, record, "morph-weights")
        && !matches!(ty, Type::Record(weights) if scope.records.get(weights.as_ref()).is_some_and(|schema| {
            schema.variants.is_empty() && schema.fields.iter().all(|field| field.ty == Type::Float)
        }))
    {
        return fail(
            value.span,
            format!("3D model record `{record}` requires a morph-weights record with float fields"),
        );
    }
    if let Some(ty) = record_field_type(&scope.records, record, "material")
        && ty != Type::MeshMaterial3D
    {
        let Type::Record(material) = ty else {
            return fail(
                value.span,
                format!("3D model record `{record}` requires a material record or meshmaterial3d"),
            );
        };
        validate_scene_material(value, scope, &material)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "material-slots") {
        let Type::Record(palette) = ty else {
            return fail(
                value.span,
                "3D model requires material-slots to be a record",
            );
        };
        validate_scene_material_slots(value, scope, &palette)?;
    }
    Ok(())
}

fn validate_scene_geometry_record(
    ty: &Type,
    span: Span,
    scope: &Scope<'_>,
    has_joints: bool,
) -> Result<bool> {
    let mut weighted_geometry = false;
    let schema = match ty {
        Type::Record(geometry) => scope
            .records
            .get(geometry.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(schema) = schema else {
        return fail(span, "3D model requires geometry to be a record");
    };
    if let Some(weights) = schema
        .fields
        .iter()
        .find(|field| field.name == "skin-weights")
    {
        if !schema.fields.iter().any(|field| field.name == "vertices") || !has_joints {
            return fail(span, "3D skin-weights requires vertices and skin-joints");
        }
        validate_scene_record_list_type(
            &weights.ty,
            span,
            scope,
            "3D skin-weights",
            builtins::SCENE_SKIN_WEIGHT_FIELDS,
            &[],
        )?;
        weighted_geometry = true;
    }
    if let Some(topology) = schema.fields.iter().find(|field| field.name == "topology") {
        if topology.ty != Type::String {
            return fail(span, "3D geometry field `topology` requires type string");
        }
        if !schema.fields.iter().any(|field| field.name == "vertices") {
            return fail(span, "3D geometry topology requires vertices");
        }
    }
    let mut tangent_morph = false;
    let mut binormal_morph = false;
    if let Some(deltas) = schema
        .fields
        .iter()
        .find(|field| field.name == "morph-deltas")
    {
        if !schema.fields.iter().any(|field| field.name == "vertices") {
            return fail(span, "3D morph-deltas requires geometry.vertices");
        }
        validate_scene_record_list_type(
            &deltas.ty,
            span,
            scope,
            "3D morph-deltas",
            builtins::SCENE_MORPH_DELTA_FIELDS,
            builtins::SCENE_MORPH_DELTA_CHANNELS,
        )?;
        if let Type::RecordList(record) = &deltas.ty {
            tangent_morph = record_field_type(&scope.records, record, "tangent").is_some();
            binormal_morph = record_field_type(&scope.records, record, "binormal").is_some();
        }
    }
    if let Some(vertices) = schema.fields.iter().find(|field| field.name == "vertices") {
        if schema.fields.iter().any(|field| field.name == "shape") {
            return fail(span, "3D geometry cannot declare both shape and vertices");
        }
        let Type::RecordList(vertices) = &vertices.ty else {
            return fail(
                span,
                "3D geometry requires vertices to be a list of vertex records",
            );
        };
        let Some(vertex_schema) = scope
            .records
            .get(vertices.as_ref())
            .filter(|schema| schema.variants.is_empty())
        else {
            return fail(
                span,
                "3D geometry requires vertices to be a list of vertex records",
            );
        };
        for (name, expected) in builtins::SCENE_MESH_VERTEX_FIELDS {
            let field = vertex_schema
                .fields
                .iter()
                .find(|field| field.name == *name);
            if field.map_or(*name == "position", |field| field.ty != *expected) {
                return fail(
                    span,
                    format!("3D vertex field `{name}` requires type {}", expected.name(),),
                );
            }
        }
        if !vertex_schema
            .fields
            .iter()
            .any(|field| field.name == "tangent")
        {
            if tangent_morph {
                return fail(span, "3D morph-deltas tangent requires a vertex tangent");
            }
            if binormal_morph {
                return fail(span, "3D morph-deltas binormal requires a vertex tangent");
            }
            if vertex_schema
                .fields
                .iter()
                .any(|field| field.name == "tangent-sign")
            {
                return fail(span, "3D tangent-sign requires a vertex tangent");
            }
        }
        if schema
            .fields
            .iter()
            .any(|field| field.name == "indices" && field.ty != Type::IntList)
        {
            return fail(span, "3D geometry field `indices` requires type [int]");
        }
        if let Some(subsets) = schema.fields.iter().find(|field| field.name == "subsets") {
            let Type::RecordList(subsets) = &subsets.ty else {
                return fail(
                    span,
                    "3D geometry requires subsets to be a list of subset records",
                );
            };
            let Some(subset_schema) = scope
                .records
                .get(subsets.as_ref())
                .filter(|schema| schema.variants.is_empty())
            else {
                return fail(
                    span,
                    "3D geometry requires subsets to be a list of subset records",
                );
            };
            for (name, expected) in builtins::SCENE_MESH_SUBSET_FIELDS {
                let field = subset_schema
                    .fields
                    .iter()
                    .find(|field| field.name == *name);
                if field.is_none_or(|field| field.ty != *expected) {
                    return fail(
                        span,
                        format!("3D subset field `{name}` requires type {}", expected.name()),
                    );
                }
            }
        }
    } else {
        if schema.fields.iter().any(|field| field.name == "subsets") {
            return fail(span, "3D geometry requires vertices when declaring subsets");
        }
        for (name, expected) in builtins::SCENE_PARAMETRIC_FIELDS {
            let field = schema.fields.iter().find(|field| field.name == *name);
            if field.map_or(*name == "shape", |field| field.ty != *expected) {
                return fail(
                    span,
                    format!(
                        "3D geometry field `{name}` requires type {}",
                        expected.name(),
                    ),
                );
            }
        }
    }
    Ok(weighted_geometry)
}

fn validate_scene_material_slots(value: &ir::Expr, scope: &Scope<'_>, palette: &str) -> Result<()> {
    let Some(schema) = scope
        .records
        .get(palette)
        .filter(|schema| schema.variants.is_empty())
    else {
        return fail(
            value.span,
            "3D material-slots requires a record of material bindings",
        );
    };
    for field in &schema.fields {
        if field.ty == Type::MeshMaterial3D {
            continue;
        }
        let Type::Record(style) = &field.ty else {
            return fail(
                value.span,
                format!(
                    "3D material slot `{}` requires a material record or meshmaterial3d",
                    field.name
                ),
            );
        };
        validate_scene_material(value, scope, style)?;
        if let Some(ty) = record_field_type(&scope.records, style, "slot")
            && ty != Type::String
        {
            return fail(
                value.span,
                format!(
                    "3D material slot `{}` requires a string field named `slot`",
                    field.name
                ),
            );
        }
    }
    Ok(())
}

fn validate_shader_texture_inputs(
    value: &ir::Expr,
    scope: &Scope<'_>,
    ty: &Type,
    property: &str,
) -> Result<()> {
    let input = match property {
        "shader-textures" => "material shader texture",
        "sky shader-textures" => "sky shader texture",
        "preload-textures" => "texture preload",
        _ => "capture augment texture",
    };
    let Type::RecordList(inputs) = ty else {
        return fail(value.span, format!("3D {property} requires a record list"));
    };
    let ty = |name| record_field_type(&scope.records, inputs, name);
    let volume = property != "augment-textures";
    let valid_data = |ty| ty == Type::TextureData2D || volume && ty == Type::TextureData3D;
    if ty("data").is_some_and(|ty| !valid_data(ty)) {
        let expected = if volume {
            "texturedata2d or texturedata3d"
        } else {
            "texturedata2d"
        };
        return fail(
            value.span,
            format!("3D {input} field `data` requires {expected}"),
        );
    }
    let static_only = matches!(property, "sky shader-textures" | "preload-textures");
    if static_only
        && ["item", "capture"]
            .into_iter()
            .any(|name| ty(name).is_some())
    {
        return fail(
            value.span,
            format!("3D {input} uses texture assets or direct texture data"),
        );
    }
    let sources: &[_] = if static_only {
        &["texture"]
    } else {
        &["texture", "item", "capture"]
    };
    let volume_data = (property == "preload-textures")
        .then(|| ty("volume-data"))
        .flatten();
    if volume_data
        .as_ref()
        .is_some_and(|ty| *ty != Type::TextureData3D)
    {
        return fail(
            value.span,
            "3D texture preload field `volume-data` requires texturedata3d",
        );
    }
    if volume_data.is_none()
        && !ty("data").is_some_and(valid_data)
        && sources.iter().all(|name| ty(name) != Some(Type::String))
    {
        return fail(
            value.span,
            format!(
                "3D {input} requires a shader texture data field or a string field named {}",
                if static_only {
                    "texture"
                } else {
                    "texture, item or capture"
                }
            ),
        );
    }
    for (name, expected) in [
        "texture",
        "item",
        "capture",
        "attachment",
        "filter",
        "min-filter",
        "mag-filter",
        "mip-filter",
        "wrap-u",
        "wrap-v",
        "wrap-w",
        "color-space",
    ]
    .map(|name| (name, Type::String))
    .into_iter()
    .chain([("enabled", Type::Bool), ("max-anisotropy", Type::Int)])
    {
        if ty(name).is_some_and(|actual| actual != expected) {
            return fail(
                value.span,
                format!("3D {input} field `{name}` requires {}", expected.name()),
            );
        }
    }
    Ok(())
}

fn validate_capture_material(value: &ir::Expr, scope: &Scope<'_>, material: &Type) -> Result<()> {
    match material {
        Type::Record(material) => validate_scene_material(value, scope, material),
        Type::MeshMaterial3D => Ok(()),
        _ => fail(
            value.span,
            "3D capture `override-material` requires a material record or meshmaterial3d",
        ),
    }
}

fn validate_scene_material(value: &ir::Expr, scope: &Scope<'_>, material: &str) -> Result<()> {
    let Some(schema) = scope
        .records
        .get(material)
        .filter(|schema| schema.variants.is_empty())
    else {
        return fail(
            value.span,
            "3D material requires a record of material factors",
        );
    };
    let texture_channels = builtins::SCENE_MATERIAL_CHANNEL_FIELDS
        .iter()
        .map(|(name, _)| (*name, Type::String));
    for (name, expected) in builtins::SCENE_MATERIAL_FIELDS
        .iter()
        .cloned()
        .chain(texture_channels)
        .chain(
            builtins::SCENE_VERTEX_MASK_FIELDS
                .iter()
                .map(|name| (*name, Type::String)),
        )
    {
        if let Some(field) = schema.fields.iter().find(|field| field.name == name)
            && field.ty != expected
        {
            return fail(
                value.span,
                format!(
                    "3D material record `{material}` requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }
    if let Some(field) = schema
        .fields
        .iter()
        .find(|field| field.name == "shader-textures")
    {
        validate_shader_texture_inputs(value, scope, &field.ty, "shader-textures")?;
    }
    for name in builtins::SCENE_MATERIAL_MAP_FIELDS
        .iter()
        .copied()
        .chain(["base-item", "specular-reflection-item"])
    {
        let Some(field) = schema.fields.iter().find(|field| field.name == name) else {
            continue;
        };
        let item_source = matches!(name, "base-item" | "specular-reflection-item");
        if field.ty == Type::String || (!item_source && field.ty == Type::TextureData2D) {
            continue;
        }
        let Type::Record(texture) = &field.ty else {
            return fail(
                value.span,
                format!(
                    "3D material field `{name}` requires a texture key, texturedata2d, or sampler record"
                ),
            );
        };
        let Some(texture_fields) = scope
            .records
            .get(texture.as_ref())
            .filter(|schema| schema.variants.is_empty())
        else {
            return fail(
                value.span,
                format!("3D texture `{texture}` requires a record"),
            );
        };
        let has_data = !item_source
            && texture_fields
                .fields
                .iter()
                .any(|field| field.name == "data" && field.ty == Type::TextureData2D);
        for (setting, expected) in builtins::SCENE_TEXTURE_FIELDS {
            let field = texture_fields
                .fields
                .iter()
                .find(|field| field.name == *setting);
            if *setting == "data" && item_source && field.is_some() {
                return fail(
                    value.span,
                    format!("3D {name} requires a named 2D texture source"),
                );
            }
            if ((*setting == "source" && !has_data) || field.is_some())
                && !field.is_some_and(|field| field.ty == *expected)
            {
                return fail(
                    value.span,
                    format!(
                        "3D texture record `{texture}` requires a {} field named `{setting}`",
                        expected.name()
                    ),
                );
            }
        }
    }
    Ok(())
}

fn validate_scene_records(
    value: &ir::Expr,
    scope: &Scope<'_>,
    subject: &str,
    fields: &[(&str, Type)],
    optional_fields: &[(&str, Type)],
) -> Result<()> {
    validate_scene_record_list_type(
        &value.ty,
        value.span,
        scope,
        subject,
        fields,
        optional_fields,
    )
}

fn validate_capture_pipeline_state(
    state: Type,
    scope: &Scope<'_>,
    span: Span,
    shared_projection: bool,
) -> Result<()> {
    let Type::Record(state) = state else {
        return fail(
            span,
            "3D scene captures requires a record field named `pipeline-state`",
        );
    };
    for (field, expected) in builtins::SCENE_CAPTURE_PIPELINE_FIELDS {
        if let Some(actual) = record_field_type(&scope.records, &state, field)
            && actual != *expected
        {
            return fail(
                span,
                format!(
                    "3D capture pipeline state requires a {} field named `{field}`",
                    expected.name()
                ),
            );
        }
    }
    for (name, state_fields) in [
        ("stencil", builtins::SCENE_CAPTURE_STENCIL_FIELDS),
        ("target-blend", builtins::SCENE_CAPTURE_TARGET_BLEND_FIELDS),
    ] {
        let Some(nested) = record_field_type(&scope.records, &state, name) else {
            continue;
        };
        let Type::Record(nested) = nested else {
            return fail(
                span,
                format!("3D capture pipeline state requires a record field named `{name}`"),
            );
        };
        for (field, expected) in state_fields {
            if record_field_type(&scope.records, &nested, field).is_some_and(|ty| ty != *expected) {
                return fail(
                    span,
                    format!(
                        "3D capture {name} state requires a {} field named `{field}`",
                        expected.name()
                    ),
                );
            }
        }
    }
    if let Some(targets) = record_field_type(&scope.records, &state, "target-blends") {
        let Type::RecordList(target) = targets else {
            return fail(span, "3D capture target-blends requires a record list");
        };
        validate_scene_record_list_type(
            &Type::RecordList(target.clone()),
            span,
            scope,
            "3D capture target-blends",
            &[("attachment", Type::String)],
            builtins::SCENE_CAPTURE_TARGET_BLEND_FIELDS,
        )?;
        if record_field_type(&scope.records, &target, "constant").is_some() {
            return fail(
                span,
                "3D capture target-blends uses a shared pipeline blend-constant",
            );
        }
    }
    if shared_projection
        && ["viewport", "scissor"]
            .into_iter()
            .any(|field| record_field_type(&scope.records, &state, field).is_some())
    {
        return fail(
            span,
            "3D capture subpasses use the parent viewport and scissor",
        );
    }
    for region in ["viewport", "scissor"] {
        let Some(rect) = record_field_type(&scope.records, &state, region) else {
            continue;
        };
        let Type::Record(rect) = rect else {
            return fail(
                span,
                format!("3D capture pipeline state requires a record field named `{region}`"),
            );
        };
        for field in builtins::SCENE_CAPTURE_RECT_FIELDS {
            if record_field_type(&scope.records, &rect, field) != Some(Type::Float) {
                return fail(
                    span,
                    format!("3D capture {region} requires a float field named `{field}`"),
                );
            }
        }
        if record_field_type(&scope.records, &rect, "enabled").is_some_and(|ty| ty != Type::Bool) {
            return fail(
                span,
                format!("3D capture {region} requires a bool field named `enabled`"),
            );
        }
    }
    Ok(())
}

fn validate_capture_models(record: &str, scope: &Scope<'_>, span: Span) -> Result<()> {
    let Some(models) = record_field_type(&scope.records, record, "models") else {
        return Ok(());
    };
    let Type::Record(models) = models else {
        return fail(span, "3D capture requires a record field named `models`");
    };
    validate_model_selection(
        &models,
        scope,
        span,
        "3D capture models",
        &[("scale", Type::Float)],
    )
}

fn validate_capture_shader_constants(record: &str, scope: &Scope<'_>, span: Span) -> Result<()> {
    let Some(constants) = record_field_type(&scope.records, record, "shader-constants") else {
        return Ok(());
    };
    validate_scene_record_list_type(
        &constants,
        span,
        scope,
        "3D capture shader-constants",
        &[("name", Type::String)],
        &[("enabled", Type::Bool)],
    )?;
    if let Type::RecordList(constant) = constants
        && record_field_type(&scope.records, &constant, "value")
            .is_some_and(|value| !matches!(value, Type::Int | Type::Float | Type::Bool))
    {
        return fail(
            span,
            "3D capture shader-constants `value` requires int, float or bool",
        );
    }
    Ok(())
}

fn validate_model_selection(
    record: &str,
    scope: &Scope<'_>,
    span: Span,
    subject: &str,
    extra: &[(&str, Type)],
) -> Result<()> {
    for (name, expected) in builtins::SCENE_MODEL_SELECTION_FIELDS.iter().chain(extra) {
        if record_field_type(&scope.records, record, name).is_some_and(|actual| actual != *expected)
        {
            return fail(
                span,
                format!(
                    "{subject} requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

fn validate_shader_uniform_record(
    ty: &Type,
    scope: &Scope<'_>,
    span: Span,
    property: &str,
) -> Result<()> {
    let Type::Record(record) = ty else {
        return fail(span, format!("{property} requires a record"));
    };
    let Some(layout) = scope
        .records
        .get(record.as_ref())
        .filter(|record| record.variants.is_empty())
    else {
        return fail(span, format!("{property} requires a struct record"));
    };
    for uniform in &layout.fields {
        if !builtins::SHADER_UNIFORM_TYPES.contains(&uniform.ty) {
            return fail(
                span,
                format!(
                    "shader uniform `{}` has unsupported type {}",
                    uniform.name,
                    uniform.ty.name()
                ),
            );
        }
    }
    Ok(())
}

fn validate_scene_effect_list(
    ty: &Type,
    span: Span,
    scope: &Scope<'_>,
    subject: &str,
) -> Result<()> {
    validate_scene_record_list_type(
        ty,
        span,
        scope,
        subject,
        builtins::SCENE_EFFECT_FIELDS,
        builtins::SCENE_EFFECT_OPTIONAL_FIELDS,
    )?;
    if let Type::RecordList(pass) = ty
        && let Some(uniforms) = record_field_type(&scope.records, pass, "uniforms")
    {
        validate_shader_uniform_record(&uniforms, scope, span, "3D effect pass uniforms")?;
    }
    if let Type::RecordList(pass) = ty
        && let Some(buffers) = record_field_type(&scope.records, pass, "buffers")
        && !matches!(buffers, Type::RecordList(buffer)
            if (["name", "texture", "item", "capture"].iter().any(|field|
                    record_field_type(&scope.records, &buffer, field) == Some(Type::String))
                || matches!(record_field_type(&scope.records, &buffer, "data"), Some(Type::TextureData2D | Type::TextureData3D)))
                && record_field_type(&scope.records, &buffer, "data").is_none_or(|ty| matches!(ty, Type::TextureData2D | Type::TextureData3D))
                && ["previous-frame", "enabled"].iter().all(|field|
                    record_field_type(&scope.records, &buffer, field).is_none_or(|ty| ty == Type::Bool))
                && record_field_type(&scope.records, &buffer, "max-anisotropy").is_none_or(|ty| ty == Type::Int)
                && ["name", "texture", "item", "capture", "attachment", "filter", "min-filter", "mag-filter", "mip-filter", "wrap-u", "wrap-v", "wrap-w", "color-space"].into_iter().all(|field|
                    record_field_type(&scope.records, &buffer, field)
                        .is_none_or(|ty| ty == Type::String)))
    {
        return fail(
            span,
            "3D effect pass buffers requires a record list with a string field named `name`, `texture`, `item` or `capture` or a texturedata2d or texturedata3d field named `data`, optional bool fields `previous-frame` and `enabled`, and optional string fields including `filter`, `wrap-u`, `wrap-v` and `wrap-w`, string settings for mip and texel filters, and an optional int field `max-anisotropy`",
        );
    }
    Ok(())
}

fn validate_scene_record_list_type(
    ty: &Type,
    span: Span,
    scope: &Scope<'_>,
    subject: &str,
    fields: &[(&str, Type)],
    optional_fields: &[(&str, Type)],
) -> Result<()> {
    let Type::RecordList(record) = ty else {
        return fail(span, format!("{subject} requires a record list"));
    };
    validate_scene_record_fields(record, span, scope, subject, fields, optional_fields)
}

fn validate_scene_record_fields(
    record: &str,
    span: Span,
    scope: &Scope<'_>,
    subject: &str,
    fields: &[(&str, Type)],
    optional_fields: &[(&str, Type)],
) -> Result<()> {
    for ((name, ty), required) in fields
        .iter()
        .map(|field| (field, true))
        .chain(optional_fields.iter().map(|field| (field, false)))
    {
        let actual = record_field_type(&scope.records, record, name);
        if (required || actual.is_some()) && actual.as_ref() != Some(ty) {
            return fail(
                span,
                format!(
                    "{subject} record `{record}` requires a {} field named `{name}`",
                    ty.name()
                ),
            );
        }
    }
    Ok(())
}

fn inherit<'a>(
    component: &'a ast::Component,
    definitions: &BTreeMap<&str, &'a ast::Component>,
    expanded: &mut BTreeMap<&'a str, ast::Component>,
    active: &mut BTreeSet<&'a str>,
    references: Option<&SymbolReferences>,
) -> Result<ast::Component> {
    if is_builtin(&component.base) {
        return Ok(component.clone());
    }
    if let Some(previous) = expanded.get(component.name.as_str()) {
        return Ok(previous.clone());
    }
    if !active.insert(&component.name) {
        return fail(
            component.span,
            format!(
                "cyclic component inheritance involving `{}`",
                component.name
            ),
        );
    }
    let base = definitions
        .get(component.base.as_str())
        .ok_or_else(|| Diagnostic {
            span: component.base_span,
            message: format!("unknown base element or component `{}`", component.base),
        })?;
    if base.global {
        return fail(component.base_span, "a component cannot inherit a global");
    }
    let base = inherit(base, definitions, expanded, active, references)?;
    let mut result = component.clone();
    result.base = base.base;
    result.base_span = base.base_span;
    result.members = base.members;
    let mut bindings = BTreeSet::new();
    let mut handlers = BTreeSet::new();
    for member in &component.members {
        match member {
            Member::Binding(binding) => {
                if !bindings.insert(&binding.name) {
                    return fail(
                        binding.span,
                        format!("duplicate binding `{}`", binding.name),
                    );
                }
                if let Some(property) = result.members.iter_mut().find_map(|member| match member {
                    Member::Property(property) if property.name == binding.name => Some(property),
                    _ => None,
                }) {
                    if binding.two_way
                        || property.mode == ast::PropertyMode::Formula
                        || property.two_way
                        || !matches!(property.visibility.as_str(), "in" | "in-out")
                    {
                        return fail(
                            binding.span,
                            format!("cannot override inherited property `{}`", binding.name),
                        );
                    }
                    if property.visibility == "in-out" && !binding.initial {
                        return fail(
                            binding.span,
                            format!(
                                "binding inherited in-out property `{}` would make it read-only; declare a separate `in` property for the supplied value",
                                binding.name
                            ),
                        );
                    }
                    if let Some(references) = references {
                        references.borrow_mut().push(SymbolReference {
                            usage: binding.span,
                            spelling: binding.name.clone(),
                            segment: 0,
                            declaration: property.span,
                            name: property.name.clone(),
                        });
                    }
                    property.value = Some(binding.value.clone());
                    property.mode = if binding.initial {
                        ast::PropertyMode::Once
                    } else {
                        ast::PropertyMode::Formula
                    };
                    continue;
                }
                result.members.retain(|member| !matches!(member, Member::Binding(existing) if existing.name == binding.name));
            }
            Member::Handler(handler) if handlers.insert(&handler.name) => {
                result.members.retain(|member| !matches!(member, Member::Handler(existing) if existing.name == handler.name));
            }
            Member::Animation(animation) => {
                result.members.retain(|member| !matches!(member, Member::Animation(existing) if existing.property == animation.property));
            }
            _ => {}
        }
        result.members.push(member.clone());
    }
    active.remove(component.name.as_str());
    expanded.insert(&component.name, result.clone());
    Ok(result)
}

#[derive(Clone)]
struct Owner<'a> {
    properties: BTreeMap<&'a str, &'a ast::Property>,
    callbacks: BTreeMap<&'a str, &'a ast::Callback>,
    parent: Option<String>,
    instance: bool,
    placement: Option<&'a ast::PlacementScope>,
    kind: String,
    members: &'a [Member],
    repeated: bool,
    span: Span,
}

#[derive(Clone, Default)]
struct StateTarget {
    bindings: Vec<ir::StateBinding>,
    timings: Vec<ir::StateTiming>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowTemplate {
    Table,
    Tree,
    List,
}

#[derive(Clone, Default)]
struct Scope<'a> {
    owners: BTreeMap<String, Owner<'a>>,
    parameters: BTreeMap<String, Type>,
    parameter_sites: BTreeMap<String, Span>,
    loop_locals: BTreeSet<String>,
    let_locals: BTreeMap<String, String>,
    enum_locals: BTreeMap<String, ir::Expr>,
    slot_aliases: BTreeMap<String, String>,
    effects_allowed: bool,
    writable_row: Option<String>,
    row_template: Option<RowTemplate>,
    repeat_source: Option<RepeatSource>,
    records: BTreeMap<&'a str, &'a ast::RecordDef>,
    definitions: Option<&'a BTreeMap<&'a str, &'a ast::Component>>,
    state_targets: BTreeMap<String, StateTarget>,
    component_name: &'a str,
    global: bool,
    placement_names: &'a [crate::slots::Names],
    caller_scope: Option<(&'a ast::PlacementCaller, String)>,
    callback_catalog: Option<std::rc::Rc<CallbackCatalog>>,
    action_groups: std::rc::Rc<ActionGroups>,
    combo_type_stack: std::rc::Rc<std::cell::RefCell<BTreeSet<String>>>,
    references: Option<SymbolReferences>,
}

#[derive(Default)]
struct ActionGroups {
    members: BTreeMap<String, ir::ActionGroupRef>,
    initial: BTreeMap<String, String>,
}

impl ActionGroups {
    fn resolve(owners: &BTreeMap<String, Owner<'_>>) -> Result<Self> {
        let mut groups = Self::default();
        let mut values = BTreeMap::<&str, BTreeSet<String>>::new();
        for (id, action) in owners.iter().filter(|(_, action)| action.kind == "Action") {
            let attachment = named_binding(action.members, "group");
            let inline = action
                .parent
                .as_deref()
                .filter(|parent| owners[*parent].kind == "ActionGroup");
            let group = if let Some(binding) = attachment {
                if inline.is_some() {
                    return fail(
                        binding.span,
                        "Action already belongs to its enclosing ActionGroup",
                    );
                }
                let ExprKind::Reference(group) = &binding.value.kind else {
                    return fail(binding.span, "group requires the id of an ActionGroup");
                };
                if binding.two_way
                    || !owners
                        .get(group)
                        .is_some_and(|owner| owner.kind == "ActionGroup")
                {
                    return fail(binding.span, "group requires the id of an ActionGroup");
                }
                group.as_str()
            } else if let Some(group) = inline {
                group
            } else {
                continue;
            };
            let value_binding = named_binding(action.members, "value");
            let value = if let Some(binding) = value_binding {
                let ExprKind::Literal {
                    value,
                    ty: Type::String,
                } = &binding.value.kind
                else {
                    return fail(
                        binding.span,
                        "Action value requires a nonempty string literal",
                    );
                };
                let value: String = serde_json::from_str(value).map_err(|error| Diagnostic {
                    span: binding.span,
                    message: error.to_string(),
                })?;
                if binding.two_way || value.is_empty() {
                    return fail(
                        binding.span,
                        "Action value requires a nonempty string literal",
                    );
                }
                value
            } else {
                id.clone()
            };
            if !values.entry(group).or_default().insert(value.clone()) {
                return fail(
                    value_binding.map_or(action.span, |binding| binding.span),
                    format!("duplicate ActionGroup value `{value}`"),
                );
            }
            let group_members = owners[group].members;
            if !non_exclusive_group(group_members)
                && let Some(binding) = named_binding(action.members, "checked")
            {
                let ExprKind::Literal {
                    value: checked,
                    ty: Type::Bool,
                } = &binding.value.kind
                else {
                    return fail(
                        binding.span,
                        "exclusive Action checked requires a literal; bind ActionGroup current-value for shared state",
                    );
                };
                if binding.two_way {
                    return fail(
                        binding.span,
                        "bind ActionGroup current-value for shared state",
                    );
                }
                if checked == "true"
                    && (named_binding(group_members, "current-value").is_some()
                        || groups.initial.insert(group.into(), value.clone()).is_some())
                {
                    return fail(
                        binding.span,
                        "exclusive ActionGroup requires a single initial selection",
                    );
                }
            }
            groups.members.insert(
                id.clone(),
                ir::ActionGroupRef {
                    group: group.into(),
                    value,
                },
            );
        }
        Ok(groups)
    }
}

#[derive(Clone)]
struct RepeatSource {
    item: String,
    owner: String,
    property: Option<(String, Span)>,
}

type CallbackKey = (String, String, String);
type CallbackCatalog = BTreeMap<CallbackKey, ResolvedCallback>;

fn callback_key(component: &str, owner: &str, name: &str) -> CallbackKey {
    (component.into(), owner.into(), name.into())
}

#[derive(Clone)]
struct ResolvedCallback {
    signature: ast::Callback,
    target: Option<ir::CallbackRef>,
    builtin: bool,
}

fn resolve_callbacks(scopes: &BTreeMap<&str, Scope<'_>>) -> Result<CallbackCatalog> {
    let mut resolver = CallbackResolver {
        scopes,
        resolved: BTreeMap::new(),
        active: BTreeSet::new(),
    };
    for (&component, scope) in scopes {
        for (owner, element) in &scope.owners {
            if element.instance {
                continue;
            }
            for (&name, declaration) in &element.callbacks {
                resolver.resolve(component, owner, name, declaration.span)?;
            }
        }
    }
    Ok(resolver.resolved)
}

struct CallbackResolver<'a, 'b> {
    scopes: &'a BTreeMap<&'b str, Scope<'b>>,
    resolved: CallbackCatalog,
    active: BTreeSet<CallbackKey>,
}

impl CallbackResolver<'_, '_> {
    fn resolve(
        &mut self,
        component: &str,
        owner: &str,
        name: &str,
        span: Span,
    ) -> Result<ResolvedCallback> {
        let key = callback_key(component, owner, name);
        if let Some(resolved) = self.resolved.get(&key) {
            return Ok(resolved.clone());
        }
        if !self.active.insert(key.clone()) {
            return fail(
                span,
                format!("cyclic callback alias involving `{owner}.{name}`"),
            );
        }
        let scope = &self.scopes[component];
        let element = &scope.owners[owner];
        let callback = if let Some(declaration) = element.callbacks.get(name) {
            let mut signature = (*declaration).clone();
            let target = if let Some(reference) = &declaration.alias {
                let (target, target_name) = scope.member_owner(
                    owner,
                    reference,
                    "callback",
                    declaration.span,
                    |scope, name| scope.callbacks.contains_key(name),
                )?;
                if target.starts_with("__global_") {
                    return fail(
                        declaration.span,
                        "global callbacks can be called but cannot be aliased",
                    );
                }
                for start in [owner, target] {
                    let mut current = Some(start);
                    while let Some(key) = current {
                        let element = &scope.owners[key];
                        if element.repeated {
                            return fail(
                                declaration.span,
                                "callback aliases require statically addressed endpoints",
                            );
                        }
                        current = element.parent.as_deref();
                    }
                }
                let receiver = &scope.owners[target];
                if receiver.instance && !receiver.callbacks.contains_key(target_name) {
                    return fail(declaration.span, format!("unknown callback `{reference}`"));
                }
                if let Some(endpoint) = receiver.callbacks.get(target_name)
                    && let Some(span) = declaration.alias_span
                {
                    scope.member_reference(span, reference, target, endpoint.span, target_name);
                }
                let (target_component, target_owner) = if receiver.instance {
                    (receiver.kind.as_str(), "root")
                } else {
                    (component, target)
                };
                let resolved = self.resolve(
                    target_component,
                    target_owner,
                    target_name,
                    declaration.span,
                )?;
                if declaration.pure && !resolved.signature.pure {
                    return fail(
                        declaration.span,
                        "a pure alias requires a pure callback target",
                    );
                }
                signature.parameters = resolved.signature.parameters;
                signature.return_type = resolved.signature.return_type;
                signature.pure = resolved.signature.pure;
                Some(ir::CallbackRef {
                    owner: target.into(),
                    name: target_name.into(),
                })
            } else {
                None
            };
            ResolvedCallback {
                signature,
                target,
                builtin: false,
            }
        } else if builtin_event(&element.kind, name) {
            if supports_linked_action(&element.kind)
                && named_binding(element.members, "action").is_some()
            {
                return fail(span, "alias the linked Action callback");
            }
            let combo = if matches!(element.kind.as_str(), "ComboBox" | "Tumbler" | "PathView")
                && name == "value-selected"
            {
                record_combo(element.members, scope, owner)?
            } else {
                None
            };
            let types = if element.kind == "Repeater3D" {
                let delegate =
                    scene_repeater_delegate(element.members).ok_or_else(|| Diagnostic {
                        span,
                        message: "invalid Repeater3D delegate".into(),
                    })?;
                builtins::scene_repeater_event_types(delegate).to_vec()
            } else {
                event_parameters(
                    &element.kind,
                    name,
                    combo.as_ref().map(|combo| &combo.value_type),
                    span,
                )?
                .to_vec()
            };
            ResolvedCallback {
                signature: ast::Callback {
                    name: name.into(),
                    parameters: types
                        .into_iter()
                        .map(|ty| ast::Parameter {
                            name: String::new(),
                            ty,
                        })
                        .collect(),
                    span,
                    return_type: event_return_type(&element.kind, name),
                    pure: false,
                    alias: None,
                    alias_span: None,
                    parameter_type_spans: vec![],
                    result_type_span: None,
                },
                target: None,
                builtin: true,
            }
        } else {
            return fail(span, format!("unknown callback `{owner}.{name}`"));
        };
        self.active.remove(&key);
        self.resolved.insert(key, callback.clone());
        Ok(callback)
    }
}

fn key(e: &ast::Element, parent: &str, index: usize) -> String {
    if let Some(placement) = &e.placement_scope {
        return placement.key.clone();
    }
    match &e.id {
        Some(id) => id.clone(),
        None => format!("__{parent}_{index}"),
    }
}

fn check_element_type(
    definitions: &BTreeMap<&str, &ast::Component>,
    element: &ast::Element,
) -> Result<()> {
    if !is_builtin(&element.ty) && !definitions.contains_key(element.ty.as_str()) {
        return fail(
            element.type_span,
            format!("unknown element or component `{}`", element.ty),
        );
    }
    Ok(())
}

fn contains_element<'a>(
    kind: &'a str,
    members: &'a [Member],
    definitions: &BTreeMap<&str, &'a ast::Component>,
    visited: &mut BTreeSet<&'a str>,
    matches_kind: impl Fn(&str) -> bool + Copy,
) -> bool {
    if matches_kind(kind) {
        return true;
    }
    if let Some(component) = definitions.get(kind)
        && !is_builtin(kind)
        && visited.insert(kind)
        && contains_element(
            &component.base,
            &component.members,
            definitions,
            visited,
            matches_kind,
        )
    {
        return true;
    }
    members.iter().any(|member| {
        matches!(member, Member::Element(child)
        if contains_element(&child.ty, &child.members, definitions, visited, matches_kind))
    })
}

fn validate_table(kind: &str, members: &[Member], span: Span) -> Result<()> {
    let standard = kind == "StandardTableView";
    let column_model = standard
        .then(|| named_binding(members, "columns-model"))
        .flatten();
    let mut columns = 0;
    let mut row = None;
    for element in members.iter().filter_map(|member| match member {
        Member::Element(element) if !nonvisual_element(&element.ty) => Some(element),
        _ => None,
    }) {
        match element.ty.as_str() {
            "EmptyState" | "SelectionStartHandle" | "SelectionEndHandle" => {}
            "TableColumn" if element.repeat.is_none() && element.condition.is_none() => {
                if element
                    .members
                    .iter()
                    .any(|member| !matches!(member, Member::Binding(_)))
                {
                    return fail(element.span, "TableColumn only supports property bindings");
                }
                if !standard && element.members.iter().any(|member| {
                    matches!(member, Member::Binding(binding) if binding.name == "field")
                }) {
                    return fail(element.span, "TableColumn.field requires StandardTableView");
                }
                if !standard && element.members.iter().any(|member| {
                    matches!(member, Member::Binding(binding) if binding.name == "editable")
                }) {
                    return fail(element.span, "TableColumn.editable requires StandardTableView");
                }
                columns += 1;
            }
            "TableRow"
                if !standard
                    && row.is_none()
                    && element.repeat.is_some()
                    && element.condition.is_none() =>
            {
                row = Some(element);
            }
            _ => {
                if standard {
                    return fail(
                        element.span,
                        "StandardTableView accepts static TableColumn children",
                    );
                }
                return fail(
                    element.span,
                    "TableView requires static TableColumn children and one repeated TableRow",
                );
            }
        }
    }
    if standard {
        if let Some(model) = column_model {
            if columns != 0 {
                return fail(
                    model.span,
                    "columns-model cannot be combined with TableColumn children",
                );
            }
            if model.two_way {
                return fail(model.span, "columns-model takes a one-way model binding");
            }
            if let Some(binding) = named_binding(members, "movable-columns") {
                return fail(
                    binding.span,
                    "reorder columns-model directly to change column order",
                );
            }
        }
        if (columns == 0 && column_model.is_none())
            || !members
                .iter()
                .any(|member| matches!(member, Member::Binding(binding) if binding.name == "model"))
        {
            return fail(
                span,
                "StandardTableView requires a record model and at least one TableColumn",
            );
        }
        return Ok(());
    }
    let Some(row) = row.filter(|_| columns > 0) else {
        return fail(
            span,
            "TableView requires at least one TableColumn and one repeated TableRow",
        );
    };
    let cells = row.members.iter().filter_map(|member| match member {
        Member::Element(cell) => Some(cell),
        _ => None,
    });
    if cells.clone().count() != columns || cells.into_iter().any(|cell| cell.repeat.is_some()) {
        return fail(row.span, "TableRow requires one cell element per column");
    }
    fn parsers(members: &[Member]) -> usize {
        members
            .iter()
            .map(|member| match member {
                Member::Handler(handler) if handler.name == "clipboard-paste" => 1,
                Member::Element(element) => parsers(&element.members),
                _ => 0,
            })
            .sum()
    }
    for member in &row.members {
        if let Member::Element(cell) = member
            && parsers(&cell.members) > 1
        {
            return fail(
                cell.span,
                "each table column accepts only one clipboard-paste handler",
            );
        }
    }
    Ok(())
}

fn swipe_slot(kind: &str) -> bool {
    matches!(kind, "SwipeContent" | "SwipeLeft" | "SwipeRight")
}

pub fn nonvisual_element(kind: &str) -> bool {
    item_nonvisual_element(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_nonvisual_element(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Action
            | ItemKind::ActionGroup
            | ItemKind::ButtonGroup
            | ItemKind::Timer
            | ItemKind::FrameAnimation
            | ItemKind::GameClock
            | ItemKind::SoundEffect
            | ItemKind::MeshLoader3D
            | ItemKind::Repeater3D
            | ItemKind::Loader3D
            | ItemKind::SecondaryWindow
    ) || item_native_dialog(kind)
}

fn exclusive_binding(members: &[Member]) -> Option<&ast::Binding> {
    named_binding(members, "exclusive")
}

fn named_binding<'a>(members: &'a [Member], name: &str) -> Option<&'a ast::Binding> {
    members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == name => Some(binding),
        _ => None,
    })
}

fn non_exclusive_group(members: &[Member]) -> bool {
    exclusive_binding(members).is_some_and(|binding| {
        matches!(&binding.value.kind,
        ExprKind::Literal { value, ty: Type::Bool } if value == "false")
    })
}

fn native_dialog(kind: &str) -> bool {
    item_native_dialog(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

fn item_native_dialog(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::FileDialog | ItemKind::MessageDialog)
}

pub fn native_dialog_property(kind: &str, name: &str) -> Option<Type> {
    match (kind, name) {
        ("FileDialog" | "MessageDialog", "pending") => Some(Type::Bool),
        ("FileDialog", "selected-file") => Some(Type::String),
        ("FileDialog", "selected-files") => Some(Type::StringList),
        _ => None,
    }
}

fn validate_swipe_delegate(members: &[Member], span: Span) -> Result<()> {
    let mut slots = BTreeSet::new();
    for member in members {
        let Member::Element(element) = member else {
            continue;
        };
        if nonvisual_element(&element.ty) {
            continue;
        }
        if !swipe_slot(&element.ty) || element.condition.is_some() || element.repeat.is_some() {
            return fail(
                element.span,
                "SwipeDelegate requires static SwipeContent, SwipeLeft or SwipeRight slots",
            );
        }
        if !slots.insert(element.ty.as_str()) {
            return fail(element.span, format!("duplicate {} slot", element.ty));
        }
    }
    if slots.len() < 2 || !slots.contains("SwipeContent") {
        return fail(
            span,
            "SwipeDelegate requires SwipeContent and at least one action slot",
        );
    }
    Ok(())
}

impl<'a> Scope<'a> {
    fn reference(
        &self,
        usage: Span,
        spelling: &str,
        segment: usize,
        declaration: Span,
        name: &str,
    ) {
        if let Some(references) = &self.references {
            references.borrow_mut().push(SymbolReference {
                usage,
                spelling: spelling.into(),
                segment,
                declaration,
                name: name.into(),
            });
        }
    }

    fn member_reference(
        &self,
        usage: Span,
        spelling: &str,
        owner: &str,
        declaration: Span,
        name: &str,
    ) {
        if let Some((receiver, member)) = spelling.split_once('.') {
            if !matches!(receiver, "root" | "self") {
                let source = receiver
                    .split_once('@')
                    .map_or(receiver, |(source, _)| source);
                let spelling = format!("{source}.{member}");
                self.reference(usage, &spelling, 0, self.owners[owner].span, source);
                self.reference(usage, &spelling, 1, declaration, name);
                return;
            }
            self.reference(usage, spelling, 1, declaration, name);
        } else {
            self.reference(usage, spelling, 0, declaration, name);
        }
    }

    fn record_handler_parameters(&mut self, handler: &ast::Handler) {
        for name in &handler.parameters {
            self.slot_aliases.remove(name);
            self.enum_locals.remove(name);
        }
        if self.references.is_some() {
            self.parameter_sites.extend(
                handler
                    .parameters
                    .iter()
                    .cloned()
                    .zip(handler.parameter_spans.iter().copied()),
            );
        }
    }

    fn callback_info(&self, owner: &str, name: &str) -> Option<&ResolvedCallback> {
        let element = self.owners.get(owner)?;
        let (component, owner) = if element.instance {
            if !element.callbacks.contains_key(name) {
                return None;
            }
            (element.kind.as_str(), "root")
        } else {
            (self.component_name, owner)
        };
        self.callback_catalog
            .as_ref()?
            .get(&callback_key(component, owner, name))
    }

    fn local_callbacks<'s>(&'s self, owner: &'s str) -> impl Iterator<Item = &'s ResolvedCallback> {
        self.callback_catalog
            .iter()
            .flat_map(|catalog| catalog.iter())
            .filter_map(move |((component, key, _), resolved)| {
                (component == self.component_name && key == owner).then_some(resolved)
            })
    }

    fn record_type_reference(&self, ty: &Type, usage: Span) {
        if let Type::Record(name) | Type::RecordList(name) = ty
            && let Some(record) = self.records.get(name.as_ref())
        {
            self.reference(usage, "", 0, record.span, &record.name);
        }
    }

    fn checked_type(&self, ty: &Type, span: Span) -> Result<()> {
        if matches!(ty, Type::Percent | Type::GradientStop) {
            return fail(span, format!("{} is an internal value type", ty.name()));
        }
        if let Type::Record(name) | Type::RecordList(name) = ty
            && !self.records.contains_key(name.as_ref())
        {
            return fail(span, format!("unknown record type `{name}`"));
        }
        Ok(())
    }
    // Register declarations first so bindings may reference later siblings.
    fn register(
        &mut self,
        definitions: &BTreeMap<&str, &'a ast::Component>,
        members: &'a [Member],
        kind: &str,
        owner: &str,
        parent: Option<&str>,
        span: Span,
        placement: Option<&'a ast::PlacementScope>,
    ) -> Result<()> {
        if matches!(kind, "ActionGroup" | "ButtonGroup")
            && let Some(binding) = exclusive_binding(members)
            && (binding.two_way
                || !matches!(binding.value.kind, ExprKind::Literal { ty: Type::Bool, .. }))
        {
            return fail(
                binding.span,
                format!("{kind} exclusive requires a literal bool"),
            );
        }
        let instance = !is_builtin(kind);
        if parent.is_some()
            && (kind == "SystemTrayIcon"
                || definitions
                    .get(kind)
                    .is_some_and(|definition| definition.base == "SystemTrayIcon"))
        {
            return fail(span, "SystemTrayIcon requires a top-level component");
        }
        let property_members = if instance {
            &definitions
                .get(kind)
                .ok_or_else(|| Diagnostic {
                    span,
                    message: format!("unknown element or component `{kind}`"),
                })?
                .members
        } else {
            members
        };
        let mut properties = BTreeMap::new();
        let mut callbacks = BTreeMap::new();
        let mut names = BTreeSet::new();
        let loader =
            matches!(kind, "Loader" | "Loader3D") || instance && definitions[kind].base == "Loader";
        // Keep window properties declared by existing applications usable by name.
        let geometry_member =
            |name: &str| is_window(kind) && window_observed_property(name).is_some();
        for p in property_members.iter().filter_map(as_property) {
            let loader_member = loader
                && matches!(
                    p.name.as_str(),
                    LOADER_SELECTED | LOADER_SOURCE | LOADER_ASYNC | "status"
                );
            if !loader_member {
                check_name(&p.name, p.span)?;
            }
            self.checked_type(&p.ty, p.span)?;
            self.record_type_reference(&p.ty, p.type_span);
            let scene_mount_property = matches!(kind, "Loader3D" | "Repeater3D" | "MeshLoader3D")
                && builtins::scene_mount_property(&p.name).is_some();
            let loader3d_progress = kind == "Loader3D" && p.name == "progress";
            let repeater_mode =
                kind == "Repeater3D" && p.name == builtins::SCENE_REPEATER_MODEL_ACCESS;
            if !names.insert(rust_name(&p.name))
                || !loader_member
                    && !repeater_mode
                    && !scene_mount_property
                    && !loader3d_progress
                    && !geometry_member(&p.name)
                    && builtin_property(kind, &p.name).is_some()
            {
                return fail(
                    p.span,
                    format!("duplicate or conflicting member `{}`", p.name),
                );
            }
            properties.insert(p.name.as_str(), p);
        }
        for callback in property_members.iter().filter_map(|member| {
            if let Member::Callback(callback) = member {
                Some(callback)
            } else {
                None
            }
        }) {
            check_name(&callback.name, callback.span)?;
            let mut parameters = BTreeSet::new();
            for (index, parameter) in callback.parameters.iter().enumerate() {
                if let Some(span) = callback.parameter_type_spans.get(index) {
                    self.record_type_reference(&parameter.ty, *span);
                }
                self.checked_type(&parameter.ty, callback.span)?;
                if !parameter.name.is_empty() {
                    check_name(&parameter.name, callback.span)?;
                    if !parameters.insert(rust_name(&parameter.name)) {
                        return fail(
                            callback.span,
                            format!("duplicate parameter `{}`", parameter.name),
                        );
                    }
                }
            }
            if let Some(ty) = &callback.return_type {
                self.checked_type(ty, callback.span)?;
                if let Some(span) = callback.result_type_span {
                    self.record_type_reference(ty, span);
                }
            }
            if builtin_property(kind, &callback.name).is_some() && !geometry_member(&callback.name)
                || builtin_event(kind, &callback.name)
                || !names.insert(rust_name(&callback.name))
            {
                return fail(
                    callback.span,
                    format!("duplicate or conflicting member `{}`", callback.name),
                );
            }
            callbacks.insert(callback.name.as_str(), callback);
        }
        if self
            .owners
            .insert(
                owner.into(),
                Owner {
                    properties,
                    callbacks,
                    parent: parent.map(str::to_owned),
                    instance,
                    placement,
                    kind: kind.into(),
                    members,
                    span,
                    repeated: false,
                },
            )
            .is_some()
        {
            return fail(span, format!("duplicate element id `{owner}`"));
        }
        if !instance {
            if kind == "ApplicationWindow" && parent.is_some() {
                return fail(span, "ApplicationWindow requires a component root");
            }
            if kind == "ToolSeparator"
                && members
                    .iter()
                    .any(|member| matches!(member, Member::Element(_)))
            {
                return fail(span, "ToolSeparator cannot contain child elements");
            }
            if kind == "SystemTrayIcon" {
                let mut menus = 0;
                for element in members.iter().filter_map(|member| match member {
                    Member::Element(element) => Some(element),
                    _ => None,
                }) {
                    if element.ty == "Menu"
                        && element.repeat.is_none()
                        && element.condition.is_none()
                    {
                        menus += 1;
                    } else if element.ty != "Action" {
                        return fail(
                            element.span,
                            "SystemTrayIcon accepts one optional static Menu and named Actions",
                        );
                    }
                }
                if menus > 1 {
                    return fail(span, "SystemTrayIcon accepts at most one Menu");
                }
            }
            if kind == "SecondaryWindow" {
                let mut children = members.iter().filter_map(|member| match member {
                    Member::Element(child) => Some(child),
                    _ => None,
                });
                if !children.next().is_some_and(|child| {
                    child.repeat.is_none()
                        && child.condition.is_none()
                        && definitions
                            .get(child.ty.as_str())
                            .is_some_and(|definition| is_window(&definition.base))
                }) || children.next().is_some()
                {
                    return fail(
                        span,
                        "SecondaryWindow requires one static instance of a Window component",
                    );
                }
            }
            let tooltips = members
                .iter()
                .filter(
                    |member| matches!(member, Member::Element(element) if element.ty == "Tooltip"),
                )
                .count();
            if tooltips > 1 {
                return fail(span, "an element can contain at most one Tooltip");
            }
            if kind == "Tooltip" {
                let mut children = members.iter().filter_map(|member| match member {
                    Member::Element(element) if !nonvisual_element(&element.ty) => Some(element),
                    _ => None,
                });
                if let Some(content) = children.next() {
                    if children.next().is_some() || members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "text")) {
                        return fail(span, "Tooltip requires text or a single content child");
                    }
                    if contains_element(
                        &content.ty,
                        &content.members,
                        definitions,
                        &mut BTreeSet::new(),
                        |kind| {
                            matches!(
                                kind,
                                "Tooltip"
                                    | "Dialog"
                                    | "Drawer"
                                    | "PopupWindow"
                                    | "TimePickerPopup"
                                    | "DatePickerPopup"
                                    | "ColorPickerPopup"
                                    | "FontPickerPopup"
                                    | "Menu"
                                    | "MenuBar"
                                    | "ListView"
                                    | "GridView"
                                    | "TableView"
                                    | "StandardTableView"
                                    | "TreeView"
                            )
                        },
                    ) {
                        return fail(
                            content.span,
                            "Tooltip content cannot be a popup or virtual view",
                        );
                    }
                }
            }
            if table_view(kind) {
                validate_table(kind, members, span)?;
            }
            if kind == "SwipeDelegate" {
                validate_swipe_delegate(members, span)?;
            }
            if kind == "TreeView" {
                let mut children = members.iter().filter_map(|member| match member {
                    Member::Element(element)
                        if !nonvisual_element(&element.ty) && element.ty != "EmptyState" =>
                    {
                        Some(element)
                    }
                    _ => None,
                });
                if !children.next().is_some_and(|child| {
                    child.ty == "TreeRow" && child.repeat.is_some() && child.condition.is_none()
                }) || children.next().is_some()
                {
                    return fail(span, "TreeView requires exactly one repeated TreeRow");
                }
            }
            if kind == "ContextMenuArea"
                && members
                    .iter()
                    .filter(
                        |member| matches!(member, Member::Element(element) if element.ty == "Menu"),
                    )
                    .count()
                    != 1
            {
                return fail(span, "ContextMenuArea requires one direct Menu");
            }
            if matches!(kind, "ListView" | "GridView") {
                let mut elements = members.iter().filter_map(|member| match member {
                    Member::Element(element)
                        if !nonvisual_element(&element.ty)
                            && !matches!(element.ty.as_str(), "EmptyState" | "SectionHeader") =>
                    {
                        Some(element)
                    }
                    _ => None,
                });
                if !elements
                    .next()
                    .is_some_and(|element| element.repeat.is_some())
                    || elements.next().is_some()
                {
                    return fail(span, format!("{kind} requires exactly one for element"));
                }
            }
            if kind == "StackView"
                && !members
                    .iter()
                    .any(|member| matches!(member, Member::Element(e) if !nonvisual_element(&e.ty)))
            {
                return fail(span, "StackView requires at least one named StackPage");
            }
            let mut page_slots = BTreeSet::new();
            for (index, m) in members.iter().enumerate() {
                if let Member::Element(e) = m {
                    if nonvisual_element(&e.ty) {
                        if e.ty == "SecondaryWindow" && (owner != "root" || !is_window(kind)) {
                            return fail(e.span, "SecondaryWindow requires a root Window parent");
                        }
                        let Some(id) = e.id.as_deref().filter(|_| {
                            (owner == "root"
                                || matches!(e.ty.as_str(), "Loader3D" | "Repeater3D")
                                || kind == "ActionGroup" && e.ty == "Action")
                                && e.repeat.is_none()
                                && e.condition.is_none()
                        }) else {
                            return fail(
                                e.span,
                                format!(
                                    "{} requires a named static declaration at the component root",
                                    e.ty
                                ),
                            );
                        };
                        check_name(id, e.span)?;
                        check_element_type(definitions, e)?;
                        if let Some(definition) = definitions.get(e.ty.as_str()) {
                            self.reference(e.type_span, "", 0, definition.span, &definition.name);
                        }
                        self.register(
                            definitions,
                            &e.members,
                            &e.ty,
                            id,
                            Some(owner),
                            e.span,
                            e.placement_scope.as_ref(),
                        )?;
                        continue;
                    }
                    if e.ty == "TreeRow" && kind != "TreeView" {
                        return fail(e.span, "TreeRow requires a TreeView parent");
                    }
                    if swipe_slot(&e.ty) && kind != "SwipeDelegate" {
                        return fail(e.span, "swipe slots require a direct SwipeDelegate parent");
                    }
                    if e.ty == "Tooltip" && e.repeat.is_some() {
                        return fail(e.span, "Tooltip cannot be a repeated child");
                    }
                    if matches!(e.ty.as_str(), "PageHeader" | "PageFooter")
                        || kind == "ApplicationWindow" && e.ty == "MenuBar"
                    {
                        if !matches!(kind, "Page" | "ApplicationWindow") || e.repeat.is_some() {
                            return fail(
                                e.span,
                                format!(
                                    "{} requires a direct Page parent or ApplicationWindow parent and cannot repeat",
                                    e.ty
                                ),
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, format!("{kind} accepts only one {}", e.ty));
                        }
                    }
                    if kind == "SplitView" && e.repeat.is_some() {
                        return fail(e.span, "SplitView panes require stable child positions");
                    }
                    if e.ty == "TableCell" && (kind != "TableRow" || e.repeat.is_some()) {
                        return fail(e.span, "TableCell must be a direct cell of TableRow");
                    }
                    if matches!(kind, "TableCell" | "TreeCell")
                        || kind == "StandardListView"
                            && !matches!(e.ty.as_str(), "EmptyState" | "SectionHeader")
                    {
                        return fail(e.span, format!("{kind} cannot contain child elements"));
                    }
                    if kind == "TimePicker" || picker_popup(kind) {
                        return fail(e.span, format!("{kind} uses built-in picker children"));
                    }
                    if kind == "DialogButtonBox"
                        && (!matches!(e.ty.as_str(), "Button" | "DialogButton" | "StandardButton")
                            || e.repeat.is_some())
                    {
                        return fail(
                            e.span,
                            "DialogButtonBox requires direct button children without repetition",
                        );
                    }
                    if matches!(
                        kind,
                        "RangeSlider"
                            | "Dial"
                            | "PageIndicator"
                            | "Calendar"
                            | "MonthGrid"
                            | "DayOfWeekRow"
                            | "WeekNumberColumn"
                            | "Tumbler"
                            | "PathView"
                            | "Spinner"
                            | "BusyIndicator"
                    ) && e.ty != "Tooltip"
                        && !control_part_parents(&e.ty).contains(&kind)
                        && !(kind == "MonthGrid" && e.ty == "DayCell")
                    {
                        return fail(
                            e.span,
                            if kind == "RangeSlider" {
                                "RangeSlider only accepts handle parts and Tooltip children".into()
                            } else {
                                format!("{kind} only accepts Tooltip children")
                            },
                        );
                    }
                    if e.ty == "DayCell" {
                        if kind != "MonthGrid"
                            || e.id.is_some()
                            || e.repeat.is_some()
                            || e.condition.is_some()
                        {
                            return fail(
                                e.span,
                                "DayCell requires an anonymous template directly in MonthGrid",
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, "MonthGrid accepts only one DayCell");
                        }
                    }
                    let physics_parents = builtins::spatial_physics_parents(&e.ty);
                    if !physics_parents.is_empty() && !physics_parents.contains(&kind) {
                        return fail(
                            e.span,
                            format!(
                                "{} requires a direct {} parent",
                                e.ty,
                                physics_parents.join(" or ")
                            ),
                        );
                    }
                    if matches!(kind, "CollisionShape3D" | "PhysicsJoint3D")
                        || (kind == "RigidBody3D"
                            && ItemKind::from_name(&e.ty).is_none_or(|kind| !kind.is_spatial()))
                    {
                        return fail(e.span, format!("{} cannot contain {}", kind, e.ty));
                    }
                    let parents = control_part_parents(&e.ty);
                    if !parents.is_empty() {
                        if !parents.contains(&delegate_base(kind).unwrap_or(kind))
                            || e.repeat.is_some()
                            || e.condition.is_some()
                        {
                            return fail(
                                e.span,
                                format!(
                                    "{} requires a static child of {}",
                                    e.ty,
                                    parents.join(" or ")
                                ),
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, format!("{kind} accepts at most one {}", e.ty));
                        }
                    }
                    if e.ty == "SectionHeader"
                        && (e.id.is_some() || !members.iter().any(|member| {
                            matches!(member, Member::Binding(binding) if binding.name == "section-field")
                        }))
                    {
                        return fail(e.span, "SectionHeader requires an anonymous template in a list with section-field");
                    }
                    if matches!(
                        e.ty.as_str(),
                        "ComboOption" | "TumblerOption" | "PathViewOption"
                    ) && e.id.is_some()
                    {
                        return fail(e.span, format!("{} templates are anonymous", e.ty));
                    }
                    if e.ty == "SplitHandle" {
                        if kind != "SplitView"
                            || e.id.is_some()
                            || e.repeat.is_some()
                            || e.condition.is_some()
                        {
                            return fail(
                                e.span,
                                "SplitHandle requires an anonymous template directly in SplitView",
                            );
                        }
                        if !page_slots.insert(&e.ty) {
                            return fail(e.span, "SplitView accepts only one SplitHandle");
                        }
                    }
                    if (e.ty == "TableColumn" && !table_view(kind))
                        || (e.ty == "TableRow" && kind != "TableView")
                    {
                        return fail(
                            e.span,
                            format!("{} must be a direct child of TableView", e.ty),
                        );
                    }
                    if matches!(kind, "MenuItem" | "MenuSeparator")
                        || kind == "MenuBar" && e.ty != "Menu"
                        || kind == "Menu"
                            && !matches!(e.ty.as_str(), "Menu" | "MenuItem" | "MenuSeparator")
                        || e.ty == "Menu"
                            && !matches!(
                                kind,
                                "MenuBar" | "Menu" | "ContextMenuArea" | "SystemTrayIcon"
                            )
                        || matches!(e.ty.as_str(), "MenuItem" | "MenuSeparator") && kind != "Menu"
                    {
                        return fail(e.span, format!("{} is not a valid child of {kind}", e.ty));
                    }
                    let row_delegate = !is_builtin(&e.ty) && {
                        let mut ancestor = Some(owner);
                        let mut found = false;
                        while let Some(key) = ancestor {
                            let element = &self.owners[key];
                            if matches!(element.kind.as_str(), "TableRow" | "TreeRow")
                                || (matches!(
                                    element.kind.as_str(),
                                    "SwipePage" | "Tab" | "StackItem"
                                ) && element.repeated)
                            {
                                found = true;
                                break;
                            }
                            ancestor = element.parent.as_deref();
                        }
                        found
                    };
                    if !is_builtin(&e.ty) && (e.repeat.is_some() || row_delegate) {
                        if e.repeat.is_some() && e.id.is_some() {
                            return fail(e.span, "repeated component instances must be anonymous");
                        }
                        if contains_element(
                            &e.ty,
                            &e.members,
                            definitions,
                            &mut BTreeSet::new(),
                            |kind| is_window(kind) || kind == "SecondaryWindow",
                        ) {
                            return fail(
                                e.span,
                                format!("{kind} delegates cannot contain a window"),
                            );
                        }
                    }
                    let required = match kind {
                        "RadioGroup" => Some("RadioButton"),
                        "TabWidget" => Some("Tab"),
                        "TabBar" => Some("TabButton"),
                        "SwipeView" => Some("SwipePage"),
                        "StackView" => Some("StackPage"),
                        _ => None,
                    };
                    if let Some(required) = required
                        && (delegate_base(&e.ty).unwrap_or(&e.ty) != required
                            || (kind != "RadioGroup" && e.condition.is_some())
                            || (kind == "StackView" && e.repeat.is_some()))
                    {
                        return fail(
                            e.span,
                            if kind == "RadioGroup" {
                                "RadioGroup requires RadioButton children".to_owned()
                            } else {
                                format!("{kind} requires static {required} children")
                            },
                        );
                    }
                    if kind == "StackLayout"
                        && e.ty != "StackItem"
                        && (e.repeat.is_some() || named_binding(members, "current-value").is_some())
                    {
                        return fail(
                            e.span,
                            "StackLayout requires StackItem children for repetition or current-value",
                        );
                    }
                    if builtins::navigation_group(kind)
                        && builtins::navigation_option(&e.ty)
                        && named_binding(members, "current-value").is_some()
                        && named_binding(&e.members, "value").is_none()
                    {
                        return fail(
                            e.span,
                            format!(
                                "{} requires value when {kind} selects by current-value",
                                e.ty
                            ),
                        );
                    }
                    if kind == "StackView" && e.id.is_none() {
                        return fail(e.span, "StackPage requires a route ID");
                    }
                    if builtins::navigation_group(kind)
                        && e.repeat.is_some()
                        && members
                            .iter()
                            .filter(|member| matches!(member, Member::Element(_)))
                            .count()
                            != 1
                    {
                        return fail(
                            e.span,
                            format!("a repeated {} must be the only option", e.ty),
                        );
                    }
                    if (delegate_base(kind).unwrap_or(kind) == "RadioButton"
                        && e.ty != "ToggleIndicator")
                        || (kind == "TabButton" && e.ty != "ButtonContent")
                    {
                        return fail(e.span, format!("{kind} cannot contain child elements"));
                    }
                    let virtual_radio = e.ty == "RadioDelegate"
                        && e.repeat.is_some()
                        && matches!(kind, "ListView" | "GridView");
                    if (delegate_base(&e.ty).unwrap_or(&e.ty) == "RadioButton" && kind != "RadioGroup"
                        && !virtual_radio
                        && !e.members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "group")))
                        || (e.ty == "Tab" && kind != "TabWidget")
                        || (e.ty == "TabButton" && kind != "TabBar")
                        || (e.ty == "SwipePage" && kind != "SwipeView")
                        || (e.ty == "StackItem" && kind != "StackLayout")
                        || (e.ty == "StackPage" && kind != "StackView")
                    {
                        return fail(
                            e.span,
                            format!("{} requires a matching selection container", e.ty),
                        );
                    }
                    if e.ty == "Row" && kind != "GridLayout" {
                        return fail(e.span, "Row must be a direct child of GridLayout");
                    }
                    if let Some(id) = &e.id {
                        check_name(id, e.span)?;
                    }
                    let child = key(e, owner, index);
                    check_element_type(definitions, e)?;
                    let source_type = e
                        .placement_scope
                        .as_ref()
                        .and_then(|placement| placement.source_component.as_deref())
                        .unwrap_or(&e.ty);
                    if let Some(definition) = definitions.get(source_type) {
                        self.reference(e.type_span, "", 0, definition.span, &definition.name);
                    }
                    self.register(
                        definitions,
                        &e.members,
                        &e.ty,
                        &child,
                        Some(owner),
                        e.span,
                        e.placement_scope.as_ref(),
                    )?;
                    if let Some(registered) = self.owners.get_mut(&child) {
                        registered.repeated = e.repeat.is_some();
                    }
                }
            }
        }
        Ok(())
    }

    fn lexical_scope(&self, owner: &str) -> usize {
        self.owners[owner]
            .placement
            .map_or(0, |placement| placement.lexical_scope)
    }

    fn caller_lexical_scope(&self, current: &str) -> usize {
        self.caller_scope
            .as_ref()
            .map_or_else(|| self.lexical_scope(current), |(caller, _)| caller.scope)
    }

    fn caller_owner<'b>(&'b self, owner: &'b str) -> &'b str {
        match &self.caller_scope {
            Some((caller, destination)) if destination == owner => &caller.owner,
            _ => owner,
        }
    }

    fn receiver<'b>(&'b self, current: &'b str, prefix: &'b str) -> Option<&'b str> {
        if prefix == "self" {
            return Some(self.caller_owner(current));
        }
        let (source, global_name) = prefix.split_once('@').unwrap_or((prefix, prefix));
        let prefix = source;
        let scope = self.caller_lexical_scope(current);
        let names = self.placement_names.get(scope);
        if prefix == "root" {
            return Some(names.map_or("root", |names| names.root.as_str()));
        }
        if let Some(key) = names.and_then(|names| names.ids.get(prefix)) {
            return Some(key);
        }
        if scope == 0
            && self.owners.get(prefix).is_some_and(|target| {
                target.placement.is_none_or(|placement| {
                    placement
                        .caller
                        .as_ref()
                        .map_or(placement.lexical_scope, |caller| caller.0)
                        == 0
                })
            })
        {
            return Some(prefix);
        }
        if self.global && global_name == self.component_name {
            return Some("root");
        }
        self.owners
            .get_key_value(&format!("__global_{global_name}"))
            .map(|(key, _)| key.as_str())
    }

    fn lexical_parent<'b>(&'b self, owner: &'b str) -> Option<&'b str> {
        let element = &self.owners[owner];
        if let Some((caller, _)) = &self.caller_scope
            && caller.owner == owner
        {
            return Some(&caller.parent);
        }
        match element.placement {
            Some(placement) => placement.lexical_parent.as_deref(),
            None => element.parent.as_deref(),
        }
    }

    fn for_caller(&self, owner: &str, member: &str) -> Option<Self> {
        let placement = self.owners[owner].placement?;
        let caller = placement.caller_members.get(member)?;
        let mut scope = self.clone();
        scope.caller_scope = Some((caller, owner.into()));
        Some(scope)
    }

    fn member_owner<'b>(
        &'b self,
        current: &'b str,
        reference: &'b str,
        kind: &str,
        span: Span,
        contains: impl Fn(&Owner<'a>, &str) -> bool,
    ) -> Result<(&'b str, &'b str)> {
        if let Some((prefix, name)) = reference.split_once('.') {
            let owner = self.receiver(current, prefix).ok_or_else(|| Diagnostic {
                span,
                message: format!("unknown element id `{prefix}`"),
            })?;
            Ok((owner, name))
        } else {
            let mut owner = self.caller_owner(current);
            loop {
                let scope = &self.owners[owner];
                if contains(scope, reference) {
                    return Ok((owner, reference));
                }
                owner = self.lexical_parent(owner).ok_or_else(|| Diagnostic {
                    span,
                    message: format!("unknown {kind} `{reference}`"),
                })?;
            }
        }
    }

    fn property(
        &self,
        current: &str,
        reference: &str,
        write: bool,
        span: Span,
    ) -> Result<(ir::PropertyRef, Type)> {
        if write
            && (self.stack_read(current, reference, span).is_some()
                || self.table_sort_read(current, reference, span)?.is_some()
                || self.table_history_read(current, reference, span)?.is_some()
                || self
                    .table_selection_read(current, reference, span)?
                    .is_some()
                || self.window_read(current, reference, span).is_some()
                || self.check_group_read(reference, span)?.is_some()
                || self.action_group_read(current, reference, span)?.is_some()
                || self.native_dialog_read(current, reference, span).is_some()
                || self.mesh_loader_read(current, reference, span).is_some()
                || self.image_playback_read(current, reference, span).is_some()
                || self.media_read(current, reference, span).is_some()
                || self.text_validation(current, reference, span)?.is_some()
                || self.viewport_read(current, reference, span)?.is_some()
                || self
                    .scroll_control_read(current, reference, span)?
                    .is_some()
                || self.geometry_read(current, reference, span)?.is_some()
                || self.game_clock_read(current, reference, span).is_some()
                || self.area_2d_read(current, reference, span)?.is_some()
                || self.gesture_read(current, reference, span)?.is_some()
                || self.split_resizing(current, reference, span)?.is_some()
                || self.control_state_read(current, reference, span)?.is_some()
                || self.focus_read(current, reference, span)?.is_some())
        {
            return fail(span, format!("property `{reference}` is read-only"));
        }
        let (owner, name) =
            self.member_owner(current, reference, "property", span, |scope, name| {
                scope.properties.contains_key(name)
            })?;
        let scope = &self.owners[owner];
        let p = scope.properties.get(name).ok_or_else(|| Diagnostic {
            span,
            message: format!("unknown property `{reference}`"),
        })?;
        let external = scope.instance
            || scope.placement.is_some_and(|placement| {
                placement.caller.is_some()
                    && self.caller_lexical_scope(current) != placement.lexical_scope
            });
        if external && p.visibility == "private" {
            return fail(span, format!("property `{reference}` is private"));
        }
        let loader_read_only = (scope.properties.contains_key(LOADER_SELECTED)
            || scope.properties.contains_key(LOADER_SOURCE))
            && matches!(
                p.name.as_str(),
                "status" | LOADER_SELECTED | LOADER_SOURCE | LOADER_ASYNC
            );
        if write
            && (loader_read_only
                || p.mode == ast::PropertyMode::Formula
                || (scope.instance
                    && named_binding(scope.members, name)
                        .is_some_and(|binding| !binding.two_way && !binding.initial))
                || (external && p.visibility == "out")
                || (!external && p.visibility == "in"))
        {
            return fail(
                span,
                format!("property `{reference}` is read-only in this scope"),
            );
        }
        if !loader_read_only {
            self.member_reference(span, reference, owner, p.span, &p.name);
        }
        Ok((
            ir::PropertyRef {
                owner: owner.into(),
                name: name.into(),
            },
            p.ty.clone(),
        ))
    }

    fn check_group_read(&self, reference: &str, span: Span) -> Result<Option<ir::Expr>> {
        let Some((owner, "check-state")) = reference.split_once('.') else {
            return Ok(None);
        };
        let Some(group) = self
            .owners
            .get(owner)
            .filter(|group| group.kind == "ButtonGroup")
        else {
            return Ok(None);
        };
        if !non_exclusive_group(group.members) {
            return fail(span, "ButtonGroup check-state requires exclusive: false");
        }
        Ok(Some(ir::Expr {
            value: "check-state".into(),
            owner: Some(owner.into()),
            ..ir::Expr::operation("check_group_read", Type::CheckState, vec![], span)
        }))
    }

    fn action_group_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((owner, "current-value")) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, owner).unwrap_or(owner);
        let Some(group) = self
            .owners
            .get(owner)
            .filter(|group| group.kind == "ActionGroup")
        else {
            return Ok(None);
        };
        if non_exclusive_group(group.members) {
            return fail(
                span,
                "ActionGroup current-value requires an exclusive group",
            );
        }
        Ok(Some(ir::Expr {
            op: "action_group_read".into(),
            owner: Some(owner.into()),
            value: "current-value".into(),
            ty: Type::String,
            args: vec![],
            span,
        }))
    }

    fn window_read(&self, current: &str, reference: &str, span: Span) -> Option<ir::Expr> {
        let (owner, name) = self
            .member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || is_window(&element.kind)
                        && (window_status_property(name)
                            || window_observed_property(name).is_some())
            })
            .ok()?;
        if owner != "root" || !is_window(&self.owners[owner].kind) {
            return None;
        }
        let (op, ty) = if window_status_property(name) {
            ("window_read", Type::Bool)
        } else {
            if self.owners[owner].properties.contains_key(name) {
                return None;
            }
            let op = if name == builtins::APPLICATION_STATE_PROPERTY {
                "window_application_state"
            } else {
                "window_geometry_read"
            };
            (op, window_observed_property(name)?)
        };
        Some(ir::Expr {
            value: name.into(),
            ..ir::Expr::operation(op, ty, vec![], span)
        })
    }

    fn mesh_loader_read(&self, current: &str, reference: &str, span: Span) -> Option<ir::Expr> {
        let (owner, property) = reference.split_once('.')?;
        let owner = self.receiver(current, owner).unwrap_or(owner);
        let ty = builtins::mesh_loader_output_type(&self.owners.get(owner)?.kind, property)?;
        let inputs = if matches!(property, "scene-model" | "world-bounds") {
            builtins::SCENE_MOUNT_PROPERTIES
                .iter()
                .map(|(name, ty)| {
                    ir::Expr::read(
                        ir::PropertyRef {
                            owner: owner.into(),
                            name: (*name).into(),
                        },
                        ty.clone(),
                        span,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        Some(ir::Expr {
            owner: Some(owner.into()),
            value: property.into(),
            ..ir::Expr::operation("mesh_loader_read", ty, inputs, span)
        })
    }

    fn native_dialog_read(&self, current: &str, reference: &str, span: Span) -> Option<ir::Expr> {
        let (owner, property) = reference.split_once('.')?;
        let owner = self.receiver(current, owner).unwrap_or(owner);
        let ty = native_dialog_property(&self.owners.get(owner)?.kind, property)?;
        Some(ir::Expr {
            owner: Some(owner.into()),
            value: property.into(),
            ..ir::Expr::operation("native_dialog_read", ty, vec![], span)
        })
    }

    fn focus_read(&self, current: &str, reference: &str, span: Span) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || focus_property(&element.kind, name)
                    || text_selection_property(&element.kind, name).is_some()
                    || text_command_property(&element.kind, name)
                    || combo_popup_property(&element.kind, name).is_some()
            })
        else {
            return Ok(None);
        };
        let mut element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let (op, ty) = if let Some(ty) = combo_popup_property(&element.kind, property) {
            ("combo_popup_read", ty)
        } else if let Some(ty) = text_selection_property(&element.kind, property) {
            ("text_selection_read", ty)
        } else if text_command_property(&element.kind, property) {
            ("text_command_available", Type::Bool)
        } else if property == "pressed" && focus_property(&element.kind, property) {
            ("button_pressed", Type::Bool)
        } else if focus_property(&element.kind, property) {
            ("focus_read", Type::Bool)
        } else {
            return Ok(None);
        };
        let property = if element.kind == "RadioGroup" && property == "has-focus" {
            "focus-within"
        } else {
            property
        };
        loop {
            if element.repeated {
                return fail(
                    span,
                    "focus bindings on repeated elements require a component delegate",
                );
            }
            let Some(parent) = &element.parent else {
                break;
            };
            element = &self.owners[parent];
        }
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: property.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    fn control_state_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || button_checked_property(&element.kind, name)
                    || radio_checked_property(&element.kind, name)
                    || navigation_active_property(&element.kind, name)
                    || builtins::navigation_group(&element.kind)
                        && matches!(name, "current-index" | "count")
                    || element.kind == "StackLayout" && name == "active-index"
                    || toggle_state_property(&element.kind, name).is_some()
                    || numeric_control_property(&element.kind, name).is_some()
                    || combo_state_property(&element.kind, name).is_some()
                    || range_position_property(&element.kind, name)
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let (op, ty, value) = if button_checked_property(&element.kind, property) {
            ("button_checked", Type::Bool, property)
        } else if radio_checked_property(&element.kind, property) {
            if named_binding(element.members, "group").is_some() {
                ("button_checked", Type::Bool, property)
            } else if let Some(parent) = element.parent.as_deref() {
                ("radio_checked", Type::Bool, parent)
            } else {
                return Ok(None);
            }
        } else if navigation_active_property(&element.kind, property) {
            let Some(parent) = element.parent.as_deref() else {
                return Ok(None);
            };
            ("navigation_active", Type::Bool, parent)
        } else if builtins::navigation_group(&element.kind) && property == "count" {
            self.require_static_viewport(owner, span)?;
            ("navigation_count", Type::Int, property)
        } else if element.kind == "StackLayout" && property == "active-index" {
            self.require_static_viewport(owner, span)?;
            ("navigation_index", Type::Int, property)
        } else if builtins::navigation_group(&element.kind)
            && property == "current-index"
            && named_binding(element.members, "current-value").is_some()
        {
            self.require_static_viewport(owner, span)?;
            ("navigation_index", Type::Int, property)
        } else if let Some(ty) = toggle_state_property(&element.kind, property) {
            ("toggle_state_read", ty, property)
        } else if let Some(ty) = numeric_control_property(&element.kind, property) {
            ("numeric_value_read", ty, property)
        } else if let Some(mut ty) = combo_state_property(&element.kind, property) {
            let wheel = matches!(element.kind.as_str(), "Tumbler" | "PathView");
            if property == "current-value" || wheel {
                if !self.combo_type_stack.borrow_mut().insert(owner.into()) {
                    return fail(
                        span,
                        format!("cyclic {} model type dependency", element.kind),
                    );
                }
                let combo = record_combo(element.members, self, owner);
                self.combo_type_stack.borrow_mut().remove(owner);
                let combo = combo?;
                if wheel && combo.is_none() {
                    if matches!(property, "current-index" | "count") {
                        return Ok(None);
                    }
                    return fail(
                        span,
                        format!("{property} requires a record {} model", element.kind),
                    );
                }
                if property == "current-value"
                    && let Some(combo) = combo
                {
                    ty = combo.value_type;
                }
            }
            if self.containing_repeat(owner).is_some() {
                return fail(
                    span,
                    format!(
                        "{} state on repeated controls requires a component delegate",
                        element.kind
                    ),
                );
            }
            ("combo_state_read", ty, property)
        } else if range_position_property(&element.kind, property) {
            if self.containing_repeat(owner).is_some() {
                return fail(
                    span,
                    "range positions on repeated controls require a component delegate",
                );
            }
            ("range_position_read", Type::Float, property)
        } else {
            return Ok(None);
        };
        self.require_control_row_scope(current, owner, span)?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: value.into(),
            ..ir::Expr::operation(op, ty, vec![], span)
        }))
    }

    fn containing_repeat<'b>(&'b self, owner: &'b str) -> Option<&'b str> {
        std::iter::successors(Some(owner), |key| self.owners[*key].parent.as_deref())
            .find(|key| self.owners[*key].repeated)
    }

    fn require_control_row_scope(&self, current: &str, owner: &str, span: Span) -> Result<()> {
        if let Some(repeat) = self.containing_repeat(owner)
            && !std::iter::successors(Some(current), |key| self.owners[*key].parent.as_deref())
                .any(|key| key == repeat)
        {
            return fail(
                span,
                "state of a repeated control requires its own row scope",
            );
        }
        Ok(())
    }

    fn require_static_viewport(&self, owner: &str, span: Span) -> Result<()> {
        let mut current = Some(owner);
        while let Some(key) = current {
            let element = &self.owners[key];
            if element.repeated {
                return fail(
                    span,
                    "viewport access on repeated elements requires a component delegate",
                );
            }
            current = element.parent.as_deref();
        }
        Ok(())
    }

    fn require_writable_navigation_model(
        &self,
        owner: &str,
        span: Span,
        use_site: &str,
    ) -> Result<()> {
        let target = &self.owners[owner];
        let template = match target.kind.as_str() {
            "TabBar" => "TabButton",
            "TabWidget" => "Tab",
            "SwipeView" => "SwipePage",
            _ => return fail(span, "expected TabBar, TabWidget or SwipeView"),
        };
        let reference = target.members.iter().find_map(|member| match member {
            Member::Element(item) if item.ty == template => {
                item.repeat.as_ref().map(|repeat| &repeat.model)
            }
            _ => None,
        });
        let Some(ast::Expr {
            kind: ExprKind::Reference(model),
            span: model_span,
            ..
        }) = reference
        else {
            return fail(
                span,
                format!("{use_site} requires a repeated {template} over a writable list property"),
            );
        };
        let (_, ty) = self.property(owner, model, true, *model_span)?;
        if !matches!(
            ty,
            Type::IntList
                | Type::DateList
                | Type::StringList
                | Type::Hit3DList
                | Type::PhysicsContact3DList
                | Type::PhysicsHit3DList
                | Type::RecordList(_)
        ) {
            return fail(
                *model_span,
                format!("{use_site} requires a writable list property"),
            );
        }
        Ok(())
    }

    fn gesture_read(&self, current: &str, reference: &str, span: Span) -> Result<Option<ir::Expr>> {
        let Some((id, name)) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, id).unwrap_or(id);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let metric = scale_rotate_property(&element.kind, name)
            .map(|ty| ("scale_rotate_read", ty))
            .or_else(|| swipe_property(&element.kind, name).map(|ty| ("swipe_read", ty)))
            .or_else(|| hover_property(&element.kind, name).map(|ty| ("hover_read", ty)))
            .or_else(|| touch_area_property(&element.kind, name).map(|ty| ("touch_area_read", ty)));
        let Some((op, ty)) = metric else {
            return Ok(None);
        };
        let mut ancestor = Some(owner);
        while let Some(key) = ancestor {
            let element = &self.owners[key];
            if element.repeated {
                return fail(
                    span,
                    "gesture reads in repeated elements require a component delegate",
                );
            }
            ancestor = element.parent.as_deref();
        }
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: vec![],
            span,
        }))
    }

    fn scroll_control_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((id, name)) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, id).unwrap_or(id);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let kind = &element.kind;
        let ty = if scroll_state_property(kind, name) {
            Type::Bool
        } else if scroll_control(kind)
            && matches!(
                name,
                "position" | "size" | "visual-position" | "visual-size"
            )
        {
            Type::Float
        } else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "scroll_control_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: vec![],
            span,
        }))
    }

    fn viewport_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || viewport_property(&element.kind, name)
                    || view_count_property(&element.kind, name)
                    || list_selection_property(&element.kind, name)
                    || flick_motion_property(&element.kind, name).is_some()
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let (op, ty) = if let Some(ty) = flick_motion_property(&element.kind, property) {
            ("flick_motion_read", ty)
        } else if list_selection_property(&element.kind, property) {
            ("list_selection_read", Type::Int)
        } else if view_count_property(&element.kind, property) {
            ("view_count", Type::Int)
        } else if viewport_property(&element.kind, property) {
            ("viewport_read", Type::Length)
        } else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: property.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    fn spatial_base(&self, initial_kind: &str) -> Option<ItemKind> {
        let mut kind = initial_kind;
        while let Some(base) = self
            .definitions
            .and_then(|definitions| definitions.get::<str>(kind))
        {
            kind = base.base.as_str();
        }
        ItemKind::from_name(kind)
    }

    fn has_spatial_pose(&self, kind: &str) -> bool {
        self.spatial_base(kind)
            .is_some_and(builtins::scene_node_pose_owner)
    }

    fn inherited_spatial_pose_property(&self, kind: &str, name: &str) -> Option<Type> {
        spatial_pose_property_for(self.spatial_base(kind)?, name)
    }

    fn geometry_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, name)) =
            self.member_owner(current, reference, "property", span, |scope, name| {
                scope.properties.contains_key(name)
                    || geometry_property_for(&scope.kind, name).is_some()
                    || self
                        .inherited_spatial_pose_property(&scope.kind, name)
                        .is_some()
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        let Some(ty) = self
            .inherited_spatial_pose_property(&element.kind, name)
            .or_else(|| geometry_property(name))
        else {
            return Ok(None);
        };
        if matches!(name, "available-width" | "available-height")
            && !content_geometry_owner(&element.kind)
        {
            return Ok(None);
        }
        if !geometry_owner(&element.kind) {
            return fail(span, "layout geometry requires a visual target");
        }
        if builtins::scene_texture_size_axis(name).is_some() && element.kind != "SceneView3D" {
            return Ok(None);
        }
        let mut ancestor = Some(owner);
        while let Some(key) = ancestor {
            let target = &self.owners[key];
            if target.repeated {
                return fail(
                    span,
                    "geometry reads on repeated elements require a component delegate",
                );
            }
            ancestor = target.parent.as_deref();
        }
        Ok(Some(ir::Expr {
            op: if builtins::trigger_occupancy_property(name).is_some() {
                "trigger_3d_read"
            } else {
                "geometry_read"
            }
            .into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: vec![],
            span,
        }))
    }

    fn game_clock_read(&self, current: &str, reference: &str, span: Span) -> Option<ir::Expr> {
        let (owner, name) = self
            .member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || element.kind == "GameClock" && name == "tick"
            })
            .ok()?;
        let element = &self.owners[owner];
        (element.kind == "GameClock" && !element.instance && name == "tick").then(|| ir::Expr {
            op: "game_clock_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: Type::Int,
            args: Vec::new(),
            span,
        })
    }

    fn area_2d_read(&self, current: &str, reference: &str, span: Span) -> Result<Option<ir::Expr>> {
        let Ok((owner, name)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || builtins::area_2d_occupancy_property(&element.kind, name).is_some()
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let Some(ty) = builtins::area_2d_occupancy_property(&element.kind, name) else {
            return Ok(None);
        };
        let mut ancestor = Some(owner);
        while let Some(key) = ancestor {
            let target = &self.owners[key];
            if target.repeated {
                return fail(
                    span,
                    "Area2D occupancy on repeated elements requires a component delegate",
                );
            }
            ancestor = target.parent.as_deref();
        }
        Ok(Some(ir::Expr {
            op: "area_2d_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    fn table_selection_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = reference.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let Some(ty) = table_selection_property(&element.kind, name) else {
            return Ok(None);
        };
        let op = match (name, element.kind.as_str()) {
            ("selected-keys", "TreeView") => "tree_selection_keys",
            ("selected-keys", kind) if keyed_row_view(kind, element.members) => {
                "list_selection_keys"
            }
            ("selected-keys", _) => return fail(span, "selected-keys requires row-key-field"),
            _ => "table_selection_read",
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    fn table_sort_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = reference.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let Some(ty) = table_sort_property(&element.kind, name) else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "table_sort_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    fn table_history_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = reference.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let Some(ty) = table_history_property(&element.kind, name) else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "table_history_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    fn stack_read(&self, current: &str, reference: &str, span: Span) -> Option<ir::Expr> {
        let (receiver, name) = reference.rsplit_once('.')?;
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let element = self.owners.get(owner)?;
        let (stack, ty, args) = match element.kind.as_str() {
            "StackView" => (owner, stack_read_type(name)?, Vec::new()),
            "StackPage" => (
                element.parent.as_deref()?,
                stack_page_read_type(name)?,
                vec![ir::Expr::literal(
                    Type::String,
                    string_literal_spelling(owner),
                    span,
                )],
            ),
            _ => return None,
        };
        Some(ir::Expr {
            op: "stack_read".into(),
            owner: Some(stack.into()),
            value: name.into(),
            ty,
            args,
            span,
        })
    }

    fn text_validation(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || (builtins::text_submission_editor(&element.kind)
                        && matches!(name, "acceptable-input" | "input-validity"))
            })
        else {
            return Ok(None);
        };
        let mut element = &self.owners[owner];
        if element.instance
            || !builtins::text_submission_editor(&element.kind)
            || !matches!(property, "acceptable-input" | "input-validity")
        {
            return Ok(None);
        }
        loop {
            if element.repeated {
                return fail(
                    span,
                    format!("{property} in a repetition requires a component delegate"),
                );
            }
            let Some(parent) = &element.parent else {
                break;
            };
            element = &self.owners[parent];
        }
        let (op, ty) = if property == "input-validity" {
            ("text_validity", Type::InputValidity)
        } else {
            ("text_accepts", Type::Bool)
        };
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: property.into(),
            ..ir::Expr::operation(op, ty, vec![], span)
        }))
    }

    fn media_read(&self, current: &str, reference: &str, span: Span) -> Option<ir::Expr> {
        let (receiver, name) = reference.rsplit_once('.')?;
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let kind = &self.owners.get(owner)?.kind;
        Some(ir::Expr {
            op: "media_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: media_object_read_type(kind, name)?,
            args: Vec::new(),
            span,
        })
    }

    fn image_playback_read(&self, current: &str, reference: &str, span: Span) -> Option<ir::Expr> {
        let (receiver, name) = reference.rsplit_once('.')?;
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if self.owners.get(owner)?.kind != "AnimatedImage" || !playback_property(name) {
            return None;
        }
        Some(ir::Expr {
            op: "image_playback_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: Type::Int,
            args: Vec::new(),
            span,
        })
    }

    fn call(&self, call: &ast::Call, current: &str) -> Result<(ir::CallbackCall, Option<Type>)> {
        let span = call.span;
        let reference = &call.callee;
        if !reference.contains('.') && self.parameters.contains_key(reference) {
            return fail(span, format!("parameter `{reference}` cannot be called"));
        }
        let (owner, name) =
            self.member_owner(current, reference, "callback", span, |scope, name| {
                scope.callbacks.contains_key(name) || scope.properties.contains_key(name)
            })?;
        let callback = self
            .callback_info(owner, name)
            .map(|info| &info.signature)
            .or_else(|| self.owners[owner].callbacks.get(name).copied())
            .ok_or_else(|| Diagnostic {
                span,
                message: format!("unknown callback `{reference}`"),
            })?;
        if let Some(declaration) = self.owners[owner].callbacks.get(name) {
            self.member_reference(span, reference, owner, declaration.span, name);
        }
        if !callback.pure && !self.effects_allowed {
            return fail(
                span,
                format!("impure callback `{reference}` cannot be called in a pure context"),
            );
        }
        if call.arguments.len() != callback.parameters.len() {
            return fail(
                span,
                format!(
                    "callback `{reference}` expects {} arguments, found {}",
                    callback.parameters.len(),
                    call.arguments.len()
                ),
            );
        }
        let args = call
            .arguments
            .iter()
            .zip(&callback.parameters)
            .map(|(value, param)| expression_as(value, self, current, param.ty.clone()))
            .collect::<Result<Vec<_>>>()?;
        Ok((
            ir::CallbackCall {
                owner: owner.into(),
                name: name.into(),
                args,
                span,
            },
            callback.return_type.clone(),
        ))
    }

    fn check_stack_route(&self, owner: &str, page: &ir::Expr) -> Result<()> {
        if page.op == "literal"
            && let Ok(route) = serde_json::from_str::<String>(&page.value)
            && !self.owners.get(owner).is_some_and(|view| {
                // A placed page keeps its declared route despite its unique owner key.
                view.members.iter().any(|member| {
                    matches!(member, Member::Element(page) if page.ty == "StackPage"
                        && page.id.as_deref() == Some(route.as_str()))
                })
            })
        {
            return fail(
                page.span,
                format!("unknown StackPage route `{route}` for `{owner}`"),
            );
        }
        Ok(())
    }

    fn check_stack_path(&self, owner: &str, path: &ir::Expr) -> Result<()> {
        if path.op != "array" {
            return Ok(());
        }
        if path.args.is_empty() {
            return fail(path.span, "StackView path requires at least one route");
        }
        let mut routes = BTreeSet::new();
        for page in &path.args {
            self.check_stack_route(owner, page)?;
            if page.op == "literal"
                && let Ok(route) = serde_json::from_str::<String>(&page.value)
                && !routes.insert(route.clone())
            {
                return fail(page.span, format!("duplicate StackPage route `{route}`"));
            }
        }
        Ok(())
    }

    fn split_resizing(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((id, name @ "resizing")) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, id).unwrap_or(id);
        if !self
            .owners
            .get(owner)
            .is_some_and(|element| !element.instance && element.kind == "SplitView")
        {
            return Ok(None);
        }
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "split_resizing".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: Type::Bool,
            args: vec![],
            span,
        }))
    }

    fn split_state_read(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, "save-state")) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if !self.owners.get(owner).is_some_and(|target| {
            !target.instance
                && target.kind == "SplitView"
                && !target.callbacks.contains_key("save-state")
        }) {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        if !call.arguments.is_empty() {
            return fail(call.span, "save-state() takes no arguments");
        }
        Ok(Some(ir::Expr {
            op: "split_state_read".into(),
            owner: Some(owner.into()),
            value: String::new(),
            ty: Type::String,
            args: Vec::new(),
            span: call.span,
        }))
    }

    fn tree_query(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, method)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if !matches!(
            method,
            "is-expanded" | "depth" | "row-for-key" | "is-row-selected" | "is-key-selected"
        ) || !self.owners.get(owner).is_some_and(|target| {
            !target.instance && target.kind == "TreeView" && !target.callbacks.contains_key(method)
        }) {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        if call.arguments.len() != 1 {
            let argument = if method == "is-row-selected" {
                "row"
            } else {
                "key"
            };
            return fail(
                call.span,
                format!("{method}() takes one {argument} argument"),
            );
        }
        let key = expression_as(&call.arguments[0], self, current, Type::Int)?;
        Ok(Some(ir::Expr {
            op: "tree_query".into(),
            owner: Some(owner.into()),
            value: method.into(),
            ty: if matches!(
                method,
                "is-expanded" | "is-row-selected" | "is-key-selected"
            ) {
                Type::Bool
            } else {
                Type::Int
            },
            args: vec![key],
            span: call.span,
        }))
    }

    fn view_index_query(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, method)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if method == "column-index-for-field"
            && let Some(target) = self.owners.get(owner)
            && !target.instance
            && target.kind == "StandardTableView"
            && !target.callbacks.contains_key(method)
        {
            self.require_static_viewport(owner, call.span)?;
            let [field] = call.arguments.as_slice() else {
                return fail(call.span, "column-index-for-field() takes one field path");
            };
            let ExprKind::Literal {
                value,
                ty: Type::String,
            } = &field.kind
            else {
                return fail(
                    field.span,
                    "column-index-for-field() requires a constant string field path",
                );
            };
            let name = serde_json::from_str::<String>(value).map_err(|error| Diagnostic {
                span: field.span,
                message: error.to_string(),
            })?;
            let mut fields = Vec::new();
            if named_binding(target.members, "columns-model").is_some() {
                let model = named_binding(target.members, "model").ok_or_else(|| Diagnostic {
                    span: field.span,
                    message: "column-index-for-field() requires a table model".into(),
                })?;
                let caller = self.for_caller(owner, "model");
                if let Type::RecordList(row) =
                    expression(&model.value, caller.as_ref().unwrap_or(self), owner)?.ty
                {
                    collect_table_column_fields(&self.records, &row, "", &mut fields);
                }
            } else {
                for member in target.members {
                    if let Member::Element(column) = member
                        && column.ty == "TableColumn"
                        && let Some(binding) = named_binding(&column.members, "field")
                        && let ExprKind::Literal {
                            value,
                            ty: Type::String,
                        } = &binding.value.kind
                        && let Ok(path) = serde_json::from_str::<String>(value)
                    {
                        fields.push(path);
                    }
                }
            }
            let index = fields
                .iter()
                .position(|field| *field == name)
                .map_or(-1, |index| index as i64);
            return Ok(Some(ir::Expr::literal(
                Type::Int,
                index.to_string(),
                call.span,
            )));
        }
        let membership = method == "is-row-selected";
        let business_key = method == "view-index-for-key";
        if !matches!(
            method,
            "view-index-for-source"
                | "source-index-for-view"
                | "view-index-for-key"
                | "is-row-selected"
        ) || !self.owners.get(owner).is_some_and(|target| {
            !target.instance
                && !target.callbacks.contains_key(method)
                && viewport_kind(&target.kind)
                && !content_viewport(&target.kind)
                && (!membership || selection_list(&target.kind))
        }) {
            return Ok(None);
        }
        if business_key && !keyed_row_view(&self.owners[owner].kind, self.owners[owner].members) {
            return fail(call.span, "view-index-for-key() requires row-key-field");
        }
        self.require_static_viewport(owner, call.span)?;
        let [index] = call.arguments.as_slice() else {
            return fail(call.span, format!("{method}() takes one index argument"));
        };
        Ok(Some(ir::Expr {
            op: if membership {
                "list_row_selected"
            } else {
                "view_index"
            }
            .into(),
            owner: Some(owner.into()),
            value: method.into(),
            ty: if membership { Type::Bool } else { Type::Int },
            args: vec![expression_as(index, self, current, Type::Int)?],
            span: call.span,
        }))
    }

    fn game_action_call(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let Some(target) = self.owners.get(owner) else {
            return Ok(None);
        };
        if target.callbacks.contains_key(name) {
            return Ok(None);
        }
        let Some(method) = builtins::game_action_methods(&target.kind)
            .iter()
            .find(|method| method.name == name)
        else {
            return Ok(None);
        };
        self.require_static_viewport(owner, call.span)?;
        if call.arguments.len() != method.parameters.len() {
            return fail(call.span, format!("expected {}", method.signature()));
        }
        let args = call
            .arguments
            .iter()
            .map(|argument| expression_as(argument, self, current, Type::String))
            .collect::<Result<Vec<_>>>()?;
        let output = if method.result == Some("bool") {
            Type::Bool
        } else {
            Type::Int
        };
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("game_action_read", output, args, call.span)
        }))
    }

    fn camera_2d_call(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(method) = builtins::CAMERA_2D_METHODS
            .iter()
            .find(|method| method.name == name)
        else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let target = &self.owners[owner];
        if target.callbacks.contains_key(name)
            || self.spatial_base(&target.kind) != Some(ItemKind::Camera2D)
        {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        if !(1..=2).contains(&call.arguments.len()) {
            return fail(call.span, format!("expected {}", method.signature()));
        }
        let args = call
            .arguments
            .iter()
            .map(|argument| expression_as(argument, self, current, Type::Point2D))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("camera_2d_query", Type::Point2D, args, call.span)
        }))
    }

    fn spatial_pose_call(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(method) = builtins::SCENE_NODE_POSE_METHODS
            .iter()
            .find(|method| method.signature.name == name)
            .or_else(|| builtins::camera_viewport_method(name))
        else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let Some(target) = self.owners.get(owner) else {
            return Ok(None);
        };
        if target.callbacks.contains_key(name) || !self.has_spatial_pose(&target.kind) {
            return Ok(None);
        }
        if builtins::camera_viewport_method(name).is_some()
            && self.spatial_base(&target.kind) != Some(ItemKind::Camera3D)
        {
            return fail(call.span, format!("{name} requires a Camera3D"));
        }
        self.require_static_viewport(owner, call.span)?;
        if !(1..=2).contains(&call.arguments.len()) {
            return fail(
                call.span,
                format!("expected {}", method.signature.signature()),
            );
        }
        let args = call
            .arguments
            .iter()
            .map(|argument| expression_as(argument, self, current, method.ty.clone()))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("spatial_pose_query", method.ty.clone(), args, call.span)
        }))
    }

    fn scene_view_call(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        if self
            .owners
            .get(owner)
            .is_none_or(|element| element.kind != "SceneView3D" || element.instance)
        {
            return Ok(None);
        }
        let Some(method) = builtins::SCENE_VIEW_METHODS
            .iter()
            .find(|method| method.signature.name == name)
        else {
            return Ok(None);
        };
        self.require_static_viewport(owner, call.span)?;
        if call.arguments.len() != method.inputs.len() {
            return fail(
                call.span,
                format!("expected {}", method.signature.signature()),
            );
        }
        let args = call
            .arguments
            .iter()
            .zip(method.inputs)
            .map(|(argument, ty)| expression_as(argument, self, current, ty.clone()))
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: name.into(),
            ..ir::Expr::operation("scene_view_query", method.output.clone(), args, call.span)
        }))
    }

    fn builtin_call(&self, call: &ast::Call) -> Result<Option<&'static builtins::Function>> {
        let Some((namespace, member)) = call.callee.split_once('.') else {
            return Ok(None);
        };
        if self.owners.contains_key(namespace)
            || self.parameters.contains_key(namespace)
            || !builtins::NAMESPACES.contains(&namespace)
        {
            return Ok(None);
        }
        builtins::function(namespace, member)
            .map(Some)
            .ok_or_else(|| Diagnostic {
                span: call.span,
                message: format!("unknown built-in function `{}`", call.callee),
            })
    }

    fn log_call(
        &self,
        call: &ast::Call,
        current: &str,
        kind: FunctionKind,
    ) -> Result<ir::Statement> {
        let name = call.callee.as_str();
        let (level, message) = match (kind, call.arguments.as_slice()) {
            (FunctionKind::Log, [level, message]) => (
                expression_as(level, self, current, Type::LogLevel)?,
                message,
            ),
            (FunctionKind::LogAt(level), [message]) => {
                (ir::Expr::literal(Type::LogLevel, level, call.span), message)
            }
            (FunctionKind::Log, _) => {
                return fail(call.span, "Log.write expects a level and a message");
            }
            (FunctionKind::LogAt(_), _) => {
                return fail(call.span, format!("{name} expects one message"));
            }
            _ => {
                return fail(
                    call.span,
                    format!("{name} produces a value and must be used as an expression"),
                );
            }
        };
        if !self.effects_allowed {
            return fail(
                call.span,
                format!("{name} is not allowed in a pure callback"),
            );
        }
        Ok(ir::Statement::Log {
            level,
            message: expression_as(message, self, current, Type::String)?,
            span: call.span,
        })
    }

    fn dynamic_call(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, method)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let target = &self.owners[owner];
        if target.callbacks.contains_key(method)
            || !builtins::dynamic_component_methods(&target.kind)
                .iter()
                .any(|candidate| candidate.name == method)
        {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        let read = matches!(
            method,
            "get" | "is-mounted" | "status" | "object-at" | "item"
        );
        if !read && !self.effects_allowed {
            return fail(
                call.span,
                "dynamic component mutations require an effectful callback",
            );
        }
        let Some(definitions) = self.definitions else {
            return fail(call.span, "dynamic component definitions are unavailable");
        };
        let span = call.span;
        let descriptor;
        let mut values = Vec::new();
        let ty;
        let delegate = (target.kind == "Repeater3D")
            .then(|| scene_repeater_delegate(target.members))
            .flatten();
        let loader = target.kind == "Loader3D";
        let candidates = || {
            target.members.iter().filter_map(|member| match member {
                Member::Element(candidate) => Some(candidate.ty.as_str()),
                _ => None,
            })
        };
        if method == "item" {
            let component = match call.arguments.as_slice() {
                [] => {
                    let mut types = candidates();
                    let Some(component) = types.next() else {
                        return fail(
                            span,
                            "Loader3D item requires a declared component candidate",
                        );
                    };
                    if types.any(|other| other != component) {
                        return fail(
                            span,
                            "Loader3D item requires a component type when candidate types differ",
                        );
                    }
                    component
                }
                [component] => {
                    let component = dynamic_member_name(component)?;
                    candidates()
                        .find(|&candidate| candidate == component)
                        .ok_or_else(|| Diagnostic {
                            span,
                            message: format!("Loader3D does not declare a `{component}` candidate"),
                        })?
                }
                _ => return fail(span, "Loader3D item takes at most one component type name"),
            };
            descriptor = vec![method, component];
            ty = Type::Record(crate::dynamic::handle_type(component).into());
        } else if method == "object-at" {
            let Some(delegate) = delegate else {
                return fail(span, "invalid Repeater3D delegate");
            };
            let [index] = call.arguments.as_slice() else {
                return fail(span, "object-at expects one zero-based index");
            };
            values.push(expression_as(index, self, current, Type::Int)?);
            descriptor = vec![method, delegate];
            ty = Type::Record(crate::dynamic::handle_type(delegate).into());
        } else if method == "mount-url" {
            let [source] = call.arguments.as_slice() else {
                return fail(span, "mount-url expects a source URL");
            };
            values.push(expression_as(source, self, current, Type::String)?);
            descriptor = vec!["mount-url", "ExternalComponent"];
            ty = Type::Record("ExternalComponentHandle".into());
        } else if matches!(method, "mount" | "mount-async") {
            let [initial] = call.arguments.as_slice() else {
                return fail(span, "mount expects a component initializer");
            };
            let ExprKind::Record { name, fields, base } = &initial.kind else {
                return fail(initial.span, "mount expects a component initializer");
            };
            if let Some(base) = base {
                return fail(
                    base.span,
                    "component initializers do not support a record base",
                );
            }
            let Some(&component) = definitions.get(name.as_str()) else {
                return fail(initial.span, format!("unknown component `{name}`"));
            };
            if component.global
                || contains_element(
                    &component.base,
                    &component.members,
                    definitions,
                    &mut BTreeSet::new(),
                    |kind| is_window(kind) || kind == "SecondaryWindow",
                )
            {
                return fail(initial.span, "mount requires an embeddable component");
            }
            let mut fields_seen = BTreeSet::new();
            let mut names = vec![method, name.as_str()];
            for field in fields {
                let Some(prop) = component
                    .members
                    .iter()
                    .filter_map(as_property)
                    .find(|prop| {
                        prop.name == field.name
                            && matches!(prop.visibility.as_str(), "in" | "in-out")
                    })
                else {
                    return fail(
                        field.span,
                        format!("unknown component input `{}`", field.name),
                    );
                };
                if !fields_seen.insert(field.name.as_str()) {
                    return fail(
                        field.span,
                        format!("duplicate component input `{}`", field.name),
                    );
                }
                names.push(field.name.as_str());
                values.push(expression_as(&field.value, self, current, prop.ty.clone())?);
            }
            descriptor = names;
            ty = Type::Record(crate::dynamic::handle_type(name).into());
        } else {
            let Some((handle, rest)) = call.arguments.split_first() else {
                return fail(span, format!("{method} expects an instance handle"));
            };
            let handle = expression(handle, self, current)?;
            let Type::Record(handle_type) = &handle.ty else {
                return fail(handle.span, "expected a component handle");
            };
            let component = handle_type
                .strip_suffix("Handle")
                .and_then(|name| definitions.get(name))
                .copied();
            if component.is_none() && handle_type.as_ref() != "ExternalComponentHandle" {
                return fail(handle.span, "expected a component handle");
            }
            if let Some(delegate) = delegate
                && component.is_none_or(|component| component.name != delegate)
            {
                return fail(
                    handle.span,
                    format!("expected a {}Handle for this Repeater3D", delegate),
                );
            }
            if loader
                && component.is_none_or(|component| {
                    !candidates().any(|candidate| candidate == component.name)
                })
            {
                return fail(
                    handle.span,
                    "handle type is not a declared candidate of this Loader3D",
                );
            }
            values.push(handle);
            let mut names = vec![
                method,
                component.map_or("ExternalComponent", |c| c.name.as_str()),
            ];
            ty = match (method, rest) {
                ("remove" | "is-mounted", []) => Type::Bool,
                ("status", []) => Type::String,
                ("move", [index]) => {
                    values.push(expression_as(index, self, current, Type::Int)?);
                    Type::Bool
                }
                ("get" | "set", [member, value]) => {
                    let Some(component) = component else {
                        return fail(
                            span,
                            "external component properties are not statically typed",
                        );
                    };
                    let member = dynamic_member_name(member)?;
                    let Some(prop) =
                        component
                            .members
                            .iter()
                            .filter_map(as_property)
                            .find(|prop| {
                                prop.name == member
                                    && if method == "set" {
                                        matches!(prop.visibility.as_str(), "in" | "in-out")
                                    } else {
                                        prop.visibility != "private"
                                    }
                            })
                    else {
                        return fail(span, format!("unavailable component property `{member}`"));
                    };
                    names.push(prop.name.as_str());
                    values.push(expression_as(value, self, current, prop.ty.clone())?);
                    if method == "get" {
                        prop.ty.clone()
                    } else {
                        Type::Bool
                    }
                }
                ("call", [member, args @ ..]) => {
                    let Some(component) = component else {
                        return fail(
                            span,
                            "external component callbacks are not statically typed",
                        );
                    };
                    let member = dynamic_member_name(member)?;
                    let Some(callback) = component.members.iter().find_map(|item| match item {
                        Member::Callback(callback) if callback.name == member => Some(callback),
                        _ => None,
                    }) else {
                        return fail(span, format!("unknown component callback `{member}`"));
                    };
                    names.push(callback.name.as_str());
                    let args = if let Some(result) = &callback.return_type {
                        let Some((fallback, args)) = args.split_first() else {
                            return fail(span, "a callback with a return type requires a fallback");
                        };
                        names[0] = "call-value";
                        values.push(expression_as(fallback, self, current, result.clone())?);
                        args
                    } else {
                        args
                    };
                    if callback.alias.is_some() || args.len() != callback.parameters.len() {
                        return fail(span, "call expects the declared callback parameters");
                    }
                    for (arg, parameter) in args.iter().zip(&callback.parameters) {
                        values.push(expression_as(arg, self, current, parameter.ty.clone())?);
                    }
                    callback.return_type.clone().unwrap_or(Type::Bool)
                }
                _ => return fail(span, format!("invalid arguments to {method}")),
            };
            descriptor = names;
        }
        if loader {
            let (selected, ty) = self.property(owner, "self.__loader_selected", false, span)?;
            values.push(ir::Expr::read(selected, ty, span));
        }
        let value = descriptor.join(":");
        Ok(Some(ir::Expr {
            value,
            owner: Some(owner.into()),
            ..ir::Expr::operation(
                if read {
                    "dynamic_read"
                } else {
                    "dynamic_action"
                },
                ty,
                values,
                span,
            )
        }))
    }

    fn model_edit(
        &self,
        call: &ast::Call,
        current: &str,
        function: &builtins::Function,
        edit: builtins::ModelEditKind,
    ) -> Result<ir::Statement> {
        if !self.effects_allowed {
            return fail(
                call.span,
                format!("{} is not allowed in a pure callback", call.callee),
            );
        }
        if call.arguments.len() != function.parameters.len() {
            return fail(
                call.span,
                format!(
                    "{} expects {} arguments, found {}",
                    call.callee,
                    function.parameters.len(),
                    call.arguments.len(),
                ),
            );
        }
        let Some((source, values)) = call.arguments.split_first() else {
            return fail(call.span, "model edit requires a writable model property");
        };
        let ExprKind::Reference(reference) = &source.kind else {
            return fail(source.span, "model edit requires a writable model property");
        };
        if self.parameters.contains_key(reference.as_str()) {
            return fail(source.span, "model edit requires a writable model property");
        }
        let (target, ty) = self.property(current, reference, true, source.span)?;
        let Some(row) = ty.list_item().filter(|_| ty != Type::TouchPoints) else {
            return fail(
                source.span,
                "model edit requires an int, string, or record list",
            );
        };
        use builtins::ModelEditKind::*;
        let types = match edit {
            Append => vec![row],
            Insert | Set => vec![Type::Int, row],
            Remove => vec![Type::Int],
            Move => vec![Type::Int, Type::Int],
            Clear => Vec::new(),
        };
        let arguments = values
            .iter()
            .zip(types)
            .map(|(expr, ty)| expression_as(expr, self, current, ty))
            .collect::<Result<_>>()?;
        Ok(ir::Statement::ModelEdit {
            method: edit.name().into(),
            model: ir::Expr::read(target, ty, source.span),
            arguments,
            span: call.span,
        })
    }

    fn effect_call(&self, call: &ast::Call, current: &str) -> Result<ir::Statement> {
        if let Some(evaluate) = self.dynamic_call(call, current)? {
            return Ok(ir::Statement::Evaluate { evaluate });
        }
        if let Some(function) = self.builtin_call(call)? {
            return match function.kind {
                FunctionKind::ModelEdit(edit) => self.model_edit(call, current, function, edit),
                FunctionKind::Physics(kind) if kind.writes() => Ok(ir::Statement::Evaluate {
                    evaluate: physics_call(call, self, current, function, kind)?,
                }),
                _ => self.log_call(call, current, function.kind),
            };
        }
        if let Some((receiver, method)) = call.callee.rsplit_once('.') {
            let owner = self.receiver(current, receiver).unwrap_or(receiver);
            if matches!(
                method,
                "select-source-index" | "select-source-cell" | "select-key" | "select-keys"
            ) && let Some(target) = self.owners.get(owner)
                && !target.instance
                && !target.callbacks.contains_key(method)
            {
                if !viewport_kind(&target.kind) || content_viewport(&target.kind) {
                    return fail(call.span, format!("{method}() requires a virtual view"));
                }
                if matches!(method, "select-key" | "select-keys")
                    && target.kind != "TreeView"
                    && !keyed_row_view(&target.kind, target.members)
                {
                    return fail(
                        call.span,
                        format!("{method}() requires a TreeView or a view with row-key-field"),
                    );
                }
                let batch = method == "select-keys";
                let cell = method == "select-source-cell";
                if cell && !table_view(&target.kind) {
                    return fail(call.span, "select-source-cell() requires a table");
                }
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "source selection is not allowed in a pure callback",
                    );
                }
                self.require_static_viewport(owner, call.span)?;
                let arity = if cell { 2 } else { 1 };
                if call.arguments.len() != arity {
                    return fail(call.span, format!("{method}() expects {arity} arguments"));
                }
                let args = call
                    .arguments
                    .iter()
                    .map(|argument| {
                        expression_as(
                            argument,
                            self,
                            current,
                            if batch { Type::IntList } else { Type::Int },
                        )
                    })
                    .collect::<Result<Vec<_>>>()?;
                return Ok(ir::Statement::SourceSelection(ir::SourceSelection {
                    source_view: owner.into(),
                    method: method.into(),
                    args,
                    span: call.span,
                }));
            }
            if matches!(
                method,
                "select-cell"
                    | "set-current-cell"
                    | "toggle-cell"
                    | "select-row"
                    | "toggle-row"
                    | "select-column"
                    | "select-range"
                    | "select-all"
                    | "clear-selection"
            ) && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && (table_view(&target.kind) && method != "toggle-row"
                        || row_selection_view(&target.kind)
                            && matches!(
                                method,
                                "select-row" | "toggle-row" | "select-all" | "clear-selection"
                            ))
                    && !target.callbacks.contains_key(method)
            }) {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "selection commands are not allowed in a pure callback",
                    );
                }
                self.require_static_viewport(owner, call.span)?;
                let arity = match method {
                    "select-all" | "clear-selection" => 0,
                    "select-cell" | "set-current-cell" | "toggle-cell" => 2,
                    "select-range" => 4,
                    _ => 1,
                };
                if call.arguments.len() != arity {
                    return fail(call.span, format!("{method}() expects {arity} arguments"));
                }
                let args = call
                    .arguments
                    .iter()
                    .map(|argument| expression_as(argument, self, current, Type::Int))
                    .collect::<Result<Vec<_>>>()?;
                return Ok(ir::Statement::TableSelectionCommand(
                    ir::TableSelectionCommand {
                        selection_owner: owner.into(),
                        method: method.into(),
                        args,
                        span: call.span,
                    },
                ));
            }
            if matches!(method, "sort-by" | "clear-sort")
                && self.owners.get(owner).is_some_and(|target| {
                    !target.instance
                        && table_view(&target.kind)
                        && !target.callbacks.contains_key(method)
                })
            {
                if !self.effects_allowed {
                    return fail(call.span, "table sorting is not allowed in a pure callback");
                }
                self.require_static_viewport(owner, call.span)?;
                let types: &[Type] = if method == "sort-by" {
                    &[Type::Int, Type::Bool]
                } else {
                    &[]
                };
                if call.arguments.len() != types.len() {
                    return fail(
                        call.span,
                        format!("{method}() expects {} arguments", types.len()),
                    );
                }
                let args = call
                    .arguments
                    .iter()
                    .zip(types)
                    .map(|(argument, ty)| expression_as(argument, self, current, ty.clone()))
                    .collect::<Result<Vec<_>>>()?;
                return Ok(ir::Statement::TableSortCommand(ir::TableSortCommand {
                    sort_owner: owner.into(),
                    method: method.into(),
                    args,
                    span: call.span,
                }));
            }
            if matches!(method, "undo" | "redo")
                && self.owners.get(owner).is_some_and(|target| {
                    !target.instance
                        && table_view(&target.kind)
                        && !target.callbacks.contains_key(method)
                })
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "table history commands are not allowed in a pure callback",
                    );
                }
                self.require_static_viewport(owner, call.span)?;
                if !call.arguments.is_empty() {
                    return fail(call.span, format!("{method}() takes no arguments"));
                }
                return Ok(ir::Statement::TableHistoryCommand {
                    history_owner: owner.into(),
                    redo: method == "redo",
                    span: call.span,
                });
            }
            if method == "restore-state"
                && self.owners.get(owner).is_some_and(|target| {
                    !target.instance
                        && target.kind == "SplitView"
                        && !target.callbacks.contains_key(method)
                })
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "restoring split state is not allowed in a pure callback",
                    );
                }
                self.require_static_viewport(owner, call.span)?;
                let [state] = call.arguments.as_slice() else {
                    return fail(call.span, "restore-state() takes one string argument");
                };
                return Ok(ir::Statement::RestoreSplit(ir::RestoreSplit {
                    split_owner: owner.into(),
                    state: expression_as(state, self, current, Type::String)?,
                    span: call.span,
                }));
            }
            if matches!(
                method,
                "expand"
                    | "collapse"
                    | "toggle-expanded"
                    | "expand-recursively"
                    | "collapse-recursively"
                    | "expand-to"
            ) && self.owners.get(owner).is_some_and(|target| {
                !target.instance
                    && target.kind == "TreeView"
                    && !target.callbacks.contains_key(method)
            }) {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "tree commands are not allowed in a pure callback",
                    );
                }
                self.require_static_viewport(owner, call.span)?;
                let arity = match method {
                    "expand-recursively" => 0..=2,
                    "collapse-recursively" => 0..=1,
                    _ => 1..=1,
                };
                if !arity.contains(&call.arguments.len()) {
                    return fail(
                        call.span,
                        format!("incorrect number of arguments for tree command `{method}`"),
                    );
                }
                let mut args = call
                    .arguments
                    .iter()
                    .map(|argument| expression_as(argument, self, current, Type::Int))
                    .collect::<Result<Vec<_>>>()?;
                let operands = if method == "expand-recursively" { 2 } else { 1 };
                args.resize_with(operands, || ir::Expr::literal(Type::Int, "-1", call.span));
                return Ok(ir::Statement::TreeCommand(ir::TreeCommand {
                    tree_owner: owner.into(),
                    method: method.into(),
                    args,
                    span: call.span,
                }));
            }
            if method == "set-check-state"
                && let Some(group) = self
                    .owners
                    .get(owner)
                    .filter(|group| group.kind == "ButtonGroup")
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "group commands are not allowed in a pure callback",
                    );
                }
                if !non_exclusive_group(group.members) {
                    return fail(
                        call.span,
                        "set-check-state() requires a non-exclusive ButtonGroup",
                    );
                }
                let [value] = call.arguments.as_slice() else {
                    return fail(call.span, "set-check-state() takes one CheckState argument");
                };
                return Ok(ir::Statement::CheckGroupCommand(ir::CheckGroupCommand {
                    check_group: owner.into(),
                    state: expression_as(value, self, current, Type::CheckState)?,
                    span: call.span,
                }));
            }
            if method == builtins::MOVE_NAVIGATION_ITEM.name
                && self.owners.get(owner).is_some_and(|target| {
                    !target.instance
                        && builtins::navigation_move_event(&target.kind).is_some()
                        && !target.callbacks.contains_key(method)
                })
            {
                if !self.effects_allowed {
                    return fail(call.span, "move-item() is not allowed in a pure callback");
                }
                let [from, to] = call.arguments.as_slice() else {
                    return fail(call.span, "move-item() takes two int arguments");
                };
                self.require_static_viewport(owner, call.span)?;
                self.require_writable_navigation_model(owner, call.span, "move-item()")?;
                return Ok(ir::Statement::MoveNavigationItem {
                    owner: owner.into(),
                    positions: [
                        expression_as(from, self, current, Type::Int)?,
                        expression_as(to, self, current, Type::Int)?,
                    ],
                    span: call.span,
                });
            }
            if matches!(method, "move-column" | "move-row" | "set-row-height")
                && let Some(target) = self.owners.get(owner)
                && !target.instance
                && table_view(&target.kind)
                && !target.callbacks.contains_key(method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        format!("{method}() is not allowed in a pure callback"),
                    );
                }
                let [first, second] = call.arguments.as_slice() else {
                    return fail(call.span, format!("{method}() takes two arguments"));
                };
                self.require_static_viewport(owner, call.span)?;
                let setting_height = method == "set-row-height";
                let values = [
                    expression_as(first, self, current, Type::Int)?,
                    expression_as(
                        second,
                        self,
                        current,
                        if setting_height {
                            Type::Length
                        } else {
                            Type::Int
                        },
                    )?,
                ];
                if setting_height {
                    return Ok(ir::Statement::SetRowHeight(ir::SetRowHeight {
                        row_height_owner: owner.into(),
                        arguments: values,
                        span: call.span,
                    }));
                }
                let move_item = ir::MoveTableItem {
                    table_owner: owner.into(),
                    positions: values,
                    span: call.span,
                };
                return Ok(if method == "move-row" {
                    ir::Statement::MoveRow(move_item)
                } else {
                    ir::Statement::MoveColumn(move_item)
                });
            }
            if matches!(method, "cancel-flick" | "return-to-bounds")
                && self.owners.get(owner).is_some_and(|target| {
                    !target.instance
                        && target.kind == "Flickable"
                        && !target.callbacks.contains_key(method)
                })
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        format!("{method}() is not allowed in a pure callback"),
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(call.span, format!("{method}() takes no arguments"));
                }
                self.require_static_viewport(owner, call.span)?;
                return Ok(if method == "cancel-flick" {
                    ir::Statement::CancelFlick {
                        flick_viewport: owner.into(),
                        span: call.span,
                    }
                } else {
                    ir::Statement::ReturnToBounds {
                        bounds_viewport: owner.into(),
                        span: call.span,
                    }
                });
            }
            if let Some(signature) = [
                &builtins::SCENE_TOUCH_METHOD,
                &builtins::SCENE_HIT_TOUCH_METHOD,
            ]
            .into_iter()
            .find(|signature| method == signature.name)
                && self.owners.get(owner).is_some_and(|target| {
                    !target.instance
                        && target.kind == "SceneView3D"
                        && !target.callbacks.contains_key(method)
                })
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        format!("{method}() is not allowed in a pure callback"),
                    );
                }
                self.require_static_viewport(owner, call.span)?;
                let input = match (
                    method == builtins::SCENE_HIT_TOUCH_METHOD.name,
                    call.arguments.as_slice(),
                ) {
                    (true, [hit, id, pressed]) => ir::SceneTouchInput::Hit([
                        expression_as(hit, self, current, Type::Hit3D)?,
                        expression_as(id, self, current, Type::Int)?,
                        expression_as(pressed, self, current, Type::Bool)?,
                    ]),
                    (false, [source, position, id, pressed]) => ir::SceneTouchInput::Named([
                        expression_as(source, self, current, Type::String)?,
                        expression_as(position, self, current, Type::Point2D)?,
                        expression_as(id, self, current, Type::Int)?,
                        expression_as(pressed, self, current, Type::Bool)?,
                    ]),
                    _ => return fail(call.span, format!("expected {}", signature.signature())),
                };
                return Ok(ir::Statement::SceneTouch(ir::SceneTouch {
                    owner: owner.into(),
                    input,
                    span: call.span,
                }));
            }
            if method == builtins::POSITION_CHILD_METHOD.name
                && let Some(view) = self.owners.get(owner)
                && !view.instance
                && content_viewport(&view.kind)
                && !view.callbacks.contains_key(method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "scroll commands are not allowed in a pure callback",
                    );
                }
                let [target, horizontal, vertical] = call.arguments.as_slice() else {
                    return fail(call.span, "position-view-at-child() takes 3 arguments");
                };
                let ExprKind::Reference(name) = &target.kind else {
                    return fail(
                        target.span,
                        "position-view-at-child() requires a named descendant",
                    );
                };
                let Some(child) = self
                    .receiver(current, name)
                    .filter(|child| *child != owner && self.owners.contains_key(*child))
                else {
                    return fail(
                        target.span,
                        "position-view-at-child() requires a named descendant",
                    );
                };
                self.require_static_viewport(child, target.span)?;
                let mut parent = child;
                while parent != owner {
                    let element = &self.owners[parent];
                    if !visual_state_target(&element.kind)
                        || !control_part_parents(&element.kind).is_empty()
                        || matches!(
                            element.kind.as_str(),
                            "PopupWindow" | "Dialog" | "Drawer" | "Menu" | "Tooltip" | "Shortcut"
                        )
                    {
                        return fail(
                            target.span,
                            "position-view-at-child() requires a descendant in the viewport content",
                        );
                    }
                    let Some(ancestor) = element.parent.as_deref() else {
                        return fail(
                            target.span,
                            "position-view-at-child() requires a descendant in the viewport content",
                        );
                    };
                    parent = ancestor;
                }
                if name != "self" {
                    self.reference(target.span, name, 0, self.owners[child].span, name);
                }
                return Ok(ir::Statement::PositionChild(ir::PositionChild {
                    child_viewport: owner.into(),
                    child: child.into(),
                    alignments: [
                        expression_as(horizontal, self, current, Type::ScrollAlignment)?,
                        expression_as(vertical, self, current, Type::ScrollAlignment)?,
                    ],
                    span: call.span,
                }));
            }
            if let Some(target) = self.owners.get(owner)
                && !target.instance
                && !target.callbacks.contains_key(method)
                && builtins::scroll_bar_methods(&target.kind)
                    .iter()
                    .any(|entry| entry.name == method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "scroll commands are not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(call.span, format!("{method}() takes no arguments"));
                }
                self.require_static_viewport(owner, call.span)?;
                return Ok(ir::Statement::ScrollCommand(ir::ScrollCommand {
                    viewport: owner.into(),
                    method: method.into(),
                    args: Vec::new(),
                    span: call.span,
                }));
            }
            if matches!(
                method,
                "scroll-to"
                    | "scroll-by"
                    | "position-view-at-index"
                    | "position-view-at-source-index"
                    | "position-view-at-key"
                    | "position-view-at-row"
                    | "position-view-at-column"
                    | "position-view-at-cell"
                    | "position-view-at-source-cell"
            ) && let Some(target) = self.owners.get(owner)
                && !target.instance
                && viewport_kind(&target.kind)
                && !target.callbacks.contains_key(method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "scroll commands are not allowed in a pure callback",
                    );
                }
                if method == "position-view-at-key" && !keyed_row_view(&target.kind, target.members)
                {
                    return fail(call.span, "position-view-at-key() requires row-key-field");
                }
                let cell = matches!(
                    method,
                    "position-view-at-cell" | "position-view-at-source-cell"
                );
                let arity = if cell { 4 } else { 2 };
                if call.arguments.len() != arity {
                    return fail(call.span, format!("{method}() takes {arity} arguments"));
                }
                if matches!(
                    method,
                    "position-view-at-index" | "position-view-at-source-index"
                ) && content_viewport(&target.kind)
                {
                    return fail(
                        call.span,
                        format!("{method}() requires a list, grid, tree, or table"),
                    );
                }
                if matches!(
                    method,
                    "position-view-at-row"
                        | "position-view-at-column"
                        | "position-view-at-cell"
                        | "position-view-at-source-cell"
                ) && !matches!(target.kind.as_str(), "TableView" | "StandardTableView")
                {
                    return fail(call.span, format!("{method}() requires a table"));
                }
                self.require_static_viewport(owner, call.span)?;
                let types: &[Type] = if matches!(method, "scroll-to" | "scroll-by") {
                    &[Type::Length, Type::Length]
                } else if cell {
                    &[
                        Type::Int,
                        Type::Int,
                        Type::ScrollAlignment,
                        Type::ScrollAlignment,
                    ]
                } else {
                    &[Type::Int, Type::ScrollAlignment]
                };
                let args = call
                    .arguments
                    .iter()
                    .zip(types)
                    .map(|(arg, ty)| expression_as(arg, self, current, ty.clone()))
                    .collect::<Result<Vec<_>>>()?;
                return Ok(ir::Statement::ScrollCommand(ir::ScrollCommand {
                    viewport: owner.into(),
                    method: method.into(),
                    args,
                    span: call.span,
                }));
            }
            if let Some(target) = self.owners.get(owner)
                && !target.instance
                && !target.callbacks.contains_key(method)
                && (builtins::text_editor_methods(&target.kind)
                    .iter()
                    .any(|editor_method| editor_method.name == method)
                    || table_view(&target.kind) && matches!(method, "edit-cell" | "cancel-edit"))
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "text commands are not allowed in a pure callback",
                    );
                }
                let types: &[Type] = match method {
                    "set-selection-offsets" | "edit-cell" | "remove-text" => {
                        &[Type::Int, Type::Int]
                    }
                    "replace-text" => &[Type::Int, Type::Int, Type::String],
                    "insert-text" => &[Type::Int, Type::String],
                    "append-text" => &[Type::String],
                    _ => &[],
                };
                let arity = types.len();
                if call.arguments.len() != arity {
                    return fail(call.span, format!("{method}() expects {arity} arguments"));
                }
                let mut current_target = Some(owner);
                while let Some(key) = current_target {
                    let element = &self.owners[key];
                    if element.repeated {
                        return fail(
                            call.span,
                            "text commands require a statically addressed editor",
                        );
                    }
                    current_target = element.parent.as_deref();
                }
                let args = call
                    .arguments
                    .iter()
                    .zip(types)
                    .map(|(arg, ty)| expression_as(arg, self, current, ty.clone()))
                    .collect::<Result<Vec<_>>>()?;
                return Ok(ir::Statement::TextCommand(ir::TextCommand {
                    owner: owner.into(),
                    method: method.into(),
                    args,
                    span: call.span,
                }));
            }
            if method == "cancel"
                && self.owners.get(owner).is_some_and(|target| {
                    !target.instance
                        && target.kind == "SwipeGestureHandler"
                        && !target.callbacks.contains_key(method)
                })
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "swipe cancellation is not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(call.span, "cancel() takes no arguments");
                }
                let mut ancestor = Some(owner);
                while let Some(key) = ancestor {
                    let element = &self.owners[key];
                    if element.repeated {
                        return fail(
                            call.span,
                            "cancel() requires a statically addressed swipe handler",
                        );
                    }
                    ancestor = element.parent.as_deref();
                }
                return Ok(ir::Statement::SwipeCancel {
                    swipe_owner: owner.into(),
                    span: call.span,
                });
            }
            if matches!(method, "click" | "animate-click" | "toggle")
                && let Some(target) = self.owners.get(owner)
                && !target.instance
                && builtins::push_button(&target.kind)
                && !target.callbacks.contains_key(method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "button activation is not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(call.span, format!("{method}() takes no arguments"));
                }
                if method == "toggle" {
                    self.require_control_row_scope(current, owner, call.span)?;
                    return Ok(ir::Statement::ButtonToggle {
                        toggle_button_owner: owner.into(),
                        span: call.span,
                    });
                }
                if self.containing_repeat(owner).is_some() {
                    return fail(
                        call.span,
                        format!("{method}() requires a statically addressed button"),
                    );
                }
                return Ok(ir::Statement::ButtonClick(ir::ButtonClick {
                    button_owner: owner.into(),
                    animated: method == "animate-click",
                    span: call.span,
                }));
            }
            if matches!(
                method,
                "focus" | "clear-focus" | "open-popup" | "close-popup"
            ) && let Some(target) = self.owners.get(owner)
                && !target.instance
                && focus_target_kind(&target.kind)
                && (matches!(method, "focus" | "clear-focus") || target.kind == "ComboBox")
                && !target.callbacks.contains_key(method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "focus commands are not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(call.span, format!("{method}() takes no arguments"));
                }
                let mut element = target;
                loop {
                    if element.repeated {
                        return fail(
                            call.span,
                            "focus commands require a statically addressed element",
                        );
                    }
                    let Some(parent) = &element.parent else {
                        break;
                    };
                    element = &self.owners[parent];
                }
                return Ok(ir::Statement::FocusCommand(ir::FocusCommand {
                    focus_owner: owner.into(),
                    action: if method == "clear-focus" {
                        "clear"
                    } else {
                        method
                    }
                    .into(),
                    span: call.span,
                }));
            }
            if matches!(method, "show" | "hide" | "close")
                && self
                    .owners
                    .get(owner)
                    .is_some_and(|target| target.kind == "SecondaryWindow")
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "secondary window commands are not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(
                        call.span,
                        format!("SecondaryWindow.{method}() takes no arguments"),
                    );
                }
                return Ok(ir::Statement::SecondaryWindowCommand(
                    ir::SecondaryWindowCommand {
                        secondary_window: owner.into(),
                        command: method.into(),
                        span: call.span,
                    },
                ));
            }
            if owner == "root"
                && method == "close"
                && is_window(&self.owners["root"].kind)
                && !self.owners["root"].callbacks.contains_key("close")
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "Window.close() is not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(call.span, "Window.close() takes no arguments");
                }
                return Ok(ir::Statement::WindowClose {
                    window_close: call.span,
                });
            }
            if owner == "root"
                && is_window(&self.owners["root"].kind)
                && matches!(
                    method,
                    "minimize"
                        | "maximize"
                        | "restore"
                        | "toggle-maximized"
                        | "set-full-screen"
                        | "toggle-full-screen"
                )
                && !self.owners["root"].callbacks.contains_key(method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "window commands are not allowed in a pure callback",
                    );
                }
                let argument = match (method, call.arguments.as_slice()) {
                    ("set-full-screen", [enabled]) => {
                        Some(expression_as(enabled, self, current, Type::Bool)?)
                    }
                    ("set-full-screen", _) => {
                        return fail(call.span, "set-full-screen() takes one bool argument");
                    }
                    (_, []) => None,
                    _ => return fail(call.span, format!("{method}() takes no arguments")),
                };
                return Ok(ir::Statement::WindowCommand(ir::WindowCommand {
                    window_command: method.into(),
                    argument,
                    span: call.span,
                }));
            }
            if method == "open"
                && let Some(target) = self
                    .owners
                    .get(owner)
                    .filter(|target| native_dialog(&target.kind))
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        format!("{}.open() is not allowed in a pure callback", target.kind),
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(
                        call.span,
                        format!("{}.open() takes no arguments", target.kind),
                    );
                }
                return Ok(ir::Statement::NativeDialogOpen(ir::NativeDialogOpen {
                    dialog: owner.into(),
                    span: call.span,
                }));
            }
            if self
                .owners
                .get(owner)
                .is_some_and(|target| target.kind == "PopupWindow")
                && matches!(method, "show" | "close")
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "popup commands are not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(
                        call.span,
                        format!("popup command `{method}` takes no arguments"),
                    );
                }
                return Ok(ir::Statement::Popup(ir::PopupEffect {
                    owner: owner.into(),
                    open: method == "show",
                    span: call.span,
                }));
            }
            if let Some(target) = self.owners.get(owner)
                && builtins::media_methods(&target.kind)
                    .iter()
                    .any(|command| command.name == method)
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        format!("{} commands require an impure callback", target.kind),
                    );
                }
                let position = match (method, call.arguments.as_slice()) {
                    ("seek", [position]) => {
                        Some(expression_as(position, self, current, Type::Float)?)
                    }
                    ("seek", _) => return fail(call.span, "seek() takes one position in seconds"),
                    (_, []) => None,
                    _ => return fail(call.span, format!("{method}() takes no arguments")),
                };
                return Ok(ir::Statement::Media(ir::MediaEffect {
                    owner: owner.into(),
                    method: method.into(),
                    position,
                    span: call.span,
                }));
            }
            if self.owners.get(owner).is_some_and(|target| {
                matches!(
                    target.kind.as_str(),
                    "Timer" | "FrameAnimation" | "GameClock"
                )
            }) && matches!(method, "start" | "stop" | "restart")
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "timer commands are not allowed in a pure callback",
                    );
                }
                if !call.arguments.is_empty() {
                    return fail(
                        call.span,
                        format!("timer command `{method}` takes no arguments"),
                    );
                }
                return Ok(ir::Statement::Timer(ir::TimerEffect {
                    owner: owner.into(),
                    command: method.into(),
                    span: call.span,
                }));
            }
            if self
                .owners
                .get(owner)
                .is_some_and(|target| target.kind == "StackView")
                && matches!(
                    method,
                    "push" | "pop" | "replace" | "pop-to" | "reset" | "push-pages" | "reset-to"
                )
            {
                if !self.effects_allowed {
                    return fail(
                        call.span,
                        "stack navigation is not allowed in a pure callback",
                    );
                }
                let expected = usize::from(method != "pop");
                if call.arguments.len() != expected {
                    return fail(
                        call.span,
                        format!("stack navigation `{method}` expects {expected} arguments"),
                    );
                }
                let path = matches!(method, "push-pages" | "reset-to");
                let page = call
                    .arguments
                    .first()
                    .map(|page| {
                        expression_as(
                            page,
                            self,
                            current,
                            if path { Type::StringList } else { Type::String },
                        )
                    })
                    .transpose()?;
                if let Some(page) = &page {
                    if path {
                        self.check_stack_path(owner, page)?;
                    } else {
                        self.check_stack_route(owner, page)?;
                    }
                }
                return Ok(ir::Statement::Navigate(ir::Navigation {
                    owner: owner.into(),
                    method: method.into(),
                    page,
                    span: call.span,
                }));
            }
        }
        Ok(ir::Statement::Invoke(self.call(call, current)?.0))
    }
}

fn as_property(member: &Member) -> Option<&ast::Property> {
    match member {
        Member::Property(p) => Some(p),
        _ => None,
    }
}

pub fn control_alias_type(kind: &str, name: &str) -> Option<Type> {
    let kind = delegate_base(kind).unwrap_or(kind);
    Some(match (kind, name) {
        (kind, "text") if text_input(kind) => Type::String,
        ("Switch" | "CheckBox", "checked") => Type::Bool,
        _ => return numeric_control_property(kind, name),
    })
}

fn alias_initializer(p: &ast::Property, scope: &Scope<'_>, owner: &str) -> Result<ir::Expr> {
    let Some(ast::Expr {
        kind: ExprKind::Reference(reference),
        span,
    }) = &p.value
    else {
        return fail(p.span, "property alias requires a property reference");
    };
    let (target, name) =
        scope.member_owner(owner, reference, "property", *span, |scope, name| {
            scope.properties.contains_key(name)
        })?;
    if target.starts_with("__global_") {
        return fail(
            *span,
            "use a binding or an assignment to access a global property",
        );
    }
    for start in [owner, target] {
        let mut current = Some(start);
        while let Some(key) = current {
            let element = &scope.owners[key];
            if element.repeated {
                return fail(
                    *span,
                    "property aliases require statically addressed endpoints",
                );
            }
            current = element.parent.as_deref();
        }
    }
    let element = &scope.owners[target];
    let tristate = element.kind == "CheckBox" && element.members.iter().any(|member| {
        matches!(member, Member::Binding(binding) if matches!(binding.name.as_str(), "check-state" | "tristate"))
    });
    let value = if let Some(ty) =
        control_alias_type(&element.kind, name).filter(|_| !element.instance && !tristate)
    {
        if named_binding(element.members, name).is_some_and(|b| !b.two_way && !b.initial) {
            return fail(*span, format!("property `{reference}` is read-only"));
        }
        ir::Expr {
            op: "control_read".into(),
            owner: Some(target.into()),
            value: name.into(),
            ty,
            args: vec![],
            span: *span,
        }
    } else {
        let (target, ty) = scope.property(owner, reference, true, *span)?;
        ir::Expr::read(target, ty, *span)
    };
    if value.ty != p.ty {
        return fail(
            *span,
            format!(
                "property alias type mismatch: expected {}, found {}",
                p.ty.name(),
                value.ty.name()
            ),
        );
    }
    Ok(value)
}

fn property(p: &ast::Property, scope: &Scope<'_>, owner: &str) -> Result<ir::Property> {
    if p.visibility == "in-out" && p.mode == ast::PropertyMode::Formula {
        return fail(
            p.span,
            format!(
                "in-out property `{}` has a read-only formula; use `out ... <- expression` for a formula or `in-out ... : expression` for writable storage",
                p.name
            ),
        );
    }
    let caller = scope.for_caller(owner, &p.name);
    let scope = caller.as_ref().unwrap_or(scope);
    let init = match &p.value {
        _ if p.two_way => alias_initializer(p, scope, owner)?,
        Some(e) => expression_as(e, scope, owner, p.ty.clone())?,
        None => default(p.ty.clone(), p.span),
    };
    Ok(ir::Property {
        mode: p.mode,
        name: p.name.clone(),
        ty: p.ty.clone(),
        visibility: p.visibility.clone(),
        init,
        alias: p.two_way,
        composed_body: scope.caller_lexical_scope(owner) != 0,
        span: p.span,
    })
}

fn lower_callable(
    info: &ResolvedCallback,
    handler: Option<&ast::Handler>,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<ir::Callback> {
    let definition = &info.signature;
    if let Some(handler) = handler
        && handler.parameters.len() != definition.parameters.len()
    {
        return fail(
            handler.span,
            format!(
                "callback `{}` expects {} parameters",
                definition.name,
                definition.parameters.len()
            ),
        );
    }
    let span = handler.map_or(definition.span, |handler| handler.span);
    let mut names = BTreeSet::new();
    let parameters = definition
        .parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let name = handler.map_or(parameter.name.as_str(), |handler| {
                handler.parameters[index].as_str()
            });
            let name = if name.is_empty() {
                format!("__xr_arg_{index}")
            } else {
                check_name(name, span)?;
                if !names.insert(rust_name(name)) {
                    return fail(span, format!("duplicate handler parameter `{name}`"));
                }
                name.into()
            };
            Ok(ast::Parameter {
                name,
                ty: parameter.ty.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut callback = ir::Callback {
        name: definition.name.clone(),
        parameters,
        span: definition.span,
        pure: definition.pure,
        body: vec![],
        result: definition.return_type.clone().map(|ty| {
            if info.builtin
                && matches!(
                    definition.name.as_str(),
                    "close-requested" | "leave-requested"
                )
            {
                ir::Expr::literal(Type::Bool, "true", span)
            } else {
                default(ty, span)
            }
        }),
        alias: info.target.clone(),
        has_handler: handler.is_some(),
        composed_body: false,
    };
    if let Some(handler) = handler {
        if !info.builtin {
            scope.reference(
                handler.span,
                &handler.name,
                0,
                definition.span,
                &definition.name,
            );
        }
        let mut handler_scope = scope
            .for_caller(owner, &handler.name)
            .unwrap_or_else(|| scope.clone());
        callback.composed_body = handler_scope.caller_lexical_scope(owner) != 0;
        handler_scope.effects_allowed = !callback.pure;
        handler_scope.record_handler_parameters(handler);
        handler_scope.parameters.extend(
            callback
                .parameters
                .iter()
                .map(|parameter| (parameter.name.clone(), parameter.ty.clone())),
        );
        callback.body = statement_block(&handler.statements, &mut handler_scope, owner)?;
        callback.result = match (definition.return_type.clone(), &handler.result) {
            (Some(ty), Some(value)) => Some(expression_as(value, &handler_scope, owner, ty)?),
            (Some(ty), None) => return fail(span, format!("callback must return {}", ty.name())),
            (None, Some(value)) => {
                callback
                    .body
                    .push(discarded_call(value, &handler_scope, owner)?);
                None
            }
            (None, None) => None,
        };
    }
    Ok(callback)
}

fn lower_local_callbacks<'a>(
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
    lowered: &mut Vec<LoweredMember<'a>>,
) -> Result<()> {
    for info in scope.local_callbacks(owner) {
        let mut handlers = members.iter().filter_map(|member| match member {
            Member::Handler(handler) if handler.name == info.signature.name => Some(handler),
            _ => None,
        });
        let handler = handlers.next();
        if let Some(duplicate) = handlers.next() {
            return fail(
                duplicate.span,
                format!("duplicate handler `{}`", duplicate.name),
            );
        }
        lowered.push(LoweredMember::Callback(lower_callable(
            info, handler, scope, owner,
        )?));
    }
    Ok(())
}

fn event_relay(info: &ResolvedCallback, owner: &str) -> Result<ir::Callback> {
    let mut callback = lower_callable(info, None, &Scope::default(), owner)?;
    let args = callback
        .parameters
        .iter()
        .map(|p| ir::Expr {
            op: "param".into(),
            value: p.name.clone(),
            ty: p.ty.clone(),
            owner: None,
            args: vec![],
            span: callback.span,
        })
        .collect::<Vec<_>>();
    if let Some(result) = &mut callback.result {
        *result = ir::Expr {
            op: "call".into(),
            value: callback.name.clone(),
            ty: result.ty.clone(),
            owner: Some(owner.into()),
            args,
            span: callback.span,
        };
    } else {
        callback.body.push(ir::Statement::Invoke(ir::CallbackCall {
            owner: owner.into(),
            name: callback.name.clone(),
            args,
            span: callback.span,
        }));
    }
    Ok(callback)
}

fn custom_clipboard_paste(
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
) -> Result<Option<ir::ClipboardPaste>> {
    let target = members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == "clipboard-target" => Some(binding),
        _ => None,
    });
    let handler = members.iter().find_map(|member| match member {
        Member::Handler(handler) if handler.name == "clipboard-paste" => Some(handler),
        _ => None,
    });
    let (target, handler) = match (target, handler) {
        (None, None) => return Ok(None),
        (Some(target), Some(handler)) => (target, handler),
        (Some(target), None) => {
            return fail(
                target.span,
                "clipboard-target requires a clipboard-paste handler",
            );
        }
        (None, Some(handler)) => {
            return fail(handler.span, "clipboard-paste requires clipboard-target");
        }
    };
    let ExprKind::Literal {
        value,
        ty: Type::String,
    } = &target.value.kind
    else {
        return fail(
            target.span,
            "clipboard-target requires a constant property name",
        );
    };
    if target.two_way {
        return fail(
            target.span,
            "clipboard-target requires a constant property name",
        );
    }
    let name: String = serde_json::from_str(value).map_err(|error| Diagnostic {
        span: target.span,
        message: error.to_string(),
    })?;
    let Some(row) = &scope.repeat_source else {
        return fail(
            target.span,
            "clipboard-target requires a repeated table row",
        );
    };
    let declaration = scope.owners[owner].properties.get(name.as_str());
    let linked = members.iter().any(|member| {
        matches!(member, Member::Binding(binding)
        if binding.name == name && binding.two_way
        && matches!(&binding.value.kind, ExprKind::Reference(reference)
            if reference.split('.').next() == Some(row.item.as_str())))
    });
    let Some(declaration) =
        declaration.filter(|property| property.visibility == "in-out" && linked)
    else {
        return fail(
            target.span,
            "clipboard-target must name an in-out property linked to the current model row",
        );
    };
    let [text] = handler.parameters.as_slice() else {
        return fail(handler.span, "clipboard-paste expects one string parameter");
    };
    check_name(text, handler.span)?;
    if scope
        .parameters
        .keys()
        .any(|name| rust_name(name) == rust_name(text))
    {
        return fail(
            handler.span,
            "clipboard-paste parameter must differ from the row item and index",
        );
    }
    let Some(result) = handler
        .result
        .as_ref()
        .filter(|_| handler.statements.is_empty())
    else {
        return fail(
            handler.span,
            "clipboard-paste requires one pure result expression",
        );
    };
    let mut parser = scope.clone();
    parser.effects_allowed = false;
    parser.parameters.insert(text.clone(), Type::String);
    parser.owners.retain(|key, _| {
        let mut current = Some(key.as_str());
        while let Some(key) = current {
            let element = &scope.owners[key];
            if element.repeated {
                return false;
            }
            current = element.parent.as_deref();
        }
        true
    });
    let result = expression(result, &parser, "root")?;
    let schema = match &result.ty {
        Type::Record(name) => scope.records.get(name.as_ref()).copied(),
        _ => None,
    };
    if !schema.is_some_and(|record| {
        record.fields.len() == 2
            && record
                .fields
                .iter()
                .any(|field| field.name == "accepted" && field.ty == Type::Bool)
            && record
                .fields
                .iter()
                .any(|field| field.name == "value" && field.ty == declaration.ty)
    }) {
        return fail(
            result.span,
            format!(
                "clipboard-paste must return a record with accepted: bool and value: {}",
                declaration.ty.name()
            ),
        );
    }
    Ok(Some(ir::ClipboardPaste {
        target: name,
        text_parameter: text.clone(),
        result,
        span: handler.span,
    }))
}

const CANVAS_RESOURCE_DIRECTORY: &str = "resource-directory";

fn canvas_source_directory(span: Span) -> ir::Expr {
    ir::Expr {
        // Distinct source files must remain distinct to CSE.
        value: span.source.to_string(),
        ..ir::Expr::operation("source_directory", Type::String, vec![], span)
    }
}

fn has_canvas_resource_directory(component: &ast::Component) -> bool {
    component.members.iter().any(|member| matches!(member, Member::Handler(handler)
        if handler.name == "canvas-frame-result"))
        && component.members.iter().filter_map(as_property).any(|property| {
            property.name == CANVAS_RESOURCE_DIRECTORY && property.ty == Type::String
                && property.visibility == "in" && property.value.as_ref().is_none_or(|expr| {
                    matches!(&expr.kind, ExprKind::Literal { value, ty: Type::String } if value == "\"\"")
                })
        })
}

fn component<'a>(c: &'a ast::Component, scope: Scope<'a>) -> Result<Vec<LoweredMember<'a>>> {
    check_name(&c.name, c.span)?;
    if c.global {
        if let Some(member) = c.members.iter().find(|member| {
            !matches!(
                member,
                Member::Property(_) | Member::Callback(_) | Member::Handler(_)
            )
        }) {
            return fail(
                member.span(),
                "global only accepts properties, callbacks and handlers",
            );
        }
    }
    if is_builtin(&c.name) {
        return fail(
            c.span,
            format!(
                "component name `{}` conflicts with a built-in element",
                c.name
            ),
        );
    }
    if !is_builtin(&c.base) {
        return fail(
            c.span,
            format!(
                "unknown base element `{}`; component inheritance is not supported yet",
                c.base
            ),
        );
    }
    if matches!(c.base.as_str(), "Tooltip" | "PopupWindow") {
        return fail(c.span, format!("{} requires a visual owner", c.base));
    }
    if swipe_slot(&c.base) {
        return fail(c.span, "swipe slots require a direct SwipeDelegate parent");
    }
    let physics_parents = builtins::spatial_physics_parents(&c.base);
    if !physics_parents.is_empty() {
        return fail(
            c.span,
            format!(
                "{} requires a direct {} parent",
                c.base,
                physics_parents.join(" or ")
            ),
        );
    }
    let parents = control_part_parents(&c.base);
    if !parents.is_empty() {
        return fail(
            c.span,
            format!(
                "{} requires a direct {} parent",
                c.base,
                parents.join(" or ")
            ),
        );
    }
    if c.base == "SplitHandle" {
        return fail(c.span, "SplitHandle requires a direct SplitView parent");
    }
    if matches!(c.base.as_str(), "PageHeader" | "PageFooter") {
        return fail(
            c.span,
            format!(
                "{} requires a direct Page parent or ApplicationWindow parent",
                c.base
            ),
        );
    }
    if c.base == "Action" {
        return fail(
            c.span,
            "Action requires a named declaration inside a component",
        );
    }
    if matches!(
        c.base.as_str(),
        "Timer"
            | "FrameAnimation"
            | "GameClock"
            | "SoundEffect"
            | "MeshLoader3D"
            | "Repeater3D"
            | "Loader3D"
            | "ActionGroup"
            | "ButtonGroup"
            | "SecondaryWindow"
    ) || native_dialog(&c.base)
    {
        return fail(
            c.span,
            format!("{} requires a named declaration inside a component", c.base),
        );
    }
    if matches!(c.base.as_str(), "Menu" | "MenuItem" | "MenuSeparator") {
        return fail(
            c.span,
            "menu definitions require a MenuBar, Menu, or ContextMenuArea parent",
        );
    }
    if matches!(
        c.base.as_str(),
        "Tab"
            | "TabButton"
            | "SwipePage"
            | "StackPage"
            | "RadioButton"
            | "RadioDelegate"
            | "DayCell"
            | "TableColumn"
            | "TableRow"
            | "TableCell"
            | "TreeRow"
            | "TreeCell"
    ) {
        return fail(c.span, "component root cannot be a tab or radio option");
    }
    let mut lowered = Vec::new();
    for p in c.members.iter().filter_map(as_property) {
        let mut property = property(p, &scope, "root")?;
        if p.name == CANVAS_RESOURCE_DIRECTORY && has_canvas_resource_directory(c) {
            property.init = canvas_source_directory(c.span);
        }
        lowered.push(LoweredMember::Property(property));
    }
    for member in &c.members {
        if let Member::Handler(h) = member
            && scope.callback_info("root", &h.name).is_none()
            && !control_event(&c.base, &h.name)
        {
            return fail(h.span, format!("unknown callback `{}`", h.name));
        }
    }
    lower_local_callbacks(&c.members, &scope, "root", &mut lowered)?;
    let root_span = if c.base == "MediaPlayer" {
        c.base_span
    } else {
        c.span
    };
    element(
        (&c.base, Some("root"), root_span, None),
        &c.members,
        &scope,
        "root",
        None,
        None,
        &mut lowered,
    )?;
    capture_static_initializers(&mut lowered);
    Ok(lowered)
}

// Capture visual initializer values in the existing construction-time
// property storage. Repeated visual bindings have a separate row cache.
fn capture_static_initializers(members: &mut Vec<LoweredMember<'_>>) {
    let mut names: BTreeSet<_> = members
        .iter()
        .filter_map(|member| match member {
            LoweredMember::Property(property) => Some(rust_name(&property.name)),
            LoweredMember::Callback(callback) => Some(rust_name(&callback.name)),
            _ => None,
        })
        .collect();
    let mut next = 0;
    let mut scopes = vec![(false, false)];
    let mut captures = Vec::new();
    for member in members.iter_mut() {
        let &(instance, repeated) = binding_scope(&scopes);
        let binding = match member {
            LoweredMember::BeginElement { kind, .. } => {
                scopes.push((
                    matches!(kind, LoweredElementKind::Component(_)),
                    repeated
                        || kind
                            .builtin()
                            .and_then(item_visual_template_inputs)
                            .is_some(),
                ));
                continue;
            }
            LoweredMember::EndElement => {
                scopes.pop();
                continue;
            }
            LoweredMember::Repeat { .. } => {
                if let Some(scope) = scopes.last_mut() {
                    scope.1 = true;
                }
                continue;
            }
            LoweredMember::Binding(binding) if !instance => binding,
            LoweredMember::InstanceLayout(binding) => binding,
            _ => continue,
        };
        if !binding.initial || repeated || binding.value.op == "literal" {
            continue;
        }
        let name = loop {
            let candidate = format!("xrack-initial-value-{next}");
            next += 1;
            if names.insert(rust_name(&candidate)) {
                break candidate;
            }
        };
        let ty = binding.value.ty.clone();
        let initializer = std::mem::replace(
            &mut binding.value,
            ir::Expr::read(
                ir::PropertyRef {
                    owner: "root".into(),
                    name: name.clone(),
                },
                ty.clone(),
                binding.span,
            ),
        );
        captures.push(LoweredMember::Property(ir::Property {
            mode: ast::PropertyMode::Once,
            name,
            ty,
            visibility: "private".into(),
            init: initializer,
            alias: false,
            composed_body: false,
            span: binding.span,
        }));
    }
    members.splice(0..0, captures);
}

fn element<'a>(
    (kind, id, span, view_match): (&'a str, Option<&'a str>, Span, Option<&ast::ViewMatch>),
    members: &'a [Member],
    scope: &Scope<'_>,
    owner: &str,
    condition: Option<&ast::Expr>,
    repeat: Option<&ast::Repeat>,
    lowered: &mut Vec<LoweredMember<'a>>,
) -> Result<()> {
    let slot_scope;
    let scope = if let Some(placement) = scope.owners[owner].placement
        && !placement.slot_parameters.is_empty()
    {
        let mut nested = scope.clone();
        for (name, (argument, declaration)) in &placement.slot_parameters {
            let ty = scope.parameters.get(argument).ok_or_else(|| Diagnostic {
                span: *declaration,
                message: format!("slot argument {argument} is out of scope"),
            })?;
            nested.parameters.insert(name.clone(), ty.clone());
            nested.parameter_sites.insert(name.clone(), *declaration);
            nested.slot_aliases.insert(name.clone(), argument.clone());
            nested.enum_locals.remove(name);
        }
        slot_scope = nested;
        &slot_scope
    } else {
        scope
    };
    let source_kind = kind;
    let delegate = delegate_base(kind).map(|_| kind);
    let kind = delegate_base(kind).unwrap_or(kind);
    if matches!(
        kind,
        "ComboOption" | "TumblerOption" | "PathViewOption" | "Expander" | "CustomItem"
    ) && scope.containing_repeat(owner).is_some()
    {
        return fail(
            span,
            format!("{kind} in a repeated control requires a component delegate"),
        );
    }
    if kind == "TreeDisclosure" {
        validate_visual_template(kind, members)?;
    }
    if kind == "ComboPopup"
        && let Some(member) = members
            .iter()
            .find(|member| !matches!(member, Member::Binding(binding) if !binding.two_way))
    {
        return fail(
            member.span(),
            "ComboPopup accepts only one-way property bindings",
        );
    }
    let visual_template_scope;
    let scope = if let Some(inputs) = visual_template_inputs(kind) {
        validate_visual_template(kind, members)?;
        let mut template = scope.clone();
        template
            .parameters
            .extend(inputs.into_iter().map(|(name, ty)| (name.into(), ty)));
        if matches!(kind, "ComboOption" | "TumblerOption" | "PathViewOption")
            && let Some(parent) = scope.owners[owner].parent.as_deref()
        {
            let members = scope.owners[parent].members;
            let numeric = kind != "ComboOption" && named_binding(members, "model").is_none();
            let item = record_combo(members, scope, parent)?
                .and_then(|combo| combo.model.ty.list_item())
                .unwrap_or(if numeric { Type::Int } else { Type::String });
            template.parameters.insert("option-data".into(), item);
        }
        visual_template_scope = template;
        &visual_template_scope
    } else {
        scope
    };
    let virtual_delegate = delegate.is_some()
        && repeat.is_some()
        && scope.owners[owner].parent.as_deref().is_some_and(|parent| {
            matches!(scope.owners[parent].kind.as_str(), "ListView" | "GridView")
        });
    let root = owner == "root";
    let instance = scope.owners[owner].instance;
    let secondary_content = scope.owners[owner]
        .parent
        .as_deref()
        .is_some_and(|parent| scope.owners[parent].kind == "SecondaryWindow");
    if kind == "TreeCell" && (scope.row_template != Some(RowTemplate::Tree) || repeat.is_some()) {
        return fail(
            span,
            "TreeCell requires a stable child path within a TreeRow",
        );
    }
    if matches!(kind, "AnimatedImage" | "MediaPlayer") {
        let mut current = Some(owner);
        while let Some(key) = current {
            let element = &scope.owners[key];
            if element.repeated {
                return fail(
                    span,
                    format!("{kind} in a repetition requires a component delegate"),
                );
            }
            current = element.parent.as_deref();
        }
    }
    let element_kind = if instance {
        LoweredElementKind::Component(kind)
    } else {
        let Some(kind) = ItemKind::from_builtin_name(kind) else {
            return fail(span, format!("unknown built-in item `{kind}`"));
        };
        LoweredElementKind::Builtin(kind)
    };
    lowered.push(LoweredMember::BeginElement {
        kind: element_kind,
        delegate,
        id,
        key: owner.into(),
        span,
    });
    if instance
        && named_binding(members, CANVAS_RESOURCE_DIRECTORY).is_none()
        && scope
            .definitions
            .and_then(|definitions| definitions.get(kind))
            .is_some_and(|definition| has_canvas_resource_directory(definition))
    {
        lowered.push(LoweredMember::Binding(ir::Binding {
            initial: true,
            name: CANVAS_RESOURCE_DIRECTORY.into(),
            value: canvas_source_directory(span),
            span,
        }));
    }
    let action_group = scope.action_groups.members.get(owner);
    if let Some(membership) = action_group {
        lowered.push(LoweredMember::ActionGroupRef {
            membership: membership.clone(),
            span,
        });
    }
    if let Some(initial) = scope.action_groups.initial.get(owner) {
        lowered.push(LoweredMember::Binding(ir::Binding {
            initial: false,
            name: "current-value".into(),
            value: ir::Expr::literal(Type::String, string_literal_spelling(initial), span),
            span,
        }));
    }
    if let Some(condition) = condition {
        let parent = scope.owners[owner]
            .placement
            .and_then(|placement| placement.caller.as_ref().map(|caller| caller.1.as_str()))
            .or_else(|| scope.lexical_parent(owner))
            .unwrap_or("root");
        lowered.push(LoweredMember::Condition(expression_as(
            condition,
            scope,
            parent,
            Type::Bool,
        )?));
    }
    let match_scope;
    let scope = if let Some(arm) = view_match {
        let parent = scope.owners[owner]
            .placement
            .and_then(|placement| placement.caller.as_ref().map(|caller| caller.1.as_str()))
            .or_else(|| scope.lexical_parent(owner))
            .unwrap_or("root");
        let selector = expression(&arm.selector, scope, parent)?;
        let definition = enum_definition(scope, &selector)?;
        let (selected, declaration) = enum_variant(scope, definition, &arm.pattern.variant)?;
        let mut local = scope.clone();
        for (field_index, field_type, field) in
            enum_pattern_fields(scope, declaration, &arm.pattern)?
        {
            if field.binding == "_" {
                continue;
            }
            let span = field.binding_span;
            let ty = field_type.ty.clone();
            let mut operands = vec![selector.clone()];
            for index in 0..definition.variants.len() {
                let name = enum_case_name(span, index);
                let value = if index == selected {
                    enum_parameter(&name, field_index, ty.clone(), span)
                } else {
                    default(ty.clone(), span)
                };
                operands.push(enum_case(name, value));
            }
            bind_enum_local(
                &mut local,
                field,
                ir::Expr::operation("enum_match", ty, operands, span),
            );
        }
        if let Some(guard) = &arm.guard {
            lowered.push(LoweredMember::Condition(expression_as(
                guard,
                &local,
                parent,
                Type::Bool,
            )?));
        }
        match_scope = local;
        &match_scope
    } else {
        scope
    };
    let repeated_scope;
    let scope = if let Some(repeat) = repeat {
        if virtual_delegate {
            if id.is_some()
                || members.iter().any(|member| match member {
                    Member::Binding(_)
                    | Member::Animation(_)
                    | Member::States(_)
                    | Member::Handler(_) => false,
                    Member::Element(part)
                        if kind == "Switch"
                            && matches!(part.ty.as_str(), "ToggleIndicator" | "SwitchThumb") =>
                    {
                        part.id.is_some()
                            || part.repeat.is_some()
                            || part.condition.is_some()
                            || part.members.iter().any(|member| {
                                !matches!(
                                    member,
                                    Member::Binding(_) | Member::Animation(_) | Member::States(_)
                                )
                            })
                    }
                    _ => true,
                })
            {
                return fail(
                    span,
                    "virtual item delegates require an anonymous template with only supported visual parts",
                );
            }
            if matches!(kind, "CheckBox" | "Switch")
                && !members.iter().any(|member| {
                    matches!(member, Member::Binding(binding)
                    if binding.two_way && row_editor_type(kind, &binding.name).is_some())
                })
            {
                return fail(
                    span,
                    "a virtual toggle delegate requires a two-way binding to a writable row field",
                );
            }
        } else if !instance {
            validate_template(
                kind,
                id,
                members,
                span,
                kind == "TreeRow",
                matches!(
                    kind,
                    "TableRow" | "TreeRow" | "TabButton" | "SwipePage" | "Tab" | "StackItem"
                ),
            )?;
        }
        let loader_candidate = repeat.item == LOADER_REPEAT_ITEM
            && scope.owners[owner].parent.as_deref().is_some_and(|parent| {
                matches!(scope.owners[parent].kind.as_str(), "Loader" | "Loader3D")
            });
        if !loader_candidate {
            check_name(&repeat.item, span)?;
        }
        if let Some(index) = &repeat.index {
            check_name(index, span)?;
            if rust_name(index) == rust_name(&repeat.item) {
                return fail(span, "repeat item and index must have different names");
            }
        }
        let parent = scope.owners[owner]
            .placement
            .and_then(|placement| placement.caller.as_ref().map(|caller| caller.1.as_str()))
            .or_else(|| scope.lexical_parent(owner))
            .unwrap_or("root");
        let parent = if loader_candidate {
            scope.owners[owner].parent.as_deref().unwrap_or(parent)
        } else {
            parent
        };
        let model = expression(&repeat.model, scope, parent)?;
        if kind == "TreeRow" {
            if !matches!(model.ty, Type::RecordList(_)) {
                return fail(model.span, "TreeRow requires a record list model");
            }
            for role in ["key", "parent-key"] {
                if !members.iter().any(|member| matches!(member, Member::Binding(binding)
                    if binding.name == role && !binding.two_way && matches!(&binding.value.kind, ExprKind::Reference(reference)
                        if reference.split_once('.').is_some_and(|(item, _)| item == repeat.item))))
                {
                    return fail(span, format!("TreeRow {role} requires an integer field of the repeated record"));
                }
            }
        }
        let Some(item_type) = model.ty.repeat_item() else {
            return fail(model.span, "repeat expects an integer or a list model");
        };
        let mut template = scope.clone();
        template.row_template = match kind {
            "TableRow" => Some(RowTemplate::Table),
            "TreeRow" => Some(RowTemplate::Tree),
            _ if virtual_delegate => Some(RowTemplate::List),
            _ => None,
        };
        template.repeat_source = Some(RepeatSource {
            item: repeat.item.clone(),
            owner: parent.into(),
            property: match &repeat.model.kind {
                ExprKind::Reference(reference) if model.op == "read" => {
                    Some((reference.clone(), repeat.model.span))
                }
                _ => None,
            },
        });
        template.writable_row = match &repeat.model.kind {
            ExprKind::Reference(reference)
                if template.row_template.is_some()
                    && model.op == "read"
                    && matches!(model.ty, Type::StringList | Type::RecordList(_))
                    && scope.property(parent, reference, true, model.span).is_ok() =>
            {
                Some(repeat.item.clone())
            }
            _ => None,
        };
        if !loader_candidate {
            template.parameters.insert(repeat.item.clone(), item_type);
            template.slot_aliases.remove(&repeat.item);
            template.enum_locals.remove(&repeat.item);
        }
        if template.references.is_some() {
            if !loader_candidate {
                template
                    .parameter_sites
                    .insert(repeat.item.clone(), repeat.item_span);
            }
            if let Some(index) = &repeat.index {
                template
                    .parameter_sites
                    .insert(index.clone(), repeat.index_span);
            }
        }
        if let Some(index) = &repeat.index {
            template.parameters.insert(index.clone(), Type::Int);
            template.slot_aliases.remove(index);
            template.enum_locals.remove(index);
        }
        lowered.push(LoweredMember::Repeat {
            model,
            item: repeat.item.clone(),
            index: repeat.index.clone(),
        });
        repeated_scope = template;
        &repeated_scope
    } else {
        scope
    };
    let state_scope;
    let scope = if let Some((selection, targets)) = lower_states(members, scope, owner, span)? {
        lowered.push(LoweredMember::StateSelection(selection));
        let mut nested = scope.clone();
        for (owner, state) in targets {
            let target = nested.state_targets.entry(owner).or_default();
            target.bindings.extend(state.bindings);
            target.timings.extend(state.timings);
        }
        state_scope = nested;
        &state_scope
    } else {
        scope
    };
    if let Some(state) = scope.state_targets.get(owner) {
        lowered.extend(
            state
                .bindings
                .iter()
                .cloned()
                .map(LoweredMember::StateBinding),
        );
        lowered.extend(
            state
                .timings
                .iter()
                .cloned()
                .map(LoweredMember::StateTiming),
        );
    }
    let mut bindings = BTreeSet::new();
    let mut handlers = BTreeSet::new();
    let mut animations = BTreeSet::new();
    let mut range_target = None;
    let mut viewport_target = None;
    let mut calendar_target = None;
    let mut combo_text_target = None;
    let text_role = if kind == "StandardListView" {
        standard_list_role(members)?
    } else {
        None
    };
    if !instance && row_height_view(kind) {
        check_view_record_field(
            kind,
            members,
            scope,
            owner,
            "row-height-field",
            Type::Length,
        )?;
    }
    if !instance && matches!(kind, "ListView" | "StandardListView") {
        check_view_record_field(kind, members, scope, owner, "section-field", Type::String)?;
    }
    if !instance && row_visibility_view(kind) {
        check_view_record_field(kind, members, scope, owner, "row-visible-field", Type::Bool)?;
    }
    if !instance && selection_list(kind) {
        let key = members.iter().find_map(|member| match member {
            Member::Binding(binding) if binding.name == "current-key" => Some(binding),
            _ => None,
        });
        if let Some(key) = key
            && !members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "row-key-field"))
        {
            return fail(key.span, format!("{kind} current-key requires row-key-field"));
        }
        check_view_record_field(kind, members, scope, owner, "typeahead-field", Type::String)?;
    }
    if !instance && row_key_view(kind) {
        check_view_record_field(kind, members, scope, owner, "row-key-field", Type::Int)?;
    }
    if !instance && matches!(kind, "TreeView" | "StandardTableView") {
        let has_binding = |name| {
            members
                .iter()
                .any(|member| matches!(member, Member::Binding(binding) if binding.name == name))
        };
        if has_binding("filter-text") && !has_binding("filter-field") {
            return fail(span, format!("{kind} filter-text requires filter-field"));
        }
        check_view_record_field(kind, members, scope, owner, "filter-field", Type::String)?;
    }
    if kind == "StackLayout" {
        scope.require_static_viewport(owner, span)?;
    }
    if matches!(kind, "TabBar" | "TabWidget")
        && let Some(binding) = named_binding(members, "reorderable")
    {
        scope.require_writable_navigation_model(
            owner,
            binding.span,
            &format!("reorderable {kind}"),
        )?;
    }
    let combo = if matches!(kind, "ComboBox" | "Tumbler" | "PathView") {
        record_combo(members, scope, owner)?
    } else {
        None
    };
    let has_action = supports_linked_action(kind) && named_binding(members, "action").is_some();
    let clipboard = if instance && scope.row_template == Some(RowTemplate::Table) {
        custom_clipboard_paste(members, scope, owner)?
    } else {
        None
    };
    let clipboard_parser = clipboard.is_some();
    let scroll_control = scroll_control(kind);
    let attached_scroll = scroll_control && has_scroll_target(members);
    if let Some(clipboard) = clipboard {
        lowered.push(LoweredMember::ClipboardPaste(clipboard));
    }
    if !instance {
        if !root {
            lower_local_callbacks(members, scope, owner, lowered)?;
        }
        for event in scope.local_callbacks(owner).filter(|info| info.builtin) {
            lowered.push(LoweredMember::Handler(event_relay(event, owner)?));
        }
    }
    for (index, m) in members.iter().enumerate() {
        if scroll_control
            && matches!(m, Member::Element(child) if !matches!(child.ty.as_str(), "ScrollTrack" | "ScrollThumb"))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts ScrollTrack and ScrollThumb children"),
            );
        }
        if attached_scroll && matches!(m, Member::Handler(h) if control_event(kind, &h.name)) {
            return fail(
                m.span(),
                "handle scrolling on the target viewport with scrolled()",
            );
        }
        if kind == "ButtonGroup" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "ButtonGroup only accepts property bindings and selected(value)",
            );
        }
        if kind == "ButtonGroup"
            && non_exclusive_group(members)
            && matches!(m, Member::Handler(handler) if handler.name == "selected")
        {
            return fail(
                m.span(),
                "selected(value) requires an exclusive ButtonGroup",
            );
        }
        if kind == "Action" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "Action only accepts property bindings and activated()",
            );
        }
        if kind == "ActionGroup"
            && !matches!(m, Member::Binding(_) | Member::Handler(_))
            && !matches!(m, Member::Element(child) if child.ty == "Action")
        {
            return fail(
                m.span(),
                "ActionGroup only accepts bindings, Actions and activated(value)",
            );
        }
        if matches!(kind, "SoundEffect" | "MeshLoader3D")
            && !matches!(m, Member::Binding(b) if !b.two_way)
            && !(kind == "MeshLoader3D"
                && matches!(m, Member::Property(property)
                    if builtins::scene_mount_property(&property.name).is_some()))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts one-way property bindings"),
            );
        }
        if matches!(kind, "Timer" | "FrameAnimation" | "GameClock")
            && !matches!(m, Member::Binding(_) | Member::Handler(_))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts bindings and its clock handler"),
            );
        }
        if native_dialog(kind) && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                format!("{kind} only accepts bindings and result handlers"),
            );
        }
        if kind == "SecondaryWindow" && !matches!(m, Member::Binding(_) | Member::Element(_)) {
            return fail(
                m.span(),
                "SecondaryWindow only accepts visibility and a Window instance",
            );
        }
        if kind == "Shortcut" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "Shortcut only accepts bindings and activation handlers",
            );
        }
        if instance
            && !matches!(
                m,
                Member::Binding(_) | Member::Handler(_) | Member::States(_)
            )
        {
            return fail(
                m.span(),
                "a component instance body only supports inputs, layout bindings, states, and callback handlers",
            );
        }
        match m {
            Member::Binding(b) => {
                let caller = scope.for_caller(owner, &b.name);
                let scope = caller.as_ref().unwrap_or(scope);
                if virtual_delegate && kind == "RadioButton" && b.name == "checked" {
                    return fail(
                        b.span,
                        "virtual RadioDelegate checked state follows the view's current-index",
                    );
                }
                if kind == "ButtonGroup" {
                    if b.name == "check-state" {
                        return fail(
                            b.span,
                            "ButtonGroup check-state is read-only; use set-check-state()",
                        );
                    }
                    if non_exclusive_group(members)
                        && matches!(b.name.as_str(), "current-index" | "current-value")
                    {
                        return fail(
                            b.span,
                            "current-index and current-value require an exclusive ButtonGroup",
                        );
                    }
                }
                if kind == "StackPage" && b.name == "visible" {
                    return fail(b.span, "StackView manages StackPage visibility");
                }
                let viewport_offset = viewport_offset_property(kind, &b.name);
                if geometry_property(&b.name).is_some()
                    || kind == "GameClock" && b.name == "tick"
                    || builtins::area_2d_occupancy_property(kind, &b.name).is_some()
                    || spatial_pose_property_for(
                        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
                        &b.name,
                    )
                    .is_some()
                    || scale_rotate_property(kind, &b.name).is_some()
                    || swipe_property(kind, &b.name).is_some()
                    || hover_property(kind, &b.name).is_some()
                    || touch_area_property(kind, &b.name).is_some()
                    || kind == "SplitView" && b.name == "resizing"
                    || flick_motion_property(kind, &b.name).is_some()
                    || focus_property(kind, &b.name)
                    || scroll_visual_property(kind, &b.name)
                    || scroll_state_property(kind, &b.name)
                    || range_position_property(kind, &b.name)
                    || text_selection_property(kind, &b.name).is_some()
                    || text_command_property(kind, &b.name)
                    || view_count_property(kind, &b.name)
                    || list_selection_property(kind, &b.name)
                    || builtins::navigation_group(kind) && b.name == "count"
                    || kind == "StackLayout" && b.name == "active-index"
                    || is_window(kind)
                        && (window_status_property(&b.name)
                            || window_observed_property(&b.name).is_some()
                                && !scope.owners[owner].properties.contains_key(b.name.as_str()))
                    || viewport_property(kind, &b.name) && !viewport_offset
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if viewport_offset {
                    scope.require_static_viewport(owner, b.span)?;
                }
                if kind == "AnimatedImage" && playback_property(&b.name) {
                    return fail(
                        b.span,
                        format!("property `AnimatedImage.{}` is read-only", b.name),
                    );
                }
                if media_object_read_type(kind, &b.name).is_some()
                    || (builtins::text_submission_editor(kind)
                        && matches!(b.name.as_str(), "acceptable-input" | "input-validity"))
                    || combo_popup_property(kind, &b.name).is_some()
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if table_sort_property(kind, &b.name).is_some()
                    || table_selection_property(kind, &b.name).is_some()
                    || table_history_property(kind, &b.name).is_some()
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if kind == "StackView" && stack_read_type(&b.name).is_some()
                    || kind == "StackPage" && stack_page_read_type(&b.name).is_some()
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if b.name == "input-mask"
                    && builtins::text_mask_editor(kind)
                    && let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &b.value.kind
                    && let Ok(mask) = serde_json::from_str::<String>(value)
                    && !mask.is_empty()
                {
                    let mut escaped = false;
                    let mut slot = false;
                    for character in mask.chars() {
                        if !escaped {
                            slot |= matches!(character, '9' | 'A' | 'N' | 'H' | 'X');
                        }
                        escaped = !escaped && character == '\\';
                    }
                    if !slot || escaped || mask.chars().any(char::is_control) {
                        return fail(
                            b.value.span,
                            "input-mask requires at least one slot (9, A, N, H or X) and complete escapes",
                        );
                    }
                }
                if b.name == "input-pattern"
                    && builtins::text_submission_editor(kind)
                    && let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &b.value.kind
                    && let Ok(pattern) = serde_json::from_str::<String>(value)
                    && !pattern.is_empty()
                {
                    use regex_automata::{
                        MatchKind,
                        dfa::{StartKind, dense},
                        nfa::thompson,
                    };
                    let result = dense::Builder::new()
                        .thompson(thompson::Config::new().nfa_size_limit(Some(1024 * 1024)))
                        .configure(
                            dense::Config::new()
                                .start_kind(StartKind::Anchored)
                                .match_kind(MatchKind::All)
                                .dfa_size_limit(Some(1024 * 1024))
                                .determinize_size_limit(Some(4 * 1024 * 1024)),
                        )
                        .build(&pattern);
                    if let Err(error) = result {
                        let detail = std::error::Error::source(&error)
                            .map_or_else(|| error.to_string(), ToString::to_string);
                        return fail(b.value.span, format!("invalid input-pattern: {detail}"));
                    }
                }
                if !bindings.insert(b.name.as_str()) {
                    return fail(b.span, format!("duplicate binding `{}`", b.name));
                }
                if let Some(membership) = action_group
                    && (matches!(b.name.as_str(), "group" | "value")
                        || b.name == "checked"
                            && !non_exclusive_group(scope.owners[&membership.group].members))
                {
                    continue;
                }
                if matches!(kind, "Tumbler" | "PathView") {
                    if b.name == "current-value" && combo.is_none() {
                        return fail(
                            b.span,
                            format!("current-value requires a record {kind} model"),
                        );
                    }
                    if b.name == "current-text" {
                        return fail(b.span, format!("{kind} current-text is read-only"));
                    }
                }
                if kind == "ActionGroup"
                    && b.name == "current-value"
                    && non_exclusive_group(members)
                {
                    return fail(
                        b.span,
                        "ActionGroup current-value requires an exclusive group",
                    );
                }
                if scroll_control && b.name == "target" {
                    if !b.two_way
                        && let ExprKind::Reference(target) = &b.value.kind
                        && scope.owners.get(target).is_some_and(|element| {
                            !element.instance && viewport_kind(&element.kind)
                        })
                    {
                        scope.require_static_viewport(owner, b.span)?;
                        scope.require_static_viewport(target, b.span)?;
                        lowered.push(LoweredMember::ScrollTarget {
                            target: target.clone(),
                            span: b.span,
                        });
                        continue;
                    }
                    return fail(
                        b.span,
                        "target requires the id of a viewport in this component",
                    );
                }
                if kind == "SplitView" && b.name == "fill-pane" {
                    if !b.two_way
                        && let ExprKind::Reference(target) = &b.value.kind
                        && scope.owners.get(target).is_some_and(|pane| {
                            pane.parent.as_deref() == Some(owner)
                                && !pane.repeated
                                && !nonvisual_element(&pane.kind)
                                && !matches!(
                                    pane.kind.as_str(),
                                    "Menu"
                                        | "Tooltip"
                                        | "Dialog"
                                        | "Drawer"
                                        | "PopupWindow"
                                        | "Shortcut"
                                )
                        })
                    {
                        scope.require_static_viewport(owner, b.span)?;
                        lowered.push(LoweredMember::SplitFill {
                            target: target.clone(),
                            span: b.span,
                        });
                        continue;
                    }
                    return fail(
                        b.span,
                        "fill-pane requires a named direct pane of this SplitView",
                    );
                }
                if attached_scroll && matches!(b.name.as_str(), "position" | "size") {
                    return fail(
                        b.span,
                        "attached scroll controls derive their range from the viewport",
                    );
                }
                if clipboard_parser && b.name == "clipboard-target" {
                    continue;
                }
                if b.name == "clipboard-text"
                    && (!instance
                        || scope.owners[owner]
                            .parent
                            .as_deref()
                            .is_some_and(|parent| scope.owners[parent].kind == "TableRow"))
                {
                    if b.two_way
                        || !scope.owners[owner]
                            .parent
                            .as_deref()
                            .is_some_and(|parent| scope.owners[parent].kind == "TableRow")
                    {
                        return fail(
                            b.span,
                            "clipboard-text requires a string binding on a direct table cell",
                        );
                    }
                    let value = expression_as(&b.value, scope, owner, Type::String)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if b.name == "initial-focus" && kind == "FocusScope" {
                    let ExprKind::Reference(target) = &b.value.kind else {
                        return fail(b.span, "initial-focus requires a descendant element id");
                    };
                    let Some(element) = scope
                        .owners
                        .get(target)
                        .filter(|element| !element.instance && focus_target_kind(&element.kind))
                    else {
                        return fail(
                            b.span,
                            "initial-focus requires a focusable descendant element",
                        );
                    };
                    let mut current = element;
                    if target == owner {
                        return fail(b.span, "initial-focus cannot refer to the scope itself");
                    }
                    loop {
                        if current.repeated || current.instance {
                            return fail(
                                b.span,
                                "initial-focus cannot cross a component or repetition boundary",
                            );
                        }
                        let Some(parent) = &current.parent else {
                            return fail(b.span, "initial-focus requires a descendant element");
                        };
                        if parent == owner {
                            break;
                        }
                        current = &scope.owners[parent];
                    }
                    if b.two_way {
                        return fail(b.span, "initial-focus cannot be two-way");
                    }
                    lowered.push(LoweredMember::InitialFocus {
                        target: target.clone(),
                        span: b.span,
                    });
                    continue;
                }
                if b.name == "action"
                    && matches!(
                        kind,
                        "Button" | "ToolButton" | "RoundButton" | "MenuItem" | "Shortcut"
                    )
                {
                    if !b.two_way
                        && let ExprKind::Reference(reference) = &b.value.kind
                        && scope
                            .owners
                            .get(reference)
                            .is_some_and(|target| target.kind == "Action")
                    {
                        lowered.push(LoweredMember::ActionRef {
                            owner: reference.clone(),
                            span: b.span,
                        });
                        continue;
                    }
                    return fail(
                        b.span,
                        "action requires the id of an Action in this component",
                    );
                }
                if builtins::button_group_member(kind) && b.name == "group" {
                    let mut current = &scope.owners[owner];
                    if current
                        .parent
                        .as_deref()
                        .is_some_and(|parent| scope.owners[parent].kind == "RadioGroup")
                    {
                        return fail(
                            b.span,
                            "RadioButton already belongs to its parent RadioGroup",
                        );
                    }
                    loop {
                        if current.repeated {
                            return fail(
                                b.span,
                                "ButtonGroup membership requires a stable element path",
                            );
                        }
                        let Some(parent) = current.parent.as_deref() else {
                            break;
                        };
                        current = &scope.owners[parent];
                    }
                    if !b.two_way
                        && let ExprKind::Reference(reference) = &b.value.kind
                        && let Some(group) = scope
                            .owners
                            .get(reference)
                            .filter(|target| target.kind == "ButtonGroup")
                    {
                        let non_exclusive = non_exclusive_group(group.members);
                        let push_button = builtins::push_button(kind);
                        if !push_button && (kind == "RadioButton") == non_exclusive {
                            return fail(
                                b.span,
                                if non_exclusive {
                                    "RadioButton requires an exclusive ButtonGroup"
                                } else {
                                    "CheckBox and Switch require a non-exclusive ButtonGroup"
                                },
                            );
                        }
                        if push_button {
                            if has_action {
                                return fail(
                                    b.span,
                                    "a button linked to an Action cannot also join a ButtonGroup",
                                );
                            }
                            if let Some(checkable) = named_binding(members, "checkable")
                                && !matches!(&checkable.value.kind, ExprKind::Literal { value, ty: Type::Bool } if value == "true")
                            {
                                return fail(checkable.span, "ButtonGroup members are checkable");
                            }
                            if !non_exclusive
                                && let Some(checked) = named_binding(members, "checked")
                            {
                                return fail(
                                    checked.span,
                                    "bind the exclusive ButtonGroup selection instead of checked",
                                );
                            }
                        }
                        if non_exclusive {
                            if members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "check-state" && !binding.two_way)) {
                                return fail(b.span, "ButtonGroup members require writable check-state; use a two-way binding");
                            }
                            let property = if kind == "CheckBox" && members.iter().any(|member| matches!(member, Member::Binding(binding) if matches!(binding.name.as_str(), "check-state" | "tristate"))) { "check-state" } else { "checked" };
                            lowered.push(LoweredMember::CheckGroupRef {
                                group: reference.clone(),
                                property,
                                span: b.span,
                            });
                        } else {
                            lowered.push(LoweredMember::RadioGroupRef {
                                group: reference.clone(),
                                span: b.span,
                            });
                        }
                        continue;
                    }
                    return fail(
                        b.span,
                        "group requires the id of a ButtonGroup in this component",
                    );
                }
                if has_action && linked_action_owns_property(&b.name) {
                    return fail(
                        b.span,
                        "checked, checkable and shortcut belong to the linked Action",
                    );
                }
                if let Some(error) = control_binding_conflict(kind, |name| bindings.contains(name))
                {
                    return fail(b.span, error);
                }
                if b.two_way {
                    if instance {
                        let declaration = scope.owners[owner].properties.get(b.name.as_str())
                            .filter(|property| property.visibility == "in-out" && property.mode != ast::PropertyMode::Formula)
                            .ok_or_else(|| Diagnostic {
                                span: b.span,
                                message: format!("two-way binding requires an in-out component property `{kind}.{}`", b.name),
                            })?;
                        scope.reference(b.span, &b.name, 0, declaration.span, &b.name);
                        let ExprKind::Reference(reference) = &b.value.kind else {
                            return fail(b.span, "two-way binding requires a property reference");
                        };
                        let head = reference
                            .split_once('.')
                            .map_or(reference.as_str(), |(head, _)| head);
                        let value = if scope.parameters.contains_key(head) {
                            let Some(repeat) = scope
                                .repeat_source
                                .as_ref()
                                .filter(|repeat| repeat.item == head)
                            else {
                                return fail(
                                    b.span,
                                    "only the repeated item or one of its fields can be linked",
                                );
                            };
                            let Some((model, span)) = &repeat.property else {
                                return fail(
                                    b.span,
                                    "delegate links require a writable model property",
                                );
                            };
                            let (_, model_type) =
                                scope.property(&repeat.owner, model, true, *span)?;
                            if !matches!(model_type, Type::StringList | Type::RecordList(_)) {
                                return fail(
                                    b.span,
                                    "delegate links require a writable string or record model",
                                );
                            }
                            let value = expression(&b.value, scope, owner)?;
                            if !is_record_projection(&value, head) {
                                return fail(
                                    b.span,
                                    "delegate links require a writable model field",
                                );
                            }
                            value
                        } else {
                            let (target, ty) =
                                scope.property(owner, reference, true, b.value.span)?;
                            ir::Expr::read(target, ty, b.value.span)
                        };
                        if value.ty != declaration.ty {
                            return fail(
                                b.value.span,
                                format!(
                                    "two-way binding requires a writable {} property or model field, found {}",
                                    declaration.ty.name(),
                                    value.ty.name()
                                ),
                            );
                        }
                        lowered.push(LoweredMember::InstanceLink(ir::Binding {
                            initial: b.initial,
                            name: b.name.clone(),
                            value,
                            span: b.span,
                        }));
                        continue;
                    }
                    let field_type = match (kind, b.name.as_str()) {
                        ("TableCell" | "TreeCell", "text") => Some(Type::String),
                        _ if scope.row_template.is_some() => row_editor_type(kind, &b.name),
                        _ => None,
                    };
                    if let Some(field_type) = field_type {
                        let Some(item) = scope.writable_row.as_deref().filter(|item| {
                            matches!(&b.value.kind, ExprKind::Reference(reference)
                                if reference.split('.').next() == Some(*item)
                                    && (kind == "TableCell" || reference.contains('.')))
                        }) else {
                            let message = if kind == "TableCell" {
                                "editable TableCell text requires the repeated item of a writable [string] property or a string field of a writable record list"
                            } else if kind == "TreeCell" {
                                "editable TreeCell text requires a string field of a writable record list"
                            } else if scope.row_template == Some(RowTemplate::Tree) {
                                "tree editor binding requires a matching field of a writable record list"
                            } else if scope.row_template == Some(RowTemplate::List) {
                                "a virtual toggle delegate requires a matching field of a writable record list"
                            } else {
                                "table editor binding requires a matching field of a writable record list"
                            };
                            return fail(b.span, message);
                        };
                        let value = expression(&b.value, scope, owner)?;
                        if !is_record_projection(&value, item) {
                            return fail(b.span, "row editor requires a writable model field");
                        }
                        if value.ty != field_type {
                            let editor = if kind == "TreeCell" {
                                "TreeCell"
                            } else if scope.row_template == Some(RowTemplate::Tree) {
                                kind
                            } else {
                                "table"
                            };
                            return fail(
                                b.value.span,
                                format!(
                                    "type mismatch: {editor} editor expects {}, found {}",
                                    field_type.name(),
                                    value.ty.name()
                                ),
                            );
                        }
                        lowered.push(LoweredMember::RowLink(ir::Binding {
                            initial: b.initial,
                            name: b.name.clone(),
                            value,
                            span: b.span,
                        }));
                        continue;
                    }
                    let expected = match (kind, b.name.as_str()) {
                        _ if viewport_offset => Type::Length,
                        (kind, "text") if text_input(kind) => Type::String,
                        ("CheckBox" | "Switch", "checked") | ("Expander", "expanded") => Type::Bool,
                        ("CheckBox", "check-state") => Type::CheckState,
                        (kind, "checked")
                            if matches!(
                                kind,
                                "MenuItem" | "Action" | "DelayButton" | "GroupBox"
                            ) || builtins::push_button(kind) =>
                        {
                            Type::Bool
                        }
                        (kind, "open")
                            if matches!(kind, "Dialog" | "Drawer" | "PopupWindow")
                                || picker_popup(kind) =>
                        {
                            Type::Bool
                        }
                        ("TableView" | "StandardTableView", "current-row") => Type::Int,
                        (kind, "current-key") if kind == "TreeView" || selection_list(kind) => {
                            Type::Int
                        }
                        ("SwipeDelegate", "open-side") => Type::SwipeSide,
                        ("Timer" | "FrameAnimation" | "GameClock", "running") => Type::Bool,
                        ("SecondaryWindow", "visible") => Type::Bool,
                        ("PageIndicator" | "Tumbler" | "PathView", "current-index") => Type::Int,
                        ("Calendar" | "MonthGrid", "date" | "display-month")
                        | ("DatePickerPopup", "date") => Type::Date,
                        ("TimePicker" | "TimePickerPopup", "time") => Type::Time,
                        ("ColorPickerPopup", "color") => Type::Color,
                        ("FontPickerPopup", "font") => Type::Font,
                        ("Slider" | "Dial" | "DoubleSpinBox", "value") => Type::Float,
                        ("ScrollBar", "position") => Type::Float,
                        ("RangeSlider", "lower-value" | "upper-value") => Type::Float,
                        ("SpinBox", "value")
                        | (
                            "ComboBox" | "RadioGroup" | "ButtonGroup" | "TabWidget" | "TabBar"
                            | "SwipeView" | "StackLayout" | "ListView" | "GridView"
                            | "StandardListView",
                            "current-index",
                        ) => Type::Int,
                        ("ComboBox" | "Tumbler" | "PathView", "current-value") => combo
                            .as_ref()
                            .map_or(Type::String, |combo| combo.value_type.clone()),
                        (kind, "current-value") if builtins::navigation_group(kind) => Type::String,
                        ("RadioGroup" | "ButtonGroup", "current-value") => Type::String,
                        ("ActionGroup", "current-value") => Type::String,
                        ("ComboBox", "edit-text") => Type::String,
                        _ => {
                            return fail(
                                b.span,
                                "two-way binding requires an editable control property",
                            );
                        }
                    };
                    let ExprKind::Reference(reference) = &b.value.kind else {
                        return fail(b.span, "two-way binding requires a property reference");
                    };
                    if kind == "CheckBox"
                        && b.name == "check-state"
                        && let Some(value) = scope.check_group_read(reference, b.span)?
                    {
                        if members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "tristate")) {
                            return fail(b.span, "an aggregate CheckBox uses the group's three-state value without tristate");
                        }
                        lowered.push(LoweredMember::ControlLink(ir::Binding {
                            initial: b.initial,
                            name: b.name.clone(),
                            value,
                            span: b.span,
                        }));
                        continue;
                    }
                    let (target, ty) = scope.property(owner, reference, true, b.value.span)?;
                    if viewport_offset
                        && viewport_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(b.span, "viewport axes require distinct writable properties");
                    }
                    if kind == "RangeSlider"
                        && range_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(
                            b.span,
                            "RangeSlider endpoints require distinct writable properties",
                        );
                    }
                    if matches!(kind, "Calendar" | "MonthGrid")
                        && calendar_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(
                            b.span,
                            "Calendar date and display-month require distinct writable properties",
                        );
                    }
                    if kind == "ComboBox"
                        && matches!(b.name.as_str(), "current-value" | "edit-text")
                        && combo_text_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(
                            b.span,
                            "ComboBox edit-text and current-value require distinct writable properties",
                        );
                    }
                    if ty != expected {
                        return fail(
                            b.span,
                            format!(
                                "two-way binding requires a writable {} property",
                                expected.name()
                            ),
                        );
                    }
                    lowered.push(LoweredMember::ControlLink(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value: ir::Expr::read(target, ty, b.value.span),
                        span: b.span,
                    }));
                    continue;
                }
                if b.name == "model"
                    && let Some(combo) = &combo
                {
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value: combo.model.clone(),
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "FocusScope" && b.name == "game-actions" {
                    scope.require_static_viewport(owner, b.span)?;
                    let value = expression(&b.value, scope, owner)?;
                    validate_scene_record_list_type(
                        &value.ty,
                        value.span,
                        scope,
                        "FocusScope.game-actions",
                        builtins::GAME_ACTION_FIELDS,
                        &[],
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if b.name == "preload-textures" && builtin_property(kind, &b.name).is_some() {
                    let value = expression(&b.value, scope, owner)?;
                    validate_shader_texture_inputs(&value, scope, &value.ty, &b.name)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D"
                    && matches!(
                        b.name.as_str(),
                        "animation-layers"
                            | "animation-node-overrides"
                            | "skin-joints"
                            | "imported-camera-overrides"
                            | "imported-light-overrides"
                    )
                {
                    let value = expression(&b.value, scope, owner)?;
                    match b.name.as_str() {
                        "animation-layers" => {
                            validate_animation_layers(&value.ty, value.span, scope)?
                        }
                        "animation-node-overrides" => validate_scene_record_list_type(
                            &value.ty,
                            value.span,
                            scope,
                            "Model3D animation-node-overrides",
                            &[("node", Type::String)],
                            builtins::SCENE_ANIMATION_NODE_OVERRIDE_OPTIONAL_FIELDS,
                        )?,
                        "imported-camera-overrides" => validate_scene_record_list_type(
                            &value.ty,
                            value.span,
                            scope,
                            "Model3D imported-camera-overrides",
                            &[("node", Type::String)],
                            builtins::SCENE_IMPORTED_CAMERA_OVERRIDE_OPTIONAL_FIELDS,
                        )?,
                        "imported-light-overrides" => validate_scene_record_list_type(
                            &value.ty,
                            value.span,
                            scope,
                            "Model3D imported-light-overrides",
                            &[("node", Type::String)],
                            builtins::SCENE_IMPORTED_LIGHT_OVERRIDE_OPTIONAL_FIELDS,
                        )?,
                        _ => {
                            validate_skin_joints(&value.ty, value.span, scope)?;
                            if !members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "geometry")) {
                                return fail(value.span, "Model3D skin-joints requires geometry.skin-weights");
                            }
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && matches!(b.name.as_str(), "geometry" | "morph-weights") {
                    let value = expression(&b.value, scope, owner)?;
                    if b.name == "geometry" {
                        let has_joints = members.iter().any(|member| {
                            matches!(
                                member, Member::Binding(binding) if binding.name == "skin-joints"
                            )
                        });
                        let weighted = validate_scene_geometry_record(
                            &value.ty, value.span, scope, has_joints,
                        )?;
                        if has_joints && !weighted {
                            return fail(
                                value.span,
                                "Model3D skin-joints requires geometry.skin-weights",
                            );
                        }
                    } else if !matches!(&value.ty, Type::Record(weights) if scope.records.get(weights.as_ref()).is_some_and(|schema| {
                        schema.variants.is_empty() && schema.fields.iter().all(|field| field.ty == Type::Float)
                    })) {
                        return fail(
                            value.span,
                            "Model3D morph-weights requires a record with float fields",
                        );
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && b.name == "random-instances" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_random_instance_settings(value.ty.clone(), value.span, scope)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && b.name == "instance-data" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_instance_channels(
                        value.ty.clone(),
                        scope,
                        value.span,
                        "instance-data",
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Camera3D" && b.name == "camera-projection" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_camera_projection(&value.ty, value.span, scope)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if let Some((required, optional)) = match (kind, b.name.as_str()) {
                    ("RigidBody3D", "inertia-matrix") => {
                        Some((builtins::PHYSICS_INERTIA_MATRIX_FIELDS, &[][..]))
                    }
                    ("RigidBody3D" | "CharacterController3D", "physics-material") => {
                        Some((&[][..], builtins::PHYSICS_MATERIAL_FIELDS))
                    }
                    _ => None,
                } {
                    let value = expression(&b.value, scope, owner)?;
                    let subject = format!("{kind} {}", b.name);
                    let Type::Record(record) = &value.ty else {
                        return fail(value.span, format!("{subject} requires a record"));
                    };
                    validate_scene_record_fields(
                        record, value.span, scope, &subject, required, optional,
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "RigidBody3D"
                    && b.name == "mass-mode"
                    && let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &b.value.kind
                    && serde_json::from_str::<String>(value).is_ok_and(|mode| {
                        !builtins::SCENE_PHYSICS_MASS_MODES
                            .iter()
                            .any(|(name, _)| *name == mode)
                    })
                {
                    return fail(b.value.span, "unknown RigidBody3D mass-mode");
                }
                if kind == "SceneView3D" && b.name == "environment-settings" {
                    let value = expression(&b.value, scope, owner)?;
                    let Type::Record(record) = &value.ty else {
                        return fail(
                            value.span,
                            "SceneView3D environment-settings requires a record",
                        );
                    };
                    let Some(schema) = scope
                        .records
                        .get(record.as_ref())
                        .filter(|schema| schema.variants.is_empty())
                    else {
                        return fail(
                            value.span,
                            "SceneView3D environment-settings requires a record",
                        );
                    };
                    for field in &schema.fields {
                        let Some((_, expected)) = builtins::SCENE_ENVIRONMENT_FIELDS
                            .iter()
                            .find(|(name, _)| *name == field.name)
                        else {
                            return fail(
                                value.span,
                                format!("unknown 3D environment field `{}`", field.name),
                            );
                        };
                        if &field.ty != expected {
                            return fail(
                                value.span,
                                format!(
                                    "3D environment field `{}` requires type {}",
                                    field.name,
                                    expected.name()
                                ),
                            );
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && matches!(b.name.as_str(), "material" | "material-slots")
                    || matches!(kind, "Path3D" | "Decal3D") && b.name == "material"
                {
                    let value = expression(&b.value, scope, owner)?;
                    match &value.ty {
                        Type::MeshMaterial3D if b.name == "material" => {}
                        Type::Record(record) if b.name == "material" => {
                            validate_scene_material(&value, scope, record)?;
                        }
                        Type::Record(record) => {
                            validate_scene_material_slots(&value, scope, record)?;
                        }
                        _ => {
                            return fail(
                                value.span,
                                format!(
                                    "{kind} material bindings require a record or a meshmaterial3d material"
                                ),
                            );
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Path3D" && b.name == "path-points" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_scene_records(
                        &value,
                        scope,
                        "3D path points",
                        builtins::PATH3D_WAYPOINT_FIELDS,
                        &[],
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "SceneView3D"
                    && matches!(
                        b.name.as_str(),
                        "model"
                            | "render-models"
                            | "scissor-rect"
                            | "lights"
                            | "environment-sky"
                            | "skybox-sky"
                            | "reflection-probes"
                            | "fog-volumes"
                            | "section-planes"
                            | "scene-effects"
                            | "scene-captures"
                            | "particle-emitters"
                            | "particle-instance-models"
                            | "particle-affectors"
                    )
                {
                    let value = expression(&b.value, scope, owner)?;
                    if b.name == "render-models" {
                        let Type::Record(record) = &value.ty else {
                            return fail(value.span, "3D viewport render-models requires a record");
                        };
                        validate_model_selection(
                            record,
                            scope,
                            value.span,
                            "3D viewport render-models",
                            &[],
                        )?;
                    } else if b.name == "scissor-rect" {
                        let Type::Record(record) = &value.ty else {
                            return fail(
                                value.span,
                                "3D viewport scissor requires a rectangle record",
                            );
                        };
                        for (field, expected) in builtins::SCENE_SCISSOR_FIELDS {
                            let actual = record_field_type(&scope.records, record, field);
                            if actual.as_ref() != Some(expected)
                                && !(*field == "enabled" && actual.is_none())
                            {
                                return fail(
                                    value.span,
                                    format!(
                                        "3D viewport scissor requires a {} field named `{field}`",
                                        expected.name()
                                    ),
                                );
                            }
                        }
                    } else if matches!(b.name.as_str(), "environment-sky" | "skybox-sky") {
                        let Type::Record(sky) = &value.ty else {
                            return fail(value.span, "3D sky input requires a sky record");
                        };
                        let Some(schema) = scope
                            .records
                            .get(sky.as_ref())
                            .filter(|schema| schema.variants.is_empty())
                        else {
                            return fail(value.span, "3D sky input requires a sky record");
                        };
                        for (name, expected) in builtins::SCENE_SKY_FIELDS {
                            if let Some(field) =
                                schema.fields.iter().find(|field| field.name == *name)
                                && field.ty != *expected
                            {
                                return fail(
                                    value.span,
                                    format!(
                                        "3D sky record requires a {} field named `{name}`",
                                        expected.name()
                                    ),
                                );
                            }
                        }
                        if let Some(uniforms) = schema
                            .fields
                            .iter()
                            .find(|field| field.name == "shader-uniforms")
                        {
                            let Type::Record(record) = &uniforms.ty else {
                                return fail(
                                    value.span,
                                    "3D sky shader-uniforms requires a record",
                                );
                            };
                            let Some(layout) = scope
                                .records
                                .get(record.as_ref())
                                .filter(|record| record.variants.is_empty())
                            else {
                                return fail(
                                    value.span,
                                    "3D sky shader-uniforms requires a record",
                                );
                            };
                            for field in &layout.fields {
                                if !builtins::SHADER_UNIFORM_TYPES.contains(&field.ty) {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D sky uniform `{}` has unsupported type {}",
                                            field.name,
                                            field.ty.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Some(textures) = schema
                            .fields
                            .iter()
                            .find(|field| field.name == "shader-textures")
                        {
                            validate_shader_texture_inputs(
                                &value,
                                scope,
                                &textures.ty,
                                "sky shader-textures",
                            )?;
                        }
                    } else if b.name == "lights" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D lights",
                            builtins::SCENE_LIGHT_FIELDS,
                            builtins::SCENE_LIGHT_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "particle-instance-models" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D particle instance models",
                            builtins::SCENE_PARTICLE_INSTANCE_MODEL_FIELDS,
                            &[],
                        )?;
                    } else if b.name == "particle-emitters" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D particle emitters",
                            builtins::SCENE_PARTICLE_FIELDS,
                            builtins::SCENE_PARTICLE_OPTIONAL_FIELDS,
                        )?;
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(lights) =
                                record_field_type(&scope.records, emitter, "particle-lights")
                        {
                            validate_scene_record_list_type(
                                &lights,
                                value.span,
                                scope,
                                "3D particle-lights",
                                builtins::SCENE_LIGHT_FIELDS,
                                builtins::SCENE_LIGHT_OPTIONAL_FIELDS,
                            )?;
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(variation) =
                                record_field_type(&scope.records, emitter, "color-variation")
                        {
                            let schema = match variation {
                                Type::Record(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(schema) = schema else {
                                return fail(
                                    value.span,
                                    "3D particle color-variation requires an RGBA record",
                                );
                            };
                            for (channel, expected) in
                                builtins::SCENE_PARTICLE_COLOR_VARIATION_FIELDS
                            {
                                if let Some(field) =
                                    schema.fields.iter().find(|field| field.name == *channel)
                                    && field.ty != *expected
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D particle color-variation requires a {} field named `{channel}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(bursts) =
                                record_field_type(&scope.records, emitter, "bursts")
                        {
                            let schema = match bursts {
                                Type::RecordList(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(schema) = schema else {
                                return fail(
                                    value.span,
                                    "3D bursts requires a list of emission event records",
                                );
                            };
                            let declares =
                                |name| schema.fields.iter().any(|field| field.name == name);
                            if declares("orientation") && !declares("position") {
                                return fail(
                                    value.span,
                                    "3D burst orientation requires a world position",
                                );
                            }
                            let required = builtins::SCENE_PARTICLE_BURST_FIELDS;
                            let optional = builtins::SCENE_PARTICLE_BURST_OPTIONAL_FIELDS;
                            for (name, expected) in required.iter().chain(optional) {
                                let field = schema.fields.iter().find(|field| field.name == *name);
                                if (required.iter().any(|(field, _)| field == name)
                                    || field.is_some())
                                    && field.map(|field| &field.ty) != Some(expected)
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D bursts requires a {} field named `{name}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(track) =
                                record_field_type(&scope.records, emitter, "emission-track")
                        {
                            let keys = match track {
                                Type::RecordList(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(keys) = keys else {
                                return fail(
                                    value.span,
                                    "3D emission-track requires a list of keyframe records",
                                );
                            };
                            for (name, expected) in builtins::SCENE_PARTICLE_EMISSION_KEY_FIELDS {
                                let field = keys.fields.iter().find(|field| field.name == *name);
                                if (*name != "orientation" || field.is_some())
                                    && field.map(|field| &field.ty) != Some(expected)
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D emission-track requires a {} field named `{name}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(animation) =
                                record_field_type(&scope.records, emitter, "emission-animation")
                        {
                            let schema = match animation {
                                Type::Record(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(schema) = schema else {
                                return fail(value.span, "3D emission-animation requires a record");
                            };
                            if !schema
                                .fields
                                .iter()
                                .any(|field| matches!(field.name.as_str(), "mesh" | "mesh-asset"))
                            {
                                return fail(
                                    value.span,
                                    "3D emission-animation requires mesh or mesh-asset",
                                );
                            }
                            for (name, expected) in
                                builtins::SCENE_PARTICLE_EMISSION_ANIMATION_FIELDS
                            {
                                let field = schema.fields.iter().find(|field| field.name == *name);
                                if (matches!(*name, "node" | "clip") || field.is_some())
                                    && field.map(|field| &field.ty) != Some(expected)
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D emission-animation requires a {} field named `{name}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                    } else if b.name == "particle-affectors" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D particle affectors",
                            builtins::SCENE_PARTICLE_AFFECTOR_FIELDS,
                            builtins::SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "section-planes" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D section planes",
                            builtins::SCENE_SECTION_PLANE_FIELDS,
                            builtins::SCENE_SECTION_PLANE_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "fog-volumes" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D fog volumes",
                            builtins::SCENE_FOG_VOLUME_FIELDS,
                            builtins::SCENE_FOG_VOLUME_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "scene-captures" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D scene captures",
                            builtins::SCENE_CAPTURE_FIELDS,
                            builtins::SCENE_CAPTURE_OPTIONAL_FIELDS,
                        )?;
                        if let Type::RecordList(capture) = &value.ty
                            && let Some(effects) =
                                record_field_type(&scope.records, capture, "effects")
                        {
                            validate_scene_effect_list(
                                &effects,
                                value.span,
                                scope,
                                "3D capture effects",
                            )?;
                        }
                        if let Type::RecordList(capture) = &value.ty
                            && let Some(material) =
                                record_field_type(&scope.records, capture, "override-material")
                        {
                            validate_capture_material(&value, scope, &material)?;
                        }
                        if let Type::RecordList(capture) = &value.ty
                            && let Some(textures) =
                                record_field_type(&scope.records, capture, "augment-textures")
                        {
                            validate_shader_texture_inputs(
                                &value,
                                scope,
                                &textures,
                                "augment-textures",
                            )?;
                        }
                        if let Type::RecordList(capture) = &value.ty {
                            if let Some(outputs) =
                                record_field_type(&scope.records, capture, "color-attachments")
                            {
                                validate_scene_record_list_type(
                                    &outputs,
                                    value.span,
                                    scope,
                                    "3D capture color attachments",
                                    &[("name", Type::String)],
                                    &[("format", Type::String), ("main", Type::Bool)],
                                )?;
                            }
                            if let Some(attachment) = record_field_type(
                                &scope.records,
                                capture,
                                "depth-stencil-attachment",
                            ) {
                                let Type::Record(record) = attachment else {
                                    return fail(
                                        value.span,
                                        "3D capture depth-stencil-attachment requires a record",
                                    );
                                };
                                validate_scene_record_fields(
                                    &record,
                                    value.span,
                                    scope,
                                    "3D capture depth-stencil-attachment",
                                    &[],
                                    &[
                                        ("depth-name", Type::String),
                                        ("stencil-name", Type::String),
                                        ("format", Type::String),
                                    ],
                                )?;
                            }
                            validate_capture_models(capture, scope, value.span)?;
                            validate_capture_shader_constants(capture, scope, value.span)?;
                            if let Some(uniforms) =
                                record_field_type(&scope.records, capture, "augment-uniforms")
                            {
                                validate_shader_uniform_record(
                                    &uniforms,
                                    scope,
                                    value.span,
                                    "3D capture augment-uniforms",
                                )?;
                            }
                            if let Some(state) =
                                record_field_type(&scope.records, capture, "pipeline-state")
                            {
                                validate_capture_pipeline_state(state, scope, value.span, false)?;
                            }
                            if let Some(subpasses) =
                                record_field_type(&scope.records, capture, "subpasses")
                            {
                                validate_scene_record_list_type(
                                    &subpasses,
                                    value.span,
                                    scope,
                                    "3D capture subpasses",
                                    &[],
                                    builtins::SCENE_CAPTURE_SUBPASS_FIELDS,
                                )?;
                                if let Type::RecordList(subpass) = subpasses {
                                    validate_capture_models(&subpass, scope, value.span)?;
                                    validate_capture_shader_constants(&subpass, scope, value.span)?;
                                    if let Some(uniforms) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "augment-uniforms",
                                    ) {
                                        validate_shader_uniform_record(
                                            &uniforms,
                                            scope,
                                            value.span,
                                            "3D capture subpass augment-uniforms",
                                        )?;
                                    }
                                    if let Some(textures) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "augment-textures",
                                    ) {
                                        validate_shader_texture_inputs(
                                            &value,
                                            scope,
                                            &textures,
                                            "augment-textures",
                                        )?;
                                    }
                                    if let Some(state) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "pipeline-state",
                                    ) {
                                        validate_capture_pipeline_state(
                                            state, scope, value.span, true,
                                        )?;
                                    }
                                    if let Some(material) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "override-material",
                                    ) {
                                        validate_capture_material(&value, scope, &material)?;
                                    }
                                }
                            }
                        }
                    } else if b.name == "scene-effects" {
                        validate_scene_effect_list(
                            &value.ty,
                            value.span,
                            scope,
                            "3D effect passes",
                        )?;
                    } else if b.name == "reflection-probes" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D reflection probes",
                            builtins::SCENE_REFLECTION_FIELDS,
                            builtins::SCENE_REFLECTION_OPTIONAL_FIELDS,
                        )?;
                    } else {
                        validate_scene_model(&value, scope)?;
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if matches!(
                    (kind, b.name.as_str()),
                    ("CustomRender", "shader-uniforms") | ("SceneView3D", "scene-effect-uniforms")
                ) {
                    if b.two_way {
                        return fail(
                            b.span,
                            format!("{} requires a one-way record binding", b.name),
                        );
                    }
                    let value = expression(&b.value, scope, owner)?;
                    validate_shader_uniform_record(&value.ty, scope, value.span, &b.name)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Rectangle"
                    && matches!(
                        b.name.as_str(),
                        "canvas-commands"
                            | "canvas-request-commands"
                            | "canvas-request-sources"
                            | "canvas-image-requests"
                    )
                {
                    if b.two_way {
                        return fail(
                            b.span,
                            format!("{} requires a one-way model binding", b.name),
                        );
                    }
                    let value = expression(&b.value, scope, owner)?;
                    let Type::RecordList(outer) = &value.ty else {
                        return fail(b.span, format!("{} requires a record model", b.name));
                    };
                    match b.name.as_str() {
                        "canvas-image-requests" => {
                            for (field, ty) in builtins::CANVAS_IMAGE_REQUEST_FIELDS {
                                if record_field_type(&scope.records, outer, field).as_ref()
                                    != Some(ty)
                                {
                                    return fail(
                                        b.span,
                                        format!(
                                            "Canvas image request requires a {} field named `{field}`",
                                            ty.name()
                                        ),
                                    );
                                }
                            }
                        }
                        "canvas-request-sources" => {
                            validate_canvas_snapshot_source(scope, outer, b.span)?
                        }
                        _ => validate_canvas_commands(scope, outer, b.span)?,
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "StandardTableView" && b.name == "columns-model" {
                    // Lowered together with the row schema from the model binding.
                    continue;
                }
                if kind == "StandardTableView" && b.name == "model" {
                    let value = expression(&b.value, scope, owner)?;
                    let Type::RecordList(name) = &value.ty else {
                        return fail(b.span, "StandardTableView model requires a record list");
                    };
                    let mut editable = false;
                    for member in members {
                        if let Member::Binding(field) = member
                            && field.name == "row-header-field"
                        {
                            check_table_display_field(
                                field,
                                &scope.records,
                                name,
                                "row-header-field",
                            )?;
                        }
                        let Member::Element(column) = member else {
                            continue;
                        };
                        if column.ty != "TableColumn" {
                            continue;
                        }
                        check_standard_column(column, &scope.records, name)?;
                        editable |= column.members.iter().any(|member| {
                            matches!(member, Member::Binding(binding) if binding.name == "editable")
                        });
                    }
                    if let Some(columns) = named_binding(members, "columns-model") {
                        editable |= lower_model_columns(columns, name, scope, owner, lowered)?;
                    }
                    if editable {
                        let ExprKind::Reference(reference) = &b.value.kind else {
                            return fail(
                                b.span,
                                "editable columns require a writable model property",
                            );
                        };
                        scope.property(owner, reference, true, b.value.span)?;
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "StandardListView" && b.name == "model" {
                    let value = expression(&b.value, scope, owner)?;
                    match &value.ty {
                        Type::StringList if text_role.is_none() => {}
                        Type::RecordList(name) => {
                            let field = text_role.as_deref().unwrap_or("text");
                            if record_field_type(&scope.records, name, field) != Some(Type::String)
                            {
                                return fail(
                                    b.span,
                                    format!(
                                        "StandardListView model requires a string field named `{field}`"
                                    ),
                                );
                            }
                        }
                        Type::StringList => {
                            return fail(
                                b.span,
                                "StandardListView text-role requires a record model",
                            );
                        }
                        _ => {
                            return fail(
                                b.span,
                                "StandardListView model requires [string] or a record list",
                            );
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                let placement = if instance && !secondary_content {
                    layout_item_property(&b.name)
                } else {
                    None
                };
                let ty = if b.name == "current-value"
                    && let Some(combo) = &combo
                {
                    combo.value_type.clone()
                } else if let Some(ty) = &placement {
                    ty.clone()
                } else if instance {
                    let (_, ty) =
                        scope.property(owner, &format!("self.{}", b.name), false, b.span)?;
                    if let Some(declaration) = scope.owners[owner].properties.get(b.name.as_str()) {
                        if !matches!(declaration.visibility.as_str(), "in" | "in-out")
                            || declaration.mode == ast::PropertyMode::Formula
                        {
                            return fail(b.span, format!("property `{}` is read-only", b.name));
                        }
                        scope.reference(b.span, &b.name, 0, declaration.span, &b.name);
                    }
                    ty
                } else {
                    builtin_property(source_kind, &b.name).ok_or_else(|| Diagnostic {
                        span: b.span,
                        message: format!("unknown property `{}.{}`", kind, b.name),
                    })?
                };
                let value = if let Some(value) = anchor_reference(&b.name, &b.value, scope, owner)?
                {
                    value
                } else if relative_size(kind, &b.name, &ty) {
                    let value = expression(&b.value, scope, owner)?;
                    if value.ty == Type::Percent {
                        value
                    } else {
                        coerce(value, ty)?
                    }
                } else {
                    expression_as(&b.value, scope, owner, ty)?
                };
                if kind == "StackView" && b.name == "initial-page" {
                    scope.check_stack_route(owner, &value)?;
                }
                if kind == "Area2D"
                    && b.name == "area-shape"
                    && value.op == "literal"
                    && !serde_json::from_str::<String>(&value.value).is_ok_and(|name| {
                        builtins::AREA_2D_SHAPES
                            .iter()
                            .any(|(shape, _)| *shape == name)
                    })
                {
                    return fail(
                        b.value.span,
                        "Area2D area-shape requires rectangle, ellipse, or capsule",
                    );
                }
                if kind == "TreeRow"
                    && matches!(b.name.as_str(), "key" | "parent-key")
                    && !scope.repeat_source.as_ref().is_some_and(|repeat| {
                        value.op == "get_field" && is_record_projection(&value, &repeat.item)
                    })
                {
                    return fail(
                        b.span,
                        format!(
                            "TreeRow {} requires an integer field of the repeated record",
                            b.name
                        ),
                    );
                }
                if b.name == "cross-axis-alignment"
                    && value.op == "literal"
                    && value.value == "auto"
                {
                    return fail(b.span, "`auto` is only valid for cross-axis-self-alignment");
                }
                let binding = ir::Binding {
                    initial: b.initial,
                    name: b.name.clone(),
                    value,
                    span: b.span,
                };
                lowered.push(if placement.is_some() {
                    LoweredMember::InstanceLayout(binding)
                } else {
                    LoweredMember::Binding(binding)
                });
            }
            Member::Element(e) => element(
                (&e.ty, e.id.as_deref(), e.span, e.view_match.as_ref()),
                &e.members,
                scope,
                &key(e, owner, index),
                e.condition.as_ref(),
                e.repeat.as_ref(),
                lowered,
            )?,
            Member::Handler(h) if clipboard_parser && h.name == "clipboard-paste" => {}
            Member::Handler(h) if instance => {
                let info = scope
                    .callback_info(owner, &h.name)
                    .ok_or_else(|| Diagnostic {
                        span: h.span,
                        message: format!("unknown callback `{kind}.{}`", h.name),
                    })?;
                if !handlers.insert(&h.name) {
                    return fail(h.span, "duplicate instance callback handler");
                }
                let mut callback = lower_callable(info, Some(h), scope, owner)?;
                callback.span = h.span;
                callback.alias = None;
                lowered.push(LoweredMember::InstanceHandler(callback));
            }
            Member::Handler(h) if scope.callback_info(owner, &h.name).is_some() => {}
            Member::Handler(h) if !root || control_event(kind, &h.name) => {
                if has_action && linked_action_owns_handler(&h.name) {
                    return fail(h.span, "activation handler belongs to the linked Action");
                }
                if !builtin_event(kind, &h.name) {
                    return fail(h.span, format!("unknown event `{kind}.{}`", h.name));
                }
                let close_requested = is_window(kind) && h.name == "close-requested";
                let gamepad_changed = is_window(kind) && h.name == builtins::GAMEPAD_CHANGED;
                let application_state_changed =
                    is_window(kind) && h.name == builtins::APPLICATION_STATE_CHANGED;
                let leave_requested = kind == "StackPage" && h.name == "leave-requested";
                let scrolled = matches!(h.name.as_str(), "scrolled" | "flicked");
                let row_link_event = kind == "StyledText"
                    && h.name == "link-activated"
                    && scope.repeat_source.is_some();
                if (close_requested || gamepad_changed || application_state_changed) && !root {
                    return fail(
                        h.span,
                        format!("{} requires the component's root Window", h.name),
                    );
                }
                if id.is_none()
                    && !virtual_delegate
                    && !matches!(kind, "MenuItem" | "Shortcut")
                    && !close_requested
                    && !gamepad_changed
                    && !application_state_changed
                    && !(builtins::push_button(kind)
                        && named_binding(members, "checkable").is_some()
                        && matches!(h.name.as_str(), "clicked" | "toggled"))
                    && !row_link_event
                    && !(root && scrolled)
                    && !(root
                        && matches!(
                            kind,
                            "ListView"
                                | "GridView"
                                | "StandardListView"
                                | "SwipeView"
                                | "SwipeDelegate"
                                | "TabBar"
                                | "PageIndicator"
                                | "Calendar"
                                | "MonthGrid"
                                | "TimePicker"
                                | "TimePickerPopup"
                                | "DatePickerPopup"
                                | "ColorPickerPopup"
                                | "FontPickerPopup"
                                | "StackView"
                                | "TreeView"
                                | "TableView"
                                | "StandardTableView"
                                | "TextEdit"
                                | "TextArea"
                                | "Dialog"
                                | "Drawer"
                                | "SplitView"
                                | "RangeSlider"
                                | "Dial"
                                | "DoubleSpinBox"
                                | "SearchField"
                                | "Tumbler"
                                | "PathView"
                                | "DelayButton"
                                | "CheckBox"
                                | "GroupBox"
                                | "Expander"
                                | "FocusScope"
                                | "WheelHandler"
                                | "HoverHandler"
                                | "TouchArea"
                        ))
                {
                    return fail(
                        h.span,
                        "elements with handlers require an id (`name := Button { ... }`)",
                    );
                }
                let scene_parameters = if kind == "Repeater3D" {
                    let delegate = scene_repeater_delegate(members).ok_or_else(|| Diagnostic {
                        span: h.span,
                        message: "invalid Repeater3D delegate".into(),
                    })?;
                    Some(builtins::scene_repeater_event_types(delegate))
                } else {
                    None
                };
                let parameter_types = if let Some(types) = &scene_parameters {
                    types.as_slice()
                } else if let Some(types) =
                    builtins::area_2d_crossing_parameters(kind, &h.name, h.parameters.len())
                {
                    types
                } else {
                    event_parameters(
                        kind,
                        &h.name,
                        combo.as_ref().map(|combo| &combo.value_type),
                        h.span,
                    )?
                };
                if h.parameters.len() != parameter_types.len() {
                    let message = if kind == "Area2D" && h.name == "area-crossed" {
                        "event area-crossed expects a string tag, an int handle and an optional float fraction".into()
                    } else if parameter_types.is_empty() {
                        format!("event {} takes no parameters", h.name)
                    } else if kind == "Repeater3D" {
                        format!(
                            "event {} expects an int index and a {} handle",
                            h.name,
                            parameter_types[1].name()
                        )
                    } else if kind == "GameClock" {
                        "event step expects delta: float, elapsed: float and tick: int".into()
                    } else if kind == "FrameAnimation" {
                        "event triggered expects frame-time: float, elapsed-time: float and current-frame: int".into()
                    } else if kind == "RangeSlider" {
                        format!("event {} expects two float parameters", h.name)
                    } else if matches!(
                        h.name.as_str(),
                        "current-cell-changed" | "column-moved" | "tab-moved" | "page-moved"
                    ) {
                        format!("event {} expects two int parameters", h.name)
                    } else if h.name == "tab-close-requested" {
                        "event tab-close-requested expects an int index and a string value".into()
                    } else if gamepad_changed {
                        format!(
                            "event {} expects {} parameters",
                            h.name,
                            parameter_types.len()
                        )
                    } else if h.name == "row-moved" {
                        "event row-moved expects three int parameters".into()
                    } else if kind == "StackView" {
                        format!("event {} expects a string page and an int depth", h.name)
                    } else if leave_requested {
                        "event leave-requested expects a string destination and a bool removing flag".into()
                    } else {
                        format!(
                            "event {} expects one {} parameter",
                            h.name,
                            parameter_types[0].name()
                        )
                    };
                    return fail(h.span, message);
                }
                let parameters = h
                    .parameters
                    .iter()
                    .zip(parameter_types)
                    .map(|(name, ty)| {
                        check_name(name, h.span)?;
                        Ok(ast::Parameter {
                            name: name.clone(),
                            ty: ty.clone(),
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                if !handlers.insert(&h.name) {
                    return fail(h.span, "duplicate event handler");
                }
                let mut handler_scope = scope.clone();
                let hit_test = kind == "TouchArea" && h.name == "hit-test";
                handler_scope.effects_allowed = !hit_test;
                let row_button_event =
                    builtins::push_button(kind) && matches!(h.name.as_str(), "clicked" | "toggled");
                if !virtual_delegate && !row_button_event && !row_link_event {
                    handler_scope.parameters.clear();
                    handler_scope.parameter_sites.clear();
                    handler_scope.slot_aliases.clear();
                }
                handler_scope.record_handler_parameters(h);
                handler_scope.parameters.extend(
                    parameters
                        .iter()
                        .map(|parameter| (parameter.name.clone(), parameter.ty.clone())),
                );
                let mut body = statement_block(&h.statements, &mut handler_scope, owner)?;
                let result = if let Some(ty) = event_return_type(kind, &h.name) {
                    let Some(expr) = &h.result else {
                        let message = if ty == Type::Bool {
                            format!("{} must return a bool", h.name)
                        } else {
                            "input handlers must return EventResult.accept or EventResult.reject"
                                .into()
                        };
                        return fail(h.span, message);
                    };
                    Some(expression_as(expr, &handler_scope, owner, ty)?)
                } else {
                    if let Some(expr) = &h.result {
                        body.push(discarded_call(expr, &handler_scope, owner)?);
                    }
                    None
                };
                lowered.push(LoweredMember::Handler(ir::Callback {
                    name: h.name.clone(),
                    parameters,
                    body,
                    span: h.span,
                    result,
                    pure: false,
                    alias: None,
                    has_handler: true,
                    composed_body: handler_scope.caller_lexical_scope(owner) != 0,
                }));
            }
            Member::Property(p) if !root => {
                lowered.push(LoweredMember::Property(property(p, scope, owner)?));
            }
            Member::Animation(animation) => {
                let target = &animation.property;
                if !animations.insert(target) {
                    return fail(
                        animation.span,
                        format!("duplicate animation for `{target}`"),
                    );
                }
                if let Some(error) = animation_target_error(kind, target, root) {
                    return fail(animation.span, error);
                }
                lowered.push(LoweredMember::Animation(lower_animation(
                    animation, scope, owner,
                )?));
            }
            _ => {}
        }
    }
    lowered.push(LoweredMember::EndElement);
    Ok(())
}

fn anchor_reference(
    property: &str,
    expr: &ast::Expr,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<Option<ir::Expr>> {
    let lines = anchor_target_lines(property);
    if lines.is_none() && !ANCHOR_MARGINS.contains(&property) {
        return Ok(None);
    }
    let node = &scope.owners[owner];
    let Some(parent) = node.parent.as_deref() else {
        return fail(expr.span, "anchor requires a layout parent");
    };
    let mut parent_kind = scope.owners[parent].kind.as_str();
    while let Some(base) = scope.definitions.and_then(|defs| defs.get(parent_kind)) {
        parent_kind = base.base.as_str();
    }
    if !anchor_placement_allowed(parent_kind, &node.kind) {
        return fail(
            expr.span,
            format!(
                "`{property}` requires an absolute placement slot; `{parent_kind}` places this child"
            ),
        );
    }
    let (Some(lines), ExprKind::Reference(reference)) = (lines, &expr.kind) else {
        return Ok(None);
    };
    let whole = lines.is_empty();
    let (target, edge) = match reference.split_once('.') {
        None if whole => (reference.as_str(), None),
        Some((target, edge))
            if !whole
                && matches!(
                    edge,
                    "left"
                        | "right"
                        | "horizontal-center"
                        | "top"
                        | "bottom"
                        | "vertical-center"
                        | "baseline"
                ) =>
        {
            if !lines.split_ascii_whitespace().any(|line| line == edge) {
                return fail(
                    expr.span,
                    "anchor line must be on the same axis as the property",
                );
            }
            (target, Some(edge))
        }
        _ => return Ok(None),
    };
    let target = if target == "parent" {
        "parent"
    } else {
        let Some(node) = scope.owners.get(target) else {
            return fail(expr.span, format!("unknown anchor target `{target}`"));
        };
        if target == owner || (target != parent && node.parent.as_deref() != Some(parent)) {
            return fail(expr.span, "anchor target must be a parent or sibling");
        }
        if !geometry_owner(&node.kind) {
            return fail(expr.span, "anchor target must have layout geometry");
        }
        if target != "root" {
            scope.reference(expr.span, reference, 0, node.span, target);
        }
        if target == parent { "parent" } else { target }
    };
    let target = edge.map_or_else(|| target.to_owned(), |edge| format!("{target}.{edge}"));
    Ok(Some(ir::Expr::literal(
        Type::String,
        string_literal_spelling(&target),
        expr.span,
    )))
}

fn state_target<'a>(
    reference: &'a str,
    owner: &'a str,
    scope: &'a Scope<'_>,
    span: Span,
) -> Result<(&'a str, &'a str, Type, bool)> {
    let (target, property) = reference.split_once('.').unwrap_or((owner, reference));
    let target = scope.receiver(owner, target).unwrap_or(target);
    let Some(element) = scope.owners.get(target) else {
        return fail(span, format!("unknown state target `{target}`"));
    };
    let mut path = target;
    while path != owner {
        let current = &scope.owners[path];
        if current.repeated {
            return fail(span, "state targets cannot cross a repetition boundary");
        }
        let Some(parent) = current.parent.as_deref() else {
            return fail(
                span,
                "state targets must belong to the declaring element or its descendants",
            );
        };
        path = parent;
    }
    if !visual_state_target(&element.kind) {
        return fail(
            span,
            "state targets must be visual elements or component instances",
        );
    }
    if element.members.iter().any(|member| {
        matches!(member, Member::Binding(binding)
        if binding.name == property && binding.two_way)
    }) {
        return fail(
            span,
            format!("state cannot override two-way property `{reference}`"),
        );
    }
    let kind = element.kind.as_str();
    if element.instance {
        let secondary = element
            .parent
            .as_deref()
            .is_some_and(|parent| scope.owners[parent].kind == "SecondaryWindow");
        if !secondary && let Some(ty) = layout_item_property(property) {
            return Ok((target, property, ty, false));
        }
        let Some(input) = element.properties.get(property) else {
            return fail(span, format!("unknown component input `{reference}`"));
        };
        if input.mode == ast::PropertyMode::Formula
            || !matches!(input.visibility.as_str(), "in" | "in-out")
        {
            return fail(
                span,
                format!("state requires a public writable component input `{reference}`"),
            );
        }
        scope.member_reference(span, reference, target, input.span, property);
        return Ok((target, property, input.ty.clone(), true));
    }
    let Some(ty) = state_property(kind, property) else {
        return fail(span, format!("state cannot override `{kind}.{property}`"));
    };
    Ok((target, property, ty, false))
}

pub fn visual_state_target(kind: &str) -> bool {
    item_visual_state_target(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_visual_state_target(kind: ItemKind) -> bool {
    !item_nonvisual_element(kind) && kind != ItemKind::TableColumn
}

fn item_button_appearance_control(kind: ItemKind) -> bool {
    kind.is_push_button()
        || matches!(
            kind,
            ItemKind::DelayButton | ItemKind::DialogButton | ItemKind::StandardButton
        )
}

pub fn state_property(kind: &str, property: &str) -> Option<Type> {
    item_state_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        property,
    )
}

pub fn item_state_property(kind: ItemKind, property: &str) -> Option<Type> {
    if kind.is_component_loader()
        && matches!(
            property,
            "active" | "source" | "source-url" | "asynchronous" | "status"
        )
    {
        return None;
    }
    let visual = layout_item_property(property).is_some()
        || box_shadow_type(property).is_some()
        || kind.is_spatial() && matches!(property, "position" | "orientation" | "scale" | "pivot")
        || kind == ItemKind::Camera3D
            && (builtins::SCENE_CAMERA_LENS_FLOATS.contains(&property)
                || property == "camera-clip-normal")
        || property == "clip"
        || kind == ItemKind::ProgressIndicator
            && matches!(property, "minimum" | "maximum" | "progress")
        || item_button_appearance_control(kind) && matches!(property, "primary" | "flat")
        || kind == ItemKind::RoundButton && property == "radius"
        || kind == ItemKind::ToolSeparator
            && matches!(property, "orientation" | "stroke-width" | "padding")
        || (item_pane(kind) || builtins::item_text_editor(kind))
            && matches!(
                property,
                "padding" | "padding-left" | "padding-right" | "padding-top" | "padding-bottom"
            )
        || matches!(
            property,
            "x" | "y"
                | "width"
                | "height"
                | "background"
                | "color"
                | "border-width"
                | "border-color"
                | "border-radius"
                | "border-top-left-radius"
                | "border-top-right-radius"
                | "border-bottom-left-radius"
                | "border-bottom-right-radius"
                | "visible"
                | "enabled"
                | "link-color"
                | "selection-color"
                | "selected-text-color"
                | "placeholder-text-color"
                | "font-family"
                | "font-weight"
                | "font-italic"
                | "font-size"
                | "accessible-name"
                | "accessible-description"
                | "title"
                | "source"
                | "source-clip-x"
                | "source-clip-y"
                | "source-clip-width"
                | "source-clip-height"
                | "horizontal-tile-mode"
                | "vertical-tile-mode"
                | "image-rendering"
                | "colorize"
                | "fill"
                | "stroke"
                | "stroke-width"
        )
        || property == "text"
            && matches!(
                kind,
                ItemKind::Text
                    | ItemKind::Label
                    | ItemKind::StyledText
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DialogButton
                    | ItemKind::DelayButton
                    | ItemKind::StandardButton
                    | ItemKind::CheckBox
                    | ItemKind::RadioButton
                    | ItemKind::Switch
                    | ItemKind::MenuItem
            );
    item_builtin_property(kind, property).filter(|_| visual)
}

fn lower_states(
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Option<(ir::StateSelection, BTreeMap<String, StateTarget>)>> {
    let mut selection = ir::StateSelection {
        owner: owner.into(),
        cases: Vec::new(),
        span,
    };
    let mut targets: BTreeMap<String, StateTarget> = BTreeMap::new();
    let mut names = BTreeSet::new();
    for state in members
        .iter()
        .filter_map(|member| {
            if let Member::States(block) = member {
                Some(block.states.as_slice())
            } else {
                None
            }
        })
        .flatten()
    {
        if nonvisual_element(&scope.owners[owner].kind) {
            return fail(
                state.span,
                "states require a visual element or component instance",
            );
        }
        check_name(&state.name, state.span)?;
        if !names.insert(&state.name) {
            return fail(state.span, format!("duplicate state `{}`", state.name));
        }
        let when = state.when.as_ref().map_or_else(
            || Ok(ir::Expr::literal(Type::Bool, "false", state.span)),
            |value| expression_as(value, scope, owner, Type::Bool),
        )?;
        let case = selection.cases.len() as i64;
        selection.cases.push((state.name.clone(), when));
        let mut changes = BTreeMap::new();
        for change in &state.changes {
            let (target, name, ty, instance_input) =
                state_target(&change.name, owner, scope, change.span)?;
            let can_animate = !instance_input && builtins::animation_value_type(&ty);
            if changes.insert((target, name), can_animate).is_some() {
                return fail(
                    change.span,
                    format!("duplicate state binding for `{}`", change.name),
                );
            }
            if scope.state_targets.get(target).is_some_and(|state| {
                state
                    .bindings
                    .iter()
                    .any(|binding| binding.binding.name == name)
            }) {
                return fail(
                    change.span,
                    format!("`{}` already belongs to another state group", change.name),
                );
            }
            let anchor = if instance_input {
                None
            } else {
                anchor_reference(name, &change.value, scope, target)?
            };
            let value = if let Some(value) = anchor {
                value
            } else if !instance_input && relative_size(&scope.owners[target].kind, name, &ty) {
                let value = expression(&change.value, scope, owner)?;
                if value.ty == Type::Percent {
                    value
                } else {
                    coerce(value, ty)?
                }
            } else {
                expression_as(&change.value, scope, owner, ty)?
            };
            targets
                .entry(target.into())
                .or_default()
                .bindings
                .push(ir::StateBinding {
                    owner: owner.into(),
                    case,
                    instance_input,
                    binding: ir::Binding {
                        initial: false,
                        name: name.into(),
                        value,
                        span: change.span,
                    },
                });
        }
        let mut timing_keys = BTreeSet::new();
        for wildcard in [false, true] {
            for transition in &state.transitions {
                let directions: &[&str] = match transition.direction.as_str() {
                    "in" => &["in"],
                    "out" => &["out"],
                    "in-out" => &["in", "out"],
                    _ => return fail(state.span, "invalid transition direction"),
                };
                for animation in transition
                    .animations
                    .iter()
                    .filter(|animation| (animation.property == "*") == wildcard)
                {
                    let properties = if wildcard {
                        changes
                            .iter()
                            .filter(|(_, can_animate)| **can_animate)
                            .map(|(&key, _)| key)
                            .collect()
                    } else {
                        let (target, name, _, _) =
                            state_target(&animation.property, owner, scope, animation.span)?;
                        if changes.get(&(target, name)) != Some(&true) {
                            return fail(
                                animation.span,
                                "transitions require an animatable property changed by this state",
                            );
                        }
                        vec![(target, name)]
                    };
                    let config = lower_animation(animation, scope, owner)?;
                    for (target, property) in properties {
                        let element = &scope.owners[target];
                        if target == "root" && is_window(&element.kind) {
                            return fail(
                                animation.span,
                                "animate a visual child instead of the Window",
                            );
                        }
                        if element.members.iter().any(|member| matches!(member, Member::Animation(existing) if existing.property == property)) {
                            return fail(animation.span, format!("`{property}` already has a property animation"));
                        }
                        if !element.members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == property)) {
                            return fail(animation.span, format!("transition for `{property}` requires a base binding"));
                        }
                        for &direction in directions {
                            if !timing_keys.insert((target, property, direction)) {
                                if wildcard {
                                    continue;
                                }
                                return fail(
                                    animation.span,
                                    format!("duplicate `{direction}` transition for `{property}`"),
                                );
                            }
                            let mut animation = config.clone();
                            animation.property = property.into();
                            targets.entry(target.into()).or_default().timings.push(
                                ir::StateTiming {
                                    owner: owner.into(),
                                    case,
                                    direction: direction.into(),
                                    animation,
                                },
                            );
                        }
                    }
                }
            }
        }
    }
    Ok((!selection.cases.is_empty()).then_some((selection, targets)))
}

/// Reject controls configured with conflicting forms of the same input.
pub fn control_binding_conflict(kind: &str, has: impl Fn(&str) -> bool) -> Option<String> {
    item_control_binding_conflict(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        has,
    )
}

pub fn item_control_binding_conflict(kind: ItemKind, has: impl Fn(&str) -> bool) -> Option<String> {
    Some(match kind {
        ItemKind::Shortcut if has("sequence") && has("sequences") => {
            "Shortcut requires sequence or sequences".into()
        }
        ItemKind::ComboBox
        | ItemKind::Tumbler
        | ItemKind::PathView
        | ItemKind::RadioGroup
        | ItemKind::ButtonGroup
            if has("current-index") && has("current-value") =>
        {
            format!("{kind} selection accepts either current-index or current-value")
        }
        kind if kind.is_navigation_group() && has("current-index") && has("current-value") => {
            format!("{kind} selection accepts either current-index or current-value")
        }
        kind if item_selection_list(kind) && has("row-key-field") && has("current-index") => {
            format!(
                "{kind} accepts current-key instead of current-index when row-key-field is present"
            )
        }
        ItemKind::CheckBox if has("checked") && (has("check-state") || has("tristate")) => {
            "CheckBox accepts checked or check-state/tristate".into()
        }
        ItemKind::Tumbler | ItemKind::PathView if has("model") && has("count") => {
            format!("{kind} accepts either model or count")
        }
        _ => return None,
    })
}

/// Check a standalone animation's target, independently of its timing expression.
pub fn animation_target_error(kind: &str, target: &str, root: bool) -> Option<String> {
    animation_error(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        kind,
        target,
        root,
    )
}

pub fn item_animation_target_error(kind: ItemKind, target: &str, root: bool) -> Option<String> {
    animation_error(kind, kind.name(), target, root)
}

fn animation_error(kind: ItemKind, kind_name: &str, target: &str, root: bool) -> Option<String> {
    if root && item_is_window(kind) {
        Some("animate a visual child instead of the Window".into())
    } else if kind == ItemKind::AnimatedImage && playback_property(target) {
        Some("AnimatedImage playback state is read-only".into())
    } else if kind == ItemKind::MediaPlayer && media_read_type(target).is_some() {
        Some("MediaPlayer playback state is read-only".into())
    } else if builtins::item_text_submission_editor(kind)
        && matches!(target, "acceptable-input" | "input-validity")
    {
        Some(format!("property `{kind_name}.{target}` is read-only"))
    } else if item_viewport_property(kind, target)
        || geometry_property(target).is_some()
        || spatial_pose_property_for(kind, target).is_some()
        || item_text_selection_property(kind, target).is_some()
        || item_text_command_property(kind, target)
        || item_combo_popup_property(kind, target).is_some()
        || item_scroll_visual_property(kind, target)
        || item_scroll_state_property(kind, target)
        || item_range_position_property(kind, target)
        || item_view_count_property(kind, target)
        || item_list_selection_property(kind, target)
    {
        Some(format!("property `{kind_name}.{target}` is read-only"))
    } else if builtins::item_text_submission_rule(kind, target)
        || !item_builtin_property(kind, target)
            .as_ref()
            .is_some_and(builtins::animation_value_type)
    {
        Some(format!("cannot animate `{kind_name}.{target}`"))
    } else {
        None
    }
}

pub fn relative_size(kind: &str, name: &str, ty: &Type) -> bool {
    item_relative_size(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
        ty,
    )
}

pub fn item_relative_size(kind: ItemKind, name: &str, ty: &Type) -> bool {
    *ty == Type::Length
        && (matches!(
            name,
            "width"
                | "height"
                | "min-width"
                | "min-height"
                | "max-width"
                | "max-height"
                | "preferred-width"
                | "preferred-height"
                | "transform-origin-x"
                | "transform-origin-y"
        ) || item_content_viewport(kind) && matches!(name, "content-width" | "content-height"))
}

fn lower_animation(
    animation: &xrack_syntax::ast::Animation,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<ir::Animation> {
    use xrack_syntax::ast::AnimationValue;
    let mut timing = ir::Animation {
        property: animation.property.clone(),
        duration_ms: 0,
        delay_ms: 0,
        curve: None,
        enabled: None,
        span: animation.span,
    };
    let mut seen = BTreeSet::new();
    for option in &animation.options {
        let name = option.name.as_str();
        if !seen.insert(name) {
            return fail(option.span, format!("duplicate animation option `{name}`"));
        }
        match (name, &option.value) {
            ("duration" | "delay", AnimationValue::Milliseconds(value)) => {
                let value = value
                    .parse::<u32>()
                    .ok()
                    .filter(|ms| *ms <= 60_000)
                    .ok_or_else(|| Diagnostic {
                        span: option.span,
                        message: format!("animation {name} must be 0–60000ms"),
                    })?;
                if name == "duration" {
                    timing.duration_ms = value;
                } else {
                    timing.delay_ms = value;
                }
            }
            ("duration" | "delay", _) => {
                return fail(
                    option.span,
                    format!("animation {name} requires an integer duration in ms"),
                );
            }
            ("easing", AnimationValue::Expression(value)) => timing.curve = easing_curve(value)?,
            ("enabled", AnimationValue::Expression(value)) => {
                timing.enabled = Some(expression_as(value, scope, owner, Type::Bool)?)
            }
            ("easing" | "enabled", _) => {
                return fail(option.span, format!("invalid animation {name}"));
            }
            _ => return fail(option.span, format!("unknown animation option `{name}`")),
        }
    }
    Ok(timing)
}

fn easing_curve(value: &xrack_syntax::ast::Expr) -> Result<Option<[f64; 4]>> {
    use xrack_syntax::ast::ExprKind;
    fn number(value: &xrack_syntax::ast::Expr) -> Option<f64> {
        let (value, sign) = match &value.kind {
            ExprKind::Unary { op, value } if op == "-" => (value.as_ref(), -1.0),
            ExprKind::Unary { op, value } if op == "+" => (value.as_ref(), 1.0),
            _ => (value, 1.0),
        };
        match &value.kind {
            ExprKind::Literal {
                value,
                ty: Type::Int | Type::Float,
            } => value
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| v * sign),
            _ => None,
        }
    }
    match &value.kind {
        ExprKind::Reference(name) => {
            let name = name.strip_prefix("Easing.").unwrap_or(name);
            Ok(Some(match name {
                "linear" => return Ok(None),
                "ease" => [0.25, 0.1, 0.25, 1.0],
                "ease-in" => [0.42, 0.0, 1.0, 1.0],
                "ease-out" => [0.0, 0.0, 0.58, 1.0],
                "ease-in-out" => [0.42, 0.0, 0.58, 1.0],
                _ => return fail(value.span, format!("unknown easing `{name}`")),
            }))
        }
        ExprKind::Call(call) if call.callee == "cubic-bezier" => {
            if let [x1, y1, x2, y2] = call.arguments.as_slice()
                && let [Some(x1), Some(y1), Some(x2), Some(y2)] =
                    [number(x1), number(y1), number(x2), number(y2)]
                && (0.0..=1.0).contains(&x1)
                && (0.0..=1.0).contains(&x2)
            {
                return Ok(Some([x1, y1, x2, y2]));
            }
            fail(
                value.span,
                "cubic-bezier requires four finite numbers with both x coordinates in [0, 1]",
            )
        }
        _ => fail(
            value.span,
            "easing requires a named curve or cubic-bezier(x1, y1, x2, y2)",
        ),
    }
}

struct RecordCombo {
    model: ir::Expr,
    value_type: Type,
}

fn record_combo(members: &[Member], scope: &Scope<'_>, owner: &str) -> Result<Option<RecordCombo>> {
    let kind = &scope.owners[owner].kind;
    let binding = |name| {
        members.iter().find_map(|member| match member {
            Member::Binding(binding) if binding.name == name => Some(binding),
            _ => None,
        })
    };
    let text_role = binding("text-role");
    let value_role = binding("value-role");
    let enabled_role = binding("enabled-role");
    let model = binding("model")
        .map(|model| expression(&model.value, scope, owner))
        .transpose()?;
    let Some(model) = model else {
        if let Some(role) = text_role.or(value_role).or(enabled_role) {
            return fail(role.span, format!("{kind} roles require a record model"));
        }
        return Ok(None);
    };
    let Type::RecordList(name) = &model.ty else {
        if let Some(role) = text_role.or(value_role).or(enabled_role) {
            return fail(role.span, format!("{kind} roles require a record model"));
        }
        if model.ty != Type::StringList {
            return fail(
                model.span,
                format!("{kind} requires [string] or a record list"),
            );
        }
        return Ok(None);
    };
    let role_name = |role: &ast::Binding| {
        if let ExprKind::Literal {
            value,
            ty: Type::String,
        } = &role.value.kind
            && !role.two_way
        {
            return serde_json::from_str::<String>(value).map_err(|error| Diagnostic {
                span: role.span,
                message: error.to_string(),
            });
        }
        fail(
            role.span,
            format!("{kind} {} requires a constant string field name", role.name),
        )
    };
    let text = text_role
        .map(role_name)
        .transpose()?
        .unwrap_or_else(|| "text".into());
    let value = value_role
        .map(role_name)
        .transpose()?
        .unwrap_or_else(|| text.clone());
    if let Some(role) = enabled_role {
        let field = role_name(role)?;
        if record_field_type(&scope.records, name, &field) != Some(Type::Bool) {
            return fail(
                role.span,
                format!("{kind} enabled-role requires a bool field named `{field}`"),
            );
        }
    }
    if record_field_type(&scope.records, name, &text) != Some(Type::String) {
        return fail(
            model.span,
            format!("{kind} text-role requires a string field named `{text}`"),
        );
    }
    let Some(value_type) = record_field_type(&scope.records, name, &value) else {
        return fail(
            model.span,
            format!("{kind} value-role has no record field named `{value}`"),
        );
    };
    if !matches!(
        value_type,
        Type::String | Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time
    ) {
        return fail(
            model.span,
            format!("{kind} value-role requires a string, int, float, bool, Date or Time field"),
        );
    }
    Ok(Some(RecordCombo { model, value_type }))
}

fn standard_list_role(members: &[Member]) -> Result<Option<String>> {
    let Some(role) = members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == "text-role" => Some(binding),
        _ => None,
    }) else {
        return Ok(None);
    };
    if !members
        .iter()
        .any(|member| matches!(member, Member::Binding(binding) if binding.name == "model"))
    {
        return fail(
            role.span,
            "StandardListView text-role requires a record model",
        );
    }
    match &role.value.kind {
        ExprKind::Literal {
            value,
            ty: Type::String,
        } if !role.two_way => serde_json::from_str(value)
            .map(Some)
            .map_err(|error| Diagnostic {
                span: role.span,
                message: error.to_string(),
            }),
        _ => fail(
            role.span,
            "StandardListView text-role requires a constant string field name",
        ),
    }
}

fn check_view_record_field(
    kind: &str,
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
    property: &str,
    expected: Type,
) -> Result<()> {
    let Some(role) = members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == property => Some(binding),
        _ => None,
    }) else {
        return Ok(());
    };
    let ExprKind::Literal {
        value,
        ty: Type::String,
    } = &role.value.kind
    else {
        return fail(
            role.span,
            format!("{property} requires a constant string field name"),
        );
    };
    if role.two_way {
        return fail(
            role.span,
            format!("{property} requires a constant string field name"),
        );
    }
    let name: String = serde_json::from_str(value).map_err(|error| Diagnostic {
        span: role.span,
        message: error.to_string(),
    })?;
    let model = if matches!(kind, "StandardListView" | "StandardTableView") {
        members.iter().find_map(|member| match member {
            Member::Binding(binding) if binding.name == "model" => Some(&binding.value),
            _ => None,
        })
    } else {
        members.iter().find_map(|member| match member {
            Member::Element(element) => element.repeat.as_ref().map(|repeat| &repeat.model),
            _ => None,
        })
    };
    let Some(model) = model else {
        return fail(role.span, format!("{property} requires a record model"));
    };
    let Type::RecordList(record) = expression(model, scope, owner)?.ty else {
        return fail(role.span, format!("{property} requires a record model"));
    };
    if record_field_type(&scope.records, &record, &name) != Some(expected.clone()) {
        return fail(
            role.span,
            format!(
                "{property} requires a {} field named `{name}`",
                expected.name()
            ),
        );
    }
    Ok(())
}

fn collect_table_column_fields(
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
    parent: &str,
    fields: &mut Vec<String>,
) {
    let Some(schema) = records
        .get(record)
        .filter(|schema| schema.variants.is_empty())
    else {
        return;
    };
    for field in &schema.fields {
        let path = format!("{parent}{}", field.name);
        match &field.ty {
            Type::Record(nested) => {
                collect_table_column_fields(records, nested, &format!("{path}."), fields)
            }
            Type::String | Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time => {
                fields.push(path)
            }
            _ => {}
        }
    }
}

fn lower_model_columns<'a>(
    binding: &ast::Binding,
    row: &str,
    scope: &Scope<'_>,
    owner: &str,
    lowered: &mut Vec<LoweredMember<'a>>,
) -> Result<bool> {
    let span = binding.span;
    let model = expression(&binding.value, scope, owner)?;
    let Type::RecordList(descriptor) = &model.ty else {
        return fail(span, "columns-model requires a record list");
    };
    let Some(schema) = scope.records.get(descriptor.as_ref()) else {
        return fail(span, "columns-model requires a record schema");
    };
    let has = |name: &str| schema.fields.iter().any(|field| field.name == name);
    let required = [("field", Type::String), ("title", Type::String)];
    let optional = [
        ("width", Type::Length),
        ("preferred-width", Type::Length),
        ("min-width", Type::Length),
        ("max-width", Type::Length),
        ("visible", Type::Bool),
        ("editable", Type::Bool),
        ("sortable", Type::Bool),
        ("resizable", Type::Bool),
    ];
    for (name, expected) in required
        .iter()
        .chain(optional.iter().filter(|(name, _)| has(name)))
    {
        if record_field_type(&scope.records, descriptor, name) != Some(expected.clone()) {
            return fail(
                span,
                format!(
                    "columns-model requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }

    let mut fields = Vec::new();
    collect_table_column_fields(&scope.records, row, "", &mut fields);
    if fields.is_empty() {
        return fail(
            span,
            "columns-model requires at least one displayable row field",
        );
    }
    let literal =
        |value: &str| ir::Expr::literal(Type::String, string_literal_spelling(value), span);
    let entry_type = Type::Record(descriptor.clone());
    let editable = has("editable");
    let mut names: BTreeSet<_> = scope.owners[owner]
        .properties
        .keys()
        .chain(scope.owners[owner].callbacks.keys())
        .map(|name| rust_name(name))
        .collect();
    let mut unique = |mut name: String| {
        while !names.insert(rust_name(&name)) {
            name.push_str("-generated");
        }
        name
    };
    let cache = |name: &str, init: ir::Expr, lowered: &mut Vec<_>| {
        let ty = init.ty.clone();
        lowered.push(LoweredMember::Property(ir::Property {
            mode: ast::PropertyMode::Formula,
            name: name.into(),
            ty: ty.clone(),
            visibility: "private".into(),
            init,
            alias: false,
            composed_body: false,
            span,
        }));
        ty
    };
    let read_property = |owner: &str, name: &str, ty| {
        ir::Expr::read(
            ir::PropertyRef {
                owner: owner.into(),
                name: name.into(),
            },
            ty,
            span,
        )
    };
    let model_name = unique("xrack-columns-model".into());
    let model = read_property(owner, &model_name, cache(&model_name, model, lowered));
    for (index, field) in fields.into_iter().enumerate() {
        let column = format!("__{owner}_model_column_{index}");
        let rank = ir::Expr {
            value: "field".into(),
            ..ir::Expr::operation(
                "model_index_of",
                Type::Int,
                vec![model.clone(), literal(&field)],
                span,
            )
        };
        let rank_name = unique(format!("xrack-column-{index}-rank"));
        let rank = read_property(owner, &rank_name, cache(&rank_name, rank, lowered));
        let entry = ir::Expr::operation(
            "model_at",
            entry_type.clone(),
            vec![
                model.clone(),
                rank.clone(),
                default(entry_type.clone(), span),
            ],
            span,
        );
        let entry_name = unique(format!("xrack-column-{index}-entry"));
        let entry = read_property(owner, &entry_name, cache(&entry_name, entry, lowered));
        let read = |name: &str, ty| ir::Expr {
            value: name.into(),
            ..ir::Expr::operation("get_field", ty, vec![entry.clone()], span)
        };
        let present = binary(
            ">=",
            rank.clone(),
            ir::Expr::literal(Type::Int, "0", span),
            span,
        )?;
        let visible = if has("visible") {
            binary("&&", present.clone(), read("visible", Type::Bool), span)?
        } else {
            present.clone()
        };
        lowered.push(LoweredMember::BeginElement {
            kind: LoweredElementKind::Builtin(ItemKind::TableColumn),
            delegate: None,
            id: None,
            key: column.clone(),
            span,
        });
        for (name, value) in [
            ("field", literal(&field)),
            ("title", read("title", Type::String)),
            ("visible", visible.clone()),
            ("__column-rank", rank),
        ] {
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: false,
                name: name.into(),
                value,
                span,
            }));
        }
        for (name, ty) in optional
            .iter()
            .filter(|(name, _)| *name != "visible" && has(name))
        {
            let value = if matches!(*name, "editable" | "sortable" | "resizable") {
                binary("&&", visible.clone(), read(name, ty.clone()), span)?
            } else {
                read(name, ty.clone())
            };
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: false,
                name: (*name).into(),
                value,
                span,
            }));
        }
        lowered.push(LoweredMember::EndElement);
    }
    Ok(editable)
}

fn check_standard_column(
    column: &ast::Element,
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
) -> Result<()> {
    let Some(field) = column.members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == "field" => Some(binding),
        _ => None,
    }) else {
        return fail(column.span, "StandardTableView column requires a field");
    };
    check_table_display_field(field, records, record, "TableColumn.field")
}

fn check_table_display_field(
    field: &ast::Binding,
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
    role: &str,
) -> Result<()> {
    let ExprKind::Literal {
        value,
        ty: Type::String,
    } = &field.value.kind
    else {
        return fail(
            field.span,
            format!("{role} requires a constant string field name"),
        );
    };
    let name: String = serde_json::from_str(value).map_err(|error| Diagnostic {
        span: field.span,
        message: error.to_string(),
    })?;
    let Some(field_type) = record_field_type(records, record, &name) else {
        return fail(
            field.span,
            format!("record `{record}` has no field `{name}`"),
        );
    };
    if !matches!(
        field_type,
        Type::String | Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time
    ) {
        return fail(
            field.span,
            format!("{role} `{name}` requires a string, int, float, bool, Date or Time field"),
        );
    }
    Ok(())
}

fn is_record_projection(mut value: &ir::Expr, item: &str) -> bool {
    while value.op == "get_field" {
        value = &value.args[0];
    }
    value.op == "param" && value.value == item
}

fn row_editor_binding(kind: &str) -> Option<(&'static str, Type)> {
    match kind {
        "SpinBox" => Some(("value", Type::Int)),
        "Slider" | "Dial" | "DoubleSpinBox" => Some(("value", Type::Float)),
        "CheckBox" | "Switch" => Some(("checked", Type::Bool)),
        _ => None,
    }
}

pub fn day_cell_inputs() -> [(&'static str, Type); 12] {
    [
        ("cell-date", Type::Date),
        ("cell-index", Type::Int),
        ("cell-weekday", Type::Int),
        ("cell-week", Type::Int),
        ("cell-week-year", Type::Int),
        ("cell-selected", Type::Bool),
        ("cell-today", Type::Bool),
        ("cell-in-month", Type::Bool),
        ("cell-enabled", Type::Bool),
        ("cell-in-range", Type::Bool),
        ("cell-range-start", Type::Bool),
        ("cell-range-end", Type::Bool),
    ]
}

pub fn split_handle_inputs() -> [(&'static str, Type); 4] {
    [
        ("handle-index", Type::Int),
        ("handle-orientation", Type::Orientation),
        ("handle-hovered", Type::Bool),
        ("handle-pressed", Type::Bool),
    ]
}

pub fn section_header_inputs() -> [(&'static str, Type); 4] {
    [
        ("section-label", Type::String),
        ("section-first-index", Type::Int),
        ("section-count", Type::Int),
        ("section-pinned", Type::Bool),
    ]
}

pub fn combo_option_inputs() -> [(&'static str, Type); 5] {
    [
        ("option-text", Type::String),
        ("option-index", Type::Int),
        ("option-enabled", Type::Bool),
        ("option-selected", Type::Bool),
        ("option-highlighted", Type::Bool),
    ]
}

pub fn tumbler_option_inputs() -> [(&'static str, Type); 5] {
    [
        ("option-text", Type::String),
        ("option-index", Type::Int),
        ("option-enabled", Type::Bool),
        ("option-selected", Type::Bool),
        ("option-displacement", Type::Float),
    ]
}

pub fn visual_template_inputs(kind: &str) -> Option<Vec<(&'static str, Type)>> {
    ItemKind::from_name(kind).and_then(item_visual_template_inputs)
}

pub fn item_visual_template_inputs(kind: ItemKind) -> Option<Vec<(&'static str, Type)>> {
    Some(match kind {
        ItemKind::DayCell => day_cell_inputs().to_vec(),
        ItemKind::SplitHandle => split_handle_inputs().to_vec(),
        ItemKind::SectionHeader => section_header_inputs().to_vec(),
        ItemKind::ComboOption => combo_option_inputs().to_vec(),
        ItemKind::TumblerOption => tumbler_option_inputs().to_vec(),
        ItemKind::PathViewOption => tumbler_option_inputs()
            .into_iter()
            .chain([("option-progress", Type::Float)])
            .collect(),
        _ => return None,
    })
}

fn validate_visual_template(kind: &str, members: &[Member]) -> Result<()> {
    for member in members {
        match member {
            Member::Binding(binding) if !binding.two_way => {}
            Member::Element(element)
                if element.id.is_none()
                    && element.repeat.is_none()
                    && matches!(
                        element.ty.as_str(),
                        "Rectangle"
                            | "Text"
                            | "Label"
                            | "Image"
                            | "Sprite2D"
                            | "Path"
                            | "StyledText"
                            | "GridLayout"
                            | "Row"
                            | "FlowLayout"
                            | "FlexboxLayout"
                            | "VerticalBox"
                            | "HorizontalBox"
                            | "VerticalLayout"
                            | "HorizontalLayout"
                    ) =>
            {
                validate_visual_template(kind, &element.members)?;
            }
            _ => {
                return fail(
                    member.span(),
                    format!("{kind} accepts visual elements and read-only bindings"),
                );
            }
        }
    }
    Ok(())
}

fn row_editor_type(kind: &str, name: &str) -> Option<Type> {
    if (kind, name) == ("CheckBox", "check-state") {
        Some(Type::CheckState)
    } else {
        row_editor_binding(kind)
            .filter(|(property, _)| *property == name)
            .map(|(_, ty)| ty)
    }
}

fn validate_template(
    kind: &str,
    id: Option<&str>,
    members: &[Member],
    span: Span,
    tree: bool,
    allow_delegate: bool,
) -> Result<()> {
    if allow_delegate && !is_builtin(kind) {
        if id.is_some()
            || members
                .iter()
                .any(|member| !matches!(member, Member::Binding(_) | Member::Handler(_)))
        {
            return fail(
                span,
                "row component delegates require an anonymous instance with inputs and callback handlers",
            );
        }
        return Ok(());
    }
    if kind == "TreeCell" && !tree {
        return fail(
            span,
            "TreeCell requires a stable child path within a TreeRow",
        );
    }
    let checkable_button =
        builtins::push_button(kind) && named_binding(members, "checkable").is_some();
    if id.is_some()
        || !is_builtin(kind)
        || text_input(kind)
        || (builtins::push_button(kind) && !checkable_button)
        || matches!(
            kind,
            "Window"
                | "ApplicationWindow"
                | "StandardButton"
                | "DelayButton"
                | "DialogButton"
                | "Dialog"
                | "Drawer"
                | "PopupWindow"
                | "MenuBar"
                | "Menu"
                | "MenuItem"
                | "MenuSeparator"
                | "Shortcut"
                | "ContextMenuArea"
                | "TouchArea"
                | "ScaleRotateGestureHandler"
                | "SwipeGestureHandler"
                | "WheelHandler"
                | "HoverHandler"
                | "CheckBox"
                | "Switch"
                | "Slider"
                | "ScrollBar"
                | "ScrollIndicator"
                | "Dial"
                | "RangeSlider"
                | "SpinBox"
                | "DoubleSpinBox"
                | "ComboBox"
                | "RadioGroup"
                | "TabWidget"
                | "TabBar"
                | "SwipeView"
                | "SwipeDelegate"
                | "PageIndicator"
                | "Calendar"
                | "MonthGrid"
                | "DayOfWeekRow"
                | "WeekNumberColumn"
                | "TimePicker"
                | "TimePickerPopup"
                | "DatePickerPopup"
                | "ColorPickerPopup"
                | "FontPickerPopup"
                | "Tumbler"
                | "PathView"
                | "StackView"
                | "ListView"
                | "GridView"
                | "StandardListView"
                | "TreeView"
                | "TableView"
                | "StandardTableView"
                | "TableColumn"
                | "SplitView"
                | "Row"
        )
    {
        return fail(span, "repeat templates require anonymous display elements");
    }
    for member in members {
        match member {
            Member::Binding(_) | Member::Animation(_) | Member::States(_) => {}
            Member::Handler(handler)
                if checkable_button && matches!(handler.name.as_str(), "clicked" | "toggled")
                    || kind == "StyledText" && handler.name == "link-activated" => {}
            Member::Element(child) => {
                if (kind == "TableRow" || tree)
                    && let Some((property, _)) = row_editor_binding(&child.ty)
                {
                    if child.id.is_some() || child.repeat.is_some()
                        || child.members.iter().any(|member| !matches!(member, Member::Binding(_) | Member::Animation(_)))
                        || !child.members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.two_way && row_editor_type(&child.ty, &binding.name).is_some()))
                    {
                        let row = if tree { "tree" } else { "table" };
                        return fail(child.span, format!("{} {row} cells require an anonymous editor with `{property} <-> row.field`", child.ty));
                    }
                } else {
                    validate_template(
                        &child.ty,
                        child.id.as_deref(),
                        &child.members,
                        child.span,
                        tree && child.repeat.is_none() && child.ty != "Tooltip",
                        allow_delegate && child.repeat.is_none() && child.ty != "Tooltip",
                    )?;
                }
            }
            _ => {
                return fail(
                    member.span(),
                    "repeat templates cannot declare state or handle events",
                );
            }
        }
    }
    Ok(())
}

fn discarded_call(expr: &ast::Expr, scope: &Scope<'_>, owner: &str) -> Result<ir::Statement> {
    match &expr.kind {
        ExprKind::Call(call) => scope.effect_call(call, owner),
        _ => fail(expr.span, "this handler does not declare a return type"),
    }
}

fn statement_block(
    statements: &[ast::Statement],
    scope: &mut Scope<'_>,
    owner: &str,
) -> Result<Vec<ir::Statement>> {
    let mut declared = BTreeSet::new();
    statements
        .iter()
        .map(|statement| {
            let s = match statement {
                ast::Statement::Let {
                    local,
                    ty,
                    type_span,
                    value,
                    span,
                    name_span,
                } => {
                    if !declared.insert(local) {
                        return fail(*name_span, format!("duplicate local binding {local}"));
                    }
                    let value = if let Some(ty) = ty {
                        let annotation = type_span.unwrap_or(*name_span);
                        scope.checked_type(ty, annotation)?;
                        scope.record_type_reference(ty, annotation);
                        expression_as(value, scope, owner, ty.clone())?
                    } else {
                        expression(value, scope, owner)?
                    };
                    let name = format!(
                        "local_{}_{}_{}_{local}",
                        span.source, span.line, span.column
                    );
                    scope.parameters.insert(local.clone(), value.ty.clone());
                    scope.parameter_sites.insert(local.clone(), *name_span);
                    scope.let_locals.insert(local.clone(), name.clone());
                    scope.loop_locals.remove(local);
                    scope.enum_locals.remove(local);
                    return Ok(ir::Statement::Let {
                        local: name,
                        source_name: local.clone(),
                        value,
                        span: *span,
                    });
                }
                ast::Statement::If {
                    condition,
                    then_body,
                    else_body,
                    span,
                } => {
                    return Ok(ir::Statement::If {
                        condition: expression_as(condition, scope, owner, Type::Bool)?,
                        then_body: statement_block(then_body, &mut scope.clone(), owner)?,
                        else_body: statement_block(else_body, &mut scope.clone(), owner)?,
                        span: *span,
                    });
                }
                ast::Statement::For {
                    iteration,
                    body,
                    span,
                } => {
                    let model = expression(&iteration.model, scope, owner)?;
                    let item_type = model.ty.repeat_item().ok_or_else(|| Diagnostic {
                        span: model.span,
                        message: "for requires a model or an integer count".into(),
                    })?;
                    if iteration.index.as_ref() == Some(&iteration.item) {
                        return fail(
                            iteration.index_span,
                            "loop item and index must have different names",
                        );
                    }
                    let mut body_scope = scope.clone();
                    let mut declare = |name: &str, ty, span| {
                        body_scope.parameters.insert(name.into(), ty);
                        body_scope.parameter_sites.insert(name.into(), span);
                        body_scope.loop_locals.insert(name.into());
                        body_scope.let_locals.remove(name);
                        body_scope.slot_aliases.remove(name);
                        body_scope.enum_locals.remove(name);
                    };
                    declare(&iteration.item, item_type, iteration.item_span);
                    if let Some(index) = &iteration.index {
                        declare(index, Type::Int, iteration.index_span);
                    }
                    return Ok(ir::Statement::For {
                        model,
                        item: iteration.item.clone(),
                        index: iteration.index.clone(),
                        body: statement_block(body, &mut body_scope, owner)?,
                        span: *span,
                    });
                }
                ast::Statement::Call(call) => {
                    return scope.effect_call(call, owner);
                }
                ast::Statement::Assignment(assignment) => assignment,
            };
            if !scope.effects_allowed {
                return fail(s.span, "assignment is not allowed in a pure callback");
            }
            let receiver = s
                .target
                .split_once('.')
                .map_or(s.target.as_str(), |(name, _)| name);
            if scope.enum_locals.contains_key(receiver) {
                return fail(s.span, "match bindings cannot be assigned");
            }
            if scope.let_locals.contains_key(receiver) {
                return fail(s.span, "local bindings cannot be assigned");
            }
            if !s.target.contains('.') && scope.parameters.contains_key(&s.target) {
                if scope.loop_locals.contains(&s.target) {
                    return fail(s.span, "loop bindings cannot be assigned");
                }
                return fail(s.span, "callback parameters cannot be assigned");
            }
            let (target, ty) = scope.property(owner, &s.target, true, s.span)?;
            let mut value = if s.op == "=" {
                expression_as(&s.value, scope, owner, ty.clone())?
            } else {
                expression(&s.value, scope, owner)?
            };
            if s.op != "=" {
                let left = ir::Expr::read(target.clone(), ty.clone(), s.span);
                value = binary(&s.op[..1], left, value, s.span)?;
            }
            Ok(ir::Statement::Assignment(ir::Assignment {
                target,
                value: coerce(value, ty)?,
                span: s.span,
            }))
        })
        .collect()
}

const FONT_FIELDS: &[(&str, Type)] = &[
    ("family", Type::String),
    ("size", Type::Length),
    ("weight", Type::Int),
    ("italic", Type::Bool),
];

fn default(ty: Type, span: Span) -> ir::Expr {
    if ty == Type::Font {
        let fields = FONT_FIELDS
            .iter()
            .zip([r#""sans-serif""#, "16", "400", "false"])
            .map(|((_, ty), value)| ir::Expr::literal(ty.clone(), value, span))
            .collect();
        return ir::Expr::operation("make_font", ty, fields, span);
    }
    let civil = match ty {
        Type::Date => Some(("make_date", ["1970", "1", "1"])),
        Type::Time => Some(("make_time", ["0", "0", "0"])),
        _ => None,
    };
    if let Some((op, parts)) = civil {
        let parts = parts
            .into_iter()
            .map(|part| ir::Expr::literal(Type::Int, part, span))
            .collect();
        return ir::Expr::operation(op, ty, parts, span);
    }
    if ty == Type::StringList {
        return ir::Expr::operation("array", ty, vec![], span);
    }
    if let Some(op) = match ty {
        Type::IntList => Some("int_array"),
        Type::DateList => Some("date_array"),
        Type::Hit3DList => Some("hit3d_array"),
        Type::PhysicsContact3DList => Some("physics_contact3d_array"),
        Type::PhysicsHit3DList => Some("physics_hit3d_array"),
        _ => None,
    } {
        return ir::Expr::operation(op, ty, vec![], span);
    }
    if ty == Type::PointerButtons {
        return ir::Expr::operation("pointer_buttons", ty, vec![], span);
    }
    if matches!(ty, Type::RecordList(_)) {
        return ir::Expr::operation("record_array", ty, vec![], span);
    }
    if matches!(ty, Type::Record(_)) {
        return ir::Expr::operation("default_record", ty, vec![], span);
    }
    if ty == Type::StyledText {
        return ir::Expr::operation("markdown", ty, vec![], span);
    }
    if ty == Type::Image {
        return ir::Expr::operation("image_url", Type::Image, vec![], span);
    }
    if ty == Type::Brush {
        return ir::Expr::operation(
            "solid_brush",
            Type::Brush,
            vec![default(Type::Color, span)],
            span,
        );
    }
    let value = match &ty {
        Type::MeshNode3D | Type::MeshMaterial3D => "",
        Type::Bounds3D => "",
        Type::Instance3D
        | Type::InstanceTable3D
        | Type::TextureData2D
        | Type::TextureData3D
        | Type::MeshAsset3D
        | Type::RotationTrack3D => "",
        Type::Point2D | Type::Vector2D => "0 0",
        Type::Point3D | Type::Vector3D => "0 0 0",
        Type::Quaternion3D => "0 0 0 1",
        Type::Bounds2D
        | Type::ViewRay3D
        | Type::ProjectedPoint3D
        | Type::SurfaceAnchor3D
        | Type::RenderStats3D
        | Type::Hit3D
        | Type::WalkResult3D
        | Type::PhysicsWorld3D
        | Type::SceneModel3D
        | Type::PhysicsContact3D
        | Type::PhysicsHit3D => "",
        Type::Transform2D => "1 0 0 1 0 0",
        Type::Transform3D => "1 0 0 0 1 0 0 0 1 0 0 0",
        Type::String => "\"\"",
        Type::Bool => "false",
        Type::Color => "#00000000",
        Type::LogLevel => "info",
        Type::ImageFit => "contain",
        Type::ImageTileMode => "stretch",
        Type::ImageHorizontalAlignment | Type::ImageVerticalAlignment => "center",
        Type::ImageRendering => "smooth",
        Type::ButtonDisplay => "text-beside-icon",
        Type::LayoutAlignment => "stretch",
        Type::CrossAxisAlignment => "auto",
        Type::Orientation => "horizontal",
        Type::LayoutDirection => "left-to-right",
        Type::FlexboxLayoutDirection => "row",
        Type::FlexboxLayoutWrap => "wrap",
        Type::DialInputMode => "circular",
        Type::ScrollBarPolicy => "as-needed",
        Type::FlickDirection => "both",
        Type::FlickBoundsBehavior => "stop-at-bounds",
        Type::FlickBoundsMovement => "follow-bounds-behavior",
        Type::ScrollSnapMode => "none",
        Type::ScrollAlignment => "contain",
        Type::TextWrap => "word-wrap",
        Type::MouseSelectionMode => "characters",
        Type::InputValidity => "invalid",
        Type::TextHorizontalAlignment => "start",
        Type::TextVerticalAlignment => "top",
        Type::TextOverflow => "clip",
        Type::InputType => "text",
        Type::InputPurpose => "auto",
        Type::KeyboardCapitalization => "auto",
        Type::ReturnKey => "auto",
        Type::AccessibleLive => "off",
        Type::CursorShape => "auto",
        Type::ColorScheme => "system",
        Type::ApplicationState => "background",
        Type::SceneToneMap => "reinhard",
        Type::FileDialogMode => "open-file",
        Type::MessageLevel => "info",
        Type::MessageButtons => "ok",
        Type::CheckState => "unchecked",
        Type::DialogRole => "accept",
        Type::StandardButtonKind => "ok",
        Type::SwipeSide => "closed",
        Type::DragAction => "none",
        Type::KeyEvent
        | Type::KeyModifiers
        | Type::WheelEvent
        | Type::PointerEvent
        | Type::TouchPoint
        | Type::TouchPoints => "",
        Type::PointerEventKind => "cancel",
        Type::PointerButton => "primary",
        Type::EventResult => "reject",
        Type::FocusReason => "programmatic",
        Type::DrawerEdge => "left",
        Type::PopupPlacement => "below",
        Type::SelectionTarget => "rows",
        Type::SelectionGesture => "auto",
        _ => "0",
    };
    ir::Expr::literal(ty, value, span)
}

fn expression_as(
    e: &ast::Expr,
    scope: &Scope<'_>,
    owner: &str,
    expected: Type,
) -> Result<ir::Expr> {
    if let ExprKind::Conditional { condition, yes, no } = &e.kind
        && (matches!(
            expected,
            Type::Brush
                | Type::PointerButtons
                | Type::TouchPoints
                | Type::IntList
                | Type::DateList
                | Type::Hit3DList
                | Type::PhysicsContact3DList
                | Type::PhysicsHit3DList
        ) || !expected.enum_variants().is_empty())
    {
        let condition = expression_as(condition, scope, owner, Type::Bool)?;
        let yes = expression_as(yes, scope, owner, expected.clone())?;
        let no = expression_as(no, scope, owner, expected.clone())?;
        return Ok(ir::Expr::operation(
            "select",
            expected,
            vec![condition, yes, no],
            e.span,
        ));
    }
    if let ExprKind::Match { selector, arms } = &e.kind {
        return match_enum(selector, arms, e.span, scope, owner, Some(expected));
    }
    if let ExprKind::Array(items) = &e.kind
        && let Type::RecordList(name) = &expected
    {
        let items = items
            .iter()
            .map(|item| expression_as(item, scope, owner, Type::Record(name.clone())))
            .collect::<Result<Vec<_>>>()?;
        return Ok(ir::Expr::operation("record_array", expected, items, e.span));
    }
    if let ExprKind::Array(items) = &e.kind
        && let Some((op, item_type)) = match expected {
            Type::IntList => Some(("int_array", Type::Int)),
            Type::DateList => Some(("date_array", Type::Date)),
            Type::Hit3DList => Some(("hit3d_array", Type::Hit3D)),
            Type::PhysicsContact3DList => Some(("physics_contact3d_array", Type::PhysicsContact3D)),
            Type::PhysicsHit3DList => Some(("physics_hit3d_array", Type::PhysicsHit3D)),
            _ => None,
        }
    {
        let items = items
            .iter()
            .map(|item| expression_as(item, scope, owner, item_type.clone()))
            .collect::<Result<Vec<_>>>()?;
        return Ok(ir::Expr::operation(op, expected, items, e.span));
    }
    if let ExprKind::Array(items) = &e.kind
        && expected == Type::PointerButtons
    {
        let items = items
            .iter()
            .map(|item| expression_as(item, scope, owner, Type::PointerButton))
            .collect::<Result<Vec<_>>>()?;
        return Ok(ir::Expr::operation(
            "pointer_buttons",
            expected,
            items,
            e.span,
        ));
    }
    if let ExprKind::Array(items) = &e.kind
        && items.is_empty()
        && expected == Type::TouchPoints
    {
        return Ok(ir::Expr::literal(Type::TouchPoints, "", e.span));
    }
    if let ExprKind::Reference(name) = &e.kind
        && expected.enum_variants().contains(&name.as_str())
        && !scope.parameters.contains_key(name)
        && scope.property(owner, name, false, e.span).is_err()
    {
        return Ok(ir::Expr::literal(expected, name, e.span));
    }
    coerce(expression(e, scope, owner)?, expected)
}

fn coerce(e: ir::Expr, expected: Type) -> Result<ir::Expr> {
    let op = match (&e.ty, &expected) {
        (actual, expected) if actual == expected => return Ok(e),
        (Type::Int, Type::Float) => "cast",
        (Type::Color, Type::Brush) => "solid_brush",
        (Type::Percent, Type::Float) => "to_ratio",
        _ => {
            return fail(
                e.span,
                format!(
                    "type mismatch: expected {}, found {}",
                    expected.name(),
                    e.ty.name()
                ),
            );
        }
    };
    let span = e.span;
    Ok(ir::Expr::operation(op, expected, vec![e], span))
}

fn gradient_stops(
    stops: &[ast::GradientStop],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Vec<ir::Expr>> {
    if stops.is_empty() {
        return fail(span, "a gradient requires at least one color stop");
    }
    let mut offsets = stops
        .iter()
        .map(|stop| {
            stop.position
                .as_deref()
                .map(|position| {
                    let offset = position
                        .parse::<f64>()
                        .ok()
                        .filter(|v| (0.0..=100.0).contains(v))
                        .ok_or_else(|| Diagnostic {
                            span: stop.span,
                            message: "gradient stop must be between 0% and 100%".into(),
                        })?;
                    Ok(offset / 100.0)
                })
                .transpose()
        })
        .collect::<Result<Vec<_>>>()?;
    offsets[0].get_or_insert(0.0);
    let last = offsets.len() - 1;
    offsets[last].get_or_insert(1.0);
    let mut start = 0;
    for end in 1..offsets.len() {
        let Some(to) = offsets[end] else {
            continue;
        };
        #[expect(
            clippy::expect_used,
            reason = "start is initialized to the first filled stop and advances only to a filled stop"
        )]
        let from = offsets[start].expect("gradient interpolation start");
        if to < from {
            return fail(
                stops[end].span,
                "gradient stop positions must be nondecreasing",
            );
        }
        let step = (to - from) / (end - start) as f64;
        for (i, offset) in offsets[start + 1..end].iter_mut().enumerate() {
            *offset = Some(from + step * (i + 1) as f64);
        }
        start = end;
    }
    stops
        .iter()
        .zip(offsets)
        .map(|(stop, offset)| {
            let color = coerce(expression(&stop.color, scope, owner)?, Type::Color)?;
            #[expect(
                clippy::expect_used,
                reason = "interpolation fills every stop between the two initialized endpoints"
            )]
            let offset = offset.expect("interpolated gradient offset");
            let offset = ir::Expr::literal(Type::Float, offset.to_string(), stop.span);
            Ok(ir::Expr::operation(
                "gradient_stop",
                Type::GradientStop,
                vec![color, offset],
                stop.span,
            ))
        })
        .collect()
}

fn dynamic_member_name(expr: &ast::Expr) -> Result<String> {
    if let ExprKind::Literal {
        ty: Type::String,
        value,
    } = &expr.kind
    {
        return serde_json::from_str(value).map_err(|error| Diagnostic {
            span: expr.span,
            message: error.to_string(),
        });
    }
    fail(expr.span, "expected a literal component member name")
}

fn enum_definition<'a>(scope: &Scope<'a>, selector: &ir::Expr) -> Result<&'a ast::RecordDef> {
    let definition = match &selector.ty {
        Type::Record(name) => scope.records.get(name.as_ref()).copied(),
        _ => None,
    };
    definition
        .filter(|record| !record.variants.is_empty())
        .ok_or_else(|| Diagnostic {
            span: selector.span,
            message: "match requires a user-defined enum".into(),
        })
}

fn enum_variant<'a>(
    scope: &Scope<'_>,
    definition: &'a ast::RecordDef,
    name: &ast::EnumVariant,
) -> Result<(usize, &'a ast::EnumVariantDef)> {
    let result = definition
        .variants
        .iter()
        .enumerate()
        .find(|(_, decl)| decl.name == name.name)
        .ok_or_else(|| Diagnostic {
            span: name.span,
            message: format!("unknown {} variant {}", definition.name, name.name),
        })?;
    scope.reference(name.span, &name.name, 0, result.1.span, &name.name);
    Ok(result)
}

fn enum_pattern_fields<'a>(
    scope: &Scope<'_>,
    variant: &'a ast::EnumVariantDef,
    pattern: &'a ast::EnumPattern,
) -> Result<Vec<(usize, &'a ast::RecordField, &'a ast::EnumPatternField)>> {
    if pattern.shape != variant.shape || pattern.fields.len() != variant.fields.len() {
        return fail(
            pattern.variant.span,
            format!(
                "pattern for {} must destructure {} payload field(s) in the declared form",
                variant.name,
                variant.fields.len()
            ),
        );
    }
    let mut field_names = BTreeSet::new();
    let mut bindings = BTreeSet::new();
    pattern
        .fields
        .iter()
        .map(|field| {
            if !field_names.insert(field.name.as_str()) {
                return fail(
                    field.span,
                    format!("duplicate enum pattern field {}", field.name),
                );
            }
            if field.binding != "_" {
                check_name(&field.binding, field.binding_span)?;
                if !bindings.insert(field.binding.as_str()) {
                    return fail(
                        field.binding_span,
                        format!("duplicate match binding {}", field.binding),
                    );
                }
            }
            let (index, declaration) = variant
                .fields
                .iter()
                .enumerate()
                .find(|(_, item)| item.name == field.name)
                .ok_or_else(|| Diagnostic {
                    span: field.span,
                    message: format!("unknown payload field {}", field.name),
                })?;
            if pattern.shape == ast::EnumShape::Named {
                scope.reference(field.span, &field.name, 0, declaration.span, &field.name);
            }
            Ok((index, declaration, field))
        })
        .collect()
}

fn enum_case_name(span: Span, ordinal: usize) -> String {
    format!(
        "enum_{}_{}_{}_{ordinal}",
        span.source, span.line, span.column
    )
}

fn enum_parameter(case: &str, index: usize, ty: Type, span: Span) -> ir::Expr {
    ir::Expr {
        value: format!("{case}_{index}"),
        ..ir::Expr::operation("enum_parameter", ty, Vec::new(), span)
    }
}

fn enum_case(name: String, value: ir::Expr) -> ir::Expr {
    ir::Expr {
        op: "enum_case".into(),
        value: name,
        ty: value.ty.clone(),
        span: value.span,
        args: vec![value],
        owner: None,
    }
}

fn bind_enum_local(scope: &mut Scope<'_>, field: &ast::EnumPatternField, value: ir::Expr) {
    scope
        .parameters
        .insert(field.binding.clone(), value.ty.clone());
    scope
        .parameter_sites
        .insert(field.binding.clone(), field.binding_span);
    scope.enum_locals.insert(field.binding.clone(), value);
}

fn match_enum(
    selector: &ast::Expr,
    arms: &[ast::MatchArm],
    span: Span,
    scope: &Scope<'_>,
    owner: &str,
    expected: Option<Type>,
) -> Result<ir::Expr> {
    let selector = expression(selector, scope, owner)?;
    let definition = enum_definition(scope, &selector)?;
    let mut branches = BTreeMap::new();
    for arm in arms {
        let (ordinal, variant) = enum_variant(scope, definition, &arm.pattern.variant)?;
        if branches.contains_key(&ordinal) {
            return fail(
                arm.pattern.variant.span,
                format!("duplicate match arm {}", variant.name),
            );
        }
        let name = enum_case_name(span, ordinal);
        let mut local = scope.clone();
        for (index, declaration, field) in enum_pattern_fields(scope, variant, &arm.pattern)? {
            if field.binding != "_" {
                let value =
                    enum_parameter(&name, index, declaration.ty.clone(), field.binding_span);
                bind_enum_local(&mut local, field, value);
            }
        }
        let value = match &expected {
            Some(ty) => expression_as(&arm.result, &local, owner, ty.clone())?,
            None => expression(&arm.result, &local, owner)?,
        };
        branches.insert(ordinal, (name, value));
    }
    for (ordinal, variant) in definition.variants.iter().enumerate() {
        if !branches.contains_key(&ordinal) {
            return fail(
                span,
                format!("non-exhaustive match, missing {}", variant.name),
            );
        }
    }
    let Some((_, first)) = branches.values().next() else {
        return fail(span, "match requires at least one arm");
    };
    let ty = if first.ty == Type::Int && branches.values().any(|(_, value)| value.ty == Type::Float)
    {
        Type::Float
    } else {
        first.ty.clone()
    };
    let mut arguments = vec![selector];
    for (_, (name, value)) in branches {
        arguments.push(enum_case(name, coerce(value, ty.clone())?));
    }
    Ok(ir::Expr::operation("enum_match", ty, arguments, span))
}

fn scene_mount_arguments(
    values: &[ast::Expr],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Vec<ir::Expr>> {
    if values.len() != builtins::SCENE_MOUNT_PROPERTIES.len() {
        return fail(span, "invalid 3D scene placement");
    }
    values
        .iter()
        .zip(builtins::SCENE_MOUNT_PROPERTIES)
        .map(|(value, (_, ty))| expression_as(value, scope, owner, ty.clone()))
        .collect()
}

fn expression(e: &ast::Expr, scope: &Scope<'_>, owner: &str) -> Result<ir::Expr> {
    let span = e.span;
    Ok(match &e.kind {
        ExprKind::Literal { value, ty } => {
            match ty {
                Type::Int => {
                    value.parse::<i64>().map_err(|_| Diagnostic {
                        span,
                        message: "integer literal is outside i64 range".into(),
                    })?;
                }
                Type::Float | Type::Length | Type::Percent => {
                    let number = value.parse::<f64>().map_err(|_| Diagnostic {
                        span,
                        message: "invalid number".into(),
                    })?;
                    if !number.is_finite() {
                        return fail(span, "non-finite numeric literal");
                    }
                }
                Type::String => {
                    serde_json::from_str::<String>(value).map_err(|e| Diagnostic {
                        span,
                        message: format!("invalid string: {e}"),
                    })?;
                }
                Type::Color if !matches!(value.len(), 4 | 5 | 7 | 9) => {
                    return fail(
                        span,
                        "colors require 3, 4, 6 or 8 hexadecimal digits (RGBA)",
                    );
                }
                _ => {}
            }
            ir::Expr::literal(ty.clone(), value.clone(), span)
        }
        ExprKind::Translation { id, arguments } => {
            let id = serde_json::from_str::<String>(id).map_err(|error| Diagnostic {
                span,
                message: format!("invalid translation ID: {error}"),
            })?;
            if !id.starts_with(|c: char| c.is_ascii_alphabetic())
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                return fail(span, format!("invalid Fluent message ID `{id}`"));
            }
            let mut names = Vec::new();
            let mut args = Vec::new();
            for argument in arguments {
                if names.contains(&argument.name.as_str()) {
                    return fail(
                        argument.value.span,
                        format!("duplicate translation argument `{}`", argument.name),
                    );
                }
                let value = expression(&argument.value, scope, owner)?;
                if !matches!(value.ty, Type::String | Type::Int | Type::Float) {
                    return fail(
                        value.span,
                        "translation arguments require string, int or float values",
                    );
                }
                names.push(argument.name.as_str());
                args.push(value);
            }
            ir::Expr {
                value: serde_json::to_string(&(id, names)).map_err(|error| Diagnostic {
                    span,
                    message: error.to_string(),
                })?,
                ..ir::Expr::operation("translate", Type::String, args, span)
            }
        }
        ExprKind::Markdown(markdown) => {
            let value = serde_json::from_str::<String>(markdown).map_err(|e| Diagnostic {
                span,
                message: format!("invalid Markdown string: {e}"),
            })?;
            ir::Expr {
                value,
                ..ir::Expr::operation("markdown", Type::StyledText, vec![], span)
            }
        }
        ExprKind::TextFile(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid text file path: {error}"),
            })?;
            if value.is_empty() || std::path::Path::new(&value).is_absolute() || value.contains(':')
            {
                return fail(
                    span,
                    "@text-file requires a local path relative to the .xr file",
                );
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("text_file", Type::String, vec![], span)
            }
        }
        ExprKind::ParticleShapeUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid particle-shape path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "particle-shape URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("particle_shape_url", Type::String, vec![], span)
            }
        }
        ExprKind::InstanceTableUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid instance-table path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "instance-table URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("instance_table_url", Type::InstanceTable3D, vec![], span)
            }
        }
        ExprKind::ShaderUrl(path)
        | ExprKind::MaterialShaderUrl(path)
        | ExprKind::SkyShaderUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid shader path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "shader URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation(
                    match &e.kind {
                        ExprKind::MaterialShaderUrl(_) => "material_shader_url",
                        ExprKind::SkyShaderUrl(_) => "sky_shader_url",
                        _ => "shader_url",
                    },
                    Type::String,
                    vec![],
                    span,
                )
            }
        }
        ExprKind::TextureUrl { path, options } => {
            for option in options {
                if !builtins::TEXTURE_URL_OPTIONS
                    .iter()
                    .any(|(name, _)| *name == option)
                {
                    return fail(span, format!("unknown texture URL option `{option}`"));
                }
            }
            if options.len() > 1 {
                return fail(span, "duplicate generate-mipmaps texture URL option");
            }
            let op = if options.is_empty() {
                "texture_url"
            } else {
                "texture_mip_url"
            };
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid texture path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "texture URL requires a nonempty path");
            }
            xrack_syntax::texture_source::cubemap_paths(&value).map_err(|error| Diagnostic {
                span,
                message: error.into(),
            })?;
            ir::Expr {
                value,
                ..ir::Expr::operation(op, Type::String, vec![], span)
            }
        }
        ExprKind::EnvironmentUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid environment path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "environment URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("environment_url", Type::String, vec![], span)
            }
        }
        ExprKind::MeshUrl(path) | ExprKind::MeshUrlWithOptions { path, .. } => {
            let mut modes = BTreeSet::new();
            if let ExprKind::MeshUrlWithOptions { options, .. } = &e.kind {
                for option in options {
                    if !builtins::MESH_URL_OPTIONS
                        .iter()
                        .any(|(name, _)| *name == option)
                    {
                        return fail(
                            span,
                            format!(
                                "unknown mesh URL option `{option}`; expected `auto-lod` or `lightmap-uv`"
                            ),
                        );
                    }
                    if !modes.insert(option.as_str()) {
                        return fail(span, format!("duplicate mesh URL option `{option}`"));
                    }
                }
            }
            let op = match (modes.contains("auto-lod"), modes.contains("lightmap-uv")) {
                (false, false) => "mesh_url",
                (true, false) => "mesh_lod_url",
                (false, true) => "mesh_lightmap_url",
                (true, true) => "mesh_lod_lightmap_url",
            };
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid mesh path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "mesh URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation(op, Type::String, vec![], span)
            }
        }
        ExprKind::ImageUrl(path) | ExprKind::SlicedImageUrl { path, .. } => {
            let value = serde_json::from_str::<String>(path).map_err(|e| Diagnostic {
                span,
                message: format!("invalid image path: {e}"),
            })?;
            let source = ir::Expr {
                value,
                ..ir::Expr::operation("image_url", Type::Image, vec![], span)
            };
            if let ExprKind::SlicedImageUrl { slice, edges, .. } = &e.kind {
                if slice != "nine-slice" {
                    return fail(span, format!("unknown image modifier `{slice}`"));
                }
                if source.value.is_empty() {
                    return fail(span, "nine-slice requires a nonempty image path");
                }
                let edges = match edges.as_slice() {
                    [all] => [all, all, all, all],
                    [vertical, horizontal] => [vertical, horizontal, vertical, horizontal],
                    [top, right, bottom, left] => [top, right, bottom, left],
                    _ => return fail(span, "nine-slice expects one, two or four edges"),
                };
                let mut operands = vec![source];
                for edge in edges {
                    let value = edge.parse::<u32>().map_err(|_| Diagnostic {
                        span,
                        message: "nine-slice edges must be nonnegative integers".into(),
                    })?;
                    operands.push(ir::Expr::literal(Type::Int, value.to_string(), span));
                }
                ir::Expr::operation("nine_slice", Type::Image, operands, span)
            } else {
                source
            }
        }
        ExprKind::Array(items) => {
            let items = items
                .iter()
                .map(|item| expression(item, scope, owner))
                .collect::<Result<Vec<_>>>()?;
            let (op, ty, item_ty) = match items.first().map(|item| &item.ty) {
                Some(Type::PointerButton) => {
                    ("pointer_buttons", Type::PointerButtons, Type::PointerButton)
                }
                Some(Type::Record(name)) => (
                    "record_array",
                    Type::RecordList(name.clone()),
                    Type::Record(name.clone()),
                ),
                Some(Type::Int) => ("int_array", Type::IntList, Type::Int),
                Some(Type::Date) => ("date_array", Type::DateList, Type::Date),
                Some(Type::Hit3D) => ("hit3d_array", Type::Hit3DList, Type::Hit3D),
                Some(Type::PhysicsContact3D) => (
                    "physics_contact3d_array",
                    Type::PhysicsContact3DList,
                    Type::PhysicsContact3D,
                ),
                Some(Type::PhysicsHit3D) => (
                    "physics_hit3d_array",
                    Type::PhysicsHit3DList,
                    Type::PhysicsHit3D,
                ),
                _ => ("array", Type::StringList, Type::String),
            };
            let items = items
                .into_iter()
                .map(|item| coerce(item, item_ty.clone()))
                .collect::<Result<_>>()?;
            ir::Expr::operation(op, ty, items, span)
        }
        ExprKind::Record { name, fields, base } => {
            if scope
                .records
                .get(name.as_str())
                .is_some_and(|record| !record.variants.is_empty())
            {
                return fail(span, "construct enum values with EnumName::Variant");
            }
            if scope.records.contains_key("ExternalComponentHandle")
                && (name == "ExternalComponentHandle"
                    || name.strip_suffix("Handle").is_some_and(|base| {
                        scope
                            .definitions
                            .is_some_and(|definitions| definitions.contains_key(base))
                    }))
            {
                return fail(
                    span,
                    "component handles are returned by DynamicContainer mount methods",
                );
            }
            let builtin = match name.as_str() {
                "Date" => Some((
                    "make_date",
                    Type::Date,
                    &[
                        ("year", Type::Int),
                        ("month", Type::Int),
                        ("day", Type::Int),
                    ][..],
                )),
                "Time" => Some((
                    "make_time",
                    Type::Time,
                    &[
                        ("hour", Type::Int),
                        ("minute", Type::Int),
                        ("second", Type::Int),
                    ][..],
                )),
                "Font" => Some(("make_font", Type::Font, FONT_FIELDS)),
                _ => None,
            };
            let schema = if let Some((_, _, fields)) = &builtin {
                fields.to_vec()
            } else {
                scope
                    .records
                    .get(name.as_str())
                    .ok_or_else(|| Diagnostic {
                        span,
                        message: format!("unknown record `{name}`"),
                    })?
                    .fields
                    .iter()
                    .map(|field| (field.name.as_str(), field.ty.clone()))
                    .collect()
            };
            if let Some(record) = scope.records.get(name.as_str()) {
                scope.reference(span, "", 0, record.span, &record.name);
                for value in fields {
                    if let Some(field) = record.fields.iter().find(|field| field.name == value.name)
                    {
                        scope.reference(value.span, &value.name, 0, field.span, &field.name);
                    }
                }
            }
            let mut values = BTreeMap::new();
            for field in fields {
                if values.insert(field.name.as_str(), &field.value).is_some() {
                    return fail(
                        field.value.span,
                        format!("duplicate record field `{}`", field.name),
                    );
                }
            }
            if let Some(base) = base {
                if builtin.is_some() {
                    return fail(base.span, "record updates require a struct type");
                }
                let ty = Type::Record(name.as_str().into());
                let mut args = fields
                    .iter()
                    .map(|field| {
                        let (_, ty) = schema
                            .iter()
                            .find(|(name, _)| *name == field.name)
                            .ok_or_else(|| Diagnostic {
                                span: field.span,
                                message: format!("unknown record field `{}`", field.name),
                            })?;
                        expression_as(&field.value, scope, owner, ty.clone())
                    })
                    .collect::<Result<Vec<_>>>()?;
                args.push(expression_as(base, scope, owner, ty.clone())?);
                return Ok(ir::Expr {
                    value: fields
                        .iter()
                        .map(|field| field.name.as_str())
                        .collect::<Vec<_>>()
                        .join(","),
                    ..ir::Expr::operation("update_record", ty, args, span)
                });
            }
            let is_canvas_type = |name: &str, source_name: &str| {
                name == source_name
                    || name
                        .strip_prefix("XrImport")
                        .and_then(|name| name.split_once('-'))
                        .is_some_and(|(index, name)| {
                            index.parse::<usize>().is_ok() && name == source_name
                        })
            };
            let canvas_source = is_canvas_type(name, "CanvasSnapshotSource");
            let args = schema
                .into_iter()
                .map(|(field, ty)| {
                    if name == "Time" && !values.contains_key(field) {
                        return Ok(ir::Expr::literal(Type::Int, "0", span));
                    }
                    if canvas_source && !values.contains_key(field) {
                        let default_type = match field {
                            "item-bounds" => Some("CanvasSnapshotItemBounds"),
                            "layout-axes" => Some("CanvasSnapshotLayoutAxes"),
                            _ => None,
                        };
                        if let Type::Record(record) = &ty
                            && default_type.is_some_and(|name| is_canvas_type(record, name))
                        {
                            return Ok(ir::Expr::operation("default_record", ty, vec![], span));
                        }
                    }
                    let value = values.remove(field).ok_or_else(|| Diagnostic {
                        span,
                        message: format!("missing record field `{field}`"),
                    })?;
                    expression_as(value, scope, owner, ty)
                })
                .collect::<Result<Vec<_>>>()?;
            if let Some((unknown, value)) = values.into_iter().next() {
                return fail(value.span, format!("unknown record field `{unknown}`"));
            }
            let (op, ty) = builtin
                .map(|(op, ty, _)| (op, ty))
                .unwrap_or_else(|| ("make_record", Type::Record(name.as_str().into())));
            ir::Expr::operation(op, ty, args, span)
        }
        ExprKind::Call(call) if call.callee == REPEATER_3D_COUNT_CALL => ir::Expr {
            owner: Some(owner.into()),
            value: "count:scene".into(),
            ..ir::Expr::operation("dynamic_read", Type::Int, Vec::new(), span)
        },
        ExprKind::Call(call) if call.callee == REPEATER_3D_SCENE_CALL => {
            let inputs = if call.arguments.is_empty() {
                Vec::new()
            } else {
                scene_mount_arguments(&call.arguments, scope, owner, span)?
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation("repeater_3d_scene", Type::SceneModel3D, inputs, span)
            }
        }
        ExprKind::Call(call) if call.callee == LOADER_EXTERNAL_STATUS_CALL => {
            let [source] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader source");
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    "loader_external_status",
                    Type::String,
                    vec![expression_as(source, scope, owner, Type::String)?],
                    span,
                )
            }
        }
        ExprKind::Call(call)
            if matches!(
                call.callee.as_str(),
                LOADER_SCENE_CALL | LOADER_EXTERNAL_SCENE_CALL
            ) =>
        {
            let [input] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader scene selection");
            };
            let (op, input_type) = if call.callee == LOADER_SCENE_CALL {
                ("loader_scene", Type::Int)
            } else {
                ("loader_external_scene", Type::String)
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    op,
                    Type::SceneModel3D,
                    vec![expression_as(input, scope, owner, input_type)?],
                    span,
                )
            }
        }
        ExprKind::Call(call)
            if matches!(
                call.callee.as_str(),
                LOADER3D_SCENE_CALL | LOADER3D_EXTERNAL_SCENE_CALL
            ) =>
        {
            let [source, placement @ ..] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader3D placement");
            };
            let external = call.callee == LOADER3D_EXTERNAL_SCENE_CALL;
            let (operation, source_type) = if external {
                ("loader_3d_external_scene", Type::String)
            } else {
                ("loader_3d_scene", Type::Int)
            };
            let mut inputs = vec![expression_as(source, scope, owner, source_type)?];
            inputs.extend(scene_mount_arguments(placement, scope, owner, span)?);
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(operation, Type::SceneModel3D, inputs, span)
            }
        }
        ExprKind::Call(call) if call.callee == LOADER3D_PROGRESS_CALL => {
            let [source] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader3D progress source");
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    "loader_3d_progress",
                    Type::Float,
                    vec![expression_as(source, scope, owner, Type::String)?],
                    span,
                )
            }
        }
        ExprKind::Call(call) if call.callee == LOADER_MOUNTED_CALL => {
            let [selection] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader selection");
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    "loader_mounted",
                    Type::Bool,
                    vec![expression_as(selection, scope, owner, Type::Int)?],
                    span,
                )
            }
        }
        ExprKind::Call(call) => {
            if let Some(value) = scope.dynamic_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.game_action_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.camera_2d_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.spatial_pose_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.scene_view_call(call, owner)? {
                return Ok(value);
            }
            if let Some(function) = scope.builtin_call(call)? {
                return match function.kind {
                    FunctionKind::Format => format_call(call, scope, owner),
                    FunctionKind::Math(kind) => math_call(call, scope, owner, function, kind),
                    FunctionKind::Geometry(kind) => {
                        if matches!(
                            kind,
                            builtins::GeometryFunction::CanvasTextWidth
                                | builtins::GeometryFunction::CanvasTextOutline
                        ) && !scope.effects_allowed
                        {
                            return fail(span, "Canvas text queries require an effectful callback");
                        }
                        let args = builtin_arguments(call, scope, owner, function)?;
                        if kind == builtins::GeometryFunction::CanvasImageData
                            && !scope.effects_allowed
                        {
                            return fail(
                                span,
                                "Canvas image decoding requires an effectful callback",
                            );
                        }
                        if matches!(
                            kind,
                            builtins::GeometryFunction::CanvasFrameHandle
                                | builtins::GeometryFunction::CanvasFrameTimestamp
                                | builtins::GeometryFunction::CanvasFrameCutoff
                                | builtins::GeometryFunction::CanvasPinSource
                                | builtins::GeometryFunction::CanvasSourceItemSize
                        ) && !scope.effects_allowed
                        {
                            return fail(
                                span,
                                "Canvas frame operations require an effectful callback",
                            );
                        }
                        if matches!(
                            kind,
                            builtins::GeometryFunction::CanvasPinSource
                                | builtins::GeometryFunction::CanvasSourceItemSize
                        ) {
                            let Type::Record(source) = &args[0].ty else {
                                return fail(
                                    span,
                                    "Canvas source operations require a snapshot source",
                                );
                            };
                            validate_canvas_snapshot_source(scope, source, span)?;
                        }
                        let canvas_read = matches!(
                            kind,
                            builtins::GeometryFunction::CanvasReadPixels
                                | builtins::GeometryFunction::CanvasReadViewportPixels
                        );
                        if canvas_read
                            || matches!(
                                kind,
                                builtins::GeometryFunction::CanvasDataUrl
                                    | builtins::GeometryFunction::CanvasSave
                            )
                        {
                            let action = if canvas_read {
                                "Canvas pixel reads"
                            } else {
                                "Canvas exports"
                            };
                            if !scope.effects_allowed {
                                return fail(
                                    span,
                                    format!("{action} require an effectful callback"),
                                );
                            }
                            let (Type::Record(drawing), Type::RecordList(sources)) =
                                (&args[0].ty, &args[1].ty)
                            else {
                                return fail(
                                    span,
                                    format!(
                                        "{action} require a snapshot source and a source model"
                                    ),
                                );
                            };
                            validate_canvas_snapshot_source(scope, drawing, span)?;
                            if drawing != sources {
                                validate_canvas_snapshot_source(scope, sources, span)?;
                            }
                            if record_field_type(&scope.records, drawing, "commands")
                                != record_field_type(&scope.records, sources, "commands")
                            {
                                return fail(
                                    span,
                                    format!(
                                        "{action} must use the same command model type for drawing and sources"
                                    ),
                                );
                            }
                        }
                        if kind.uses_mesh_asset()
                            && let Some(asset) = args.first()
                        {
                            if !matches!(asset.ty, Type::MeshAsset3D | Type::String) {
                                return fail(asset.span, "expected a meshasset3d or asset key");
                            }
                        }
                        if kind.uses_material_record() {
                            let Some(properties) = args.last() else {
                                return fail(span, "3D material properties require a record");
                            };
                            let Type::Record(record) = &properties.ty else {
                                return fail(
                                    properties.span,
                                    "3D material properties require a record",
                                );
                            };
                            validate_scene_material(properties, scope, record)?;
                        }
                        let selector = match kind {
                            builtins::GeometryFunction::MeshNode3D => args.get(1),
                            builtins::GeometryFunction::SceneNode3D => args.get(2),
                            _ => None,
                        };
                        if let Some(selector) = selector
                            && !matches!(selector.ty, Type::Int | Type::String)
                        {
                            return fail(
                                selector.span,
                                "expected a node name, path or integer index",
                            );
                        }
                        if kind == builtins::GeometryFunction::QuaternionTrack
                            && let Some(keys) = args.first()
                        {
                            validate_scene_records(
                                keys,
                                scope,
                                "Quaternion3D.track",
                                builtins::ROTATION_KEY_FIELDS,
                                &[],
                            )?;
                        }
                        if matches!(
                            kind,
                            builtins::GeometryFunction::FindNavigationPath3D
                                | builtins::GeometryFunction::NearestReachableWaypoint3D
                        ) {
                            let method = if kind == builtins::GeometryFunction::FindNavigationPath3D
                            {
                                "Navigation3D.find-path"
                            } else {
                                "Navigation3D.nearest-reachable"
                            };
                            validate_scene_records(
                                &args[0],
                                scope,
                                &format!("{method} points"),
                                builtins::PATH3D_WAYPOINT_FIELDS,
                                &[],
                            )?;
                            validate_scene_records(
                                &args[1],
                                scope,
                                &format!("{method} links"),
                                builtins::NAVIGATION_LINK3D_FIELDS,
                                builtins::NAVIGATION_LINK3D_OPTIONS,
                            )?;
                        }
                        if kind == builtins::GeometryFunction::PrepareInstanceTable3D
                            && let Some(rows) = args.first()
                        {
                            if let Type::RecordList(name) = &rows.ty
                                && scope
                                    .records
                                    .get(name.as_ref())
                                    .is_some_and(|schema| !schema.variants.is_empty())
                            {
                                return fail(
                                    rows.span,
                                    "Scene3D.instance-table requires a list of struct records",
                                );
                            }
                            validate_scene_records(
                                rows,
                                scope,
                                "Scene3D.instance-table",
                                &[],
                                builtins::INSTANCE_TABLE_ROW_FIELDS,
                            )?;
                        }
                        if kind == builtins::GeometryFunction::RepeatRows3D
                            && let Some(rows) = args.get(1)
                        {
                            validate_scene_records(
                                rows,
                                scope,
                                "Scene3D.repeat-rows",
                                builtins::SCENE_REPEAT_POSITION_FIELDS,
                                builtins::SCENE_REPEAT_OPTIONAL_FIELDS,
                            )?;
                        }
                        if kind == builtins::GeometryFunction::RandomInstanceTable3D
                            && let Some(settings) = args.first()
                        {
                            validate_random_instance_settings(
                                settings.ty.clone(),
                                settings.span,
                                scope,
                            )?;
                        }
                        if kind.uses_scene_model()
                            && let Some(model) = args.first()
                        {
                            if matches!(
                                kind,
                                builtins::GeometryFunction::Prepare3D
                                    | builtins::GeometryFunction::Fragment3D
                            ) && !matches!(model.ty, Type::RecordList(_))
                            {
                                return fail(
                                    model.span,
                                    format!("{} requires a scene object record list", call.callee),
                                );
                            }
                            validate_scene_model(model, scope)?;
                        }
                        Ok(ir::Expr {
                            value: kind.name().into(),
                            ..ir::Expr::operation("geometry_function", kind.result(), args, span)
                        })
                    }
                    FunctionKind::Physics(kind) => physics_call(call, scope, owner, function, kind),
                    FunctionKind::String(kind) => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        let operation = match kind {
                            builtins::StringFunction::Split => "string_split",
                            builtins::StringFunction::Join => "string_join",
                            _ => "string_function",
                        };
                        Ok(ir::Expr {
                            value: kind.name().into(),
                            ..ir::Expr::operation(operation, kind.result(), args, span)
                        })
                    }
                    FunctionKind::SceneMeasurePath => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        let Type::RecordList(record) = &args[1].ty else {
                            return fail(
                                args[1].span,
                                "Scene3D.measure-path requires a list of measurement records",
                            );
                        };
                        for (field, ty) in [
                            ("position", Type::Point3D),
                            ("follow", Type::Bool),
                            ("anchor", Type::SurfaceAnchor3D),
                            ("valid", Type::Bool),
                            ("segment", Type::Float),
                            ("distance", Type::Float),
                        ] {
                            if record_field_type(&scope.records, record, field).as_ref()
                                != Some(&ty)
                            {
                                return fail(
                                    args[1].span,
                                    format!(
                                        "Scene3D.measure-path field `{field}` requires type {}",
                                        ty.name(),
                                    ),
                                );
                            }
                        }
                        Ok(ir::Expr::operation(
                            "scene_measure_path",
                            args[1].ty.clone(),
                            args,
                            span,
                        ))
                    }
                    FunctionKind::ModelCount
                    | FunctionKind::ModelIsEmpty
                    | FunctionKind::ModelAt
                    | FunctionKind::ModelSumPrefix
                    | FunctionKind::ModelMinField
                    | FunctionKind::ModelMaxField
                    | FunctionKind::ModelNearestIndex
                    | FunctionKind::ModelIndexOf
                    | FunctionKind::ModelFilter
                    | FunctionKind::ModelLookup
                    | FunctionKind::ModelSortBy => model_call(call, scope, owner, function),
                    FunctionKind::ModelEdit(_) => fail(
                        span,
                        format!("{} requires a statement in an impure callback", call.callee),
                    ),
                    FunctionKind::Color(kind) => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        Ok(ir::Expr {
                            value: kind.name().into(),
                            ..ir::Expr::operation("color_function", Type::Color, args, span)
                        })
                    }
                    FunctionKind::DateIsValid
                    | FunctionKind::DateAddDays
                    | FunctionKind::DateAddMonths
                    | FunctionKind::DateWeekday
                    | FunctionKind::DateMonths
                    | FunctionKind::DateMonthIndex
                    | FunctionKind::DateParseIso
                    | FunctionKind::DateIsSelectable => {
                        let (op, result) = match function.kind {
                            FunctionKind::DateIsValid => ("date_is_valid", Type::Bool),
                            FunctionKind::DateAddDays => ("date_add_days", Type::Date),
                            FunctionKind::DateAddMonths => ("date_add_months", Type::Date),
                            FunctionKind::DateWeekday => ("date_weekday", Type::Int),
                            FunctionKind::DateMonths => ("date_months", Type::DateList),
                            FunctionKind::DateMonthIndex => ("date_month_index", Type::Int),
                            FunctionKind::DateParseIso => ("date_parse_iso", Type::Date),
                            FunctionKind::DateIsSelectable => ("date_is_selectable", Type::Bool),
                            _ => unreachable!(),
                        };
                        let args = builtin_arguments(call, scope, owner, function)?;
                        Ok(ir::Expr::operation(op, result, args, span))
                    }
                    FunctionKind::TimeParseIso
                    | FunctionKind::TimeIsValidIso
                    | FunctionKind::TimeFormatIso
                    | FunctionKind::TimeInRange => {
                        let (op, result) = match function.kind {
                            FunctionKind::TimeParseIso => ("time_parse_iso", Type::Time),
                            FunctionKind::TimeIsValidIso => ("time_is_valid_iso", Type::Bool),
                            FunctionKind::TimeFormatIso => ("time_format_iso", Type::String),
                            FunctionKind::TimeInRange => ("time_in_range", Type::Bool),
                            _ => unreachable!(),
                        };
                        let args = builtin_arguments(call, scope, owner, function)?;
                        Ok(ir::Expr::operation(op, result, args, span))
                    }
                    FunctionKind::Locale => Ok(ir::Expr::operation(
                        "locale",
                        Type::String,
                        builtin_arguments(call, scope, owner, function)?,
                        span,
                    )),
                    FunctionKind::SystemAppearance(property) => Ok(ir::Expr::operation(
                        property.operation(),
                        property.result(),
                        builtin_arguments(call, scope, owner, function)?,
                        span,
                    )),
                    FunctionKind::FormatNumber => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        if !matches!(args[0].ty, Type::Int | Type::Float) {
                            return fail(
                                args[0].span,
                                "I18n.format-number requires an int or float",
                            );
                        }
                        Ok(ir::Expr::operation(
                            "format_number",
                            Type::String,
                            args,
                            span,
                        ))
                    }
                    FunctionKind::ParseNumber => Ok(ir::Expr::operation(
                        "parse_number",
                        Type::Float,
                        builtin_arguments(call, scope, owner, function)?,
                        span,
                    )),
                    FunctionKind::Round => {
                        let [operand] = call.arguments.as_slice() else {
                            return fail(span, "Math.round expects one argument");
                        };
                        let operand = expression(operand, scope, owner)?;
                        match operand.ty {
                            Type::Int => Ok(operand),
                            Type::Float => {
                                Ok(ir::Expr::operation("round", Type::Int, vec![operand], span))
                            }
                            _ => fail(operand.span, "Math.round requires an int or float"),
                        }
                    }
                    FunctionKind::Log | FunctionKind::LogAt(_) => fail(
                        span,
                        format!(
                            "{} can only be used as a statement in an effectful handler",
                            call.callee
                        ),
                    ),
                };
            }
            if let Some(state) = scope.split_state_read(call, owner)? {
                return Ok(state);
            }
            if let Some(query) = scope.tree_query(call, owner)? {
                return Ok(query);
            }
            if let Some(query) = scope.view_index_query(call, owner)? {
                return Ok(query);
            }
            let (call, result) = scope.call(call, owner)?;
            let ty = result.ok_or_else(|| Diagnostic {
                span,
                message: format!("callback `{}` has no return value", call.name),
            })?;
            ir::Expr {
                op: "call".into(),
                value: call.name,
                owner: Some(call.owner),
                ty,
                args: call.args,
                span,
            }
        }
        ExprKind::LinearGradient { angle, stops } => {
            let degrees = angle
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| Diagnostic {
                    span,
                    message: "gradient angle must be finite".into(),
                })?;
            let mut args = vec![ir::Expr::literal(Type::Float, degrees.to_string(), span)];
            args.extend(gradient_stops(stops, scope, owner, span)?);
            ir::Expr::operation("linear_gradient", Type::Brush, args, span)
        }
        ExprKind::RadialGradient { stops } => {
            let args = gradient_stops(stops, scope, owner, span)?;
            ir::Expr::operation("radial_gradient", Type::Brush, args, span)
        }
        ExprKind::Reference(s) => {
            if let Some((namespace, member)) = s.split_once('.')
                && !scope.owners.contains_key(namespace)
                && !scope.parameters.contains_key(namespace)
                && builtins::NAMESPACES.contains(&namespace)
            {
                return match builtins::constant(namespace, member) {
                    Some(constant) => Ok(ir::Expr::literal(
                        Type::Float,
                        constant.value.to_string(),
                        span,
                    )),
                    None => fail(span, format!("unknown built-in value `{s}`")),
                };
            }
            if let Some((namespace, name)) = s.split_once('.')
                && matches!(
                    namespace,
                    "LogLevel"
                        | "ImageFit"
                        | "ImageTileMode"
                        | "ImageHorizontalAlignment"
                        | "ImageVerticalAlignment"
                        | "ImageRendering"
                        | "ButtonDisplay"
                        | "LayoutAlignment"
                        | "CrossAxisAlignment"
                        | "Orientation"
                        | "FlickDirection"
                        | "FlickBoundsBehavior"
                        | "FlickBoundsMovement"
                        | "LayoutDirection"
                        | "FlexboxLayoutDirection"
                        | "FlexboxLayoutWrap"
                        | "DialInputMode"
                        | "ScrollBarPolicy"
                        | "ScrollSnapMode"
                        | "ScrollAlignment"
                        | "TextWrap"
                        | "MouseSelectionMode"
                        | "InputValidity"
                        | "TextHorizontalAlignment"
                        | "TextVerticalAlignment"
                        | "TextOverflow"
                        | "InputType"
                        | "InputPurpose"
                        | "KeyboardCapitalization"
                        | "ReturnKey"
                        | "AccessibleLive"
                        | "CursorShape"
                        | "PointerEventKind"
                        | "PointerButton"
                        | "ColorScheme"
                        | "ApplicationState"
                        | "SceneToneMap"
                        | "FileDialogMode"
                        | "MessageLevel"
                        | "MessageButtons"
                        | "CheckState"
                        | "DialogRole"
                        | "StandardButtonKind"
                        | "SwipeSide"
                        | "DragAction"
                        | "EventResult"
                        | "FocusReason"
                        | "DrawerEdge"
                        | "PopupPlacement"
                        | "SelectionTarget"
                        | "SelectionGesture"
                )
            {
                let Some(ty) = Type::parse(namespace) else {
                    return fail(span, format!("unknown enum {namespace}"));
                };
                if !ty.enum_variants().contains(&name) {
                    return fail(span, format!("unknown {namespace} value `{name}`"));
                }
                return Ok(ir::Expr::literal(ty, name, span));
            }
            if let Some((base, field)) = s.rsplit_once('.') {
                let base_reference = ast::Expr {
                    kind: ExprKind::Reference(base.into()),
                    span,
                };
                let record = match expression(&base_reference, scope, owner) {
                    Ok(value)
                        if matches!(
                            value.ty,
                            Type::Record(_)
                                | Type::Date
                                | Type::Time
                                | Type::Font
                                | Type::Image
                                | Type::KeyEvent
                                | Type::KeyModifiers
                                | Type::WheelEvent
                                | Type::PointerEvent
                                | Type::TouchPoint
                                | Type::Point2D
                                | Type::Point3D
                                | Type::Vector3D
                                | Type::Quaternion3D
                                | Type::Transform3D
                                | Type::RotationTrack3D
                                | Type::Hit3D
                                | Type::PhysicsContact3D
                                | Type::PhysicsHit3D
                                | Type::Bounds2D
                                | Type::ViewRay3D
                                | Type::ProjectedPoint3D
                                | Type::SurfaceAnchor3D
                                | Type::RenderStats3D
                                | Type::Instance3D
                                | Type::InstanceTable3D
                                | Type::TextureData2D
                                | Type::TextureData3D
                                | Type::Bounds3D
                                | Type::MeshAsset3D
                                | Type::MeshNode3D
                                | Type::MeshMaterial3D
                                | Type::WalkResult3D
                                | Type::Vector2D
                        ) =>
                    {
                        Some(value)
                    }
                    Err(error)
                        if base.split_once('.').is_some_and(|(item, _)| {
                            matches!(scope.parameters.get(item), Some(Type::Record(_)))
                        }) =>
                    {
                        return Err(error);
                    }
                    _ => None,
                };
                if let Some(record) = record {
                    if record.ty == Type::Image {
                        if !matches!(field, "width" | "height") {
                            return fail(span, format!("image has no field `{field}`"));
                        }
                        return Ok(ir::Expr {
                            value: field.into(),
                            ..ir::Expr::operation("image_dimension", Type::Int, vec![record], span)
                        });
                    }
                    if !matches!(record.ty, Type::Record(_)) {
                        let Some((op, ty)) = record.ty.builtin_field(field) else {
                            let owner = match record.ty {
                                Type::Date => "Date".into(),
                                Type::Time => "Time".into(),
                                Type::Font => "Font".into(),
                                _ => record.ty.name(),
                            };
                            return fail(span, format!("{owner} has no field `{field}`"));
                        };
                        return Ok(ir::Expr {
                            value: field.into(),
                            ..ir::Expr::operation(op, ty, vec![record], span)
                        });
                    }
                    let Type::Record(name) = &record.ty else {
                        unreachable!()
                    };
                    let schema = scope.records[name.as_ref()];
                    if !schema.variants.is_empty() {
                        return fail(span, format!("enum {name} does not expose record fields"));
                    }
                    let definition = schema
                        .fields
                        .iter()
                        .find(|definition| definition.name == field)
                        .ok_or_else(|| Diagnostic {
                            span,
                            message: format!("record `{name}` has no field `{field}`"),
                        })?;
                    scope.reference(span, s, s.split('.').count() - 1, definition.span, field);
                    let ty = definition.ty.clone();
                    return Ok(ir::Expr {
                        value: field.into(),
                        ..ir::Expr::operation("get_field", ty, vec![record], span)
                    });
                }
            }
            if !s.contains('.')
                && let Some(value) = scope.enum_locals.get(s)
            {
                if let Some(declaration) = scope.parameter_sites.get(s) {
                    scope.reference(span, s, 0, *declaration, s);
                }
                return Ok(value.clone());
            }
            if !s.contains('.')
                && let Some(ty) = scope.parameters.get(s)
            {
                if let Some(declaration) = scope.parameter_sites.get(s) {
                    scope.reference(span, s, 0, *declaration, s);
                }
                return Ok(ir::Expr {
                    op: if scope.let_locals.contains_key(s) {
                        "local_read"
                    } else if scope.loop_locals.contains(s) {
                        "loop_param"
                    } else {
                        "param"
                    }
                    .into(),
                    value: scope
                        .let_locals
                        .get(s)
                        .or_else(|| scope.slot_aliases.get(s))
                        .unwrap_or(s)
                        .clone(),
                    owner: None,
                    ty: ty.clone(),
                    args: vec![],
                    span,
                });
            }
            if let Some(read) = scope
                .focus_read(owner, s, span)?
                .or(scope.control_state_read(owner, s, span)?)
                .or(scope.viewport_read(owner, s, span)?)
                .or(scope.scroll_control_read(owner, s, span)?)
                .or(scope.geometry_read(owner, s, span)?)
                .or_else(|| scope.game_clock_read(owner, s, span))
                .or(scope.area_2d_read(owner, s, span)?)
                .or(scope.gesture_read(owner, s, span)?)
                .or(scope.split_resizing(owner, s, span)?)
                .or(scope.check_group_read(s, span)?)
                .or(scope.action_group_read(owner, s, span)?)
                .or(scope.text_validation(owner, s, span)?)
            {
                return Ok(read);
            }
            if let Some(read) = scope.table_selection_read(owner, s, span)? {
                return Ok(read);
            }
            if let Some(read) = scope.table_sort_read(owner, s, span)? {
                return Ok(read);
            }
            if let Some(read) = scope.table_history_read(owner, s, span)? {
                return Ok(read);
            }
            if let Some(read) = scope
                .stack_read(owner, s, span)
                .or_else(|| scope.image_playback_read(owner, s, span))
                .or_else(|| scope.media_read(owner, s, span))
                .or_else(|| scope.window_read(owner, s, span))
                .or_else(|| scope.native_dialog_read(owner, s, span))
                .or_else(|| scope.mesh_loader_read(owner, s, span))
            {
                return Ok(read);
            }
            let (property, ty) = scope.property(owner, s, false, span)?;
            ir::Expr::read(property, ty, span)
        }
        ExprKind::Unary { op, value } => {
            let value = expression(value, scope, owner)?;
            let valid = if op == "!" {
                value.ty == Type::Bool
            } else {
                matches!(value.ty, Type::Int | Type::Float | Type::Length)
            };
            if !valid {
                return fail(
                    span,
                    format!("operator `{op}` cannot be applied to {}", value.ty.name()),
                );
            }
            ir::Expr {
                op: "unary".into(),
                value: op.clone(),
                owner: None,
                ty: value.ty.clone(),
                args: vec![value],
                span,
            }
        }
        ExprKind::Binary { op, left, right } => binary(
            op,
            expression(left, scope, owner)?,
            expression(right, scope, owner)?,
            span,
        )?,
        ExprKind::EnumValue {
            name,
            variant,
            shape,
            fields,
        } => {
            let definition = scope
                .records
                .get(name.as_str())
                .filter(|record| !record.variants.is_empty())
                .ok_or_else(|| Diagnostic {
                    span,
                    message: format!("unknown enum {name}"),
                })?;
            let (index, declaration) = enum_variant(scope, definition, variant)?;
            scope.reference(span, "", 0, definition.span, &definition.name);
            if *shape != declaration.shape || fields.len() != declaration.fields.len() {
                return fail(
                    variant.span,
                    format!(
                        "{} requires {} payload field(s) in the declared form",
                        declaration.name,
                        declaration.fields.len()
                    ),
                );
            }
            let mut values = Vec::new();
            let mut used = BTreeSet::new();
            for field in fields {
                if !used.insert(field.name.as_str()) {
                    return fail(
                        field.span,
                        format!("duplicate payload field {}", field.name),
                    );
                }
                let target = declaration
                    .fields
                    .iter()
                    .find(|target| target.name == field.name)
                    .ok_or_else(|| Diagnostic {
                        span: field.span,
                        message: format!("unknown payload field {}", field.name),
                    })?;
                if *shape == ast::EnumShape::Named {
                    scope.reference(field.span, &field.name, 0, target.span, &field.name);
                }
                values.push(expression_as(
                    &field.value,
                    scope,
                    owner,
                    target.ty.clone(),
                )?);
            }
            let field_order = fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>();
            ir::Expr {
                value: serde_json::to_string(&(index, field_order)).map_err(|error| {
                    Diagnostic {
                        span,
                        message: error.to_string(),
                    }
                })?,
                ..ir::Expr::operation(
                    "enum_construct",
                    Type::Record(name.as_str().into()),
                    values,
                    span,
                )
            }
        }
        ExprKind::Match { selector, arms } => match_enum(selector, arms, span, scope, owner, None)?,
        ExprKind::Conditional { condition, yes, no } => {
            let condition = coerce(expression(condition, scope, owner)?, Type::Bool)?;
            let yes = expression(yes, scope, owner)?;
            let no = expression(no, scope, owner)?;
            let (yes, no) = promote(yes, no)?;
            if yes.ty != no.ty {
                return fail(span, "conditional branches must have the same type");
            }
            ir::Expr {
                op: "select".into(),
                value: "".into(),
                owner: None,
                ty: yes.ty.clone(),
                args: vec![condition, yes, no],
                span,
            }
        }
    })
}

fn physics_call(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
    kind: builtins::PhysicsFunction,
) -> Result<ir::Expr> {
    if kind.writes() && !scope.effects_allowed {
        return fail(
            call.span,
            format!("{} requires an impure callback", call.callee),
        );
    }
    let mut args = builtin_arguments(call, scope, owner, function)?;
    if let Some(offset) = kind.query_filter_offset() {
        let defaults = [
            (Type::Int, "4294967295"),
            (Type::Int, "0"),
            (Type::Bool, "false"),
        ];
        let supplied = args.len() - offset;
        args.extend(
            defaults
                .into_iter()
                .skip(supplied)
                .map(|(ty, value)| ir::Expr::literal(ty, value, call.span)),
        );
    }
    if kind.uses_shape_list() {
        let shapes = &args[3];
        validate_collision_shapes(&shapes.ty, shapes.span, scope)?;
    }
    if kind == builtins::PhysicsFunction::SightExposure {
        validate_scene_records(
            &args[5],
            scope,
            "Physics3D.sight-exposure samples",
            builtins::SIGHT_SAMPLE3D_FIELDS,
            &[],
        )?;
    }
    if kind == builtins::PhysicsFunction::ApplyBuoyancy {
        validate_scene_records(
            &args[7],
            scope,
            "Physics3D.apply-buoyancy samples",
            builtins::BUOYANCY_SAMPLE3D_FIELDS,
            &[],
        )?;
    }
    if kind == builtins::PhysicsFunction::SetForceFields {
        validate_scene_records(
            &args[1],
            scope,
            "Physics3D.set-force-fields fields",
            builtins::PHYSICS_FORCE_FIELD3D_FIELDS,
            &[],
        )?;
    }
    if kind == builtins::PhysicsFunction::RestoreMotion {
        validate_scene_records(
            &args[1],
            scope,
            "Physics3D.restore-motion bodies",
            builtins::PHYSICS_BODY_MOTION3D_FIELDS,
            &[],
        )?;
    }
    if kind.syncs_body_declarations() {
        let bodies = &args[1];
        validate_scene_records(
            bodies,
            scope,
            "3D body declarations",
            builtins::SCENE_PHYSICS_BODY_FIELDS,
            builtins::SCENE_PHYSICS_BODY_OPTIONAL_FIELDS,
        )?;
        let Type::RecordList(record) = &bodies.ty else {
            return fail(bodies.span, "3D body declarations require a record list");
        };
        let Some(shapes) = record_field_type(&scope.records, record, "shapes") else {
            return fail(bodies.span, "3D body declarations require a shapes field");
        };
        validate_collision_shapes(&shapes, bodies.span, scope)?;
    }
    if kind.syncs_joint_declarations() {
        validate_scene_records(
            &args[2],
            scope,
            "3D joint declarations",
            builtins::SCENE_PHYSICS_JOINT_FIELDS,
            builtins::SCENE_PHYSICS_JOINT_OPTIONAL_FIELDS,
        )?;
    }
    Ok(ir::Expr {
        value: kind.name().into(),
        ..ir::Expr::operation("physics_function", kind.result(), args, call.span)
    })
}

fn validate_canvas_commands(scope: &Scope<'_>, record: &str, span: Span) -> Result<()> {
    if let Some(ty) = record_field_type(&scope.records, record, "path-in-canvas-space")
        && ty != Type::Bool
    {
        return fail(span, "`path-in-canvas-space` must be a bool");
    }
    for (field, ty) in builtins::CANVAS_COMMAND_FIELDS
        .iter()
        .chain(builtins::CANVAS_NESTED_FIELDS)
    {
        if record_field_type(&scope.records, record, field) != Some(ty.clone()) {
            return fail(
                span,
                format!(
                    "canvas-commands requires a {} field named `{field}`",
                    ty.name()
                ),
            );
        }
    }
    for name in builtins::CANVAS_PAINT_PROPERTIES {
        for (field, ty) in builtins::CANVAS_PAINT_FIELDS {
            let field = format!("{name}.{field}");
            if record_field_type(&scope.records, record, &field) != Some(ty.clone()) {
                return fail(
                    span,
                    format!(
                        "canvas-commands requires a {} field named `{field}`",
                        ty.name()
                    ),
                );
            }
        }
    }
    if !matches!(record_field_type(&scope.records, record, "dash-lengths"), Some(Type::RecordList(dashes))
        if record_field_type(&scope.records, &dashes, "length") == Some(Type::Length))
    {
        return fail(
            span,
            "canvas-commands requires dash-lengths with a length field",
        );
    }
    for (field, variants) in builtins::CANVAS_ENUM_FIELDS.iter().copied().chain([
        ("fill-paint.mode", builtins::CANVAS_PAINT_MODES),
        ("stroke-paint.mode", builtins::CANVAS_PAINT_MODES),
        ("fill-paint.hatch", builtins::CANVAS_HATCH_MODES),
        ("stroke-paint.hatch", builtins::CANVAS_HATCH_MODES),
    ]) {
        let schema =
            if let Some(Type::Record(name)) = record_field_type(&scope.records, record, field) {
                scope.records.get(name.as_ref()).copied()
            } else {
                None
            };
        if !schema.is_some_and(|schema| {
            schema
                .variants
                .iter()
                .map(|variant| (variant.name.as_str(), variant.fields.is_empty()))
                .eq(variants.iter().map(|&name| (name, true)))
        }) {
            return fail(
                span,
                format!("invalid canvas-commands enum for field `{field}`"),
            );
        }
    }
    Ok(())
}

fn validate_canvas_snapshot_source(scope: &Scope<'_>, record: &str, span: Span) -> Result<()> {
    for (field, ty) in builtins::CANVAS_SNAPSHOT_SOURCE_FIELDS {
        if record_field_type(&scope.records, record, field).as_ref() != Some(ty) {
            return fail(
                span,
                format!(
                    "Canvas snapshot source requires a {} field named `{field}`",
                    ty.name()
                ),
            );
        }
    }
    let Some(Type::RecordList(commands)) = record_field_type(&scope.records, record, "commands")
    else {
        return fail(span, "Canvas snapshot source requires a command model");
    };
    validate_canvas_commands(scope, &commands, span)
}

fn builtin_arguments(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
) -> Result<Vec<ir::Expr>> {
    let min = function.minimum_arguments();
    let max = function.parameters.len();
    if !(min..=max).contains(&call.arguments.len()) {
        let count = if min == max {
            max.to_string()
        } else if max == min + 1 {
            format!("{min} or {max}")
        } else {
            format!("{min} to {max}")
        };
        return fail(
            call.span,
            format!(
                "{} expects {} arguments, found {}",
                call.callee,
                count,
                call.arguments.len()
            ),
        );
    }
    call.arguments
        .iter()
        .zip(function.parameters)
        .map(|(arg, parameter)| match parameter.expected {
            Some(ty) => expression_as(arg, scope, owner, ty.clone()),
            None => expression(arg, scope, owner),
        })
        .collect()
}

fn model_call(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
) -> Result<ir::Expr> {
    let mut args = builtin_arguments(call, scope, owner, function)?;
    let Some(row) = args[0]
        .ty
        .readable_model_item()
        .filter(|_| args[0].ty != Type::TouchPoints)
    else {
        return fail(
            args[0].span,
            format!("{} requires an int, string, or record model", call.callee),
        );
    };
    let (op, result) = match function.kind {
        FunctionKind::ModelSumPrefix
        | FunctionKind::ModelMinField
        | FunctionKind::ModelMaxField
        | FunctionKind::ModelNearestIndex
        | FunctionKind::ModelIndexOf => {
            let Type::Record(record) = row else {
                return fail(
                    call.span,
                    format!("{} requires a record model", call.callee),
                );
            };
            let field = (args[1].op == "literal")
                .then(|| serde_json::from_str::<String>(&args[1].value).ok())
                .flatten()
                .ok_or_else(|| Diagnostic {
                    span: call.arguments[1].span,
                    message: format!("{} field must be a constant string path", call.callee),
                })?;
            let bound = matches!(
                function.kind,
                FunctionKind::ModelMinField | FunctionKind::ModelMaxField
            );
            let field_type = if let Some(model) = field.strip_suffix("[]") {
                (bound
                    && matches!(
                        record_field_type(&scope.records, &record, model),
                        Some(Type::RecordList(_))
                    ))
                .then_some(Type::Int)
            } else if let Some((model, path)) = field.split_once("[].") {
                match record_field_type(&scope.records, &record, model) {
                    Some(Type::RecordList(inner))
                        if bound || matches!(function.kind, FunctionKind::ModelSumPrefix) =>
                    {
                        record_field_type(&scope.records, &inner, path)
                    }
                    _ => None,
                }
            } else {
                record_field_type(&scope.records, &record, &field)
            };
            let is_text = matches!(function.kind, FunctionKind::ModelIndexOf);
            if !(if is_text {
                field_type == Some(Type::String)
            } else {
                matches!(field_type, Some(Type::Int | Type::Float))
            }) {
                let expected = if is_text {
                    "a string field"
                } else {
                    "an int or float field"
                };
                return fail(
                    call.arguments[1].span,
                    format!("{} requires {expected}", call.callee),
                );
            }
            args.remove(1);
            let (op, ty) = match function.kind {
                FunctionKind::ModelSumPrefix => ("model_sum_prefix", Type::Float),
                FunctionKind::ModelNearestIndex => ("model_nearest_index", Type::Int),
                FunctionKind::ModelIndexOf => ("model_index_of", Type::Int),
                _ => {
                    let upper = matches!(function.kind, FunctionKind::ModelMaxField);
                    args.push(ir::Expr::literal(Type::Bool, upper.to_string(), call.span));
                    ("model_numeric_bound", Type::Float)
                }
            };
            return Ok(ir::Expr {
                value: field,
                ..ir::Expr::operation(op, ty, args, call.span)
            });
        }
        FunctionKind::ModelFilter | FunctionKind::ModelLookup | FunctionKind::ModelSortBy => {
            let Type::Record(record) = row else {
                return fail(
                    call.span,
                    format!("{} requires a record model", call.callee),
                );
            };
            let field = (args[1].op == "literal")
                .then(|| serde_json::from_str::<String>(&args[1].value).ok())
                .flatten()
                .ok_or_else(|| Diagnostic {
                    span: call.arguments[1].span,
                    message: "model projection field must be a constant string path".into(),
                })?;
            let field_ty = record_field_type(&scope.records, &record, &field);
            let text_key = !matches!(function.kind, FunctionKind::ModelSortBy);
            if !matches!(field_ty, Some(Type::String))
                && (text_key || !matches!(field_ty, Some(Type::Int)))
            {
                return fail(
                    call.arguments[1].span,
                    format!(
                        "{} requires {}",
                        call.callee,
                        if text_key {
                            "a string field"
                        } else {
                            "an int or string field"
                        }
                    ),
                );
            }
            args.remove(1);
            return Ok(ir::Expr {
                value: field,
                ..ir::Expr::operation(
                    match function.kind {
                        FunctionKind::ModelFilter => "model_filter",
                        FunctionKind::ModelLookup => "model_lookup",
                        _ => "model_sort_by",
                    },
                    Type::RecordList(record),
                    args,
                    call.span,
                )
            });
        }
        FunctionKind::ModelCount => ("model_count", Type::Int),
        FunctionKind::ModelIsEmpty => ("model_is_empty", Type::Bool),
        FunctionKind::ModelAt => {
            let Some(fallback) = args.pop() else {
                return fail(call.span, "Model.at requires a fallback value");
            };
            let fallback = coerce(fallback, row.clone())?;
            args.push(fallback);
            ("model_at", row)
        }
        _ => unreachable!(),
    };
    Ok(ir::Expr::operation(op, result, args, call.span))
}

fn math_call(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
    kind: MathFunction,
) -> Result<ir::Expr> {
    let mut args = builtin_arguments(call, scope, owner, function)?;
    let first = args[0].ty.clone();
    let integral = matches!(kind, MathFunction::Floor | MathFunction::Ceil);
    let ty = if matches!(first, Type::Int | Type::Float)
        && args
            .iter()
            .all(|arg| matches!(arg.ty, Type::Int | Type::Float))
    {
        if args.iter().any(|arg| arg.ty == Type::Float) {
            Type::Float
        } else {
            Type::Int
        }
    } else if !integral
        && matches!(first, Type::Length | Type::Percent)
        && args.iter().all(|arg| arg.ty == first)
    {
        first
    } else {
        return fail(
            call.span,
            format!(
                "{}: arguments must share a numeric type and unit",
                call.callee
            ),
        );
    };
    if integral && ty == Type::Int {
        return Ok(args.remove(0));
    }
    let args = args
        .into_iter()
        .map(|arg| coerce(arg, ty.clone()))
        .collect::<Result<_>>()?;
    Ok(ir::Expr {
        value: kind.name().into(),
        ..ir::Expr::operation(
            "math_function",
            if integral {
                Type::Int
            } else if kind == MathFunction::IsFinite {
                Type::Bool
            } else {
                ty
            },
            args,
            call.span,
        )
    })
}

fn format_call(call: &ast::Call, scope: &Scope<'_>, owner: &str) -> Result<ir::Expr> {
    let Some((template, values)) = call.arguments.split_first() else {
        return fail(call.span, "Strings.format expects a string literal");
    };
    let ExprKind::Literal {
        ty: Type::String,
        value,
    } = &template.kind
    else {
        return fail(
            template.span,
            "Strings.format expects a string literal as its first argument",
        );
    };
    let pattern: String = serde_json::from_str(value).map_err(|error| Diagnostic {
        span: template.span,
        message: format!("invalid format string: {error}"),
    })?;
    let literal =
        |text: &str| ir::Expr::literal(Type::String, string_literal_spelling(text), template.span);
    let mut chars = pattern.chars().peekable();
    let mut values_iter = values.iter();
    let mut parts = Vec::new();
    let mut text = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '{' | '}' if chars.next_if_eq(&ch).is_some() => text.push(ch),
            '{' => {
                let precision = if chars.next_if_eq(&'}').is_some() {
                    None
                } else if chars.next_if_eq(&':').is_some() && chars.next_if_eq(&'.').is_some() {
                    let digits: String =
                        std::iter::from_fn(|| chars.next_if(|ch| ch.is_ascii_digit())).collect();
                    let precision = digits.parse::<usize>().ok().filter(|value| *value <= 20);
                    if precision.is_none() || chars.next_if_eq(&'}').is_none() {
                        return fail(
                            template.span,
                            "Strings.format precision must be between 0 and 20",
                        );
                    }
                    precision
                } else {
                    return fail(
                        template.span,
                        "Strings.format accepts {}, {:.N}, {{ and }} in a format string",
                    );
                };
                if !text.is_empty() {
                    parts.push(literal(&text));
                    text.clear();
                }
                let Some(value) = values_iter.next() else {
                    return fail(
                        template.span,
                        "Strings.format has more placeholders than arguments",
                    );
                };
                let value = expression(value, scope, owner)?;
                if let Some(precision) = precision {
                    if !matches!(value.ty, Type::Int | Type::Float) {
                        return fail(
                            value.span,
                            "Strings.format fixed precision requires an int or float",
                        );
                    }
                    parts.push(ir::Expr {
                        value: precision.to_string(),
                        ..ir::Expr::operation("format_fixed", Type::String, vec![value], call.span)
                    });
                } else {
                    parts.push(stringify(value, "Strings.format")?);
                }
            }
            '}' => {
                return fail(
                    template.span,
                    "Strings.format accepts {}, {:.N}, {{ and }} in a format string",
                );
            }
            _ => text.push(ch),
        }
    }
    if let Some(extra) = values_iter.next() {
        return fail(
            extra.span,
            "Strings.format has more arguments than placeholders",
        );
    }
    if !text.is_empty() || parts.is_empty() {
        parts.push(literal(&text));
    }
    parts
        .into_iter()
        .reduce(|left, right| ir::Expr {
            value: "+".into(),
            ..ir::Expr::operation("binary", Type::String, vec![left, right], call.span)
        })
        .ok_or_else(|| Diagnostic {
            span: call.span,
            message: "format includes no parts".into(),
        })
}

fn string_literal_spelling(text: &str) -> String {
    serde_json::Value::String(text.into()).to_string()
}

fn numeric(t: &Type) -> bool {
    matches!(t, Type::Int | Type::Float)
}
fn promote(a: ir::Expr, b: ir::Expr) -> Result<(ir::Expr, ir::Expr)> {
    match (&a.ty, &b.ty) {
        (Type::Float, Type::Int) => Ok((a, coerce(b, Type::Float)?)),
        (Type::Int, Type::Float) => Ok((coerce(a, Type::Float)?, b)),
        (Type::Brush, Type::Color) => Ok((a, coerce(b, Type::Brush)?)),
        (Type::Color, Type::Brush) => Ok((coerce(a, Type::Brush)?, b)),
        _ => Ok((a, b)),
    }
}

fn stringify(e: ir::Expr, operation: &str) -> Result<ir::Expr> {
    match e.ty {
        Type::String => Ok(e),
        Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time => {
            let span = e.span;
            Ok(ir::Expr::operation(
                "stringify",
                Type::String,
                vec![e],
                span,
            ))
        }
        _ => fail(
            e.span,
            format!("{operation} accepts string, int, float, bool, Date or Time"),
        ),
    }
}

fn binary(op: &str, a: ir::Expr, b: ir::Expr, span: Span) -> Result<ir::Expr> {
    if op == "+" && (a.ty == Type::String || b.ty == Type::String) {
        return Ok(ir::Expr {
            op: "binary".into(),
            value: op.into(),
            owner: None,
            ty: Type::String,
            args: vec![
                stringify(a, "string concatenation")?,
                stringify(b, "string concatenation")?,
            ],
            span,
        });
    }
    let (mut a, mut b) = promote(a, b)?;
    let ty = match op {
        "&&" | "||" if a.ty == Type::Bool && b.ty == Type::Bool => Type::Bool,
        "==" | "!=" if a.ty == b.ty => Type::Bool,
        "<" | "<=" | ">" | ">="
            if a.ty == b.ty
                && (numeric(&a.ty) || matches!(a.ty, Type::Length | Type::Date | Type::Time)) =>
        {
            Type::Bool
        }
        "+" if a.ty == Type::String && b.ty == Type::String => Type::String,
        "+" | "-" if a.ty == Type::Length && b.ty == Type::Length => Type::Length,
        "*" | "/" if a.ty == Type::Length && numeric(&b.ty) => {
            b = coerce(b, Type::Float)?;
            Type::Length
        }
        "*" if numeric(&a.ty) && b.ty == Type::Length => {
            a = coerce(a, Type::Float)?;
            Type::Length
        }
        "/" if a.ty == Type::Length && b.ty == Type::Length => Type::Float,
        "+" | "-" | "*" | "/" if numeric(&a.ty) && a.ty == b.ty => a.ty.clone(),
        "%" if a.ty == Type::Int && b.ty == Type::Int => Type::Int,
        _ => {
            return fail(
                span,
                format!(
                    "invalid operands to `{op}`: {} and {}",
                    a.ty.name(),
                    b.ty.name()
                ),
            );
        }
    };
    Ok(ir::Expr {
        op: "binary".into(),
        value: op.into(),
        owner: None,
        ty,
        args: vec![a, b],
        span,
    })
}

type Dependencies = BTreeMap<String, (Span, Vec<String>)>;

fn check_cycles(edges: &Dependencies, description: &str) -> Result<()> {
    if let Some(name) = dependency_cycle(edges) {
        return fail(
            edges[name].0,
            format!("cyclic {description} involving `{name}`"),
        );
    }
    Ok(())
}

/// Find a member that participates in a dependency cycle.
pub fn dependency_cycle<T>(edges: &BTreeMap<String, (T, Vec<String>)>) -> Option<&str> {
    fn visit<'a, T>(
        name: &'a str,
        edges: &'a BTreeMap<String, (T, Vec<String>)>,
        active: &mut BTreeSet<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> Option<&'a str> {
        if done.contains(name) {
            return None;
        }
        let (_, next) = edges.get(name)?;
        if !active.insert(name) {
            return Some(name);
        }
        for dependency in next {
            if let Some(name) = visit(dependency, edges, active, done) {
                return Some(name);
            }
        }
        active.remove(name);
        done.insert(name);
        None
    }

    let mut done = BTreeSet::new();
    let mut active = BTreeSet::new();
    for name in edges.keys() {
        if let Some(name) = visit(name, edges, &mut active, &mut done) {
            return Some(name);
        }
    }
    None
}

/// Resolve a global's local or cross-global dependency to a module-wide name.
pub fn qualify_global_dependency(component: &str, path: &str) -> String {
    path.strip_prefix("__global_").map_or_else(
        || format!("{component}.{path}"),
        |name| {
            let (global, member) = name.split_once('.').unwrap_or((name, ""));
            format!("{global}.root.{member}")
        },
    )
}

fn check_composition(
    components: &[(&ast::Component, Vec<LoweredMember<'_>>)],
    source_files: &[String],
) -> Result<()> {
    let definitions: BTreeMap<_, _> = components
        .iter()
        .map(|(c, members)| (c.name.as_str(), members.as_slice()))
        .collect();
    let types = components
        .iter()
        .map(|(c, members)| {
            let instances = members
                .iter()
                .filter_map(|m| match m {
                    LoweredMember::BeginElement {
                        kind: LoweredElementKind::Component(symbol),
                        ..
                    } => Some((*symbol).into()),
                    _ => None,
                })
                .collect();
            (c.name.clone(), (c.span, instances))
        })
        .collect();
    check_cycles(&types, "component instantiation")?;
    let mut globals = Dependencies::new();
    for (component, members) in components.iter().filter(|(component, _)| component.global) {
        let mut edges = Dependencies::new();
        let mut links = BTreeMap::new();
        collect_bindings(
            members,
            &definitions,
            "",
            &mut edges,
            &mut links,
            &mut BindingChecks::default(),
            false,
        );
        for (key, (span, dependencies)) in edges {
            globals.insert(
                qualify_global_dependency(&component.name, &key),
                (
                    span,
                    dependencies
                        .iter()
                        .map(|name| qualify_global_dependency(&component.name, name))
                        .collect(),
                ),
            );
        }
    }
    check_cycles(&globals, "global binding or callback call")?;
    for members in definitions.values() {
        let mut edges = Dependencies::new();
        let mut links = BTreeMap::new();
        let mut checks = BindingChecks::default();
        collect_bindings(
            members,
            &definitions,
            "",
            &mut edges,
            &mut links,
            &mut checks,
            false,
        );
        let overlays: Vec<_> = edges
            .extract_if(.., |key, _| key.starts_with("@state-input:"))
            .collect();
        for (key, (span, dependencies)) in overlays {
            let Some(destination) = key.strip_prefix("@state-input:") else {
                continue;
            };
            if links.contains_key(destination) {
                return fail(span, "state cannot override a two-way component input");
            }
            edges
                .entry(destination.into())
                .or_insert((span, Vec::new()))
                .1
                .extend(dependencies);
        }
        check_cycles(&edges, "property binding or callback call")?;
        checks.geometry.validate(&edges)?;
        checks
            .ownership
            .validate(|endpoint| terminal_binding(endpoint, &links), source_files)?;
    }
    Ok(())
}

#[derive(Default)]
struct BindingChecks {
    geometry: GeometryFlow,
    ownership: crate::ownership::OwnershipChecks,
}

#[derive(Default)]
struct GeometryFlow {
    overlays: BTreeMap<String, bool>,
    sinks: Vec<(String, String, Span)>,
}

impl GeometryFlow {
    fn validate(&self, edges: &Dependencies) -> Result<()> {
        fn sources<'a>(
            name: &'a str,
            edges: &'a Dependencies,
            flow: &GeometryFlow,
            memo: &mut BTreeMap<&'a str, u8>,
        ) -> u8 {
            if let Some(&cached) = memo.get(name) {
                return cached;
            }
            let mask = if let Some(source) = name.strip_prefix("@geometry:") {
                let owner = source
                    .rsplit_once('.')
                    .map(|(owner, _)| owner)
                    .unwrap_or_default();
                if flow.overlays.get(owner).copied().unwrap_or(false) {
                    2
                } else {
                    1
                }
            } else if let Some((_, dependencies)) = edges.get(name) {
                dependencies.iter().fold(0, |mask, dependency| {
                    mask | sources(dependency, edges, flow, memo)
                })
            } else {
                0
            };
            memo.insert(name, mask);
            mask
        }

        let mut memo = BTreeMap::new();
        for (owner, value, span) in &self.sinks {
            let overlay = self.overlays.get(owner).copied().unwrap_or(false);
            let invalid_sources = if overlay { 2 } else { 3 };
            if sources(value, edges, self, &mut memo) & invalid_sources != 0 {
                return fail(
                    *span,
                    "layout feedback: a layout binding cannot depend on geometry from its own or a later layout phase",
                );
            }
        }
        Ok(())
    }
}

#[expect(
    clippy::expect_used,
    reason = "binding analysis seeds each stack with a root and only pops matched element scopes"
)]
fn binding_scope<T>(stack: &[T]) -> &T {
    stack.last().expect("active binding scope")
}

fn geometry_sensitive_parts<'a>(
    members: &'a [LoweredMember<'_>],
) -> (BTreeSet<&'a str>, BTreeSet<&'a str>) {
    let mut axes = BTreeMap::<&str, u8>::new();
    let mut layout_progress = BTreeSet::new();
    let mut owners = vec!["root"];
    for member in members {
        match member {
            LoweredMember::BeginElement { key, kind, .. } => {
                if *kind == LoweredElementKind::Builtin(ItemKind::ProgressFill) {
                    layout_progress.insert(*binding_scope(&owners));
                }
                owners.push(key);
                if matches!(
                    kind,
                    LoweredElementKind::Builtin(
                        ItemKind::Text | ItemKind::Label | ItemKind::StyledText
                    )
                ) {
                    axes.insert(key, 0);
                }
            }
            LoweredMember::EndElement => {
                owners.pop();
            }
            LoweredMember::Binding(binding)
                if binding.value.op == "literal" && binding.value.ty == Type::Length =>
            {
                if let Some(flags) = axes.get_mut(binding_scope(&owners)) {
                    match binding.name.as_str() {
                        "width" => *flags |= 1,
                        "height" => *flags |= 2,
                        _ => {}
                    }
                }
            }
            LoweredMember::StateBinding(state)
                if matches!(state.binding.name.as_str(), "width" | "height") =>
            {
                if let Some(flags) = axes.get_mut(binding_scope(&owners)) {
                    *flags |= 4;
                }
            }
            _ => {}
        }
    }
    let fixed_labels = axes
        .into_iter()
        .filter_map(|(owner, flags)| (flags == 3).then_some(owner))
        .collect();
    (fixed_labels, layout_progress)
}

fn geometry_safe_binding(kind: Option<ItemKind>, property: &str, fixed_label: bool) -> bool {
    matches!(
        property,
        "background"
            | "color"
            | "border-color"
            | "link-color"
            | "selection-color"
            | "selected-text-color"
            | "accessible-name"
            | "accessible-description"
            | "opacity"
            | "cache-rendering-hint"
            | "z"
            // Canvas painting and backing extents are separate from Rectangle measurement.
            | "canvas-commands"
            | "canvas-viewport-w"
            | "canvas-viewport-h"
            | "canvas-item-w"
            | "canvas-item-h"
            | "canvas-view-w"
            | "canvas-view-h"
            | "canvas-content-w"
            | "canvas-content-h"
    ) || kind.is_some_and(ItemKind::is_frame_clock) && property == "running"
        || kind.is_some_and(item_scroll_control)
            && matches!(property, "position" | "size" | "minimum-size" | "policy")
        || matches!(kind, Some(ItemKind::ProgressIndicator | ItemKind::Spinner))
            && property == "progress"
        || kind.is_some_and(item_is_window) && property == "title"
        || property == "text" && fixed_label
}

fn collect_bindings(
    members: &[LoweredMember<'_>],
    definitions: &BTreeMap<&str, &[LoweredMember<'_>]>,
    prefix: &str,
    edges: &mut Dependencies,
    links: &mut BTreeMap<String, String>,
    checks: &mut BindingChecks,
    inherited_overlay: bool,
) {
    let instances: BTreeSet<_> = members
        .iter()
        .filter_map(|m| match m {
            LoweredMember::BeginElement {
                key,
                kind: LoweredElementKind::Component(_),
                ..
            } => Some(key.as_str()),
            _ => None,
        })
        .collect();
    let stacks: BTreeSet<_> = members
        .iter()
        .filter_map(|member| match member {
            LoweredMember::BeginElement {
                key,
                kind: LoweredElementKind::Builtin(ItemKind::StackView),
                ..
            } => Some(key.as_str()),
            _ => None,
        })
        .collect();
    let path = |owner: &str, name: &str| {
        if instances.contains(owner) {
            format!("{prefix}{owner}/root.{name}")
        } else {
            format!("{prefix}{owner}.{name}")
        }
    };
    let scope_path = |owner: &str| path(owner, "").trim_end_matches('.').to_owned();
    let (fixed_labels, layout_progress) = geometry_sensitive_parts(members);
    let safe_binding = |owner: &str, kind, property, fixed_label| {
        geometry_safe_binding(kind, property, fixed_label)
            && !(property == "progress" && layout_progress.contains(owner))
    };

    fn dependencies(e: &ir::Expr, path: &impl Fn(&str, &str) -> String, out: &mut Vec<String>) {
        if e.op == "viewport_read" && scroll_view_bar_metric("ScrollView", &e.value) {
            if let Some(owner) = &e.owner {
                out.push(format!("@geometry:{}", path(owner, &e.value)));
            }
            return;
        }
        // The host publishes these values, so they are inputs to the graph.
        if matches!(
            e.op.as_str(),
            "focus_read"
                | "game_clock_read"
                | "area_2d_read"
                | "trigger_3d_read"
                | "combo_popup_read"
                | "button_pressed"
                | "text_selection_read"
                | "text_command_available"
                | "image_playback_read"
                | "scale_rotate_read"
                | "swipe_read"
                | "hover_read"
                | "touch_area_read"
                | "split_resizing"
                | "flick_motion_read"
        ) || e.op == "viewport_read" && !matches!(e.value.as_str(), "content-x" | "content-y")
        {
            return;
        }
        if let Some(owner) = &e.owner {
            if e.op == "combo_state_read" {
                let input = match e.value.as_str() {
                    "count" => "model",
                    "current-value" => "@combo-value",
                    "edit-text" => "@combo-draft",
                    _ => "@combo-selection",
                };
                out.push(path(owner, input));
                return;
            }
            if e.op == "range_position_read" {
                out.push(path(owner, "@range-position"));
                if e.value.contains("visual") {
                    out.push(path(owner, "@range-direction"));
                }
                return;
            }
            if e.op == "toggle_state_read" {
                out.extend(["checked", "check-state"].map(|name| path(owner, name)));
                return;
            }
            if matches!(e.op.as_str(), "text_accepts" | "text_validity") {
                out.extend(
                    builtins::TEXT_SUBMISSION_INPUTS
                        .iter()
                        .map(|name| path(owner, name)),
                );
                out.extend(["editable", "@combo-draft"].map(|name| path(owner, name)));
                return;
            }
            if matches!(
                e.op.as_str(),
                "list_selection_read"
                    | "list_row_selected"
                    | "tree_selection_keys"
                    | "list_selection_keys"
            ) || e.op == "tree_query"
                && matches!(e.value.as_str(), "is-row-selected" | "is-key-selected")
                || e.op == "table_selection_read"
                    && matches!(
                        e.value.as_str(),
                        "selection-count"
                            | "has-selection"
                            | "selection-active"
                            | "selection-dragging"
                    )
            {
                out.extend(
                    [
                        "@view-rows",
                        "current-index",
                        "current-key",
                        "current-row",
                        "multi-select",
                        "selection-target",
                    ]
                    .map(|name| path(owner, name)),
                );
                for argument in &e.args {
                    dependencies(argument, path, out);
                }
                return;
            }
            if e.op == "scroll_control_read" && e.value == "position" {
                out.push(path(owner, "size"));
            }
            let name = if e.op == "tree_query" {
                "@tree"
            } else if e.op == "view_count" && e.value == "source-row-count" {
                "@view-source"
            } else if matches!(e.op.as_str(), "view_count" | "view_index") {
                "@view-rows"
            } else if e.op == "stack_read" {
                "@stack"
            } else if e.op == "radio_checked" {
                "checked"
            } else if e.op == "navigation_active" {
                "@navigation-active"
            } else if e.op == "navigation_index" {
                "@navigation-choice"
            } else if e.op == "navigation_count" {
                "@navigation-count"
            } else {
                &e.value
            };
            let target = path(owner, name);
            out.push(
                if matches!(e.op.as_str(), "geometry_read" | "spatial_pose_query")
                    || e.op == "scene_view_query" && e.value != "render-stats"
                    || e.op == "scroll_control_read"
                        && (e.ty == Type::Bool || e.value.starts_with("visual-"))
                {
                    format!("@geometry:{target}")
                } else if e.op == "call" {
                    format!("{target}()")
                } else {
                    target
                },
            );
        }
        for argument in &e.args {
            dependencies(argument, path, out);
        }
    }

    let mut owners = vec!["root"];
    let mut layout_scopes = vec![(None, inherited_overlay)];
    let mut alias_handlers = Vec::new();
    let mut action_groups = Vec::new();
    let mut non_exclusive_groups = BTreeSet::new();
    let mut radio_groups = BTreeMap::<&str, Vec<(&str, Span, Vec<&str>)>>::new();
    let mut selection_controls = BTreeMap::<&str, (Span, Vec<(&str, Span)>)>::new();
    let mut state_inputs = BTreeMap::<(&str, &str), Vec<String>>::new();
    let mut kinds = BTreeMap::new();
    let mut swipe_pages = BTreeMap::<&str, Vec<&str>>::new();
    let mut range_directions = Vec::new();
    let mut preview_ranges = BTreeSet::new();
    for m in members {
        let (name, value, span): (&str, &ir::Expr, Span) = match m {
            LoweredMember::BeginElement {
                key, kind, span, ..
            } => {
                let item_kind = kind.builtin();
                if let Some(item_kind) = item_kind {
                    kinds.insert(key.as_str(), item_kind);
                }
                if let Some(item_kind) = item_kind.filter(|kind| item_scroll_control(*kind)) {
                    for metric in ["visual-position", "visual-size"] {
                        let mut inputs = ["size", "minimum-size", "policy"]
                            .map(|name| path(key, name))
                            .to_vec();
                        if metric == "visual-position" {
                            inputs.push(path(key, "position"));
                        }
                        edges.insert(format!("@geometry:{}", path(key, metric)), (*span, inputs));
                    }
                    for metric in ["active", "pressed", "hovered"] {
                        if item_scroll_state_property(item_kind, metric) {
                            let mut inputs = ["size", "policy", "interactive", "enabled"]
                                .map(|name| path(key, name))
                                .to_vec();
                            if metric == "active" {
                                inputs.push(path(key, "position"));
                            }
                            edges.insert(
                                format!("@geometry:{}", path(key, metric)),
                                (*span, inputs),
                            );
                        }
                    }
                }
                if *kind == LoweredElementKind::Builtin(ItemKind::ProgressIndicator) {
                    let inputs = ["minimum", "maximum", "progress"]
                        .map(|name| path(key, name))
                        .to_vec();
                    edges.insert(path(key, "@range-position"), (*span, inputs));
                    let mut scopes = owners.clone();
                    scopes.push(key);
                    range_directions.push((key.as_str(), *span, scopes));
                }
                if matches!(
                    kind,
                    LoweredElementKind::Builtin(
                        ItemKind::Slider | ItemKind::RangeSlider | ItemKind::Dial
                    )
                ) {
                    let mut inputs = vec![path(key, "minimum"), path(key, "maximum")];
                    if *kind == LoweredElementKind::Builtin(ItemKind::RangeSlider) {
                        inputs.extend(["lower-value", "upper-value"].map(|name| path(key, name)));
                    } else {
                        inputs.push(path(key, "value"));
                    }
                    if *kind != LoweredElementKind::Builtin(ItemKind::Dial) {
                        inputs.push(path(key, "live"));
                    }
                    edges.insert(path(key, "@range-position"), (*span, inputs));
                    let mut scopes = owners.clone();
                    scopes.push(key);
                    range_directions.push((key.as_str(), *span, scopes));
                }
                if item_kind == Some(ItemKind::StackLayout) {
                    selection_controls.entry(key).or_insert((*span, Vec::new()));
                }
                if let Some(parent) = owners.last()
                    && matches!(
                        (item_kind, kinds.get(parent).copied()),
                        (
                            Some(ItemKind::RadioButton),
                            Some(ItemKind::RadioGroup | ItemKind::ListView | ItemKind::GridView)
                        ) | (Some(ItemKind::TabButton), Some(ItemKind::TabBar))
                            | (Some(ItemKind::Tab), Some(ItemKind::TabWidget))
                            | (Some(ItemKind::SwipePage), Some(ItemKind::SwipeView))
                            | (_, Some(ItemKind::StackLayout))
                    )
                    && !item_kind.is_some_and(item_nonvisual_element)
                {
                    selection_controls
                        .entry(parent)
                        .or_insert_with(|| (*span, Vec::new()))
                        .1
                        .push((key, *span));
                }
                if *kind == LoweredElementKind::Builtin(ItemKind::SwipePage) {
                    swipe_pages
                        .entry(binding_scope(&owners))
                        .or_default()
                        .push(key);
                }
                if matches!(
                    kind,
                    LoweredElementKind::Builtin(ItemKind::TableView | ItemKind::StandardTableView)
                ) {
                    let mut inputs = vec![path(key, "undoable"), path(key, "pasteable")];
                    if *kind == LoweredElementKind::Builtin(ItemKind::StandardTableView) {
                        inputs.push(path(key, "model"));
                    }
                    for name in ["can-undo", "can-redo"] {
                        edges.insert(path(key, name), (*span, inputs.clone()));
                    }
                } else if *kind == LoweredElementKind::Builtin(ItemKind::TableRow) {
                    let table = binding_scope(&owners);
                    for name in ["can-undo", "can-redo"] {
                        if let Some((_, inputs)) = edges.get_mut(&path(table, name)) {
                            inputs.push(path(key, "@model"));
                        }
                    }
                }
                if *kind == LoweredElementKind::Builtin(ItemKind::TreeRow)
                    && binding_scope(&layout_scopes).0 == Some(ItemKind::TreeView)
                {
                    let tree = binding_scope(&owners);
                    edges.insert(
                        path(tree, "@tree"),
                        (
                            *span,
                            vec![
                                path(key, "@model"),
                                path(tree, "root-key"),
                                path(tree, "filter-text"),
                            ],
                        ),
                    );
                }
                if item_kind
                    .is_some_and(|kind| item_viewport_kind(kind) && !item_content_viewport(kind))
                {
                    let source = match *kind {
                        LoweredElementKind::Builtin(
                            ItemKind::StandardListView | ItemKind::StandardTableView,
                        ) => vec![path(key, "model")],
                        _ => Vec::new(),
                    };
                    edges.insert(path(key, "@view-source"), (*span, source));
                    let mut rows = vec![path(key, "@view-source")];
                    match *kind {
                        LoweredElementKind::Builtin(ItemKind::TreeView) => {
                            rows.push(path(key, "@tree"))
                        }
                        LoweredElementKind::Builtin(ItemKind::StandardTableView) => {
                            rows.extend([path(key, "filter-text"), path(key, "auto-sort")]);
                        }
                        _ => {}
                    }
                    edges.insert(path(key, "@view-rows"), (*span, rows));
                }
                owners.push(key);
                let overlay = binding_scope(&layout_scopes).1
                    || matches!(
                        kind,
                        LoweredElementKind::Builtin(ItemKind::PopupWindow | ItemKind::Tooltip)
                    );
                layout_scopes.push((item_kind, overlay));
                checks.geometry.overlays.insert(scope_path(key), overlay);
                if let LoweredElementKind::Component(symbol) = *kind {
                    collect_bindings(
                        definitions[symbol],
                        definitions,
                        &format!("{prefix}{key}/"),
                        edges,
                        links,
                        checks,
                        overlay,
                    );
                } else if item_kind.is_some_and(item_viewport_kind) {
                    for offset in ["content-x", "content-y"] {
                        edges.insert(path(key, offset), (*span, Vec::new()));
                    }
                }
                continue;
            }
            LoweredMember::ScrollTarget { target, span } => {
                let owner = binding_scope(&owners);
                let source = format!("@geometry:{}", path(target, "scroll-range"));
                for metric in ["position", "size"] {
                    edges.insert(
                        path(owner, metric),
                        (*span, vec![source.clone(), path(owner, "orientation")]),
                    );
                }
                continue;
            }
            LoweredMember::EndElement => {
                owners.pop();
                layout_scopes.pop();
                continue;
            }
            LoweredMember::ActionRef { owner, span } => {
                edges.insert(
                    path(binding_scope(&owners), "checked"),
                    (*span, vec![path(owner, "checked")]),
                );
                continue;
            }
            LoweredMember::ActionGroupRef { membership, span } => {
                action_groups.push((*binding_scope(&owners), membership.group.as_str(), *span));
                continue;
            }
            LoweredMember::RadioGroupRef { group, span } => {
                radio_groups.entry(group).or_default().push((
                    *binding_scope(&owners),
                    *span,
                    owners.clone(),
                ));
                continue;
            }
            LoweredMember::CheckGroupRef {
                group,
                property,
                span,
            } => {
                let member = binding_scope(&owners);
                edges
                    .entry(path(group, "check-state"))
                    .or_insert((*span, Vec::new()))
                    .1
                    .push(path(member, property));
                continue;
            }
            LoweredMember::Condition(value) | LoweredMember::Repeat { model: value, .. } => {
                let owner = binding_scope(&owners);
                let key = path(
                    owner,
                    if matches!(m, LoweredMember::Condition(_)) {
                        "@visible"
                    } else {
                        "@model"
                    },
                );
                let mut deps = Vec::new();
                dependencies(value, &path, &mut deps);
                edges.insert(key.clone(), (value.span, deps));
                if matches!(m, LoweredMember::Repeat { .. })
                    && let [.., parent, _] = owners.as_slice()
                    && let Some((_, inputs)) = edges.get_mut(&path(parent, "@view-source"))
                {
                    inputs.push(key.clone());
                }
                checks
                    .geometry
                    .sinks
                    .push((scope_path(owner), key, value.span));
                continue;
            }
            LoweredMember::StateSelection(selection) => {
                let mut deps = Vec::new();
                for (_, condition) in &selection.cases {
                    dependencies(condition, &path, &mut deps);
                }
                edges.insert(path(&selection.owner, "@state"), (selection.span, deps));
                continue;
            }
            LoweredMember::StateBinding(state) => {
                let owner = binding_scope(&owners);
                let binding = &state.binding;
                if matches!(
                    binding.name.as_str(),
                    "text" | "visible" | "enabled" | "layout-direction"
                ) || (kinds.get(owner) == Some(&ItemKind::ProgressIndicator)
                    && matches!(binding.name.as_str(), "minimum" | "maximum" | "progress"))
                {
                    let inputs = state_inputs
                        .entry((owner, binding.name.as_str()))
                        .or_default();
                    inputs.push(path(&state.owner, "@state"));
                    dependencies(&binding.value, &path, inputs);
                }
                if state.instance_input {
                    let destination = instance_storage(
                        path(owner, &binding.name),
                        &format!("{prefix}{owner}/"),
                        links,
                    );
                    let mut deps = vec![path(&state.owner, "@state")];
                    dependencies(&binding.value, &path, &mut deps);
                    edges
                        .entry(format!("@state-input:{destination}"))
                        .or_insert((binding.span, Vec::new()))
                        .1
                        .extend(deps);
                } else if !safe_binding(
                    owner,
                    binding_scope(&layout_scopes).0,
                    &binding.name,
                    fixed_labels.contains(owner),
                ) {
                    let key = path(owner, &format!("@state.{}.{}", state.case, binding.name));
                    let mut deps = vec![path(&state.owner, "@state")];
                    dependencies(&binding.value, &path, &mut deps);
                    edges.insert(key.clone(), (binding.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, binding.span));
                }
                continue;
            }
            LoweredMember::InstanceLayout(binding) => {
                let owner = binding_scope(&owners);
                if !safe_binding(owner, binding_scope(&layout_scopes).0, &binding.name, false) {
                    let key = path(owner, &format!("@layout.{}", binding.name));
                    let mut deps = Vec::new();
                    dependencies(&binding.value, &path, &mut deps);
                    edges.insert(key.clone(), (binding.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, binding.span));
                }
                continue;
            }
            LoweredMember::Animation(animation) => {
                let Some(enabled) = &animation.enabled else {
                    continue;
                };
                let owner = binding_scope(&owners);
                if !safe_binding(
                    owner,
                    binding_scope(&layout_scopes).0,
                    &animation.property,
                    false,
                ) {
                    let key = path(owner, &format!("@animate.{}", animation.property));
                    let mut deps = Vec::new();
                    dependencies(enabled, &path, &mut deps);
                    edges.insert(key.clone(), (animation.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, animation.span));
                }
                continue;
            }
            LoweredMember::StateTiming(timing) => {
                let owner = binding_scope(&owners);
                let animation = &timing.animation;
                if !safe_binding(
                    owner,
                    binding_scope(&layout_scopes).0,
                    &animation.property,
                    false,
                ) {
                    let key = path(
                        owner,
                        &format!(
                            "@transition.{}.{}.{}",
                            timing.case, timing.direction, animation.property
                        ),
                    );
                    let mut deps = vec![path(&timing.owner, "@state")];
                    if let Some(enabled) = &animation.enabled {
                        dependencies(enabled, &path, &mut deps);
                    }
                    edges.insert(key.clone(), (animation.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, animation.span));
                }
                continue;
            }
            LoweredMember::Property(p) => (&p.name, &p.init, p.span),
            LoweredMember::Handler(callback) => {
                checks
                    .ownership
                    .callback(None, callback, prefix.is_empty(), &path);
                continue;
            }
            LoweredMember::Callback(callback) | LoweredMember::InstanceHandler(callback) => {
                let owner = binding_scope(&owners);
                let endpoint = matches!(m, LoweredMember::Callback(_))
                    .then(|| format!("{}()", path(owner, &callback.name)));
                checks
                    .ownership
                    .callback(endpoint, callback, prefix.is_empty(), &path);
                let mut deps = Vec::new();
                for statement in ir::walk_statements(&callback.body) {
                    match statement {
                        ir::Statement::If { condition, .. } => {
                            dependencies(condition, &path, &mut deps)
                        }
                        ir::Statement::For { model, .. }
                        | ir::Statement::Let { value: model, .. } => {
                            dependencies(model, &path, &mut deps);
                        }
                        ir::Statement::Assignment(assignment) => {
                            dependencies(&assignment.value, &path, &mut deps)
                        }
                        ir::Statement::Evaluate { evaluate } => {
                            dependencies(evaluate, &path, &mut deps);
                        }
                        ir::Statement::Invoke(call) => {
                            deps.push(format!("{}()", path(&call.owner, &call.name)));
                            for arg in &call.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::Log { level, message, .. } => {
                            dependencies(level, &path, &mut deps);
                            dependencies(message, &path, &mut deps);
                        }
                        ir::Statement::Navigate(navigation) => {
                            if let Some(page) = &navigation.page {
                                dependencies(page, &path, &mut deps);
                            }
                        }
                        ir::Statement::SceneTouch(command) => {
                            for arg in command.input.operands() {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::ScrollCommand(command) => {
                            for arg in &command.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::PositionChild(command) => {
                            for alignment in &command.alignments {
                                dependencies(alignment, &path, &mut deps);
                            }
                        }
                        ir::Statement::SourceSelection(command) => {
                            for arg in &command.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::TextCommand(command) => {
                            for arg in &command.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::MoveColumn(command) | ir::Statement::MoveRow(command) => {
                            for position in &command.positions {
                                dependencies(position, &path, &mut deps);
                            }
                        }
                        ir::Statement::ModelEdit {
                            model, arguments, ..
                        } => {
                            dependencies(model, &path, &mut deps);
                            for argument in arguments {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::MoveNavigationItem { positions, .. } => {
                            for position in positions {
                                dependencies(position, &path, &mut deps);
                            }
                        }
                        ir::Statement::SetRowHeight(command) => {
                            for argument in &command.arguments {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::TableSelectionCommand(command) => {
                            for argument in &command.args {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::TableSortCommand(command) => {
                            for argument in &command.args {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::RestoreSplit(command) => {
                            dependencies(&command.state, &path, &mut deps);
                        }
                        ir::Statement::TreeCommand(command) => {
                            for argument in &command.args {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::WindowCommand(command) => {
                            if let Some(argument) = &command.argument {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::Media(command) => {
                            if let Some(position) = &command.position {
                                dependencies(position, &path, &mut deps);
                            }
                        }
                        ir::Statement::CheckGroupCommand(command) => {
                            dependencies(&command.state, &path, &mut deps)
                        }
                        ir::Statement::Timer(_)
                        | ir::Statement::Popup(_)
                        | ir::Statement::NativeDialogOpen(_)
                        | ir::Statement::SecondaryWindowCommand(_)
                        | ir::Statement::FocusCommand(_)
                        | ir::Statement::ButtonClick(_)
                        | ir::Statement::ButtonToggle { .. }
                        | ir::Statement::TableHistoryCommand { .. }
                        | ir::Statement::SwipeCancel { .. }
                        | ir::Statement::CancelFlick { .. }
                        | ir::Statement::ReturnToBounds { .. }
                        | ir::Statement::WindowClose { .. } => {}
                    }
                }
                if let Some(result) = &callback.result {
                    dependencies(result, &path, &mut deps);
                }
                let owner = binding_scope(&owners);
                let slot = format!("{}()", path(owner, &callback.name));
                if let Some(target) = &callback.alias {
                    let target = format!("{}()", path(&target.owner, &target.name));
                    if callback.has_handler {
                        alias_handlers.push((target.clone(), callback.span, deps));
                    }
                    links.insert(slot.clone(), target.clone());
                    edges.insert(slot, (callback.span, vec![target]));
                } else if matches!(m, LoweredMember::InstanceHandler(_)) {
                    let destination = terminal_binding(slot, links);
                    edges
                        .entry(destination)
                        .or_insert((callback.span, Vec::new()))
                        .1
                        .extend(deps);
                } else {
                    edges.insert(slot, (callback.span, deps));
                }
                continue;
            }
            LoweredMember::Binding(b) | LoweredMember::InstanceLink(b)
                if instances.contains(binding_scope(&owners)) =>
            {
                (&b.name, &b.value, b.span)
            }
            LoweredMember::Binding(b)
                if b.name == "initial-page" && stacks.contains(binding_scope(&owners)) =>
            {
                ("@stack", &b.value, b.span)
            }
            LoweredMember::Binding(b) | LoweredMember::ControlLink(b) => {
                (&b.name, &b.value, b.span)
            }
            _ => continue,
        };
        let mut deps = Vec::new();
        dependencies(value, &path, &mut deps);
        let owner = binding_scope(&owners);
        if name == "exclusive" && value.op == "literal" && value.value == "false" {
            non_exclusive_groups.insert(*owner);
        }
        if name == "live" && !(value.op == "literal" && value.value == "true") {
            preview_ranges.insert(*owner);
        }
        let mut destination = path(owner, name);
        if let LoweredMember::Property(property) = m
            && property.mode == ast::PropertyMode::BoundInput
        {
            checks
                .ownership
                .inputs
                .insert(destination.clone(), property.init.span);
        }
        if !instances.contains(owner)
            && matches!(m, LoweredMember::Binding(_) | LoweredMember::ControlLink(_))
            && !safe_binding(
                owner,
                binding_scope(&layout_scopes).0,
                name,
                fixed_labels.contains(owner),
            )
        {
            checks
                .geometry
                .sinks
                .push((scope_path(owner), destination.clone(), span));
        }
        if value.op == "control_read"
            && let Some(target) = &value.owner
        {
            checks
                .geometry
                .sinks
                .push((scope_path(target), path(target, &value.value), span));
        }
        if instances.contains(owner) {
            // Keep alias edges in the instance. The caller replaces the
            // initializer at the storage endpoint reached by those edges.
            destination = instance_storage(destination, &format!("{prefix}{owner}/"), links);
            if matches!(m, LoweredMember::Binding(binding) if !binding.initial) {
                checks.ownership.inputs.insert(destination.clone(), span);
            }
        }
        let forwards = matches!(m, LoweredMember::Property(p) if p.alias)
            || matches!(
                m,
                LoweredMember::ControlLink(_) | LoweredMember::InstanceLink(_)
            );
        if forwards
            && value.op != "check_group_read"
            && let [target] = deps.as_slice()
        {
            if prefix.is_empty()
                && !matches!(m, LoweredMember::Property(property) if property.composed_body)
            {
                checks
                    .ownership
                    .links
                    .push(crate::ownership::Access::new(target.clone(), span));
            }
            links.insert(destination.clone(), target.clone());
        }
        edges.insert(destination, (span, deps));
    }
    for (&key, &kind) in &kinds {
        if !matches!(
            kind,
            ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView
        ) {
            continue;
        }
        let value = path(key, "current-value");
        let index = path(key, "current-index");
        let draft = path(key, "edit-text");
        let by_value = edges.contains_key(&value);
        let selection = path(key, "@combo-selection");
        let span = edges
            .get(&value)
            .or_else(|| edges.get(&index))
            .map(|(span, _)| *span)
            .unwrap_or_default();
        edges.insert(
            selection.clone(),
            (
                span,
                vec![
                    path(key, "model"),
                    if by_value { value.clone() } else { index },
                ],
            ),
        );
        let value_source = if by_value { value } else { selection.clone() };
        edges.insert(path(key, "@combo-value"), (span, vec![value_source]));
        let draft_source = if edges.contains_key(&draft) {
            draft
        } else {
            selection
        };
        edges.insert(path(key, "@combo-draft"), (span, vec![draft_source]));
    }
    for (range, span, ancestors) in range_directions {
        if kinds[range] == "ProgressIndicator" {
            if let Some((_, inputs)) = edges.get_mut(&path(range, "@range-position")) {
                for name in ["minimum", "maximum", "progress"] {
                    inputs.extend(
                        state_inputs
                            .get(&(range, name))
                            .into_iter()
                            .flatten()
                            .cloned(),
                    );
                }
            }
        }
        if preview_ranges.contains(range)
            && kinds[range] != "Dial"
            && let Some((_, inputs)) = edges.get_mut(&path(range, "@range-position"))
        {
            inputs.extend(["step", "snap-mode"].map(|name| path(range, name)));
        }
        let mut directions = vec![path(range, "orientation")];
        for owner in ancestors {
            directions.push(path(owner, "layout-direction"));
            directions.extend(
                state_inputs
                    .get(&(owner, "layout-direction"))
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
        }
        edges.insert(path(range, "@range-direction"), (span, directions));
    }
    for (action, group, span) in action_groups {
        if !non_exclusive_groups.contains(group) {
            edges.insert(
                path(action, "checked"),
                (
                    span,
                    vec![path(action, "checkable"), path(group, "current-value")],
                ),
            );
        }
    }
    for (group, options) in radio_groups {
        let value_selection = path(group, "current-value");
        if !edges.contains_key(&value_selection) {
            let index_selection = path(group, "current-index");
            for (option, span, _) in options {
                edges.insert(
                    path(option, "checked"),
                    (span, vec![index_selection.clone()]),
                );
            }
            continue;
        }
        // A value selects the first mounted matching option. A later option
        // depends on the preceding candidates, while an earlier one can read
        // its selection without evaluating later labels.
        let mut previous = None;
        for (option, span, ancestors) in options {
            let value = path(option, "value");
            let mut inputs = if edges.contains_key(&value) {
                vec![value]
            } else {
                let mut inputs = state_inputs
                    .get(&(option, "text"))
                    .cloned()
                    .unwrap_or_default();
                inputs.push(path(option, "text"));
                inputs
            };
            let mut read_flag = |owner, name| {
                inputs.push(path(owner, name));
                inputs.extend(
                    state_inputs
                        .get(&(owner, name))
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
            };
            for (index, &ancestor) in ancestors.iter().enumerate() {
                read_flag(ancestor, "@visible");
                match kinds.get(ancestor) {
                    Some(ItemKind::Tab | ItemKind::StackPage | ItemKind::SwipePage) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "enabled");
                    }
                    Some(ItemKind::Dialog | ItemKind::Drawer | ItemKind::PopupWindow) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "open");
                    }
                    Some(ItemKind::StackView) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "@stack");
                    }
                    Some(ItemKind::TabWidget) => read_flag(ancestor, "current-index"),
                    Some(ItemKind::StackLayout) => read_flag(ancestor, "@navigation-choice"),
                    Some(ItemKind::SwipeView) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "current-index");
                        for page in swipe_pages.get(ancestor).into_iter().flatten() {
                            read_flag(page, "visible");
                            read_flag(page, "enabled");
                            read_flag(page, "@visible");
                        }
                    }
                    Some(ItemKind::EmptyState) if index > 0 => {
                        read_flag(ancestors[index - 1], "@view-rows")
                    }
                    _ => {}
                }
            }
            inputs.extend(previous.take());
            let candidate = path(option, "@group-candidate");
            edges.insert(candidate.clone(), (span, inputs));
            edges.insert(
                path(option, "checked"),
                (span, vec![candidate.clone(), value_selection.clone()]),
            );
            previous = Some(candidate);
        }
    }
    for (group, (group_span, options)) in selection_controls {
        let kind = kinds[group];
        let navigation = kind.is_navigation_group();
        let choice = if navigation {
            "@navigation-choice"
        } else {
            "@radio-selected"
        };
        let selection = path(group, choice);
        let value = path(group, "current-value");
        let by_value = edges.contains_key(&value);
        let mut inputs = if by_value {
            vec![value]
        } else {
            vec![path(group, "current-index")]
        };
        if navigation {
            edges.insert(
                path(group, "@navigation-count"),
                (
                    group_span,
                    options
                        .iter()
                        .map(|(option, _)| path(option, "@model"))
                        .collect(),
                ),
            );
        }
        if kind == ItemKind::RadioGroup || navigation {
            if kind == ItemKind::SwipeView {
                inputs.push(path(group, "visible"));
                inputs.extend(
                    state_inputs
                        .get(&(group, "visible"))
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
            }
            for (option, span) in options {
                let flags: &[_] = if kind == ItemKind::StackLayout {
                    &["@model"]
                } else {
                    &["@model", "@visible", "visible", "enabled"]
                };
                for &flag in flags {
                    inputs.push(path(option, flag));
                    inputs.extend(
                        state_inputs
                            .get(&(option, flag))
                            .into_iter()
                            .flatten()
                            .cloned(),
                    );
                }
                if by_value {
                    let key = path(option, "value");
                    if edges.contains_key(&key) {
                        inputs.push(key);
                    } else {
                        inputs.push(path(option, "text"));
                        inputs.extend(
                            state_inputs
                                .get(&(option, "text"))
                                .into_iter()
                                .flatten()
                                .cloned(),
                        );
                    }
                }
                edges.insert(
                    path(
                        option,
                        if navigation {
                            "@navigation-active"
                        } else {
                            "checked"
                        },
                    ),
                    (span, vec![selection.clone()]),
                );
            }
        } else {
            inputs.extend(["current-key", "@view-rows"].map(|name| path(group, name)));
            for (option, span) in options {
                edges.insert(path(option, "checked"), (span, vec![selection.clone()]));
            }
        }
        edges.insert(selection, (group_span, inputs));
    }
    for (target, span, dependencies) in alias_handlers {
        edges
            .entry(terminal_binding(target, links))
            .or_insert((span, Vec::new()))
            .1
            .extend(dependencies);
    }
}

fn terminal_binding(mut name: String, links: &BTreeMap<String, String>) -> String {
    let mut seen = BTreeSet::new();
    while let Some(next) = links.get(&name)
        && seen.insert(name.clone())
    {
        name = next.clone();
    }
    name
}

fn instance_storage(mut name: String, scope: &str, links: &BTreeMap<String, String>) -> String {
    let mut seen = BTreeSet::new();
    while let Some(next) = links.get(&name)
        && next.starts_with(scope)
        && seen.insert(name.clone())
    {
        name = next.clone();
    }
    name
}

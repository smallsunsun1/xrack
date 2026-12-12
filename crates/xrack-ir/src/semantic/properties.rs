//! Built-in property types and binding access.

use super::*;
use xrack_syntax::item_schema::Access;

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
    let ty = if ItemKind::from_name(kind)
        .and_then(|item| binding_target(item, name))
        .is_some()
    {
        Some(Type::String)
    } else {
        builtin_property(kind, name)
    };
    ty.map(|ty| BuiltinProperty { ty, writable: true })
}

/// These bindings are consumed during reference resolution and never become
/// ordinary string-valued visual bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingTarget {
    Action,
    ActionGroup,
    GroupValue,
    Viewport,
    Pane,
}

pub fn binding_target(kind: ItemKind, name: &str) -> Option<BindingTarget> {
    Some(match (kind, name) {
        (ItemKind::Action, "group") => BindingTarget::ActionGroup,
        (ItemKind::Action, "value") => BindingTarget::GroupValue,
        (ItemKind::ScrollBar | ItemKind::ScrollIndicator, "target") => BindingTarget::Viewport,
        (ItemKind::SplitView, "fill-pane") => BindingTarget::Pane,
        (_, "action") if supports_linked_action(kind.name()) || kind == ItemKind::ItemDelegate => {
            BindingTarget::Action
        }
        _ => return None,
    })
}

/// Intrinsic state that can be read without declaring a property on the item.
pub fn builtin_read_only_property(kind: &str, name: &str) -> Option<Type> {
    if let Some(ty) =
        ItemKind::from_name(kind).and_then(|item| item.declaration().read_only_type(name))
    {
        return Some(ty);
    }
    if is_window(kind)
        && let Some(ty) = window_observed_property(name)
    {
        return Some(ty);
    }
    let ty = geometry_property_for(kind, name)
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
    if scroll_view_bar_metric(kind, name)
        || viewport_property(kind, name) && !viewport_offset_property(kind, name)
    {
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
    if radio_checked_property(kind, name)
        || focus_property(kind, name)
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
        match name {
            "acceptable-input" => return Some(Type::Bool),
            "input-validity" => return Some(Type::InputValidity),
            _ => {}
        }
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
    if let Some(property) = kind.declaration().property(name) {
        return Some(property.ty.clone());
    }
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
    if kind.is_timer() {
        return (kind == ItemKind::FrameAnimation && name == "canvas-offscreen")
            .then_some(Type::Bool);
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
        return None;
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
        "current-index" | "count" if matches!(kind, ItemKind::Tumbler | ItemKind::PathView) => {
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
        "interactive" if kind == ItemKind::SwipeView => Type::Bool,
        "open-side" if kind == ItemKind::SwipeDelegate => Type::SwipeSide,
        "full-swipe-left" | "full-swipe-right" if kind == ItemKind::SwipeDelegate => Type::Bool,
        "transition-duration" if kind == ItemKind::SwipeView => Type::Int,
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

/// Shared by the lowering pass and the editor's alias/binding queries.
pub fn two_way_type(kind: &str, name: &str, choice: Option<&Type>) -> Option<Type> {
    let kind = delegate_base(kind).unwrap_or(kind);
    let viewport_offset = viewport_offset_property(kind, name);
    if let Some(decl) = ItemKind::from_name(kind)?.declaration().property(name) {
        return (decl.access == Access::TwoWay).then(|| decl.ty.clone());
    }
    Some(match (kind, name) {
        _ if viewport_offset => Type::Length,
        (kind, "text") if text_input(kind) => Type::String,
        ("CheckBox" | "Switch", "checked") | ("Expander", "expanded") => Type::Bool,
        ("CheckBox", "check-state") => Type::CheckState,
        (kind, "checked")
            if matches!(kind, "MenuItem" | "Action" | "DelayButton" | "GroupBox")
                || builtins::push_button(kind) =>
        {
            Type::Bool
        }
        (kind, "open")
            if matches!(kind, "Dialog" | "Drawer" | "PopupWindow") || picker_popup(kind) =>
        {
            Type::Bool
        }
        ("TableView" | "StandardTableView", "current-row") => Type::Int,
        (kind, "current-key") if kind == "TreeView" || selection_list(kind) => Type::Int,
        ("SwipeDelegate", "open-side") => Type::SwipeSide,
        ("SecondaryWindow", "visible") => Type::Bool,
        ("Tumbler" | "PathView", "current-index") => Type::Int,
        ("Calendar" | "MonthGrid", "date" | "display-month") | ("DatePickerPopup", "date") => {
            Type::Date
        }
        ("TimePicker" | "TimePickerPopup", "time") => Type::Time,
        ("ColorPickerPopup", "color") => Type::Color,
        ("FontPickerPopup", "font") => Type::Font,
        ("Slider" | "Dial" | "DoubleSpinBox", "value") => Type::Float,
        ("ScrollBar", "position") => Type::Float,
        ("RangeSlider", "lower-value" | "upper-value") => Type::Float,
        ("SpinBox", "value")
        | (
            "ComboBox" | "RadioGroup" | "ButtonGroup" | "TabWidget" | "TabBar" | "SwipeView"
            | "StackLayout" | "ListView" | "GridView" | "StandardListView",
            "current-index",
        ) => Type::Int,
        ("ComboBox" | "Tumbler" | "PathView", "current-value") => {
            choice.cloned().unwrap_or(Type::String)
        }
        (kind, "current-value") if builtins::navigation_group(kind) => Type::String,
        ("RadioGroup" | "ButtonGroup", "current-value") => Type::String,
        ("ActionGroup", "current-value") => Type::String,
        ("ComboBox", "edit-text") => Type::String,
        _ => return None,
    })
}

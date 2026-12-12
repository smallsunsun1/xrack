use super::*;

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

pub(super) fn control_event(kind: &str, event: &str) -> bool {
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
        || matches!(kind, ItemKind::TabBar | ItemKind::TabWidget)
            && matches!(event, "tab-close-requested" | "tab-reselected")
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

pub(super) fn scene_repeater_delegate(members: &[Member]) -> Option<&str> {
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

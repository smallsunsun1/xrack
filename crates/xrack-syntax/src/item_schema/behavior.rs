//! The behavior of a declaration is independent of its visual style. Runtime
//! scene nodes can have a different kind from the source (e.g. picker dialogs).
use super::{Capability, EventParameters, EventRoute};
use crate::{ast::Type, builtins::ItemKind};

/// Storage shared by both execution backends. Conditional cases are resolved
/// against the actual links and bindings in xrack-resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlState {
    None,
    Fixed(&'static str, Type),
    Checkable,
    CheckBox,
    ActionGroup,
    Selection,
    Interval,
    ScrollPosition,
    Calendar,
    Picker(&'static str, Type),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlBehavior {
    Internal,
    Display,
    Part,
    Layout,
    Viewport,
    Window,
    SecondaryWindow,
    Platform,
    Scene,
    Media,
    Clock,
    Pointer,
    Gesture,
    WheelHandler,
    DragDrop,
    CustomDrawing,
    CustomItem,
    Delegate,
    AnimatedImage,
    Action,
    ActionGroup,
    PushButton,
    DelayButton,
    StandardButton,
    DialogButton,
    ButtonGroup,
    GroupBox,
    Expander,
    CheckBox,
    Switch,
    RadioButton,
    RadioGroup,
    TextEntry,
    MultilineEntry,
    StyledText,
    SearchField,
    ComboBox,
    ComboPopup,
    IndexedSelection,
    WheelSelection,
    Slider,
    RangeSlider,
    Dial,
    SpinBox,
    DoubleSpinBox,
    ScrollBar,
    CalendarSelection,
    TimePicker,
    TimePickerPopup,
    DatePickerPopup,
    ColorPickerPopup,
    FontPickerPopup,
    FocusScope,
    Loader,
    TabOption,
    TabGroup,
    SwipeView,
    SwipeDelegate,
    StackLayout,
    StackPage,
    StackView,
    SplitView,
    ListSelection,
    TreeView,
    TableSelection,
    TableCell,
    TreeCell,
    Menu,
    MenuItem,
    Shortcut,
    Dialog,
    Drawer,
    Popup,
}

impl ControlBehavior {
    /// No wildcard: introducing a behavior requires choosing its storage.
    pub fn state(self) -> ControlState {
        use ControlBehavior::*;
        use ControlState::{Fixed, Picker};
        match self {
            TextEntry | MultilineEntry | SearchField => Fixed("text", Type::String),
            SecondaryWindow => Fixed("visible", Type::Bool),
            CheckBox => ControlState::CheckBox,
            PushButton => ControlState::Checkable,
            Action | MenuItem | DelayButton | GroupBox | Switch => Fixed("checked", Type::Bool),
            ActionGroup => ControlState::ActionGroup,
            Dialog | Drawer | Popup => Fixed("open", Type::Bool),
            Expander => Fixed("expanded", Type::Bool),
            TimePicker => Fixed("time", Type::Time),
            Clock => Fixed("running", Type::Bool),
            Slider | Dial | DoubleSpinBox => Fixed("value", Type::Float),
            RangeSlider => ControlState::Interval,
            ScrollBar => ControlState::ScrollPosition,
            SpinBox => Fixed("value", Type::Int),
            SwipeDelegate => Fixed("open-side", Type::SwipeSide),
            TableSelection => Fixed("current-row", Type::Int),
            TreeView => Fixed("current-key", Type::Int),
            IndexedSelection => Fixed("current-index", Type::Int),
            CalendarSelection => ControlState::Calendar,
            TimePickerPopup => Picker("time", Type::Time),
            DatePickerPopup => Picker("date", Type::Date),
            ColorPickerPopup => Picker("color", Type::Color),
            FontPickerPopup => Picker("font", Type::Font),
            ComboBox | WheelSelection | RadioGroup | ButtonGroup | TabGroup | SwipeView
            | StackLayout | ListSelection => ControlState::Selection,
            Internal | Display | Part | Layout | Viewport | Window | Platform | Scene | Media
            | Pointer | Gesture | WheelHandler | DragDrop | CustomDrawing | CustomItem
            | Delegate | AnimatedImage | StandardButton | DialogButton | RadioButton
            | StyledText | ComboPopup | FocusScope | Loader | TabOption | StackPage | StackView
            | SplitView | TableCell | TreeCell | Menu | Shortcut => ControlState::None,
        }
    }

    pub const fn uses_typed_actions(self) -> bool {
        use ControlBehavior::*;
        matches!(
            self,
            MultilineEntry
                | IndexedSelection
                | Slider
                | WheelHandler
                | Dial
                | ScrollBar
                | RangeSlider
                | SpinBox
                | DoubleSpinBox
                | SearchField
                | ComboBox
                | RadioGroup
                | ButtonGroup
                | TabGroup
                | SwipeView
                | SwipeDelegate
                | StackView
                | StackPage
                | WheelSelection
                | CalendarSelection
                | TimePicker
                | TimePickerPopup
                | DatePickerPopup
                | ColorPickerPopup
                | FontPickerPopup
                | ListSelection
                | TableSelection
                | SplitView
                | TreeView
                | Dialog
                | Drawer
                | Popup
                | MenuItem
                | Shortcut
                | DelayButton
                | FocusScope
                | StyledText
                | AnimatedImage
                | DragDrop
                | GroupBox
        )
    }

    pub const fn is_text_input(self) -> bool {
        matches!(
            self,
            Self::TextEntry | Self::MultilineEntry | Self::SearchField
        )
    }

    pub const fn accepts_navigation(self) -> bool {
        use ControlBehavior::*;
        matches!(
            self,
            IndexedSelection
                | Slider
                | Dial
                | SpinBox
                | DoubleSpinBox
                | ComboBox
                | SearchField
                | CalendarSelection
                | WheelSelection
                | RadioButton
                | TabOption
                | SwipeView
                | SwipeDelegate
                | ScrollBar
                | ListSelection
                | TableSelection
                | TableCell
                | MultilineEntry
        )
    }

    pub const fn starts_unselected(self) -> bool {
        matches!(
            self,
            Self::RadioGroup
                | Self::ButtonGroup
                | Self::ListSelection
                | Self::TableSelection
                | Self::TreeView
        )
    }
}

impl ItemKind {
    pub const fn behavior(self) -> ControlBehavior {
        self.declaration().behavior
    }

    /// A named dispatch carries no payload and cannot consume a result.
    /// A single control may expose both plain and typed notifications.
    pub fn supports_untyped_dispatch(self, name: &str) -> bool {
        let Some(event) = self.declaration().event(name) else {
            return false;
        };
        if !matches!(event.parameters, EventParameters::Fixed([]))
            || event.result.is_some()
            || !matches!(event.route, EventRoute::Control | EventRoute::Pointer)
        {
            return false;
        }
        match self.behavior() {
            ControlBehavior::CustomItem => matches!(
                name,
                "clicked" | "moved" | "double-clicked" | "press-and-hold"
            ),
            ControlBehavior::SwipeDelegate if name == "clicked" => true,
            behavior => {
                !behavior.uses_typed_actions()
                    || matches!(name, "scrolled" | "flicked" | "refresh-requested")
            }
        }
    }

    pub const fn is_focus_target(self) -> bool {
        let declaration = self.declaration();
        declaration.has(Capability::Focusable) || declaration.has(Capability::ForwardFocus)
    }

    pub const fn accepts_navigation(self) -> bool {
        matches!(self, Self::RangeThumb) || self.behavior().accepts_navigation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untyped_dispatch_never_loses_arguments_or_return_values() {
        for kind in ItemKind::language_items() {
            for event in kind.declaration().events {
                if kind.supports_untyped_dispatch(event.name) {
                    assert_eq!(
                        event.parameters,
                        EventParameters::Fixed(&[]),
                        "{kind:?}.{}",
                        event.name
                    );
                    assert!(event.result.is_none(), "{kind:?}.{}", event.name);
                    assert!(matches!(
                        event.route,
                        EventRoute::Control | EventRoute::Pointer
                    ));
                }
            }
        }
        assert!(ItemKind::Button.supports_untyped_dispatch("clicked"));
        assert!(ItemKind::CheckBox.supports_untyped_dispatch("toggled"));
        assert!(!ItemKind::Expander.supports_untyped_dispatch("expanded-changed"));
        assert!(!ItemKind::CheckBox.supports_untyped_dispatch("check-state-changed"));
        assert!(!ItemKind::Window.supports_untyped_dispatch("close-requested"));
        assert!(!ItemKind::Button.supports_untyped_dispatch("not-an-event"));
    }
}

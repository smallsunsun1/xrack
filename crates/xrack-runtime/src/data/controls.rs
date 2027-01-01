use crate::{ControlBehavior, ItemKind};

fn modal(behavior: ControlBehavior) -> bool {
    matches!(behavior, ControlBehavior::Dialog | ControlBehavior::Drawer)
}

pub fn is_modal_overlay(kind: ItemKind) -> bool {
    modal(kind.behavior())
}

pub fn is_window_overlay(kind: ItemKind) -> bool {
    let behavior = kind.behavior();
    modal(behavior) || behavior == ControlBehavior::Popup
}

#[doc(hidden)]
pub enum DialogEvent {
    Accepted,
    Rejected,
    Applied,
    Reset,
    HelpRequested,
    Discarded,
}

impl DialogEvent {
    pub fn handler(&self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Applied => "applied",
            Self::Reset => "reset",
            Self::HelpRequested => "help-requested",
            Self::Discarded => "discarded",
        }
    }
}

#[doc(hidden)]
pub const SPIN_VIEW_PROPERTIES: &[&str] = &[
    "read-only",
    "editable",
    "minimum",
    "maximum",
    "decimals",
    "decimal-separator",
    "step-size",
    "wrap",
];

pub fn is_spin_box(kind: ItemKind) -> bool {
    matches!(
        kind.behavior(),
        crate::ControlBehavior::SpinBox | crate::ControlBehavior::DoubleSpinBox
    )
}

#[doc(hidden)]
pub const RANGE_VIEW_PROPERTIES: &[&str] = &[
    "minimum",
    "maximum",
    "step",
    "snap-mode",
    "wrap",
    "orientation",
    "input-mode",
    "start-angle",
    "end-angle",
    "live",
];

#[doc(hidden)]
pub fn range_view_properties(kind: ItemKind) -> &'static [&'static str] {
    if kind == ItemKind::ScrollBar {
        &[
            "size",
            "step-size",
            "minimum-size",
            "interactive",
            "policy",
            "orientation",
            "snap-mode",
        ]
    } else {
        RANGE_VIEW_PROPERTIES
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum StackNavigationMethod {
    Push,
    Pop,
    Replace,
    PopTo,
    Reset,
    PushPages,
    ResetTo,
}

impl StackNavigationMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "push" => Self::Push,
            "pop" => Self::Pop,
            "replace" => Self::Replace,
            "pop-to" => Self::PopTo,
            "reset" => Self::Reset,
            "push-pages" => Self::PushPages,
            "reset-to" => Self::ResetTo,
            _ => return None,
        })
    }

    pub fn uses_path(self) -> bool {
        matches!(self, Self::PushPages | Self::ResetTo)
    }
}

/// Number of logical handle slots shared by both scene builders.
#[doc(hidden)]
pub const RANGE_THUMBS: usize = 2;

pub fn is_text_input(kind: ItemKind) -> bool {
    kind.behavior().is_text_input()
}
pub fn is_multiline_text_input(kind: ItemKind) -> bool {
    matches!(kind.behavior(), ControlBehavior::MultilineEntry)
}

pub fn is_toggle(kind: ItemKind) -> bool {
    matches!(
        kind.behavior(),
        ControlBehavior::CheckBox | ControlBehavior::Switch
    )
}

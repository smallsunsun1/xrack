use super::command::ControlAction;
use crate::{InputRoute, ItemKind, Node};

pub fn is_modal_overlay(kind: ItemKind) -> bool {
    matches!(
        kind.behavior(),
        crate::ControlBehavior::Dialog | crate::ControlBehavior::Drawer
    )
}

pub fn is_window_overlay(kind: ItemKind) -> bool {
    is_modal_overlay(kind) || kind.behavior() == crate::ControlBehavior::Popup
}

#[doc(hidden)]
pub fn try_set_overlay_open<E>(
    open: bool,
    input: Option<InputRoute<'_>>,
    current: impl FnOnce() -> Result<bool, E>,
    set_open: impl FnOnce(bool) -> Result<(), E>,
    notify: impl FnOnce(bool) -> Result<(), E>,
) -> Result<bool, E> {
    let route_current = || input.is_none_or(InputRoute::is_current);
    let should_set = crate::property::watch_reads(|reads| {
        Ok(route_current() && current()? != open && !reads.changed() && route_current())
    })?;
    if !should_set {
        return Ok(false);
    }
    set_open(open)?;
    notify(open)?;
    Ok(true)
}

#[doc(hidden)]
pub fn set_overlay_open(
    open: bool,
    input: Option<InputRoute<'_>>,
    current: impl FnOnce() -> bool,
    set_open: impl FnOnce(bool),
    notify: impl FnOnce(bool),
) -> bool {
    try_set_overlay_open(
        open,
        input,
        || Ok::<_, std::convert::Infallible>(current()),
        |open| {
            set_open(open);
            Ok(())
        },
        |open| {
            notify(open);
            Ok(())
        },
    )
    .unwrap_or_else(|error| match error {})
}

#[doc(hidden)]
pub fn is_pane(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Pane | ItemKind::ControlFrame)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopupPlacement {
    #[default]
    Below,
    Above,
    Left,
    Right,
    Offset,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogRole {
    #[default]
    Accept,
    Reject,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogCommand {
    Apply,
    Reset,
    Help,
    Discard,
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

    pub fn try_deliver<E>(
        action: ControlAction,
        input: InputRoute<'_>,
        open: impl FnOnce() -> Result<bool, E>,
        close: impl FnOnce() -> Result<(), E>,
        notify: impl FnOnce(Self) -> Result<(), E>,
    ) -> Result<bool, E> {
        if !open()? || !input.is_current() {
            return Ok(false);
        }
        let event = match action {
            ControlAction::Dialog(DialogRole::Accept) => Self::Accepted,
            ControlAction::Dialog(DialogRole::Reject) => Self::Rejected,
            ControlAction::DialogCommand(DialogCommand::Apply) => Self::Applied,
            ControlAction::DialogCommand(DialogCommand::Reset) => Self::Reset,
            ControlAction::DialogCommand(DialogCommand::Help) => Self::HelpRequested,
            ControlAction::DialogCommand(DialogCommand::Discard) => Self::Discarded,
            _ => return Ok(false),
        };
        if matches!(event, Self::Accepted | Self::Rejected | Self::Discarded) {
            close()?;
        }
        notify(event)?;
        Ok(true)
    }

    pub fn deliver(
        action: ControlAction,
        input: InputRoute<'_>,
        open: impl FnOnce() -> bool,
        close: impl FnOnce(),
        notify: impl FnOnce(Self),
    ) -> bool {
        Self::try_deliver(
            action,
            input,
            || Ok::<_, std::convert::Infallible>(open()),
            || {
                close();
                Ok(())
            },
            |event| {
                notify(event);
                Ok(())
            },
        )
        .unwrap_or_else(|error| match error {})
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StandardButtonKind {
    #[default]
    Ok,
    Open,
    Save,
    SaveAll,
    Cancel,
    Close,
    Apply,
    Reset,
    RestoreDefaults,
    Help,
    Yes,
    YesToAll,
    No,
    NoToAll,
    Abort,
    Retry,
    Ignore,
    Discard,
}

impl StandardButtonKind {
    #[doc(hidden)]
    pub fn accepts_message(self) -> bool {
        matches!(self, Self::Ok | Self::Yes)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Open => "Open",
            Self::Save => "Save",
            Self::SaveAll => "Save All",
            Self::Cancel => "Cancel",
            Self::Close => "Close",
            Self::Apply => "Apply",
            Self::Reset => "Reset",
            Self::RestoreDefaults => "Restore Defaults",
            Self::Help => "Help",
            Self::Yes => "Yes",
            Self::YesToAll => "Yes to All",
            Self::No => "No",
            Self::NoToAll => "No to All",
            Self::Abort => "Abort",
            Self::Retry => "Retry",
            Self::Ignore => "Ignore",
            Self::Discard => "Discard",
        }
    }

    fn dialog_action(self) -> ControlAction {
        match self {
            Self::Ok
            | Self::Open
            | Self::Save
            | Self::SaveAll
            | Self::Yes
            | Self::YesToAll
            | Self::Retry
            | Self::Ignore => ControlAction::Dialog(DialogRole::Accept),
            Self::Cancel | Self::Close | Self::No | Self::NoToAll | Self::Abort => {
                ControlAction::Dialog(DialogRole::Reject)
            }
            Self::Apply => ControlAction::DialogCommand(DialogCommand::Apply),
            Self::Reset | Self::RestoreDefaults => {
                ControlAction::DialogCommand(DialogCommand::Reset)
            }
            Self::Help => ControlAction::DialogCommand(DialogCommand::Help),
            Self::Discard => ControlAction::DialogCommand(DialogCommand::Discard),
        }
    }
}

pub fn dialog_button_action(node: &Node) -> Option<ControlAction> {
    if node.kind == ItemKind::DialogButton {
        return Some(ControlAction::Dialog(node.dialog_role()));
    }
    node.standard_button_kind()
        .map(StandardButtonKind::dialog_action)
}

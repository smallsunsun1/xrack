use super::navigation::{TabClose, TabMove};
use super::popup::{DialogCommand, DialogRole};
use super::spin::SpinAction;
use super::swipe::SwipeSide;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAction {
    Spin(SpinAction),
    SetSwitch(bool),
    Expander(bool),
    Calendar(crate::CalendarAction),
    Select(usize),
    /// Explicit activation of the currently displayed tab, never an arrow-key move.
    ReselectTab(usize),
    ActivateRadioOption,
    MoveTab(TabMove),
    CloseTab(TabClose),
    PickTumbler {
        index: usize,
        row: crate::RowKey,
    },
    TableSelection(crate::TableSelectionAction),
    Tree(crate::TreeAction),
    Dialog(DialogRole),
    DialogCommand(DialogCommand),
    Drawer(bool),
    Popup(bool),
    SwipeDelegate(SwipeSide),
    FullSwipe {
        side: SwipeSide,
        from: SwipeSide,
    },
    DelayButton(bool),
    StackBack {
        revision: u64,
    },
    ActivateMenuItem,
    TextCommand(crate::TextCommand),
    ActivateTextLink(usize),
    /// A different link is under the pointer, or the pointer left all links.
    HoverTextLink(Option<usize>),
    ActivateAction,
    ActivateShortcut,
    AmbiguousShortcut,
    AcceptComboText,
    #[doc(hidden)]
    ValidateTextSubmission,
    SubmitSearch,
    ClearSearch,
    SortColumn(usize),
    ResizeColumn {
        column: usize,
        width: u32,
    },
    ResizeRow {
        row: usize,
        key: crate::RowKey,
        height: u32,
    },
    MoveColumn {
        from: usize,
        to: usize,
    },
    MoveRow {
        from: usize,
        to: usize,
        row: crate::RowKey,
        stamp: (u64, u64),
    },
}

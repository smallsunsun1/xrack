/// Direction of an index lookup between the source model and a displayed view.
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub enum ViewIndex {
    FromSource,
    ToSource,
}

impl ViewIndex {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "view-index-for-source" => Some(Self::FromSource),
            "source-index-for-view" => Some(Self::ToSource),
            _ => None,
        }
    }
}

/// Selection commands with signed positions from XR dialect operands.
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub enum TableSelectionMethod {
    SelectAll,
    ClearSelection,
    SelectRow,
    ToggleRow,
    SelectColumn,
    SelectCell,
    MoveCell,
    ToggleCell,
    SelectRange,
}

impl TableSelectionMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "select-all" => Self::SelectAll,
            "clear-selection" => Self::ClearSelection,
            "select-row" => Self::SelectRow,
            "toggle-row" => Self::ToggleRow,
            "select-column" => Self::SelectColumn,
            "select-cell" => Self::SelectCell,
            "set-current-cell" => Self::MoveCell,
            "toggle-cell" => Self::ToggleCell,
            "select-range" => Self::SelectRange,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum TreeCommandMethod {
    Expand,
    Collapse,
    ToggleExpanded,
    ExpandRecursively,
    CollapseRecursively,
    ExpandTo,
}

impl TreeCommandMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "expand" => Self::Expand,
            "collapse" => Self::Collapse,
            "toggle-expanded" => Self::ToggleExpanded,
            "expand-recursively" => Self::ExpandRecursively,
            "collapse-recursively" => Self::CollapseRecursively,
            "expand-to" => Self::ExpandTo,
            _ => return None,
        })
    }

    pub fn requires_depth(self) -> bool {
        self == Self::ExpandRecursively
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollBarStep {
    Increase,
    Decrease,
}

impl ScrollBarStep {
    pub fn delta(self, step: f64) -> f64 {
        match self {
            Self::Increase => step,
            Self::Decrease => -step,
        }
    }
}

/// Method names used by the XR viewport operations.
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub enum ScrollCommandMethod {
    To,
    By,
    Increase,
    Decrease,
    Index,
    Column,
    Cell,
    SourceIndex,
    SourceCell,
    BusinessKey,
    CancelFlick,
    ReturnToBounds,
}

impl ScrollCommandMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "scroll-to" => Self::To,
            "scroll-by" => Self::By,
            "increase" => Self::Increase,
            "decrease" => Self::Decrease,
            "position-view-at-index" | "position-view-at-row" => Self::Index,
            "position-view-at-column" => Self::Column,
            "position-view-at-cell" => Self::Cell,
            "position-view-at-source-index" => Self::SourceIndex,
            "position-view-at-source-cell" => Self::SourceCell,
            "position-view-at-key" => Self::BusinessKey,
            "cancel-flick" => Self::CancelFlick,
            "return-to-bounds" => Self::ReturnToBounds,
            _ => return None,
        })
    }

    pub fn bar_step(self) -> Option<ScrollBarStep> {
        match self {
            Self::Increase => Some(ScrollBarStep::Increase),
            Self::Decrease => Some(ScrollBarStep::Decrease),
            _ => None,
        }
    }

    pub fn uses_source_row(self) -> bool {
        matches!(self, Self::SourceIndex | Self::SourceCell)
    }

    pub fn uses_business_key(self) -> bool {
        matches!(self, Self::BusinessKey)
    }
}

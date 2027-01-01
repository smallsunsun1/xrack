use crate::ItemKind;

/// Commands lowered from XR focus and editor methods.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum FocusCommandMethod {
    Focus,
    Clear,
    OpenChoice,
    CloseChoice,
    SelectAll,
    SelectWord,
    ClearSelection,
    SetSelection,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    EditTableCell,
    CancelTableEdit,
    InsertText,
    ReplaceText,
    RemoveText,
    AppendText,
    ClearText,
    ToggleBold,
    ToggleItalic,
    ToggleUnderline,
    ToggleStrikethrough,
    ToggleOverline,
    ToggleMonospace,
    SetTextColor,
    ResetTextColor,
    SetTextBackground,
    ResetTextBackground,
    SetFontFamily,
    ResetFontFamily,
    SetFontSize,
    ResetFontSize,
    ToggleSuperscript,
    ToggleSubscript,
    SetParagraphAlignment,
    ResetParagraphAlignment,
    SetParagraphDirection,
    ResetParagraphDirection,
    SetHeadingLevel,
    SetParagraphSpaceBefore,
    SetParagraphSpaceAfter,
    SetFontWeight,
    ResetFontWeight,
    SetLetterSpacing,
    ResetLetterSpacing,
    SetWordSpacing,
    ResetWordSpacing,
    SetFontFeatures,
    ResetFontFeatures,
    SetFontVariations,
    ResetFontVariations,
    MergeCellRight,
    MergeCellDown,
    SplitCell,
    SetTableWidth,
    SetTableWidthPercent,
    ResetTableWidth,
    SetColumnWidth,
    SetColumnWidthPercent,
    ResetColumnWidth,
    SetCellPadding,
    ResetCellPadding,
    SetCellSpacing,
    SetTableBorderWidth,
    SetTableBorderColor,
    SetCellVerticalAlignment,
    ResetTableBorderColor,
    SetParagraphMarginLeft,
    SetParagraphMarginRight,
    SetFirstLineIndent,
    SetParagraphLineHeight,
    SetParagraphLineHeightFactor,
    ResetParagraphLineHeight,
    SetQuoteDepth,
    SetParagraphBackground,
    ResetParagraphBackground,
    InsertHorizontalRule,
    SetBulletList,
    SetNumberedList,
    SetTaskList,
    ToggleTask,
    IndentList,
    OutdentList,
    ClearList,
    SetLink,
    RemoveLink,
    InsertTableRow,
    RemoveTableRow,
    InsertTableColumn,
    RemoveTableColumn,
    ToggleTableHeader,
    RemoveTable,
    SelectNextCell,
    SelectPreviousCell,
    DuplicateSelection,
    ClearFormatting,
    InsertFormattedText,
}

impl FocusCommandMethod {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "focus" => Self::Focus,
            "clear" => Self::Clear,
            "open-popup" => Self::OpenChoice,
            "close-popup" => Self::CloseChoice,
            "select-all" => Self::SelectAll,
            "select-word" => Self::SelectWord,
            "clear-selection" => Self::ClearSelection,
            "set-selection-offsets" => Self::SetSelection,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "cut" => Self::Cut,
            "copy" => Self::Copy,
            "paste" => Self::Paste,
            "edit-cell" => Self::EditTableCell,
            "cancel-edit" => Self::CancelTableEdit,
            "insert-text" => Self::InsertText,
            "replace-text" => Self::ReplaceText,
            "remove-text" => Self::RemoveText,
            "append-text" => Self::AppendText,
            "clear-text" => Self::ClearText,
            "toggle-bold" => Self::ToggleBold,
            "toggle-italic" => Self::ToggleItalic,
            "toggle-underline" => Self::ToggleUnderline,
            "toggle-strikethrough" => Self::ToggleStrikethrough,
            "toggle-overline" => Self::ToggleOverline,
            "toggle-monospace" => Self::ToggleMonospace,
            "set-text-color" => Self::SetTextColor,
            "reset-text-color" => Self::ResetTextColor,
            "set-text-background" => Self::SetTextBackground,
            "reset-text-background" => Self::ResetTextBackground,
            "set-font-family" => Self::SetFontFamily,
            "reset-font-family" => Self::ResetFontFamily,
            "set-font-size" => Self::SetFontSize,
            "reset-font-size" => Self::ResetFontSize,
            "toggle-superscript" => Self::ToggleSuperscript,
            "toggle-subscript" => Self::ToggleSubscript,
            "set-paragraph-alignment" => Self::SetParagraphAlignment,
            "reset-paragraph-alignment" => Self::ResetParagraphAlignment,
            "set-paragraph-direction" => Self::SetParagraphDirection,
            "reset-paragraph-direction" => Self::ResetParagraphDirection,
            "set-heading-level" => Self::SetHeadingLevel,
            "set-paragraph-space-before" => Self::SetParagraphSpaceBefore,
            "set-paragraph-space-after" => Self::SetParagraphSpaceAfter,
            "set-font-weight" => Self::SetFontWeight,
            "reset-font-weight" => Self::ResetFontWeight,
            "set-letter-spacing" => Self::SetLetterSpacing,
            "reset-letter-spacing" => Self::ResetLetterSpacing,
            "set-word-spacing" => Self::SetWordSpacing,
            "reset-word-spacing" => Self::ResetWordSpacing,
            "set-font-features" => Self::SetFontFeatures,
            "reset-font-features" => Self::ResetFontFeatures,
            "set-font-variations" => Self::SetFontVariations,
            "reset-font-variations" => Self::ResetFontVariations,
            "merge-cell-right" => Self::MergeCellRight,
            "merge-cell-down" => Self::MergeCellDown,
            "split-cell" => Self::SplitCell,
            "set-table-width" => Self::SetTableWidth,
            "set-table-width-percent" => Self::SetTableWidthPercent,
            "reset-table-width" => Self::ResetTableWidth,
            "set-column-width" => Self::SetColumnWidth,
            "set-column-width-percent" => Self::SetColumnWidthPercent,
            "reset-column-width" => Self::ResetColumnWidth,
            "set-cell-padding" => Self::SetCellPadding,
            "reset-cell-padding" => Self::ResetCellPadding,
            "set-cell-spacing" => Self::SetCellSpacing,
            "set-table-border-width" => Self::SetTableBorderWidth,
            "set-table-border-color" => Self::SetTableBorderColor,
            "set-cell-vertical-alignment" => Self::SetCellVerticalAlignment,
            "reset-table-border-color" => Self::ResetTableBorderColor,
            "set-paragraph-margin-left" => Self::SetParagraphMarginLeft,
            "set-paragraph-margin-right" => Self::SetParagraphMarginRight,
            "set-first-line-indent" => Self::SetFirstLineIndent,
            "set-paragraph-line-height" => Self::SetParagraphLineHeight,
            "set-paragraph-line-height-factor" => Self::SetParagraphLineHeightFactor,
            "reset-paragraph-line-height" => Self::ResetParagraphLineHeight,
            "set-quote-depth" => Self::SetQuoteDepth,
            "set-paragraph-background" => Self::SetParagraphBackground,
            "reset-paragraph-background" => Self::ResetParagraphBackground,
            "insert-horizontal-rule" => Self::InsertHorizontalRule,
            "set-bulleted-list" => Self::SetBulletList,
            "set-numbered-list" => Self::SetNumberedList,
            "set-task-list" => Self::SetTaskList,
            "toggle-task" => Self::ToggleTask,
            "indent-list" => Self::IndentList,
            "outdent-list" => Self::OutdentList,
            "clear-list" => Self::ClearList,
            "set-link" => Self::SetLink,
            "insert-table-row" => Self::InsertTableRow,
            "remove-table-row" => Self::RemoveTableRow,
            "insert-table-column" => Self::InsertTableColumn,
            "remove-table-column" => Self::RemoveTableColumn,
            "toggle-table-header" => Self::ToggleTableHeader,
            "remove-table" => Self::RemoveTable,
            "select-next-cell" => Self::SelectNextCell,
            "select-previous-cell" => Self::SelectPreviousCell,
            "remove-link" => Self::RemoveLink,
            "duplicate-selection" => Self::DuplicateSelection,
            "clear-formatting" => Self::ClearFormatting,
            "insert-formatted-text" => Self::InsertFormattedText,
            _ => return None,
        })
    }

    pub fn uses_text_operand(self) -> bool {
        matches!(
            self,
            Self::InsertText | Self::ReplaceText | Self::AppendText
        )
    }

    pub fn edits_styled_text(self) -> bool {
        matches!(
            self,
            Self::ToggleBold
                | Self::ToggleItalic
                | Self::ToggleUnderline
                | Self::ToggleStrikethrough
                | Self::ToggleOverline
                | Self::ToggleMonospace
                | Self::SetTextColor
                | Self::ResetTextColor
                | Self::SetTextBackground
                | Self::ResetTextBackground
                | Self::SetFontFamily
                | Self::ResetFontFamily
                | Self::SetFontSize
                | Self::ResetFontSize
                | Self::ToggleSuperscript
                | Self::ToggleSubscript
                | Self::SetParagraphAlignment
                | Self::ResetParagraphAlignment
                | Self::SetParagraphDirection
                | Self::ResetParagraphDirection
                | Self::SetHeadingLevel
                | Self::SetParagraphSpaceBefore
                | Self::SetParagraphSpaceAfter
                | Self::SetFontWeight
                | Self::ResetFontWeight
                | Self::SetLetterSpacing
                | Self::ResetLetterSpacing
                | Self::SetWordSpacing
                | Self::ResetWordSpacing
                | Self::SetFontFeatures
                | Self::ResetFontFeatures
                | Self::SetFontVariations
                | Self::ResetFontVariations
                | Self::MergeCellRight
                | Self::MergeCellDown
                | Self::SplitCell
                | Self::SetTableWidth
                | Self::SetTableWidthPercent
                | Self::ResetTableWidth
                | Self::SetColumnWidth
                | Self::SetColumnWidthPercent
                | Self::ResetColumnWidth
                | Self::SetCellPadding
                | Self::ResetCellPadding
                | Self::SetCellSpacing
                | Self::SetTableBorderWidth
                | Self::SetTableBorderColor
                | Self::SetCellVerticalAlignment
                | Self::ResetTableBorderColor
                | Self::SetParagraphMarginLeft
                | Self::SetParagraphMarginRight
                | Self::SetFirstLineIndent
                | Self::SetParagraphLineHeight
                | Self::SetParagraphLineHeightFactor
                | Self::ResetParagraphLineHeight
                | Self::SetQuoteDepth
                | Self::SetParagraphBackground
                | Self::ResetParagraphBackground
                | Self::InsertHorizontalRule
                | Self::SetBulletList
                | Self::SetNumberedList
                | Self::SetTaskList
                | Self::ToggleTask
                | Self::IndentList
                | Self::OutdentList
                | Self::ClearList
                | Self::SetLink
                | Self::InsertTableRow
                | Self::RemoveTableRow
                | Self::InsertTableColumn
                | Self::RemoveTableColumn
                | Self::ToggleTableHeader
                | Self::RemoveTable
                | Self::SelectNextCell
                | Self::SelectPreviousCell
                | Self::RemoveLink
                | Self::DuplicateSelection
                | Self::ClearFormatting
                | Self::InsertFormattedText
        )
    }

    pub fn edits_text(self) -> bool {
        self.uses_text_operand() || matches!(self, Self::RemoveText | Self::ClearText)
    }
}

#[doc(hidden)]
pub fn is_focus_handler(name: &str) -> bool {
    FocusHandler::ALL
        .iter()
        .any(|handler| handler.name() == name)
}

#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub enum FocusHandler {
    Gained,
    Lost,
    Changed,
    Within,
}

impl FocusHandler {
    pub const ALL: [Self; 4] = [Self::Gained, Self::Lost, Self::Changed, Self::Within];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gained => "focus-gained",
            Self::Lost => "focus-lost",
            Self::Changed => "focus-changed-event",
            Self::Within => "focus-within-changed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPhase {
    CapturePressed,
    CaptureReleased,
    Pressed,
    Released,
}

impl KeyPhase {
    #[doc(hidden)]
    pub const ALL: [Self; 4] = [
        Self::CapturePressed,
        Self::CaptureReleased,
        Self::Pressed,
        Self::Released,
    ];

    #[doc(hidden)]
    pub const fn handler(self) -> &'static str {
        match self {
            Self::CapturePressed => "capture-key-pressed",
            Self::CaptureReleased => "capture-key-released",
            Self::Pressed => "key-pressed",
            Self::Released => "key-released",
        }
    }

    #[doc(hidden)]
    pub const fn mask(self) -> u8 {
        1 << self as u8
    }
}

pub fn is_drag_area(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::DragArea | ItemKind::DropArea)
}

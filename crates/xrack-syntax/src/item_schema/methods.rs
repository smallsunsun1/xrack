//! Operations shared by the compiler and tooling. Item declarations select
//! capabilities and attach item-specific commands.
use crate::builtins::{self, BuiltinSignature};
use crate::item_schema::{Capability, Declaration};
macro_rules! method {
    ($name:literal, [$($argument:literal),* $(,)?], $result:expr, $docs:literal $(,)?) => {
        BuiltinSignature {
            name:$name, parameters:&[$($argument),*], result:$result, documentation:$docs,
        }
    };
}

pub(crate) const FOCUSABLE: &[BuiltinSignature] = &[
    method!(
        "focus",
        [],
        None,
        "Requests keyboard focus. RadioGroup targets its selected available option, or its first available option."
    ),
    method!(
        "clear-focus",
        [],
        None,
        "Clears keyboard focus held by the receiver. On a RadioGroup, clears focus held by any of its options."
    ),
];

pub(crate) const CLICKABLE: &[BuiltinSignature] = &[
    method!(
        "click",
        [],
        None,
        "Synchronously presses, releases, and activates a mounted, enabled button."
    ),
    method!(
        "animate-click",
        [],
        None,
        "Presses the button and schedules activation after 100 ms. Calling again restarts the release timer."
    ),
    method!(
        "toggle",
        [],
        None,
        "Changes checked state without activating the command. A repeated button uses the state of its current model row."
    ),
];

pub(crate) const COMBO_POPUP: &[BuiltinSignature] = &[
    method!(
        "open-popup",
        [],
        None,
        "Requests the window to open this ComboBox popup and focus the control."
    ),
    method!(
        "close-popup",
        [],
        None,
        "Requests the window to dismiss this ComboBox popup."
    ),
];

pub(crate) const TEXT_EDITING: &[BuiltinSignature] = &[
    method!(
        "select-all",
        [],
        None,
        "Selects all text in the focused editor."
    ),
    method!(
        "select-word",
        [],
        None,
        "Selects the Unicode word segment at the caret. Password fields select the entire value."
    ),
    method!(
        "clear-selection",
        [],
        None,
        "Collapses the selection at the caret."
    ),
    method!(
        "set-selection-offsets",
        ["anchor: int", "focus: int"],
        None,
        "Sets the anchor and caret in UTF-8 bytes, clamped to grapheme boundaries."
    ),
    method!(
        "copy",
        [],
        None,
        "Copies selected text to the clipboard. Password fields do not copy text."
    ),
    method!("undo", [], None, "Undoes the last committed text edit."),
    method!("redo", [], None, "Restores the last undone text edit."),
    method!(
        "cut",
        [],
        None,
        "Copies the selection to the clipboard and removes it from a writable field."
    ),
    method!(
        "paste",
        [],
        None,
        "Inserts clipboard text, replacing any selection."
    ),
    method!(
        "insert-text",
        ["offset: int", "text: string"],
        None,
        "Queues an undoable insertion at a UTF-8 byte offset."
    ),
    method!(
        "replace-text",
        ["start: int", "end: int", "text: string"],
        None,
        "Queues an undoable replacement between two UTF-8 byte offsets."
    ),
    method!(
        "remove-text",
        ["start: int", "end: int"],
        None,
        "Queues an undoable removal between two UTF-8 byte offsets."
    ),
    method!(
        "append-text",
        ["text: string"],
        None,
        "Queues an undoable insertion at the end of the editor's current text."
    ),
    method!(
        "clear-text",
        [],
        None,
        "Queues an undoable removal of all text."
    ),
];

pub(crate) const RICH_TEXT_EDITING: &[BuiltinSignature] = &[
    method!(
        "toggle-bold",
        [],
        None,
        "Toggle bold on the selection or for future input. Requires a two-way styled-content binding."
    ),
    method!(
        "toggle-italic",
        [],
        None,
        "Toggle italic on the selection or for future input. Requires a two-way styled-content binding."
    ),
    method!(
        "toggle-underline",
        [],
        None,
        "Toggle underline on the selection or for future input. Requires a two-way styled-content binding."
    ),
    method!(
        "toggle-overline",
        [],
        None,
        "Toggle an overline on the selection or for subsequent typing. Requires two-way styled-content."
    ),
    method!(
        "toggle-strikethrough",
        [],
        None,
        "Toggle strikethrough on the selection or for future input. Requires a two-way styled-content binding."
    ),
    method!(
        "toggle-monospace",
        [],
        None,
        "Toggle monospace on the selection or for future input. Requires a two-way styled-content binding."
    ),
    method!(
        "set-text-color",
        ["color: color"],
        None,
        "Set the selection or typing foreground. Requires a two-way styled-content binding."
    ),
    method!(
        "reset-text-color",
        [],
        None,
        "Restore the inherited foreground without changing other marks. Requires two-way styled-content."
    ),
    method!(
        "set-text-background",
        ["color: color"],
        None,
        "Highlight the selection or future input. Requires a two-way styled-content binding."
    ),
    method!(
        "reset-text-background",
        [],
        None,
        "Remove inline highlighting without changing the foreground, marks or links. Requires two-way styled-content."
    ),
    method!(
        "set-font-family",
        ["family: string"],
        None,
        "Apply one local font family to the selection or future input. Requires two-way styled-content."
    ),
    method!(
        "reset-font-family",
        [],
        None,
        "Restore the inherited family and keep the other marks."
    ),
    method!(
        "set-font-size",
        ["size: length"],
        None,
        "Apply a font size from 1px to 512px before system scaling. Requires two-way styled-content."
    ),
    method!(
        "reset-font-size",
        [],
        None,
        "Restore the editor's font size without changing the other marks."
    ),
    method!(
        "toggle-superscript",
        [],
        None,
        "Raise the selection or future input, replacing subscript. Toggle again to restore the normal baseline."
    ),
    method!(
        "toggle-subscript",
        [],
        None,
        "Lower the selection or future input, replacing superscript. Toggle again to restore the normal baseline."
    ),
    method!(
        "set-paragraph-direction",
        ["direction: LayoutDirection"],
        None,
        "Set the Unicode base direction on each selected paragraph, including the list marker side."
    ),
    method!(
        "reset-paragraph-direction",
        [],
        None,
        "Restore automatic direction detection for each selected paragraph."
    ),
    method!(
        "set-paragraph-alignment",
        ["alignment: TextHorizontalAlignment"],
        None,
        "Align all selected paragraphs, or just the paragraph at the caret."
    ),
    method!(
        "reset-paragraph-alignment",
        [],
        None,
        "Restore the control's horizontal alignment on the selected paragraphs."
    ),
    method!(
        "set-paragraph-space-before",
        ["space: length"],
        None,
        "Set 0px through 512px of space before each selected paragraph. Adjacent margins use the larger value."
    ),
    method!(
        "set-paragraph-space-after",
        ["space: length"],
        None,
        "Set 0px through 512px of space after each selected paragraph. Wrapped lines keep their natural height."
    ),
    method!(
        "set-paragraph-margin-left",
        ["space: length"],
        None,
        "Set the physical left margin on selected paragraphs, from 0px to 512px."
    ),
    method!(
        "set-paragraph-margin-right",
        ["space: length"],
        None,
        "Set the physical right margin on selected paragraphs, from 0px to 512px."
    ),
    method!(
        "set-first-line-indent",
        ["distance: length"],
        None,
        "Indent the first visual line on the leading side. A negative value uses space in its margin."
    ),
    method!(
        "set-paragraph-line-height",
        ["height: length"],
        None,
        "Set a fixed line height in logical pixels. Inline pictures still fit."
    ),
    method!(
        "set-paragraph-line-height-factor",
        ["factor: float"],
        None,
        "Scale natural line height by a factor from 0.1 to 10."
    ),
    method!(
        "reset-paragraph-line-height",
        [],
        None,
        "Restore the natural line height derived from the fonts and images."
    ),
    method!(
        "set-quote-depth",
        ["depth: int"],
        None,
        "Set the quotation depth from 0 to 8 on selected paragraphs. Zero clears quotation formatting."
    ),
    method!(
        "set-paragraph-background",
        ["color: color"],
        None,
        "Set the background of each selected paragraph, including wrapped lines."
    ),
    method!(
        "reset-paragraph-background",
        [],
        None,
        "Remove the paragraph background without changing inline highlights."
    ),
    method!(
        "insert-horizontal-rule",
        [],
        None,
        "Insert an editable thematic break and continue on a new line."
    ),
    method!(
        "merge-cell-right",
        [],
        None,
        "Join the active cell to its right neighbor with an equal row span. Keep both contents in reading order."
    ),
    method!(
        "merge-cell-down",
        [],
        None,
        "Join the active cell to its lower neighbor with an equal column span. Keep both contents in reading order."
    ),
    method!(
        "split-cell",
        [],
        None,
        "Restore individual cells, keeping the merged content in the upper left cell."
    ),
    method!(
        "set-table-width",
        ["width: length"],
        None,
        "Set the preferred table width in logical pixels."
    ),
    method!(
        "set-table-width-percent",
        ["width: float"],
        None,
        "Set the preferred width as a percentage of the text viewport, up to 100."
    ),
    method!(
        "reset-table-width",
        [],
        None,
        "Restore intrinsic table sizing."
    ),
    method!(
        "set-column-width",
        ["width: length"],
        None,
        "Set the preferred width of the active column, in logical pixels."
    ),
    method!(
        "set-column-width-percent",
        ["width: float"],
        None,
        "Set the preferred width of the active column as a percentage of the table."
    ),
    method!(
        "reset-column-width",
        [],
        None,
        "Restore intrinsic sizing on the active column."
    ),
    method!(
        "set-cell-padding",
        ["padding: length"],
        None,
        "Set default padding on all cells in this table. Local padding takes precedence."
    ),
    method!(
        "reset-cell-padding",
        [],
        None,
        "Use font-relative default cell padding."
    ),
    method!(
        "set-cell-vertical-alignment",
        ["alignment: TextVerticalAlignment"],
        None,
        "Align the contents of the current cell to the top, center or bottom."
    ),
    method!(
        "set-cell-spacing",
        ["spacing: length"],
        None,
        "Set the distance between adjacent cells in this table."
    ),
    method!(
        "set-table-border-width",
        ["width: length"],
        None,
        "Set the grid border thickness. Use zero for a borderless table."
    ),
    method!(
        "set-table-border-color",
        ["color: color"],
        None,
        "Set the border color of this table."
    ),
    method!(
        "reset-table-border-color",
        [],
        None,
        "Use the text control tint for table borders."
    ),
    method!(
        "set-font-weight",
        ["weight: int"],
        None,
        "Set the numeric face weight from 1 through 1000."
    ),
    method!(
        "reset-font-weight",
        [],
        None,
        "Restore inherited weight on the selection or on subsequent text."
    ),
    method!(
        "set-letter-spacing",
        ["spacing: length"],
        None,
        "Add logical spacing after each shaped cluster, including during composition."
    ),
    method!(
        "reset-letter-spacing",
        [],
        None,
        "Restore automatic letter spacing."
    ),
    method!(
        "set-word-spacing",
        ["spacing: length"],
        None,
        "Adjust the advance of spaces in the selected text."
    ),
    method!(
        "reset-word-spacing",
        [],
        None,
        "Restore the natural width of spaces."
    ),
    method!(
        "set-font-features",
        ["features: string"],
        None,
        "Apply OpenType features such as liga=0, tnum=1. Invalid input leaves the selection unchanged."
    ),
    method!(
        "reset-font-features",
        [],
        None,
        "Remove explicit OpenType features."
    ),
    method!(
        "set-font-variations",
        ["axes: string"],
        None,
        "Apply variable font coordinates such as wght=620, wdth=95 in design units."
    ),
    method!(
        "reset-font-variations",
        [],
        None,
        "Restore the default variation coordinates of the chosen face."
    ),
    method!(
        "insert-table-row",
        [],
        None,
        "Add a row below the current cell and select the new cell in that column."
    ),
    method!(
        "remove-table-row",
        [],
        None,
        "Remove the current row. Removing the final row removes the table."
    ),
    method!(
        "insert-table-column",
        [],
        None,
        "Add a column to the right of the current cell and select the new cell."
    ),
    method!(
        "remove-table-column",
        [],
        None,
        "Remove the current column. Removing the final column removes the table."
    ),
    method!(
        "toggle-table-header",
        [],
        None,
        "Toggle header formatting and semantics on the current row."
    ),
    method!(
        "remove-table",
        [],
        None,
        "Remove the table containing the caret as one undoable edit."
    ),
    method!(
        "select-previous-cell",
        [],
        None,
        "Select the previous cell in row order, staying within the table."
    ),
    method!(
        "select-next-cell",
        [],
        None,
        "Select the next cell in row order, staying within the table."
    ),
    method!(
        "set-link",
        ["destination: string"],
        None,
        "Link the selection or the word at the caret to an HTTP, HTTPS, mailto or fragment destination. Requires two-way styled-content."
    ),
    method!(
        "remove-link",
        [],
        None,
        "Remove links from the selected text or the word at the caret, keeping the other marks."
    ),
    method!(
        "duplicate-selection",
        [],
        None,
        "Insert an exact formatted copy after the current selection and select the copy. An empty selection is unchanged."
    ),
    method!(
        "set-bulleted-list",
        [],
        None,
        "Apply bullets to the selected paragraphs."
    ),
    method!(
        "set-numbered-list",
        ["start: int"],
        None,
        "Number the selected paragraphs, starting at the supplied non-negative integer."
    ),
    method!(
        "set-task-list",
        [],
        None,
        "Start a list of unchecked tasks."
    ),
    method!(
        "toggle-task",
        [],
        None,
        "Toggle completion for selected tasks and leave other paragraphs alone."
    ),
    method!(
        "indent-list",
        [],
        None,
        "Increase the nesting of selected list items by one level."
    ),
    method!(
        "outdent-list",
        [],
        None,
        "Reduce nesting or remove a first-level marker."
    ),
    method!(
        "clear-list",
        [],
        None,
        "Remove the list structure without deleting item text."
    ),
    method!(
        "set-heading-level",
        ["level: int"],
        None,
        "Set heading level 1 through 6, or use 0 to restore body text and preserve inline styles."
    ),
    method!(
        "clear-formatting",
        [],
        None,
        "Clear inline marks, colors, font and baseline overrides while preserving links. Requires two-way styled-content."
    ),
    method!(
        "insert-formatted-text",
        ["fragment: styled-text"],
        None,
        "Replace the selection or insert at the caret in one undoable edit. Requires two-way styled-content."
    ),
];

pub(crate) const CLOCK: &[BuiltinSignature] = &[
    method!("start", [], None, "Starts the clock if it is stopped."),
    method!("stop", [], None, "Stops the clock."),
    method!(
        "restart",
        [],
        None,
        "Restarts the clock from its initial state."
    ),
];

pub(crate) const WINDOW: &[BuiltinSignature] = &[
    method!(
        "scroll-to-top",
        [],
        None,
        "Returns the main vertical viewport of the active page or dialog to the top after layout. Other pages keep their positions."
    ),
    method!(
        "minimize",
        [],
        None,
        "Asks the window manager to minimize this window."
    ),
    method!(
        "maximize",
        [],
        None,
        "Asks the window manager to maximize this window."
    ),
    method!(
        "restore",
        [],
        None,
        "Restores this window to its normal presentation."
    ),
    method!(
        "toggle-maximized",
        [],
        None,
        "Toggles maximization of this window."
    ),
    method!(
        "toggle-full-screen",
        [],
        None,
        "Toggles full-screen presentation."
    ),
    method!(
        "set-full-screen",
        ["enabled: bool"],
        None,
        "Requests or exits full-screen presentation."
    ),
    method!(
        "close",
        [],
        None,
        "Requests that the host close the current window."
    ),
];

pub(crate) const GAME_ACTIONS: &[BuiltinSignature] = &[
    method!(
        "action-pressed",
        ["action: string"],
        Some("bool"),
        "Returns true while any key mapped to the game action is held."
    ),
    method!(
        "action-press-count",
        ["action: string"],
        Some("int"),
        "Counts transitions to pressed, including short taps between simulation ticks."
    ),
    method!(
        "action-release-count",
        ["action: string"],
        Some("int"),
        "Counts transitions to released, including release on losing game input focus."
    ),
    method!(
        "action-axis",
        ["negative: string", "positive: string"],
        Some("int"),
        "Returns −1, 0, or 1 from the two actions. Opposite inputs cancel out."
    ),
];

pub(crate) const SCROLL_BAR: &[BuiltinSignature] = &[
    method!(
        "increase",
        [],
        None,
        "Moves toward the logical end by one configured step."
    ),
    method!(
        "decrease",
        [],
        None,
        "Moves toward the logical start by one configured step."
    ),
];

pub(crate) const INDEXED_VIEW: &[BuiltinSignature] = &[
    method!("view-index-for-source", ["source: int"], Some("int"), ""),
    method!("source-index-for-view", ["index: int"], Some("int"), ""),
    method!("select-source-index", ["source: int"], None, ""),
    method!(
        "position-view-at-index",
        ["index: int", "alignment: ScrollAlignment"],
        None,
        ""
    ),
    method!(
        "position-view-at-source-index",
        ["source: int", "alignment: ScrollAlignment"],
        None,
        ""
    ),
];

pub(crate) const ROW_SELECTION: &[BuiltinSignature] = &[
    method!(
        "is-row-selected",
        ["row: int"],
        Some("bool"),
        "Tests selection at a displayed row index, including rows outside the viewport."
    ),
    method!(
        "select-row",
        ["row: int"],
        None,
        "Replaces the selection with the record at this displayed index and moves the cursor."
    ),
    method!(
        "toggle-row",
        ["row: int"],
        None,
        "Toggles the record at this displayed index when multi-select is enabled."
    ),
    method!(
        "select-all",
        [],
        None,
        "Selects the current filtered projection when multi-select is enabled."
    ),
    method!(
        "clear-selection",
        [],
        None,
        "Clears the multi-selection and preserves the cursor."
    ),
];

pub(crate) const KEYED_VIEW: &[BuiltinSignature] = &[
    method!(
        "view-index-for-key",
        ["key: int"],
        Some("int"),
        "Returns the displayed index for a unique row key, or -1 if it is hidden or unavailable. Requires row-key-field."
    ),
    method!(
        "select-key",
        ["key: int"],
        None,
        "Selects a visible record by business key. Requires row-key-field."
    ),
    method!(
        "position-view-at-key",
        ["key: int", "alignment: ScrollAlignment"],
        None,
        "Positions a visible record by business key in the current model. Requires row-key-field."
    ),
];

pub(crate) const BATCH_SELECTION: &[BuiltinSignature] = &[method!(
    "select-keys",
    ["keys: [int]"],
    None,
    "Atomically replaces the multi-selection by model key, including hidden rows, and preserves the current item. Lists, grids, and tables require row-key-field. Tables require row selection."
)];

pub(crate) const TREE_SELECTION: &[BuiltinSignature] = &[
    method!(
        "is-key-selected",
        ["key: int"],
        Some("bool"),
        "Checks whether the record with this key is selected, including retained selections in collapsed or filtered branches."
    ),
    method!(
        "select-key",
        ["key: int"],
        None,
        "Selects the displayed node with this key and replaces any existing multi-selection."
    ),
];

pub(crate) const TABLE: &[BuiltinSignature] = &[
    method!("select-cell", ["row: int", "column: int"], None, ""),
    method!("set-current-cell", ["row: int", "column: int"], None, ""),
    method!("toggle-cell", ["row: int", "column: int"], None, ""),
    method!("edit-cell", ["row: int", "column: int"], None, ""),
    method!("select-row", ["row: int"], None, ""),
    method!("select-column", ["column: int"], None, ""),
    method!(
        "select-range",
        [
            "first-row: int",
            "first-column: int",
            "last-row: int",
            "last-column: int"
        ],
        None,
        ""
    ),
    method!("select-all", [], None, ""),
    method!("clear-selection", [], None, ""),
    method!("clear-sort", [], None, ""),
    method!("cancel-edit", [], None, ""),
    method!("undo", [], None, ""),
    method!("redo", [], None, ""),
    method!("sort-by", ["column: int", "descending: bool"], None, ""),
    method!(
        "select-source-cell",
        ["source: int", "column: int"],
        None,
        ""
    ),
    method!(
        "position-view-at-row",
        ["row: int", "alignment: ScrollAlignment"],
        None,
        ""
    ),
    method!(
        "position-view-at-column",
        ["column: int", "alignment: ScrollAlignment"],
        None,
        ""
    ),
    method!(
        "position-view-at-cell",
        [
            "row: int",
            "column: int",
            "horizontal: ScrollAlignment",
            "vertical: ScrollAlignment"
        ],
        None,
        ""
    ),
    method!(
        "position-view-at-source-cell",
        [
            "source: int",
            "column: int",
            "horizontal: ScrollAlignment",
            "vertical: ScrollAlignment"
        ],
        None,
        ""
    ),
    method!("move-column", ["from: int", "to: int"], None, ""),
    method!("move-row", ["from: int", "to: int"], None, ""),
    method!("set-row-height", ["row: int", "height: length"], None, ""),
];

pub(crate) const MEDIA: &[BuiltinSignature] = &[
    method!(
        "go-live",
        [],
        None,
        "Jumps to the current HLS live edge and starts playback."
    ),
    method!(
        "stop",
        [],
        None,
        "Stops playback and rewinds seekable media."
    ),
    method!(
        "play",
        [],
        None,
        "Starts or resumes playback. After the end, starts again from the beginning."
    ),
    method!(
        "pause",
        [],
        None,
        "Pauses audio and video at the current playback position."
    ),
    method!(
        "seek",
        ["position: float"],
        None,
        "Seeks to a position in seconds and preserves whether playback was paused."
    ),
];

pub(crate) const SOUND: &[BuiltinSignature] = &[
    method!(
        "play",
        [],
        None,
        "Plays the WAV from the start for the configured number of loops, starting when preload is ready."
    ),
    method!(
        "stop",
        [],
        None,
        "Stops the current playback or cancels a play requested during preload."
    ),
];

pub(crate) const BUTTON_GROUP: &[BuiltinSignature] =
    &[method!("set-check-state", ["state: CheckState"], None, "")];

pub(crate) const FLICKABLE: &[BuiltinSignature] = &[
    method!("cancel-flick", [], None, ""),
    method!("return-to-bounds", [], None, ""),
];

pub(crate) const SPLIT_VIEW: &[BuiltinSignature] = &[
    method!("save-state", [], Some("string"), ""),
    method!("restore-state", ["state: string"], None, ""),
];

pub(crate) const STACK_VIEW: &[BuiltinSignature] = &[
    method!(
        "push",
        ["page: string", "argument: string = \"\""],
        None,
        "Opens a named StackPage with an optional argument, such as an order ID."
    ),
    method!(
        "pop",
        [],
        None,
        "Returns to the previous page if one is available."
    ),
    method!(
        "replace",
        ["page: string", "argument: string = \"\""],
        None,
        "Replaces the current entry, including when only its argument changes."
    ),
    method!(
        "pop-to",
        ["page: string", "argument: string (optional)"],
        None,
        "Returns to the nearest matching page, or to the exact entry when an argument is supplied."
    ),
    method!(
        "reset",
        ["page: string", "argument: string = \"\""],
        None,
        "Makes the named page and optional argument the only entry in the stack."
    ),
    method!(
        "push-pages",
        ["path: [string]", "arguments: [string] (optional)"],
        None,
        "Appends a nonempty path in one navigation. If supplied, arguments must have one string per page."
    ),
    method!(
        "reset-to",
        ["path: [string]", "arguments: [string] (optional)"],
        None,
        "Restores route-path and an optional matching route-arguments snapshot, from root to top."
    ),
];

pub(crate) const STANDARD_TABLE_VIEW: &[BuiltinSignature] = &[method!(
    "column-index-for-field",
    ["field: string"],
    Some("int"),
    ""
)];

pub(crate) const SWIPE_GESTURE_HANDLER: &[BuiltinSignature] = &[method!("cancel", [], None, "")];

pub(crate) const TREE_VIEW: &[BuiltinSignature] = &[
    method!("is-expanded", ["key: int"], Some("bool"), ""),
    method!("depth", ["key: int"], Some("int"), ""),
    method!("row-for-key", ["key: int"], Some("int"), ""),
    method!("expand", ["key: int"], None, ""),
    method!("collapse", ["key: int"], None, ""),
    method!("toggle-expanded", ["key: int"], None, ""),
    method!("expand-to", ["key: int"], None, ""),
    method!(
        "expand-recursively",
        ["key: int = -1", "depth: int = -1"],
        None,
        ""
    ),
    method!("collapse-recursively", ["key: int = -1"], None, ""),
];

pub(crate) const SECONDARY_WINDOW: &[BuiltinSignature] = &[
    method!("show", [], None, "Requests the secondary window to show."),
    method!("hide", [], None, "Requests the secondary window to hide."),
    method!("close", [], None, "Requests the secondary window to close."),
];

pub(crate) const POPUP_WINDOW: &[BuiltinSignature] = &[
    method!("show", [], None, "Requests the popup to show."),
    method!("close", [], None, "Requests the popup to close."),
];

pub(crate) const FILE_DIALOG: &[BuiltinSignature] =
    &[method!("open", [], None, "Opens the native dialog.")];

impl Capability {
    pub fn methods(self) -> &'static [BuiltinSignature] {
        match self {
            Self::Focusable | Self::ForwardFocus => FOCUSABLE,
            Self::Clickable => CLICKABLE,
            Self::ComboPopup => COMBO_POPUP,
            Self::TextEditing => TEXT_EDITING,
            Self::RichTextEditing => RICH_TEXT_EDITING,
            Self::SelectableText => &TEXT_EDITING[..5],
            Self::Clock => CLOCK,
            Self::Window => WINDOW,
            Self::GameActions => GAME_ACTIONS,
            Self::Navigation => &[builtins::MOVE_NAVIGATION_ITEM],
            Self::ScrollBar => SCROLL_BAR,
            Self::Viewport => builtins::VIEWPORT_MOVE_METHODS,
            Self::ContentViewport => &[builtins::POSITION_CHILD_METHOD],
            Self::IndexedView => INDEXED_VIEW,
            Self::RowSelection => ROW_SELECTION,
            Self::KeyedView => KEYED_VIEW,
            Self::BatchSelection => BATCH_SELECTION,
            Self::TreeSelection => TREE_SELECTION,
            Self::Table => TABLE,
            Self::Media => MEDIA,
            Self::Sound => SOUND,
            Self::Dynamic => builtins::DYNAMIC_CONTAINER_METHODS,
            Self::SceneRepeater => builtins::SCENE_REPEATER_METHODS,
            Self::SceneLoader => builtins::SCENE_LOADER_METHODS,
            Self::Spatial => &[],
            Self::Camera => &[],
            Self::Camera2D => builtins::CAMERA_2D_METHODS,
            Self::SceneView => &[
                builtins::SCENE_TOUCH_METHOD,
                builtins::SCENE_HIT_TOUCH_METHOD,
            ],
            Self::WheelChoice => &[],
        }
    }
}

impl Declaration {
    /// Includes typed spatial queries without duplicating their signatures.
    pub fn for_each_method(
        &self,
        mut add: impl FnMut(&'static BuiltinSignature, Option<Capability>),
    ) {
        for method in self.methods {
            add(method, None);
        }
        for &cap in self.capabilities {
            for method in cap.methods() {
                add(method, Some(cap));
            }
            match cap {
                Capability::TextEditing | Capability::SelectableText => {
                    for method in crate::text_query::METHODS {
                        add(&method.signature, Some(cap));
                    }
                    if self.property("hovered-link").is_some() {
                        add(&crate::text_query::LINK_AT.signature, Some(cap));
                    }
                }
                Capability::SceneView => {
                    for method in builtins::SCENE_VIEW_METHODS {
                        add(&method.signature, Some(cap));
                    }
                }
                Capability::Camera | Capability::Spatial => {
                    let methods = if cap == Capability::Camera {
                        builtins::CAMERA_VIEWPORT_METHODS
                    } else {
                        builtins::SCENE_NODE_POSE_METHODS
                    };
                    for method in methods {
                        add(&method.signature, Some(cap));
                    }
                }
                _ => {}
            }
        }
    }
}

pub fn methods_for(kind: &str, groups: &[Capability]) -> &'static [BuiltinSignature] {
    let Some(kind) = builtins::ItemKind::from_name(kind) else {
        return &[];
    };
    groups
        .iter()
        .find(|&&cap| kind.declaration().has(cap))
        .map_or(&[], |cap| cap.methods())
}

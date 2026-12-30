use super::game_actions::GameActions;
use crate::{Component, InputRoute, KeyEvent, Node, Property, RecordList, RoutedEvent, VecModel};
use std::{
    cell::{Cell, OnceCell, RefCell},
    fmt,
    ops::Range,
    rc::{Rc, Weak},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use web_time::Instant;

/// Identity of a focus target in one component instance.
#[derive(Clone, Default)]
pub struct FocusHandle(Rc<FocusSignals>);

/// Instance identity that can travel through the native event queue.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusTargetId(u64);

/// The identity of a focus target without keeping its component state alive.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct FocusTarget(Weak<FocusSignals>);

impl PartialEq for FocusTarget {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for FocusTarget {}

impl FocusTarget {
    pub(crate) fn identity(&self) -> Option<FocusTargetId> {
        self.resolve().map(|handle| handle.identity())
    }

    pub fn resolve(&self) -> Option<FocusHandle> {
        self.0.upgrade().map(FocusHandle)
    }

    pub fn matches_handle(&self, handle: &FocusHandle) -> bool {
        self.0.as_ptr() == Rc::as_ptr(&handle.0)
    }
}

/// Reactive press state for one observed push button.
#[derive(Clone, Default)]
#[doc(hidden)]
pub struct ButtonPressHandle(Rc<ButtonPressState>);

#[derive(Default)]
struct ButtonPressState {
    pressed: Property<bool>,
    physical: Cell<bool>,
    synthetic: Cell<bool>,
    clicking: Cell<bool>,
    animation: Option<Box<Cell<Option<Instant>>>>,
}

struct ButtonClick<'a>(&'a ButtonPressState);

impl ButtonClick<'_> {
    fn release(&self) {
        self.0.synthetic.set(false);
        self.0.pressed.set_if_changed(self.0.physical.get());
    }
}

impl Drop for ButtonClick<'_> {
    fn drop(&mut self) {
        if self
            .0
            .animation
            .as_ref()
            .is_none_or(|deadline| deadline.get().is_none())
        {
            self.release();
        }
        self.0.clicking.set(false);
    }
}

impl fmt::Debug for ButtonPressHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ButtonPressHandle").finish_non_exhaustive()
    }
}

impl PartialEq for ButtonPressHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl ButtonPressHandle {
    pub fn animated() -> Self {
        Self(Rc::new(ButtonPressState {
            animation: Some(Box::default()),
            ..ButtonPressState::default()
        }))
    }

    pub fn pressed(&self) -> bool {
        self.0.pressed.get(|| false)
    }

    pub fn publish(&self, pressed: bool) {
        self.0.physical.set(pressed);
        self.0
            .pressed
            .set_if_changed(pressed || self.0.synthetic.get());
    }

    pub fn is_synthetic_pressed(&self) -> bool {
        self.0.synthetic.get()
    }

    pub fn supports_animation(&self) -> bool {
        self.0.animation.is_some()
    }

    fn deadline(&self) -> Option<Instant> {
        self.0.animation.as_ref()?.get()
    }

    pub fn cancel_animation(&self) -> bool {
        if self
            .0
            .animation
            .as_ref()
            .and_then(|deadline| deadline.take())
            .is_none()
        {
            return false;
        }
        self.0.synthetic.set(false);
        self.0.pressed.set_if_changed(self.0.physical.get());
        true
    }

    /// Activate a mounted button using the component's ordinary input route.
    pub fn try_click<E>(
        &self,
        render: impl FnMut() -> Rc<Node>,
        route: impl FnMut(&Node, &[usize], InputRoute<'_>) -> Result<bool, E>,
    ) -> Result<(), E> {
        self.try_click_with_delay(render, route, None)
    }

    /// Press now and let the window scheduler deliver the release.
    pub fn try_animate_click<E>(
        &self,
        render: impl FnMut() -> Rc<Node>,
        route: impl FnMut(&Node, &[usize], InputRoute<'_>) -> Result<bool, E>,
    ) -> Result<(), E> {
        let Some(deadline) = self.0.animation.as_deref() else {
            return Ok(());
        };
        self.try_click_with_delay(render, route, Some(deadline))
    }

    fn try_click_with_delay<E>(
        &self,
        mut render: impl FnMut() -> Rc<Node>,
        mut route: impl FnMut(&Node, &[usize], InputRoute<'_>) -> Result<bool, E>,
        deadline: Option<&Cell<Option<Instant>>>,
    ) -> Result<(), E> {
        if self.0.clicking.get() || self.0.physical.get() {
            return Ok(());
        }
        let next_deadline = || Some(Instant::now() + Duration::from_millis(100));
        if self.deadline().is_some() {
            if let Some(deadline) = deadline {
                let scene = render();
                if self
                    .path_in(&scene)
                    .is_some_and(|path| self.is_available(&scene, &path))
                {
                    deadline.set(next_deadline());
                }
            }
            return Ok(());
        }
        // Retain the guard through clicked(), even after the press has been released.
        self.0.clicking.set(true);
        let click = ButtonClick(&self.0);
        let scene = render();
        let Some(path) = self.path_in(&scene) else {
            return Ok(());
        };
        let Some(node) = scene.interactive_at_path(&path) else {
            return Ok(());
        };
        self.0.synthetic.set(true);
        self.0.pressed.set_if_changed(true);
        if node.boolean("focus-on-click", true)
            && let Some(handle) = node.focus_handle()
        {
            handle.request(FocusAction::Focus);
        }
        let mut send = |scene: &Node, event| {
            if !scene
                .at_path(&path)
                .is_some_and(|node| node.button_press_handle().as_ref() == Some(self))
            {
                return Ok(false);
            }
            RoutedEvent::Dispatch(event)
                .with_input(scene, &path, |input| route(scene, &path, input))
                .unwrap_or(Ok(false))
        };
        send(&scene, "pressed")?;
        if let Some(deadline) = deadline {
            let scene = render();
            if self.is_available(&scene, &path) {
                deadline.set(next_deadline());
            } else {
                click.release();
                send(&scene, "canceled")?;
            }
            return Ok(());
        }
        click.release();
        let scene = render();
        if !self.is_available(&scene, &path) {
            send(&scene, "canceled")?;
        } else {
            send(&scene, "released")?;
            send(&render(), "clicked")?;
        }
        Ok(())
    }

    fn is_available(&self, scene: &Node, path: &[usize]) -> bool {
        scene
            .interactive_at_path(path)
            .is_some_and(|node| node.button_press_handle().as_ref() == Some(self))
    }

    fn path_in(&self, scene: &Node) -> Option<Vec<usize>> {
        fn find(node: &Node, handle: &ButtonPressHandle, path: &mut Vec<usize>) -> bool {
            if node.button_press_handle().as_ref() == Some(handle) {
                return true;
            }
            for (index, child) in node.children.iter().enumerate() {
                path.push(index);
                if find(child, handle, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        find(scene, self, &mut path).then_some(path)
    }
}

/// Mounted buttons with animated activations, owned by the window scheduler.
#[doc(hidden)]
#[derive(Default)]
pub struct ButtonAnimations(Vec<(ButtonPressHandle, bool)>);

impl ButtonAnimations {
    pub fn sync<'a>(&mut self, handles: impl IntoIterator<Item = &'a ButtonPressHandle>) {
        let next: Vec<_> = handles
            .into_iter()
            .map(|handle| {
                let was_pressed = self
                    .0
                    .iter()
                    .find(|entry| &entry.0 == handle)
                    .is_some_and(|entry| entry.1);
                (handle.clone(), was_pressed)
            })
            .collect();
        for (old, _) in &self.0 {
            if !next.iter().any(|entry| &entry.0 == old) {
                old.cancel_animation();
            }
        }
        self.0 = next;
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.0.iter().filter_map(|entry| entry.0.deadline()).min()
    }

    pub fn take_redraw(&mut self) -> bool {
        let mut changed = false;
        for (handle, previous) in &mut self.0 {
            changed |= std::mem::replace(previous, handle.is_synthetic_pressed()) != *previous;
        }
        changed
    }

    pub fn next(&self, scene: &Node, now: Instant) -> Option<ButtonAnimationDelivery> {
        for (handle, _) in &self.0 {
            let Some(deadline) = handle.deadline() else {
                continue;
            };
            let Some(path) = handle.path_in(scene) else {
                handle.cancel_animation();
                continue;
            };
            let release = handle.is_available(scene, &path);
            if !release || now >= deadline {
                handle.cancel_animation();
                return Some(ButtonAnimationDelivery {
                    handle: handle.clone(),
                    path,
                    release,
                });
            }
        }
        None
    }
}

impl Drop for ButtonAnimations {
    fn drop(&mut self) {
        for (handle, _) in &self.0 {
            handle.cancel_animation();
        }
    }
}

#[doc(hidden)]
pub struct ButtonAnimationDelivery {
    handle: ButtonPressHandle,
    path: Vec<usize>,
    release: bool,
}

impl ButtonAnimationDelivery {
    pub fn apply(self, ui: &mut impl Component, scene: &Node) {
        self.handle.0.clicking.set(true);
        let _click = ButtonClick(&self.handle.0);
        if self.release {
            RoutedEvent::Dispatch("released").deliver_input(ui, scene, &self.path);
            RoutedEvent::Dispatch("clicked").deliver_input(ui, scene, &self.path);
        } else {
            RoutedEvent::Dispatch("canceled").deliver_input(ui, scene, &self.path);
        }
    }
}

#[derive(Default)]
struct FocusSignals {
    identity: Cell<u64>,
    direct: Property<bool>,
    visual: FocusFlag,
    composing: FocusFlag,
    within: Property<bool>,
    game_actions: OnceCell<Box<GameActions>>,
    text: Option<Box<TextSelectionSignals>>,
    commands: Option<Box<TextCommandSignals>>,
    editing: RefCell<Option<EditorChange>>,
}

// Most focus handles only receive events. Allocate reactive dependencies
// for optional state only when a binding actually reads it.
#[derive(Default)]
struct FocusFlag {
    value: Cell<bool>,
    changed: OnceCell<crate::ChangeSignal>,
}

impl FocusFlag {
    fn read(&self) -> bool {
        self.changed.get_or_init(Default::default).track();
        self.value.get()
    }

    fn publish(&self, value: bool) {
        if self.value.replace(value) != value
            && let Some(signal) = self.changed.get()
        {
            signal.notify();
        }
    }
}

struct EditorChange {
    initial: String,
    draft: String,
}

#[derive(Default)]
struct TextSelectionSignals {
    offsets: [Property<i64>; 3],
    selected: Property<Rc<str>>,
}

#[derive(Default)]
struct TextCommandSignals {
    undo: Property<bool>,
    redo: Property<bool>,
    cut: Property<bool>,
    copy: Property<bool>,
}

/// Availability of commands on the active text editor.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextCommandAvailability {
    pub undo: bool,
    pub redo: bool,
    pub cut: bool,
    pub copy: bool,
}

impl fmt::Debug for FocusHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FocusHandle").finish_non_exhaustive()
    }
}

impl PartialEq for FocusHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusAction {
    Focus,
    Clear,
    OpenChoice,
    CloseChoice,
    Text(TextCommand),
    EditTableCell { row: i64, column: i64 },
    CancelTableEdit,
}

/// Replace the given byte range in a live editor. Positions are clamped by its text layout.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextReplacement {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

/// A programmatic edit using the same selection, validation and history as keyboard input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCommand {
    SelectAll,
    SelectWord,
    ClearSelection,
    SetSelection { anchor: i64, focus: i64 },
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
}

/// Mutations that require a writable styled document on the target editor.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub enum RichTextCommand {
    Table(crate::TableOperation),
    SelectCell { previous: bool },
    Format(crate::RichTextFormat),
    Insert(crate::StyledText),
    DuplicateSelection,
}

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

    pub fn action(self, operands: &[i64]) -> Option<FocusAction> {
        let text = match (self, operands) {
            (Self::Focus, []) => return Some(FocusAction::Focus),
            (Self::Clear, []) => return Some(FocusAction::Clear),
            (Self::OpenChoice, []) => return Some(FocusAction::OpenChoice),
            (Self::CloseChoice, []) => return Some(FocusAction::CloseChoice),
            (Self::SelectAll, []) => TextCommand::SelectAll,
            (Self::SelectWord, []) => TextCommand::SelectWord,
            (Self::ClearSelection, []) => TextCommand::ClearSelection,
            (Self::SetSelection, &[anchor, focus]) => TextCommand::SetSelection { anchor, focus },
            (Self::Undo, []) => TextCommand::Undo,
            (Self::Redo, []) => TextCommand::Redo,
            (Self::Cut, []) => TextCommand::Cut,
            (Self::Copy, []) => TextCommand::Copy,
            (Self::Paste, []) => TextCommand::Paste,
            (Self::EditTableCell, &[row, column]) => {
                return Some(FocusAction::EditTableCell { row, column });
            }
            (Self::CancelTableEdit, []) => return Some(FocusAction::CancelTableEdit),
            _ => return None,
        };
        Some(FocusAction::Text(text))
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

    pub fn rich_command(self, operand: Option<crate::Value>) -> Option<RichTextCommand> {
        use crate::{DocumentMark, RichTextFormat, Value};
        if operand.is_none() {
            use crate::TableOperation as Op;
            let action = match self {
                Self::InsertTableRow => Some(Op::InsertRow),
                Self::RemoveTableRow => Some(Op::RemoveRow),
                Self::InsertTableColumn => Some(Op::InsertColumn),
                Self::RemoveTableColumn => Some(Op::RemoveColumn),
                Self::ToggleTableHeader => Some(Op::ToggleHeader),
                Self::RemoveTable => Some(Op::Remove),
                Self::SelectNextCell | Self::SelectPreviousCell => {
                    return Some(RichTextCommand::SelectCell {
                        previous: matches!(self, Self::SelectPreviousCell),
                    });
                }
                _ => None,
            };
            if let Some(action) = action {
                return Some(RichTextCommand::Table(action));
            }
        }
        Some(RichTextCommand::Format(match (self, operand) {
            (Self::SetLink, Some(Value::String(href))) => RichTextFormat::Link(Some(href)),
            (Self::RemoveLink, None) => RichTextFormat::Link(None),
            (Self::DuplicateSelection, None) => return Some(RichTextCommand::DuplicateSelection),
            (Self::ToggleBold, None) => RichTextFormat::Toggle(DocumentMark::Bold),
            (Self::ToggleItalic, None) => RichTextFormat::Toggle(DocumentMark::Italic),
            (Self::ToggleUnderline, None) => RichTextFormat::Toggle(DocumentMark::Underline),
            (Self::ToggleOverline, None) => RichTextFormat::Toggle(DocumentMark::Overline),
            (Self::ToggleStrikethrough, None) => {
                RichTextFormat::Toggle(DocumentMark::Strikethrough)
            }
            (Self::ToggleMonospace, None) => RichTextFormat::Toggle(DocumentMark::Monospace),
            (Self::SetTextColor, Some(Value::Color(color))) => {
                RichTextFormat::Foreground(Some(color))
            }
            (Self::ResetTextColor, None) => RichTextFormat::Foreground(None),
            (Self::SetTextBackground, Some(Value::Color(color))) => {
                RichTextFormat::Background(Some(color))
            }
            (Self::ResetTextBackground, None) => RichTextFormat::Background(None),
            (Self::SetFontFamily, Some(Value::String(family))) => {
                RichTextFormat::FontFamily(Some(crate::FontFamilyName::new(&family)?))
            }
            (Self::ResetFontFamily, None) => RichTextFormat::FontFamily(None),
            (Self::SetFontSize, Some(Value::Length(size))) => {
                RichTextFormat::FontSize(Some(crate::InlineFontSize::from_pixels(size.0)?))
            }
            (Self::ResetFontSize, None) => RichTextFormat::FontSize(None),
            (Self::ToggleSuperscript, None) => {
                RichTextFormat::ToggleBaseline(crate::TextBaseline::Superscript)
            }
            (Self::ToggleSubscript, None) => {
                RichTextFormat::ToggleBaseline(crate::TextBaseline::Subscript)
            }
            (Self::ClearFormatting, None) => RichTextFormat::Clear,
            (Self::SetBulletList, None) => RichTextFormat::Paragraph(crate::ParagraphFormat::List(
                Some(crate::ListItem::new(crate::ListKind::Bullet)),
            )),
            (Self::SetNumberedList, Some(Value::Int(start))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::List(Some(crate::ListItem::new(
                    crate::ListKind::Numbered {
                        start: Some(u32::try_from(start).ok()?),
                    },
                ))))
            }
            (Self::SetTaskList, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::List(Some(crate::ListItem::new(
                    crate::ListKind::Task { checked: false },
                ))))
            }
            (Self::ToggleTask, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::ToggleTask)
            }
            (Self::IndentList, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::IndentList)
            }
            (Self::OutdentList, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::OutdentList)
            }
            (Self::ClearList, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::List(None))
            }
            (Self::SetParagraphAlignment, Some(Value::TextHorizontalAlignment(align))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::Alignment(Some(align)))
            }
            (Self::SetParagraphDirection, Some(Value::LayoutDirection(direction))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::Direction(Some(direction)))
            }
            (Self::ResetParagraphDirection, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::Direction(None))
            }
            (Self::ResetParagraphAlignment, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::Alignment(None))
            }
            (Self::SetParagraphSpaceBefore, Some(Value::Length(value))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::SpaceBefore(
                    crate::ParagraphSpace::from_pixels(value.0)?,
                ))
            }
            (Self::SetParagraphSpaceAfter, Some(Value::Length(value))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::SpaceAfter(
                    crate::ParagraphSpace::from_pixels(value.0)?,
                ))
            }
            (Self::SetParagraphMarginLeft, Some(Value::Length(v))) => RichTextFormat::Paragraph(
                crate::ParagraphFormat::MarginLeft(crate::ParagraphSpace::from_pixels(v.0)?),
            ),
            (Self::SetParagraphMarginRight, Some(Value::Length(v))) => RichTextFormat::Paragraph(
                crate::ParagraphFormat::MarginRight(crate::ParagraphSpace::from_pixels(v.0)?),
            ),
            (Self::SetFirstLineIndent, Some(Value::Length(v))) => RichTextFormat::Paragraph(
                crate::ParagraphFormat::FirstLineIndent(crate::TextDistance::from_pixels(v.0)?),
            ),
            (Self::SetParagraphLineHeight, Some(Value::Length(v))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::LineHeight(
                    crate::ParagraphLineHeight::Fixed(crate::InlineFontSize::from_pixels(v.0)?),
                ))
            }
            (Self::SetParagraphLineHeightFactor, Some(Value::Float(v))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::LineHeight(
                    crate::ParagraphLineHeight::Multiple(crate::LineScale::new(v)?),
                ))
            }
            (Self::ResetParagraphLineHeight, None) => RichTextFormat::Paragraph(
                crate::ParagraphFormat::LineHeight(crate::ParagraphLineHeight::Natural),
            ),
            (Self::SetQuoteDepth, Some(Value::Int(v))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::QuoteDepth(
                    u8::try_from(v)
                        .ok()
                        .filter(|n| *n <= crate::ParagraphStyle::MAX_QUOTE_DEPTH)?,
                ))
            }
            (Self::SetParagraphBackground, Some(Value::Color(v))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::Background(Some(v)))
            }
            (Self::ResetParagraphBackground, None) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::Background(None))
            }
            (Self::InsertHorizontalRule, None) => {
                return Some(RichTextCommand::Insert(crate::StyledText::horizontal_rule()));
            }
            (Self::MergeCellRight, None) => {
                return Some(RichTextCommand::Table(crate::TableOperation::MergeRight));
            }
            (Self::MergeCellDown, None) => {
                return Some(RichTextCommand::Table(crate::TableOperation::MergeDown));
            }
            (Self::SplitCell, None) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Split));
            }
            (Self::SetTableWidth, Some(Value::Length(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Width(
                    crate::TableWidth::pixels(v.0)?,
                )));
            }
            (Self::SetTableWidthPercent, Some(Value::Float(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Width(
                    crate::TableWidth::percent(v)?,
                )));
            }
            (Self::ResetTableWidth, None) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Width(
                    crate::TableWidth::Auto,
                )));
            }
            (Self::SetColumnWidth, Some(Value::Length(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::ColumnWidth(
                    crate::TableWidth::pixels(v.0)?,
                )));
            }
            (Self::SetColumnWidthPercent, Some(Value::Float(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::ColumnWidth(
                    crate::TableWidth::percent(v)?,
                )));
            }
            (Self::ResetColumnWidth, None) => {
                return Some(RichTextCommand::Table(crate::TableOperation::ColumnWidth(
                    crate::TableWidth::Auto,
                )));
            }
            (Self::SetCellPadding, Some(Value::Length(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Padding(
                    Some(crate::ParagraphSpace::from_pixels(v.0)?),
                )));
            }
            (Self::ResetCellPadding, None) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Padding(None)));
            }
            (Self::SetCellSpacing, Some(Value::Length(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Spacing(
                    crate::ParagraphSpace::from_pixels(v.0)?,
                )));
            }
            (Self::SetTableBorderWidth, Some(Value::Length(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::Border(Some(
                    crate::ParagraphSpace::from_pixels(v.0)?,
                ))));
            }
            (Self::SetCellVerticalAlignment, Some(Value::TextVerticalAlignment(value))) => {
                return Some(RichTextCommand::Table(
                    crate::TableOperation::CellVerticalAlignment(value),
                ));
            }
            (Self::SetTableBorderColor, Some(Value::Color(v))) => {
                return Some(RichTextCommand::Table(crate::TableOperation::BorderColor(
                    Some(v),
                )));
            }
            (Self::ResetTableBorderColor, None) => {
                return Some(RichTextCommand::Table(crate::TableOperation::BorderColor(
                    None,
                )));
            }
            (Self::SetFontWeight, Some(Value::Int(v))) => RichTextFormat::FontWeight(Some(
                crate::InlineFontWeight::new(u16::try_from(v).ok()?)?,
            )),
            (Self::ResetFontWeight, None) => RichTextFormat::FontWeight(None),
            (Self::SetLetterSpacing, Some(Value::Length(v))) => {
                RichTextFormat::LetterSpacing(Some(crate::TextDistance::from_pixels(v.0)?))
            }
            (Self::ResetLetterSpacing, None) => RichTextFormat::LetterSpacing(None),
            (Self::SetWordSpacing, Some(Value::Length(v))) => {
                RichTextFormat::WordSpacing(Some(crate::TextDistance::from_pixels(v.0)?))
            }
            (Self::ResetWordSpacing, None) => RichTextFormat::WordSpacing(None),
            (Self::SetFontFeatures, Some(Value::String(v))) => {
                RichTextFormat::FontFeatures(Some(crate::OpenTypeFeatures::parse(&v)?))
            }
            (Self::ResetFontFeatures, None) => RichTextFormat::FontFeatures(None),
            (Self::SetFontVariations, Some(Value::String(v))) => {
                RichTextFormat::FontVariations(Some(crate::FontVariations::parse(&v)?))
            }
            (Self::ResetFontVariations, None) => RichTextFormat::FontVariations(None),
            (Self::SetHeadingLevel, Some(Value::Int(level))) => {
                RichTextFormat::Paragraph(crate::ParagraphFormat::Heading(if level == 0 {
                    None
                } else {
                    Some(crate::HeadingLevel::new(level)?)
                }))
            }
            (Self::InsertFormattedText, Some(Value::StyledText(fragment))) => {
                return Some(RichTextCommand::Insert(fragment));
            }
            _ => return None,
        }))
    }

    pub fn edits_text(self) -> bool {
        self.uses_text_operand() || matches!(self, Self::RemoveText | Self::ClearText)
    }

    pub fn replacement(self, offsets: &[i64], text: String) -> Option<TextReplacement> {
        let (start, end) = match (self, offsets) {
            (Self::InsertText, &[offset]) => (offset, offset),
            (Self::ReplaceText | Self::RemoveText, &[start, end]) => (start, end),
            (Self::AppendText, []) => (i64::MAX, i64::MAX),
            (Self::ClearText, []) => (0, i64::MAX),
            _ => return None,
        };
        Some(TextReplacement { start, end, text })
    }
}

#[doc(hidden)]
pub fn is_focus_handler(name: &str) -> bool {
    FocusHandler::ALL
        .iter()
        .any(|handler| handler.name() == name)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusReason {
    #[default]
    Programmatic,
    TabNavigation,
    PointerClick,
    PopupActivation,
    WindowActivation,
    Accessibility,
    LayoutChange,
    KeyboardNavigation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusEvent {
    Gained(FocusReason),
    Lost(FocusReason),
    Within { focused: bool, reason: FocusReason },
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

impl FocusEvent {
    #[doc(hidden)]
    pub fn is_loss(self) -> bool {
        matches!(self, Self::Lost(_) | Self::Within { focused: false, .. })
    }

    #[doc(hidden)]
    pub fn try_deliver<E>(
        self,
        mut notify: impl FnMut(FocusHandler, bool, FocusReason) -> Result<bool, E>,
    ) -> Result<bool, E> {
        let (handler, focused, reason) = match self {
            Self::Gained(reason) => (FocusHandler::Gained, true, reason),
            Self::Lost(reason) => (FocusHandler::Lost, false, reason),
            Self::Within { focused, reason } => {
                return notify(FocusHandler::Within, focused, reason);
            }
        };
        let handled = notify(handler, focused, reason)?;
        Ok(notify(FocusHandler::Changed, focused, reason)? || handled)
    }

    #[doc(hidden)]
    pub fn deliver(self, mut notify: impl FnMut(FocusHandler, bool, FocusReason) -> bool) -> bool {
        self.try_deliver(|handler, focused, reason| {
            Ok::<_, std::convert::Infallible>(notify(handler, focused, reason))
        })
        .unwrap_or_else(|error| match error {})
    }
}

pub struct FocusRequest {
    pub target: FocusHandle,
    pub action: FocusAction,
}

#[doc(hidden)]
pub struct PendingFocusRequest {
    target: FocusTarget,
    action: FocusAction,
}

impl PendingFocusRequest {
    pub fn resolve(self) -> Option<FocusRequest> {
        Some(FocusRequest {
            target: self.target.resolve()?,
            action: self.action,
        })
    }
}

#[doc(hidden)]
pub enum QueuedFocusRequest {
    Focus(PendingFocusRequest),
    SceneTouch(crate::SceneTouchRequest),
    RichText {
        target: FocusTarget,
        command: RichTextCommand,
    },
    ReplaceText {
        target: FocusTarget,
        replacement: TextReplacement,
    },
}

/// A window's commands, drained against the scene prepared after the callback.
#[derive(Clone, Default)]
pub struct FocusRequests(Rc<RefCell<Vec<QueuedFocusRequest>>>);

thread_local! {
    static ACTIVE: RefCell<Option<FocusRequests>> = const { RefCell::new(None) };
}

pub struct FocusContext(Option<FocusRequests>);

impl FocusRequests {
    pub fn enter(&self) -> FocusContext {
        FocusContext(ACTIVE.with(|active| active.replace(Some(self.clone()))))
    }

    pub fn drain(&self) -> Vec<FocusRequest> {
        self.drain_commands()
            .into_iter()
            .filter_map(|command| match command {
                QueuedFocusRequest::Focus(request) => request.resolve(),
                QueuedFocusRequest::ReplaceText { .. }
                | QueuedFocusRequest::RichText { .. }
                | QueuedFocusRequest::SceneTouch(_) => None,
            })
            .collect()
    }

    #[doc(hidden)]
    pub fn drain_commands(&self) -> Vec<QueuedFocusRequest> {
        std::mem::take(&mut *self.0.borrow_mut())
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }
}

impl Drop for FocusContext {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.replace(self.0.take()));
    }
}

impl FocusHandle {
    fn identity(&self) -> FocusTargetId {
        let id = self.0.identity.get();
        if id != 0 {
            return FocusTargetId(id);
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.0.identity.set(id);
        FocusTargetId(id)
    }

    pub(crate) fn target(&self) -> FocusTarget {
        FocusTarget(Rc::downgrade(&self.0))
    }

    #[doc(hidden)]
    pub fn with_text_selection() -> Self {
        Self::with_text_state(true, false)
    }

    #[doc(hidden)]
    pub fn with_text_state(selection: bool, commands: bool) -> Self {
        Self(Rc::new(FocusSignals {
            text: selection.then(Box::default),
            commands: commands.then(Box::default),
            ..FocusSignals::default()
        }))
    }

    #[doc(hidden)]
    pub fn record_editor_edit(&self, before: &str, after: &str) {
        if before == after {
            return;
        }
        let mut editing = self.0.editing.borrow_mut();
        let initial = editing
            .take()
            .filter(|editing| editing.draft == before)
            .map_or_else(|| before.to_owned(), |editing| editing.initial);
        if initial != after {
            *editing = Some(EditorChange {
                initial,
                draft: after.to_owned(),
            });
        }
    }

    #[doc(hidden)]
    pub fn has_editor_changes(&self) -> bool {
        self.0.editing.borrow().is_some()
    }

    #[doc(hidden)]
    pub fn take_editor_changes(&self, current: &str) -> bool {
        self.0
            .editing
            .borrow_mut()
            .take()
            .is_some_and(|editing| editing.draft == current)
    }

    #[doc(hidden)]
    pub fn discard_editor_changes(&self) {
        self.0.editing.borrow_mut().take();
    }

    #[doc(hidden)]
    pub fn observes_text_commands(&self) -> bool {
        self.0.commands.is_some()
    }

    #[doc(hidden)]
    pub fn publish_text_commands(&self, commands: TextCommandAvailability) {
        if let Some(signals) = &self.0.commands {
            signals.undo.set_if_changed(commands.undo);
            signals.redo.set_if_changed(commands.redo);
            signals.cut.set_if_changed(commands.cut);
            signals.copy.set_if_changed(commands.copy);
        }
    }

    #[doc(hidden)]
    pub fn clear_text_state(&self) {
        self.publish_text_selection(0, 0..0, "");
        self.publish_text_commands(TextCommandAvailability::default());
    }

    pub fn can_undo(&self) -> bool {
        self.0
            .commands
            .as_ref()
            .is_some_and(|signals| signals.undo.get(|| false))
    }

    pub fn can_redo(&self) -> bool {
        self.0
            .commands
            .as_ref()
            .is_some_and(|signals| signals.redo.get(|| false))
    }

    pub fn can_cut(&self) -> bool {
        self.0
            .commands
            .as_ref()
            .is_some_and(|signals| signals.cut.get(|| false))
    }

    pub fn can_copy(&self) -> bool {
        self.0
            .commands
            .as_ref()
            .is_some_and(|signals| signals.copy.get(|| false))
    }

    #[doc(hidden)]
    pub fn observes_text_selection(&self) -> bool {
        self.0.text.is_some()
    }

    #[doc(hidden)]
    pub fn publish_text_selection(&self, caret: usize, selection: Range<usize>, text: &str) {
        if let Some(signals) = &self.0.text {
            for (offset, value) in
                signals
                    .offsets
                    .iter()
                    .zip([caret, selection.start, selection.end])
            {
                offset.set_if_changed(value as i64);
            }
            if signals.selected.explicit_value().as_deref() != Some(text) {
                signals.selected.set(Rc::from(text));
            }
        }
    }

    fn text_offset(&self, index: usize) -> i64 {
        self.0
            .text
            .as_ref()
            .map_or(0, |signals| signals.offsets[index].get(|| 0))
    }

    pub fn cursor_offset(&self) -> i64 {
        self.text_offset(0)
    }

    pub fn selection_start_offset(&self) -> i64 {
        self.text_offset(1)
    }

    pub fn selection_end_offset(&self) -> i64 {
        self.text_offset(2)
    }

    pub fn selected_text(&self) -> String {
        self.0.text.as_ref().map_or_else(String::new, |signals| {
            signals.selected.get(|| Rc::from("")).to_string()
        })
    }

    pub fn has_focus(&self) -> bool {
        self.0.direct.get(|| false)
    }

    pub fn visual_focus(&self) -> bool {
        self.0.visual.read()
    }

    pub fn input_method_composing(&self) -> bool {
        self.0.composing.read()
    }

    #[doc(hidden)]
    pub fn publish_visual_focus(&self, visible: bool) {
        self.0.visual.publish(visible);
    }

    #[doc(hidden)]
    pub fn publish_composing(&self, composing: bool) {
        self.0.composing.publish(composing);
    }

    pub fn focus_within(&self) -> bool {
        self.0.within.get(|| false)
    }

    #[doc(hidden)]
    pub fn publish(&self, direct: bool, within: bool) {
        if !direct {
            self.0.composing.publish(false);
        }
        if !within {
            self.0.visual.publish(false);
            self.sync_game_actions(None);
        }
        self.0.direct.set_if_changed(direct);
        self.0.within.set_if_changed(within);
    }

    fn game_actions(&self) -> &GameActions {
        self.0.game_actions.get_or_init(Box::default)
    }

    #[doc(hidden)]
    pub fn project_game_actions<T: Clone>(
        &self,
        model: &VecModel<T>,
        fields: impl Fn(&T) -> (&str, &str),
    ) -> RecordList {
        self.game_actions().project(model, fields)
    }

    #[doc(hidden)]
    pub fn sync_game_actions(&self, map: Option<&RecordList>) {
        if let Some(map) = map {
            self.game_actions().configure(map);
        } else if let Some(input) = self.0.game_actions.get() {
            input.suspend();
        }
    }

    #[doc(hidden)]
    pub fn has_active_game_actions(&self) -> bool {
        self.0
            .game_actions
            .get()
            .is_some_and(|input| input.active())
    }

    #[doc(hidden)]
    pub fn game_key(&self, event: &KeyEvent, pressed: bool) -> bool {
        self.0
            .game_actions
            .get()
            .is_some_and(|input| input.key(event, pressed))
    }

    #[doc(hidden)]
    pub fn action_pressed(&self, action: &str) -> bool {
        self.game_actions().pressed(action)
    }

    #[doc(hidden)]
    pub fn action_press_count(&self, action: &str) -> i64 {
        self.game_actions().count(action, true)
    }

    #[doc(hidden)]
    pub fn action_release_count(&self, action: &str) -> i64 {
        self.game_actions().count(action, false)
    }

    #[doc(hidden)]
    pub fn action_axis(&self, negative: &str, positive: &str) -> i64 {
        i64::from(self.action_pressed(positive)) - i64::from(self.action_pressed(negative))
    }

    pub fn request(&self, action: FocusAction) {
        Self::enqueue(QueuedFocusRequest::Focus(PendingFocusRequest {
            target: self.target(),
            action,
        }));
    }

    #[doc(hidden)]
    pub fn request_text_edit(&self, replacement: TextReplacement) {
        Self::enqueue(QueuedFocusRequest::ReplaceText {
            target: self.target(),
            replacement,
        });
    }

    #[doc(hidden)]
    pub fn request_rich_text(&self, command: RichTextCommand) {
        Self::enqueue(QueuedFocusRequest::RichText {
            target: self.target(),
            command,
        });
    }

    pub(crate) fn enqueue(request: QueuedFocusRequest) {
        ACTIVE.with(|active| {
            if let Some(requests) = &*active.borrow() {
                requests.0.borrow_mut().push(request);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_commands_preserve_order_without_owning_their_targets() {
        let requests = FocusRequests::default();
        let live = FocusHandle::default();
        {
            let _context = requests.enter();
            let removed = FocusHandle::default();
            let view = crate::GeometryHandle::default();
            removed.request(FocusAction::Focus);
            live.request(FocusAction::Clear);
            removed.request_text_edit(TextReplacement {
                start: 0,
                end: 0,
                text: "text".into(),
            });
            view.request_scene_touch("panel".into(), crate::Point2D::default(), 0, true);
        }

        let Ok(
            [
                QueuedFocusRequest::Focus(removed),
                QueuedFocusRequest::Focus(clear),
                QueuedFocusRequest::ReplaceText { target, .. },
                QueuedFocusRequest::SceneTouch(touch),
            ],
        ) = <[_; 4]>::try_from(requests.drain_commands())
        else {
            panic!("expected queued commands in submission order");
        };
        assert!(removed.resolve().is_none());
        let clear = clear.resolve().unwrap();
        assert_eq!(clear.target, live);
        assert_eq!(clear.action, FocusAction::Clear);
        assert!(target.resolve().is_none());
        assert!(touch.view.resolve().is_none());
    }

    #[test]
    fn selection_start_and_selected_text_track_independently() {
        let handle = FocusHandle::with_text_selection();
        let start = Property::default();
        let selected = Property::default();
        handle.publish_text_selection(3, 1..3, "bc");
        assert_eq!(start.get(|| handle.selection_start_offset()), 1);
        assert_eq!(selected.get(|| handle.selected_text()), "bc");

        handle.publish_text_selection(4, 1..4, "bcd");
        assert!(!start.is_dirty());
        assert!(selected.is_dirty());
        assert_eq!(selected.get(|| handle.selected_text()), "bcd");

        handle.publish_text_selection(1, 1..4, "bcd");
        assert!(!start.is_dirty());
        assert!(!selected.is_dirty());
    }

    #[test]
    fn direct_and_within_focus_have_independent_dependencies() {
        let handle = FocusHandle::default();
        let direct = Property::default();
        let within = Property::default();
        assert!(!direct.get(|| handle.has_focus()));
        assert!(!within.get(|| handle.focus_within()));
        handle.publish(false, true);
        assert!(!direct.is_dirty());
        assert!(within.is_dirty());
        assert!(within.get(|| handle.focus_within()));
        handle.publish(true, true);
        assert!(direct.is_dirty());
        assert!(!within.is_dirty());
    }
}

//! One spelling table for code generation and interpreted values. Consumers
//! choose the result type at compile time, never by inspecting a live Value.

#[doc(hidden)]
#[macro_export]
macro_rules! builtin_enum_literals {
    ($visit:ident) => {
        $visit! {
            StandardButtonKind {
                "ok" => Ok, "open" => Open, "save" => Save, "save-all" => SaveAll,
                "cancel" => Cancel, "close" => Close, "apply" => Apply, "reset" => Reset,
                "restore-defaults" => RestoreDefaults, "help" => Help, "yes" => Yes,
                "yes-to-all" => YesToAll, "no" => No, "no-to-all" => NoToAll,
                "abort" => Abort, "retry" => Retry, "ignore" => Ignore, "discard" => Discard,
            }
            FileDialogMode {
                "open-file" => OpenFile, "open-files" => OpenFiles, "save-file" => SaveFile,
                "select-folder" => SelectFolder, "select-folders" => SelectFolders,
            }
            MessageLevel {
                "info" => Info, "warning" => Warning, "error" => Error,
            }
            MessageButtons {
                "ok" => Ok, "ok-cancel" => OkCancel, "yes-no" => YesNo,
                "yes-no-cancel" => YesNoCancel,
            }
            DrawerEdge {
                "left" => Left, "right" => Right, "top" => Top, "bottom" => Bottom,
            }
            DialogRole {
                "accept" => Accept, "reject" => Reject,
            }
            PointerEventKind {
                "down" => Down, "move" => Move, "up" => Up, "cancel" => Cancel,
            }
            PointerButton {
                "primary" => Primary, "secondary" => Secondary, "middle" => Middle,
            }
            CursorShape {
                "auto" => Auto, "default" => Default, "pointer" => Pointer, "text" => Text,
                "crosshair" => Crosshair, "move" => Move, "grab" => Grab,
                "grabbing" => Grabbing, "not-allowed" => NotAllowed, "wait" => Wait,
                "help" => Help, "resize-horizontal" => ResizeHorizontal,
                "resize-vertical" => ResizeVertical, "zoom-in" => ZoomIn,
                "zoom-out" => ZoomOut,
            }
            EventResult {
                "accept" => Accept, "reject" => Reject,
            }
            FocusReason {
                "programmatic" => Programmatic, "tab-navigation" => TabNavigation,
                "pointer-click" => PointerClick, "popup-activation" => PopupActivation,
                "window-activation" => WindowActivation, "accessibility" => Accessibility,
                "layout-change" => LayoutChange, "keyboard-navigation" => KeyboardNavigation,
            }
            CheckState {
                "unchecked" => Unchecked, "partially-checked" => PartiallyChecked,
                "checked" => Checked,
            }
            LayoutAlignment {
                "stretch" => Stretch, "center" => Center, "start" => Start, "end" => End,
                "space-between" => SpaceBetween, "space-around" => SpaceAround,
                "space-evenly" => SpaceEvenly,
            }
            Orientation {
                "horizontal" => Horizontal, "vertical" => Vertical,
            }
            PopupPlacement {
                "below" => Below, "above" => Above, "left" => Left, "right" => Right,
                "offset" => Offset,
            }
            FlickDirection {
                "both" => Both, "horizontal" => Horizontal, "vertical" => Vertical,
            }
            FlickBoundsBehavior {
                "stop-at-bounds" => StopAtBounds, "drag-over-bounds" => DragOverBounds,
                "overshoot-bounds" => OvershootBounds,
                "drag-and-overshoot-bounds" => DragAndOvershootBounds,
            }
            FlickBoundsMovement {
                "follow-bounds-behavior" => FollowBoundsBehavior,
                "stop-at-bounds" => StopAtBounds,
            }
            ScrollBarPolicy {
                "as-needed" => AsNeeded, "always-on" => AlwaysOn, "always-off" => AlwaysOff,
            }
            SelectionGesture {
                "auto" => Auto, "drag" => Drag, "press-and-hold" => PressAndHold,
            }
            SelectionTarget {
                "rows" => Rows, "cells" => Cells, "columns" => Columns,
            }
            ScrollAlignment {
                "beginning" => Beginning, "center" => Center, "end" => End,
                "visible" => Visible, "contain" => Contain,
            }
            ScrollSnapMode {
                "none" => None, "always" => Always, "on-release" => OnRelease,
            }
            LayoutDirection {
                "left-to-right" => LeftToRight, "right-to-left" => RightToLeft,
            }
            FlexboxLayoutDirection {
                "row" => Row, "row-reverse" => RowReverse, "column" => Column,
                "column-reverse" => ColumnReverse,
            }
            FlexboxLayoutWrap {
                "wrap" => Wrap, "no-wrap" => NoWrap, "wrap-reverse" => WrapReverse,
            }
            CrossAxisAlignment {
                "auto" => Auto, "stretch" => Stretch, "start" => Start, "end" => End,
                "center" => Center, "baseline" => Baseline,
            }
            TextWrap {
                "word-wrap" => WordWrap, "no-wrap" => NoWrap, "char-wrap" => CharWrap,
            }
            InputValidity {
                "invalid" => Invalid, "intermediate" => Intermediate,
                "acceptable" => Acceptable,
            }
            MouseSelectionMode {
                "characters" => Characters, "words" => Words, "caret" => Caret,
            }
            TextHorizontalAlignment {
                "start" => Start, "end" => End, "left" => Left, "center" => Center,
                "right" => Right, "justify" => Justify,
            }
            TextVerticalAlignment {
                "top" => Top, "center" => Center, "bottom" => Bottom,
            }
            TextOverflow {
                "clip" => Clip, "elide" => Elide,
            }
            ColorScheme {
                "system" => System, "light" => Light, "dark" => Dark,
            }
            ApplicationState {
                "active" => Active, "inactive" => Inactive, "background" => Background,
            }
            SceneToneMap {
                "none" => None, "linear" => Linear, "reinhard" => Reinhard, "aces" => Aces,
                "hejl-dawson" => HejlDawson, "filmic" => Filmic,
            }
            SwipeSide {
                "closed" => Closed, "left" => Left, "right" => Right,
            }
            DragAction {
                "none" => None, "copy" => Copy, "move" => Move, "link" => Link,
            }
            DialInputMode {
                "circular" => Circular, "horizontal" => Horizontal, "vertical" => Vertical,
            }
            InputType {
                "text" => Text, "password" => Password, "number" => Number,
                "decimal" => Decimal, "search" => Search, "email" => Email, "url" => Url,
                "tel" => Tel,
            }
            InputPurpose {
                "auto" => Auto, "username" => Username,
                "current-password" => CurrentPassword, "new-password" => NewPassword,
                "one-time-code" => OneTimeCode, "email" => Email, "tel" => Tel,
                "name" => Name, "given-name" => GivenName, "middle-name" => MiddleName,
                "family-name" => FamilyName, "street-address" => StreetAddress,
                "address-line1" => AddressLine1, "address-line2" => AddressLine2,
                "address-city" => AddressCity, "address-region" => AddressRegion,
                "postal-code" => PostalCode, "country-name" => CountryName,
                "address-sublocality" => AddressSublocality,
            }
            KeyboardCapitalization {
                "auto" => Auto, "none" => None, "words" => Words, "sentences" => Sentences,
                "characters" => Characters,
            }
            ReturnKey {
                "auto" => Auto, "next" => Next, "done" => Done, "go" => Go, "send" => Send,
                "search" => Search, "previous" => Previous,
            }
            AccessibleLive {
                "off" => Off, "polite" => Polite, "assertive" => Assertive,
            }
            LogLevel {
                "trace" => Trace, "debug" => Debug, "info" => Info, "warn" => Warn,
                "error" => Error,
            }
            ImageFit {
                "fill" => Fill, "contain" => Contain, "cover" => Cover,
                "preserve" => Preserve,
            }
            ImageTileMode {
                "stretch" => Stretch, "repeat" => Repeat, "round" => Round,
            }
            ImageHorizontalAlignment {
                "left" => Left, "center" => Center, "right" => Right,
            }
            ImageVerticalAlignment {
                "top" => Top, "center" => Center, "bottom" => Bottom,
            }
            ImageRendering {
                "smooth" => Smooth, "pixelated" => Pixelated,
            }
            ButtonDisplay {
                "icon-only" => IconOnly, "text-only" => TextOnly,
                "text-beside-icon" => TextBesideIcon, "text-under-icon" => TextUnderIcon,
            }
        }
    };
}

use crate::ast::Type;

macro_rules! enum_schema {
    ($($kind:ident { $($name:literal => $variant:ident,)* })*) => {
        impl Type {
            pub const fn enum_variants(&self) -> &'static [&'static str] {
                match self {
                    $(Self::$kind => &[$($name),*],)*
                    _ => &[],
                }
            }

            pub fn enum_rust_variant(&self, spelling: &str) -> Option<&'static str> {
                match (self, spelling) {
                    $($((Self::$kind, $name) => Some(stringify!($variant)),)*)*
                    _ => None,
                }
            }
        }
    }
}
builtin_enum_literals!(enum_schema);

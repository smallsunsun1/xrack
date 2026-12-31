//! Interaction state shared by hit testing, pointer and keyboard routing, and focus.

mod activation;
pub(crate) mod autofill;
mod button_hold;
mod choices;
mod contact_grab;
mod dialogs;
pub(crate) mod direct_pointer;
pub(crate) mod drag;
mod drag_drop;
pub(crate) mod edit;
pub(crate) mod file_drop;
mod flick;
mod focus;
pub(crate) mod focus_observers;
mod focus_requests;
pub(crate) mod focus_scope;
pub(crate) mod history;
mod hit_testing;
pub(crate) mod hover_observers;
pub(crate) mod keyboard;
mod menus;
mod navigation;
mod page_scroll;
mod pointer;
pub(crate) mod pointer_events;
mod pointer_queries;
mod press_state;
mod range_drag;
mod reconcile;
mod rich_edit;
mod router;
pub use router::NavigationAction;
pub(crate) mod scale_rotate;
pub mod scale_rotate_gestures;
mod scene_input;
mod scroll_bars;
mod scroll_end;
pub(crate) mod scroll_gesture;
mod scroll_offsets;
mod scroll_start;
mod scroll_update;
mod selection;
pub(crate) mod shortcut;
mod spin_box;
pub(crate) mod swipe_gesture;
mod swipe_routing;
pub(crate) mod tab_move;
mod table_drag;
mod table_editor;
mod table_gestures;
mod table_rows;
mod text_editing;
mod text_submission;
pub use text_submission::EditorSubmission;
mod wheel;
pub(crate) mod window_chrome;

use crate::item::menu::{MenuHeaderAction, MenuRole, menu_item, role as menu_role};
use crate::tree::tree_row_action;
use crate::{
    ChoiceKey, ChoiceMenu, ComboCompletion, ComboGeometry, EditAction, EditSource, LayoutNode,
    MenuEntry, MenuKey, MenuPanel, MenuShortcut, Point, Rect, ScrollBarGeometry, ScrollGestureEnd,
    ScrollGestureKind, SearchGeometry, ShortcutOutcome, SliderGeometry, SpinGeometry,
    SplitGeometry, SplitHandle, SplitHandleRange, StackTransitions, TextEdit, TextPosition,
    TreeRowGeometry, TumblerScroll, WindowResizeEdge,
    choice::{
        ChoicePan, ChoicePopup, MAX_ROWS as CHOICE_PAGE, Typeahead, matches_prefix, next_choice,
    },
    delay_button::{ButtonHold, ButtonHoldEvent, ButtonHoldTiming, DelayHold, DelaySource},
    history::{EditHistories, EditorKey, Group, Record, TextHistory},
    hover_observers::HoverEntry,
    item::{
        ButtonStyle, HitBehavior, ItemAction, ItemEvent, ItemLayout, ItemPaint, ItemRef, RowLayout,
        item, paint as item_paint,
    },
    list_anchor::{ListAnchor, capture_list_anchors},
    menu::{MenuPan, MenuPopup, NativeTextMenu, TextMenu},
    modal,
    overscroll::Overscroll,
    range::{RangePointerAction, RangePointerMotion, RangePointerSample, has_range_pointer},
    scroll_bar::snap_fraction,
    scroll_gesture::{
        DRAG_THRESHOLD, DragMotion, FlingMotion, PanDevice, SCROLL_FRAME_INTERVAL,
        scroll_sample_due,
    },
    shortcut::PendingShortcut,
    split::axis_point,
    swipe_delegate::SwipeDrag,
    swipe_gesture::{SwipeDelivery, SwipePhase, SwipeTarget, has_swipe_directions},
    tab_move::TabDrag,
    tooltip::{self, Source as TooltipSource, TooltipState, TouchTooltip},
    tumbler::{TumblerDrag, TumblerFlick, TumblerWheel},
    view_cells::ViewCells,
    viewport::{MotionOwners, MotionState, UserScrollChange, record_motion, record_motion_owner},
};
use contact_grab::ContactGrab;
use hit_testing::{hit, hit_subtree};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;
use xrack_runtime::ItemKind;
use xrack_runtime::{
    ButtonGroupMembership, Component, ControlAction, DialogRole, DrawerEdge, FocusHandle,
    LayoutDirection, Length, ListMetrics, Node, Orientation, PageIdentity, RangeAction, RowKey,
    RowSelection, ScrollAction, ScrollAlignment, ScrollBarRange, ScrollRequest, ScrollSnapMode,
    SelectionTarget, SliderInterval, SliderRange, SpinAction, SpinDecimal, StandardButtonKind,
    SwipePreviewHandle, SwipeSide, TableEditPosition, TableSelectionAction, TextCommand,
    TextCommandAvailability, TreeAction, Tumbler, Value, ViewportHandle, ViewportMotion,
    combo_editable, combo_index, decimal_separator, delay_millis, dialog_button_action,
    editable_table_cell, group_index, group_item, is_multiline_text_input, is_spin_box,
    is_text_input, is_toggle, is_window_overlay, radio_value, resizable_table_column,
    search_suggestion, spin_editable, spin_text, spin_text_is_valid, text_input_value,
};

#[derive(Clone, Debug)]
pub(crate) enum ElementId {
    Static(&'static str),
    Shared(std::sync::Arc<str>),
}

impl ElementId {
    pub(crate) fn of(node: &Node) -> Option<Self> {
        node.id
            .map(Self::Static)
            .or_else(|| node.shared_element_id().map(Self::Shared))
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Static(id) => id,
            Self::Shared(id) => id,
        }
    }
}

impl PartialEq for ElementId {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for ElementId {}

#[derive(Clone, Debug)]
pub struct Target {
    pub path: Vec<usize>,
    /// ID of an element constructed with a static name.
    pub id: Option<&'static str>,
    pub focusable: bool,
    pub row_key: Option<RowKey>,
    pub text_link: Option<TextLinkTarget>,
    pub(crate) tab_close: Option<(xrack_runtime::TabClose, String)>,
    owned_id: Option<std::sync::Arc<str>>,
    focus_target_id: Option<xrack_runtime::FocusTargetId>,
    mounted_item: Option<xrack_runtime::MountedItemId>,
    // Used only to recover keyboard focus after a compatible program replacement.
    source_kind: Option<ItemKind>,
    radio_option_key: Option<RowKey>,
    document_revision: i64,
}

impl PartialEq for Target {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.element_id() == other.element_id()
            && self.focusable == other.focusable
            && self.row_key == other.row_key
            && self.tab_close == other.tab_close
            && self.text_link == other.text_link
            && self.radio_option_key == other.radio_option_key
            && self.focus_target_id == other.focus_target_id
            && self.mounted_item == other.mounted_item
            && self.document_revision == other.document_revision
    }
}

impl Eq for Target {}

/// The focused table and the start of a paste in visual column order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TablePasteDestination {
    pub path: Vec<usize>,
    pub row: usize,
    pub columns: Vec<usize>,
    block: Option<xrack_runtime::TableCellBlock>,
    focus: Target,
}

/// Retains the document seen when the target was resolved. A replacement
/// document must never turn an in-flight action into activation of a new link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextLinkTarget {
    index: usize,
    document: xrack_runtime::StyledText,
}

impl Target {
    /// Capture the source identity of a node at its current scene path.
    pub fn from_node(
        path: Vec<usize>,
        node: &Node,
        focusable: bool,
        row_key: Option<RowKey>,
    ) -> Self {
        let mut target = Self::from_element_id(path, ElementId::of(node), focusable, row_key);
        target.radio_option_key = Self::radio_option_key(node);
        target.focus_target_id = node.focus_target_id();
        target.mounted_item = node.mounted_item().map(xrack_runtime::MountedItem::id);
        target.source_kind = Some(node.kind);
        target.document_revision = node.text_document_revision();
        target
    }

    pub(crate) fn from_element_id(
        path: Vec<usize>,
        id: Option<ElementId>,
        focusable: bool,
        row_key: Option<RowKey>,
    ) -> Self {
        let mut target = Self {
            path,
            id: None,
            focusable,
            row_key,
            text_link: None,
            tab_close: None,
            owned_id: None,
            focus_target_id: None,
            mounted_item: None,
            source_kind: None,
            radio_option_key: None,
            document_revision: 0,
        };
        target.set_element_id(id);
        target
    }

    fn set_element_id(&mut self, id: Option<ElementId>) {
        (self.id, self.owned_id) = match id {
            Some(ElementId::Static(id)) => (Some(id), None),
            Some(ElementId::Shared(id)) => (None, Some(id)),
            None => (None, None),
        };
    }

    /// The captured source ID, including dynamically loaded elements.
    pub fn element_id(&self) -> Option<&str> {
        self.id.or(self.owned_id.as_deref())
    }

    pub fn mounted_item(&self) -> Option<xrack_runtime::MountedItemId> {
        self.mounted_item
    }

    pub(crate) fn matches_node(&self, node: &Node) -> bool {
        self.mounted_item.is_none_or(|id| {
            node.mounted_item()
                .is_some_and(|item| item.id() == id && item.is_live())
        }) && self.element_id() == node.element_id()
            && self.radio_option_key == Self::radio_option_key(node)
            && self
                .focus_target_id
                .is_none_or(|id| node.focus_target_id() == Some(id))
    }

    fn radio_option_key(node: &Node) -> Option<RowKey> {
        if matches!(
            item_paint(node),
            ItemPaint::Toggle(crate::item::ToggleStyle::Radio)
        ) {
            node.routing_row_key()
        } else {
            None
        }
    }

    #[doc(hidden)]
    pub fn node_in<'a>(&self, scene: &'a Node) -> Option<&'a Node> {
        self.node_at(scene, &self.path)
    }

    /// A pointer or IME event captured on an earlier document must not
    /// reach an editor that now displays the same text under a new revision.
    #[doc(hidden)]
    pub fn text_node_in<'a>(&self, scene: &'a Node) -> Option<&'a Node> {
        self.node_in(scene)
            .filter(|node| self.document_revision == node.text_document_revision())
    }

    pub(crate) fn node_at<'a>(&self, scene: &'a Node, path: &[usize]) -> Option<&'a Node> {
        let node = scene.at_path(path)?;
        (self.matches_node(node) && self.row_key == scene.row_key_at(path)).then_some(node)
    }

    pub fn text_link_index(&self) -> Option<usize> {
        self.text_link.as_ref().map(|link| link.index)
    }

    pub(crate) fn for_text_link(node: &Node, path: &[usize], index: usize) -> Option<Self> {
        let document = node.link_document()?;
        document.links().get(index)?;
        let mut target = Self::from_node(path.to_vec(), node, true, None);
        target.text_link = Some(TextLinkTarget {
            index,
            document: document.clone(),
        });
        Some(target)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationKey {
    Enter,
    Space,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NavigationKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

pub type SliderKey = NavigationKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSelectionKey {
    Toggle,
    All,
    Clear,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RangeInput {
    pub path: Vec<usize>,
    pub action: RangeAction,
}

#[derive(Debug, PartialEq)]
pub enum WheelAdjustment {
    Pending,
    Range(RangeInput),
    Spin(ControlInput),
}

#[derive(Clone, Debug)]
struct WheelSteps {
    texture: Option<crate::scene_texture_input::Capture>,
    path: Vec<usize>,
    row: Option<RowKey>,
    handle: Option<usize>,
    horizontal: bool,
    is_line: bool,
    remainder: f64,
    time: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ScrollBarUpdate {
    Unchanged,
    ViewportMoved,
    Range(RangeInput),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlInput {
    pub path: Vec<usize>,
    pub action: ControlAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowStackBack {
    None,
    Ambiguous,
    Pop(ControlInput),
}

fn dismiss_overlay(node: &Node) -> ControlAction {
    match node.kind {
        ItemKind::Drawer => ControlAction::Drawer(false),
        ItemKind::PopupWindow => ControlAction::Popup(false),
        _ => ControlAction::Dialog(DialogRole::Reject),
    }
}

fn is_modal_path(layout: &LayoutNode, path: &[usize]) -> bool {
    layout.dialog_paths().iter().any(|modal| modal == path)
}

pub struct SplitResize {
    pub path: Vec<usize>,
    pub weights: Vec<(usize, f32)>,
    pub sizes: Option<Vec<(usize, f32)>>,
}

impl ControlInput {
    #[doc(hidden)]
    pub fn with_row_selection(mut self, scene: &Node, operation: RowSelection) -> Self {
        if let Some(node) = scene.at_path(&self.path)
            && let ControlAction::Select(index) = self.action
        {
            if let Some(action) = tree_row_action(node, index, operation) {
                self.action = action;
            } else if node.table_selection.is_some() {
                self.action =
                    ControlAction::TableSelection(TableSelectionAction::Row { index, operation });
            }
        }
        self
    }
}

#[derive(Clone, Debug)]
struct DialogFocus {
    path: Vec<usize>,
    row_key: Option<RowKey>,
    modal: bool,
    return_focus: Option<Target>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct StackFocusKey {
    path: Vec<usize>,
    row: Option<RowKey>,
    page: usize,
}

#[derive(Clone, Debug)]
struct TableResize {
    target: Target,
    column: usize,
    pointer_x: f32,
    width: f32,
    mirrored: bool,
}

#[derive(Clone, Debug)]
struct TableRowResize {
    target: Target,
    key: RowKey,
    pointer_y: f32,
    height: f32,
}

#[derive(Clone, Debug)]
struct TableColumnMove {
    target: Target,
    column: usize,
    start: Point,
    order: xrack_runtime::TableColumnOrder,
    mirrored: bool,
    claimed: bool,
    scroll_wake: Option<Instant>,
}

#[derive(Clone, Debug)]
struct TableRowMove {
    table: Target,
    from: usize,
    row: xrack_runtime::RowKey,
    stamp: (u64, u64),
    start: Point,
    claimed: bool,
    touch: bool,
    scroll_wake: Option<Instant>,
}

#[derive(Clone, Debug)]
struct SplitDrag {
    target: Target,
    orientation: Orientation,
    mirrored: bool,
    after_pane: usize,
    grab_offset: f32,
    state: Option<xrack_runtime::SplitResizeHandle>,
}

impl SplitDrag {
    fn matches(&self, geometry: &SplitGeometry, handle: &SplitHandle) -> bool {
        geometry.orientation == self.orientation
            && geometry.mirrored == self.mirrored
            && handle.after_pane() == self.after_pane
    }
}

#[derive(Clone, Debug)]
struct WindowMovePress {
    target: Target,
    origin: Point,
}

#[derive(Clone, Debug)]
struct TableEdit {
    target: Target,
    editor_kind: Option<xrack_runtime::TableCellEditor>,
    validation_hint: Option<Node>,
    original: String,
    draft: String,
    history: TextHistory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableEditCommit {
    Kept,
    Unchanged,
    Changed,
    Rejected,
}

pub struct TableEditTarget {
    table: Vec<usize>,
    viewport: ViewportHandle,
    position: TableEditPosition,
}

impl TableEditTarget {
    pub fn scroll_request(&self) -> ScrollRequest {
        ScrollRequest {
            target: self.viewport.clone(),
            action: ScrollAction::ToCell {
                row: self.position.row as i64,
                column: self.position.column as i64,
                horizontal: ScrollAlignment::Contain,
                vertical: ScrollAlignment::Contain,
            },
        }
    }
}

#[derive(Clone, Debug)]
struct SpinDraft {
    text: String,
    mode: SpinDraftMode,
    history: TextHistory,
}

#[derive(Clone, Copy, Debug)]
enum SpinDraftMode {
    Integer(Option<i64>),
    Decimal {
        original: Option<SpinDecimal>,
        separator: char,
    },
}

impl SpinDraftMode {
    fn for_node(node: &Node) -> Self {
        if node.kind == ItemKind::DoubleSpinBox {
            Self::Decimal {
                original: node.number("value").and_then(SpinDecimal::new),
                separator: decimal_separator(node),
            }
        } else {
            Self::Integer(node.int("value"))
        }
    }

    fn separator(self) -> Option<char> {
        match self {
            Self::Decimal { separator, .. } => Some(separator),
            Self::Integer(_) => None,
        }
    }

    fn commit(self, text: &str) -> Option<SpinAction> {
        Some(match self {
            Self::Integer(Some(original)) => SpinAction::CommitIfCurrent {
                original,
                value: text.parse().ok()?,
            },
            Self::Integer(None) => SpinAction::Commit(text.parse().ok()?),
            Self::Decimal {
                original,
                separator,
            } => SpinAction::CommitDecimalIfCurrent {
                original,
                value: SpinDecimal::parse(text, separator)?,
            },
        })
    }

    fn is_current(self, node: &Node) -> bool {
        spin_editable(node)
            && match (self, Self::for_node(node)) {
                (Self::Integer(original), Self::Integer(current)) => {
                    original.is_none() || original == current
                }
                (
                    Self::Decimal {
                        original,
                        separator,
                    },
                    Self::Decimal {
                        original: current,
                        separator: current_separator,
                    },
                ) => original == current && separator == current_separator,
                _ => false,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ScrollTarget {
    path: Vec<usize>,
    orientation: Orientation,
    row_key: Option<RowKey>,
    id: Option<ElementId>,
}

impl ScrollTarget {
    fn matches_node(&self, node: &Node) -> bool {
        self.id.as_ref().map(ElementId::as_str) == node.element_id()
    }

    fn resolve<'a, 'b>(
        &self,
        scene: &'a Node,
        layout: &'b LayoutNode,
    ) -> Option<(&'a Node, &'b LayoutNode)> {
        let item = layout.at_path(&self.path)?;
        let node = scene.interactive_at_path(&self.path)?;
        (item.visible
            && item.enabled
            && item.scroll_on(self.orientation).is_some()
            && self.matches_node(node)
            && scene.row_key_at(&self.path) == self.row_key)
            .then_some((node, item))
    }
}

#[derive(Clone, Debug)]
struct ScrollBarPress {
    target: ScrollTarget,
    source: ItemKind,
    viewport: Option<xrack_runtime::ViewportHandle>,
    reversed: bool,
    grab: Option<f32>,
    touch: bool,
    cancelled: bool,
    start: Point,
    last: Point,
    dragged: bool,
}

impl ScrollBarPress {
    fn node<'a>(&self, scene: &'a Node) -> Option<&'a Node> {
        scene.at_path(&self.target.path).filter(|node| {
            node.kind == self.source
                && self.target.matches_node(node)
                && node.scroll_target() == self.viewport
        })
    }
}

#[derive(Clone, Debug)]
struct ScrollRoute {
    scope: Vec<usize>,
    scope_row: Option<RowKey>,
    scope_id: Option<ElementId>,
    axes: [Option<ScrollTarget>; 2],
    mouse_viewport: bool,
    pan_device: PanDevice,
    surface: Option<Box<crate::scene_texture_input::Capture>>,
}

impl ScrollRoute {
    fn input_scope(&self) -> &[usize] {
        self.surface
            .as_ref()
            .map_or(self.scope.as_slice(), |surface| surface.source_path())
    }
}

#[derive(Clone, Debug)]
struct ScrollGesture {
    route: ScrollRoute,
    motion: DragMotion,
    host_axes: [bool; 2],
    host_boundary: [bool; 2],
    host_scroll: [f32; 4],
    grab: ContactGrab<Hit, ()>,
    window_origin: Point,
    touch_point: Option<Point>,
    popup: (bool, bool),
    menu_pan: Option<MenuPan>,
    choice_pan: Option<ChoicePan>,
    drawer: Option<DrawerSwipe>,
    pages: Vec<PageSwipe>,
    tumbler: Option<TumblerDrag>,
    tab_move: Option<TabDrag>,
    switch: Option<SwitchDrag>,
    swipe_delegate: Option<SwipeDrag>,
    swipe: Option<SwipeRoute>,
    delay_touch: bool,
    table_gesture: Option<PendingTableGesture>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ButtonContactSource {
    Pointer,
    Gesture,
    Key(ActivationKey),
    Scene(i64),
}

#[derive(Clone, Debug)]
struct SceneControlVisual {
    finger: i64,
    target: Target,
    pressed: bool,
    thumb: Option<usize>,
    preview: Option<f64>,
    switch: Option<Box<SceneSwitch>>,
}

#[derive(Clone, Debug)]
struct SceneSwitch {
    drag: SwitchDrag,
    down: Point,
    motion: SwitchMotion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SwitchMotion {
    Tap,
    Drag,
    Reject,
}

impl SceneSwitch {
    fn sample(&mut self, scene: &Node, layout: &LayoutNode, point: Point) {
        if self.motion == SwitchMotion::Tap
            && (point.x - self.down.x).hypot(point.y - self.down.y) >= DRAG_THRESHOLD
        {
            self.motion = if self.drag.accepts_direction(layout, point) {
                SwitchMotion::Drag
            } else {
                SwitchMotion::Reject
            };
        }
        if self.motion == SwitchMotion::Drag {
            self.drag.move_thumb(scene, layout, point);
        }
    }
}

#[derive(Clone, Debug)]
struct ButtonContact {
    source: ButtonContactSource,
    target: Target,
    handle: xrack_runtime::ButtonPressHandle,
}

#[derive(Clone, Debug)]
struct SwitchDrag {
    target: Target,
    start: Point,
    track: Rect,
    travel: f32,
    direction: LayoutDirection,
    initial: bool,
    position: Option<f32>,
    cancelled: bool,
}

impl SwitchDrag {
    fn new(target: Target, node: &Node, item: &LayoutNode, point: Point) -> Option<Self> {
        if !matches!(
            item_paint(node),
            ItemPaint::Toggle(crate::item::ToggleStyle::Switch)
        ) {
            return None;
        }
        let geometry = crate::ToggleGeometry::new(node, item.bounds, item.layout_direction);
        let start = item.map_from_window(point)?;
        let travel = geometry.switch_travel();
        (geometry.indicator.contains(start) && travel > 0.0).then_some(Self {
            target,
            start,
            track: geometry.indicator,
            travel,
            direction: item.layout_direction,
            initial: node.boolean("checked", false),
            position: None,
            cancelled: false,
        })
    }

    fn matches(
        &self,
        node: &Node,
        bounds: Rect,
        direction: LayoutDirection,
        row: Option<RowKey>,
    ) -> bool {
        if !matches!(
            item_paint(node),
            ItemPaint::Toggle(crate::item::ToggleStyle::Switch)
        ) || !self.target.matches_node(node)
            || row != self.target.row_key
            || node.boolean("checked", false) != self.initial
            || direction != self.direction
        {
            return false;
        }
        let geometry = crate::ToggleGeometry::new(node, bounds, direction);
        geometry.indicator == self.track && geometry.switch_travel() == self.travel
    }

    fn is_current(&self, scene: &Node, layout: &LayoutNode) -> bool {
        let path = &self.target.path;
        scene
            .interactive_at_path(path)
            .zip(layout.at_path(path))
            .is_some_and(|(node, item)| {
                valid(&self.target, scene, layout)
                    && self.matches(
                        node,
                        item.bounds,
                        item.layout_direction,
                        scene.row_key_at(path),
                    )
            })
    }

    fn move_thumb(&mut self, scene: &Node, layout: &LayoutNode, point: Point) -> bool {
        if self.cancelled || !self.is_current(scene, layout) {
            self.cancelled = true;
            return self.position.take().is_some();
        }
        let local = layout
            .at_path(&self.target.path)
            .and_then(|item| item.map_from_window(point));
        let position = local.map(|local| {
            let sign = if self.direction == LayoutDirection::RightToLeft {
                -1.0
            } else {
                1.0
            };
            let origin = if self.initial { 1.0 } else { 0.0 };
            (origin + sign * (local.x - self.start.x) / self.travel).clamp(0.0, 1.0)
        });
        let changed = self.position != position;
        self.position = position;
        changed
    }

    fn accepts_direction(&self, layout: &LayoutNode, point: Point) -> bool {
        layout
            .at_path(&self.target.path)
            .and_then(|item| item.map_from_window(point))
            .is_some_and(|point| (point.x - self.start.x).abs() > (point.y - self.start.y).abs())
    }

    fn finish(&self, scene: &Node, layout: &LayoutNode) -> Option<ControlInput> {
        let position = self.position?;
        let checked = position > 0.5 || position == 0.5 && self.initial;
        (checked != self.initial && self.is_current(scene, layout)).then(|| ControlInput {
            path: self.target.path.clone(),
            action: ControlAction::SetSwitch(checked),
        })
    }
}

#[derive(Clone, Debug)]
struct PendingTableGesture {
    drag: PendingTableAction,
    deadline: Option<Instant>,
}

#[derive(Clone, Debug)]
enum PendingTableAction {
    Select(crate::table_drag_selection::TableDragSelection),
    Move(TableRowMove),
}

#[derive(Clone, Debug)]
enum SwipeRoute {
    Pending(Vec<SwipeTarget>),
    Captured(SwipeTarget),
    Cancelled,
}

impl SwipeRoute {
    fn cancel(self) -> Option<SwipeDelivery> {
        match self {
            Self::Captured(target) => Some(target.delivery(SwipePhase::Cancelled)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct SwipePagePosition {
    index: usize,
    identity: PageIdentity,
}

impl SwipePagePosition {
    fn from_view(view: &Node, index: usize) -> Option<Self> {
        let node = group_item(view, index)?;
        Some(Self {
            index,
            identity: PageIdentity::of(node, index),
        })
    }

    fn matches(&self, view: &Node) -> bool {
        group_item(view, self.index)
            .is_some_and(|node| PageIdentity::of(node, self.index) == self.identity)
    }
}

#[derive(Clone, Debug)]
struct PageSwipe {
    target: ScrollTarget,
    current: SwipePagePosition,
    previous: Option<SwipePagePosition>,
    next: Option<SwipePagePosition>,
    mirrored: bool,
    start: Point,
    bounds: Rect,
    threshold: f32,
}

impl PageSwipe {
    fn along_and_across(&self, vector: Point) -> (f32, f32) {
        match self.target.orientation {
            Orientation::Horizontal => (vector.x, vector.y.abs()),
            Orientation::Vertical => (vector.y, vector.x.abs()),
        }
    }

    fn movement(&self, point: Point) -> (f32, f32) {
        self.along_and_across(Point {
            x: self.start.x - point.x,
            y: self.start.y - point.y,
        })
    }

    fn release_distance(
        &self,
        distance: f32,
        item: &LayoutNode,
        velocity: Option<(Point, Point)>,
    ) -> f32 {
        const MIN_FLICK_SPEED: f32 = 480.0;
        const PROJECTION_SECONDS: f32 = 0.10;

        let magnitude = distance.abs();
        let Some((smoothed, latest)) = velocity else {
            return magnitude;
        };
        let Some(latest) = item.map_delta_from_window(latest) else {
            return magnitude;
        };
        let (along, across) = self.along_and_across(latest);
        if along.abs() < MIN_FLICK_SPEED || along.abs() <= across {
            return magnitude;
        }

        let signed = along * distance.signum();
        let velocity = if signed < 0.0 {
            // A clear reversal takes effect before the smoothed velocity catches up.
            signed
        } else {
            let Some(smoothed) = item.map_delta_from_window(smoothed) else {
                return magnitude;
            };
            let (along, across) = self.along_and_across(smoothed);
            let forward = along * distance.signum();
            if forward < MIN_FLICK_SPEED || forward <= across {
                return magnitude;
            }
            signed.min(forward)
        };
        magnitude + (velocity * PROJECTION_SECONDS).clamp(-self.threshold, self.threshold)
    }

    fn destination(&self, physical_forward: bool) -> Option<&SwipePagePosition> {
        if physical_forward != self.mirrored {
            self.next.as_ref()
        } else {
            self.previous.as_ref()
        }
    }

    fn view<'a, 'b>(
        &self,
        scene: &'a Node,
        layout: &'b LayoutNode,
    ) -> Option<(&'a Node, &'b LayoutNode)> {
        let path = &self.target.path;
        let view = scene.interactive_at_path(path)?;
        let item = layout.at_path(path)?;
        (matches!(item_paint(view), ItemPaint::SwipeView)
            && self.target.matches_node(view)
            && view.boolean("interactive", true)
            && view.orientation() == self.target.orientation
            && self.mirrored == swipe_view_mirrored(view, item)
            && item.bounds == self.bounds
            && item.visible
            && item.enabled
            && scene.row_key_at(path) == self.target.row_key
            && group_index(view) == Some(self.current.index)
            && self.current.matches(view))
        .then_some((view, item))
    }

    fn live_destination(&self, view: &Node, forward: bool) -> Option<&SwipePagePosition> {
        let destination = self.destination(forward)?;
        (destination.matches(view)
            && swipe_neighbor(view, self.current.index, forward != self.mirrored)
                == Some(destination.index))
        .then_some(destination)
    }

    fn action(
        self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
        velocity: Option<(Point, Point)>,
    ) -> Option<ControlInput> {
        let (view, item) = self.view(scene, layout)?;
        let (distance, across) = self.movement(item.map_from_window(point)?);
        let index = self.live_destination(view, distance > 0.0)?.index;
        (distance.abs() >= self.threshold * 0.25
            && distance.abs() > across
            && self.release_distance(distance, item, velocity) >= self.threshold)
            .then_some(ControlInput {
                path: self.target.path,
                action: ControlAction::Select(index),
            })
    }
}

#[derive(Debug)]
struct SwipePreviewLease(SwipePreviewHandle);

impl Drop for SwipePreviewLease {
    fn drop(&mut self) {
        self.0.clear();
    }
}

#[derive(Clone, Debug)]
struct SystemBackMotion {
    path: Vec<usize>,
    revision: u64,
    displacement: f32,
    lease: Rc<SwipePreviewLease>,
}

#[derive(Clone, Debug)]
struct SystemBackRelease {
    path: Vec<usize>,
    revision: u64,
    displacement: f32,
    preview: SwipePreviewHandle,
    commit: bool,
}

#[derive(Clone, Debug)]
struct SwipePageMotion {
    page: PageSwipe,
    lease: Rc<SwipePreviewLease>,
    fraction: f32,
    duration: Duration,
    settling: Option<(Instant, f32)>,
    wake: Option<Instant>,
}

impl SwipePageMotion {
    fn settle(&mut self, now: Instant, interval: Duration) {
        self.settling.get_or_insert((now, self.fraction));
        self.wake.get_or_insert(now + interval);
    }

    fn advance(&mut self, now: Instant, interval: Duration) -> bool {
        if interval.is_zero() && self.wake.is_some_and(|wake| now <= wake) {
            return false;
        }
        let Some((start, from)) = self.settling else {
            return false;
        };
        let elapsed = now.saturating_duration_since(start);
        let remaining = (1.0 - elapsed.as_secs_f32() / self.duration.as_secs_f32()).max(0.0);
        self.fraction = from * remaining.powi(3);
        self.wake = (elapsed < self.duration).then(|| now + interval);
        true
    }

    fn is_current(&self, scene: &Node, layout: &LayoutNode) -> bool {
        self.page.view(scene, layout).is_some_and(|(view, _)| {
            view.int("transition-duration").unwrap_or_default() > 0
                && view
                    .swipe_preview_handle()
                    .is_some_and(|handle| handle == self.lease.0)
                && self
                    .page
                    .live_destination(view, self.fraction > 0.0)
                    .is_some()
        })
    }
}

pub(crate) fn navigation_axis(
    vertical: bool,
    direction: LayoutDirection,
) -> (NavigationKey, NavigationKey) {
    if vertical {
        (NavigationKey::Up, NavigationKey::Down)
    } else if direction == LayoutDirection::RightToLeft {
        (NavigationKey::Right, NavigationKey::Left)
    } else {
        (NavigationKey::Left, NavigationKey::Right)
    }
}

fn swipe_view_mirrored(view: &Node, item: &LayoutNode) -> bool {
    view.orientation() == Orientation::Horizontal
        && item.layout_direction == LayoutDirection::RightToLeft
}

fn swipe_neighbor(view: &Node, current: usize, forward: bool) -> Option<usize> {
    if forward {
        (current + 1..view.children.len()).find(|&index| group_item(view, index).is_some())
    } else {
        (0..current)
            .rev()
            .find(|&index| group_item(view, index).is_some())
    }
}

/// Resolve a physical navigation direction against the currently available pages.
pub fn swipe_view_selection(view: &Node, item: &LayoutNode, key: NavigationKey) -> Option<usize> {
    if !matches!(item_paint(view), ItemPaint::SwipeView)
        || !view.boolean("interactive", true)
        || !item.enabled
        || !item.visible
    {
        return None;
    }
    let current = group_index(view)?;
    let eligible = |&index: &usize| group_item(view, index).is_some();
    let index = match (key, view.orientation()) {
        (NavigationKey::Home, _) => (0..view.children.len()).find(eligible),
        (NavigationKey::End, _) => (0..view.children.len()).rev().find(eligible),
        (NavigationKey::Left, Orientation::Horizontal) => {
            swipe_neighbor(view, current, swipe_view_mirrored(view, item))
        }
        (NavigationKey::Right, Orientation::Horizontal) => {
            swipe_neighbor(view, current, !swipe_view_mirrored(view, item))
        }
        (NavigationKey::Up, Orientation::Vertical) => swipe_neighbor(view, current, false),
        (NavigationKey::Down, Orientation::Vertical) => swipe_neighbor(view, current, true),
        _ => None,
    }?;
    (index != current).then_some(index)
}

#[derive(Clone, Debug)]
struct DrawerSwipe {
    path: Vec<usize>,
    row_key: Option<RowKey>,
    id: Option<ElementId>,
    edge: DrawerEdge,
    open: bool,
    start: Point,
    threshold: f32,
    viewport: Rect,
    panel: Rect,
    reveal: Option<f32>,
}

impl DrawerSwipe {
    fn movement(&self, point: Point) -> (f32, f32) {
        let x = point.x - self.start.x;
        let y = point.y - self.start.y;
        let (inward, across) = match self.edge {
            DrawerEdge::Left => (x, y),
            DrawerEdge::Right => (-x, y),
            DrawerEdge::Top => (y, x),
            DrawerEdge::Bottom => (-y, x),
        };
        (if self.open { -inward } else { inward }, across.abs())
    }

    fn matches(&self, node: &Node, row: Option<RowKey>, viewport: Rect, panel: Rect) -> bool {
        node.element_id() == self.id.as_ref().map(ElementId::as_str)
            && node.drawer_edge() == self.edge
            && node.boolean("open", false) == self.open
            && row == self.row_key
            && viewport == self.viewport
            && panel == self.panel
    }

    fn current<'a>(
        &self,
        scene: &'a Node,
        layout: &LayoutNode,
        modal: Option<&[usize]>,
    ) -> Option<&'a Node> {
        let action = ControlAction::Drawer(!self.open);
        let node = scene.control_target(&self.path, action)?;
        let viewport = crate::window_safe_area(scene, layout.bounds);
        (modal == self.open.then_some(self.path.as_slice())
            && layout.drawer_paths().contains(&self.path)
            && self.matches(
                node,
                scene.row_key_at(&self.path),
                viewport,
                modal::drawer_bounds(node, viewport),
            ))
        .then_some(node)
    }

    fn update(&mut self, point: Point) -> bool {
        let (distance, _) = self.movement(point);
        let span = modal::drawer_extent(self.edge, self.panel);
        let travelled = (distance / span).clamp(0.0, 1.0);
        let reveal = if self.open {
            1.0 - travelled
        } else {
            travelled
        };
        self.reveal.replace(reveal) != Some(reveal)
    }

    fn action(self, point: Point) -> Option<ControlInput> {
        let (distance, across) = self.movement(point);
        (distance >= self.threshold && distance >= across).then_some(ControlInput {
            path: self.path,
            action: ControlAction::Drawer(!self.open),
        })
    }
}

#[derive(Clone, Debug)]
struct ScrollFling {
    route: ScrollRoute,
    motion: FlingMotion,
    transformed: bool,
    host_axes: [bool; 2],
}

enum ScrollInput<'a> {
    Wheel,
    Pan {
        device: PanDevice,
        owners: &'a mut MotionOwners,
        flicking: bool,
        yields_to_host: bool,
        touch_scene: Option<&'a Node>,
    },
}

#[derive(Clone, Copy, Default)]
struct AxisMotion {
    remaining: f32,
    bounded: bool,
    elastic: bool,
    dismiss_keyboard: bool,
    host_scroll: Option<(f32, f32)>,
}

impl AxisMotion {
    fn changed(self) -> bool {
        self.bounded || self.elastic
    }
}

#[derive(Clone, Debug)]
struct EditorClick {
    target: Target,
    count: u8,
    sample: (Point, Instant),
}

#[derive(Clone, Debug)]
struct TextSelectionScroll {
    target: Target,
    point: Point,
    touch_origin: Option<Point>,
    due: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct Interaction {
    source_generation: u64,
    pub hovered: Option<Target>,
    pub focused: Option<Target>,
    focus_reason: xrack_runtime::FocusReason,
    pub pressed: Option<Target>,
    scene_texture_pointer: Option<crate::scene_texture_input::Projection>,
    pressed_scene_texture: Option<crate::scene_texture_input::Capture>,
    scene_controls: Vec<SceneControlVisual>,
    drag: Option<crate::drag::DragSession>,
    file_drag: crate::file_drop::FileDrag,
    hovered_scroll_bar: Option<ScrollTarget>,
    scroll_bar_press: Option<ScrollBarPress>,
    scroll_gesture: Option<ScrollGesture>,
    scroll_keyboard_dismissal: bool,
    display_synchronized_scroll: bool,
    swipe_events: Vec<SwipeDelivery>,
    tumbler_wheel: Option<TumblerWheel>,
    tumbler_flick: Option<TumblerFlick>,
    wheel_steps: Option<WheelSteps>,
    scroll_fling: Option<ScrollFling>,
    host_fling_handoff: Option<[f32; 4]>,
    viewport_motion: MotionState,
    overscroll: Overscroll,
    floating_keyboard: Option<Rect>,
    keyboard_avoidance: Option<(Vec<usize>, f32)>,
    system_back: Option<SystemBackMotion>,
    system_back_release: Option<SystemBackRelease>,
    key_pressed: Option<(ActivationKey, Target)>,
    key_standard_button: Option<StandardButtonKind>,
    delay_hold: Option<DelayHold>,
    button_hold: Option<ButtonHold>,
    published_button_presses: Vec<xrack_runtime::ButtonPressHandle>,
    button_contacts: Vec<ButtonContact>,
    button_press_events: Vec<(ButtonContact, &'static str)>,
    pointer_activation_claimed: bool,
    key_activation_claimed: Option<ActivationKey>,
    range_keys: BTreeMap<SliderKey, Target>,
    range_pointer: RangePointerMotion,
    slider_fraction: Option<f64>,
    range_position_handle: Option<xrack_runtime::RangePositionHandle>,
    touch_range: bool,
    spin_pressed: Option<SpinAction>,
    spin_draft: Option<SpinDraft>,
    choice: Option<ChoicePopup>,
    search_query: Option<String>,
    choice_typeahead: Typeahead,
    list_typeahead: Typeahead,
    pub(crate) list_composition: Option<(u64, Target)>,
    custom_composition: Option<(u64, edit::CustomEditContext)>,
    painted_combo_completion: Option<ComboCompletion>,
    dismissed_combo_draft: Option<String>,
    menu: Option<MenuPopup>,
    touch_selection_handles: Option<Target>,
    // None when idle. A collapsed handle moves the caret without extending
    // the selection, including when the drag continues during autoscroll.
    touch_drag_selecting: Option<bool>,
    pending_shortcut: Option<PendingShortcut>,
    pointer: Option<Point>,
    press_origin: Option<Point>,
    tooltip: TooltipState,
    hovered_radio: Option<(String, String)>,
    pressed_radio: Option<(String, String)>,
    hovered_list_row: Option<ListRowHit>,
    pressed_list_row: Option<ListRowHit>,
    hovered_tree_indicator: bool,
    pressed_tree_indicator: bool,
    hovered_table_column: Option<usize>,
    pressed_table_column: Option<usize>,
    hovered_body_column: Option<usize>,
    pressed_body_column: Option<usize>,
    hovered_control_part: Option<ControlAction>,
    pressed_control_part: Option<ControlAction>,
    hovered_standard_button: Option<StandardButtonKind>,
    pressed_standard_button: Option<StandardButtonKind>,
    hovered_table_grip: Option<(usize, f32, bool)>,
    hovered_table_row_grip: Option<(RowKey, f32)>,
    table_resize: Option<TableResize>,
    table_row_resize: Option<TableRowResize>,
    table_column_move: Option<TableColumnMove>,
    table_row_move: Option<TableRowMove>,
    table_drag_selection: Option<crate::table_drag_selection::TableDragSelection>,
    split_drag: Option<SplitDrag>,
    split_hover: Option<(xrack_runtime::SplitResizeHandle, usize)>,
    table_edit: Option<TableEdit>,
    last_table_click: Option<(Target, Instant)>,
    editor_press: Option<EditorClick>,
    last_editor_click: Option<EditorClick>,
    text_selection_scroll: Option<TextSelectionScroll>,
    pub editor: Option<TextEdit>,
    persistent_editor: Option<PersistentEditor>,
    retained_selections: Vec<RetainedSelection>,
    editor_window_inactive: bool,
    history: EditHistories,
    scroll_offsets: BTreeMap<Vec<usize>, f32>,
    horizontal_scroll_offsets: BTreeMap<Vec<usize>, f32>,
    page_viewports: page_scroll::History,
    scroll_selections: BTreeMap<Vec<usize>, ScrollSelection>,
    tree_scroll_roots: BTreeMap<Vec<usize>, (i64, Option<RowKey>)>,
    pub(crate) scroll_anchors: BTreeMap<Vec<usize>, ListAnchor>,
    pub(crate) user_scroll_changes: Vec<UserScrollChange>,
    pub(crate) refresh_request: Option<ViewportHandle>,
    text_offsets: BTreeMap<Vec<usize>, (Option<RowKey>, Point)>,
    dialogs: Vec<DialogFocus>,
    stack_focus: BTreeMap<StackFocusKey, Target>,
    swipe_page_motion: Option<SwipePageMotion>,
    reduce_motion: bool,
    swipe_commit: Option<(PageSwipe, f32)>,
    page_focus: crate::focus_scope::PageFocusHistory,
    calendar_page_focus: Option<CalendarPageFocus>,
    scope_focus: crate::focus_scope::FocusHistory,
    transitioning_stacks: BTreeSet<Vec<usize>>,
    pointer_on_stack_slide: bool,
    window_move_press: Option<WindowMovePress>,
    dialog_backdrop: Option<Vec<usize>>,
}

#[derive(Clone, Debug)]
struct CalendarPageFocus {
    from: Target,
    view: Target,
    viewport: Option<ViewportHandle>,
    order: (u64, u64),
    index: usize,
}

#[derive(Clone, Debug)]
struct PersistentEditor {
    target: Target,
    focus: Option<xrack_runtime::FocusTarget>,
    text: String,
    document: Option<xrack_runtime::StyledText>,
    password: bool,
}

impl PersistentEditor {
    fn new(target: &Target, node: &Node) -> Self {
        let mut target = target.clone();
        target.text_link = None;
        Self {
            target,
            focus: node.focus_target().cloned(),
            text: text_input_value(node).to_owned(),
            document: node.editable_styled_text().cloned(),
            password: node.is_password(),
        }
    }

    fn same_target(&self, target: &Target) -> bool {
        self.target.path == target.path
            && self.target.row_key == target.row_key
            && self.target.element_id() == target.element_id()
            && self.target.focus_target_id == target.focus_target_id
    }

    fn handle(&self) -> Option<FocusHandle> {
        self.focus.as_ref()?.resolve()
    }

    fn matches(&self, node: &Node) -> bool {
        node.boolean("persistent-selection", false)
            && self.target.document_revision == node.text_document_revision()
            && (is_text_input(node.kind) || combo_editable(node) || node.selectable_styled_text())
            && self.focus.as_ref() == node.focus_target()
            && node.is_password() == self.password
            && self.document.as_ref() == node.editable_styled_text()
            && text_input_value(node) == self.text
    }
}

#[derive(Clone, Debug)]
struct RetainedSelection {
    source: PersistentEditor,
    editor: TextEdit,
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    None,
    Blocked(Vec<usize>),
    SceneTexture(Vec<usize>, crate::scene_texture_input::ViewportUiHit),
    StackSlide,
    WindowMove(Target),
    Target(Target),
    ControlPart(Target, ControlAction),
    ScrollBar(ScrollTarget),
    TableRowGrip(Target, usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitPurpose {
    Button(xrack_runtime::PointerButton),
    Hover,
    Gesture(ItemKind),
}

pub(crate) fn focusable(node: &Node) -> bool {
    item(node.kind).focusable(node)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ListRowHit {
    index: usize,
    view_id: Option<ElementId>,
    view_focus: Option<xrack_runtime::FocusTargetId>,
    view_mount: Option<xrack_runtime::MountedItemId>,
}

fn list_row(scene: &Node, target: &Target) -> Option<ListRowHit> {
    let (&slot, parent) = target.path.split_last()?;
    let list = scene.at_path(parent)?;
    let index = list.row_for_slot(slot)?;
    (list.children.get(slot)?.kind == ItemKind::ListRow).then(|| ListRowHit {
        index,
        view_id: ElementId::of(list),
        view_focus: list.focus_target_id(),
        view_mount: list.mounted_item().map(xrack_runtime::MountedItem::id),
    })
}

fn table_cell_row<'a>(scene: &Node, path: &'a [usize]) -> Option<(&'a [usize], usize)> {
    let [table @ .., slot, 0, _] = path else {
        return None;
    };
    let cell = scene.at_path(path)?;
    ((matches!(item_paint(cell), ItemPaint::Cell { tree: false })
        || cell.boolean("table-editor", false))
        && scene.at_path(table)?.kind == ItemKind::TableView)
        .then_some((table, *slot))
}

fn table_cell_target(
    scene: &Node,
    layout: &LayoutNode,
    table: &[usize],
    row: usize,
    column: usize,
) -> Option<Target> {
    let view = scene.interactive_at_path(table)?;
    let list = view.list?;
    if !matches!(item_paint(view), ItemPaint::TableView) || row >= list.row_count {
        return None;
    }
    let slot = view.slot_for_row(row)?;
    let mut path = table.to_vec();
    path.extend([slot, 0, column]);
    crate::focus_scope::target_at(scene, layout, &path)
}

fn list_item_delegate_row<'a>(scene: &Node, path: &'a [usize]) -> Option<(&'a [usize], usize)> {
    let [view @ .., slot, 0] = path else {
        return None;
    };
    (scene.at_path(path)?.is_item_delegate()
        && matches!(
            scene.at_path(view)?.kind,
            ItemKind::ListView | ItemKind::GridView
        ))
    .then_some((view, *slot))
}

fn tab_close_identity(scene: &Node, path: &[usize]) -> Option<(xrack_runtime::TabClose, String)> {
    let (&index, parent) = path.split_last()?;
    let request = scene.at_path(parent)?.tab_close(index)?;
    let value = scene.at_path(path)?.text("value").unwrap_or("");
    Some((request, value.to_owned()))
}

fn tree_indicator_hit(node: &Node, item: &LayoutNode, point: Point) -> bool {
    node.boolean("tree-has-children", false)
        && item.contains_clip_point(point)
        && TreeRowGeometry::for_layout(node, item)
            .zip(item.map_from_window(point))
            .is_some_and(|(tree, point)| tree.indicator.contains(point))
}

fn tree_cell_row<'a>(scene: &Node, path: &'a [usize]) -> Option<(&'a [usize], usize)> {
    let cell = scene.at_path(path)?;
    if !matches!(item_paint(cell), ItemPaint::Cell { tree: true })
        && !cell.boolean("table-editor", false)
    {
        return None;
    }
    (0..path.len()).rev().find_map(|depth| {
        let parent = &path[..depth];
        let tree = scene.at_path(parent)?;
        let slot = path[depth];
        (crate::item::layout(tree) == ItemLayout::Rows(RowLayout::Tree)
            && path.get(depth + 1) == Some(&0)
            && tree.children.get(slot)?.kind == ItemKind::ListRow)
            .then_some((parent, slot))
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ScrollSelection {
    TabBar(Option<usize>, Orientation, LayoutDirection, u32),
    List(Option<usize>, usize),
}

impl ScrollSelection {
    fn new(node: &Node, columns: usize, direction: LayoutDirection, text_scale: f32) -> Self {
        let selection = scroll_selection(node);
        if matches!(
            node.kind.behavior(),
            xrack_runtime::ControlBehavior::TabGroup
        ) {
            let orientation = node.orientation();
            let direction = if orientation == Orientation::Horizontal {
                direction
            } else {
                LayoutDirection::LeftToRight
            };
            Self::TabBar(selection, orientation, direction, text_scale.to_bits())
        } else {
            Self::List(selection, columns)
        }
    }
}

pub(crate) fn scroll_selection(node: &Node) -> Option<usize> {
    if matches!(
        node.kind.behavior(),
        xrack_runtime::ControlBehavior::TabGroup
    ) {
        group_index(node)
    } else {
        let index = usize::try_from(ListMetrics::selection(node)?).ok()?;
        (index < node.list?.row_count).then_some(index)
    }
}

fn current_list_slot(node: &Node) -> Option<usize> {
    let index = usize::try_from(ListMetrics::selection(node)?).ok()?;
    node.slot_for_row(index)
}

fn table_hit_row<'a>(scene: &Node, path: &'a [usize]) -> Option<(&'a [usize], usize)> {
    if let Some(cell) = table_cell_row(scene, path) {
        return Some(cell);
    }
    let (&slot, table) = path.split_last()?;
    (scene.at_path(path)?.kind == ItemKind::ListRow
        && scene.at_path(table)?.kind == ItemKind::TableView)
        .then_some((table, slot))
}

impl crate::FileDropScope {
    /// Resolve a text drop with the same occlusion and transforms as a pointer press.
    #[doc(hidden)]
    pub fn text_target(&self, scene: &Node, layout: &LayoutNode, point: Point) -> Option<Target> {
        let (target, node) = self.text_at(scene, layout, point)?;
        (!node.text_read_only()).then_some(target)
    }

    #[doc(hidden)]
    pub fn text_drag_source(
        &self,
        scene: &Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<Target> {
        let (target, node) = self.text_at(scene, layout, point)?;
        (!node.is_password()).then_some(target)
    }

    fn text_at<'a>(
        &self,
        scene: &'a Node,
        layout: &LayoutNode,
        point: Point,
    ) -> Option<(Target, &'a Node)> {
        if self.blocked || self.text_composing {
            return None;
        }
        let scope = self.scope_at(layout, point);
        let (node, item) = scene.at_path(scope).zip(layout.at_path(scope))?;
        let Hit::Target(mut target) = hit(
            node,
            item,
            point,
            &mut scope.to_vec(),
            &self.transitions,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary),
        ) else {
            return None;
        };
        if !target.focusable
            || self
                .swiping
                .as_ref()
                .is_some_and(|path| target.path.starts_with(path))
        {
            return None;
        }
        target.row_key = scene.row_key_at(&target.path);
        let node = scene.interactive_at_path(&target.path)?;
        if !valid(&target, scene, layout) {
            return None;
        }
        if matches!(item_paint(node), ItemPaint::SearchEntry) || combo_editable(node) {
            let item = layout.at_path(&target.path)?;
            let part = if matches!(item_paint(node), ItemPaint::SearchEntry) {
                SearchGeometry::for_layout(item).entry
            } else {
                ComboGeometry::for_control(node, item.bounds, item.layout_direction).entry
            };
            part.contains(item.map_from_window(point)?)
                .then_some((target, node))
        } else {
            is_text_input(node.kind).then_some((target, node))
        }
    }
}

pub(crate) fn pointer_range_action(
    node: &Node,
    fraction: f64,
) -> (Option<f64>, Option<RangeAction>) {
    let live = node.boolean("live", true);
    (
        (!live || SliderRange::from_node(node).snap_mode() == ScrollSnapMode::OnRelease)
            .then_some(fraction),
        live.then_some(RangeAction::SetFraction(fraction)),
    )
}

pub(crate) fn scene_control_live(target: &Target, scene: &Node, layout: &LayoutNode) -> bool {
    target
        .node_in(scene)
        .zip(layout.at_path(&target.path))
        .is_some_and(|(node, item)| target.focusable == focusable(node) && eligible(node, item))
}

pub(crate) fn valid(target: &Target, scene: &Node, layout: &LayoutNode) -> bool {
    valid_item(target, scene, layout).is_some()
}

pub(crate) fn valid_item<'a, 'b>(
    target: &Target,
    scene: &'a Node,
    layout: &'b LayoutNode,
) -> Option<ItemRef<'a, 'b>> {
    if !crate::scene_texture_input::focus_allowed(scene, layout, &target.path) {
        return None;
    }
    let node = target.node_in(scene)?;
    let layout = layout.at_path(&target.path)?;
    let eligible = if let Some(link) = &target.text_link {
        layout.visible
            && layout.enabled
            && node.link_document() == Some(&link.document)
            && (layout.editor_links().is_some()
                || layout
                    .text_link_regions()
                    .any(|(index, _)| index == link.index))
    } else {
        target.focusable == focusable(node) && eligible(node, layout)
    };
    eligible.then_some(ItemRef { node, layout })
}

fn context_menu_area<'a>(
    scene: &'a Node,
    path: &'a [usize],
    scope: &[usize],
) -> Option<(&'a [usize], &'a Node, usize)> {
    (scope.len()..=path.len()).rev().find_map(|depth| {
        let path = &path[..depth];
        let area = scene
            .interactive_at_path(path)
            .filter(|node| node.kind == ItemKind::ContextMenuArea)?;
        let menu = area
            .children
            .iter()
            .position(|child| menu_role(child) == Some(MenuRole::Menu) && child.is_visible())?;
        Some((path, area, menu))
    })
}

fn split_target<'a, 'b>(
    target: &'a Target,
    scene: &Node,
    layout: &'b LayoutNode,
) -> Option<(&'a [usize], &'b SplitGeometry, &'b SplitHandle)> {
    if scene.at_path(&target.path)?.kind != ItemKind::SplitHandle || !valid(target, scene, layout) {
        return None;
    }
    let (&slot, path) = target.path.split_last()?;
    let geometry = layout.at_path(path)?.split.as_deref()?;
    Some((path, geometry, geometry.handle(slot)?))
}

fn pending_scroll_offset(
    item: &LayoutNode,
    offsets: &BTreeMap<Vec<usize>, f32>,
    path: &[usize],
    axis: Orientation,
) -> Option<f32> {
    if let Some(renderer) = item.nested_list_renderer() {
        item.bound_offset(axis).or_else(|| renderer.offset(axis))
    } else {
        offsets.get(path).copied()
    }
}

fn store_scroll_offset(
    item: &LayoutNode,
    offsets: &mut BTreeMap<Vec<usize>, f32>,
    path: &[usize],
    axis: Orientation,
    offset: f32,
) {
    if let Some(renderer) = item.nested_list_renderer() {
        renderer.set_offset(axis, offset);
    } else {
        offsets.insert(path.to_vec(), offset);
    }
}

pub(crate) fn moved_row_target(
    target: &Target,
    scene: &Node,
    layout: &LayoutNode,
) -> Option<Target> {
    let key = target.row_key?;
    if key.has_view_scope() {
        fn find(node: &Node, target: &Target, path: &mut Vec<usize>) -> Option<Target> {
            if matches!(
                node.kind,
                ItemKind::ListRow
                    | ItemKind::TabButton
                    | ItemKind::Tab
                    | ItemKind::StackItem
                    | ItemKind::SwipePage
            ) && node.routing_row_key() == target.row_key
            {
                let suffix = target.path.get(path.len()..)?;
                let mut moved = target.clone();
                moved.path = path.iter().copied().chain(suffix.iter().copied()).collect();
                return Some(moved);
            }
            if path.len() >= target.path.len() {
                return None;
            }
            node.materialized_children().find_map(|(slot, child)| {
                path.push(slot);
                let found = find(child, target, path);
                path.pop();
                found
            })
        }
        return find(scene, target, &mut Vec::new()).filter(|moved| valid(moved, scene, layout));
    }
    for depth in (0..target.path.len()).rev() {
        let Some(node) = scene.at_path(&target.path[..depth]) else {
            continue;
        };
        if node.kind == ItemKind::DynamicContainer {
            let (slot, _) = node
                .materialized_children()
                .find(|(_, child)| child.dynamic_mount_key() == Some(key))?;
            let mut moved = target.clone();
            moved.path[depth] = slot;
            return valid(&moved, scene, layout).then_some(moved);
        }
        if !matches!(
            node.kind,
            ItemKind::ListView
                | ItemKind::GridView
                | ItemKind::StandardListView
                | ItemKind::TableView
                | ItemKind::TreeView
                | ItemKind::TabBar
                | ItemKind::TabWidget
                | ItemKind::StackLayout
                | ItemKind::SwipeView
        ) {
            continue;
        }
        let slot = node
            .children
            .iter()
            .position(|row| row.routing_row_key() == Some(key))?;
        let mut moved = target.clone();
        moved.path[depth] = slot;
        return valid(&moved, scene, layout).then_some(moved);
    }
    None
}

fn focus_hitbox(node: &Node, layout: &LayoutNode) -> Option<Rect> {
    if !layout.enabled {
        return None;
    }
    let control = item(node.kind);
    if !control.focusable(node)
        && !matches!(
            control.hit_behavior(node),
            HitBehavior::TouchArea | HitBehavior::ProxyTarget
        )
    {
        return None;
    }
    control.focus_bounds(ItemRef { node, layout })
}

pub(crate) fn eligible(node: &Node, layout: &LayoutNode) -> bool {
    focus_hitbox(node, layout).is_some_and(|bounds| {
        let clipped = layout.clip_rect(bounds);
        clipped.width > 0.0 && clipped.height > 0.0
    })
}

pub(crate) fn focus_reachable(
    target: &Target,
    scene: &Node,
    layout: &LayoutNode,
    allow_reveal: bool,
) -> bool {
    valid(target, scene, layout)
        || allow_reveal
            && target.text_link.is_none()
            && target
                .node_in(scene)
                .zip(layout.at_path(&target.path))
                .is_some_and(|(node, item)| {
                    target.focusable == focusable(node)
                        && focus_hitbox(node, item).is_some_and(|rect| {
                            crate::viewport::plan_focus_scroll(scene, layout, &target.path, rect)
                                .is_some_and(|plan| !plan.is_empty())
                        })
                })
}

fn scroll_target_visible(item: &LayoutNode) -> bool {
    let clip = item.clip_rect(item.bounds);
    item.visible && item.enabled && clip.width > 0.0 && clip.height > 0.0
}

fn primary_vertical_viewport(
    node: &Node,
    item: &LayoutNode,
    path: &mut Vec<usize>,
    transitions: &BTreeSet<Vec<usize>>,
    primary: &mut Option<(f32, Vec<usize>)>,
) {
    if !item.visible || !item.enabled || transitions.contains(path) {
        return;
    }
    if item
        .scroll_on(Orientation::Vertical)
        .is_some_and(|scroll| scroll.max_offset > 0.0)
        && scroll_target_visible(item)
    {
        let bounds = item.visible_window_bounds(item.bounds);
        let area = bounds.width * bounds.height;
        if area > 0.0 && primary.as_ref().is_none_or(|(best, _)| area > *best) {
            *primary = Some((area, path.clone()));
        }
        return;
    }
    for (index, child, child_layout) in item.children_in_scene_order(node) {
        if !is_window_overlay(child.kind) {
            path.push(index);
            primary_vertical_viewport(child, child_layout, path, transitions, primary);
            path.pop();
        }
    }
}

fn first_editable_tree_cell<'a>(
    node: &'a Node,
    layout: &LayoutNode,
    path: &mut Vec<usize>,
) -> Option<&'a Node> {
    if !layout.enabled || !layout.visible || node.list.is_some() {
        return None;
    }
    if editable_table_cell(node) && eligible(node, layout) {
        return Some(node);
    }
    for (index, child, item) in layout.children_in_scene_order(node) {
        path.push(index);
        if let Some(cell) = first_editable_tree_cell(child, item, path) {
            return Some(cell);
        }
        path.pop();
    }
    None
}

fn group_targets(
    node: &Node,
    layout: &LayoutNode,
    path: &[usize],
    include_clipped: bool,
) -> impl Iterator<Item = (usize, Target)> {
    let scrollable_tabs = matches!(
        node.kind.behavior(),
        xrack_runtime::ControlBehavior::TabGroup
    ) && scroll_target_visible(layout);
    node.children
        .iter()
        .zip(&layout.children)
        .enumerate()
        .filter_map(move |(index, (child, item))| {
            let usable = if include_clipped || scrollable_tabs {
                focus_hitbox(child, item).is_some_and(|rect| rect.width > 0.0 && rect.height > 0.0)
            } else {
                eligible(child, item)
            };
            if group_item(node, index).is_none() || !usable {
                return None;
            }
            let mut child_path = path.to_vec();
            child_path.push(index);
            Some((index, Target::from_node(child_path, child, true, None)))
        })
}

fn group_focus(node: &Node, layout: &LayoutNode, path: &[usize]) -> Option<Target> {
    let selected = group_index(node);
    group_targets(node, layout, path, false)
        .min_by_key(|(index, _)| Some(*index) != selected)
        .map(|(_, target)| target)
}

pub(crate) fn radio_group_focus(
    scene: &Node,
    layout: &LayoutNode,
    path: &[usize],
    allow_reveal: bool,
) -> Option<Target> {
    let group = scene
        .at_path(path)
        .filter(|node| node.kind == ItemKind::RadioGroup)?;
    let item = layout.at_path(path)?;
    group_targets(group, item, path, allow_reveal)
        .filter_map(|(index, mut target)| {
            target.row_key = scene.row_key_at(&target.path);
            focus_reachable(&target, scene, layout, allow_reveal).then_some((index, target))
        })
        .min_by_key(|(index, _)| Some(*index) != group_index(group))
        .map(|(_, target)| target)
}

fn attached_radio<'a>(
    scene: &'a Node,
    path: &'a [usize],
) -> Option<(&'a ButtonGroupMembership, &'a [usize])> {
    let member = scene
        .at_path(path)?
        .button_group
        .as_ref()
        .filter(|member| member.group.exclusive)?;
    Some((member, member.component_path(path)?))
}

fn attached_radio_tab_stop(scene: &Node, path: &[usize], targets: &[Target]) -> Option<usize> {
    targets.iter().position(|target| {
        attached_radio(scene, &target.path).is_some_and(|(member, component)| {
            path.strip_prefix(component)
                .is_some_and(|path| member.group.paths().any(|member| member == path))
        })
    })
}

fn tab_stop_enabled(scene: &Node, target: &Target) -> bool {
    let Some(node) = scene.at_path(&target.path) else {
        return false;
    };
    if !node.boolean("focus-on-tab-navigation", true) {
        return false;
    }
    // A group contributes one stop represented by its selected child.
    !target
        .path
        .split_last()
        .and_then(|(_, parent)| scene.at_path(parent))
        .is_some_and(|parent| {
            parent.kind == ItemKind::RadioGroup && !parent.boolean("focus-on-tab-navigation", true)
        })
}

pub(crate) fn focus_targets(scene: &Node, layout: &LayoutNode, scope: &[usize]) -> Vec<Target> {
    focus_targets_with_reveal(scene, layout, scope, false)
}

pub(crate) fn focus_targets_with_reveal(
    scene: &Node,
    layout: &LayoutNode,
    scope: &[usize],
    allow_reveal: bool,
) -> Vec<Target> {
    fn collect(
        root: (&Node, &LayoutNode),
        node: &Node,
        layout: &LayoutNode,
        path: &mut Vec<usize>,
        out: &mut Vec<Target>,
        allow_reveal: bool,
        clipped_candidates: bool,
    ) {
        if !layout.visible
            || !layout.enabled
            || node.kind == ItemKind::CalendarCells
            || node.is_control_part()
        {
            return;
        }
        if node.scene_texture_only()
            && !crate::scene_texture_input::focus_allowed(root.0, root.1, path)
        {
            return;
        }
        let clip = layout.clip_rect(layout.bounds);
        if !clipped_candidates
            && !node.kind.is_spatial()
            && !layout.allows_overflow()
            && (clip.width <= 0.0 || clip.height <= 0.0)
        {
            return;
        }
        let candidate = |path: &[usize], node: &Node, item: &LayoutNode| {
            let target = Target::from_node(path.to_vec(), node, true, root.0.row_key_at(path));
            if !clipped_candidates {
                return Some(target);
            }
            (eligible(node, item) || focus_reachable(&target, root.0, root.1, true))
                .then_some(target)
        };
        let before_children = out.len();
        let control = item(node.kind);
        let paint = control.paint_role(node);
        let control_layout = control.layout();
        let tabs = matches!(paint, ItemPaint::Tabs { .. });
        if tabs || matches!(paint, ItemPaint::RadioGroup) {
            if clipped_candidates && !(tabs && scroll_target_visible(layout)) {
                let selected = group_index(node);
                if let Some((_, target)) = group_targets(node, layout, path, true)
                    .filter_map(|(index, mut target)| {
                        target.row_key = root.0.row_key_at(&target.path);
                        focus_reachable(&target, root.0, root.1, true).then_some((index, target))
                    })
                    .min_by_key(|(index, _)| Some(*index) != selected)
                {
                    out.push(target);
                }
            } else if let Some(target) = group_focus(node, layout, path) {
                out.push(target);
            }
            if !matches!(paint, ItemPaint::Tabs { standalone: false }) {
                return;
            }
        } else if !matches!(control.hit_behavior(node), HitBehavior::TabHeader)
            && !matches!(
                paint,
                ItemPaint::Cell { tree: true } | ItemPaint::FocusScope
            )
            && !matches!(control_layout, ItemLayout::Fill { padded: true })
            && !is_window_overlay(node.kind)
            && control.focusable(node)
            && (!matches!(paint, ItemPaint::GroupHeader { .. })
                || clipped_candidates
                || eligible(node, layout))
        {
            out.extend(candidate(path, node, layout));
        }
        if matches!(paint, ItemPaint::SplitHandle) {
            return;
        }
        if matches!(paint, ItemPaint::StyledText) {
            let indices: BTreeSet<_> = layout.text_link_regions().map(|(index, _)| index).collect();
            out.extend(
                indices
                    .into_iter()
                    .filter_map(|index| Target::for_text_link(node, path, index)),
            );
        }
        let reveal_children =
            clipped_candidates || allow_reveal && crate::viewport::reveals_focus(node, layout);
        let mut visit = |index: usize| {
            if let Some((child, item)) = node.child_at(index).zip(layout.child_at(index))
                && !is_window_overlay(child.kind)
            {
                path.push(index);
                collect(root, child, item, path, out, allow_reveal, reveal_children);
                path.pop();
            }
        };
        if control_layout == ItemLayout::Rows(RowLayout::Tree) {
            if let Some(slot) = current_list_slot(node) {
                visit(slot);
            }
        } else if !node.boolean("__standard-table", false) {
            for index in crate::child_reading_order(node) {
                visit(index);
            }
        }
        if matches!(paint, ItemPaint::FocusScope)
            && out.len() == before_children
            && node.boolean("focus-on-tab-navigation", true)
        {
            out.extend(candidate(path, node, layout));
        }
    }
    let mut targets = Vec::new();
    if let Some((node, item)) = scene.at_path(scope).zip(layout.at_path(scope)) {
        let clipped_candidates = allow_reveal
            && (0..scope.len())
                .rev()
                .map(|depth| &scope[..depth])
                .map_while(|path| scene.at_path(path).zip(layout.at_path(path)))
                .take_while(|(node, _)| !is_window_overlay(node.kind))
                .any(|(node, item)| crate::viewport::reveals_focus(node, item));
        collect(
            (scene, layout),
            node,
            item,
            &mut scope.to_vec(),
            &mut targets,
            allow_reveal,
            clipped_candidates,
        );
        if targets.is_empty() && is_window_overlay(node.kind) && eligible(node, item) {
            targets.push(Target::from_node(scope.to_vec(), node, true, None));
        }
    }
    let mut groups = BTreeMap::new();
    let mut stops = Vec::with_capacity(targets.len());
    for mut target in targets {
        target.row_key = scene.row_key_at(&target.path);
        if let Some((member, component)) = attached_radio(scene, &target.path) {
            let key = (component.to_vec(), member.group.key.clone());
            if let Some(&slot) = groups.get(&key) {
                if member.group.selected == Some(member.index) {
                    stops[slot] = target;
                }
                continue;
            }
            groups.insert(key, stops.len());
        }
        stops.push(target);
    }
    stops
}

fn dialog_entry_focus(scene: &Node, layout: &LayoutNode, path: &[usize]) -> Option<Target> {
    let node = scene.at_path(path)?;
    let targets = focus_targets(scene, layout, path);
    let first = targets.iter().find(|target| {
        scene
            .at_path(&target.path)
            .and_then(Node::standard_button_kind)
            != Some(StandardButtonKind::Discard)
    });
    if node.kind == ItemKind::Dialog
        && first
            .and_then(|target| scene.at_path(&target.path))
            .and_then(dialog_button_action)
            .is_some()
        && let Some(primary) = targets.iter().find(|target| {
            scene.at_path(&target.path).is_some_and(|button| {
                button.boolean("primary", false)
                    && dialog_button_action(button)
                        == Some(ControlAction::Dialog(DialogRole::Accept))
            })
        })
    {
        return Some(primary.clone());
    }
    first.cloned().or_else(|| {
        eligible(node, layout.at_path(path)?)
            .then(|| Target::from_node(path.to_vec(), node, true, scene.row_key_at(path)))
    })
}

fn slider_target<'a, 'b>(
    target: &'a Target,
    scene: &'b Node,
    layout: &LayoutNode,
) -> Option<(&'a [usize], &'b Node)> {
    let leaf = scene.at_path(&target.path)?;
    if has_range_pointer(leaf) {
        return valid(target, scene, layout).then_some((target.path.as_slice(), leaf));
    }
    if leaf.kind != ItemKind::RangeThumb || target.row_key != scene.row_key_at(&target.path) {
        return None;
    }
    let (&index, path) = target.path.split_last()?;
    let node = scene.interactive_at_path(path)?;
    (index < 2
        && matches!(item_paint(node), ItemPaint::RangeSlider)
        && eligible(node, layout.at_path(path)?))
    .then_some((path, node))
}

fn sibling_menu(
    scene: &Node,
    layout: &LayoutNode,
    target: &Target,
    key: MenuKey,
) -> Option<Target> {
    let (&index, parent) = target.path.split_last()?;
    let bar = scene
        .at_path(parent)
        .filter(|node| menu_role(node) == Some(MenuRole::Bar))?;
    let choices: Vec<_> = bar
        .children
        .iter()
        .enumerate()
        .filter_map(|(slot, child)| {
            if menu_role(child) != Some(MenuRole::Menu) {
                return None;
            }
            let mut path = parent.to_vec();
            path.push(slot);
            let row_key = scene.row_key_at(&path);
            let sibling = Target::from_node(path, child, true, row_key);
            valid(&sibling, scene, layout).then_some((slot, sibling))
        })
        .collect();
    let current = choices.iter().position(|(slot, _)| *slot == index)?;
    let rtl = layout.at_path(parent)?.layout_direction == LayoutDirection::RightToLeft;
    let previous = (key == MenuKey::Left) != rtl;
    let step = if previous { choices.len() - 1 } else { 1 };
    Some(choices[(current + step) % choices.len()].1.clone())
}

/// The inner-to-outer delivery path of one wheel event.
pub struct WheelRoute {
    deliveries: Vec<(Vec<usize>, xrack_runtime::WheelEvent)>,
}

fn local_handler_position(
    item: &LayoutNode,
    point: Point,
) -> Option<(xrack_runtime::Length, xrack_runtime::Length)> {
    let layout_point = item.map_from_window(point)?;
    (item.enabled && item.bounds.contains(layout_point) && item.contains_clip_point(point)).then(
        || {
            let local = item.layout_to_local(layout_point);
            (
                xrack_runtime::Length(f64::from(local.x)),
                xrack_runtime::Length(f64::from(local.y)),
            )
        },
    )
}

impl WheelRoute {
    pub fn dispatch(
        self,
        component: &mut impl Component,
        scene: &Node,
    ) -> xrack_runtime::EventResult {
        for (path, event) in self.deliveries {
            if component.wheel_event_at(scene, &path, &event) == xrack_runtime::EventResult::Accept
            {
                return xrack_runtime::EventResult::Accept;
            }
        }
        xrack_runtime::EventResult::Reject
    }
}

#[cfg(test)]
mod scene_control_tests {
    use super::*;

    #[test]
    fn physical_and_scene_sliders_keep_separate_previews() {
        let slider =
            |slot, id| Target::from_node(vec![slot], &Node::new("Slider", Some(id)), true, None);
        let physical = slider(0, "physical");
        let scene = slider(1, "scene");
        let input = Interaction {
            hovered: Some(physical.clone()),
            pressed: Some(physical),
            slider_fraction: Some(0.75),
            scene_controls: vec![SceneControlVisual {
                finger: 30,
                target: scene,
                pressed: true,
                thumb: None,
                preview: Some(0.20),
                switch: None,
            }],
            ..Default::default()
        };
        assert_eq!(input.slider_preview(&[0]), Some(0.75));
        assert_eq!(input.slider_preview(&[1]), Some(0.20));
        assert!(input.is_pressed(&[1]));
    }
}

//! Interactive offscreen scenes for editor previews.

mod accessibility;
mod contacts;
mod editing;
mod host_commands;
mod keyboard;
mod navigation;
mod pointer;
mod prepare;
mod presentation;

use accessibility::embedded_text_offsets;

mod gamepad;
use crate::{
    EmbeddedEditor, EmbeddedEditorAction, EmbeddedKeyboard, EmbeddedKeyboardRequest,
    EmbeddedTextCommand, EmbeddedTextEdit, EmbeddedTextMenu, EmbeddedTouchPhase, PointerCaret,
    Renderer, TextSystem, TouchSelectionDrag,
};
pub use gamepad::GamepadInput;
use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use web_time::Instant;
pub use xrack_layout::DirectPointerContact as PointerContact;
use xrack_layout::{
    ActivationKey, ButtonClick, ChoiceKey, ControlInput, DragUpdate, EditAction, EditSource,
    FileDragInput, FocusObservers, HoverObservers, Interaction, LayoutNode, MenuKey, MenuShortcut,
    NativeTextMenu, NavigationKey, Point, PreparedFrame, RangeInput, Rect, ScrollBarUpdate,
    ScrollGestureKind, ShortcutKey, ShortcutModifiers, ShortcutOutcome, Size, StackTransitions,
    TableEditCommit, TableEditTarget, TablePasteDestination, Target, TextAreaMotion,
    TextEditContext, TextMeasurer, TextPosition, TumblerScroll, WheelAdjustment, WindowStackBack,
    scale_rotate_gestures::{self, TouchPhase},
};
use xrack_layout::{DirectPointerCaptures as Captures, DirectPointerContext as PointerContext};
use xrack_runtime::ItemKind;
use xrack_runtime::{
    Component, ControlAction, DragAction, EventResult, FocusRequests, ImagePlaybackQueue,
    InputPurpose, KeyEvent, KeyPhase, NativeDialogPresentation, NativeDialogQueue,
    NativeDialogResult, Node, PointerButton, ReturnKey, RowSelection, SceneTransition,
    ScrollRequests, SpinAction, TablePaste, TextCommand, WheelEvent,
};

#[derive(Clone, Copy)]
enum PointerCapture {
    Split,
    Delay,
    ButtonHold,
    Range,
    ScrollGesture,
    ScrollBar { touch: bool },
    TableSelection,
    TableResize,
    TableReorder,
    TextSelection,
}

struct DragContact {
    id: u64,
    requested: Option<DragAction>,
    captured: bool,
}

pub struct ClipboardRequest {
    pub id: u64,
    /// The text to write. A missing value requests the clipboard contents.
    pub text: Option<String>,
}

#[derive(PartialEq, Eq)]
enum EmbeddedBack {
    NativeTextMenu(u64),
    Menu { session: u64, path: Vec<usize> },
    Choice { target: Target, session: u64 },
    CellEdit(Target),
    Control(Target, ControlInput),
    Blocked,
}

enum ClipboardEdit {
    Text {
        context: TextEditContext,
        cut: bool,
    },
    Table {
        destination: TablePasteDestination,
        apply: TablePaste,
    },
}

struct FramedViewport {
    bounds: xrack_runtime::Bounds3D,
    navigation: xrack_runtime::scene3d::PreviewCameraNavigation,
}

struct PreviewCameraLens {
    name: String,
    reference: String,
}

struct ViewportCameraOverride {
    target: xrack_layout::Target,
    lens: Option<PreviewCameraLens>,
    framing: Option<FramedViewport>,
}

pub struct PreviewScene {
    component: Box<dyn Component>,
    input: Interaction,
    scroll: ScrollRequests,
    focus: FocusRequests,
    table_tab: Option<(TableEditTarget, bool)>,
    list_item_click: Option<(Vec<usize>, xrack_runtime::RowKey)>,
    table_cell_click: Option<xrack_layout::Target>,
    scene_touches: xrack_layout::SceneTouches,
    focus_observers: FocusObservers,
    hover_observers: HoverObservers,
    hover_pointer: Option<Point>,
    clipboard_request: Option<(ClipboardRequest, Option<String>)>,
    clipboard_edit: Option<(u64, ClipboardEdit)>,
    embedded_text_menu: Option<NativeTextMenu>,
    pending_text_menu: Option<EmbeddedTextMenu>,
    embedded_selection_drag: Option<(u64, TouchSelectionDrag)>,
    pointer_carets: Vec<PointerCaret>,
    ime_area: Option<Rect>,
    reveal_editor_caret: bool,
    frame: Option<PreparedFrame>,
    embedded_viewport: Option<Size>,
    embedded_insets: [f32; 4],
    embedded_keyboard: Option<Rect>,
    embedded_keyboard_visible: bool,
    viewport_camera: Option<ViewportCameraOverride>,
    session: xrack_layout::WindowSession,
    png: Vec<u8>,
    target: Option<Rc<Node>>,
    // Track the raw component snapshot even for non-animated frames. A host
    // read or a canvas callback can consume scene_dirty before input arrives.
    input_scene: std::rc::Weak<Node>,
    transition: SceneTransition,
    stack_transitions: StackTransitions,
    embedded_back_gesture: Option<EmbeddedBack>,
    image_playback: ImagePlaybackQueue,
    media: xrack_runtime::MediaQueue,
    manual_time: Option<Instant>,
    step_pending: bool,
    button_animations: xrack_runtime::ButtonAnimations,
    dialogs: NativeDialogQueue,
    window_closed: bool,
    window_selected: bool,
    window_status: xrack_runtime::WindowStatus,
    gamepads: std::collections::BTreeMap<i64, xrack_runtime::GamepadEvent>,
    renderer_needs_redraw: bool,
    loader_redraw: bool,
    pointer_capture: Option<PointerCapture>,
    widget_contact: Option<u64>,
    host_fling_contact: Option<u64>,
    last_button_click: Option<ButtonClick<bool>>,
    tapped_text_editor: bool,
    pending_button_double_click: Option<ButtonClick<bool>>,
    pending_button_click: Option<xrack_layout::Target>,
    direct_pointers: Captures,
    scale_rotate: scale_rotate_gestures::Gestures<()>,
    drag_contact: Option<DragContact>,
    delay_key: Option<ActivationKey>,
    clock: Instant,
    sampled_at: Duration,
}

/// The preview, web and embedded hosts share the same input and lifecycle
/// policy. The renderer supplies text metrics and the sampled animation time.
struct PreviewFrame<'a> {
    view: &'a mut PreviewScene,
    renderer: &'a mut Renderer,
    prepared: PreparedFrame,
    previous: Option<Rc<Node>>,
    deliveries: Vec<xrack_layout::ScrollDelivery>,
    animated: bool,
}
impl xrack_layout::FrameHost for PreviewFrame<'_> {
    type Ui = Box<dyn Component>;
    fn refresh_frame(&mut self) {
        self.previous = Some(self.prepared.scene().clone());
        self.prepared = self.view.prepare_frame(self.renderer, self.animated);
        self.view.reconcile_preview_frame(&self.prepared);
    }
    fn adjust_frame(&mut self) -> bool {
        self.view.input.apply_pending_scroll_requests(
            self.prepared.scene(),
            self.prepared.layout(),
            self.view.scroll.drain_pending(),
            |node, item| self.renderer.text.measure_styled_text(node, item),
        )
    }
    fn observe_frame(&mut self) {
        self.view.session.observe_frame(
            &self.prepared,
            &self.view.input,
            &mut self.renderer.text,
            Some(self.view.clock + self.view.sampled_at),
        );
    }
    fn delivery(&mut self) -> (&mut xrack_layout::WindowSession, &mut Self::Ui, &Node) {
        (
            &mut self.view.session,
            &mut self.view.component,
            self.prepared.scene(),
        )
    }
    fn after_delivery(&mut self, first: bool) -> bool {
        let (scene, layout) = self.prepared.parts();
        let view = &mut *self.view;
        let mut changed = view.apply_window_commands();
        changed |= self.animated && view.sync_window_effects(&self.prepared);
        if self.animated {
            if let Some(delivery) = view
                .button_animations
                .next(scene, view.clock + view.sampled_at)
            {
                let _focus = view.focus.enter();
                let _scroll = view.scroll.enter();
                delivery.apply(&mut view.component, scene);
                changed = true;
            }
            view.input.reconcile_swipe(scene, layout);
            for event in view.input.take_swipe_events() {
                let target = if event.matches(scene) {
                    scene
                } else {
                    self.previous.as_ref().unwrap_or(scene)
                };
                event.apply(&mut view.component, target);
                changed = true;
            }
            let context = scale_rotate_gestures::Context {
                scene,
                layout,
                input: &view.input,
            };
            if let Some(event) = view.scale_rotate.reconcile(&context) {
                event.apply(&mut view.component, self.previous.as_ref().unwrap_or(scene));
                changed = true;
            }
            let requested = view.drag_contact.as_ref().and_then(|drag| drag.requested);
            let update = view.input.reconcile_drag(scene, layout, requested);
            let files = view.input.reconcile_file_drag(scene, layout);
            for event in update.events.into_iter().chain(files.events) {
                changed |= event.apply(&mut view.component, scene);
            }
        }
        if first {
            for event in &self.deliveries {
                changed |= event.apply(&mut view.component, scene);
            }
        }

        changed || !view.scroll.is_empty()
    }
}

impl PreviewScene {
    pub fn new(mut component: Box<dyn Component>) -> Self {
        if !cfg!(any(target_os = "android", target_os = "ios")) {
            component.publish_application_state(xrack_runtime::ApplicationState::Active, false);
        }
        let window_status = xrack_runtime::WindowStatus {
            active: true,
            minimized: Some(false),
            ..Default::default()
        };
        component.publish_window_status(window_status);
        Self {
            component,
            input: Interaction::default(),
            scroll: ScrollRequests::default(),
            focus: FocusRequests::default(),
            table_tab: None,
            list_item_click: None,
            table_cell_click: None,
            scene_touches: xrack_layout::SceneTouches::default(),
            focus_observers: FocusObservers::default(),
            hover_observers: HoverObservers::default(),
            hover_pointer: None,
            clipboard_request: None,
            clipboard_edit: None,
            embedded_text_menu: None,
            pending_text_menu: None,
            embedded_selection_drag: None,
            pointer_carets: Vec::new(),
            ime_area: None,
            reveal_editor_caret: false,
            frame: None,
            embedded_viewport: None,
            embedded_insets: [0.0; 4],
            embedded_keyboard: None,
            embedded_keyboard_visible: false,
            viewport_camera: None,
            session: xrack_layout::WindowSession::default(),
            png: Vec::new(),
            target: None,
            input_scene: std::rc::Weak::new(),
            transition: SceneTransition::default(),
            stack_transitions: StackTransitions::default(),
            embedded_back_gesture: None,
            image_playback: ImagePlaybackQueue::default(),
            media: xrack_runtime::MediaQueue::default(),
            manual_time: None,
            step_pending: false,
            button_animations: xrack_runtime::ButtonAnimations::default(),
            dialogs: NativeDialogQueue::default(),
            window_closed: false,
            window_selected: true,
            window_status,
            gamepads: Default::default(),
            renderer_needs_redraw: false,
            loader_redraw: false,
            pointer_capture: None,
            widget_contact: None,
            host_fling_contact: None,
            last_button_click: None,
            tapped_text_editor: false,
            pending_button_double_click: None,
            pending_button_click: None,
            direct_pointers: Captures::default(),
            scale_rotate: Default::default(),
            drag_contact: None,
            delay_key: None,
            clock: Instant::now(),
            sampled_at: Duration::ZERO,
        }
    }

    pub fn keyboard(&mut self, renderer: &mut Renderer, event: &KeyEvent, pressed: bool) -> bool {
        self.keyboard_for_platform(
            renderer,
            event,
            pressed,
            cfg!(any(target_os = "macos", target_os = "ios")),
        )
    }

    pub(crate) fn cancel_keyboard(&mut self) {
        self.cancel_delay_key();
        self.input.cancel_press();
        self.input.cancel_shortcut_sequence();
    }

    pub(crate) fn set_system_layout_direction(
        &mut self,
        direction: xrack_runtime::LayoutDirection,
    ) {
        self.session.set_layout_direction(direction);
    }

    pub(crate) fn set_reduce_motion(&mut self, reduced: bool) {
        if self.input.reduce_motion() != reduced {
            self.input.set_reduce_motion(reduced);
            self.transition = SceneTransition::default();
            self.stack_transitions = StackTransitions::default();
        }
    }
}

impl Drop for PreviewScene {
    fn drop(&mut self) {
        self.cancel_pointer();
        self.hover_observers.clear();
        self.session.observers.clear();
        self.component.take_window_close_request();
        self.component.take_window_commands();
        self.dialogs.close();
    }
}

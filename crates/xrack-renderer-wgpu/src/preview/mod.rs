//! Interactive offscreen scenes for editor previews.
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

    #[doc(hidden)]
    pub fn keyboard_for_platform(
        &mut self,
        renderer: &mut Renderer,
        event: &KeyEvent,
        pressed: bool,
        macos: bool,
    ) -> bool {
        self.flush_pointer_carets(renderer, Instant::now());
        if pressed {
            self.input.clear_editor_click();
        }
        if self.input.composition_owns_key(&event.key) {
            if pressed && event.key == "Escape" {
                self.cancel_composition_session(None);
            }
            return true;
        }
        let cancelled = pressed && self.cancel_composition_session(None);
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let tooltip = pressed && event.key != "Tab" && self.input.dismiss_tooltip();
        if tooltip && event.key == "Escape" {
            return true;
        }
        let route = self.input.key_route(scene, layout);
        let (capture, bubble) = if pressed {
            (KeyPhase::CapturePressed, KeyPhase::Pressed)
        } else {
            (KeyPhase::CaptureReleased, KeyPhase::Released)
        };
        let captured = route
            .as_ref()
            .and_then(|route| route.dispatch(&mut self.component, scene, layout, capture, event));
        if captured == Some(EventResult::Accept) {
            self.input.cancel_shortcut_sequence();
            if !pressed {
                if let Some(key) = activation_key(&event.key) {
                    self.cancel_delay_key();
                    self.input.key_release_target(key);
                }
                if let Some(key) = navigation_key(&event.key) {
                    self.input.discard_range_key(key);
                }
            }
            return true;
        }
        if captured.is_some()
            && (self.component.scene_dirty() || !self.focus.is_empty() || !self.scroll.is_empty())
        {
            self.refresh_input_frame(renderer);
        }
        if route
            .as_ref()
            .is_some_and(|route| self.input.focused.as_ref() != Some(route.focused()))
        {
            return true;
        }
        if pressed
            && event.key == "Enter"
            && !event.modifiers.alt
            && !event.modifiers.control
            && !event.modifiers.meta
            && self.frame.as_ref().is_some_and(|frame| {
                self.input
                    .focused
                    .as_ref()
                    .and_then(|target| target.node_in(frame.scene()))
                    .is_some_and(|node| node.return_key() != ReturnKey::Auto)
            })
        {
            if !self.shortcut_key(event) && !self.menu_key(&event.key) && !event.repeat {
                self.native_editor_action(renderer, EmbeddedEditorAction::Submit);
            }
            return true;
        }
        if self.default_key(event, pressed, Some(&renderer.text), macos) {
            return true;
        }
        let bubbled = route.as_ref().and_then(|route| {
            let (scene, layout) = self.frame.as_ref().map(PreparedFrame::parts)?;
            route.dispatch(&mut self.component, scene, layout, bubble, event)
        });
        cancelled || tooltip || captured.is_some() || bubbled.is_some()
    }

    fn default_key(
        &mut self,
        event: &KeyEvent,
        pressed: bool,
        text: Option<&TextSystem>,
        macos: bool,
    ) -> bool {
        let activation = activation_key(&event.key);
        if !pressed {
            return self.selection_key(event, false)
                || navigation_key(&event.key)
                    .is_some_and(|key| self.navigation_control_key(key, event.modifiers, false))
                || activation.is_some_and(|key| {
                    self.release_delay_key(key) || self.activate_key_target(key, false)
                });
        }
        if event.key == "Tab"
            && (event.modifiers.control || event.modifiers.alt || event.modifiers.meta)
            && self.shortcut_key(event)
        {
            return true;
        }
        if matches!(event.key.as_str(), "Tab" | "Escape") {
            self.input.cancel_shortcut_sequence();
        }
        if event.key == "Tab" && !event.repeat {
            if self.table_tab_enabled() {
                self.table_tab(event.modifiers.shift);
                return true;
            }
            let popup = self.input.menu_open() || self.input.choice_open();
            self.input.dismiss_choice();
            self.input.dismiss_menu();
            if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
                let before = self.input.focused.clone();
                return self.input.focus_next(scene, layout, event.modifiers.shift)
                    || self.input.focused != before
                    || popup;
            }
        }
        if event.key == "Escape" && self.cancel_pointer_or_delay() {
            return true;
        }
        if (event.key == "ContextMenu" || event.key == "F10" && event.modifiers.shift)
            && !event.repeat
            && self.open_context_menu(None)
        {
            return true;
        }
        if self.shortcut_key(event) || self.menu_key(&event.key) || self.choice_key(event) {
            return true;
        }
        if event.key == "F2"
            && !event.repeat
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && self.input.begin_table_edit(scene, layout)
        {
            self.clipboard_edit = None;
            self.reveal_editor_caret = true;
            return true;
        }
        if self.selection_key(event, true) {
            return true;
        }
        if event.key == "Escape" {
            self.input.reset_list_typeahead();
            return !event.repeat && self.escape_focused();
        }
        if let Some(key) = activation
            && (self.delay_keyboard_enabled() || self.delay_key.is_some())
        {
            if !event.repeat {
                self.press_delay_key(key);
            }
            return true;
        }
        let shift = event.modifiers.shift;
        if (event.modifiers.control || event.modifiers.meta) && !event.modifiers.alt {
            match event.key.to_ascii_lowercase().as_str() {
                "z" => {
                    self.replay_edit(shift);
                    return true;
                }
                "y" => {
                    self.replay_edit(true);
                    return true;
                }
                "d" | "r" if !shift => {
                    if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                        && let Some((target, direction)) =
                            self.input
                                .table_fill_key(scene, layout, &event.key, event.modifiers)
                    {
                        if !event.repeat {
                            self.clipboard_edit = None;
                            target.fill(&*self.component, scene, direction);
                        }
                        return true;
                    }
                }
                key @ ("c" | "x" | "v") => {
                    let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                    else {
                        return false;
                    };
                    let command = match key {
                        "c" => TextCommand::Copy,
                        "x" => TextCommand::Cut,
                        _ => TextCommand::Paste,
                    };
                    let scene = scene.clone();
                    if command == TextCommand::Copy
                        && !shift
                        && let Some((path, columns)) = self.input.table_copy_target(&scene, layout)
                    {
                        self.clipboard_edit = None;
                        if let Some(text) = self.component.copy_table_at(&scene, &path, &columns) {
                            self.queue_clipboard(Some(text), None, None);
                        }
                        return true;
                    }
                    if command == TextCommand::Paste
                        && !shift
                        && let Some(destination) = self.input.table_paste_target(&scene, layout)
                        && let Some(apply) = destination.prepare(&*self.component, &scene)
                    {
                        self.queue_clipboard(
                            None,
                            None,
                            Some(ClipboardEdit::Table { destination, apply }),
                        );
                        return true;
                    }
                    return self.request_text_clipboard(&scene, command);
                }
                "a" if self.input.editor.is_some() => {
                    self.edit(EditAction::SelectAll);
                    return true;
                }
                _ => {}
            }
        }
        let modifiers = event.modifiers;
        if event.key == "Delete"
            && !event.repeat
            && !(modifiers.shift || modifiers.control || modifiers.alt || modifiers.meta)
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(ControlInput { path, action }) = self.input.focused_tab_close(scene, layout)
        {
            self.component.control_at(scene, &path, action);
            return true;
        }
        if self.spin_key(&event.key) {
            return true;
        }
        if navigation_key(&event.key).is_some_and(|key| self.input.combo_completion_accepts(key))
            && !event.repeat
            && !(modifiers.shift || modifiers.control || modifiers.alt || modifiers.meta)
            && let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts)
            && self
                .input
                .accept_combo_completion(&mut self.component, scene, Instant::now())
        {
            self.clipboard_edit = None;
            return true;
        }
        if let Some(action) = EditAction::word_shortcut(&event.key, modifiers, macos)
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(target) = &self.input.focused
            && scene.interactive_at_path(&target.path).is_some_and(|node| {
                self.input.is_text_editor(node, target) || xrack_runtime::spin_editable(node)
            })
        {
            if let Some(text) = text
                && let Some((motion, selecting)) = TextAreaMotion::from_word_action(action)
                && text.move_editor_caret(&mut self.input, scene, layout, motion, selecting)
            {
                self.clipboard_edit = None;
            } else {
                self.edit(action);
            }
            return true;
        }
        if let Some(text) = text
            && let Some(key) = navigation_key(&event.key)
            && let Some(motion) = TextAreaMotion::from_platform_navigation(key, modifiers, macos)
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && text.move_editor_caret(&mut self.input, scene, layout, motion, shift)
        {
            self.clipboard_edit = None;
            return true;
        }
        if (event.key == "BrowserBack" || event.key == "ArrowLeft" && event.modifiers.alt)
            && !event.repeat
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(ControlInput { path, action }) = self.input.stack_back(scene, layout)
        {
            self.component.control_at(scene, &path, action);
            return true;
        }
        if navigation_key(&event.key)
            .is_some_and(|key| self.navigation_control_key(key, modifiers, true))
            || (!event.repeat && activation.is_some_and(|key| self.activate_key_target(key, true)))
        {
            return true;
        }
        if !event.repeat
            && !(modifiers.control || modifiers.alt || modifiers.meta)
            && self.list_typeahead_text(&event.text)
        {
            return true;
        }
        if self.input.editor.is_none() && !self.focused_accepts_text() {
            return false;
        }
        let action = match event.key.as_str() {
            "Backspace" => EditAction::Backspace,
            "Delete" => EditAction::Delete,
            "ArrowLeft" => EditAction::Left(shift),
            "ArrowRight" => EditAction::Right(shift),
            "Home" => EditAction::Home(shift),
            "End" => EditAction::End(shift),
            "Enter" => EditAction::Insert("\n"),
            _ if !event.text.is_empty() => EditAction::Insert(&event.text),
            _ => return false,
        };
        self.edit(action);
        true
    }

    fn spin_key(&mut self, key: &str) -> bool {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(target) = self.input.focused.as_ref() else {
            return false;
        };
        let Some(node) = scene
            .interactive_at_path(&target.path)
            .filter(|node| xrack_runtime::is_spin_box(node.kind))
        else {
            return false;
        };
        let action = match key {
            "ArrowUp" => SpinAction::Increase,
            "ArrowDown" => SpinAction::Decrease,
            "Home" if !xrack_runtime::spin_editable(node) => SpinAction::Minimum,
            "End" if !xrack_runtime::spin_editable(node) => SpinAction::Maximum,
            _ => return false,
        };
        if !node.text_read_only() {
            let scene = scene.clone();
            let path = target.path.clone();
            self.apply_control(
                &scene,
                ControlInput {
                    path,
                    action: ControlAction::Spin(action),
                },
            );
        }
        true
    }

    fn selection_key(&mut self, event: &KeyEvent, pressed: bool) -> bool {
        if self.input.menu_open() || self.input.choice_open() {
            return false;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(ControlInput { path, action }) =
            self.input
                .selection_key_action(scene, layout, &event.key, event.modifiers)
        else {
            return false;
        };
        if pressed && !event.repeat {
            self.component.control_at(scene, &path, action);
        }
        true
    }

    fn navigation_control_key(
        &mut self,
        key: NavigationKey,
        modifiers: xrack_runtime::KeyModifiers,
        pressed: bool,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(action) = self.input.navigate(scene, layout, key, modifiers, pressed) else {
            return false;
        };
        action.apply(&mut self.component, scene);
        true
    }

    fn activate_key_target(&mut self, key: ActivationKey, pressed: bool) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let focused = self
            .input
            .focused
            .as_ref()
            .and_then(|target| scene.interactive_at_path(&target.path));
        let link = matches!(key, ActivationKey::Enter)
            && self.input.focused.as_ref().is_some_and(|target| {
                self.input
                    .text_link_activation(scene, layout, target)
                    .is_some()
            });
        if !link
            && !focused.is_some_and(|node| {
                xrack_runtime::is_calendar_control(node.kind)
                    || xrack_runtime::is_button(node.kind)
                    || node.kind == ItemKind::Expander
                    || xrack_runtime::is_toggle(node.kind)
                    || matches!(
                        node.kind,
                        ItemKind::RadioButton | ItemKind::Tab | ItemKind::TabButton
                    )
            })
        {
            return false;
        }
        if pressed {
            self.input.key_press_with_scene(scene, key);
            self.input
                .begin_key_button_hold(scene, layout, key, Instant::now());
        } else {
            let target = self.input.key_release_with_scene(scene, key);
            let lifecycle =
                self.input
                    .dispatch_button_press_events(&mut self.component, scene, layout);
            let Some(target) = target else {
                return true;
            };
            self.last_button_click = None;
            let input = self
                .input
                .dialog_button(scene, layout, &target)
                .or_else(|| self.input.calendar_activate(scene, layout, &target))
                .or_else(|| self.input.select_group_option(scene, layout, &target))
                .or_else(|| self.input.text_link_activation(scene, layout, &target));
            if let Some(ControlInput { path, action }) = input {
                self.component.control_at(scene, &path, action);
            } else if lifecycle {
                self.pending_button_click = Some(target);
            } else {
                self.component.dispatch_at(scene, &target.path, "clicked");
            }
        }
        true
    }

    pub fn control_navigation_enabled(&self) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|frame| self.input.accepts_navigation(frame.scene(), frame.layout()))
    }

    fn focused_accepts_text(&self) -> bool {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        self.input.focused.as_ref().is_some_and(|target| {
            scene.interactive_at_path(&target.path).is_some_and(|node| {
                self.input.is_text_editor(node, target)
                    || xrack_runtime::spin_editable(node)
                    || matches!(
                        node.kind,
                        ItemKind::TreeView | ItemKind::TableView | ItemKind::TableCell
                    )
            })
        })
    }

    fn shortcut_key(&mut self, event: &KeyEvent) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let modifiers = event.modifiers;
        if matches!(
            event.key.as_str(),
            "Control" | "Alt" | "AltGraph" | "Shift" | "Meta" | "Super"
        ) {
            return false;
        }
        let editing_shortcut = self.input.editor.is_some()
            && !self.input.menu_open()
            && (((modifiers.control || modifiers.meta)
                && !modifiers.alt
                && matches!(
                    event.key.to_ascii_lowercase().as_str(),
                    "a" | "c" | "v" | "x" | "y" | "z"
                ))
                || (modifiers.control && modifiers.alt && !event.text.is_empty()));
        let key = (!editing_shortcut)
            .then(|| {
                let key = if event.key == "Escape" {
                    ShortcutKey::Escape
                } else if event.key == "Tab" {
                    ShortcutKey::Tab
                } else if let Some(function) =
                    event.key.strip_prefix('F').filter(|_| event.key.len() > 1)
                {
                    ShortcutKey::Function(function.parse().ok()?)
                } else {
                    let mut chars = event.key.chars();
                    ShortcutKey::Character(chars.next().filter(|_| chars.next().is_none())?)
                };
                MenuShortcut::new(
                    key,
                    ShortcutModifiers {
                        ctrl: modifiers.control,
                        alt: modifiers.alt,
                        shift: modifiers.shift,
                        super_key: modifiers.meta,
                    },
                )
            })
            .flatten();
        let Some(key) = key else {
            self.input.cancel_shortcut_sequence();
            return false;
        };
        let outcome = self
            .input
            .shortcut_press(scene, layout, key, event.repeat, Instant::now());
        let scene = scene.clone();
        match outcome {
            ShortcutOutcome::Unmatched => false,
            ShortcutOutcome::Consumed => true,
            ShortcutOutcome::Activate(input) => {
                self.apply_control(&scene, input);
                true
            }
            ShortcutOutcome::Ambiguous(inputs) => {
                for input in inputs {
                    self.apply_control(&scene, input);
                }
                true
            }
        }
    }

    pub fn menu_open(&self) -> bool {
        self.input.menu_open()
    }

    pub fn open_context_menu(&mut self, point: Option<Point>) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        if let Some(point) = point {
            self.input.pointer_move(scene, layout, point);
        }
        self.input.open_context_menu(scene, layout, point.is_none())
    }

    pub fn hover(&mut self, point: Point) -> bool {
        self.hover_pointer = Some(point);
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let deadline = self.input.tooltip_deadline();
        let moved = self.input.pointer_move(scene, layout, point);
        let tooltip = self.input.update_tooltip(scene, layout, Instant::now())
            || self.input.tooltip_deadline() != deadline;
        self.sync_current_hover() || moved || tooltip
    }

    pub fn leave(&mut self) -> bool {
        self.hover_pointer = None;
        let left = self.input.pointer_leave();
        self.sync_current_hover() || left
    }

    fn sync_current_hover(&mut self) -> bool {
        let Some(frame) = self.frame.take() else {
            return false;
        };
        let (scene, layout) = frame.parts();
        let changed = self.sync_hover(scene, layout) || self.component.scene_dirty();
        self.frame = Some(frame);
        changed
    }

    pub fn cursor_shape(&self) -> xrack_runtime::CursorShape {
        self.hover_observers.cursor_shape()
    }

    fn sync_hover(&mut self, scene: &Node, layout: &LayoutNode) -> bool {
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let dirty_on_entry = self.component.scene_dirty();
        let previous = self.hover_observers.cursor_shape();
        let pointer = self.hover_pointer.filter(|_| self.window_status.active);
        let events = self
            .hover_observers
            .sync(&self.input, scene, layout, pointer);
        let has_events = !events.is_empty();
        let mut delivered = false;
        for event in events {
            delivered |= event.apply(&mut self.component, scene);
        }
        delivered
            || previous != self.cursor_shape()
            || ((!dirty_on_entry || has_events) && self.component.scene_dirty())
            || !self.scroll.is_empty()
            || !self.focus.is_empty()
    }

    fn menu_key(&mut self, name: &str) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let open = self.input.menu_open();
        let key = match name {
            "ArrowUp" => MenuKey::Up,
            "ArrowDown" => MenuKey::Down,
            "ArrowLeft" => MenuKey::Left,
            "ArrowRight" => MenuKey::Right,
            "Home" => MenuKey::Home,
            "End" => MenuKey::End,
            "Enter" | " " => MenuKey::Accept,
            "Escape" => MenuKey::Escape,
            _ => return open,
        };
        let header = self
            .input
            .focused
            .as_ref()
            .and_then(|target| scene.at_path(&target.path))
            .is_some_and(|node| node.kind == ItemKind::Menu);
        if !open && (!header || matches!(key, MenuKey::Escape | MenuKey::Home | MenuKey::End)) {
            return false;
        }
        if let Some(input) = self.input.menu_key(scene, layout, key) {
            let scene = scene.clone();
            self.apply_control(&scene, input);
        }
        true
    }

    fn choice_key(&mut self, event: &KeyEvent) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(node) = self
            .input
            .focused
            .as_ref()
            .and_then(|target| scene.interactive_at_path(&target.path))
            .filter(|node| matches!(node.kind, ItemKind::ComboBox | ItemKind::SearchField))
        else {
            return false;
        };
        let search = node.kind == ItemKind::SearchField;
        let editing = search || xrack_runtime::combo_editable(node);
        let open = self.input.choice_open();
        if search
            && matches!(event.key.as_str(), "Home" | "End")
            && (event.modifiers.shift
                || event.modifiers.control
                || event.modifiers.meta
                || self
                    .input
                    .choice_menu(scene, layout)
                    .is_none_or(|menu| menu.highlighted.is_none()))
        {
            return false;
        }
        let key = match event.key.as_str() {
            "F4" if !event.repeat => ChoiceKey::Open,
            "ArrowDown" if event.modifiers.alt && !event.repeat => ChoiceKey::Open,
            "ArrowUp" => ChoiceKey::Up,
            "ArrowDown" => ChoiceKey::Down,
            "Home" => ChoiceKey::Home,
            "End" => ChoiceKey::End,
            "PageUp" => ChoiceKey::PageUp,
            "PageDown" => ChoiceKey::PageDown,
            "Enter" => ChoiceKey::Accept,
            " " if !editing => ChoiceKey::Accept,
            "Escape" => ChoiceKey::Escape,
            _ => return false,
        };
        if let Some(input) = self.input.choice_key(scene, layout, key) {
            if !event.repeat
                || !matches!(
                    input.action,
                    ControlAction::AcceptComboText | ControlAction::SubmitSearch
                )
            {
                let scene = scene.clone();
                self.apply_control(&scene, input);
            }
            true
        } else {
            open || self.input.choice_open()
        }
    }

    fn apply_control(&mut self, scene: &Node, input: ControlInput) -> bool {
        let search = scene
            .at_path(&input.path)
            .is_some_and(|node| node.kind == ItemKind::SearchField);
        match input.action {
            ControlAction::TextCommand(command) => {
                if self.input.focused.as_ref().is_some_and(|target| {
                    target.path == input.path && target.row_key == scene.row_key_at(&target.path)
                }) {
                    self.text_command(scene, command);
                    return true;
                }
                false
            }
            ControlAction::Select(index) if search => self.input.select_search_suggestion(
                &mut self.component,
                scene,
                index,
                Instant::now(),
            ),
            ControlAction::ClearSearch if search => self.input.edit_text(
                &mut self.component,
                scene,
                EditAction::ReplaceAll(""),
                EditSource::Atomic,
                Instant::now(),
            ),
            action => {
                let changed = self.component.control_at(scene, &input.path, action);
                if changed
                    && matches!(action, ControlAction::Spin(_))
                    && self
                        .input
                        .focused
                        .as_ref()
                        .is_some_and(|target| target.path == input.path)
                {
                    self.input.discard_spin_draft();
                }
                changed
            }
        }
    }

    pub fn edit(&mut self, action: EditAction<'_>) {
        self.edit_from(action, EditSource::Keyboard);
    }

    pub fn begin_text_composition(&mut self, renderer: &mut Renderer, id: u64) -> bool {
        self.refresh_native_editor(renderer);
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let started = self.input.begin_text_composition(scene, id);
        if started {
            self.clipboard_edit = None;
        }
        started
    }

    pub fn update_text_composition(&mut self, id: u64, text: String) -> bool {
        let updated = self
            .frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, _)| self.input.update_text_composition(scene, id, text));
        self.reveal_editor_caret |= updated;
        updated
    }

    pub fn finish_text_composition(&mut self, id: u64, text: &str) -> bool {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let (ended, insert) = self.input.resolve_text_composition(scene, id, text);
        if insert && !self.list_typeahead_text(text) {
            self.edit_from(EditAction::Insert(text), EditSource::Ime);
        }
        ended
    }

    fn list_typeahead_text(&mut self, value: &str) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(ControlInput { path, action }) =
            self.input
                .list_typeahead(scene, layout, value, Instant::now())
        else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.component.control_at(scene, &path, action);
        true
    }

    fn cancel_composition_session(&mut self, id: Option<u64>) -> bool {
        if let Some(frame) = &self.frame {
            self.input.cancel_text_composition_in(frame.scene(), id)
        } else {
            self.input.cancel_text_composition(id)
        }
    }

    pub fn cancel_text_composition(&mut self, id: u64) -> bool {
        let cancelled = self.cancel_composition_session(Some(id));
        self.reveal_editor_caret |= cancelled;
        cancelled
    }

    pub fn ime_area(&self) -> Option<Rect> {
        self.ime_area
    }

    pub(crate) fn native_editor(&self) -> Option<(&xrack_layout::Target, EmbeddedEditor)> {
        if !self.window_status.active || self.input.menu_open() {
            return None;
        }
        let frame = self.frame.as_ref()?;
        if let Some(target) = self.input.list_typeahead_focus(frame.scene()) {
            return Some((
                target,
                EmbeddedEditor {
                    session: 0,
                    text: String::new(),
                    selection: [0, 0],
                    keyboard: EmbeddedKeyboard::Search,
                    multiline: false,
                    return_key: ReturnKey::Auto,
                    field_navigation: None,
                    purpose: InputPurpose::Auto,
                    assistance: xrack_runtime::KeyboardAssistance::DISABLED,
                },
            ));
        }
        let target = self.input.focused.as_ref()?;
        let node = target.node_in(frame.scene())?;
        if let Some(client) = node.text_client() {
            if client.read_only {
                return None;
            }
            let selection =
                [client.anchor, client.focus].map(|i| client.text[..i].encode_utf16().count());
            return Some((
                target,
                EmbeddedEditor {
                    session: 0,
                    text: client.text.to_string(),
                    selection,
                    keyboard: EmbeddedKeyboard::for_node(node),
                    multiline: client.multiline,
                    return_key: ReturnKey::Auto,
                    field_navigation: None,
                    purpose: node.input_purpose(),
                    assistance: node.keyboard_assistance(),
                },
            ));
        }
        if node.text_read_only()
            || !(self.input.is_text_editor(node, target) || xrack_runtime::spin_editable(node))
        {
            return None;
        }
        let editor = self.input.editor.as_ref()?;
        let text = self.input.editor_value(node);
        let selection = [editor.anchor(&text), editor.caret(&text)]
            .map(|byte| text[..byte].encode_utf16().count());
        let keyboard = EmbeddedKeyboard::for_node(node);
        let (return_key, field_navigation) =
            self.input
                .editor_actions(frame.scene(), frame.layout(), node);
        Some((
            target,
            EmbeddedEditor {
                session: 0,
                text: text.into_owned(),
                selection,
                keyboard,
                multiline: xrack_runtime::is_multiline_text_input(node.kind),
                return_key,
                field_navigation,
                purpose: node.input_purpose(),
                assistance: node.keyboard_assistance(),
            },
        ))
    }

    pub(crate) fn refresh_native_editor(&mut self, renderer: &mut Renderer) {
        if self.component.scene_dirty()
            || !self.focus.is_empty()
            || !self.scroll.is_empty()
            || !self
                .input_scene
                .ptr_eq(&Rc::downgrade(&self.component.render_shared()))
        {
            self.refresh_input_frame(renderer);
        }
        self.flush_pointer_carets(renderer, Instant::now());
        if let Some(frame) = &self.frame {
            self.input.sync_editor(frame.scene());
        }
    }

    pub(crate) fn autofill_text(&mut self, target: &Target, value: &str) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _focus = self.focus.enter();
        let _scroll = self.scroll.enter();
        self.reveal_editor_caret |= self.input.focused.as_ref() == Some(target);
        self.input
            .autofill_text(&mut self.component, scene, layout, target, value)
    }

    pub(crate) fn native_editor_action(
        &mut self,
        renderer: &mut Renderer,
        action: EmbeddedEditorAction,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _focus = self.focus.enter();
        let _scroll = self.scroll.enter();
        let navigation = match action {
            EmbeddedEditorAction::Submit => None,
            EmbeddedEditorAction::PreviousField => Some(true),
            EmbeddedEditorAction::NextField => Some(false),
        };
        if self.table_editing() {
            return navigation.is_none()
                && matches!(
                    self.input.finish_table_edit(&mut self.component, scene),
                    TableEditCommit::Changed | TableEditCommit::Unchanged
                );
        }
        let Some((submission, control)) =
            self.input
                .submit_editor(&mut self.component, scene, layout, navigation)
        else {
            return false;
        };
        if let Some(control) = control
            && !self
                .component
                .control_at(scene, &control.path, control.action)
        {
            return false;
        }
        self.refresh_native_editor(renderer);
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            self.reveal_editor_caret = true;
            if self
                .input
                .finish_editor_submission(scene, layout, submission)
            {
                self.refresh_input_frame(renderer);
            } else {
                self.input.sync_editor(scene);
            }
        }
        true
    }

    pub(crate) fn apply_native_edit(
        &mut self,
        renderer: &mut Renderer,
        edit: EmbeddedTextEdit<'_>,
    ) -> bool {
        let Some([anchor, focus]) = embedded_text_offsets(edit.text, edit.selection) else {
            return false;
        };
        if let Some(frame) = self.frame.as_ref()
            && let Some(node) = self.input.focused_text_client(frame.scene())
        {
            use xrack_runtime::TextClientEvent;
            let Some(client) = node.text_client() else {
                return false;
            };
            if client.text.as_ref() != edit.expected {
                return false;
            }
            if let Some(marked) = edit.marked {
                let Some([start, end]) = embedded_text_offsets(edit.text, marked) else {
                    return false;
                };
                let Some(text) = edit.text.get(start..end) else {
                    return false;
                };
                return node.send_text_event(TextClientEvent::Preedit {
                    text,
                    cursor: Some((
                        anchor.clamp(start, end) - start,
                        focus.clamp(start, end) - start,
                    )),
                });
            }
            if edit.expected != edit.text
                && !node.send_text_event(TextClientEvent::Replace {
                    start: 0,
                    end: client.text.len(),
                    text: edit.text,
                })
            {
                return false;
            }
            return node.send_text_event(TextClientEvent::Select { anchor, focus });
        }
        if self
            .frame
            .as_ref()
            .is_some_and(|frame| self.input.list_typeahead_focus(frame.scene()).is_some())
        {
            if edit.marked.is_none() && !edit.text.is_empty() {
                self.list_typeahead_text(edit.text);
            }
            return true;
        }
        if let Some(marked) = edit.marked {
            let Some([start, end]) = embedded_text_offsets(edit.text, marked) else {
                return false;
            };
            let Some(editor) = self.input.editor.as_mut().filter(|_| start <= end) else {
                return false;
            };
            let cursor = |position: usize| position.clamp(start, end) - start;
            editor.set_native_preedit(
                edit.expected,
                edit.text,
                start..end,
                cursor(anchor.min(focus))..cursor(anchor.max(focus)),
            );
            self.clipboard_edit = None;
            self.reveal_editor_caret = true;
            return true;
        }
        let target = self.input.focused.clone();
        if let Some(editor) = &mut self.input.editor {
            editor.set_preedit(String::new(), None);
        }
        let text_changed = edit.text != edit.expected;
        if text_changed {
            self.edit_from(EditAction::ReplaceAll(edit.text), EditSource::Ime);
            self.refresh_native_editor(renderer);
        }
        if self.input.focused != target {
            // A text-written callback can legitimately move focus to a different editor.
            return text_changed;
        }
        let Some((_, editor)) = self.native_editor() else {
            return false;
        };
        if editor.text != edit.text {
            // Validators, input masks, and edited callbacks can normalize the buffer.
            return text_changed && editor.text != edit.expected;
        }
        if editor.selection != edit.selection {
            if let Some(editor) = &mut self.input.editor {
                editor.set_selection(
                    edit.text,
                    anchor,
                    TextPosition {
                        offset: focus,
                        trailing: false,
                    },
                );
            }
            if !text_changed {
                self.input.break_text_edit_group();
            }
        }
        self.clipboard_edit = None;
        self.reveal_editor_caret = true;
        true
    }

    /// Return `None` when a control leaves the current composition active.
    pub(crate) fn preedit_commit_for_pointer(&self, point: Point) -> Option<bool> {
        let frame = self.frame.as_ref()?;
        let target = self.input.target_at(frame.scene(), frame.layout(), point);
        if target.as_ref() == self.input.focused.as_ref() {
            return Some(false);
        }
        if target
            .as_ref()
            .and_then(|target| target.node_in(frame.scene()))
            .is_some_and(|node| !node.boolean("focus-on-click", true))
        {
            return None;
        }
        Some(true)
    }

    pub(crate) fn commit_native_preedit(
        &mut self,
        renderer: &mut Renderer,
        session: u64,
        expected: &str,
    ) -> bool {
        let Some(editor) = self
            .input
            .editor
            .as_ref()
            .filter(|edit| !edit.preedit.is_empty())
        else {
            return false;
        };
        // Commit the displayed buffer through the same validators and callbacks as an IME commit.
        let selection = editor.selection(expected);
        let caret = selection.start + editor.preedit_cursor.unwrap_or(editor.preedit.len());
        let mut text = expected.to_owned();
        text.replace_range(selection, &editor.preedit);
        let caret = text[..caret].encode_utf16().count();
        self.apply_native_edit(
            renderer,
            EmbeddedTextEdit {
                session,
                expected,
                text: &text,
                selection: [caret; 2],
                marked: None,
            },
        )
    }

    pub(crate) fn clear_native_preedit(&mut self) {
        if let Some(editor) = &mut self.input.editor {
            editor.set_preedit(String::new(), None);
            self.reveal_editor_caret = true;
        }
    }

    fn edit_from(&mut self, action: EditAction<'_>, source: EditSource) {
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            if let EditAction::Insert(text) = action
                && self
                    .input
                    .send_text_event(scene, xrack_runtime::TextClientEvent::Commit(text))
            {
                return;
            }
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            if source == EditSource::Keyboard {
                let navigation = match action {
                    EditAction::Left(extend) => Some((NavigationKey::Left, extend)),
                    EditAction::Right(extend) => Some((NavigationKey::Right, extend)),
                    EditAction::Home(extend) => Some((NavigationKey::Home, extend)),
                    EditAction::End(extend) => Some((NavigationKey::End, extend)),
                    _ => None,
                };
                if let Some((key, extend)) = navigation
                    && self.input.focused_tree_or_split(scene, layout)
                {
                    self.navigate(key, extend);
                    return;
                }
                if matches!(action, EditAction::Insert(" " | "\n"))
                    && let Some(ControlInput { path, action }) =
                        self.input.tree_toggle(scene, layout)
                {
                    self.component.control_at(scene, &path, action);
                    return;
                }
            }
            let enter =
                source == EditSource::Keyboard && matches!(action, EditAction::Insert("\n"));
            if enter {
                if self.table_editing() {
                    self.input.finish_table_edit(&mut self.component, scene);
                    return;
                }
                if self.input.begin_table_edit(scene, layout) {
                    return;
                }
                if let Some(target) = &self.input.focused
                    && let Some(node) = scene.interactive_at_path(&target.path)
                {
                    let action = if xrack_runtime::combo_editable(node) {
                        Some(xrack_runtime::ControlAction::AcceptComboText)
                    } else if node.kind == ItemKind::SearchField {
                        Some(xrack_runtime::ControlAction::SubmitSearch)
                    } else {
                        None
                    };
                    if let Some(action) = action {
                        self.component.control_at(scene, &target.path, action);
                        return;
                    }
                    if xrack_runtime::is_text_input(node.kind)
                        && !xrack_runtime::is_multiline_text_input(node.kind)
                    {
                        if node.accepts_text_submission()
                            && !self.component.dispatch_at(scene, &target.path, "accepted")
                            && let Some(ControlInput { path, action }) =
                                self.input.dialog_accept(scene, layout)
                        {
                            self.component.control_at(scene, &path, action);
                        }
                        return;
                    }
                }
            } else if source == EditSource::Keyboard && matches!(action, EditAction::Insert(_)) {
                self.input.begin_table_typing(scene, layout);
            }
            let spin = self
                .input
                .focused
                .as_ref()
                .and_then(|target| scene.interactive_at_path(&target.path))
                .filter(|node| xrack_runtime::is_spin_box(node.kind));
            self.reveal_editor_caret |= self.input.editor.is_some();
            if let Some(node) = spin {
                if enter {
                    if let Some(ControlInput { path, action }) = self.input.commit_spin_draft() {
                        self.component.control_at(scene, &path, action);
                    }
                } else {
                    self.input
                        .edit_spin_from(node, action, source, Instant::now());
                }
            } else {
                self.input
                    .edit_text(&mut self.component, scene, action, source, Instant::now());
            }
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(target) = self.input.table_paste_target(scene, layout)
        {
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            if let Some(apply) = target.prepare(&*self.component, scene) {
                apply(text);
            }
            return;
        }
        self.edit_from(EditAction::Insert(text), EditSource::Paste);
    }

    pub fn replay_edit(&mut self, redo: bool) {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some(path) = self.input.table_edit_history_target(scene, layout) {
            self.component.replay_table_edit_at(scene, path, redo);
        } else {
            self.input
                .replay_text_edit(&mut self.component, scene, redo);
        }
    }

    fn table_editing(&self) -> bool {
        self.input
            .focused
            .as_ref()
            .is_some_and(|target| self.input.table_cell_editing(&target.path))
    }

    /// A complete key stroke from the editing protocol.
    pub fn navigate(&mut self, key: NavigationKey, extend: bool) {
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let modifiers = xrack_runtime::KeyModifiers {
            shift: extend,
            ..Default::default()
        };
        if self.navigation_control_key(key, modifiers, true) {
            self.navigation_control_key(key, modifiers, false);
        }
    }

    pub fn table_tab_enabled(&self) -> bool {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, _)| self.input.tab_edit_origin(scene).is_some())
    }

    pub fn table_tab(&mut self, backward: bool) {
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let Some(origin) = self.input.tab_edit_origin(scene) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if matches!(
            self.input.finish_table_edit(&mut self.component, scene),
            TableEditCommit::Changed | TableEditCommit::Unchanged
        ) {
            self.table_tab = Some((origin, backward));
        }
    }

    pub fn delay_keyboard_enabled(&self) -> bool {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, _)| {
                self.input
                    .focused
                    .as_ref()
                    .and_then(|target| scene.interactive_at_path(&target.path))
                    .is_some_and(|node| node.kind == ItemKind::DelayButton)
            })
    }

    pub fn press_delay_key(&mut self, key: ActivationKey) -> bool {
        if self.delay_key.is_some()
            || self.pointer_capture.is_some()
            || !self.delay_keyboard_enabled()
        {
            return false;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        self.input.key_press_with_scene(scene, key);
        self.input
            .begin_key_delay(scene, layout, key, Instant::now());
        self.delay_key = Some(key);
        true
    }

    pub fn release_delay_key(&mut self, key: ActivationKey) -> bool {
        if self.delay_key != Some(key) {
            return false;
        }
        self.delay_key = None;
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some(ControlInput { path, action }) =
            self.input.advance_delay(scene, layout, Instant::now())
        {
            self.component.control_at(scene, &path, action);
        }
        if let Some(target) = self.input.key_release_with_scene(scene, key)
            && scene.interactive_at_path(&target.path).is_some_and(|node| {
                node.kind == ItemKind::DelayButton && node.boolean("checked", false)
            })
        {
            self.component.control_at(
                scene,
                &target.path,
                xrack_runtime::ControlAction::DelayButton(false),
            );
        }
        true
    }

    pub fn cancel_delay_key(&mut self) -> bool {
        if let Some(key) = self.delay_key.take() {
            self.input.key_release_target(key);
            return true;
        }
        false
    }

    pub fn press_contact(&mut self, contact: PointerContact, point: Point, pan: bool) -> bool {
        self.press_contact_at(contact, point, pan, Instant::now())
    }

    pub(crate) fn press_contact_at(
        &mut self,
        contact: PointerContact,
        point: Point,
        pan: bool,
        sampled_at: Instant,
    ) -> bool {
        self.host_fling_contact = None;
        self.input.cancel_host_fling_handoff();
        if self.touch_scale_rotate(contact, point, TouchPhase::Started) {
            return true;
        }
        let mut captured = false;
        if contact.primary {
            if contact.event.is_touch {
                self.leave();
            } else {
                self.hover_pointer = Some(point);
            }
            if pan {
                captured = self.begin_pan(point);
            } else if contact.event.button == PointerButton::Primary {
                captured = self.begin_pointer_for_device(
                    point,
                    contact.event.is_touch,
                    contact.event.modifiers.control || contact.event.modifiers.meta,
                );
                if contact.event.is_touch
                    && self.pointer_capture.is_none()
                    && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                    && self.input.begin_scroll_gesture(
                        scene,
                        layout,
                        point,
                        sampled_at,
                        ScrollGestureKind::Touch,
                    )
                {
                    self.pointer_capture = Some(PointerCapture::ScrollGesture);
                    captured = true;
                }
            }
            self.widget_contact = self.pointer_capture.is_some().then_some(contact.id);
        }

        if matches!(
            self.pointer_capture,
            Some(
                PointerCapture::ScrollBar { .. }
                    | PointerCapture::TableSelection
                    | PointerCapture::TableResize
                    | PointerCapture::TableReorder
            )
        ) {
            return true;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return captured;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if !contact.event.is_touch {
            self.input.pointer_move(scene, layout, point);
            if contact.primary && contact.event.button == PointerButton::Primary {
                if self.pointer_capture.is_none()
                    && !self.input.menu_open()
                    && !self.input.choice_open()
                    && let Some(caret) = self.input.hovered.as_ref().and_then(|target| {
                        PointerCaret::new(
                            &self.input,
                            scene,
                            layout,
                            target,
                            point,
                            point,
                            contact.event.modifiers.shift,
                        )
                    })
                {
                    self.input.pointer_press_in_scene(scene, layout);
                    self.input.spin_press(scene, layout);
                    let caret = caret.mouse_press(&mut self.input, Instant::now());
                    self.pointer_carets.clear();
                    self.pointer_carets.push(caret);
                    self.clipboard_edit = None;
                    self.pointer_capture = Some(PointerCapture::TextSelection);
                    return true;
                }
                self.input.arm_drag(scene, layout, point);
                self.drag_contact = self.input.drag_position().map(|_| DragContact {
                    id: contact.id,
                    requested: contact.event.modifiers.drag_action(),
                    captured: false,
                });
                if self.pointer_capture.is_none()
                    && self.input.press_table_drag_selection(
                        scene,
                        layout,
                        contact.event.modifiers.control || contact.event.modifiers.meta,
                    )
                {
                    self.input.spin_press(scene, layout);
                    self.pointer_capture = Some(PointerCapture::TableSelection);
                    return true;
                }
            }
        }
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers
            .begin(&mut context, contact, point, Instant::now())
            || captured
    }

    pub(crate) fn touch_scroll_axes(&self, id: u64) -> Option<[bool; 2]> {
        if self.widget_contact != Some(id)
            || !matches!(self.pointer_capture, Some(PointerCapture::ScrollGesture))
            || self.direct_pointers.contains(id)
            || self
                .scale_rotate
                .observes_touch(scale_rotate_gestures::ContactId((), id))
            || self.embedded_selection_drag.is_some()
        {
            return None;
        }
        let (scene, layout) = self.frame.as_ref()?.parts();
        self.input.touch_scroll_axes(scene, layout)
    }

    pub(crate) fn set_host_scroll_axes(&mut self, id: u64, axes: [bool; 2]) {
        if self.widget_contact == Some(id) {
            self.input.set_host_scroll_axes(axes);
            self.host_fling_contact = axes.contains(&true).then_some(id);
        }
    }

    pub(crate) fn take_host_scroll(&mut self, id: u64) -> [f32; 4] {
        if self.widget_contact == Some(id) {
            self.input.take_host_scroll()
        } else {
            [0.0; 4]
        }
    }

    pub(crate) fn host_scroll_fling(&self, id: u64, sampled_at: Instant) -> [f32; 2] {
        if self.widget_contact == Some(id) {
            self.input.host_scroll_fling(sampled_at)
        } else {
            [0.0; 2]
        }
    }

    pub(crate) fn take_host_fling_handoff(&mut self, id: u64) -> (bool, Option<[f32; 4]>) {
        if self.host_fling_contact != Some(id) {
            return (false, None);
        }
        let (pending, sample) = self.input.take_host_fling_handoff();
        if !pending {
            self.host_fling_contact = None;
        }
        (pending, sample)
    }

    pub(crate) fn cancel_host_fling(&mut self, id: u64) {
        if self.host_fling_contact == Some(id) {
            self.host_fling_contact = None;
            self.input.cancel_scroll_gesture();
        }
    }

    pub fn move_contact(&mut self, contact: PointerContact, point: Point) -> bool {
        self.move_contact_at(contact, point, Instant::now())
    }

    pub(crate) fn move_contact_at(
        &mut self,
        contact: PointerContact,
        point: Point,
        sampled_at: Instant,
    ) -> bool {
        if self.touch_scale_rotate(contact, point, TouchPhase::Moved)
            || self.move_drag_contact(contact, point)
        {
            return true;
        }
        let mut changed = contact.primary && self.move_pointer_at(point, sampled_at);
        if !contact.event.is_touch {
            changed |= self.hover(point);
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return changed;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers.advance(&mut context, contact, point) || changed
    }

    pub fn finish_contact(
        &mut self,
        contact: PointerContact,
        point: Point,
        click: bool,
        canceled: bool,
    ) -> bool {
        self.finish_contact_at(contact, point, click, canceled, Instant::now())
    }

    pub(crate) fn finish_contact_at(
        &mut self,
        contact: PointerContact,
        point: Point,
        click: bool,
        canceled: bool,
        sampled_at: Instant,
    ) -> bool {
        let phase = if canceled {
            TouchPhase::Cancelled
        } else {
            TouchPhase::Ended
        };
        if self.widget_contact == Some(contact.id) {
            self.widget_contact = None;
        }
        if self.touch_scale_rotate(contact, point, phase)
            || self.finish_drag_contact(contact, point, canceled)
        {
            self.last_button_click = None;
            self.discard_direct_contact(contact, point);
            return true;
        }
        if !self.direct_pointers.contains(contact.id) {
            if !contact.primary {
                return false;
            }
            if contact.event.button == PointerButton::Primary {
                self.direct_pointers.clear_click();
            }
            return if canceled {
                self.last_button_click = None;
                self.cancel_widget_capture()
            } else {
                self.release_pointer_with_modifiers(
                    point,
                    click && contact.event.button == PointerButton::Primary,
                    contact.event.modifiers,
                    contact.event.is_touch,
                    sampled_at,
                )
            };
        }
        if contact.primary {
            self.last_button_click = None;
        }
        if !canceled && contact.primary {
            self.move_pointer_at(point, sampled_at);
            if !contact.event.is_touch {
                self.hover(point);
            }
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        let Some(release) = self
            .direct_pointers
            .release(&mut context, contact, point, canceled)
        else {
            return false;
        };
        let activate = if contact.primary
            && matches!(self.pointer_capture, Some(PointerCapture::ScrollGesture))
        {
            self.pointer_capture = None;
            if canceled {
                self.input.cancel_scroll_table_drag();
                self.input.cancel_scroll_gesture();
                false
            } else {
                let end = self.input.end_scroll_gesture_sample(
                    scene,
                    layout,
                    point,
                    sampled_at,
                    Instant::now(),
                );
                if let Some(ControlInput { path, action }) = end.control {
                    self.component.control_at(scene, &path, action);
                }
                end.tap
            }
        } else if !contact.event.is_touch && contact.event.button == PointerButton::Primary {
            self.input.pointer_release_target() == release.target
        } else {
            false
        };
        if activate && let Some(target) = release.target {
            let mut context = PointerContext {
                input: &mut self.input,
                component: &mut self.component,
                scene,
                layout,
            };
            self.direct_pointers
                .click(&mut context, &target, contact, point, Instant::now());
            if contact.primary && contact.event.is_touch {
                self.note_text_editor_tap(point);
            }
        } else if contact.primary && contact.event.button == PointerButton::Primary {
            self.direct_pointers.clear_click();
        }
        true
    }

    fn note_text_editor_tap(&mut self, point: Point) {
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            self.tapped_text_editor = self
                .input
                .touch_text_target(scene, layout, point)
                .is_some_and(|target| self.input.focused.as_ref() == Some(&target));
        }
    }

    pub(crate) fn take_touch_keyboard_request(&mut self) -> Option<EmbeddedKeyboardRequest> {
        let tapped_editor = std::mem::take(&mut self.tapped_text_editor);
        if self.input.take_scroll_keyboard_dismissal() {
            Some(EmbeddedKeyboardRequest::Dismiss)
        } else if tapped_editor {
            Some(EmbeddedKeyboardRequest::Show)
        } else {
            None
        }
    }

    fn cancel_contact_capture<const N: usize>(&mut self, contacts: [u64; N]) {
        if self
            .widget_contact
            .is_none_or(|owner| contacts.contains(&owner))
        {
            self.cancel_widget_capture();
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        for id in contacts {
            self.direct_pointers.cancel(&mut context, id);
        }
        self.direct_pointers.clear_click();
    }

    fn discard_direct_contact(&mut self, contact: PointerContact, point: Point) {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers
            .release(&mut context, contact, point, true);
    }

    fn touch_scale_rotate(
        &mut self,
        contact: PointerContact,
        point: Point,
        phase: TouchPhase,
    ) -> bool {
        if !contact.event.is_touch {
            return false;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let (consumed, deliveries) = self.scale_rotate.touch(
            &scale_rotate_gestures::Context {
                scene: &scene,
                layout,
                input: &self.input,
            },
            scale_rotate_gestures::ContactId((), contact.id),
            phase,
            point,
        );
        if deliveries
            .iter()
            .flatten()
            .any(|event| event.event == "started")
            && let scale_rotate_gestures::GrabHandoff::Contacts(pair) =
                self.scale_rotate.exclusive_handoff()
        {
            let contacts = pair.map(|id| id.1);
            if self
                .drag_contact
                .as_ref()
                .is_some_and(|drag| contacts.contains(&drag.id))
            {
                self.drag_contact = None;
                let update = self.input.cancel_drag();
                self.dispatch_drag(update, &scene);
            }
            self.cancel_contact_capture(contacts);
        }
        for delivery in deliveries.into_iter().flatten() {
            delivery.apply(&mut self.component, &scene);
        }
        consumed
    }

    fn move_drag_contact(&mut self, contact: PointerContact, point: Point) -> bool {
        let Some(drag) = self
            .drag_contact
            .as_mut()
            .filter(|drag| drag.id == contact.id)
        else {
            return false;
        };
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        drag.requested = contact.event.modifiers.drag_action();
        let update = self
            .input
            .drag_motion(&scene, layout, point, drag.requested);
        let started = update.captured && !drag.captured;
        drag.captured |= update.captured;
        let captured = drag.captured;
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if started {
            self.cancel_contact_capture([contact.id]);
        }
        self.dispatch_drag(update, &scene);
        captured
    }

    fn finish_drag_contact(
        &mut self,
        contact: PointerContact,
        point: Point,
        canceled: bool,
    ) -> bool {
        if !self
            .drag_contact
            .as_ref()
            .is_some_and(|drag| drag.id == contact.id)
        {
            return false;
        }
        let Some(drag) = self.drag_contact.take() else {
            return false;
        };
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return drag.captured;
        };
        let scene = scene.clone();
        let update = if canceled {
            self.input.cancel_drag()
        } else {
            self.input
                .finish_drag(&scene, layout, point, contact.event.modifiers.drag_action())
        };
        let captured = drag.captured || update.captured;
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene);
        captured
    }

    fn dispatch_drag(&mut self, update: DragUpdate, scene: &Node) -> bool {
        let mut changed = update.captured;
        for event in update.events {
            changed |= event.apply(&mut self.component, scene);
        }
        changed
    }

    pub fn file_drag(
        &mut self,
        sequence: u64,
        point: Point,
        paths: Vec<String>,
        drop: bool,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let paths: std::sync::Arc<[String]> = paths.into();
        let event = if drop {
            let Some(target) = self
                .input
                .file_drop_scope(layout)
                .target(&scene, layout, point, &paths)
            else {
                return self.leave_file_drag(sequence);
            };
            FileDragInput::Dropped {
                sequence,
                point,
                paths,
                target,
            }
        } else {
            FileDragInput::Moved {
                sequence,
                point,
                paths,
            }
        };
        let update = self.input.file_drag_event(&scene, layout, event);
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene)
    }

    pub fn leave_file_drag(&mut self, sequence: u64) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let update = self
            .input
            .file_drag_event(&scene, layout, FileDragInput::Left { sequence });
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene)
    }

    pub(crate) fn native_file_drag(&mut self, event: FileDragInput) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let update = self.input.file_drag_event(&scene, layout, event);
        let dropped = update
            .events
            .iter()
            .any(|event| matches!(event.event, xrack_runtime::DragEvent::FilesDropped(_)));
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene);
        dropped
    }

    pub(crate) fn clear_native_file_drag(&mut self) {
        self.input.clear_file_drag();
    }

    pub fn begin_pointer(&mut self, point: Point) -> bool {
        self.begin_pointer_for_device(point, false, false)
    }

    fn begin_pointer_for_device(&mut self, point: Point, touch: bool, additive: bool) -> bool {
        let cancelled = self.cancel_pointer_captures()
            | self.cancel_delay_key()
            | self.cancel_composition_session(None);
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return cancelled;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let scroll_bar = if touch {
            self.input.touch_scroll_bar_press(scene, layout, point)
        } else {
            self.input.pointer_move(scene, layout, point);
            self.input.scroll_bar_press(scene, layout)
        };
        if let Some(update) = scroll_bar {
            update.apply(&mut self.component, scene);
            self.pointer_capture = Some(PointerCapture::ScrollBar { touch });
            return true;
        }
        if !touch && self.input.press_table_selection_handle(scene, layout) {
            self.pointer_capture = Some(PointerCapture::TableSelection);
            return true;
        }
        if !touch && (self.input.table_resize_cursor() || self.input.table_row_resize_cursor()) {
            self.input.pointer_press_in_scene(scene, layout);
            self.pointer_capture = Some(PointerCapture::TableResize);
            return true;
        }
        if !touch && self.input.press_table_reorder(scene, layout) {
            self.pointer_capture = Some(PointerCapture::TableReorder);
            return true;
        }
        if self.begin_split_drag(point) {
            self.pointer_capture = Some(PointerCapture::Split);
            return true;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return cancelled;
        };
        if self.input.range_pointer_press(scene, layout, point) {
            self.pointer_capture = Some(PointerCapture::Range);
            if let Some(input) = self.input.slider_press(scene, layout) {
                self.component
                    .adjust_range_at(scene, &input.path, input.action);
            }
            return true;
        }
        if touch {
            // Keep the full touch route available to arbitrate tap versus pan,
            // including when the initial target is on a 3D material surface.
            return cancelled;
        }
        if self.input.begin_scroll_gesture_with_selection(
            scene,
            layout,
            point,
            Instant::now(),
            ScrollGestureKind::MouseControl,
            additive,
        ) {
            self.pointer_capture = Some(PointerCapture::ScrollGesture);
            return true;
        }
        self.input.pointer_move(scene, layout, point);
        let hovered = self
            .input
            .hovered
            .as_ref()
            .and_then(|target| scene.interactive_at_path(&target.path));
        let observed = hovered.is_some_and(|node| node.button_press_handle().is_some());
        let texture = self.input.texture_pointer_active();
        if !texture
            && !observed
            && !hovered.is_some_and(|node| {
                (node.kind == ItemKind::DelayButton && !node.boolean("checked", false))
                    || (node.kind.is_push_button()
                        && (node.boolean("auto-repeat", false) || node.press_and_hold_handler))
            })
        {
            return cancelled;
        }
        self.input.pointer_press_in_scene(scene, layout);
        let now = Instant::now();
        self.input.begin_pointer_delay(scene, layout, now);
        self.pointer_capture =
            if self.input.begin_pointer_button_hold(scene, layout, now) || observed || texture {
                Some(PointerCapture::ButtonHold)
            } else if self.input.delay_deadline().is_some() {
                Some(PointerCapture::Delay)
            } else {
                self.input.cancel_press();
                return cancelled;
            };
        true
    }

    pub fn begin_pan(&mut self, point: Point) -> bool {
        let cancelled = self.cancel_pointer_captures() | self.cancel_delay_key();
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return cancelled;
        };
        if !self.input.begin_scroll_gesture(
            scene,
            layout,
            point,
            Instant::now(),
            ScrollGestureKind::MousePan,
        ) {
            return cancelled;
        }
        self.pointer_capture = Some(PointerCapture::ScrollGesture);
        true
    }

    pub fn move_pointer(&mut self, point: Point) -> bool {
        self.move_pointer_at(point, Instant::now())
    }

    fn move_pointer_at(&mut self, point: Point, sampled_at: Instant) -> bool {
        match self.pointer_capture {
            Some(PointerCapture::Split) => self.move_split_drag(point),
            Some(PointerCapture::ScrollGesture) => self
                .frame
                .as_ref()
                .map(PreparedFrame::parts)
                .is_some_and(|(scene, layout)| {
                    let moved = self
                        .input
                        .move_scroll_gesture(scene, layout, point, sampled_at);
                    moved || self.input.has_pending_swipe_events()
                }),
            Some(PointerCapture::ScrollBar { touch }) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                let update = if touch {
                    Some(self.input.touch_scroll_bar_drag(scene, layout, point))
                } else {
                    self.input.pointer_move(scene, layout, point);
                    self.input.scroll_bar_drag(scene, layout)
                };
                update.is_some_and(|update| update.apply(&mut self.component, scene))
            }
            Some(PointerCapture::TableResize) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                let changed = self.input.pointer_move(scene, layout, point);
                if let Some(ControlInput { path, action }) = self
                    .input
                    .table_resize_drag(scene, layout)
                    .or_else(|| self.input.table_row_resize_drag(scene, layout))
                {
                    self.component.control_at(scene, &path, action) || changed
                } else {
                    changed
                }
            }
            Some(PointerCapture::TextSelection) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                if self.input.pointer_position() == Some(point) {
                    return false;
                }
                self.input.pointer_move(scene, layout, point);
                let Some(caret) =
                    PointerCaret::from_pressed(&self.input, scene, layout, point, true)
                else {
                    return false;
                };
                // Preserve a queued press and coalesce later drag positions.
                if self.pointer_carets.len() == 2 {
                    self.pointer_carets.pop();
                }
                self.pointer_carets.push(caret.during_drag());
                true
            }
            Some(PointerCapture::TableReorder) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let moved = self.input.pointer_move(scene, layout, point);
                let now = Instant::now();
                self.input.table_row_move_drag(layout, now)
                    || self.input.table_column_move_drag(layout, now)
                    || moved
            }
            Some(PointerCapture::TableSelection) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _focus = self.focus.enter();
                let moved = self.input.pointer_move(scene, layout, point);
                self.input.move_table_drag_selection(layout, Instant::now()) || moved
            }
            Some(PointerCapture::Range) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                if self.input.pointer_position() == Some(point) {
                    return false;
                }
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                self.input.pointer_move(scene, layout, point);
                if let Some(input) = self.input.slider_drag(scene, layout) {
                    self.component
                        .adjust_range_at(scene, &input.path, input.action);
                }
                true
            }
            Some(PointerCapture::Delay | PointerCapture::ButtonHold) => {
                let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                    return false;
                };
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                self.input.pointer_move(scene, layout, point);
                if let Some(ControlInput { path, action }) =
                    self.input.advance_delay(scene, layout, Instant::now())
                {
                    self.component.control_at(scene, &path, action);
                }
                true
            }
            None => false,
        }
    }

    pub fn release_pointer(&mut self, point: Point, click: bool) -> bool {
        self.release_pointer_with_modifiers(point, click, Default::default(), false, Instant::now())
    }

    fn release_pointer_with_modifiers(
        &mut self,
        point: Point,
        click: bool,
        modifiers: xrack_runtime::KeyModifiers,
        touch: bool,
        sampled_at: Instant,
    ) -> bool {
        let previous = self.last_button_click.take();
        if matches!(self.pointer_capture, Some(PointerCapture::ScrollGesture)) {
            self.pointer_capture = None;
            let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                return false;
            };
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            let end = self.input.end_scroll_gesture_sample(
                scene,
                layout,
                point,
                sampled_at,
                Instant::now(),
            );
            if let Some(ControlInput { path, action }) = end.control {
                self.component.control_at(scene, &path, action);
            } else if end.tap {
                self.click_with_modifiers(point, modifiers, touch, previous, true);
            }
            return true;
        }
        if let Some(PointerCapture::ScrollBar { touch }) = self.pointer_capture {
            self.pointer_capture = None;
            let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
                return false;
            };
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            let update = if touch {
                self.input.release_touch_scroll_bar(scene, layout, point)
            } else {
                self.input.pointer_move(scene, layout, point);
                self.input.release_scroll_bar(scene, layout)
            };
            if let Some(update) = update {
                update.apply(&mut self.component, scene);
            }
            return true;
        }
        if let Some(capture @ (PointerCapture::TableSelection | PointerCapture::TableReorder)) =
            self.pointer_capture
        {
            self.move_pointer(point);
            self.pointer_capture = None;
            let committed = match capture {
                PointerCapture::TableReorder => self.finish_table_reorder(),
                _ => self.finish_table_selection(),
            };
            if !committed {
                if click {
                    self.release_pressed_click(modifiers, touch, previous, false);
                } else {
                    self.input.cancel_press();
                }
            }
            return true;
        }
        if matches!(
            self.pointer_capture,
            Some(PointerCapture::TextSelection | PointerCapture::ButtonHold)
        ) {
            self.move_pointer(point);
            self.pointer_capture = None;
            if click {
                self.release_pressed_click(modifiers, touch, previous, false);
            } else {
                self.input.cancel_press();
            }
            return true;
        }
        if self.pointer_capture.is_some() {
            self.move_pointer(point);
            if matches!(self.pointer_capture, Some(PointerCapture::Range))
                && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                && let Some(input) = self.input.slider_release(scene, layout)
            {
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                self.component
                    .adjust_range_at(scene, &input.path, input.action);
            }
            self.cancel_pointer();
            return true;
        }
        if click {
            self.click_with_modifiers(point, modifiers, touch, previous, false);
        }
        click
    }

    fn finish_table_reorder(&mut self) -> bool {
        let row = self.input.table_row_move_claimed();
        if !row && !self.input.table_column_move_claimed() {
            return false;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            let action = if row {
                self.input.finish_table_row_move(scene, layout)
            } else {
                self.input.finish_table_column_move(scene, layout)
            };
            if let Some(ControlInput { path, action }) = action {
                self.component.control_at(scene, &path, action);
            }
        } else {
            self.input.cancel_press();
        }
        true
    }

    fn finish_table_selection(&mut self) -> bool {
        if !self.input.table_drag_selection_claimed() {
            return false;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
            && let Some(ControlInput { path, action }) =
                self.input.finish_table_drag_selection(scene, layout)
        {
            self.component.control_at(scene, &path, action);
        } else {
            self.input.cancel_table_drag_selection();
        }
        true
    }

    pub fn cancel_pointer(&mut self) -> bool {
        self.last_button_click = None;
        self.pending_button_double_click = None;
        self.pending_button_click = None;
        let canceled = self.cancel_pointer_captures();
        let scale_rotate = self.scale_rotate.cancel();
        let drag = self.input.cancel_drag();
        let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return canceled;
        };
        let scene = scene.clone();
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut changed = canceled || scale_rotate.is_some();
        if let Some(event) = scale_rotate {
            event.apply(&mut self.component, &scene);
        }
        changed |= self.dispatch_drag(drag, &scene);
        changed
    }

    pub(crate) fn cancel_touch_stream(&mut self) -> bool {
        let selection = self.embedded_selection_drag.take().is_some();
        self.pending_text_menu = None;
        self.input.finish_touch_selection_scroll();
        let changed = self.cancel_pointer();
        // A host-wide cancel ends every physical contact, so no later up will release held IDs.
        self.scale_rotate.reset();
        changed || selection
    }

    fn cancel_pointer_captures(&mut self) -> bool {
        let widgets = self.cancel_widget_capture();
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return widgets;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers.cancel_all(&mut context) || widgets
    }

    fn cancel_widget_capture(&mut self) -> bool {
        self.widget_contact = None;
        match self.pointer_capture.take() {
            Some(PointerCapture::Split) => self.finish_split_drag(),
            Some(PointerCapture::ScrollGesture) => {
                self.input.cancel_scroll_table_drag();
                self.input.cancel_scroll_gesture();
                true
            }
            Some(PointerCapture::TextSelection) => {
                self.pointer_carets.clear();
                self.input.cancel_press();
                true
            }
            Some(PointerCapture::ScrollBar { touch: true }) => self.input.finish_touch_scroll_bar(),
            Some(PointerCapture::ScrollBar { touch: false }) => self.input.finish_scroll_bar(),
            Some(
                PointerCapture::Delay
                | PointerCapture::ButtonHold
                | PointerCapture::Range
                | PointerCapture::TableSelection
                | PointerCapture::TableResize
                | PointerCapture::TableReorder,
            ) => {
                self.input.cancel_press();
                true
            }
            None => false,
        }
    }

    pub fn begin_split_drag(&mut self, point: Point) -> bool {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)
            .is_some_and(|(scene, layout)| self.input.touch_split_press(scene, layout, point))
    }

    pub fn move_split_drag(&mut self, point: Point) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        if !self.input.split_resize_active() {
            return false;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.input.pointer_move(scene, layout, point);
        if let Some(resize) = self.input.split_drag(scene, layout) {
            resize.apply(&mut self.component, scene);
        }
        true
    }

    pub fn finish_split_drag(&mut self) -> bool {
        self.input.finish_split_resize()
    }

    pub fn wheel(&mut self, point: Point, delta: Point, shift: bool) {
        self.wheel_event(
            point,
            WheelEvent {
                delta_x: xrack_runtime::Length(f64::from(delta.x)),
                delta_y: xrack_runtime::Length(f64::from(delta.y)),
                modifiers: xrack_runtime::KeyModifiers {
                    shift,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }

    pub fn wheel_event(&mut self, point: Point, event: WheelEvent) {
        self.wheel_input(point, event, None);
    }

    pub fn wheel_event_with_renderer(
        &mut self,
        renderer: &mut Renderer,
        point: Point,
        event: WheelEvent,
    ) {
        self.wheel_input(point, event, Some(renderer));
    }

    pub(crate) fn wheel_input(
        &mut self,
        point: Point,
        event: WheelEvent,
        mut renderer: Option<&mut Renderer>,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.input.pointer_move(scene, layout, point);
        self.input.dismiss_tooltip();
        let delta = Point {
            x: event.delta_x.0 as f32,
            y: event.delta_y.0 as f32,
        };
        let rows = if delta.y == 0.0 {
            0
        } else {
            delta.y.signum() as isize * ((delta.y.abs() / 28.0).round() as isize).max(1)
        };
        if self.input.menu_scroll(scene, layout, rows)
            || self.input.choice_scroll(scene, layout, rows)
        {
            self.input.reset_wheel_adjustment();
            return true;
        }
        let handled = self
            .input
            .wheel_route(scene, layout, event)
            .map(|route| route.dispatch(&mut self.component, scene));
        if handled == Some(EventResult::Accept) {
            self.input.reset_wheel_adjustment();
            return true;
        }
        if handled.is_some()
            && (self.component.scene_dirty() || !self.focus.is_empty() || !self.scroll.is_empty())
            && let Some(renderer) = renderer.as_deref_mut()
        {
            self.refresh_input_frame(renderer);
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let changed = match self
            .input
            .wheel_adjustment(scene, layout, event, Instant::now())
        {
            Some(WheelAdjustment::Pending) => true,
            Some(WheelAdjustment::Range(input)) => {
                self.component
                    .adjust_range_at(scene, &input.path, input.action)
            }
            Some(WheelAdjustment::Spin(input)) => {
                let scene = scene.clone();
                self.apply_control(&scene, input)
            }
            None => false,
        };
        if changed {
            return true;
        }
        if !event.modifiers.shift
            && delta.y.abs() > delta.x.abs()
            && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
        {
            let distance = if event.is_line {
                event.lines_y as f32
            } else {
                delta.y
            };
            match self
                .input
                .tumbler_scroll(scene, layout, distance, event.is_line)
            {
                TumblerScroll::Select(ControlInput { path, action }) => {
                    self.component.control_at(scene, &path, action);
                    return true;
                }
                TumblerScroll::Pending => return true,
                TumblerScroll::Unhandled => {}
            }
        }
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            let remaining = renderer.as_deref().map_or(delta, |renderer| {
                renderer
                    .text
                    .scroll_editor_area(&mut self.input, scene, layout, delta)
            });
            return self.input.scroll_wheel_in_scene(
                scene,
                layout,
                remaining,
                event.modifiers.shift && delta.x == 0.0,
            ) || remaining != delta;
        }
        false
    }

    pub fn escape(&mut self) {
        if self.cancel_composition_session(None) || self.input.dismiss_tooltip() {
            return;
        }
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.default_key(
            &KeyEvent {
                key: "Escape".into(),
                ..KeyEvent::default()
            },
            true,
            None,
            cfg!(target_os = "macos"),
        );
    }

    fn cancel_pointer_or_delay(&mut self) -> bool {
        if self.input.button_hold_deadline().is_some() {
            self.cancel_pointer();
            self.input.cancel_press();
            return true;
        }
        if matches!(self.pointer_capture, Some(PointerCapture::Delay)) {
            self.input.cancel_delay();
            return true;
        }
        self.cancel_pointer() || self.cancel_delay_key()
    }

    fn back_action(&self) -> Option<EmbeddedBack> {
        if !self.window_status.active {
            return None;
        }
        let (scene, layout) = self.prepared_frame()?.parts();
        if let Some(menu) = &self.embedded_text_menu
            && self.embedded_text_menu_is_current(menu.session())
        {
            return Some(EmbeddedBack::NativeTextMenu(menu.session()));
        }
        if self.input.menu_open() {
            let panels = self.input.menu_panels(scene, layout);
            return Some(
                panels
                    .last()
                    .map_or(EmbeddedBack::Blocked, |panel| EmbeddedBack::Menu {
                        session: panel.session(),
                        path: panel.path().to_vec(),
                    }),
            );
        }
        if self.input.choice_open() {
            // Reopening a choice on the same focused control starts a new
            // session. A gesture captured on the old one must not close it.
            let Some(menu) = self.input.choice_menu(scene, layout) else {
                return Some(EmbeddedBack::Blocked);
            };
            let Some(target) = self
                .input
                .focused
                .as_ref()
                .filter(|t| self.input.choice_is_open_for(&t.path))
            else {
                return Some(EmbeddedBack::Blocked);
            };
            return Some(EmbeddedBack::Choice {
                target: target.clone(),
                session: menu.session(),
            });
        }
        if let Some(target) = self.input.focused.as_ref()
            && self.input.table_cell_editing(&target.path)
        {
            return Some(EmbeddedBack::CellEdit(target.clone()));
        }
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.preedit.is_empty())
        {
            return Some(EmbeddedBack::Blocked);
        }
        if let Some(action) = self
            .input
            .dismiss_focused_swipe(scene, layout)
            .or_else(|| self.input.dialog_escape(scene, layout))
        {
            return Self::back_control(scene, action);
        }
        if self
            .input
            .overlay_layers(layout)
            .any(|path| self.input.allows_popup(layout, path))
        {
            return Some(EmbeddedBack::Blocked);
        }
        match self.input.window_stack_back(scene, layout) {
            WindowStackBack::None => None,
            WindowStackBack::Ambiguous => Some(EmbeddedBack::Blocked),
            WindowStackBack::Pop(action) => Self::back_control(scene, action),
        }
    }

    fn back_control(scene: &Node, action: ControlInput) -> Option<EmbeddedBack> {
        let node = scene.at_path(&action.path)?;
        let target = Target::from_node(
            action.path.clone(),
            node,
            false,
            scene.row_key_at(&action.path),
        );
        Some(EmbeddedBack::Control(target, action))
    }

    pub(crate) fn can_handle_back(&self) -> bool {
        self.back_action().is_some()
    }

    pub(crate) fn back_mode(&self) -> i32 {
        match self.back_action() {
            Some(EmbeddedBack::Control(
                _,
                ControlInput {
                    action: ControlAction::StackBack { .. },
                    ..
                },
            )) => 2,
            Some(_) => 1,
            None => 0,
        }
    }

    pub(crate) fn begin_back_gesture(&mut self) {
        self.discard_back_gesture();
        self.embedded_back_gesture = self.back_action();
    }

    pub(crate) fn edge_back_direction(&self) -> Option<xrack_runtime::LayoutDirection> {
        let (scene, layout) = self.prepared_frame()?.parts();
        let target = self.back_action()?;
        if matches!(
            target,
            EmbeddedBack::Control(
                _,
                ControlInput {
                    action: ControlAction::StackBack { .. },
                    ..
                }
            )
        ) && layout.has_leading_edge_drawer(scene)
        {
            return None;
        }
        Some(layout.layout_direction)
    }

    pub(crate) fn update_back_progress(&mut self, progress: f32) -> bool {
        let Some(EmbeddedBack::Control(target, _)) = self.embedded_back_gesture.as_ref() else {
            return false;
        };
        let Some(item) = self
            .frame
            .as_ref()
            .and_then(|frame| frame.layout().at_path(&target.path))
        else {
            return self.input.discard_system_back();
        };
        self.update_back_gesture(item.bounds.width * progress)
    }

    pub(crate) fn update_back_gesture(&mut self, displacement: f32) -> bool {
        if let Some(EmbeddedBack::Control(target, action)) = self.embedded_back_gesture.as_ref()
            && matches!(action.action, ControlAction::StackBack { .. })
            && self.back_action().as_ref() == self.embedded_back_gesture.as_ref()
            && let Some(frame) = &self.frame
        {
            return self
                .input
                .follow_system_back(frame.scene(), &target.path, displacement);
        }
        self.input.discard_system_back()
    }

    pub(crate) fn cancel_back_gesture(&mut self) {
        self.embedded_back_gesture = None;
        self.input.finish_system_back(false);
    }

    fn discard_back_gesture(&mut self) {
        self.embedded_back_gesture = None;
        self.input.discard_system_back();
    }

    // Invalidate as soon as a different target is presented. Comparing only
    // on release would let a gesture survive switching away and back.
    fn reconcile_back_gesture(&mut self) {
        if self.embedded_back_gesture.is_some() && self.back_action() != self.embedded_back_gesture
        {
            self.discard_back_gesture();
        }
    }

    pub(crate) fn commit_back_gesture(&mut self, renderer: &mut Renderer) {
        if let Some(target) = self.embedded_back_gesture.take() {
            self.perform_back(renderer, Some(target));
        }
    }

    pub(crate) fn handle_back(&mut self, renderer: &mut Renderer) -> bool {
        self.perform_back(renderer, None)
    }

    fn perform_back(&mut self, renderer: &mut Renderer, gesture: Option<EmbeddedBack>) -> bool {
        if !self.window_status.active {
            return false;
        }
        self.refresh_native_editor(renderer);
        let _canvas = self.canvas_callback_scope(renderer);
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let action = self.back_action();
        if let Some(gesture) = gesture {
            let current = action.as_ref() == Some(&gesture);
            if !current {
                self.input.discard_system_back();
                return true;
            }
            self.input.finish_system_back(true);
        }
        match action {
            Some(EmbeddedBack::NativeTextMenu(session)) => {
                self.dismiss_embedded_text_menu(session);
                self.input.set_touch_selection_handles(false);
            }
            Some(
                EmbeddedBack::Menu { .. } | EmbeddedBack::Choice { .. } | EmbeddedBack::CellEdit(_),
            ) => {
                self.escape_focused();
            }
            Some(EmbeddedBack::Control(_, action)) => {
                if let Some(frame) = &self.frame {
                    let scene = frame.scene().clone();
                    self.apply_control(&scene, action);
                }
            }
            Some(EmbeddedBack::Blocked) => {}
            None => return false,
        }
        true
    }

    fn escape_focused(&mut self) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        // A context menu can sit above a live table draft. Keep Back and
        // keyboard Escape in the same order as back_action.
        let was_open = self.input.menu_open() || self.input.choice_open();
        let action = if self.input.menu_open() {
            self.input
                .menu_key(scene, layout, xrack_layout::MenuKey::Escape)
        } else if self.input.choice_open() {
            self.input
                .choice_key(scene, layout, xrack_layout::ChoiceKey::Escape)
        } else if self.input.cancel_table_edit() || self.input.dismiss_combo_completion(scene) {
            return true;
        } else {
            self.input
                .dismiss_focused_swipe(scene, layout)
                .or_else(|| self.input.dialog_escape(scene, layout))
        };
        if let Some(ControlInput { path, action }) = action {
            self.component.control_at(scene, &path, action);
            return true;
        }
        was_open
    }

    pub fn click(&mut self, point: Point) {
        let previous = self.last_button_click.take();
        self.click_with_modifiers(point, Default::default(), false, previous, false);
    }

    fn click_with_modifiers(
        &mut self,
        point: Point,
        modifiers: xrack_runtime::KeyModifiers,
        touch: bool,
        previous: Option<ButtonClick<bool>>,
        replay: bool,
    ) {
        self.cancel_composition_session(None);
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.input.pointer_move(scene, layout, point);
        if !self.input.menu_open()
            && !self.input.choice_open()
            && let Some(ControlInput { path, action }) =
                self.input.popup_outside_press(scene, layout)
        {
            self.component.control_at(scene, &path, action);
        }
        if let Some(update) = self.input.scroll_bar_press(scene, layout) {
            for update in [Some(update), self.input.release_scroll_bar(scene, layout)]
                .into_iter()
                .flatten()
            {
                if let ScrollBarUpdate::Range(RangeInput { path, action }) = update {
                    self.component.adjust_range_at(scene, &path, action);
                }
            }
            return;
        }
        let action = if self.input.menu_press(scene, layout) {
            self.input.menu_release(scene, layout)
        } else if self.input.choice_press(scene, layout) {
            self.input.choice_release(scene, layout)
        } else if self.input.dialog_pointer_press(layout) {
            self.input.dialog_pointer_release(scene, layout)
        } else {
            let lifecycle = if replay {
                self.input.replay_tap_in_scene(scene, layout);
                false
            } else {
                self.input.pointer_press_in_scene(scene, layout);
                self.input
                    .dispatch_button_press_events(&mut self.component, scene, layout)
            };
            let pressed = self.input.slider_press(scene, layout);
            if let Some(RangeInput { path, action }) = &pressed {
                self.component.adjust_range_at(scene, path, *action);
            }
            let released = self.input.slider_release(scene, layout);
            if let Some(RangeInput { path, action }) = &released {
                self.component.adjust_range_at(scene, path, *action);
            }
            if pressed.is_some() || released.is_some() {
                self.input.pointer_release_target();
                return;
            }
            if let Some(caret) =
                PointerCaret::from_pressed(&self.input, scene, layout, point, modifiers.shift)
            {
                let caret = if touch || replay {
                    caret
                } else {
                    caret.mouse_press(&mut self.input, Instant::now())
                };
                self.pointer_carets.clear();
                self.pointer_carets.push(caret);
                self.clipboard_edit = None;
            }
            self.input.spin_press(scene, layout);
            self.release_pressed_click(modifiers, touch, previous, lifecycle);
            if touch {
                self.note_text_editor_tap(point);
            }
            return;
        };
        if let Some(input) = action {
            let scene = scene.clone();
            self.apply_control(&scene, input);
        }
    }

    fn release_pressed_click(
        &mut self,
        modifiers: xrack_runtime::KeyModifiers,
        touch: bool,
        previous: Option<ButtonClick<bool>>,
        pressed_handler_ran: bool,
    ) {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let selection = RowSelection::from_modifiers(modifiers, false);
        let action = self
            .input
            .spin_release(scene, layout)
            .or_else(|| self.input.control_part_release(scene, layout))
            .or_else(|| {
                self.input
                    .table_header_release(scene, selection, modifiers.alt)
            })
            .or_else(|| {
                let target = self.input.pointer_release_target();
                let lifecycle =
                    self.input
                        .dispatch_button_press_events(&mut self.component, scene, layout);
                let target = target?;
                if let Some(node) = scene.interactive_at_path(&target.path)
                    && node.kind == ItemKind::DelayButton
                {
                    return node.boolean("checked", false).then_some(ControlInput {
                        path: target.path,
                        action: xrack_runtime::ControlAction::DelayButton(false),
                    });
                }
                if let Some(change) = self
                    .input
                    .list_item_delegate_selection(scene, layout, &target)
                    && let Some(row) = target.row_key
                {
                    let change = change.with_row_selection(scene, selection);
                    let selection_only = selection != RowSelection::Replace
                        && matches!(change.action, ControlAction::TableSelection(_));
                    let changed = self
                        .component
                        .control_at(scene, &change.path, change.action);
                    if selection_only {
                        return None;
                    }
                    if changed {
                        self.list_item_click = Some((change.path, row));
                        return None;
                    }
                }
                if let Some(update) = self
                    .input
                    .table_delegate_selection(scene, layout, &target, selection)
                {
                    self.component
                        .control_at(scene, &update.path, update.action);
                    self.table_cell_click = Some(target);
                    return None;
                }
                self.input
                    .table_cell_click(scene, layout, Some(&target), Instant::now());
                let action = self
                    .input
                    .dialog_button(scene, layout, &target)
                    .or_else(|| self.input.tree_pointer_action(scene, layout, &target))
                    .or_else(|| {
                        self.input
                            .select_group_option_with_selection(scene, layout, &target, selection)
                    })
                    .or_else(|| self.input.text_link_activation(scene, layout, &target));
                if action.is_none()
                    && !self.input.open_menu_bar(scene, layout, target.clone())
                    && !self
                        .input
                        .open_choice_at_pointer(scene, layout, target.clone())
                {
                    if let Some(point) = self.input.pointer_position()
                        && let Some(candidate) =
                            ButtonClick::new(scene, &target, touch, (point, Instant::now()))
                    {
                        if previous.is_some_and(|previous| candidate.follows(&previous)) {
                            self.pending_button_double_click = Some(candidate);
                        } else {
                            self.last_button_click = Some(candidate);
                        }
                    }
                    if lifecycle || pressed_handler_ran {
                        self.pending_button_click = Some(target);
                    } else {
                        self.component.dispatch_at(scene, &target.path, "clicked");
                    }
                }
                action
            });
        if let Some(input) = action {
            let scene = scene.clone();
            self.apply_control(&scene, input);
        }
    }

    pub fn render(&mut self, renderer: &mut Renderer) -> Result<&[u8], String> {
        self.render_scaled(renderer, 1.0)
    }

    /// Encode one native-size preview for a local pipe. Stored DEFLATE blocks
    /// trade bandwidth for latency and bound growth on high-detail scenes.
    /// Screenshot and file export callers should use `render` instead.
    pub fn render_local_png(&mut self, renderer: &mut Renderer) -> Result<Vec<u8>, String> {
        self.advance(renderer);
        self.encode_local_frame(renderer, self.logical_size())
    }

    /// Render a high-density local frame without changing logical layout.
    pub fn render_local_png_at(
        &mut self,
        renderer: &mut Renderer,
        size: [u32; 2],
    ) -> Result<Vec<u8>, String> {
        self.advance(renderer);
        self.encode_local_frame(renderer, size)
    }

    fn encode_local_frame(
        &mut self,
        renderer: &mut Renderer,
        size: [u32; 2],
    ) -> Result<Vec<u8>, String> {
        use ::image::{
            ExtendedColorType, ImageEncoder,
            codecs::png::{CompressionType, FilterType, PngEncoder},
        };
        let [w, h] = self.logical_size();
        if w == 0
            || h == 0
            || size.contains(&0)
            || u64::from(size[0]) * u64::from(h) != u64::from(size[1]) * u64::from(w)
            || u64::from(size[0]) * u64::from(size[1]) > 3840 * 2160
        {
            return Err("Invalid local preview dimensions or readback budget".into());
        }
        let snapshot = self.snapshot_embedded(renderer, size, size[0] as f32 / w as f32)?;
        let mut frame = Vec::with_capacity(snapshot.rgba.len() + 65536);
        PngEncoder::new_with_quality(
            &mut frame,
            CompressionType::Uncompressed,
            FilterType::NoFilter,
        )
        .write_image(&snapshot.rgba, size[0], size[1], ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
        Ok(frame)
    }

    pub fn render_scaled(&mut self, renderer: &mut Renderer, scale: f32) -> Result<&[u8], String> {
        self.prepare_snapshot(renderer, false);
        self.draw_prepared_scaled(renderer, scale)?;
        self.renderer_needs_redraw = false;
        Ok(&self.png)
    }

    /// Capture an offline frame at an exact integer scale without advancing
    /// animation or changing the logical layout. A live preview can lower
    /// its resolution to meet a transfer budget. File exports must either
    /// preserve the requested dimensions or report a device limit.
    pub fn snapshot_at_scale(
        &mut self,
        renderer: &mut Renderer,
        scale: u8,
    ) -> Result<crate::Snapshot, String> {
        if scale == 0 {
            return Err("Snapshot scale must be positive".into());
        }
        self.prepare_snapshot(renderer, false);
        let [width, height] = self.logical_size();
        let [Some(w), Some(h)] = [width, height].map(|v| v.checked_mul(u32::from(scale))) else {
            return Err("Snapshot dimensions overflow".into());
        };
        let limits = renderer.device.limits();
        crate::validate_extent(w, h, f32::from(scale), limits.max_texture_dimension_2d).map_err(
            |_| format!("Cannot export a {w} x {h} GPU snapshot at the requested scale"),
        )?;
        let align = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let stride = (u64::from(w) * 4).div_ceil(align) * align;
        if stride * u64::from(h) > limits.max_buffer_size {
            return Err(format!(
                "GPU readback buffer is too small for a {w} x {h} snapshot"
            ));
        }
        let image = self.snapshot_embedded(renderer, [w, h], f32::from(scale))?;
        self.renderer_needs_redraw = false;
        Ok(image)
    }

    pub fn render_animated(&mut self, renderer: &mut Renderer) -> Result<&[u8], String> {
        self.advance(renderer);
        self.draw_prepared(renderer)
    }

    #[doc(hidden)]
    pub fn advance(&mut self, renderer: &mut Renderer) {
        self.advance_at(renderer, Instant::now());
    }

    /// Bind Canvas queries to the component targeted by a preview event.
    #[doc(hidden)]
    pub fn canvas_callback_scope(&self, renderer: &mut Renderer) -> crate::CanvasCallbackScope {
        renderer.canvas_callback_scope(self.component.render_shared())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(crate) fn suspend_embedded_playback(&mut self) {
        self.media.suspend_playback(Instant::now());
    }

    pub fn advance_at(&mut self, renderer: &mut Renderer, now: Instant) {
        let _canvas = self.canvas_callback_scope(renderer);
        self.sampled_at = now.duration_since(self.clock);
        self.input.expire_password_echo(now);
        self.image_playback.advance(now);
        self.media.advance(now);
        {
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            for _ in 0..64 {
                let Some(delivery) = self.image_playback.next_finished() else {
                    break;
                };
                delivery.finish();
            }
        }
        self.prepare_snapshot(renderer, true);
    }

    #[doc(hidden)]
    pub fn draw_prepared(&mut self, renderer: &mut Renderer) -> Result<&[u8], String> {
        self.draw_prepared_scaled(renderer, 1.0)
    }

    /// The scene and layout used for the current preview frame.
    #[doc(hidden)]
    pub fn inspect_frame(&self) -> Option<(&Node, &LayoutNode, Option<&[usize]>)> {
        let (scene, layout) = self.prepared_frame().map(PreparedFrame::parts)?;
        Some((
            scene,
            layout,
            self.input
                .focused
                .as_ref()
                .map(|target| target.path.as_slice()),
        ))
    }

    #[doc(hidden)]
    pub fn prepared_frame(&self) -> Option<&PreparedFrame> {
        self.frame.as_ref()
    }

    pub fn logical_size(&self) -> [u32; 2] {
        self.frame.as_ref().map_or([0, 0], |frame| {
            let viewport = frame.viewport();
            [viewport.width as u32, viewport.height as u32]
        })
    }

    pub(crate) fn set_embedded_viewport(&mut self, viewport: Size) {
        self.embedded_viewport = Some(viewport);
    }

    pub(crate) fn set_embedded_geometry(&mut self, insets: [f32; 4], keyboard: Option<Rect>) {
        self.embedded_insets = insets;
        self.embedded_keyboard = keyboard;
    }

    pub(crate) fn interaction(&self) -> &Interaction {
        &self.input
    }

    pub(crate) fn embedded_accessibility_frame(
        &self,
        target: &Target,
    ) -> Option<(&Node, &LayoutNode)> {
        let (scene, layout) = self.prepared_frame()?.parts();
        (self
            .input
            .accessibility_target(scene, layout, &target.path)
            .as_ref()
            == Some(target)
            && layout
                .at_path(&target.path)
                .is_some_and(|item| item.enabled))
        .then_some((scene, layout))
    }

    pub(crate) fn embedded_accessibility_action(
        &mut self,
        target: xrack_layout::Target,
        action: crate::EmbeddedAccessAction<'_>,
    ) -> bool {
        use crate::EmbeddedAccessAction;
        let Some((scene, layout)) = self.embedded_accessibility_frame(&target) else {
            return false;
        };
        let (scene, layout) = (scene.clone(), layout.clone());
        let Some(node) = target.node_in(&scene) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        match action {
            EmbeddedAccessAction::Focus => {
                self.input.focus_target(&scene, &layout, target);
                true
            }
            EmbeddedAccessAction::Edit(value) => {
                self.input.focus_target(&scene, &layout, target);
                self.input.edit_text(
                    &mut self.component,
                    &scene,
                    EditAction::ReplaceAll(value),
                    EditSource::Atomic,
                    Instant::now(),
                )
            }
            EmbeddedAccessAction::Control(action) => self.apply_control(
                &scene,
                ControlInput {
                    path: target.path,
                    action,
                },
            ),
            EmbeddedAccessAction::Range(action) => {
                self.component.adjust_range_at(&scene, &target.path, action)
            }
            EmbeddedAccessAction::Scroll(offsets) => [
                xrack_runtime::Orientation::Horizontal,
                xrack_runtime::Orientation::Vertical,
            ]
            .into_iter()
            .zip(offsets)
            .fold(false, |moved, (axis, offset)| {
                offset.is_some_and(|offset| {
                    self.input
                        .accessibility_scroll_to(&layout, &target.path, axis, offset)
                }) || moved
            }),
            EmbeddedAccessAction::Activate => {
                if node.boolean("focus-on-click", true) {
                    self.input.accessibility_focus(target.clone());
                }
                if let Some(command) = self
                    .input
                    .dialog_button(&scene, &layout, &target)
                    .or_else(|| self.input.calendar_activate(&scene, &layout, &target))
                    .or_else(|| self.input.select_group_option(&scene, &layout, &target))
                {
                    self.apply_control(&scene, command)
                } else {
                    self.component.dispatch_at(&scene, &target.path, "clicked");
                    true
                }
            }
        }
    }

    pub(crate) fn begin_embedded_text_menu(
        &mut self,
        renderer: &mut Renderer,
        point: Point,
    ) -> Option<EmbeddedTextMenu> {
        self.refresh_native_editor(renderer);
        if self.embedded_selection_drag.is_some()
            || self.input.direct_pointer_claimed()
            || self.input.drag_position().is_some()
        {
            return None;
        }
        let (scene, layout) = self.prepared_frame()?.parts();
        let (scene, layout) = (scene.clone(), layout.clone());
        if self
            .input
            .touch_context_menu_target(&scene, &layout, point)
            .is_some()
        {
            return None;
        }
        let target = self.input.touch_text_target(&scene, &layout, point)?;
        let caret = PointerCaret::new(&self.input, &scene, &layout, &target, point, point, false)?;
        let node = target.node_in(&scene)?;
        let item = layout.at_path(&target.path)?;
        let inside_selection = self.input.focused.as_ref() == Some(&target)
            && renderer
                .text
                .editor_selection_rects(node, item, &self.input, &target)
                .into_iter()
                .any(|rect| item.visible_window_bounds(rect).contains(point));

        self.cancel_touch_stream();
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if !self
            .input
            .focus_text_from_touch(&scene, &layout, target.clone())
        {
            return None;
        }
        self.input.sync_editor(&scene);
        if !inside_selection {
            if !caret.place(&renderer.text, &mut self.input, &scene, &layout) {
                return None;
            }
            self.input
                .apply_text_selection(&scene, TextCommand::SelectWord);
        }
        self.input.set_touch_selection_handles(true);
        self.clipboard_request = None;
        self.clipboard_edit = None;
        self.prepare_embedded_text_menu(renderer, &scene, &layout, target, point)
    }

    pub(crate) fn embedded_committed_suggestion_at(&self, point: Point) -> bool {
        let Some((scene, layout)) = self.prepared_frame().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(target) = &self.input.focused else {
            return false;
        };
        target
            .node_in(scene)
            .zip(layout.at_path(&target.path))
            .is_some_and(|(node, item)| {
                item.visible_window_bounds(item.bounds).contains(point)
                    && self.input.editor.as_ref().is_some_and(|editor| {
                        editor.has_committed_suggestion(&self.input.editor_value(node))
                    })
            })
    }

    pub(crate) fn embedded_selection_controls_active(&self) -> bool {
        self.embedded_text_menu.is_some() || self.embedded_selection_drag.is_some()
    }

    fn prepare_embedded_text_menu(
        &mut self,
        renderer: &Renderer,
        scene: &Node,
        layout: &LayoutNode,
        target: xrack_layout::Target,
        point: Point,
    ) -> Option<EmbeddedTextMenu> {
        if !self
            .input
            .open_touch_text_menu(scene, layout, target, point)
        {
            return None;
        }
        let menu = self.input.take_native_text_menu()?;
        let keyboard = self.input.floating_keyboard();
        let mut anchor =
            renderer
                .text
                .editor_menu_anchor(scene, layout, &mut self.input, keyboard)?;
        if !renderer
            .text
            .touch_selection_handles(scene, layout, &self.input)
            .is_empty()
        {
            // Keep the native toolbar outside the hit area of both selection knobs.
            anchor = Rect::new(
                anchor.x,
                anchor.y - 12.0,
                anchor.width,
                anchor.height + 24.0,
            )
            .intersect(layout.bounds);
        }
        let commands = EmbeddedTextCommand::ALL
            .into_iter()
            .filter(|action| {
                menu.commands()
                    .any(|(_, command)| command == action.command())
            })
            .fold(0, |mask, action| mask | (1 << action as u32));
        if commands == 0 {
            return None;
        }
        let session = menu.session();
        self.embedded_text_menu = Some(menu);
        Some(EmbeddedTextMenu {
            session,
            commands,
            anchor,
        })
    }

    pub(crate) fn dismiss_embedded_text_menu(&mut self, session: u64) {
        self.embedded_text_menu
            .take_if(|menu| menu.session() == session);
        self.pending_text_menu
            .take_if(|menu| menu.session == session);
    }

    pub(crate) fn take_embedded_text_menu(&mut self) -> Option<EmbeddedTextMenu> {
        self.pending_text_menu
            .take()
            .filter(|menu| self.embedded_text_menu_is_current(menu.session))
    }

    pub(crate) fn embedded_selection_touch(
        &mut self,
        renderer: &mut Renderer,
        contact: PointerContact,
        phase: EmbeddedTouchPhase,
        point: Point,
    ) -> bool {
        if let Some((owner, drag)) = self.embedded_selection_drag.take() {
            if owner != contact.id {
                self.embedded_selection_drag = Some((owner, drag));
                return true;
            }
            self.update_embedded_selection_drag(renderer, owner, drag, phase, point);
            return true;
        }
        if phase != EmbeddedTouchPhase::Begin
            || !contact.primary
            || self.input.touch_selection_target().is_none()
        {
            return false;
        }
        self.refresh_native_editor(renderer);
        let Some(frame) = &self.frame else {
            return false;
        };
        let (scene, layout) = frame.parts();
        let drag = TouchSelectionDrag::begin(&renderer.text, &mut self.input, scene, layout, point);
        if let Some(drag) = drag {
            self.embedded_text_menu = None;
            self.pending_text_menu = None;
            self.clipboard_request = None;
            self.clipboard_edit = None;
            self.embedded_selection_drag = Some((contact.id, drag));
            true
        } else {
            self.input.set_touch_selection_handles(false);
            false
        }
    }

    fn update_embedded_selection_drag(
        &mut self,
        renderer: &mut Renderer,
        owner: u64,
        drag: TouchSelectionDrag,
        phase: EmbeddedTouchPhase,
        point: Point,
    ) {
        self.refresh_native_editor(renderer);
        let valid = self
            .frame
            .as_ref()
            .is_some_and(|frame| drag.is_current(&self.input, frame.scene()));
        if valid
            && matches!(phase, EmbeddedTouchPhase::Move | EmbeddedTouchPhase::End)
            && let Some(frame) = &self.frame
        {
            let (scene, layout) = frame.parts();
            let (scene, layout) = (scene.clone(), layout.clone());
            drag.update(&renderer.text, &mut self.input, &scene, &layout, point);
            self.focus_observers.sync_text_editor(&self.input, &scene);
            if phase == EmbeddedTouchPhase::End {
                self.pending_text_menu =
                    self.prepare_embedded_text_menu(renderer, &scene, &layout, drag.target, point);
                self.input.finish_touch_selection_scroll();
                return;
            }
        } else {
            self.input.finish_touch_selection_scroll();
            if !valid {
                self.input.set_touch_selection_handles(false);
            }
        }
        if phase == EmbeddedTouchPhase::Move {
            self.embedded_selection_drag = Some((owner, drag));
        }
    }

    pub(crate) fn embedded_text_menu_is_current(&self, session: u64) -> bool {
        self.embedded_text_menu.as_ref().is_some_and(|menu| {
            menu.session() == session
                && self
                    .prepared_frame()
                    .map(PreparedFrame::parts)
                    .is_some_and(|(scene, layout)| {
                        self.input.native_text_menu_is_current(menu, scene, layout)
                    })
        })
    }

    pub(crate) fn embedded_text_menu_command(
        &mut self,
        session: u64,
        command: EmbeddedTextCommand,
    ) -> bool {
        let Some(menu) = self
            .embedded_text_menu
            .take_if(|menu| menu.session() == session)
        else {
            return false;
        };
        let Some((entry, _)) = menu
            .commands()
            .find(|(_, candidate)| *candidate == command.command())
        else {
            return false;
        };
        let Some((scene, layout)) = self.prepared_frame().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let Some(action) = self
            .input
            .native_text_menu_input(menu, &scene, layout, entry)
        else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.apply_control(&scene, action)
    }

    /// Draw the last prepared frame into a GPU texture on the same render device.
    /// Call `advance` before drawing. The caller owns submission synchronization
    /// for any subsequent export to another process.
    pub fn draw_embedded(
        &mut self,
        renderer: &mut Renderer,
        target: &wgpu::Texture,
        scale: f32,
    ) -> Result<(), String> {
        let (scene, layout) = self
            .prepared_frame()
            .ok_or("embedded view has no frame")?
            .parts();
        // Use the same adaptive damage policy as a native window. It retains
        // its own backing image, never relying on a previous swapchain image.
        renderer.draw_window_prepared(
            scene,
            layout,
            target,
            scale,
            &self.input,
            &self.stack_transitions,
        )?;
        self.finish_embedded_frame(renderer);
        Ok(())
    }

    pub(crate) fn snapshot_embedded(
        &mut self,
        renderer: &mut Renderer,
        size: [u32; 2],
        scale: f32,
    ) -> Result<crate::Snapshot, String> {
        let (scene, layout) = self
            .prepared_frame()
            .ok_or("embedded view has no frame")?
            .parts();
        let snapshot = renderer.snapshot_prepared_with_transitions(
            scene,
            layout.as_ref().clone(),
            size,
            scale,
            &self.input,
            &self.stack_transitions,
        )?;
        self.finish_embedded_frame(renderer);
        Ok(snapshot)
    }

    fn finish_embedded_frame(&mut self, renderer: &mut Renderer) {
        self.renderer_needs_redraw = renderer.needs_redraw();
        self.input
            .set_painted_combo_completion(renderer.take_painted_combo_completion());
        if let Some(frame) = &self.frame {
            let (scene, layout) = frame.parts();
            let _canvas = renderer.canvas_callback_scope(scene.clone());
            self.renderer_needs_redraw |= renderer.finish_canvas_frame(scene, layout);
            self.loader_redraw |= xrack_runtime::finish_loader_frame(scene);
        }
    }

    #[doc(hidden)]
    pub fn set_viewport_camera(
        &mut self,
        target: xrack_layout::Target,
        name: String,
        reference: String,
    ) {
        self.viewport_camera = Some(ViewportCameraOverride {
            target,
            lens: Some(PreviewCameraLens { name, reference }),
            framing: None,
        });
    }

    #[doc(hidden)]
    pub fn set_viewport_camera_fit(
        &mut self,
        target: xrack_layout::Target,
        bounds: xrack_runtime::Bounds3D,
    ) {
        let lens = self
            .viewport_camera
            .take()
            .filter(|view| {
                view.target == target
                    || self
                        .frame
                        .as_ref()
                        .and_then(|frame| frame.resolve_target(&view.target))
                        .is_some_and(|item| item.path.as_ref() == target.path.as_slice())
            })
            .and_then(|view| view.lens);
        self.viewport_camera = Some(ViewportCameraOverride {
            target,
            lens,
            framing: Some(FramedViewport {
                bounds,
                navigation: Default::default(),
            }),
        });
    }

    #[doc(hidden)]
    pub fn navigate_viewport_camera(&mut self, orbit: [f64; 2], pan: [f64; 2], zoom: f64) -> bool {
        self.viewport_camera
            .as_mut()
            .and_then(|view| view.framing.as_mut())
            .is_some_and(|frame| frame.navigation.nudge(orbit, pan, zoom))
    }

    #[doc(hidden)]
    pub fn reset_viewport_camera(&mut self) -> bool {
        self.viewport_camera.take().is_some()
    }

    #[doc(hidden)]
    pub fn is_viewport_framed(&self) -> bool {
        self.viewport_camera
            .as_ref()
            .is_some_and(|view| view.framing.is_some())
    }

    #[doc(hidden)]
    pub fn has_viewport_camera_override(&self) -> bool {
        self.viewport_camera.is_some()
    }

    #[doc(hidden)]
    pub fn draw_prepared_scaled(
        &mut self,
        renderer: &mut Renderer,
        scale: f32,
    ) -> Result<&[u8], String> {
        let (scene, layout) = self
            .frame
            .as_ref()
            .ok_or("preview window has no prepared scene")?
            .parts();
        let [width, height] = self.logical_size();
        // Bound readback and PNG transfer for large windows at high display zoom.
        let scale = if scale.is_finite() { scale } else { 1.0 };
        // A 1280×720 logical viewport at 3× must retain every UHD pixel.
        const MAX_CAPTURE_PIXELS: f32 = 3840.0 * 2160.0;
        let pixel_budget = (MAX_CAPTURE_PIXELS / (width as f32 * height as f32)).sqrt();
        let texture_limit =
            renderer.device.limits().max_texture_dimension_2d as f32 / width.max(height) as f32;
        let scale = scale.clamp(1.0, 4.0).min(pixel_budget).min(texture_limit);
        let snapshot = renderer.snapshot_prepared_with_transitions(
            scene,
            layout.as_ref().clone(),
            [
                (width as f32 * scale).ceil() as u32,
                (height as f32 * scale).ceil() as u32,
            ],
            scale,
            &self.input,
            &self.stack_transitions,
        )?;
        self.renderer_needs_redraw = renderer.needs_redraw();
        self.png.clear();
        snapshot.write_png(&mut self.png)?;
        self.input
            .set_painted_combo_completion(renderer.take_painted_combo_completion());
        let _canvas = renderer.canvas_callback_scope(scene.clone());
        self.renderer_needs_redraw |= renderer.finish_canvas_frame(scene, layout);
        self.loader_redraw |= xrack_runtime::finish_loader_frame(scene);
        Ok(&self.png)
    }

    #[doc(hidden)]
    pub fn title(&self) -> Option<&str> {
        self.frame
            .as_ref()
            .map(PreparedFrame::parts)?
            .0
            .text("title")
            .filter(|title| !title.is_empty())
    }

    #[doc(hidden)]
    pub fn secondary_windows(&self) -> Option<Rc<[xrack_runtime::SecondaryWindowRegistration]>> {
        self.component.secondary_windows()
    }

    /// Freeze DSL callbacks at the displayed frame. Window input, media and
    /// renderer maintenance keep their ordinary wall clock.
    #[doc(hidden)]
    pub fn set_simulation_paused(&mut self, paused: bool) {
        if paused {
            self.manual_time.get_or_insert(self.clock + self.sampled_at);
        } else if let Some(at) = self.manual_time.take() {
            self.session.timers.rebase_time(at, Instant::now());
            self.step_pending = false;
        }
    }

    #[doc(hidden)]
    pub fn next_game_step(&self) -> Option<Duration> {
        if self.window_closed || self.window_status.minimized == Some(true) {
            return None;
        }
        self.session.timers.next_game_step()
    }

    #[doc(hidden)]
    pub fn game_clocks(&self) -> impl Iterator<Item = (i64, u32, f64)> + '_ {
        self.session.timers.game_clocks()
    }

    /// Schedule one manual delivery on the next prepared frame. The preview
    /// host supplies the same duration for every window in this simulation.
    #[doc(hidden)]
    pub fn step_simulation(&mut self, delta: Duration) {
        if let Some(now) = self.manual_time
            && let Some(next) = now.checked_add(delta)
        {
            // Clocks created by input while paused need an initial sample too.
            self.session.timers.set_frame_baselines(now);
            self.manual_time = Some(next);
            self.step_pending = true;
        }
    }

    pub fn next_frame_delay(&self) -> Option<Duration> {
        self.frame_delay(Duration::from_millis(16), 0)
    }

    pub(crate) fn embedded_frame_animations_active(&self) -> bool {
        self.session.timers.has_frame_animations()
    }

    pub(crate) fn embedded_presentation_is_idle(&self) -> bool {
        use xrack_runtime::SceneFeature;

        let Some(frame) = self.prepared_frame() else {
            return false;
        };
        self.window_status.active
            && !self.window_closed
            && !self.component.scene_dirty()
            && !self.loader_redraw
            && !self.renderer_needs_redraw
            && !self.transition.running(Duration::ZERO)
            && !self.stack_transitions.is_active()
            && !self.input.menu_open()
            && !self.input.choice_open()
            && self.input.editor.is_none()
            && self.input.drag_action().is_none()
            && !self.input.has_system_back_offset()
            && !self.input.has_pending_swipe_events()
            && self.input.scroll_motion_deadline().is_none()
            && self.input.delay_deadline().is_none()
            && self.input.button_hold_deadline().is_none()
            && self.input.tooltip_deadline().is_none()
            && self.button_animations.deadline().is_none()
            && self.scroll.is_empty()
            && self.focus.is_empty()
            && self.image_playback.deadline().is_none()
            && self.media.deadline(Instant::now()).is_none()
            && [
                SceneFeature::CanvasFrame,
                SceneFeature::CustomItem,
                SceneFeature::SceneViewport,
                SceneFeature::SceneTextureSource,
                SceneFeature::SceneImageTexture,
            ]
            .into_iter()
            .all(|feature| !frame.scene().contains_scene_feature(feature))
    }

    pub(crate) fn set_display_synchronized_scroll(&mut self, enabled: bool) {
        self.input.set_display_synchronized_scroll(enabled);
    }

    pub(crate) fn pause_frame_animations(&mut self) {
        self.input.suspend_scroll_motion();
        self.session.timers.reset_frame_baselines();
    }

    /// A display-synchronized host already waits for its next refresh.
    pub(crate) fn next_display_frame_delay(&self, animation_rate: u16) -> Option<Duration> {
        self.frame_delay(Duration::ZERO, animation_rate)
    }

    fn frame_delay(&self, frame_interval: Duration, animation_rate: u16) -> Option<Duration> {
        if self.window_closed {
            return None;
        }
        // Pace automatic animation work independently of input, media and ordinary timers.
        let sampled = self.clock + self.sampled_at;
        let earliest_animation = (animation_rate != 0)
            .then(|| sampled + Duration::from_secs_f64(1.0 / f64::from(animation_rate)));
        let pace = |deadline: Instant| {
            earliest_animation.map_or(deadline, |earliest| earliest.max(deadline))
        };
        // Use the sampled time so an expensive render still requests the final frame.
        let deadline = self
            .transition
            .next_frame(self.sampled_at)
            .map(|deadline| pace(self.clock + deadline));
        let now = Instant::now();
        let hold = self
            .input
            .delay_deadline()
            .map(|deadline| deadline.min(now + frame_interval));
        deadline
            .into_iter()
            .chain(self.image_playback.deadline())
            .chain(self.media.deadline(now))
            .chain(xrack_runtime::mesh_loader_deadline(now))
            .chain(
                self.session
                    .timers
                    .deadline()
                    .filter(|_| self.manual_time.is_none()),
            )
            .chain(
                (self.manual_time.is_none()
                    && self.window_status.minimized != Some(true)
                    && self.session.timers.has_frame_animations())
                .then(|| pace(sampled + frame_interval)),
            )
            .chain(self.button_animations.deadline().map(pace))
            .chain(self.input.tooltip_deadline())
            .chain(self.input.button_hold_deadline())
            .chain(self.direct_pointers.deadline())
            .chain(self.input.scroll_motion_deadline().map(pace))
            .chain(self.input.text_selection_scroll_deadline())
            .chain(self.input.password_echo_deadline())
            .chain(self.session.observers.scroll_activity_deadline())
            .chain(self.input.table_touch_hold_deadline())
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| {
                        self.input
                            .choice_artwork_dirty(scene, layout)
                            .then_some(now)
                    }),
            )
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| {
                        self.input.table_drag_selection_deadline(scene, layout)
                    }),
            )
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| {
                        self.input.table_column_move_deadline(scene, layout)
                    }),
            )
            .chain(
                self.frame
                    .as_ref()
                    .map(PreparedFrame::parts)
                    .and_then(|(scene, layout)| self.input.table_row_move_deadline(scene, layout)),
            )
            .chain(self.input.has_pending_swipe_events().then_some(now))
            .chain(hold)
            .chain(
                (self.renderer_needs_redraw || self.stack_transitions.is_active())
                    .then(|| pace(now + frame_interval)),
            )
            .chain(self.loader_redraw.then_some(now + frame_interval))
            .min()
            .map(|deadline| deadline.saturating_duration_since(now).max(frame_interval))
    }

    fn scene(&mut self, animated: bool) -> Rc<Node> {
        let target = self.component.render_shared();
        self.input_scene = Rc::downgrade(&target);
        if !animated {
            return target;
        }
        if self.input.reduce_motion() {
            self.target = Some(target.clone());
            return target;
        }
        if let Some(previous) = &self.target
            && !Rc::ptr_eq(previous, &target)
        {
            self.transition.retarget(previous, &target, self.sampled_at);
        }
        self.target = Some(target.clone());
        self.transition.sample_shared(&target, self.sampled_at)
    }

    fn prepare_frame(&mut self, renderer: &mut Renderer, animated: bool) -> PreparedFrame {
        let mut intrinsic_scene = None;
        let size = self.embedded_viewport.unwrap_or_else(|| {
            let scene = self.scene(animated);
            let dimension = |name, default| {
                scene
                    .length(name)
                    .filter(|value| value.is_finite() && *value > 0.0)
                    .unwrap_or(default)
                    .ceil()
                    .clamp(1.0, 2048.0) as f32
            };
            let size = Size::new(dimension("width", 640.0), dimension("height", 480.0));
            intrinsic_scene = Some(scene);
            size
        });
        let (geometry, floating, docked) = xrack_layout::resolve_window_geometry(
            size,
            self.embedded_insets,
            self.embedded_keyboard,
        );
        let changed_insets = self.session.geometry().content_insets != geometry.content_insets;
        if self.session.publish_geometry(&self.component, geometry) && self.component.scene_dirty()
        {
            intrinsic_scene = None;
        }
        let scene = intrinsic_scene.unwrap_or_else(|| self.scene(animated));
        let resized = self
            .frame
            .as_ref()
            .is_none_or(|frame| frame.viewport() != size);
        self.embedded_keyboard_visible = docked || floating.is_some();
        self.input.set_floating_keyboard(floating);
        let mut frame = self.layout_preview(renderer, scene.clone());
        let (content, layout) = frame.parts();
        let mut shifted = false;
        if floating.is_some() || self.input.keyboard_avoidance().is_some() {
            let caret = floating.and_then(|_| {
                renderer
                    .text
                    .visible_multiline_caret_rect(&self.input, content, layout)
            });
            shifted = self
                .input
                .avoid_floating_keyboard(content, layout, floating, caret);
        }
        if docked && (changed_insets || resized) {
            shifted |= self.input.reveal_focused_editor(content, layout);
        }
        if shifted {
            frame = self.layout_preview(renderer, scene);
        }
        if let Some(view) = &self.viewport_camera
            && !(view.lens.as_ref().is_none_or(|lens| {
                frame.apply_preview_camera(&view.target, &lens.name, &lens.reference)
            }) && view.framing.as_ref().is_none_or(|fit| {
                frame.apply_preview_camera_fit(&view.target, fit.bounds, fit.navigation)
            }))
        {
            self.viewport_camera = None;
        }
        frame
    }

    fn layout_preview(&mut self, renderer: &mut Renderer, scene: Rc<Node>) -> PreparedFrame {
        let _layout = crate::embedded_profile::span(crate::embedded_profile::Phase::Layout);
        self.session.prepare_component(
            &self.component,
            scene,
            &self.input,
            renderer.text.typography_revision(),
            |base, size, previous| {
                renderer.prepare_scene_recycling(&self.component, base, size, &self.input, previous)
            },
        )
    }

    fn reconcile_preview_frame(&mut self, frame: &PreparedFrame) {
        let editor = if self.embedded_keyboard_visible {
            self.input.focused.clone()
        } else {
            None
        };
        self.input.reconcile_frame(frame, editor.as_ref());
    }

    fn settle_frame(&mut self, renderer: &mut Renderer, animated: bool) -> PreparedFrame {
        let mut prepared = self.prepare_frame(renderer, animated);
        self.reconcile_preview_frame(&prepared);
        let deliveries = self
            .input
            .take_scroll_events(prepared.scene(), prepared.layout());
        // Layout reads can invalidate bindings. Bound the settling loop for
        // scenes that use their own measured size to drive their constraints.
        let mut previous = self.frame.as_ref().map(|frame| frame.scene().clone());
        let settled = xrack_runtime::settle_scene(|pass| {
            let (mut scene, mut layout) = prepared.parts();
            if self.input.apply_pending_scroll_requests(
                scene,
                layout,
                self.scroll.drain_pending(),
                |node, item| renderer.text.measure_styled_text(node, item),
            ) {
                prepared = self.prepare_frame(renderer, animated);
                (scene, layout) = prepared.parts();
                self.reconcile_preview_frame(&prepared);
            }
            self.session
                .sync_observers(&prepared, &self.input, self.clock + self.sampled_at);
            self.session
                .observers
                .sync_text(&prepared, &self.input, &mut renderer.text);
            let delivered = self
                .session
                .dispatch_component_events(&mut self.component, scene);
            let mut changed = self.apply_window_commands();
            changed |= animated && self.sync_window_effects(&prepared);
            if animated {
                if let Some(delivery) = self
                    .button_animations
                    .next(scene, self.clock + self.sampled_at)
                {
                    let _focus = self.focus.enter();
                    let _scroll = self.scroll.enter();
                    delivery.apply(&mut self.component, scene);
                    changed = true;
                }
                self.input.reconcile_swipe(scene, layout);
                for event in self.input.take_swipe_events() {
                    let target = if event.matches(scene) {
                        scene
                    } else {
                        previous.as_ref().unwrap_or(scene)
                    };
                    event.apply(&mut self.component, target);
                    changed = true;
                }
                let context = scale_rotate_gestures::Context {
                    scene,
                    layout,
                    input: &self.input,
                };
                if let Some(event) = self.scale_rotate.reconcile(&context) {
                    event.apply(&mut self.component, previous.as_ref().unwrap_or(scene));
                    changed = true;
                }
                let requested = self.drag_contact.as_ref().and_then(|drag| drag.requested);
                let update = self.input.reconcile_drag(scene, layout, requested);
                let files = self.input.reconcile_file_drag(scene, layout);
                for event in update.events.into_iter().chain(files.events) {
                    changed |= event.apply(&mut self.component, scene);
                }
            }
            if pass == 0 {
                for event in &deliveries {
                    changed |= event.apply(&mut self.component, scene);
                }
            }
            if delivered && !changed && !self.component.scene_dirty() && self.scroll.is_empty() {
                return true;
            }
            previous = Some(scene.clone());
            prepared = self.prepare_frame(renderer, animated);
            self.reconcile_preview_frame(&prepared);
            false
        });
        self.loader_redraw |= !settled && self.session.has_pending_commit();
        prepared
    }

    fn prepare_snapshot(&mut self, renderer: &mut Renderer, animated: bool) {
        let _canvas = self.canvas_callback_scope(renderer);
        if crate::SCENE_3D_ENABLED {
            xrack_runtime::poll_mesh_loaders();
        }
        self.loader_redraw = false;
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut prepared = self.settle_frame(renderer, animated);
        if renderer.prepare_canvas_frame(prepared.parts().0) {
            prepared = self.settle_frame(renderer, animated);
        }
        let (mut scene, mut layout) = prepared.parts();
        if self
            .input
            .dispatch_button_press_events(&mut self.component, scene, layout)
        {
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some(target) = self.pending_button_click.take()
            && let Some(item) = prepared.resolve_target(&target)
            && self
                .input
                .accessibility_target(scene, layout, &item.path)
                .is_some()
            && prepared.dispatch(
                &mut self.component,
                &target,
                xrack_runtime::RoutedEvent::Dispatch("clicked"),
            )
        {
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some(click) = self.pending_button_double_click.take()
            && click.deliver(&mut self.component, &self.input, scene, layout)
        {
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some((view, row)) = self.list_item_click.take()
            && let Some(target) = self.input.resolve_item_delegate(scene, layout, &view, row)
        {
            self.component.dispatch_at(scene, &target.path, "clicked");
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if let Some(target) = self.table_cell_click.take() {
            if let Some(action) = self.input.text_link_activation(scene, layout, &target) {
                self.apply_control(scene, action);
            } else if target.text_link_index().is_none()
                && self
                    .input
                    .accessibility_target(scene, layout, &target.path)
                    .as_ref()
                    == Some(&target)
            {
                self.component.dispatch_at(scene, &target.path, "clicked");
            }
            prepared = self.settle_frame(renderer, animated);
            (scene, layout) = prepared.parts();
        }
        if animated {
            let now = self.clock + self.sampled_at;
            if self.input.advance_table_touch_hold(scene, layout, now) {
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            if self.input.advance_table_column_move(scene, layout, now)
                || self.input.advance_table_row_move(scene, layout, now)
                || self.input.advance_table_drag_selection(scene, layout, now)
            {
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            let tumbler = self.input.advance_tumbler_motion(scene, layout, now);
            if let Some(action) = tumbler.control {
                self.apply_control(scene, action);
            }
            if self.input.advance_scroll_motion(scene, layout, now) || tumbler.scrolled {
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            if let Some(ControlInput { path, action }) =
                self.input.advance_delay(scene, layout, now)
            {
                self.component.control_at(scene, &path, action);
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
            if let Some((target, event)) = self.input.advance_button_hold(scene, layout, now) {
                self.last_button_click = None;
                self.component
                    .dispatch_at(scene, &target.path, event.handler());
                prepared = self.settle_frame(renderer, animated);
                (scene, layout) = prepared.parts();
            }
        }
        if animated && (self.manual_time.is_none() || std::mem::take(&mut self.step_pending)) {
            let now = self.manual_time.unwrap_or(self.clock + self.sampled_at);
            for _ in 0..64 {
                let Some(delivery) = self.session.timers.next_due(now) else {
                    break;
                };
                if delivery.fire() {
                    // Reconcile visibility and registrations before delivering another due timer.
                    prepared = self.settle_frame(renderer, animated);
                    (scene, layout) = prepared.parts();
                }
            }
            if self.window_closed || self.window_status.minimized == Some(true) {
                self.session.timers.reset_frame_baselines();
            } else if self.session.timers.has_frame_animations() {
                let mut deliveries = self
                    .session
                    .timers
                    .frame_deliveries(now)
                    .into_iter()
                    .peekable();
                while let Some(delivery) = deliveries.next() {
                    if self
                        .session
                        .timers
                        .fire_frame_group(delivery, &mut deliveries, || {
                            self.focus.is_empty()
                                && self.scroll.is_empty()
                                && !self.input.has_pending_swipe_events()
                        })
                    {
                        prepared = self.settle_frame(renderer, animated);
                        (scene, layout) = prepared.parts();
                    }
                }
            }
        }
        if let Some((origin, backward)) = self.table_tab.take() {
            if let Some(target) =
                self.input
                    .next_table_edit_target(&self.component, scene, layout, &origin, backward)
            {
                if self
                    .input
                    .apply_scroll_requests(scene, layout, [target.scroll_request()])
                {
                    prepared = self.prepare_frame(renderer, animated);
                    (scene, layout) = prepared.parts();
                    self.reconcile_preview_frame(&prepared);
                    self.session.sync_observers(
                        &prepared,
                        &self.input,
                        self.clock + self.sampled_at,
                    );
                    if animated {
                        self.sync_window_effects(&prepared);
                    }
                }
                self.input.begin_table_edit_target(scene, layout, &target);
            } else if self.input.focus_next(scene, layout, backward) {
                prepared = self.settle_frame(renderer, animated);
            }
        }
        prepared = self.settle_focus(renderer, animated, prepared);
        (scene, layout) = prepared.parts();
        if animated {
            for _ in 0..8 {
                let mut context = PointerContext {
                    input: &mut self.input,
                    component: &mut self.component,
                    scene,
                    layout,
                };
                let pointer = self.direct_pointers.sync(&mut context, Instant::now());
                if !self.sync_hover(scene, layout) && !pointer {
                    break;
                }
                let frame = self.settle_frame(renderer, animated);
                prepared = self.settle_focus(renderer, animated, frame);
                (scene, layout) = prepared.parts();
            }
        }
        if animated && self.component.take_window_close_request() {
            self.window_closed = self.component.close_requested();
            self.component.take_window_close_request();
            if self.window_closed {
                self.input.dismiss_choice();
                self.dialogs.close();
            } else {
                let frame = self.settle_frame(renderer, animated);
                prepared = self.settle_focus(renderer, animated, frame);
                (scene, layout) = prepared.parts();
            }
        }
        self.update_stack_transitions(scene, layout, animated);
        self.input.sync_editor(scene);
        if animated && self.window_status.active {
            self.input.update_tooltip(scene, layout, Instant::now());
        }
        self.renderer_needs_redraw = false;
        self.frame = Some(prepared);
        self.reconcile_back_gesture();
        let now = if animated {
            self.clock + self.sampled_at
        } else {
            Instant::now()
        };
        let placed = self.flush_pointer_carets(renderer, now);
        if let Some((_, drag)) = &self.embedded_selection_drag
            && self
                .frame
                .as_ref()
                .is_some_and(|frame| !drag.is_current(&self.input, frame.scene()))
        {
            self.input.finish_touch_selection_scroll();
            self.input.set_touch_selection_handles(false);
        }
        let scrolled = animated
            && self
                .frame
                .as_ref()
                .map(PreparedFrame::parts)
                .is_some_and(|(scene, layout)| {
                    PointerCaret::advance_drag_scroll(
                        &renderer.text,
                        &mut self.input,
                        scene,
                        layout,
                        now,
                    )
                });
        if scrolled {
            self.clipboard_edit = None;
        }
        if (placed || scrolled)
            && let Some((scene, _)) = self.frame.as_ref().map(PreparedFrame::parts)
        {
            self.focus_observers.sync_text_editor(&self.input, scene);
            if self.component.scene_dirty() {
                self.refresh_input_frame(renderer);
            }
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let follow = std::mem::take(&mut self.reveal_editor_caret);
        let previous_scroll = self
            .input
            .focused
            .as_ref()
            .map(|t| self.input.text_scroll(&t.path));
        self.ime_area = renderer
            .text
            .editor_ime_area(&mut self.input, scene, layout, follow)
            .or_else(|| self.input.custom_ime_area(scene, layout))
            .or_else(|| self.input.list_typeahead_ime_area(scene, layout));
        // Pointer placement and following the caret can both change the
        // painted position after the main layout loop has settled.
        let current_scroll = self
            .input
            .focused
            .as_ref()
            .map(|t| self.input.text_scroll(&t.path));
        if (placed || scrolled || previous_scroll != current_scroll)
            && let Some(frame) = self.frame.as_ref()
        {
            self.session
                .observers
                .sync_text(frame, &self.input, &mut renderer.text);
            if self.component.scene_dirty() {
                self.refresh_input_frame(renderer);
            }
        }
    }

    fn flush_pointer_carets(&mut self, renderer: &Renderer, now: Instant) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            self.pointer_carets.clear();
            return false;
        };
        let mut placed = false;
        for caret in self.pointer_carets.drain(..) {
            if caret.place_at(&renderer.text, &mut self.input, scene, layout, now) {
                self.clipboard_edit = None;
                placed = true;
            }
        }
        placed
    }

    fn refresh_input_frame(&mut self, renderer: &mut Renderer) {
        let frame = self.settle_frame(renderer, true);
        let prepared = self.settle_focus(renderer, true, frame);
        let (scene, layout) = prepared.parts();
        self.update_stack_transitions(scene, layout, true);
        self.frame = Some(prepared);
        self.reconcile_back_gesture();
    }

    fn update_stack_transitions(&mut self, scene: &Node, layout: &LayoutNode, animated: bool) {
        if animated && !self.input.reduce_motion() {
            let now = Instant::now();
            self.stack_transitions.advance(now);
            if let Some((previous_scene, previous_layout)) =
                self.frame.as_ref().map(PreparedFrame::parts)
            {
                self.stack_transitions.update_with_input(
                    (previous_scene, previous_layout),
                    (scene, layout),
                    now,
                    Some(&self.input),
                );
            }
        } else {
            self.stack_transitions = StackTransitions::default();
        }
        if self.input.sync_stack_transitions(&self.stack_transitions) {
            self.input.reconcile(scene, layout);
        }
    }

    fn settle_focus(
        &mut self,
        renderer: &mut Renderer,
        animated: bool,
        mut frame: PreparedFrame,
    ) -> PreparedFrame {
        for _ in 0..8 {
            let dirty_on_entry = self.component.scene_dirty();
            let had_requests = !self.focus.is_empty();
            if self.scene_touches.reconcile(
                &mut self.input,
                &mut self.component,
                frame.scene(),
                frame.layout(),
            ) {
                frame = self.settle_frame(renderer, animated);
            }
            for request in self.focus.drain_commands() {
                use xrack_layout::FrameRequestOutcome;
                let (command, scrolled) = match frame.apply_input_request(
                    &mut self.component,
                    &mut self.input,
                    &mut self.scene_touches,
                    request,
                ) {
                    FrameRequestOutcome::Skipped => continue,
                    FrameRequestOutcome::Focus { command, scrolled } => (command, scrolled),
                    FrameRequestOutcome::SceneTouch => {
                        frame = self.settle_frame(renderer, animated);
                        continue;
                    }
                    FrameRequestOutcome::TextEdited { focused } => {
                        self.reveal_editor_caret |= focused;
                        if self.component.scene_dirty() || !self.scroll.is_empty() {
                            frame = self.settle_frame(renderer, animated);
                        }
                        continue;
                    }
                };
                if scrolled {
                    frame = self.settle_frame(renderer, animated);
                }
                if let Some(command) = command {
                    self.input.sync_editor(frame.scene());
                    self.text_command(frame.scene(), command);
                    if self.component.scene_dirty() || !self.scroll.is_empty() {
                        frame = self.settle_frame(renderer, animated);
                    }
                }
            }
            let delivered = self.focus_observers.publish_frame_events(
                &mut self.input,
                &mut self.component,
                &frame,
                self.window_status.active,
            );
            if had_requests || delivered {
                self.session
                    .observers
                    .sync_text(&frame, &self.input, &mut renderer.text);
            }
            // A continuously invalidated scene has already been through
            // settle_frame. Do not multiply its retry budget by the focus
            // loop when no focus command or event could have changed it.
            let stale =
                dirty_on_entry && !had_requests && !delivered && !self.session.has_pending_commit();
            if (stale || !self.component.scene_dirty())
                && self.focus.is_empty()
                && self.scroll.is_empty()
            {
                break;
            }
            frame = self.settle_frame(renderer, animated);
        }
        frame
    }

    fn text_command(&mut self, scene: &Node, command: TextCommand) {
        match command {
            TextCommand::SelectAll
            | TextCommand::SelectWord
            | TextCommand::ClearSelection
            | TextCommand::SetSelection { .. } => {
                self.input.apply_text_selection(scene, command);
                self.reveal_editor_caret = true;
            }
            TextCommand::Undo | TextCommand::Redo => {
                self.input.replay_text_edit(
                    &mut self.component,
                    scene,
                    command == TextCommand::Redo,
                );
            }
            TextCommand::Cut | TextCommand::Copy | TextCommand::Paste => {
                self.request_text_clipboard(scene, command);
            }
        }
    }

    fn request_text_clipboard(&mut self, scene: &Node, command: TextCommand) -> bool {
        self.clipboard_edit = None;
        self.input.break_text_edit_group();
        let Some(context) = TextEditContext::for_clipboard(&self.input, scene, command) else {
            return false;
        };
        let text = (command != TextCommand::Paste).then(|| context.selection().to_owned());
        let html = text.as_ref().and_then(|_| context.selection_html(scene));
        let edit = (command != TextCommand::Copy).then_some(ClipboardEdit::Text {
            context,
            cut: command == TextCommand::Cut,
        });
        self.queue_clipboard(text, html, edit);
        true
    }

    fn queue_clipboard(
        &mut self,
        text: Option<String>,
        html: Option<String>,
        edit: Option<ClipboardEdit>,
    ) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.clipboard_request = Some((ClipboardRequest { id, text }, html));
        self.clipboard_edit = edit.map(|edit| (id, edit));
    }

    pub fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        self.take_clipboard_request_with_html()
            .map(|(request, _)| request)
    }

    /// Consume the same pending request as the plain API, including an
    /// optional text/html representation for an opt-in copy or cut.
    pub fn take_clipboard_request_with_html(
        &mut self,
    ) -> Option<(ClipboardRequest, Option<String>)> {
        self.clipboard_request.take()
    }

    /// Whether a pending paste can also receive HTML from the host.
    pub fn wants_formatted_paste(&self, id: u64) -> bool {
        let Some((
            pending,
            ClipboardEdit::Text {
                context,
                cut: false,
            },
        )) = &self.clipboard_edit
        else {
            return false;
        };
        *pending == id
            && self.frame.as_ref().is_some_and(|frame| {
                context.is_current(&self.input, frame.scene())
                    && context.wants_formatted_paste(frame.scene())
            })
    }

    pub fn finish_clipboard(&mut self, id: u64, success: bool, text: &str) -> bool {
        self.finish_clipboard_with_html(id, success, text, None)
    }

    /// Finish the same request once, using plain text whenever the optional
    /// HTML is not supported or differs from the clipboard's plain text.
    pub fn finish_clipboard_with_html(
        &mut self,
        id: u64,
        success: bool,
        text: &str,
        html: Option<&str>,
    ) -> bool {
        let Some((_, edit)) = self.clipboard_edit.take_if(|(pending, _)| *pending == id) else {
            return false;
        };
        let Some((scene, layout)) = self
            .frame
            .as_ref()
            .filter(|_| success)
            .map(PreparedFrame::parts)
        else {
            return false;
        };
        match edit {
            ClipboardEdit::Text { context, cut } if context.is_current(&self.input, scene) => {
                if !cut
                    && context.wants_formatted_paste(scene)
                    && let Some(fragment) = html
                        .and_then(|html| xrack_runtime::StyledText::from_clipboard_html(text, html))
                {
                    let _scroll = self.scroll.enter();
                    let _focus = self.focus.enter();
                    self.reveal_editor_caret = true;
                    return self.input.insert_formatted_text(
                        &mut self.component,
                        scene,
                        &fragment,
                        Instant::now(),
                    );
                }
                let action = if cut {
                    EditAction::Delete
                } else if !text.is_empty() {
                    EditAction::Insert(text)
                } else {
                    return false;
                };
                self.edit_from(
                    action,
                    if cut {
                        EditSource::Atomic
                    } else {
                        EditSource::Paste
                    },
                );
                true
            }
            ClipboardEdit::Table { destination, apply }
                if self.input.table_paste_target(scene, layout).as_ref() == Some(&destination) =>
            {
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                apply(text)
            }
            _ => false,
        }
    }

    #[doc(hidden)]
    pub fn set_window_active(&mut self, active: bool) {
        self.window_selected = active;
        self.publish_window_status(self.window_status);
    }

    fn publish_window_status(&mut self, mut status: xrack_runtime::WindowStatus) {
        status.active = self.window_selected && status.minimized != Some(true);
        let deactivated = self.window_status.active && !status.active;
        if deactivated {
            self.discard_back_gesture();
            self.release_gamepads();
            self.clipboard_request = None;
            self.clipboard_edit = None;
            self.embedded_text_menu = None;
            self.input.set_touch_selection_handles(false);
            self.cancel_composition_session(None);
            self.cancel_touch_stream();
            self.direct_pointers.clear();
            self.drag_contact = None;
            self.cancel_delay_key();
            self.input.cancel_press();
            self.leave();
            self.input.dismiss_tooltip();
        }
        self.window_status = status;
        self.input.set_editor_window_active(status.active);
        self.component.publish_window_status(status);
        if deactivated && let Some(frame) = &self.frame {
            let (scene, layout) = frame.parts();
            // Clear reactive focus and deliver loss before the next frame's
            // animations can use input held by the previous active window.
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            for event in self.focus_observers.sync(&self.input, scene, layout, false) {
                event.apply(&mut self.component, scene);
            }
        }
    }

    pub fn window_status(&self) -> xrack_runtime::WindowStatus {
        self.window_status
    }

    pub fn request_window_restore(&mut self) {
        let mut status = self.window_status;
        status.minimized = Some(false);
        status.maximized = false;
        status.full_screen = false;
        self.publish_window_status(status);
    }

    fn apply_window_commands(&mut self) -> bool {
        use xrack_runtime::WindowCommand::*;
        let mut status = self.window_status;
        for command in self.component.take_window_commands() {
            match command {
                Minimize => status.minimized = Some(true),
                Maximize | Restore | ToggleMaximized => {
                    status.maximized = match command {
                        Maximize => true,
                        Restore => false,
                        _ => status.full_screen || !status.maximized,
                    };
                    status.minimized = Some(false);
                    status.full_screen = false;
                }
                SetFullScreen(_) | ToggleFullScreen => {
                    status.full_screen = match command {
                        SetFullScreen(enabled) => enabled,
                        _ => !status.full_screen,
                    };
                    if status.full_screen {
                        status.minimized = Some(false);
                    }
                }
            }
        }
        if status == self.window_status {
            return false;
        }
        self.publish_window_status(status);
        true
    }

    pub fn window_closed(&self) -> bool {
        self.window_closed
    }

    pub fn begin_native_dialog(&mut self) -> Option<NativeDialogPresentation> {
        if self.window_closed {
            return None;
        }
        self.dialogs.begin_next()
    }

    pub fn finish_native_dialog(&mut self, id: u64, result: NativeDialogResult) -> bool {
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dialogs.complete(id, result)
    }

    pub(crate) fn native_dialog_is_current(&self, id: u64) -> bool {
        self.dialogs.is_active_request_live(id)
    }

    pub(crate) fn refresh_native_dialogs(&mut self, renderer: &mut Renderer) {
        if self.component.scene_dirty() {
            self.refresh_input_frame(renderer);
            if let Some(frame) = &self.frame {
                self.dialogs.sync(&frame.window_effects().dialogs());
            }
        }
    }

    fn sync_window_effects(&mut self, frame: &PreparedFrame) -> bool {
        let effects = self
            .session
            .sync_effects(Some(frame), self.manual_time.unwrap_or_else(Instant::now));
        self.button_animations.sync(&effects.button_animations);
        self.dialogs.sync(&effects.dialogs());
        let media_changed = self.media.sync(effects.media());
        self.image_playback
            .sync(self.clock + self.sampled_at, effects.playback())
            || media_changed
    }
}

fn embedded_text_offsets(text: &str, positions: [usize; 2]) -> Option<[usize; 2]> {
    let byte = |position| {
        let mut utf16 = 0;
        for (offset, character) in text.char_indices() {
            if utf16 == position {
                return Some(offset);
            }
            utf16 += character.len_utf16();
            if utf16 > position {
                return None;
            }
        }
        (utf16 == position).then_some(text.len())
    };
    Some([byte(positions[0])?, byte(positions[1])?])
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

fn navigation_key(key: &str) -> Option<NavigationKey> {
    Some(match key {
        "ArrowLeft" => NavigationKey::Left,
        "ArrowRight" => NavigationKey::Right,
        "ArrowUp" => NavigationKey::Up,
        "ArrowDown" => NavigationKey::Down,
        "Home" => NavigationKey::Home,
        "End" => NavigationKey::End,
        "PageUp" => NavigationKey::PageUp,
        "PageDown" => NavigationKey::PageDown,
        _ => return None,
    })
}

fn activation_key(key: &str) -> Option<ActivationKey> {
    match key {
        "Enter" => Some(ActivationKey::Enter),
        " " => Some(ActivationKey::Space),
        _ => None,
    }
}

//! Resolve the original and live mounts once. Control semantics live in
//! xrack-runtime. The native adapter connects them to writers and listeners.
mod controls;
mod editor;
mod pickers;
mod range;
mod selection;

use super::application::{App, Mount};
use xrack_runtime::{
    ApplicationState, Component, ComponentExt, ControlAction, FocusEvent, GamepadEvent, InputRoute,
    ItemKind, Node, RoutedEvent, Value, text_input_value,
};

use std::{collections::BTreeMap, rc::Rc};
type Handler = Rc<dyn Fn(&[Value]) -> bool>;
type Writer = Rc<dyn Fn(Value) -> bool>;
#[derive(Default)]
pub(super) struct Listeners {
    pub handlers: BTreeMap<&'static str, Handler>,
    pub writers: BTreeMap<&'static str, Writer>,
}

/// A short-lived event context. The shown node owns sampled values. The
/// live node owns current bindings. Re-resolve the same mount after a
/// handler when the next notification must see its writes.
#[derive(Clone, Copy)]
struct Target<'a> {
    app: &'a App,
    path: &'a [usize],
    slot: &'a Mount,
    old: &'a Node,
    node: &'a Node,
    input: InputRoute<'a>,
}

impl App {
    // Use the closest mounted component. A Rust child inserted into a slot
    // has its own native mount and must bypass the surrounding AOT handler.
    fn embedded_route(
        &self,
        scene: &Node,
        current: &Node,
        path: &[usize],
    ) -> Option<(usize, super::component_view::Route)> {
        let routes = self.routes.borrow();
        if routes.is_empty() {
            return None;
        }
        for depth in (0..=path.len()).rev() {
            let prefix = &path[..depth];
            let candidate = current.at_path(prefix)?;
            let Some(id) = candidate.mounted_item().map(|m| m.id()) else {
                continue;
            };
            if let Some(route) = routes.get(&id) {
                return (scene.at_path(prefix)?.mounted_item()?.id() == id)
                    .then(|| (depth, route.clone()));
            }
            if self.mount(candidate).is_some() {
                break;
            }
        }
        None
    }

    // A path can be reused between sampling input and dispatch. Compare the
    // mounted identity in both snapshots before committing a user edit.
    fn route_checked(&mut self, scene: &Node, path: &[usize], input: InputRoute<'_>) -> bool {
        let event = input.event();
        let Some(old) = event.input_target(scene, path) else {
            return false;
        };
        let current = self.current();
        let Some(node) = event.input_target(&current, path) else {
            return false;
        };
        if !input.is_current()
            || old.kind != node.kind
            || old.mounted_item().map(|m| m.id()) != node.mounted_item().map(|m| m.id())
        {
            return false;
        }
        let Some(slot) = self.mount(node) else {
            if let Some(result) = self.time_wheel(scene, &current, path, old, input) {
                return result;
            }
            let Some((depth, route)) = self.embedded_route(scene, &current, path) else {
                return false;
            };
            let Some(child) = scene.at_path(&path[..depth]) else {
                return false;
            };
            return route(child, &path[depth..], input);
        };
        Target {
            app: self,
            path,
            slot: &slot,
            old,
            node,
            input,
        }
        .deliver()
    }
}

impl Target<'_> {
    fn with_current<T>(self, read: impl FnOnce(&Node) -> T) -> Option<T> {
        let frame = self.app.current();
        let fresh = match self.input.event() {
            RoutedEvent::Range(_) => frame.range_target(self.path)?,
            _ => frame.at_path(self.path)?,
        };
        (fresh.kind == self.node.kind
            && fresh.mounted_item()?.id() == self.node.mounted_item()?.id())
        .then(|| read(fresh))
    }

    fn deliver(self) -> bool {
        let Self {
            slot, node, input, ..
        } = self;
        match *input.event() {
            RoutedEvent::Drag(event) => {
                let (name, args) = event.notification();
                slot.has(name) && slot.emit(name, &args.into_values())
            }
            RoutedEvent::Dispatch(name) => slot.notify(node, name, input),
            RoutedEvent::Pointer(data) => {
                if let Some(pointer) = node.pointer_handle() {
                    pointer.publish_event(data);
                }
                slot.emit("pointer-event", &[Value::PointerEvent(*data)])
            }
            RoutedEvent::Key(phase, key) => {
                slot.emit(phase.handler(), &[Value::KeyEvent(key.clone())])
            }
            RoutedEvent::Wheel(data) => slot.emit(
                if node.kind == ItemKind::WheelHandler {
                    "wheel"
                } else {
                    "scroll-event"
                },
                &[Value::WheelEvent(*data)],
            ),
            RoutedEvent::Focus(FocusEvent::Lost(_)) if slot.has("editing-finished") => {
                if node.kind == ItemKind::ComboBox && !xrack_runtime::combo_editable(node) {
                    slot.focus.discard_editor_changes();
                    return false;
                }
                let text = text_input_value(node);
                slot.focus.take_editor_changes(text)
                    && slot.emit(
                        "editing-finished",
                        &[
                            text.to_owned().into(),
                            node.accepts_text_submission().into(),
                        ],
                    )
            }
            RoutedEvent::Focus(data) => data.deliver(|event, focused, reason| {
                let arg = Value::FocusReason(reason);
                if event.name() == "focus-within-changed" {
                    slot.emit(event.name(), &[focused.into(), arg])
                } else {
                    slot.emit(event.name(), &[arg])
                }
            }),
            RoutedEvent::Edit(text) => self.edit_text(text),
            RoutedEvent::EditStyled(_) => self.edit_styled(),
            RoutedEvent::Range(action) => self.range(action),
            RoutedEvent::Control(action) => self.control(action),
            _ => false,
        }
    }
}

impl Component for App {
    xrack_runtime::component_capabilities!(VirtualContent, WindowController);

    fn route_input(
        &mut self,
        scene: &Node,
        path: &[usize],
        input: xrack_runtime::InputRoute<'_>,
    ) -> bool {
        self.route_checked(scene, path, input)
    }
    fn render(&self) -> Node {
        self.current().as_ref().clone()
    }
    fn render_shared(&self) -> Rc<Node> {
        self.current()
    }

    fn scene_dirty(&self) -> bool {
        self.dirty()
    }
    fn dispatch(&mut self, id: &str, event: &str) -> bool {
        let scene = self.current();
        fn find(node: &Node, id: &str, path: &mut Vec<usize>) -> bool {
            if node.element_id() == Some(id) {
                return true;
            }
            for (index, child) in node.materialized_children() {
                path.push(index);
                if find(child, id, path) {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        if !find(&scene, id, &mut path) {
            return false;
        }
        self.dispatch_at(&scene, &path, event)
    }
}
impl xrack_runtime::capabilities::VirtualContent for App {
    fn list_rows(&self, path: &[usize], rows: std::ops::Range<usize>) -> Vec<Node> {
        self.current().list_rows_at(path, rows)
    }
}
impl xrack_runtime::capabilities::WindowController for App {
    fn close_requested(&mut self) -> bool {
        self.mount(&self.current())
            .is_none_or(|m| !m.has("close-requested") || m.emit("close-requested", &[]))
    }
    fn accepts_gamepad(&self) -> bool {
        self.mount(&self.current())
            .is_some_and(|m| m.has("gamepad-changed"))
    }
    fn gamepad_changed(&mut self, e: GamepadEvent) {
        if let Some(m) = self.mount(&self.current()) {
            m.emit(
                "gamepad-changed",
                &[
                    e.device.into(),
                    e.connected.into(),
                    e.left_stick.into(),
                    e.right_stick.into(),
                    e.buttons.into(),
                    e.left_trigger.into(),
                    e.right_trigger.into(),
                ],
            );
        }
    }
    fn publish_application_state(&mut self, state: ApplicationState, notify: bool) {
        if notify && let Some(m) = self.mount(&self.current()) {
            m.emit("application-state-changed", &[state.into()]);
        }
    }
}

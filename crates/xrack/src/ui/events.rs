use super::application::{App, Mount};
use xrack_runtime::{
    ApplicationState, CheckState, Component, ControlAction, EventResult, FocusEvent, GamepadEvent,
    ItemKind, KeyEvent, KeyPhase, Node, PointerEvent, RangeAction, RoutedEvent, ScrollBarRange,
    SearchInput, SearchUpdate, SliderInterval, SliderRange, Value, WheelEvent, combo_count,
    combo_label, prepare_index_selection, prepare_range_view, search_suggestion, spin_value_after,
    text_input_value,
};

use std::{collections::BTreeMap, rc::Rc};
type Handler = Rc<dyn Fn(&[Value]) -> bool>;
type Writer = Rc<dyn Fn(Value)>;
#[derive(Default)]
pub(super) struct Listeners {
    pub handlers: BTreeMap<&'static str, Handler>,
    pub writers: BTreeMap<&'static str, Writer>,
}

impl Mount {
    fn search(&self, node: &Node, input: SearchInput) -> bool {
        input.apply(
            || node.boolean("live", false),
            |update| {
                let (name, text) = match update {
                    SearchUpdate::SetText(text) => {
                        self.write("text", text.to_owned().into());
                        return;
                    }
                    SearchUpdate::Edited(text) => ("edited", text),
                    SearchUpdate::Accepted(text) => ("accepted", text),
                    SearchUpdate::Triggered(text) => ("search-triggered", text),
                    SearchUpdate::Selected(text) => ("selected", text),
                };
                self.emit(name, &[text.to_owned().into()]);
            },
        )
    }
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
    fn route(&mut self, scene: &Node, path: &[usize], event: RoutedEvent<'_>) -> bool {
        self.route_checked(scene, path, &event, true)
    }

    fn route_checked(
        &mut self,
        scene: &Node,
        path: &[usize],
        event: &RoutedEvent<'_>,
        deliver_native: bool,
    ) -> bool {
        let Some(old) = event.input_target(scene, path) else {
            return false;
        };
        let current = self.current();
        let Some(node) = event.input_target(&current, path) else {
            return false;
        };
        if old.mounted_item().map(|m| m.id()) != node.mounted_item().map(|m| m.id()) {
            return false;
        }
        // Give native controls the same range, keyboard, pointer and activation
        // handling as compiled components. deliver_input invokes route_input
        // for ordinary listeners after offering the event to the native item.
        if deliver_native && node.kind == ItemKind::CustomItem {
            return event.deliver_input(self, &current, path);
        }
        let Some(slot) = self.mount(node) else {
            let Some((depth, route)) = self.embedded_route(scene, &current, path) else {
                return false;
            };
            let Some(child) = scene.at_path(&path[..depth]) else {
                return false;
            };
            return event
                .with_input(scene, path, |input| route(child, &path[depth..], input))
                .unwrap_or(false);
        };
        match *event {
            RoutedEvent::Drag(event) => {
                let (name, args) = event.notification();
                slot.has(name) && slot.emit(name, &args.into_values())
            }
            RoutedEvent::Dispatch(name) => self.notify(&slot, node, name),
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
            RoutedEvent::Edit(text) => {
                if text_input_value(old) != text_input_value(node) {
                    return false;
                }
                if node.kind == ItemKind::SearchField {
                    return slot.search(node, SearchInput::Edit(text.to_owned()));
                }
                if slot.has("editing-finished") {
                    slot.focus.record_editor_edit(text_input_value(node), text);
                }
                let value = Value::String(text.to_owned());
                let property = if node.kind == ItemKind::ComboBox {
                    "edit-text"
                } else {
                    "text"
                };
                let wrote = slot.write(property, value.clone());
                let handled = match node.kind {
                    ItemKind::LineEdit | ItemKind::TextInput => slot.emit("edited", &[]),
                    _ => slot.emit("edited", &[value]),
                };
                wrote || handled
            }
            RoutedEvent::Range(action) => {
                // A drag is relative to the limits and orientation the user saw.
                prepare_range_view(
                    old,
                    action,
                    || true,
                    |key| node.properties.get(key).cloned(),
                    || (),
                )
                .is_some()
                    && self.range(&slot, node, path, action)
            }
            RoutedEvent::Control(action) => self.control(&slot, old, node, action),
            _ => false,
        }
    }
    fn notify(&self, slot: &Mount, node: &Node, event: &str) -> bool {
        let mut handled = false;
        if event == "clicked" && xrack_runtime::is_toggle(node.kind) {
            let result = CheckState::prepare_toggle(
                None,
                || node.check_state(),
                || node.boolean("tristate", false),
            );
            if let Some(next) = result {
                handled = slot.write("checked", (next == CheckState::Checked).into());
                handled |= slot.write("check-state", next.into());
                handled |= slot.emit("toggled", &[]);
                handled |= slot.emit("check-state-changed", &[next.into()]);
            }
        } else if event == "clicked" && node.boolean("checkable", false) {
            if let Some(next) =
                RoutedEvent::Dispatch(event).checked_after(node.boolean("checked", false))
            {
                handled = slot.write("checked", next.into());
                handled |= slot.emit("toggled", &[]);
            }
        } else if event == "accepted"
            && matches!(node.kind, ItemKind::TextInput | ItemKind::LineEdit)
        {
            if !node.accepts_text_submission() {
                return false;
            }
            let text = text_input_value(node);
            let finished = slot.focus.take_editor_changes(text);
            let accepted = slot.emit(event, &[]);
            return (finished
                && slot.emit("editing-finished", &[text.to_owned().into(), true.into()]))
                || accepted;
        } else if event == "accepted"
            && matches!(node.kind, ItemKind::SearchField | ItemKind::ComboBox)
        {
            return slot.emit(event, &[Value::String(text_input_value(node).to_owned())]);
        }
        slot.emit(event, &[]) || handled
    }
    fn range(&self, slot: &Mount, node: &Node, path: &[usize], action: RangeAction) -> bool {
        let mut changed = false;
        match node.kind {
            ItemKind::Slider | ItemKind::Dial | ItemKind::ScrollBar => {
                let (name, next, current) = if node.kind == ItemKind::ScrollBar {
                    let range = ScrollBarRange::from_node(node);
                    ("position", range.apply(action), range.position)
                } else {
                    let range = SliderRange::from_node(node);
                    ("value", range.apply(action), range.value())
                };
                action.deliver(
                    next,
                    |n| {
                        changed = slot.write(name, n.into());
                        changed |= slot.emit("changed", &[n.into()]);
                    },
                    || {},
                );
                if action.is_release() {
                    let frame = self.current();
                    if let Some(updated) = frame.range_target(path)
                        && node.mounted_item().map(|m| m.id())
                            == updated.mounted_item().map(|m| m.id())
                    {
                        let n = updated.number(name).unwrap_or(next.unwrap_or(current));
                        changed |= slot.emit("released", &[n.into()]);
                    }
                }
            }
            ItemKind::RangeSlider => {
                let Some(index) = path.last().copied() else {
                    return false;
                };
                let interval = SliderInterval::from_node(node);
                let next = interval.apply(index, action);
                if let Some([lower, upper]) = next {
                    changed = slot.write("lower-value", lower.into());
                    changed |= slot.write("upper-value", upper.into());
                    changed |= slot.emit("changed", &[lower.into(), upper.into()]);
                }
                if action.is_release() {
                    let [lo, hi] = next.unwrap_or_else(|| interval.values());
                    changed |= slot.emit("released", &[lo.into(), hi.into()]);
                }
            }
            _ => {}
        }
        changed
    }
    fn control(&self, slot: &Mount, old: &Node, node: &Node, action: ControlAction) -> bool {
        match action {
            ControlAction::SetSwitch(_) => {
                let Some(next) =
                    RoutedEvent::Control(action).checked_after(node.boolean("checked", false))
                else {
                    return false;
                };
                let wrote = slot.write("checked", next.into());
                slot.emit("toggled", &[]) || wrote
            }
            ControlAction::ValidateTextSubmission => node.accepts_text_submission(),
            ControlAction::Spin(spin) => {
                let Some(n) = spin_value_after(node, spin) else {
                    return false;
                };
                let wrote = slot.write("value", n.into());
                slot.emit("edited", &[n.into()]) || wrote
            }
            ControlAction::Expander(open) => {
                let wrote = slot.write("expanded", open.into());
                slot.emit("expanded-changed", &[open.into()]) || wrote
            }
            ControlAction::SubmitSearch | ControlAction::ClearSearch | ControlAction::Select(_)
                if node.kind == ItemKind::SearchField =>
            {
                SearchInput::from_control(
                    old,
                    action,
                    || true,
                    || !node.boolean("read-only", false),
                    || text_input_value(node).to_owned(),
                    || node.text("suggestions-for").map(str::to_owned),
                    |i| search_suggestion(node, i).map(str::to_owned),
                )
                .is_some_and(|input| slot.search(node, input))
            }
            ControlAction::Select(index) => {
                let count = match node.kind {
                    ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView => {
                        if combo_label(old, index) != combo_label(node, index) {
                            return false;
                        }
                        combo_count(node)
                    }
                    ItemKind::StandardListView => {
                        if !xrack_runtime::ListMetrics::has_row_in_model(
                            old,
                            index,
                            node.model_stamp(),
                        ) {
                            return false;
                        }
                        node.list_view().metrics.map_or(0, |m| m.row_count)
                    }
                    ItemKind::PageIndicator => node.int("count").unwrap_or(0).max(0) as usize,
                    _ => node.children.len(),
                };
                let Some(next) = prepare_index_selection(
                    index,
                    || true,
                    |i| i >= 0 && (i as usize) < count,
                    || node.int("current-index").unwrap_or(-1),
                ) else {
                    return false;
                };
                let wrote = slot.write("current-index", next.into());
                if node.kind == ItemKind::ComboBox {
                    let text = combo_label(node, index).unwrap_or_default().into_owned();
                    slot.emit("selected", &[text.into()]) || wrote
                } else {
                    slot.emit("changed", &[next.into()]) || wrote
                }
            }
            ControlAction::ActivateMenuItem
            | ControlAction::ActivateAction
            | ControlAction::ActivateShortcut => slot.emit("activated", &[]),
            ControlAction::AmbiguousShortcut => slot.emit("activated-ambiguously", &[]),
            ControlAction::Popup(open) | ControlAction::Drawer(open) => {
                let wrote = slot.write("open", open.into());
                slot.emit(if open { "opened" } else { "closed" }, &[]) || wrote
            }
            ControlAction::ReselectTab(index) => {
                slot.emit("tab-reselected", &[(index as i64).into()])
            }
            ControlAction::DelayButton(checked) => {
                if old.boolean("checked", false) != node.boolean("checked", false)
                    || old.int("delay") != node.int("delay")
                {
                    return false;
                }
                let wrote = slot.write("checked", checked.into());
                (checked && slot.emit("activated", &[])) || wrote
            }
            _ => false,
        }
    }
}

impl Component for App {
    fn route_input(
        &mut self,
        scene: &Node,
        path: &[usize],
        input: xrack_runtime::InputRoute<'_>,
    ) -> bool {
        self.route_checked(scene, path, input.event(), false)
    }
    fn render(&self) -> Node {
        self.current().as_ref().clone()
    }
    fn render_shared(&self) -> Rc<Node> {
        self.current()
    }
    fn list_rows(&self, path: &[usize], rows: std::ops::Range<usize>) -> Vec<Node> {
        self.current().list_rows_at(path, rows)
    }
    fn drag_event_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        event: &xrack_runtime::DragEvent,
    ) -> bool {
        self.route(scene, path, RoutedEvent::Drag(event))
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
            for (index, child) in node.children.iter().enumerate() {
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
    fn dispatch_at(&mut self, scene: &Node, path: &[usize], name: &str) -> bool {
        self.route(scene, path, RoutedEvent::Dispatch(name))
    }
    fn control_at(&mut self, scene: &Node, path: &[usize], action: ControlAction) -> bool {
        self.route(scene, path, RoutedEvent::Control(action))
    }
    fn edit_at(&mut self, scene: &Node, path: &[usize], text: String) -> bool {
        self.route(scene, path, RoutedEvent::Edit(&text))
    }
    fn adjust_range_at(&mut self, scene: &Node, path: &[usize], action: RangeAction) -> bool {
        self.route(scene, path, RoutedEvent::Range(action))
    }
    fn pointer_event_at(&mut self, scene: &Node, path: &[usize], event: &PointerEvent) -> bool {
        self.route(scene, path, RoutedEvent::Pointer(event))
    }
    fn key_event_at(
        &mut self,
        scene: &Node,
        path: &[usize],
        phase: KeyPhase,
        key: &KeyEvent,
    ) -> EventResult {
        self.route(scene, path, RoutedEvent::Key(phase, key)).into()
    }
    fn wheel_event_at(&mut self, scene: &Node, path: &[usize], event: &WheelEvent) -> EventResult {
        self.route(scene, path, RoutedEvent::Wheel(event)).into()
    }
    fn focus_event_at(&mut self, scene: &Node, path: &[usize], event: FocusEvent) -> bool {
        self.route(scene, path, RoutedEvent::Focus(event))
    }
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

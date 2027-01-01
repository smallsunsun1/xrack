//! Bind the runtime's control decisions to native state. No listener borrow
//! crosses a state write, since the write can invalidate the view.
use super::{ControlAction, InputRoute, Mount, Node, Target, Value};
use xrack_runtime::{
    CheckState, ControlBehavior as Behavior, DialogEvent, ItemKind, SearchInput, SpinAction,
    delay_button_transition_is_current, is_toggle, prepare_action_activation,
    prepare_expander_change, prepare_group_box_toggle, search_suggestion, set_overlay_open,
    spin_view_is_current, text_input_value,
};

impl Mount {
    pub(super) fn change(&self, property: &str, event: &str, value: Value) -> bool {
        let wrote = self.write(property, value.clone());
        self.emit(event, &[value]) || wrote
    }

    fn expand(&self, node: &Node, requested: Option<bool>, input: InputRoute<'_>) -> bool {
        prepare_expander_change(Some(input), requested, || node.boolean("expanded", false))
            .is_some_and(|expanded| self.change("expanded", "expanded-changed", expanded.into()))
    }

    fn toggle(&self, node: &Node, input: InputRoute<'_>) -> bool {
        let Some(next) = CheckState::prepare_toggle(
            Some(input),
            || node.check_state(),
            || node.boolean("tristate", false),
        ) else {
            return false;
        };
        let mut handled = self.write("checked", (next == CheckState::Checked).into());
        handled |= self.write("check-state", next.into());
        handled |= self.emit("toggled", &[]);
        handled |= self.emit("check-state-changed", &[next.into()]);
        handled
    }

    fn activate(&self, node: &Node, event: &str, input: InputRoute<'_>) -> bool {
        let Some(change) = prepare_action_activation(
            || input.is_current(),
            || node.boolean("checkable", false),
            || node.boolean("checked", false),
        ) else {
            return false;
        };
        let mut handled = false;
        if let Some(checked) = change {
            handled = self.write("checked", checked.into());
            if event == "clicked" {
                handled |= self.emit("toggled", &[]);
            }
        }
        self.emit(event, &[]) || handled
    }

    pub(super) fn notify(&self, node: &Node, event: &str, input: InputRoute<'_>) -> bool {
        match (node.kind.behavior(), event) {
            (Behavior::GroupBox, "clicked") => prepare_group_box_toggle(
                Some(input),
                || node.boolean("checkable", false),
                || node.boolean("checked", true),
            )
            .is_some_and(|checked| self.change("checked", "toggled", checked.into())),
            (Behavior::Expander, "clicked") => self.expand(node, None, input),
            (Behavior::PushButton, "clicked") => self.activate(node, event, input),
            (_, "clicked") if is_toggle(node.kind) => self.toggle(node, input),
            (Behavior::TextEntry, "accepted") => {
                if !node.accepts_text_submission() {
                    return false;
                }
                let text = text_input_value(node);
                let finished = self.focus.take_editor_changes(text);
                let accepted = self.emit(event, &[]);
                (finished && self.emit("editing-finished", &[text.to_owned().into(), true.into()]))
                    || accepted
            }
            _ => node.kind.supports_untyped_dispatch(event) && self.emit(event, &[]),
        }
    }

    fn spin(&self, old: &Node, node: &Node, action: SpinAction, input: InputRoute<'_>) -> bool {
        let Some(next) = action.value_after(old) else {
            return false;
        };
        let current = || {
            node.properties
                .get("value")
                .and_then(xrack_runtime::PropertyRef::to_value)
                .unwrap_or_else(|| {
                    if node.kind == ItemKind::DoubleSpinBox {
                        Value::Float(0.)
                    } else {
                        Value::Int(0)
                    }
                })
        };
        spin_view_is_current(
            old,
            action,
            || input.is_current(),
            current,
            |key| {
                node.properties
                    .get(key)
                    .and_then(xrack_runtime::PropertyRef::to_value)
            },
        ) && input.is_current()
            && self.change("value", "edited", next)
    }
}

impl Target<'_> {
    pub(super) fn control(self, action: ControlAction) -> bool {
        let Self {
            old,
            node,
            slot,
            input,
            ..
        } = self;
        use ControlAction as A;
        match (node.kind.behavior(), action) {
            (Behavior::CalendarSelection, A::Calendar(action)) => self.calendar(action),
            (Behavior::SwipeDelegate, A::SwipeDelegate(side)) => {
                xrack_runtime::prepare_swipe_side(
                    old,
                    side,
                    input,
                    || node.swipe_side(),
                    |part| {
                        node.children
                            .iter()
                            .any(|n| n.kind == part && n.is_visible())
                    },
                ) && slot.change("open-side", "changed", Value::SwipeSide(side))
            }
            (Behavior::SwipeDelegate, A::FullSwipe { side, from }) => {
                old.swipe_side() == from
                    && node.swipe_side() == from
                    && old.allows_full_swipe(side)
                    && node.allows_full_swipe(side)
                    && slot.emit("full-swiped", &[Value::SwipeSide(side)])
            }
            (Behavior::Switch, A::SetSwitch(_)) => slot.toggle(node, input),
            (Behavior::TextEntry | Behavior::MultilineEntry, A::ValidateTextSubmission) => {
                node.accepts_text_submission()
            }
            (Behavior::SpinBox | Behavior::DoubleSpinBox, A::Spin(action)) => {
                slot.spin(old, node, action, input)
            }
            (Behavior::Expander, A::Expander(open)) => slot.expand(node, Some(open), input),
            (Behavior::SearchField, A::SubmitSearch | A::ClearSearch | A::Select(_)) => {
                SearchInput::from_control(
                    old,
                    action,
                    || input.is_current(),
                    || !node.boolean("read-only", false),
                    || text_input_value(node).to_owned(),
                    || node.text("suggestions-for").map(str::to_owned),
                    |i| search_suggestion(node, i).map(str::to_owned),
                )
                .is_some_and(|choice| self.search(choice))
            }
            (Behavior::ComboBox, A::Select(_) | A::AcceptComboText) => {
                slot.combo_input(old, node, action, input)
            }
            (_, A::Select(_) | A::ReselectTab(_) | A::PickTumbler { .. }) => {
                slot.select(old, node, action, input)
            }
            (Behavior::MenuItem, A::ActivateMenuItem) | (Behavior::Action, A::ActivateAction) => {
                slot.activate(node, "activated", input)
            }
            (Behavior::Shortcut, A::ActivateShortcut) => slot.emit("activated", &[]),
            (Behavior::Shortcut, A::AmbiguousShortcut) => slot.emit("activated-ambiguously", &[]),
            (Behavior::Dialog, A::Dialog(_) | A::DialogCommand(_)) => DialogEvent::deliver(
                action,
                input,
                || node.boolean("open", false),
                || {
                    slot.write("open", false.into());
                },
                |event| {
                    slot.emit(event.handler(), &[]);
                },
            ),
            (Behavior::Popup, A::Popup(open)) | (Behavior::Drawer, A::Drawer(open)) => {
                set_overlay_open(
                    open,
                    Some(input),
                    || node.boolean("open", false),
                    |open| {
                        slot.write("open", open.into());
                    },
                    |open| {
                        slot.emit(if open { "opened" } else { "closed" }, &[]);
                    },
                )
            }
            (Behavior::DelayButton, A::DelayButton(checked)) => {
                if !delay_button_transition_is_current(
                    old,
                    checked,
                    || input.is_current(),
                    || node.int("delay"),
                    || node.boolean("checked", false),
                ) || !input.is_current()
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

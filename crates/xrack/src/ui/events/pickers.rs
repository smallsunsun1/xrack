//! Picker internals are synthesized at projection time. The owning widget
//! receives the action only if its original mount and options still match.
use super::{App, ControlAction, InputRoute, ItemKind, Node, RoutedEvent, Target, Value};
use xrack_runtime::{
    CalendarAction, CalendarState, CalendarUpdate, TimePickerOptions, apply_calendar_action,
};

impl App {
    pub(super) fn time_wheel(
        &self,
        scene: &Node,
        current: &Node,
        path: &[usize],
        old: &Node,
        input: InputRoute<'_>,
    ) -> Option<bool> {
        let RoutedEvent::Control(action @ ControlAction::PickTumbler { .. }) = input.event() else {
            return None;
        };
        let (&index, parent) = path.split_last()?;
        let picker = current.at_path(parent)?;
        if picker.kind != ItemKind::TimePicker {
            return None;
        }
        let slot = self.mount(picker)?;
        let shown = scene.at_path(parent)?;
        if shown.kind != picker.kind || shown.mounted_item()?.id() != picker.mounted_item()?.id() {
            return Some(false);
        }
        Some(
            TimePickerOptions::select_input(
                old,
                index,
                *action,
                input,
                || TimePickerOptions::from_node(picker),
                || picker.time("time").unwrap_or_default(),
            )
            .is_some_and(|time| slot.change("time", "changed", Value::Time(time))),
        )
    }
}

impl Target<'_> {
    pub(super) fn calendar(self, action: CalendarAction) -> bool {
        if !self.input.is_current()
            || CalendarState::from_node(self.old) != CalendarState::from_node(self.node)
            || self.old.int("week-start").unwrap_or(1) != self.node.int("week-start").unwrap_or(1)
        {
            return false;
        }
        apply_calendar_action(self.old, action, |update| {
            match update {
                CalendarUpdate::SetDate(date) => self.slot.write("date", Value::Date(date)),
                CalendarUpdate::SetMonth(date) => {
                    self.slot.write("display-month", Value::Date(date))
                }
                CalendarUpdate::DateChanged(date) => {
                    self.slot.emit("changed", &[Value::Date(date)])
                }
                CalendarUpdate::MonthChanged(date) => {
                    self.slot.emit("month-changed", &[Value::Date(date)])
                }
                CalendarUpdate::Activated(date) => {
                    self.slot.emit("activated", &[Value::Date(date)])
                }
            };
        })
    }
}

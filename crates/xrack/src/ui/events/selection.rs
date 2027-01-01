//! Selection targets keep both their logical address and their mounted
//! identity. A replacement at the same position must not receive a stale click.
use super::{ControlAction, InputRoute, ItemKind, Mount, Node};
use xrack_runtime::{
    ButtonGroupSelection, ControlBehavior as Behavior, ListMetrics, Tumbler, apply_index_selection,
    group_item, prepare_group_selection, prepare_index_selection, radio_value,
};

impl Mount {
    pub(super) fn select(
        &self,
        old: &Node,
        node: &Node,
        action: ControlAction,
        input: InputRoute<'_>,
    ) -> bool {
        use ControlAction as A;
        let current = || node.int("current-index").unwrap_or(-1);
        match (node.kind.behavior(), action) {
            (Behavior::IndexedSelection, A::Select(index)) => apply_index_selection(
                input,
                index,
                || node.boolean("interactive", false),
                || node.int("count").unwrap_or(0),
                current,
                |value| self.write("current-index", value.into()) || self.has("changed"),
                |value| {
                    self.emit("changed", &[value.into()]);
                },
            ),
            (Behavior::ListSelection, A::Select(index))
                if node.kind == ItemKind::StandardListView =>
            {
                prepare_index_selection(
                    index,
                    || ListMetrics::has_row_in_model(old, index, node.model_stamp()),
                    |i| {
                        node.list_view()
                            .metrics
                            .is_some_and(|m| (i as usize) < m.row_count)
                    },
                    current,
                )
                .is_some_and(|i| {
                    input.is_current() && self.change("current-index", "changed", i.into())
                })
            }
            (Behavior::WheelSelection, A::PickTumbler { .. }) => Tumbler::prepare_selection(
                old,
                action,
                || input.is_current(),
                || node.tumbler_items(),
                || node.int("count").unwrap_or(0),
                current,
            )
            .is_some_and(|i| {
                input.is_current() && self.change("current-index", "changed", i.into())
            }),
            (
                Behavior::RadioGroup | Behavior::SwipeView | Behavior::TabGroup,
                A::Select(index) | A::ReselectTab(index),
            ) => {
                let label = prepare_group_selection(
                    old,
                    index,
                    input,
                    || old.model_stamp() == node.model_stamp(),
                    || {
                        node.text("current-value").map_or_else(
                            || ButtonGroupSelection::Index(current()),
                            |s| ButtonGroupSelection::Value(s.to_owned()),
                        )
                    },
                    |slot, label| {
                        let shown = group_item(old, slot)?;
                        let live = group_item(node, slot)?;
                        if shown.mounted_item().map(|m| m.id())
                            != live.mounted_item().map(|m| m.id())
                        {
                            return None;
                        }
                        Some(if label {
                            radio_value(live).to_owned()
                        } else {
                            String::new()
                        })
                    },
                );
                let Some(label) = label else {
                    return false;
                };
                let Ok(index) = i64::try_from(index) else {
                    return false;
                };
                if matches!(action, A::ReselectTab(_)) {
                    return self.emit("tab-reselected", &[index.into()]);
                }
                let wrote = if node.text("current-value").is_some() {
                    self.write("current-value", label.clone().into())
                } else {
                    self.write("current-index", index.into())
                };
                let notified = if node.kind == ItemKind::RadioGroup {
                    self.emit("selected", &[label.into()])
                } else {
                    self.emit("changed", &[index.into()])
                };
                wrote || notified
            }
            _ => false,
        }
    }
}

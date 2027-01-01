//! A drag uses the bounds seen by the user. Release observes any edits made
//! by the change handler, provided the original mount still exists.
use super::{ItemKind, Target, Value};
use xrack_runtime::{RangeAction, ScrollBarRange, SliderInterval, SliderRange, prepare_range_view};

impl Target<'_> {
    pub(super) fn range(self, action: RangeAction) -> bool {
        let Self {
            slot,
            old,
            node,
            input,
            path,
            ..
        } = self;
        let Some(()) = prepare_range_view(
            old,
            action,
            || input.is_current(),
            |key| {
                node.properties
                    .get(key)
                    .and_then(xrack_runtime::PropertyRef::to_value)
            },
            || (),
        ) else {
            return false;
        };
        if !input.is_current() {
            return false;
        }
        let release = || {
            if !slot.has("released") {
                return;
            }
            self.with_current(|live| {
                if live.kind == ItemKind::RangeSlider {
                    slot.emit(
                        "released",
                        &SliderInterval::from_node(live).values().map(Value::Float),
                    );
                } else {
                    slot.emit("released", &[SliderRange::from_node(live).value().into()]);
                }
            });
        };
        match node.kind {
            ItemKind::Slider | ItemKind::Dial => action.deliver(
                SliderRange::from_node(node).apply(action),
                |n| {
                    slot.change("value", "changed", n.into());
                },
                release,
            ),
            ItemKind::ScrollBar
                if node.scroll_target().is_none() && node.boolean("interactive", true) =>
            {
                ScrollBarRange::from_node(node)
                    .apply(action)
                    .is_some_and(|value| slot.change("position", "changed", value.into()))
            }
            ItemKind::RangeSlider => {
                let Some(&handle) = path.last() else {
                    return false;
                };
                let interval = SliderInterval::from_node(node);
                let [lower, upper] = interval.values();
                let raw = [
                    node.number("lower-value").unwrap_or(lower),
                    node.number("upper-value").unwrap_or(upper),
                ];
                action.deliver(
                    interval.changed_values(handle, action, raw),
                    |[lo, hi]| {
                        if let Some(value) = lo {
                            slot.write("lower-value", value.into());
                        }
                        if let Some(value) = hi {
                            slot.write("upper-value", value.into());
                        }
                        slot.emit(
                            "changed",
                            &[lo.unwrap_or(lower).into(), hi.unwrap_or(upper).into()],
                        );
                    },
                    release,
                )
            }
            _ => false,
        }
    }
}

//! Translate accessibility scroll and value adjustment requests to control actions.

use super::*;

pub(crate) fn swipe_scroll_selection(
    action: Action,
    view: &Node,
    item: &LayoutNode,
) -> Option<usize> {
    let key = match action {
        Action::ScrollUp => NavigationKey::Up,
        Action::ScrollDown => NavigationKey::Down,
        Action::ScrollLeft => NavigationKey::Left,
        Action::ScrollRight => NavigationKey::Right,
        _ => return None,
    };
    swipe_view_selection(view, item, key)
}

pub(super) fn scroll_actions(node: &mut AccessibleNode, item: &LayoutNode, scale: f64) {
    let scroll_on = |axis| {
        item.attached_scroll_geometry()
            .filter(|bar| bar.orientation == axis)
            .map(|bar| bar.scroll)
            .or_else(|| item.scroll_on(axis))
    };
    if let Some(scroll) =
        scroll_on(Orientation::Horizontal).filter(|scroll| scroll.max_offset > 0.0)
    {
        let offset = if mirrored_scroll(item) {
            scroll.max_offset - scroll.offset
        } else {
            scroll.offset
        };
        node.set_scroll_x_min(0.0);
        node.set_scroll_x_max(f64::from(scroll.max_offset) * scale);
        node.set_scroll_x(f64::from(offset) * scale);
        if offset > 0.0 {
            node.add_action(Action::ScrollLeft);
        }
        if offset < scroll.max_offset {
            node.add_action(Action::ScrollRight);
        }
        node.add_action(Action::SetScrollOffset);
    }
    if let Some(scroll) = scroll_on(Orientation::Vertical).filter(|scroll| scroll.max_offset > 0.0)
    {
        node.set_scroll_y_min(0.0);
        node.set_scroll_y_max(f64::from(scroll.max_offset) * scale);
        node.set_scroll_y(f64::from(scroll.offset) * scale);
        if scroll.offset > 0.0 {
            node.add_action(Action::ScrollUp);
        }
        if scroll.offset < scroll.max_offset {
            node.add_action(Action::ScrollDown);
        }
        node.add_action(Action::SetScrollOffset);
    }
}

pub(crate) fn requested_scroll(
    action: Action,
    data: Option<&ActionData>,
    node: &Node,
    item: &LayoutNode,
    scale: f64,
) -> [Option<f32>; 2] {
    if let Some(bar) = item.attached_scroll_geometry() {
        let index = usize::from(bar.orientation == Orientation::Vertical);
        let current = f64::from(bar.scroll.offset);
        let sign = if bar.reversed() { -1.0 } else { 1.0 };
        let line = f64::from(bar.step);
        let step = if matches!(data, Some(ActionData::ScrollUnit(ScrollUnit::Item))) {
            line
        } else {
            f64::from(bar.page)
        };
        let value = match (action, data, bar.orientation) {
            (Action::SetValue, Some(ActionData::NumericValue(value)), _) => *value,
            (Action::SetScrollOffset, Some(ActionData::SetScrollOffset(point)), _) => {
                let offset = [point.x, point.y][index] / scale;
                if bar.reversed() {
                    f64::from(bar.scroll.max_offset) - offset
                } else {
                    offset
                }
            }
            (Action::Increment, _, _) => current + line,
            (Action::Decrement, _, _) => current - line,
            (Action::ScrollLeft, _, Orientation::Horizontal)
            | (Action::ScrollUp, _, Orientation::Vertical) => current - step * sign,
            (Action::ScrollRight, _, Orientation::Horizontal)
            | (Action::ScrollDown, _, Orientation::Vertical) => current + step * sign,
            _ => return [None, None],
        };
        let mut offsets = [None, None];
        offsets[index] = value
            .is_finite()
            .then(|| value.clamp(0.0, f64::from(bar.scroll.max_offset)) as f32);
        return offsets;
    }
    if action == Action::SetScrollOffset {
        return match data {
            Some(ActionData::SetScrollOffset(point)) => {
                let offset = |value: f64| {
                    value
                        .is_finite()
                        .then(|| (value / scale).clamp(0.0, f64::from(f32::MAX)) as f32)
                };
                let x = offset(point.x).map(|x| {
                    if item.scroll_axis_reversed(Orientation::Horizontal)
                        && let Some(scroll) = item.scroll_on(Orientation::Horizontal)
                    {
                        scroll.max_offset - x
                    } else {
                        x
                    }
                });
                [x, offset(point.y)]
            }
            _ => [None, None],
        };
    }
    let (index, direction, axis) = match action {
        Action::ScrollUp => (1, -1.0, Orientation::Vertical),
        Action::ScrollDown => (1, 1.0, Orientation::Vertical),
        Action::ScrollLeft => (0, -1.0, Orientation::Horizontal),
        Action::ScrollRight => (0, 1.0, Orientation::Horizontal),
        _ => return [None, None],
    };
    let Some(scroll) = item.scroll_on(axis) else {
        return [None, None];
    };
    let viewport = item
        .table
        .as_ref()
        .map_or_else(
            || item.scroll_viewport(axis),
            |table| match axis {
                Orientation::Horizontal => table.scrollable_body(),
                Orientation::Vertical => table.body,
            },
        )
        .intersect(item.clip);
    let step = match (data, axis) {
        (Some(ActionData::ScrollUnit(ScrollUnit::Item)), Orientation::Vertical)
            if node.list_view().metrics.is_some() =>
        {
            ListMetrics::row_height_at(
                node,
                node.list_view().metrics.map_or(0, |list| list.first_row),
            )
        }
        (Some(ActionData::ScrollUnit(ScrollUnit::Item)), _) => 28.0,
        (_, Orientation::Horizontal) => viewport.width,
        (_, Orientation::Vertical) => viewport.height,
    };
    let mut offsets = [None, None];
    let direction = if item.scroll_axis_reversed(axis) {
        -direction
    } else {
        direction
    };
    offsets[index] = Some((scroll.offset + direction * step).clamp(0.0, scroll.max_offset));
    offsets
}

pub(crate) fn requested_standalone_scroll(
    action: Action,
    data: Option<&ActionData>,
    node: &Node,
) -> Option<RangeAction> {
    let range = ScrollBarRange::from_node(node);
    match (action, data) {
        (Action::SetValue, Some(ActionData::NumericValue(value)))
            if value.is_finite() && range.maximum() > 0.0 =>
        {
            Some(RangeAction::SetFraction(
                value.clamp(0.0, range.maximum()) / range.maximum(),
            ))
        }
        (Action::Increment, _) => Some(RangeAction::Increase),
        (Action::Decrement, _) => Some(RangeAction::Decrease),
        _ => None,
    }
}

pub(crate) fn supports_ios_edit_activation(node: &Node) -> bool {
    (xrack_runtime::is_text_input(node.kind) && !node.text_read_only()) || spin_editable(node)
}

pub(super) fn exact_numeric(value: i64) -> Option<f64> {
    (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER)
        .contains(&value)
        .then_some(value as f64)
}

pub(crate) fn spin_set_value(node: &Node, data: Option<&ActionData>) -> Option<SpinAction> {
    use xrack_runtime::{SpinDecimal, decimal_separator};
    if !spin_editable(node) || !node.boolean("enabled", true) {
        return None;
    }
    match (node.kind, data?) {
        (ItemKind::SpinBox, ActionData::Value(text)) => {
            text.trim().parse::<i64>().ok().map(SpinAction::Commit)
        }
        (ItemKind::SpinBox, ActionData::NumericValue(n))
            if n.abs() <= MAX_SAFE_INTEGER as f64 && n.fract() == 0. =>
        {
            Some(SpinAction::Commit(*n as i64))
        }
        (ItemKind::DoubleSpinBox, ActionData::Value(text)) => {
            SpinDecimal::parse(text, decimal_separator(node)).map(SpinAction::CommitDecimal)
        }
        (ItemKind::DoubleSpinBox, ActionData::NumericValue(n)) => {
            SpinDecimal::new(*n).map(SpinAction::CommitDecimal)
        }
        _ => None,
    }
}

/// Both the advertised actions and the eventual request consult the live
/// control semantics. Bounds alone cannot account for wrapping or a draft.
pub(crate) fn adjustment(
    input: &Interaction,
    scene: &Node,
    path: &[usize],
    node: &Node,
    action: Action,
) -> Option<Adjustment> {
    if !node.boolean("enabled", true) {
        return None;
    }
    let increase = match action {
        Action::Increment => true,
        Action::Decrement => false,
        _ => return None,
    };
    if node.kind.is_indexed_selector() {
        let index = page_indicator_step(node, increase)?;
        return Some(Adjustment::Control(ControlAction::Select(index)));
    }
    if is_spin_box(node.kind) {
        let step = if increase {
            SpinAction::Increase
        } else {
            SpinAction::Decrease
        };
        let resolved = input.resolve_spin_action(scene, path, step)?;
        if node.kind == ItemKind::DoubleSpinBox {
            decimal_spin_value_after(node, resolved)?;
        } else {
            spin_value_after(node, resolved)?;
        }
        // apply_control resolves the live draft at dispatch.
        return Some(Adjustment::Control(ControlAction::Spin(step)));
    }
    let step = if increase {
        RangeAction::Increase
    } else {
        RangeAction::Decrease
    };
    if node.kind == ItemKind::RangeThumb {
        let (&thumb, parent) = path.split_last()?;
        SliderInterval::from_node(scene.at_path(parent)?).apply(thumb, step)?;
    } else if matches!(node.kind, ItemKind::Slider | ItemKind::Dial)
        || node.custom_range().is_some()
    {
        SliderRange::from_node(node).apply(step)?;
    } else {
        return None;
    }
    Some(Adjustment::Range(step))
}

pub(crate) fn supports_text_value(node: &Node) -> bool {
    if let Some(c) = node.text_client() {
        return !c.read_only;
    }
    (xrack_runtime::is_text_input(node.kind)
        || combo_editable(node)
        || node.cell_view().editor.is_some() && xrack_runtime::editable_table_cell(node))
        && !node.boolean("read-only", false)
}

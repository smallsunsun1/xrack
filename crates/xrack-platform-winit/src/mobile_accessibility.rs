use crate::EmbeddedAccessibility;
use crate::accessibility::{self, Route};
use accesskit::{Action, ActionData, ActionRequest, TreeId, TreeUpdate};
use xrack_renderer_wgpu::{EmbeddedAccessAction, EmbeddedView};
use xrack_runtime::{ControlAction, ItemKind, Node, RangeAction, SpinAction};

const ACTIONS: &[Action] = &[
    Action::Focus,
    Action::Click,
    Action::SetValue,
    Action::Increment,
    Action::Decrement,
    Action::ScrollUp,
    Action::ScrollDown,
    Action::ScrollLeft,
    Action::ScrollRight,
    Action::SetScrollOffset,
];

#[derive(Default)]
pub(crate) struct MobileAccessibility {
    projection: EmbeddedAccessibility,
    latest: Option<TreeUpdate>,
}

impl MobileAccessibility {
    pub(crate) fn update(&mut self, view: &EmbeddedView) -> bool {
        let Some(mut update) = self.projection.update(view) else {
            return false;
        };
        let Some((frame, _, _)) = view.frame_context() else {
            return false;
        };
        for (id, node) in &mut update.nodes {
            let supported: Vec<_> = ACTIONS
                .iter()
                .copied()
                .filter(|&action| {
                    node.supports_action(action)
                        && supports_route(
                            action,
                            self.projection.0.route_for_action(*id, action),
                            frame.scene(),
                        )
                })
                .collect();
            node.clear_actions();
            node.clear_custom_actions();
            for action in supported {
                node.add_action(action);
            }
        }
        self.latest = Some(update);
        true
    }

    pub(crate) fn latest(&self) -> Option<&TreeUpdate> {
        self.latest.as_ref()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn projection(&self) -> &accessibility::Projection {
        &self.projection.0
    }

    pub(crate) fn reset(&mut self) {
        self.projection.reset();
        self.latest = None;
    }

    pub(crate) fn perform(&self, view: &mut EmbeddedView, request: ActionRequest) -> bool {
        if request.target_tree != TreeId::ROOT
            || !self.latest.as_ref().is_some_and(|tree| {
                tree.nodes.iter().any(|(id, node)| {
                    *id == request.target_node && node.supports_action(request.action)
                })
            })
        {
            return false;
        }
        let route = self
            .projection
            .0
            .route_for_action(request.target_node, request.action);
        if let Some(Route::ControlPart { target, action }) = route {
            return request.action == Action::Click
                && view.accessibility_action(target, EmbeddedAccessAction::Control(action));
        }
        let Some(Route::Element {
            target,
            kind,
            standard_kind,
        }) = route
        else {
            return false;
        };
        let Some((frame, _, _)) = view.frame_context() else {
            return false;
        };
        let Some(node) = target.node_in(frame.scene()) else {
            return false;
        };
        if node.kind != kind || node.standard_button_kind() != standard_kind {
            return false;
        }
        let action = match request.action {
            Action::Focus => EmbeddedAccessAction::Focus,
            Action::Click if accessibility::supports_text_value(node) => {
                EmbeddedAccessAction::Focus
            }
            Action::Click => EmbeddedAccessAction::Activate,
            Action::SetValue if accessibility::supports_text_value(node) => {
                let Some(ActionData::Value(value)) = request.data.as_ref() else {
                    return false;
                };
                EmbeddedAccessAction::Edit(value)
            }
            Action::SetValue if range_kind(kind) => {
                let value = match request.data.as_ref() {
                    Some(ActionData::NumericValue(value)) => Some(*value),
                    Some(ActionData::Value(value)) => value.parse::<f64>().ok(),
                    _ => None,
                };
                let Some(value) = value.filter(|value| value.is_finite()) else {
                    return false;
                };
                EmbeddedAccessAction::Range(RangeAction::SetValue(value))
            }
            Action::Increment if range_kind(kind) => {
                EmbeddedAccessAction::Range(RangeAction::Increase)
            }
            Action::Decrement if range_kind(kind) => {
                EmbeddedAccessAction::Range(RangeAction::Decrease)
            }
            Action::Increment | Action::Decrement
                if matches!(kind, ItemKind::SpinBox | ItemKind::DoubleSpinBox) =>
            {
                let step = if request.action == Action::Increment {
                    SpinAction::Increase
                } else {
                    SpinAction::Decrease
                };
                EmbeddedAccessAction::Control(ControlAction::Spin(step))
            }
            Action::Increment | Action::Decrement if kind == ItemKind::PageIndicator => {
                let Some(index) =
                    xrack_runtime::page_indicator_step(node, request.action == Action::Increment)
                else {
                    return false;
                };
                EmbeddedAccessAction::Control(ControlAction::Select(index))
            }
            Action::ScrollUp
            | Action::ScrollDown
            | Action::ScrollLeft
            | Action::ScrollRight
            | Action::SetScrollOffset => {
                let Some(layout) = frame.layout().at_path(&target.path) else {
                    return false;
                };
                EmbeddedAccessAction::Scroll(accessibility::requested_scroll(
                    request.action,
                    request.data.as_ref(),
                    node,
                    layout,
                    view.scale().into(),
                ))
            }
            _ => return false,
        };
        view.accessibility_action(target, action)
    }
}

fn range_kind(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Slider | ItemKind::Dial | ItemKind::RangeThumb
    )
}

fn supports_route(action: Action, route: Option<Route>, scene: &Node) -> bool {
    let Some(Route::Element { target, kind, .. }) = route else {
        return matches!(route, Some(Route::ControlPart { .. })) && action == Action::Click;
    };
    let Some(node) = target.node_in(scene) else {
        return false;
    };
    match action {
        Action::Focus => true,
        Action::Click => kind != ItemKind::ComboBox && kind != ItemKind::DelayButton,
        Action::SetValue => accessibility::supports_text_value(node) || range_kind(kind),
        Action::Increment | Action::Decrement => {
            range_kind(kind)
                || matches!(
                    kind,
                    ItemKind::SpinBox | ItemKind::DoubleSpinBox | ItemKind::PageIndicator
                )
        }
        Action::ScrollUp
        | Action::ScrollDown
        | Action::ScrollLeft
        | Action::ScrollRight
        | Action::SetScrollOffset => kind != ItemKind::SwipeView,
        _ => false,
    }
}

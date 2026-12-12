use super::*;

/// Reject controls configured with conflicting forms of the same input.
pub fn control_binding_conflict(kind: &str, has: impl Fn(&str) -> bool) -> Option<String> {
    item_control_binding_conflict(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        has,
    )
}

pub fn item_control_binding_conflict(kind: ItemKind, has: impl Fn(&str) -> bool) -> Option<String> {
    item_binding_conflict(kind, has, None)
}

/// Only suppress the candidate involved in a conflict. An unrelated error
/// elsewhere in the same incomplete buffer must not hide other properties.
pub fn conflicts_with_binding(kind: ItemKind, candidate: &str, has: impl Fn(&str) -> bool) -> bool {
    item_binding_conflict(kind, |key| key == candidate || has(key), Some(candidate)).is_some()
}

fn item_binding_conflict(
    kind: ItemKind,
    has: impl Fn(&str) -> bool,
    candidate: Option<&str>,
) -> Option<String> {
    let both = |a: &str, b: &str| candidate.is_none_or(|c| c == a || c == b) && has(a) && has(b);
    Some(match kind.delegate_base().unwrap_or(kind) {
        ItemKind::Shortcut if both("sequence", "sequences") => {
            "Shortcut requires sequence or sequences".into()
        }
        ItemKind::ComboBox
        | ItemKind::Tumbler
        | ItemKind::PathView
        | ItemKind::RadioGroup
        | ItemKind::ButtonGroup
            if both("current-index", "current-value") =>
        {
            format!("{kind} selection accepts either current-index or current-value")
        }
        kind if kind.is_navigation_group() && both("current-index", "current-value") => {
            format!("{kind} selection accepts either current-index or current-value")
        }
        kind if item_selection_list(kind) && both("row-key-field", "current-index") => {
            format!(
                "{kind} accepts current-key instead of current-index when row-key-field is present"
            )
        }
        ItemKind::CheckBox if both("checked", "check-state") || both("checked", "tristate") => {
            "CheckBox accepts checked or check-state/tristate".into()
        }
        ItemKind::Tumbler | ItemKind::PathView if both("model", "count") => {
            format!("{kind} accepts either model or count")
        }
        _ => return None,
    })
}

/// Check a standalone animation's target, independently of its timing expression.
pub fn animation_target_error(kind: &str, target: &str, root: bool) -> Option<String> {
    animation_error(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        kind,
        target,
        root,
    )
}

pub fn item_animation_target_error(kind: ItemKind, target: &str, root: bool) -> Option<String> {
    animation_error(kind, kind.name(), target, root)
}

fn animation_error(kind: ItemKind, kind_name: &str, target: &str, root: bool) -> Option<String> {
    if root && item_is_window(kind) {
        Some("animate a visual child instead of the Window".into())
    } else if kind == ItemKind::AnimatedImage && playback_property(target) {
        Some("AnimatedImage playback state is read-only".into())
    } else if kind == ItemKind::MediaPlayer && media_read_type(target).is_some() {
        Some("MediaPlayer playback state is read-only".into())
    } else if builtins::item_text_submission_editor(kind)
        && matches!(target, "acceptable-input" | "input-validity")
    {
        Some(format!("property `{kind_name}.{target}` is read-only"))
    } else if item_viewport_property(kind, target)
        || geometry_property(target).is_some()
        || spatial_pose_property_for(kind, target).is_some()
        || item_text_selection_property(kind, target).is_some()
        || item_text_command_property(kind, target)
        || item_combo_popup_property(kind, target).is_some()
        || item_scroll_visual_property(kind, target)
        || item_scroll_state_property(kind, target)
        || item_range_position_property(kind, target)
        || item_view_count_property(kind, target)
        || item_list_selection_property(kind, target)
    {
        Some(format!("property `{kind_name}.{target}` is read-only"))
    } else if builtins::item_text_submission_rule(kind, target)
        || !item_builtin_property(kind, target)
            .as_ref()
            .is_some_and(builtins::animation_value_type)
    {
        Some(format!("cannot animate `{kind_name}.{target}`"))
    } else {
        None
    }
}

pub fn relative_size(kind: &str, name: &str, ty: &Type) -> bool {
    item_relative_size(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        name,
        ty,
    )
}

pub fn item_relative_size(kind: ItemKind, name: &str, ty: &Type) -> bool {
    *ty == Type::Length
        && (matches!(
            name,
            "width"
                | "height"
                | "min-width"
                | "min-height"
                | "max-width"
                | "max-height"
                | "preferred-width"
                | "preferred-height"
                | "transform-origin-x"
                | "transform-origin-y"
        ) || item_content_viewport(kind) && matches!(name, "content-width" | "content-height"))
}

pub(super) fn lower_animation(
    animation: &xrack_syntax::ast::Animation,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<ir::Animation> {
    use xrack_syntax::ast::AnimationValue;
    let mut timing = ir::Animation {
        property: animation.property.clone(),
        duration_ms: 0,
        delay_ms: 0,
        curve: None,
        enabled: None,
        span: animation.span,
    };
    let mut seen = BTreeSet::new();
    for option in &animation.options {
        let name = option.name.as_str();
        if !seen.insert(name) {
            return fail(option.span, format!("duplicate animation option `{name}`"));
        }
        match (name, &option.value) {
            ("duration" | "delay", AnimationValue::Milliseconds(value)) => {
                let value = value
                    .parse::<u32>()
                    .ok()
                    .filter(|ms| *ms <= 60_000)
                    .ok_or_else(|| Diagnostic {
                        span: option.span,
                        message: format!("animation {name} must be 0–60000ms"),
                    })?;
                if name == "duration" {
                    timing.duration_ms = value;
                } else {
                    timing.delay_ms = value;
                }
            }
            ("duration" | "delay", _) => {
                return fail(
                    option.span,
                    format!("animation {name} requires an integer duration in ms"),
                );
            }
            ("easing", AnimationValue::Expression(value)) => timing.curve = easing_curve(value)?,
            ("enabled", AnimationValue::Expression(value)) => {
                timing.enabled = Some(expression_as(value, scope, owner, Type::Bool)?)
            }
            ("easing" | "enabled", _) => {
                return fail(option.span, format!("invalid animation {name}"));
            }
            _ => return fail(option.span, format!("unknown animation option `{name}`")),
        }
    }
    Ok(timing)
}

fn easing_curve(value: &xrack_syntax::ast::Expr) -> Result<Option<[f64; 4]>> {
    use xrack_syntax::ast::ExprKind;
    fn number(value: &xrack_syntax::ast::Expr) -> Option<f64> {
        let (value, sign) = match &value.kind {
            ExprKind::Unary { op, value } if op == "-" => (value.as_ref(), -1.0),
            ExprKind::Unary { op, value } if op == "+" => (value.as_ref(), 1.0),
            _ => (value, 1.0),
        };
        match &value.kind {
            ExprKind::Literal {
                value,
                ty: Type::Int | Type::Float,
            } => value
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| v * sign),
            _ => None,
        }
    }
    match &value.kind {
        ExprKind::Reference(name) => {
            let name = name.strip_prefix("Easing.").unwrap_or(name);
            Ok(Some(match name {
                "linear" => return Ok(None),
                "ease" => [0.25, 0.1, 0.25, 1.0],
                "ease-in" => [0.42, 0.0, 1.0, 1.0],
                "ease-out" => [0.0, 0.0, 0.58, 1.0],
                "ease-in-out" => [0.42, 0.0, 0.58, 1.0],
                _ => return fail(value.span, format!("unknown easing `{name}`")),
            }))
        }
        ExprKind::Call(call) if call.callee == "cubic-bezier" => {
            if let [x1, y1, x2, y2] = call.arguments.as_slice()
                && let [Some(x1), Some(y1), Some(x2), Some(y2)] =
                    [number(x1), number(y1), number(x2), number(y2)]
                && (0.0..=1.0).contains(&x1)
                && (0.0..=1.0).contains(&x2)
            {
                return Ok(Some([x1, y1, x2, y2]));
            }
            fail(
                value.span,
                "cubic-bezier requires four finite numbers with both x coordinates in [0, 1]",
            )
        }
        _ => fail(
            value.span,
            "easing requires a named curve or cubic-bezier(x1, y1, x2, y2)",
        ),
    }
}

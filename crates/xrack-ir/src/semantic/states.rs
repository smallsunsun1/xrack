use super::*;

fn state_target<'a>(
    reference: &'a str,
    owner: &'a str,
    scope: &'a Scope<'_>,
    span: Span,
) -> Result<(&'a str, &'a str, Type, bool)> {
    let (target, property) = reference.split_once('.').unwrap_or((owner, reference));
    let target = scope.receiver(owner, target).unwrap_or(target);
    let Some(element) = scope.owners.get(target) else {
        return fail(span, format!("unknown state target `{target}`"));
    };
    let mut path = target;
    while path != owner {
        let current = &scope.owners[path];
        if current.repeated {
            return fail(span, "state targets cannot cross a repetition boundary");
        }
        let Some(parent) = current.parent.as_deref() else {
            return fail(
                span,
                "state targets must belong to the declaring element or its descendants",
            );
        };
        path = parent;
    }
    if !visual_state_target(&element.kind) {
        return fail(
            span,
            "state targets must be visual elements or component instances",
        );
    }
    if element.members.iter().any(|member| {
        matches!(member, Member::Binding(binding)
        if binding.name == property && binding.two_way)
    }) {
        return fail(
            span,
            format!("state cannot override two-way property `{reference}`"),
        );
    }
    let kind = element.kind.as_str();
    if element.instance {
        let secondary = element
            .parent
            .as_deref()
            .is_some_and(|parent| scope.owners[parent].kind == "SecondaryWindow");
        if !secondary && let Some(ty) = layout_item_property(property) {
            return Ok((target, property, ty, false));
        }
        let Some(input) = element.properties.get(property) else {
            return fail(span, format!("unknown component input `{reference}`"));
        };
        if input.mode == ast::PropertyMode::Formula
            || !matches!(input.visibility.as_str(), "in" | "in-out")
        {
            return fail(
                span,
                format!("state requires a public writable component input `{reference}`"),
            );
        }
        scope.member_reference(span, reference, target, input.span, property);
        return Ok((target, property, input.ty.clone(), true));
    }
    let Some(ty) = state_property(kind, property) else {
        return fail(span, format!("state cannot override `{kind}.{property}`"));
    };
    Ok((target, property, ty, false))
}

pub fn visual_state_target(kind: &str) -> bool {
    item_visual_state_target(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_visual_state_target(kind: ItemKind) -> bool {
    !item_nonvisual_element(kind) && kind != ItemKind::TableColumn
}

pub(super) fn item_button_appearance_control(kind: ItemKind) -> bool {
    kind.is_push_button()
        || matches!(
            kind,
            ItemKind::DelayButton | ItemKind::DialogButton | ItemKind::StandardButton
        )
}

pub fn state_property(kind: &str, property: &str) -> Option<Type> {
    item_state_property(
        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
        property,
    )
}

pub fn item_state_property(kind: ItemKind, property: &str) -> Option<Type> {
    if kind.is_component_loader()
        && matches!(
            property,
            "active" | "source" | "source-url" | "asynchronous" | "status"
        )
    {
        return None;
    }
    let visual = layout_item_property(property).is_some()
        || box_shadow_type(property).is_some()
        || kind.is_spatial() && matches!(property, "position" | "orientation" | "scale" | "pivot")
        || kind == ItemKind::Camera3D
            && (builtins::SCENE_CAMERA_LENS_FLOATS.contains(&property)
                || property == "camera-clip-normal")
        || property == "clip"
        || kind == ItemKind::ProgressIndicator
            && matches!(property, "minimum" | "maximum" | "progress")
        || item_button_appearance_control(kind) && matches!(property, "primary" | "flat")
        || kind == ItemKind::RoundButton && property == "radius"
        || kind == ItemKind::ToolSeparator
            && matches!(property, "orientation" | "stroke-width" | "padding")
        || (item_pane(kind) || builtins::item_text_editor(kind))
            && matches!(
                property,
                "padding" | "padding-left" | "padding-right" | "padding-top" | "padding-bottom"
            )
        || matches!(
            property,
            "x" | "y"
                | "width"
                | "height"
                | "background"
                | "color"
                | "border-width"
                | "border-color"
                | "border-radius"
                | "border-top-left-radius"
                | "border-top-right-radius"
                | "border-bottom-left-radius"
                | "border-bottom-right-radius"
                | "visible"
                | "enabled"
                | "link-color"
                | "selection-color"
                | "selected-text-color"
                | "placeholder-text-color"
                | "font-family"
                | "font-weight"
                | "font-italic"
                | "font-size"
                | "accessible-name"
                | "accessible-description"
                | "title"
                | "source"
                | "source-clip-x"
                | "source-clip-y"
                | "source-clip-width"
                | "source-clip-height"
                | "horizontal-tile-mode"
                | "vertical-tile-mode"
                | "image-rendering"
                | "colorize"
                | "fill"
                | "stroke"
                | "stroke-width"
        )
        || property == "text"
            && matches!(
                kind,
                ItemKind::Text
                    | ItemKind::Label
                    | ItemKind::StyledText
                    | ItemKind::Button
                    | ItemKind::ToolButton
                    | ItemKind::RoundButton
                    | ItemKind::DialogButton
                    | ItemKind::DelayButton
                    | ItemKind::StandardButton
                    | ItemKind::CheckBox
                    | ItemKind::RadioButton
                    | ItemKind::Switch
                    | ItemKind::MenuItem
            );
    item_builtin_property(kind, property).filter(|_| visual)
}

pub(super) fn lower_states(
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Option<(ir::StateSelection, BTreeMap<String, StateTarget>)>> {
    let mut selection = ir::StateSelection {
        owner: owner.into(),
        cases: Vec::new(),
        span,
    };
    let mut targets: BTreeMap<String, StateTarget> = BTreeMap::new();
    let mut names = BTreeSet::new();
    for state in members
        .iter()
        .filter_map(|member| {
            if let Member::States(block) = member {
                Some(block.states.as_slice())
            } else {
                None
            }
        })
        .flatten()
    {
        if nonvisual_element(&scope.owners[owner].kind) {
            return fail(
                state.span,
                "states require a visual element or component instance",
            );
        }
        check_name(&state.name, state.span)?;
        if !names.insert(&state.name) {
            return fail(state.span, format!("duplicate state `{}`", state.name));
        }
        let when = state.when.as_ref().map_or_else(
            || Ok(ir::Expr::literal(Type::Bool, "false", state.span)),
            |value| expression_as(value, scope, owner, Type::Bool),
        )?;
        let case = selection.cases.len() as i64;
        selection.cases.push((state.name.clone(), when));
        let mut changes = BTreeMap::new();
        for change in &state.changes {
            let (target, name, ty, instance_input) =
                state_target(&change.name, owner, scope, change.span)?;
            let can_animate = !instance_input && builtins::animation_value_type(&ty);
            if changes.insert((target, name), can_animate).is_some() {
                return fail(
                    change.span,
                    format!("duplicate state binding for `{}`", change.name),
                );
            }
            if scope.state_targets.get(target).is_some_and(|state| {
                state
                    .bindings
                    .iter()
                    .any(|binding| binding.binding.name == name)
            }) {
                return fail(
                    change.span,
                    format!("`{}` already belongs to another state group", change.name),
                );
            }
            let anchor = if instance_input {
                None
            } else {
                anchor_reference(name, &change.value, scope, target)?
            };
            let value = if let Some(value) = anchor {
                value
            } else if !instance_input && relative_size(&scope.owners[target].kind, name, &ty) {
                let value = expression(&change.value, scope, owner)?;
                if value.ty == Type::Percent {
                    value
                } else {
                    coerce(value, ty)?
                }
            } else {
                expression_as(&change.value, scope, owner, ty)?
            };
            targets
                .entry(target.into())
                .or_default()
                .bindings
                .push(ir::StateBinding {
                    owner: owner.into(),
                    case,
                    instance_input,
                    binding: ir::Binding {
                        initial: false,
                        name: name.into(),
                        value,
                        span: change.span,
                    },
                });
        }
        let mut timing_keys = BTreeSet::new();
        for wildcard in [false, true] {
            for transition in &state.transitions {
                let directions: &[&str] = match transition.direction.as_str() {
                    "in" => &["in"],
                    "out" => &["out"],
                    "in-out" => &["in", "out"],
                    _ => return fail(state.span, "invalid transition direction"),
                };
                for animation in transition
                    .animations
                    .iter()
                    .filter(|animation| (animation.property == "*") == wildcard)
                {
                    let properties = if wildcard {
                        changes
                            .iter()
                            .filter(|(_, can_animate)| **can_animate)
                            .map(|(&key, _)| key)
                            .collect()
                    } else {
                        let (target, name, _, _) =
                            state_target(&animation.property, owner, scope, animation.span)?;
                        if changes.get(&(target, name)) != Some(&true) {
                            return fail(
                                animation.span,
                                "transitions require an animatable property changed by this state",
                            );
                        }
                        vec![(target, name)]
                    };
                    let config = lower_animation(animation, scope, owner)?;
                    for (target, property) in properties {
                        let element = &scope.owners[target];
                        if target == "root" && is_window(&element.kind) {
                            return fail(
                                animation.span,
                                "animate a visual child instead of the Window",
                            );
                        }
                        if element.members.iter().any(|member| matches!(member, Member::Animation(existing) if existing.property == property)) {
                            return fail(animation.span, format!("`{property}` already has a property animation"));
                        }
                        if !element.members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == property)) {
                            return fail(animation.span, format!("transition for `{property}` requires a base binding"));
                        }
                        for &direction in directions {
                            if !timing_keys.insert((target, property, direction)) {
                                if wildcard {
                                    continue;
                                }
                                return fail(
                                    animation.span,
                                    format!("duplicate `{direction}` transition for `{property}`"),
                                );
                            }
                            let mut animation = config.clone();
                            animation.property = property.into();
                            targets.entry(target.into()).or_default().timings.push(
                                ir::StateTiming {
                                    owner: owner.into(),
                                    case,
                                    direction: direction.into(),
                                    animation,
                                },
                            );
                        }
                    }
                }
            }
        }
    }
    Ok((!selection.cases.is_empty()).then_some((selection, targets)))
}

use super::*;

pub(super) const CANVAS_RESOURCE_DIRECTORY: &str = "resource-directory";

pub(super) fn canvas_source_directory(span: Span) -> ir::Expr {
    ir::Expr {
        // Distinct source files must remain distinct to CSE.
        value: span.source.to_string(),
        ..ir::Expr::operation("source_directory", Type::String, vec![], span)
    }
}

pub(super) fn has_canvas_resource_directory(component: &ast::Component) -> bool {
    component.members.iter().any(|member| matches!(member, Member::Handler(handler)
        if handler.name == "canvas-frame-result"))
        && component.members.iter().filter_map(as_property).any(|property| {
            property.name == CANVAS_RESOURCE_DIRECTORY && property.ty == Type::String
                && property.visibility == "in" && property.value.as_ref().is_none_or(|expr| {
                    matches!(&expr.kind, ExprKind::Literal { value, ty: Type::String } if value == "\"\"")
                })
        })
}

pub(super) fn component<'a>(
    c: &'a ast::Component,
    scope: Scope<'a>,
) -> Result<Vec<LoweredMember<'a>>> {
    check_name(&c.name, c.span)?;
    if c.nonvisual {
        for member in &c.members {
            match member {
                Member::Property(_) | Member::Callback(_) | Member::Handler(_) => {}
                Member::Element(child) if child.ty == "Timer" && child.id.is_some() => {}
                Member::Element(child)
                    if scope
                        .definitions
                        .and_then(|defs| defs.get(child.ty.as_str()))
                        .is_some_and(|definition| definition.nonvisual) => {}
                _ => {
                    return fail(
                        member.span(),
                        "Object accepts only properties, functions, callbacks and named Object instances",
                    );
                }
            }
        }
    }
    if c.global {
        if let Some(member) = c.members.iter().find(|member| {
            !matches!(
                member,
                Member::Property(_) | Member::Callback(_) | Member::Handler(_)
            )
        }) {
            return fail(
                member.span(),
                "global only accepts properties, callbacks and handlers",
            );
        }
    }
    if is_builtin(&c.name) {
        return fail(
            c.span,
            format!(
                "component name `{}` conflicts with a built-in element",
                c.name
            ),
        );
    }
    if !is_builtin(&c.base) {
        return fail(
            c.span,
            format!(
                "unknown base element `{}`; component inheritance is not supported yet",
                c.base
            ),
        );
    }
    if matches!(c.base.as_str(), "Tooltip" | "PopupWindow") {
        return fail(c.span, format!("{} requires a visual owner", c.base));
    }
    if swipe_slot(&c.base) {
        return fail(c.span, "swipe slots require a direct SwipeDelegate parent");
    }
    let physics_parents = builtins::spatial_physics_parents(&c.base);
    if !physics_parents.is_empty() {
        return fail(
            c.span,
            format!(
                "{} requires a direct {} parent",
                c.base,
                physics_parents.join(" or ")
            ),
        );
    }
    let parents = control_part_parents(&c.base);
    if !parents.is_empty() {
        return fail(
            c.span,
            format!(
                "{} requires a direct {} parent",
                c.base,
                parents.join(" or ")
            ),
        );
    }
    if c.base == "SplitHandle" {
        return fail(c.span, "SplitHandle requires a direct SplitView parent");
    }
    if matches!(c.base.as_str(), "PageHeader" | "PageFooter") {
        return fail(
            c.span,
            format!(
                "{} requires a direct Page parent or ApplicationWindow parent",
                c.base
            ),
        );
    }
    if c.base == "Action" {
        return fail(
            c.span,
            "Action requires a named declaration inside a component",
        );
    }
    if matches!(
        c.base.as_str(),
        "Timer"
            | "FrameAnimation"
            | "GameClock"
            | "SoundEffect"
            | "MeshLoader3D"
            | "Repeater3D"
            | "Loader3D"
            | "ActionGroup"
            | "ButtonGroup"
            | "SecondaryWindow"
    ) || native_dialog(&c.base)
    {
        return fail(
            c.span,
            format!("{} requires a named declaration inside a component", c.base),
        );
    }
    if matches!(c.base.as_str(), "Menu" | "MenuItem" | "MenuSeparator") {
        return fail(
            c.span,
            "menu definitions require a MenuBar, Menu, or ContextMenuArea parent",
        );
    }
    if matches!(
        c.base.as_str(),
        "Tab"
            | "TabButton"
            | "SwipePage"
            | "StackPage"
            | "RadioButton"
            | "RadioDelegate"
            | "DayCell"
            | "TableColumn"
            | "TableRow"
            | "TableCell"
            | "TreeRow"
            | "TreeCell"
    ) {
        return fail(c.span, "component root cannot be a tab or radio option");
    }
    let mut lowered = Vec::new();
    for p in c.members.iter().filter_map(as_property) {
        let mut property = property(p, &scope, "root")?;
        if p.name == CANVAS_RESOURCE_DIRECTORY && has_canvas_resource_directory(c) {
            property.init = canvas_source_directory(c.span);
        }
        lowered.push(LoweredMember::Property(property));
    }
    for member in &c.members {
        if let Member::Handler(h) = member
            && scope.callback_info("root", &h.name).is_none()
            && !control_event(&c.base, &h.name)
        {
            return fail(h.span, format!("unknown callback `{}`", h.name));
        }
    }
    lower_local_callbacks(&c.members, &scope, "root", &mut lowered)?;
    let root_span = if c.base == "MediaPlayer" {
        c.base_span
    } else {
        c.span
    };
    element(
        (&c.base, Some("root"), root_span, None),
        &c.members,
        &scope,
        "root",
        None,
        None,
        &mut lowered,
    )?;
    capture_static_initializers(&mut lowered);
    Ok(lowered)
}

// Capture visual initializer values in the existing construction-time
// property storage. Repeated visual bindings have a separate row cache.
fn capture_static_initializers(members: &mut Vec<LoweredMember<'_>>) {
    let mut names: BTreeSet<_> = members
        .iter()
        .filter_map(|member| match member {
            LoweredMember::Property(property) => Some(rust_name(&property.name)),
            LoweredMember::Callback(callback) => Some(rust_name(&callback.name)),
            _ => None,
        })
        .collect();
    let mut next = 0;
    let mut scopes = vec![(false, false)];
    let mut captures = Vec::new();
    for member in members.iter_mut() {
        let &(instance, repeated) = binding_scope(&scopes);
        let binding = match member {
            LoweredMember::BeginElement { kind, .. } => {
                scopes.push((
                    matches!(kind, LoweredElementKind::Component(_)),
                    repeated
                        || kind
                            .builtin()
                            .and_then(item_visual_template_inputs)
                            .is_some(),
                ));
                continue;
            }
            LoweredMember::EndElement => {
                scopes.pop();
                continue;
            }
            LoweredMember::Repeat { .. } => {
                if let Some(scope) = scopes.last_mut() {
                    scope.1 = true;
                }
                continue;
            }
            LoweredMember::Binding(binding) if !instance => binding,
            LoweredMember::InstanceLayout(binding) => binding,
            _ => continue,
        };
        if !binding.initial || repeated || binding.value.op == "literal" {
            continue;
        }
        let name = loop {
            let candidate = format!("xrack-initial-value-{next}");
            next += 1;
            if names.insert(rust_name(&candidate)) {
                break candidate;
            }
        };
        let ty = binding.value.ty.clone();
        let initializer = std::mem::replace(
            &mut binding.value,
            ir::Expr::read(
                ir::PropertyRef {
                    owner: "root".into(),
                    name: name.clone(),
                },
                ty.clone(),
                binding.span,
            ),
        );
        captures.push(LoweredMember::Property(ir::Property {
            mode: ast::PropertyMode::Once,
            name,
            ty,
            visibility: "private".into(),
            init: initializer,
            alias: false,
            composed_body: false,
            span: binding.span,
        }));
    }
    members.splice(0..0, captures);
}

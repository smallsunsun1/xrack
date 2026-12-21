use super::*;

pub(super) fn register_placed_scopes<'a>(
    placed: &'a [crate::slots::PlacedComponent],
    definitions: &'a BTreeMap<&'a str, &'a ast::Component>,
    records: &BTreeMap<&'a str, &'a ast::RecordDef>,
    references: Option<SymbolReferences>,
) -> std::result::Result<BTreeMap<&'a str, Scope<'a>>, Vec<Diagnostic>> {
    let mut errors = Vec::new();
    let mut scopes = BTreeMap::new();
    let records = Rc::new(records.clone());
    for placed in placed {
        let c = &placed.component;
        let mut scope = Scope {
            records: records.clone(),
            definitions: Some(definitions),
            component_name: &c.name,
            global: c.global,
            placement_names: &placed.scopes,
            references: references.clone(),
            ..Scope::default()
        };
        for (&name, definition) in definitions {
            if !definition.global || name == c.name {
                continue;
            }
            let global = format!("__global_{name}");
            if let Err(error) = scope.register(
                definitions,
                &[],
                name,
                &global,
                Some("root"),
                definition.span,
                None,
            ) {
                errors.push(error);
            }
        }
        match scope.register(definitions, &c.members, &c.base, "root", None, c.span, None) {
            Ok(()) => {
                scopes.insert(c.name.as_str(), scope);
            }
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(scopes)
}

pub(super) fn specialize_filled_rows(
    components: &mut Vec<ast::Component>,
    records: &BTreeMap<&str, &ast::RecordDef>,
) -> std::result::Result<BTreeMap<String, Vec<Member>>, Vec<Diagnostic>> {
    use crate::row_slots;
    if !components
        .iter()
        .any(|component| row_slots::has_specializations(&component.base, &component.members))
    {
        return Ok(BTreeMap::new());
    }
    let originals = components.clone();
    let definitions: BTreeMap<_, _> = originals.iter().map(|c| (c.name.as_str(), c)).collect();
    let preview =
        crate::slots::place(originals.clone(), BTreeMap::new()).map_err(|error| vec![error])?;
    let preview_definitions = preview
        .iter()
        .map(|entry| (entry.component.name.as_str(), &entry.component))
        .collect();
    let mut scopes = register_placed_scopes(&preview, &preview_definitions, records, None)?;
    let callbacks = std::rc::Rc::new(resolve_callbacks(&scopes).map_err(|error| vec![error])?);
    let mut generated = Vec::new();
    let mut names: BTreeSet<_> = components.iter().map(|c| rust_name(&c.name)).collect();
    names.extend(records.keys().map(|name| rust_name(name)));
    for component in components.iter_mut() {
        if !row_slots::has_specializations(&component.base, &component.members) {
            continue;
        }
        let Some(mut scope) = scopes.remove(component.name.as_str()) else {
            return Err(vec![Diagnostic {
                span: component.span,
                message: format!("missing row template scope for {}", component.name),
            }]);
        };
        scope.callback_catalog = Some(callbacks.clone());
        specialize_row_members(
            &component.base,
            &mut component.members,
            &definitions,
            &scope,
            &mut names,
            &mut generated,
        )
        .map_err(|error| vec![error])?;
    }
    let mut row_content = BTreeMap::new();
    for (component, content) in generated {
        row_content.insert(component.name.clone(), content);
        components.push(component);
    }
    Ok(row_content)
}

fn specialize_row_members(
    parent: &str,
    members: &mut [Member],
    definitions: &BTreeMap<&str, &ast::Component>,
    scope: &Scope<'_>,
    names: &mut BTreeSet<String>,
    generated: &mut Vec<(ast::Component, Vec<Member>)>,
) -> Result<()> {
    for member in members {
        let Member::Element(element) = member else {
            continue;
        };
        if crate::row_slots::needs_specialization(parent, element) {
            let definition = definitions
                .get(element.ty.as_str())
                .ok_or_else(|| Diagnostic {
                    span: element.type_span,
                    message: format!("unknown component {}", element.ty),
                })?;
            let caller = scope
                .owners
                .values()
                .find_map(|owner| (owner.span == element.span).then_some(owner.placement?));
            let caller = caller
                .and_then(|placement| placement.caller.as_ref())
                .map(|(_, parent)| parent.as_str())
                .ok_or_else(|| Diagnostic {
                    span: element.span,
                    message: "missing scope for composed row".into(),
                })?;
            let repeat = element.repeat.clone().ok_or_else(|| Diagnostic {
                span: element.span,
                message: "missing row model for composed row".into(),
            })?;
            let row = expression(&repeat.model, scope, caller)?
                .ty
                .repeat_item()
                .ok_or_else(|| Diagnostic {
                    span: repeat.model.span,
                    message: "repeat expects an integer or a list model".into(),
                })?;
            let mut row_scope = scope.clone();
            row_scope.parameters.insert(repeat.item.clone(), row);
            if let Some(index) = repeat.index {
                row_scope.parameters.insert(index, Type::Int);
            }
            let value_type = |name: &str, span| {
                expression(
                    &ast::Expr {
                        kind: ExprKind::Reference(name.into()),
                        span,
                    },
                    &row_scope,
                    caller,
                )
                .map(|value| value.ty)
            };
            let callback = |name: &str, span| {
                let value = name.split_once('.').and_then(|(head, name)| {
                    let owner = scope.receiver(caller, head)?;
                    scope.callback_info(owner, name)
                });
                value
                    .map(|callback| callback.signature.clone())
                    .ok_or_else(|| Diagnostic {
                        span,
                        message: format!("unknown callback {name}"),
                    })
            };
            let symbol = (generated.len()..)
                .find_map(|index| {
                    let symbol = format!("Xrack-Filled-Row-{index}");
                    names.insert(rust_name(&symbol)).then_some(symbol)
                })
                .ok_or_else(|| Diagnostic {
                    span: element.span,
                    message: "cannot name composed row".into(),
                })?;
            generated.push(crate::row_slots::specialize(
                element,
                definition,
                symbol,
                value_type,
                callback,
                &|name| {
                    scope
                        .receiver(caller, name)
                        .is_some_and(|owner| !owner.starts_with("__global_"))
                },
            )?);
        } else {
            specialize_row_members(
                &element.ty,
                &mut element.members,
                definitions,
                scope,
                names,
                generated,
            )?;
        }
    }
    Ok(())
}

pub(super) fn inherit<'a>(
    component: &'a ast::Component,
    definitions: &BTreeMap<&str, &'a ast::Component>,
    expanded: &mut BTreeMap<&'a str, ast::Component>,
    active: &mut BTreeSet<&'a str>,
    references: Option<&SymbolReferences>,
) -> Result<ast::Component> {
    if component.base == "Object" && !definitions.contains_key("Object") {
        // Reuse the existing storage and owner layout. Object instances are
        // indexed for calls and bindings but have no slot in the scene.
        let mut object = component.clone();
        object.base = "Rectangle".into();
        object.nonvisual = true;
        return Ok(object);
    }
    if is_builtin(&component.base) {
        return Ok(component.clone());
    }
    if let Some(previous) = expanded.get(component.name.as_str()) {
        return Ok(previous.clone());
    }
    if !active.insert(&component.name) {
        return fail(
            component.span,
            format!(
                "cyclic component inheritance involving `{}`",
                component.name
            ),
        );
    }
    let base = definitions
        .get(component.base.as_str())
        .ok_or_else(|| Diagnostic {
            span: component.base_span,
            message: format!("unknown base element or component `{}`", component.base),
        })?;
    if base.global {
        return fail(component.base_span, "a component cannot inherit a global");
    }
    let base = inherit(base, definitions, expanded, active, references)?;
    let mut result = component.clone();
    result.nonvisual = base.nonvisual;
    result.base = base.base;
    result.base_span = base.base_span;
    result.members = base.members;
    let mut bindings = BTreeSet::new();
    let mut handlers = BTreeSet::new();
    for member in &component.members {
        match member {
            Member::Binding(binding) => {
                if !bindings.insert(&binding.name) {
                    return fail(
                        binding.span,
                        format!("duplicate binding `{}`", binding.name),
                    );
                }
                if let Some(property) = result.members.iter_mut().find_map(|member| match member {
                    Member::Property(property) if property.name == binding.name => Some(property),
                    _ => None,
                }) {
                    if binding.two_way
                        || property.mode == ast::PropertyMode::Formula
                        || property.two_way
                        || !matches!(property.visibility.as_str(), "in" | "in-out")
                    {
                        return fail(
                            binding.span,
                            format!("cannot override inherited property `{}`", binding.name),
                        );
                    }
                    if property.visibility == "in-out" && !binding.initial {
                        return fail(
                            binding.span,
                            format!(
                                "binding inherited in-out property `{}` would make it read-only; declare a separate `in` property for the supplied value",
                                binding.name
                            ),
                        );
                    }
                    if let Some(references) = references {
                        references.borrow_mut().push(SymbolReference {
                            usage: binding.span,
                            spelling: binding.name.clone(),
                            segment: 0,
                            declaration: property.span,
                            name: property.name.clone(),
                        });
                    }
                    property.value = Some(binding.value.clone());
                    property.mode = if binding.initial {
                        ast::PropertyMode::Once
                    } else {
                        ast::PropertyMode::Formula
                    };
                    continue;
                }
                result.members.retain(|member| !matches!(member, Member::Binding(existing) if existing.name == binding.name));
            }
            Member::Handler(handler)
                if handler.signal_source.is_none() && handlers.insert(&handler.name) =>
            {
                let inherited = result.members.iter().find_map(|m| match m {
                    Member::Callback(cb) if cb.name == handler.name => Some(cb),
                    _ => None,
                });
                if inherited.is_some_and(|cb| cb.method)
                    && !component
                        .members
                        .iter()
                        .any(|m| matches!(m, Member::Callback(cb) if cb.name == handler.name))
                {
                    return fail(
                        handler.span,
                        "an inherited function has a fixed implementation",
                    );
                }
                // Overrides replace callback bodies. Signal listeners accumulate,
                // including an independent listener on a same-named child event.
                if !inherited.is_some_and(|cb| cb.signal) {
                    result.members.retain(|member| {
                        !matches!(member, Member::Handler(existing)
                        if existing.signal_source.is_none() && existing.name == handler.name)
                    });
                }
            }
            Member::Animation(animation) => {
                result.members.retain(|member| !matches!(member, Member::Animation(existing) if existing.property == animation.property));
            }
            _ => {}
        }
        result.members.push(member.clone());
    }
    active.remove(component.name.as_str());
    expanded.insert(&component.name, result.clone());
    Ok(result)
}

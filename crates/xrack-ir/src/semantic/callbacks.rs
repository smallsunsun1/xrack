use super::*;

/// Observers use the same typing, capture and effect checks as private callbacks.
pub(super) fn declare_observers(component: &mut ast::Component) -> Result<()> {
    let mut declarations = Vec::new();
    for (index, member) in component.members.iter().enumerate() {
        let Member::Handler(handler) = member else {
            continue;
        };
        let (name, event, parameters) =
            if let Some(property) = handler.name.strip_prefix("@changed.") {
                let Some(decl) = component
                    .members
                    .iter()
                    .filter_map(as_property)
                    .find(|p| p.name == property)
                else {
                    return fail(
                        handler.span,
                        format!("unknown observed property {property}"),
                    );
                };
                let parameters = handler
                    .parameters
                    .iter()
                    .map(|name| ast::Parameter {
                        name: name.clone(),
                        ty: decl.ty.clone(),
                    })
                    .collect();
                (
                    format!("xr-watch-{property}"),
                    handler.name.clone(),
                    parameters,
                )
            } else if matches!(handler.name.as_str(), "mounted" | "unmounted" | "activated")
                && !control_event(&component.base, &handler.name)
                && !component
                    .members
                    .iter()
                    .any(|member| matches!(member, Member::Callback(cb) if cb.name == handler.name))
            {
                (
                    format!("xr-on-{}", handler.name),
                    handler.name.clone(),
                    Vec::new(),
                )
            } else {
                continue;
            };
        if component.global {
            return fail(
                handler.span,
                "lifecycle observers require a component instance",
            );
        }
        declarations.push((
            index,
            ast::Callback {
                name,
                parameters,
                private: true,
                method: false,
                observation: Some(event),
                span: handler.span,
                parameter_type_spans: Vec::new(),
                result_type_span: None,
                return_type: None,
                pure: false,
                alias: None,
                alias_span: None,
            },
        ));
    }
    for (index, declaration) in declarations {
        if let Member::Handler(handler) = &mut component.members[index] {
            handler.name = declaration.name.clone();
        }
        component.members.push(Member::Callback(declaration));
    }
    Ok(())
}

pub(super) fn resolve_callbacks(scopes: &BTreeMap<&str, Scope<'_>>) -> Result<CallbackCatalog> {
    let mut resolver = CallbackResolver {
        scopes,
        resolved: BTreeMap::new(),
        active: BTreeSet::new(),
    };
    for (&component, scope) in scopes {
        for (owner, element) in &scope.owners {
            if element.instance {
                continue;
            }
            for (&name, declaration) in &element.callbacks {
                resolver.resolve(component, owner, name, declaration.span)?;
            }
        }
    }
    Ok(resolver.resolved)
}

struct CallbackResolver<'a, 'b> {
    scopes: &'a BTreeMap<&'b str, Scope<'b>>,
    resolved: CallbackCatalog,
    active: BTreeSet<CallbackKey>,
}

impl CallbackResolver<'_, '_> {
    fn resolve(
        &mut self,
        component: &str,
        owner: &str,
        name: &str,
        span: Span,
    ) -> Result<ResolvedCallback> {
        let key = callback_key(component, owner, name);
        if let Some(resolved) = self.resolved.get(&key) {
            return Ok(resolved.clone());
        }
        if !self.active.insert(key.clone()) {
            return fail(
                span,
                format!("cyclic callback alias involving `{owner}.{name}`"),
            );
        }
        let scope = &self.scopes[component];
        let element = &scope.owners[owner];
        let callback = if let Some(declaration) = element.callbacks.get(name) {
            let mut signature = (*declaration).clone();
            let target = if let Some(reference) = &declaration.alias {
                let (target, target_name) = scope.member_owner(
                    owner,
                    reference,
                    "callback",
                    declaration.span,
                    |scope, name| scope.callbacks.contains_key(name),
                )?;
                if target.starts_with("__global_") {
                    return fail(
                        declaration.span,
                        "global callbacks can be called but cannot be aliased",
                    );
                }
                for start in [owner, target] {
                    let mut current = Some(start);
                    while let Some(key) = current {
                        let element = &scope.owners[key];
                        if element.repeated {
                            return fail(
                                declaration.span,
                                "callback aliases require statically addressed endpoints",
                            );
                        }
                        current = element.parent.as_deref();
                    }
                }
                let receiver = &scope.owners[target];
                if receiver.instance && !receiver.callbacks.contains_key(target_name) {
                    return fail(declaration.span, format!("unknown callback `{reference}`"));
                }
                if let Some(endpoint) = receiver.callbacks.get(target_name)
                    && let Some(span) = declaration.alias_span
                {
                    scope.member_reference(span, reference, target, endpoint.span, target_name);
                }
                let (target_component, target_owner) = if receiver.instance {
                    (receiver.kind.as_str(), "root")
                } else {
                    (component, target)
                };
                let resolved = self.resolve(
                    target_component,
                    target_owner,
                    target_name,
                    declaration.span,
                )?;
                if resolved.signature.method {
                    return fail(declaration.span, "only callbacks can be forwarded with <->");
                }
                if resolved.signature.private {
                    return fail(declaration.span, "a private function cannot be aliased");
                }
                if declaration.pure && !resolved.signature.pure {
                    return fail(
                        declaration.span,
                        "a pure alias requires a pure callback target",
                    );
                }
                signature.parameters = resolved.signature.parameters;
                signature.return_type = resolved.signature.return_type;
                signature.pure = resolved.signature.pure;
                Some(ir::CallbackRef {
                    owner: target.into(),
                    name: target_name.into(),
                })
            } else {
                None
            };
            ResolvedCallback {
                signature,
                target,
                builtin: false,
            }
        } else if let Some(event) =
            ItemKind::from_name(&element.kind).and_then(|kind| kind.declaration().event(name))
        {
            if supports_linked_action(&element.kind)
                && named_binding(element.members, "action").is_some()
            {
                return fail(span, "alias the linked Action callback");
            }
            let combo = if matches!(
                event.parameters,
                xrack_syntax::item_schema::EventParameters::ChoiceValue
            ) {
                record_combo(element.members, scope, owner)?
            } else {
                None
            };
            let types = if matches!(
                event.parameters,
                xrack_syntax::item_schema::EventParameters::SceneDelegate
            ) {
                let delegate =
                    scene_repeater_delegate(element.members).ok_or_else(|| Diagnostic {
                        span,
                        message: "invalid Repeater3D delegate".into(),
                    })?;
                builtins::scene_repeater_event_types(delegate).to_vec()
            } else {
                event_parameters(
                    &element.kind,
                    name,
                    combo.as_ref().map(|combo| &combo.value_type),
                    span,
                )?
                .to_vec()
            };
            ResolvedCallback {
                signature: ast::Callback {
                    method: false,
                    observation: None,
                    private: false,
                    name: name.into(),
                    parameters: types
                        .into_iter()
                        .map(|ty| ast::Parameter {
                            name: String::new(),
                            ty,
                        })
                        .collect(),
                    span,
                    return_type: event_return_type(&element.kind, name),
                    pure: false,
                    alias: None,
                    alias_span: None,
                    parameter_type_spans: vec![],
                    result_type_span: None,
                },
                target: None,
                builtin: true,
            }
        } else {
            return fail(span, format!("unknown callback `{owner}.{name}`"));
        };
        self.active.remove(&key);
        self.resolved.insert(key, callback.clone());
        Ok(callback)
    }
}

pub(super) fn as_property(member: &Member) -> Option<&ast::Property> {
    match member {
        Member::Property(p) => Some(p),
        _ => None,
    }
}

pub fn control_alias_type(kind: &str, name: &str) -> Option<Type> {
    let kind = delegate_base(kind).unwrap_or(kind);
    Some(match (kind, name) {
        (kind, "text") if text_input(kind) => Type::String,
        ("Switch" | "CheckBox", "checked") => Type::Bool,
        _ => return numeric_control_property(kind, name),
    })
}

fn alias_initializer(p: &ast::Property, scope: &Scope<'_>, owner: &str) -> Result<ir::Expr> {
    let Some(ast::Expr {
        kind: ExprKind::Reference(reference),
        span,
    }) = &p.value
    else {
        return fail(p.span, "property alias requires a property reference");
    };
    let (target, name) =
        scope.member_owner(owner, reference, "property", *span, |scope, name| {
            scope.properties.contains_key(name)
        })?;
    if target.starts_with("__global_") {
        return fail(
            *span,
            "use a binding or an assignment to access a global property",
        );
    }
    for start in [owner, target] {
        let mut current = Some(start);
        while let Some(key) = current {
            let element = &scope.owners[key];
            if element.repeated {
                return fail(
                    *span,
                    "property aliases require statically addressed endpoints",
                );
            }
            current = element.parent.as_deref();
        }
    }
    let element = &scope.owners[target];
    let tristate = element.kind == "CheckBox" && element.members.iter().any(|member| {
        matches!(member, Member::Binding(binding) if matches!(binding.name.as_str(), "check-state" | "tristate"))
    });
    let value = if let Some(ty) =
        control_alias_type(&element.kind, name).filter(|_| !element.instance && !tristate)
    {
        if named_binding(element.members, name).is_some_and(|b| !b.two_way && !b.initial) {
            return fail(*span, format!("property `{reference}` is read-only"));
        }
        ir::Expr {
            op: "control_read".into(),
            owner: Some(target.into()),
            value: name.into(),
            ty,
            args: vec![],
            span: *span,
        }
    } else {
        let (target, ty) = scope.property(owner, reference, true, *span)?;
        ir::Expr::read(target, ty, *span)
    };
    if value.ty != p.ty {
        return fail(
            *span,
            format!(
                "property alias type mismatch: expected {}, found {}",
                p.ty.name(),
                value.ty.name()
            ),
        );
    }
    Ok(value)
}

pub(super) fn property(p: &ast::Property, scope: &Scope<'_>, owner: &str) -> Result<ir::Property> {
    if p.visibility == "in-out" && p.mode == ast::PropertyMode::Formula {
        return fail(
            p.span,
            format!(
                "in-out property `{}` has a read-only formula; use `out ... <- expression` for a formula or `in-out ... : expression` for writable storage",
                p.name
            ),
        );
    }
    let caller = scope.for_caller(owner, &p.name);
    let scope = caller.as_ref().unwrap_or(scope);
    let init = match &p.value {
        _ if p.two_way => alias_initializer(p, scope, owner)?,
        Some(e) => expression_as(e, scope, owner, p.ty.clone())?,
        None => default(p.ty.clone(), p.span),
    };
    Ok(ir::Property {
        mode: p.mode,
        name: p.name.clone(),
        ty: p.ty.clone(),
        visibility: p.visibility.clone(),
        init,
        alias: p.two_way,
        composed_body: scope.caller_lexical_scope(owner) != 0,
        span: p.span,
    })
}

pub(super) fn lower_callable(
    info: &ResolvedCallback,
    handler: Option<&ast::Handler>,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<ir::Callback> {
    let definition = &info.signature;
    if let Some(handler) = handler
        && handler.parameters.len() != definition.parameters.len()
    {
        return fail(
            handler.span,
            format!(
                "callback `{}` expects {} parameters",
                definition.name,
                definition.parameters.len()
            ),
        );
    }
    let span = handler.map_or(definition.span, |handler| handler.span);
    let mut names = BTreeSet::new();
    let parameters = definition
        .parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let name = handler.map_or(parameter.name.as_str(), |handler| {
                handler.parameters[index].as_str()
            });
            let name = if name.is_empty() {
                format!("__xr_arg_{index}")
            } else {
                check_name(name, span)?;
                if !names.insert(rust_name(name)) {
                    return fail(span, format!("duplicate handler parameter `{name}`"));
                }
                name.into()
            };
            Ok(ast::Parameter {
                name,
                ty: parameter.ty.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut callback = ir::Callback {
        method: definition.method,
        observation: definition.observation.clone(),
        private: definition.private,
        name: definition.name.clone(),
        parameters,
        span: definition.span,
        pure: definition.pure,
        body: vec![],
        result: definition.return_type.clone().map(|ty| {
            if info.builtin
                && matches!(
                    definition.name.as_str(),
                    "close-requested" | "leave-requested"
                )
            {
                ir::Expr::literal(Type::Bool, "true", span)
            } else {
                default(ty, span)
            }
        }),
        alias: info.target.clone(),
        has_handler: handler.is_some(),
        composed_body: false,
    };
    if let Some(handler) = handler {
        if !info.builtin {
            scope.reference(
                handler.span,
                &handler.name,
                0,
                definition.span,
                &definition.name,
            );
        }
        let mut handler_scope = scope
            .for_caller(owner, &handler.name)
            .unwrap_or_else(|| scope.clone());
        callback.composed_body = handler_scope.caller_lexical_scope(owner) != 0;
        handler_scope.effects_allowed = !callback.pure;
        handler_scope.record_handler_parameters(handler);
        handler_scope.parameters.extend(
            callback
                .parameters
                .iter()
                .map(|parameter| (parameter.name.clone(), parameter.ty.clone())),
        );
        handler_scope.return_type = definition.return_type.clone();
        callback.body = statement_block(&handler.statements, &mut handler_scope, owner)?;
        callback.result = match (definition.return_type.clone(), &handler.result) {
            (Some(ty), Some(value)) => Some(expression_as(value, &handler_scope, owner, ty)?),
            (Some(ty), None) if statements::always_returns(&handler.statements) => {
                Some(default(ty, span))
            }
            (Some(ty), None) => return fail(span, format!("callback must return {}", ty.name())),
            (None, Some(value)) => {
                callback
                    .body
                    .push(discarded_call(value, &handler_scope, owner)?);
                None
            }
            (None, None) => None,
        };
    }
    Ok(callback)
}

pub(super) fn lower_local_callbacks<'a>(
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
    lowered: &mut Vec<LoweredMember<'a>>,
) -> Result<()> {
    for info in scope.local_callbacks(owner) {
        let mut handlers = members.iter().filter_map(|member| match member {
            Member::Handler(handler) if handler.name == info.signature.name => Some(handler),
            _ => None,
        });
        let handler = handlers.next();
        if let Some(duplicate) = handlers.next() {
            return fail(
                duplicate.span,
                format!("duplicate handler `{}`", duplicate.name),
            );
        }
        lowered.push(LoweredMember::Callback(lower_callable(
            info, handler, scope, owner,
        )?));
    }
    Ok(())
}

pub(super) fn event_relay(info: &ResolvedCallback, owner: &str) -> Result<ir::Callback> {
    let mut callback = lower_callable(info, None, &Scope::default(), owner)?;
    let args = callback
        .parameters
        .iter()
        .map(|p| ir::Expr {
            op: "param".into(),
            value: p.name.clone(),
            ty: p.ty.clone(),
            owner: None,
            args: vec![],
            span: callback.span,
        })
        .collect::<Vec<_>>();
    if let Some(result) = &mut callback.result {
        *result = ir::Expr {
            op: "call".into(),
            value: callback.name.clone(),
            ty: result.ty.clone(),
            owner: Some(owner.into()),
            args,
            span: callback.span,
        };
    } else {
        callback.body.push(ir::Statement::Invoke(ir::CallbackCall {
            owner: owner.into(),
            name: callback.name.clone(),
            args,
            span: callback.span,
        }));
    }
    Ok(callback)
}

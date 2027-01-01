use super::*;
use xrack_syntax::{item_schema::Capability, item_schema::methods::methods_for};

impl<'a> Scope<'a> {
    pub(super) fn dynamic_call(&self, call: &ast::Call, current: &str) -> Result<Option<ir::Expr>> {
        let Some((receiver, method)) = call.callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(owner) = self.receiver(current, receiver) else {
            return Ok(None);
        };
        let target = &self.owners[owner];
        if target.callbacks.contains_key(method)
            || !methods_for(
                &target.kind,
                &[
                    Capability::Dynamic,
                    Capability::SceneRepeater,
                    Capability::SceneLoader,
                ],
            )
            .iter()
            .any(|candidate| candidate.name == method)
        {
            return Ok(None);
        }
        self.require_static_viewport(owner, call.span)?;
        let read = matches!(
            method,
            "get" | "is-mounted" | "status" | "object-at" | "item"
        );
        if !read && !self.effects_allowed {
            return fail(
                call.span,
                "dynamic component mutations require an effectful callback",
            );
        }
        let Some(definitions) = self.definitions else {
            return fail(call.span, "dynamic component definitions are unavailable");
        };
        let span = call.span;
        let descriptor;
        let mut values = Vec::new();
        let ty;
        let delegate = (target.kind == "Repeater3D")
            .then(|| scene_repeater_delegate(target.members))
            .flatten();
        let loader = target.kind == "Loader3D";
        let candidates = || {
            target.members.iter().filter_map(|member| match member {
                Member::Element(candidate) => Some(candidate.ty.as_str()),
                _ => None,
            })
        };
        if method == "item" {
            let component = match call.arguments.as_slice() {
                [] => {
                    let mut types = candidates();
                    let Some(component) = types.next() else {
                        return fail(
                            span,
                            "Loader3D item requires a declared component candidate",
                        );
                    };
                    if types.any(|other| other != component) {
                        return fail(
                            span,
                            "Loader3D item requires a component type when candidate types differ",
                        );
                    }
                    component
                }
                [component] => {
                    let component = dynamic_member_name(component)?;
                    candidates()
                        .find(|&candidate| candidate == component)
                        .ok_or_else(|| {
                            Diagnostic::new(
                                span,
                                format!("Loader3D does not declare a `{component}` candidate"),
                            )
                        })?
                }
                _ => return fail(span, "Loader3D item takes at most one component type name"),
            };
            descriptor = vec![method, component];
            ty = Type::Record(crate::dynamic::handle_type(component).into());
        } else if method == "object-at" {
            let Some(delegate) = delegate else {
                return fail(span, "invalid Repeater3D delegate");
            };
            let [index] = call.arguments.as_slice() else {
                return fail(span, "object-at expects one zero-based index");
            };
            values.push(expression_as(index, self, current, Type::Int)?);
            descriptor = vec![method, delegate];
            ty = Type::Record(crate::dynamic::handle_type(delegate).into());
        } else if method == "mount-url" {
            let [source] = call.arguments.as_slice() else {
                return fail(span, "mount-url expects a source URL");
            };
            values.push(expression_as(source, self, current, Type::String)?);
            descriptor = vec!["mount-url", "ExternalComponent"];
            ty = Type::Record("ExternalComponentHandle".into());
        } else if matches!(method, "mount" | "mount-async") {
            let [initial] = call.arguments.as_slice() else {
                return fail(span, "mount expects a component initializer");
            };
            let ExprKind::Record { name, fields, base } = &initial.kind else {
                return fail(initial.span, "mount expects a component initializer");
            };
            if let Some(base) = base {
                return fail(
                    base.span,
                    "component initializers do not support a record base",
                );
            }
            let Some(&component) = definitions.get(name.as_str()) else {
                return fail(initial.span, format!("unknown component `{name}`"));
            };
            if component.global
                || contains_element(
                    &component.base,
                    &component.members,
                    definitions,
                    &mut BTreeSet::new(),
                    |kind| is_window(kind) || kind == "SecondaryWindow",
                )
            {
                return fail(initial.span, "mount requires an embeddable component");
            }
            let mut fields_seen = BTreeSet::new();
            let mut names = vec![method, name.as_str()];
            for field in fields {
                let Some(prop) = component
                    .members
                    .iter()
                    .filter_map(as_property)
                    .find(|prop| {
                        prop.name == field.name
                            && matches!(prop.visibility.as_str(), "in" | "in-out")
                    })
                else {
                    return fail(
                        field.span,
                        format!("unknown component input `{}`", field.name),
                    );
                };
                if !fields_seen.insert(field.name.as_str()) {
                    return fail(
                        field.span,
                        format!("duplicate component input `{}`", field.name),
                    );
                }
                names.push(field.name.as_str());
                values.push(expression_as(&field.value, self, current, prop.ty.clone())?);
            }
            descriptor = names;
            ty = Type::Record(crate::dynamic::handle_type(name).into());
        } else {
            let Some((handle, rest)) = call.arguments.split_first() else {
                return fail(span, format!("{method} expects an instance handle"));
            };
            let handle = expression(handle, self, current)?;
            let Type::Record(handle_type) = &handle.ty else {
                return fail(handle.span, "expected a component handle");
            };
            let component = handle_type
                .strip_suffix("Handle")
                .and_then(|name| definitions.get(name))
                .copied();
            if component.is_none() && handle_type.as_ref() != "ExternalComponentHandle" {
                return fail(handle.span, "expected a component handle");
            }
            if let Some(delegate) = delegate
                && component.is_none_or(|component| component.name != delegate)
            {
                return fail(
                    handle.span,
                    format!("expected a {}Handle for this Repeater3D", delegate),
                );
            }
            if loader
                && component.is_none_or(|component| {
                    !candidates().any(|candidate| candidate == component.name)
                })
            {
                return fail(
                    handle.span,
                    "handle type is not a declared candidate of this Loader3D",
                );
            }
            values.push(handle);
            let mut names = vec![
                method,
                component.map_or("ExternalComponent", |c| c.name.as_str()),
            ];
            ty = match (method, rest) {
                ("remove" | "is-mounted", []) => Type::Bool,
                ("status", []) => Type::String,
                ("move", [index]) => {
                    values.push(expression_as(index, self, current, Type::Int)?);
                    Type::Bool
                }
                ("get" | "set", [member, value]) => {
                    let Some(component) = component else {
                        return fail(
                            span,
                            "external component properties are not statically typed",
                        );
                    };
                    let member = dynamic_member_name(member)?;
                    let Some(prop) =
                        component
                            .members
                            .iter()
                            .filter_map(as_property)
                            .find(|prop| {
                                prop.name == member
                                    && if method == "set" {
                                        matches!(prop.visibility.as_str(), "in" | "in-out")
                                    } else {
                                        prop.visibility != "private"
                                    }
                            })
                    else {
                        return fail(span, format!("unavailable component property `{member}`"));
                    };
                    names.push(prop.name.as_str());
                    values.push(expression_as(value, self, current, prop.ty.clone())?);
                    if method == "get" {
                        prop.ty.clone()
                    } else {
                        Type::Bool
                    }
                }
                ("call", [member, args @ ..]) => {
                    let Some(component) = component else {
                        return fail(
                            span,
                            "external component callbacks are not statically typed",
                        );
                    };
                    let member = dynamic_member_name(member)?;
                    let Some(callback) = component.members.iter().find_map(|item| match item {
                        Member::Callback(callback) if callback.name == member => Some(callback),
                        _ => None,
                    }) else {
                        return fail(span, format!("unknown component callback `{member}`"));
                    };
                    names.push(callback.name.as_str());
                    let args = if let Some(result) = &callback.return_type {
                        let Some((fallback, args)) = args.split_first() else {
                            return fail(span, "a callback with a return type requires a fallback");
                        };
                        names[0] = "call-value";
                        values.push(expression_as(fallback, self, current, result.clone())?);
                        args
                    } else {
                        args
                    };
                    if callback.alias.is_some() || args.len() != callback.parameters.len() {
                        return fail(span, "call expects the declared callback parameters");
                    }
                    for (arg, parameter) in args.iter().zip(&callback.parameters) {
                        values.push(expression_as(arg, self, current, parameter.ty.clone())?);
                    }
                    callback.return_type.clone().unwrap_or(Type::Bool)
                }
                _ => return fail(span, format!("invalid arguments to {method}")),
            };
            descriptor = names;
        }
        if loader {
            let (selected, ty) = self.property(owner, "self.__loader_selected", false, span)?;
            values.push(ir::Expr::read(selected, ty, span));
        }
        let value = descriptor.join(":");
        Ok(Some(ir::Expr {
            value,
            owner: Some(owner.into()),
            ..ir::Expr::operation(
                if read {
                    "dynamic_read"
                } else {
                    "dynamic_action"
                },
                ty,
                values,
                span,
            )
        }))
    }

    pub(super) fn model_edit(
        &self,
        call: &ast::Call,
        current: &str,
        function: &builtins::Function,
        edit: builtins::ModelEditKind,
    ) -> Result<ir::Statement> {
        if call.arguments.len() != function.parameters.len() {
            return fail(
                call.span,
                format!(
                    "{} expects {} arguments, found {}",
                    call.callee,
                    function.parameters.len(),
                    call.arguments.len(),
                ),
            );
        }
        let Some((source, values)) = call.arguments.split_first() else {
            return fail(call.span, "model edit requires a writable model property");
        };
        let ExprKind::Reference(reference) = &source.kind else {
            return fail(source.span, "model edit requires a writable model property");
        };
        let model = if self
            .let_locals
            .get(reference)
            .is_some_and(|name| self.mutable_locals.contains(name))
        {
            expression(source, self, current)?
        } else {
            if !self.effects_allowed {
                return fail(
                    call.span,
                    format!("{} is not allowed in a pure callback", call.callee),
                );
            }
            if self.parameters.contains_key(reference.as_str()) {
                return fail(
                    source.span,
                    "model edit requires a writable model property or a mutable local",
                );
            }
            let (target, ty) = self.property(current, reference, true, source.span)?;
            ir::Expr::read(target, ty, source.span)
        };
        let ty = model.ty.clone();
        let Some(row) = ty.list_item().filter(|_| ty != Type::TouchPoints) else {
            return fail(
                source.span,
                "model edit requires an int, string, or record list",
            );
        };
        use builtins::ModelEditKind::*;
        let types = match edit {
            Append => vec![row],
            Insert | Set => vec![Type::Int, row],
            Remove => vec![Type::Int],
            Move => vec![Type::Int, Type::Int],
            Clear => Vec::new(),
        };
        let arguments = values
            .iter()
            .zip(types)
            .map(|(expr, ty)| expression_as(expr, self, current, ty))
            .collect::<Result<_>>()?;
        Ok(ir::Statement::ModelEdit {
            method: edit.name().into(),
            model,
            arguments,
            span: call.span,
        })
    }
}

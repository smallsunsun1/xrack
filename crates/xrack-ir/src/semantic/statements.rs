use super::*;

pub(super) fn discarded_call(
    expr: &ast::Expr,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<ir::Statement> {
    match &expr.kind {
        ExprKind::Call(call) => scope.effect_call(call, owner),
        _ => fail(expr.span, "this handler does not declare a return type"),
    }
}

pub(super) fn statement_block(
    statements: &[ast::Statement],
    scope: &mut Scope<'_>,
    owner: &str,
) -> Result<Vec<ir::Statement>> {
    let mut declared = BTreeSet::new();
    statements
        .iter()
        .map(|statement| {
            let s = match statement {
                ast::Statement::Let {
                    local,
                    ty,
                    type_span,
                    value,
                    span,
                    name_span,
                } => {
                    if !declared.insert(local) {
                        return fail(*name_span, format!("duplicate local binding {local}"));
                    }
                    let value = if let Some(ty) = ty {
                        let annotation = type_span.unwrap_or(*name_span);
                        scope.checked_type(ty, annotation)?;
                        scope.record_type_reference(ty, annotation);
                        expression_as(value, scope, owner, ty.clone())?
                    } else {
                        expression(value, scope, owner)?
                    };
                    let name = format!(
                        "local_{}_{}_{}_{local}",
                        span.source, span.line, span.column
                    );
                    scope.parameters.insert(local.clone(), value.ty.clone());
                    scope.parameter_sites.insert(local.clone(), *name_span);
                    scope.let_locals.insert(local.clone(), name.clone());
                    scope.loop_locals.remove(local);
                    scope.enum_locals.remove(local);
                    return Ok(ir::Statement::Let {
                        local: name,
                        source_name: local.clone(),
                        value,
                        span: *span,
                    });
                }
                ast::Statement::If {
                    condition,
                    then_body,
                    else_body,
                    span,
                } => {
                    return Ok(ir::Statement::If {
                        condition: expression_as(condition, scope, owner, Type::Bool)?,
                        then_body: statement_block(then_body, &mut scope.clone(), owner)?,
                        else_body: statement_block(else_body, &mut scope.clone(), owner)?,
                        span: *span,
                    });
                }
                ast::Statement::For {
                    iteration,
                    body,
                    span,
                } => {
                    let model = expression(&iteration.model, scope, owner)?;
                    let item_type = model.ty.repeat_item().ok_or_else(|| Diagnostic {
                        span: model.span,
                        message: "for requires a model or an integer count".into(),
                    })?;
                    if iteration.index.as_ref() == Some(&iteration.item) {
                        return fail(
                            iteration.index_span,
                            "loop item and index must have different names",
                        );
                    }
                    let mut body_scope = scope.clone();
                    let mut declare = |name: &str, ty, span| {
                        body_scope.parameters.insert(name.into(), ty);
                        body_scope.parameter_sites.insert(name.into(), span);
                        body_scope.loop_locals.insert(name.into());
                        body_scope.let_locals.remove(name);
                        body_scope.slot_aliases.remove(name);
                        body_scope.enum_locals.remove(name);
                    };
                    declare(&iteration.item, item_type, iteration.item_span);
                    if let Some(index) = &iteration.index {
                        declare(index, Type::Int, iteration.index_span);
                    }
                    return Ok(ir::Statement::For {
                        model,
                        item: iteration.item.clone(),
                        index: iteration.index.clone(),
                        body: statement_block(body, &mut body_scope, owner)?,
                        span: *span,
                    });
                }
                ast::Statement::Call(call) => {
                    return scope.effect_call(call, owner);
                }
                ast::Statement::Assignment(assignment) => assignment,
            };
            if !scope.effects_allowed {
                return fail(s.span, "assignment is not allowed in a pure callback");
            }
            let receiver = s
                .target
                .split_once('.')
                .map_or(s.target.as_str(), |(name, _)| name);
            if scope.enum_locals.contains_key(receiver) {
                return fail(s.span, "match bindings cannot be assigned");
            }
            if scope.let_locals.contains_key(receiver) {
                return fail(s.span, "local bindings cannot be assigned");
            }
            if !s.target.contains('.') && scope.parameters.contains_key(&s.target) {
                if scope.loop_locals.contains(&s.target) {
                    return fail(s.span, "loop bindings cannot be assigned");
                }
                return fail(s.span, "callback parameters cannot be assigned");
            }
            let (target, ty) = scope.property(owner, &s.target, true, s.span)?;
            let mut value = if s.op == "=" {
                expression_as(&s.value, scope, owner, ty.clone())?
            } else {
                expression(&s.value, scope, owner)?
            };
            if s.op != "=" {
                let left = ir::Expr::read(target.clone(), ty.clone(), s.span);
                value = binary(&s.op[..1], left, value, s.span)?;
            }
            Ok(ir::Statement::Assignment(ir::Assignment {
                target,
                value: coerce(value, ty)?,
                span: s.span,
            }))
        })
        .collect()
}

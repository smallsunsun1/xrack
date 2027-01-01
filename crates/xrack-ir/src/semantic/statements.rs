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

pub(super) fn always_returns(body: &[ast::Statement]) -> bool {
    body.iter().any(|statement| match statement {
        ast::Statement::Jump {
            jump: ast::Jump::Return,
            ..
        } => true,
        ast::Statement::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|(_, body)| always_returns(body))
        }
        ast::Statement::If {
            then_body,
            else_body,
            ..
        } => always_returns(then_body) && always_returns(else_body),
        _ => false,
    })
}

// Evaluate the scrutinee once. Lower each arm to the existing lazy enum
// projection and lexical block so return, break and continue work as in an if branch.
fn match_statements(
    selector: &ast::Expr,
    arms: &[(ast::EnumPattern, Vec<ast::Statement>)],
    span: Span,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<ir::Statement> {
    let value = expression(selector, scope, owner)?;
    let definition = enum_definition(scope, &value)?;
    let local = format!("match_{}_{}_{}", span.source, span.line, span.column);
    let read = ir::Expr {
        value: local.clone(),
        ..ir::Expr::operation("local_read", value.ty.clone(), vec![], span)
    };
    let mut branches = BTreeMap::new();
    for (pattern, body) in arms {
        let (ordinal, variant) = enum_variant(scope, definition, &pattern.variant)?;
        let project = |ty: Type, selected: ir::Expr| {
            let mut operands = vec![read.clone()];
            for i in 0..definition.variants.len() {
                let output = if i == ordinal {
                    selected.clone()
                } else {
                    default(ty.clone(), span)
                };
                operands.push(enum_case(enum_case_name(span, i), output));
            }
            ir::Expr::operation("enum_match", ty, operands, span)
        };
        let mut nested = scope.clone();
        for (index, field, binding) in enum_pattern_fields(scope, variant, pattern)? {
            if binding.binding != "_" {
                let param = enum_parameter(
                    &enum_case_name(span, ordinal),
                    index,
                    field.ty.clone(),
                    binding.binding_span,
                );
                bind_enum_local(&mut nested, binding, project(field.ty.clone(), param));
            }
        }
        let condition = project(Type::Bool, ir::Expr::literal(Type::Bool, "true", span));
        let body = statement_block(body, &mut nested, owner)?;
        if branches.insert(ordinal, (condition, body)).is_some() {
            return fail(pattern.variant.span, "duplicate match arm");
        }
    }
    if branches.len() != definition.variants.len() {
        return fail(span, "non-exhaustive statement match");
    }
    let mut tail = Vec::new();
    for (_, (condition, body)) in branches.into_iter().rev() {
        tail = vec![ir::Statement::If {
            condition,
            then_body: body,
            else_body: tail,
            span,
        }];
    }
    let mut block = vec![ir::Statement::Let {
        mutable: false,
        local,
        source_name: String::new(),
        value,
        span,
    }];
    block.extend(tail);
    Ok(ir::Statement::If {
        condition: ir::Expr::literal(Type::Bool, "true", span),
        then_body: block,
        else_body: vec![],
        span,
    })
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
                ast::Statement::Match {
                    selector,
                    arms,
                    span,
                } => {
                    return match_statements(selector, arms, *span, scope, owner);
                }
                ast::Statement::Jump { jump, value, span } => {
                    let value = match (jump, value, &scope.return_type) {
                        (ast::Jump::Return, Some(value), Some(ty)) => {
                            Some(expression_as(value, scope, owner, ty.clone())?)
                        }
                        (ast::Jump::Return, None, Some(ty)) => {
                            return fail(*span, format!("return requires a {} value", ty.name()));
                        }
                        (ast::Jump::Return, Some(_), None) => {
                            return fail(*span, "cannot return a value from a void handler");
                        }
                        (ast::Jump::Return, None, None) => None,
                        _ if !scope.in_loop => {
                            return fail(*span, "break and continue require an enclosing for loop");
                        }
                        _ => None,
                    };
                    return Ok(ir::Statement::Jump {
                        jump: *jump,
                        value,
                        span: *span,
                    });
                }
                ast::Statement::Let {
                    mutable,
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
                    if *mutable {
                        scope.mutable_locals.insert(name.clone());
                    }
                    scope.loop_locals.remove(local);
                    scope.enum_locals.remove(local);
                    return Ok(ir::Statement::Let {
                        mutable: *mutable,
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
                    let item_type = model.ty.repeat_item().ok_or_else(|| {
                        Diagnostic::new(
                            model.span,
                            "for requires a model or an integer count".into(),
                        )
                    })?;
                    if iteration.index.as_ref() == Some(&iteration.item) {
                        return fail(
                            iteration.index_span,
                            "loop item and index must have different names",
                        );
                    }
                    let mut body_scope = scope.clone();
                    body_scope.in_loop = true;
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
            if let Some(local) = scope.let_locals.get(&s.target)
                && scope.mutable_locals.contains(local)
            {
                let ty = scope.parameters[&s.target].clone();
                let reference = ast::Expr {
                    kind: ExprKind::Reference(s.target.clone()),
                    span: s.span,
                };
                let left = expression(&reference, scope, owner)?;
                let value = if s.op == "=" {
                    expression_as(&s.value, scope, owner, ty)?
                } else {
                    let right = expression(&s.value, scope, owner)?;
                    coerce(binary(&s.op[..1], left, right, s.span)?, ty)?
                };
                return Ok(ir::Statement::StoreLocal {
                    target_local: local.clone(),
                    value,
                    span: s.span,
                });
            }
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

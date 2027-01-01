use super::*;

pub(super) fn physics_call(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
    kind: builtins::PhysicsFunction,
) -> Result<ir::Expr> {
    if kind.writes() && !scope.effects_allowed {
        return fail(
            call.span,
            format!("{} requires an impure callback", call.callee),
        );
    }
    let mut args = builtin_arguments(call, scope, owner, function)?;
    if let Some(offset) = kind.query_filter_offset() {
        let defaults = [
            (Type::Int, "4294967295"),
            (Type::Int, "0"),
            (Type::Bool, "false"),
        ];
        let supplied = args.len() - offset;
        args.extend(
            defaults
                .into_iter()
                .skip(supplied)
                .map(|(ty, value)| ir::Expr::literal(ty, value, call.span)),
        );
    }
    if kind.uses_shape_list() {
        let shapes = &args[3];
        validate_collision_shapes(&shapes.ty, shapes.span, scope)?;
    }
    if kind == builtins::PhysicsFunction::SightExposure {
        validate_scene_records(
            &args[5],
            scope,
            "Physics3D.sight-exposure samples",
            builtins::SIGHT_SAMPLE3D_FIELDS,
            &[],
        )?;
    }
    if kind == builtins::PhysicsFunction::ApplyBuoyancy {
        validate_scene_records(
            &args[7],
            scope,
            "Physics3D.apply-buoyancy samples",
            builtins::BUOYANCY_SAMPLE3D_FIELDS,
            &[],
        )?;
    }
    if kind == builtins::PhysicsFunction::SetForceFields {
        validate_scene_records(
            &args[1],
            scope,
            "Physics3D.set-force-fields fields",
            builtins::PHYSICS_FORCE_FIELD3D_FIELDS,
            &[],
        )?;
    }
    if kind == builtins::PhysicsFunction::DriveBodies {
        validate_scene_records(
            &args[1],
            scope,
            "Physics3D.drive-bodies targets",
            builtins::PHYSICS_BODY_DRIVE3D_FIELDS,
            &[],
        )?;
    }
    if kind == builtins::PhysicsFunction::RestoreMotion {
        validate_scene_records(
            &args[1],
            scope,
            "Physics3D.restore-motion bodies",
            builtins::PHYSICS_BODY_MOTION3D_FIELDS,
            &[],
        )?;
    }
    if kind.syncs_body_declarations() {
        let bodies = &args[1];
        validate_scene_records(
            bodies,
            scope,
            "3D body declarations",
            builtins::SCENE_PHYSICS_BODY_FIELDS,
            builtins::SCENE_PHYSICS_BODY_OPTIONAL_FIELDS,
        )?;
        let Type::RecordList(record) = &bodies.ty else {
            return fail(bodies.span, "3D body declarations require a record list");
        };
        let Some(shapes) = record_field_type(&scope.records, record, "shapes") else {
            return fail(bodies.span, "3D body declarations require a shapes field");
        };
        validate_collision_shapes(&shapes, bodies.span, scope)?;
    }
    if kind.syncs_joint_declarations() {
        validate_scene_records(
            &args[2],
            scope,
            "3D joint declarations",
            builtins::SCENE_PHYSICS_JOINT_FIELDS,
            builtins::SCENE_PHYSICS_JOINT_OPTIONAL_FIELDS,
        )?;
    }
    Ok(ir::Expr {
        value: kind.name().into(),
        ..ir::Expr::operation("physics_function", kind.result(), args, call.span)
    })
}

pub(super) fn validate_canvas_commands(scope: &Scope<'_>, record: &str, span: Span) -> Result<()> {
    if let Some(ty) = record_field_type(&scope.records, record, "path-in-canvas-space")
        && ty != Type::Bool
    {
        return fail(span, "`path-in-canvas-space` must be a bool");
    }
    for (field, ty) in builtins::CANVAS_COMMAND_FIELDS
        .iter()
        .chain(builtins::CANVAS_NESTED_FIELDS)
    {
        if record_field_type(&scope.records, record, field) != Some(ty.clone()) {
            return fail(
                span,
                format!(
                    "canvas-commands requires a {} field named `{field}`",
                    ty.name()
                ),
            );
        }
    }
    for name in builtins::CANVAS_PAINT_PROPERTIES {
        for (field, ty) in builtins::CANVAS_PAINT_FIELDS {
            let field = format!("{name}.{field}");
            if record_field_type(&scope.records, record, &field) != Some(ty.clone()) {
                return fail(
                    span,
                    format!(
                        "canvas-commands requires a {} field named `{field}`",
                        ty.name()
                    ),
                );
            }
        }
    }
    if !matches!(record_field_type(&scope.records, record, "dash-lengths"), Some(Type::RecordList(dashes))
        if record_field_type(&scope.records, &dashes, "length") == Some(Type::Length))
    {
        return fail(
            span,
            "canvas-commands requires dash-lengths with a length field",
        );
    }
    for (field, variants) in builtins::CANVAS_ENUM_FIELDS.iter().copied().chain([
        ("fill-paint.mode", builtins::CANVAS_PAINT_MODES),
        ("stroke-paint.mode", builtins::CANVAS_PAINT_MODES),
        ("fill-paint.hatch", builtins::CANVAS_HATCH_MODES),
        ("stroke-paint.hatch", builtins::CANVAS_HATCH_MODES),
    ]) {
        let schema =
            if let Some(Type::Record(name)) = record_field_type(&scope.records, record, field) {
                scope.records.get(name.as_ref()).copied()
            } else {
                None
            };
        if !schema.is_some_and(|schema| {
            schema
                .variants
                .iter()
                .map(|variant| (variant.name.as_str(), variant.fields.is_empty()))
                .eq(variants.iter().map(|&name| (name, true)))
        }) {
            return fail(
                span,
                format!("invalid canvas-commands enum for field `{field}`"),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_canvas_snapshot_source(
    scope: &Scope<'_>,
    record: &str,
    span: Span,
) -> Result<()> {
    for (field, ty) in builtins::CANVAS_SNAPSHOT_SOURCE_FIELDS {
        if record_field_type(&scope.records, record, field).as_ref() != Some(ty) {
            return fail(
                span,
                format!(
                    "Canvas snapshot source requires a {} field named `{field}`",
                    ty.name()
                ),
            );
        }
    }
    let Some(Type::RecordList(commands)) = record_field_type(&scope.records, record, "commands")
    else {
        return fail(span, "Canvas snapshot source requires a command model");
    };
    validate_canvas_commands(scope, &commands, span)
}

pub(super) fn builtin_arguments(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
) -> Result<Vec<ir::Expr>> {
    let min = function.minimum_arguments();
    let max = function.parameters.len();
    if !(min..=max).contains(&call.arguments.len()) {
        let count = if min == max {
            max.to_string()
        } else if max == min + 1 {
            format!("{min} or {max}")
        } else {
            format!("{min} to {max}")
        };
        return fail(
            call.span,
            format!(
                "{} expects {} arguments, found {}",
                call.callee,
                count,
                call.arguments.len()
            ),
        );
    }
    call.arguments
        .iter()
        .zip(function.parameters)
        .map(|(arg, parameter)| match parameter.expected {
            Some(ty) => expression_as(arg, scope, owner, ty.clone()),
            None => expression(arg, scope, owner),
        })
        .collect()
}

pub(super) fn model_lambda(
    call: &ast::Call,
    method: &str,
    scope: &Scope<'_>,
    owner: &str,
) -> Result<ir::Expr> {
    let [source, lambda] = call.arguments.as_slice() else {
        return fail(call.span, "expected a model and a single-parameter lambda");
    };
    let ExprKind::Lambda { parameter, body } = &lambda.kind else {
        return fail(
            lambda.span,
            "expected a model lambda as the second argument",
        );
    };
    check_name(parameter, lambda.span)?;
    let model = expression(source, scope, owner)?;
    let Some(row) = model
        .ty
        .list_item()
        .filter(|_| model.ty != Type::TouchPoints)
    else {
        return fail(source.span, "a model lambda requires a list");
    };
    let binding = format!(
        "lambda_{}_{}_{}",
        lambda.span.source, lambda.span.line, lambda.span.column
    );
    let mut nested = scope.clone();
    nested.effects_allowed = false;
    nested
        .parameter_sites
        .insert(parameter.clone(), lambda.span);
    nested.parameters.insert(parameter.clone(), row.clone());
    nested.enum_locals.insert(
        parameter.clone(),
        ir::Expr {
            value: binding.clone(),
            ..ir::Expr::operation("model_item", row.clone(), vec![], lambda.span)
        },
    );
    let body = expression(body, &nested, owner)?;
    let ty = match method {
        "sum" if matches!(body.ty, Type::Int | Type::Float | Type::Length) => body.ty.clone(),
        "sum" => return fail(body.span, "Model.sum expects int, float or length"),
        "filter" | "find-index" | "find" | "any" | "all" if body.ty != Type::Bool => {
            return fail(body.span, "model predicate must return bool");
        }
        "filter" => model.ty.clone(),
        "find-index" => Type::Int,
        "find" => row,
        "any" | "all" => Type::Bool,
        _ => {
            return fail(
                call.span,
                format!("unsupported lambda operation {}", call.callee),
            );
        }
    };
    let mut operands = vec![model, body];
    if matches!(method, "sum" | "find") {
        operands.push(default(ty.clone(), call.span));
    }
    Ok(ir::Expr {
        value: method.into(),
        owner: Some(binding),
        ..ir::Expr::operation("model_lambda", ty, operands, call.span)
    })
}

pub(super) fn model_call(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
) -> Result<ir::Expr> {
    let mut args = builtin_arguments(call, scope, owner, function)?;
    let Some(row) = args[0]
        .ty
        .readable_model_item()
        .filter(|_| args[0].ty != Type::TouchPoints)
    else {
        return fail(
            args[0].span,
            format!("{} requires an int, string, or record model", call.callee),
        );
    };
    let (op, result) = match function.kind {
        FunctionKind::ModelSumPrefix
        | FunctionKind::ModelMinField
        | FunctionKind::ModelMaxField
        | FunctionKind::ModelNearestIndex
        | FunctionKind::ModelIndexOf => {
            let Type::Record(record) = row else {
                return fail(
                    call.span,
                    format!("{} requires a record model", call.callee),
                );
            };
            let field = (args[1].op == "literal")
                .then(|| serde_json::from_str::<String>(&args[1].value).ok())
                .flatten()
                .ok_or_else(|| {
                    Diagnostic::new(
                        call.arguments[1].span,
                        format!("{} field must be a constant string path", call.callee),
                    )
                })?;
            let bound = matches!(
                function.kind,
                FunctionKind::ModelMinField | FunctionKind::ModelMaxField
            );
            let field_type = if let Some(model) = field.strip_suffix("[]") {
                (bound
                    && matches!(
                        record_field_type(&scope.records, &record, model),
                        Some(Type::RecordList(_))
                    ))
                .then_some(Type::Int)
            } else if let Some((model, path)) = field.split_once("[].") {
                match record_field_type(&scope.records, &record, model) {
                    Some(Type::RecordList(inner))
                        if bound || matches!(function.kind, FunctionKind::ModelSumPrefix) =>
                    {
                        record_field_type(&scope.records, &inner, path)
                    }
                    _ => None,
                }
            } else {
                record_field_type(&scope.records, &record, &field)
            };
            let is_text = matches!(function.kind, FunctionKind::ModelIndexOf);
            if !(if is_text {
                field_type == Some(Type::String)
            } else {
                matches!(field_type, Some(Type::Int | Type::Float))
            }) {
                let expected = if is_text {
                    "a string field"
                } else {
                    "an int or float field"
                };
                return fail(
                    call.arguments[1].span,
                    format!("{} requires {expected}", call.callee),
                );
            }
            args.remove(1);
            let (op, ty) = match function.kind {
                FunctionKind::ModelSumPrefix => ("model_sum_prefix", Type::Float),
                FunctionKind::ModelNearestIndex => ("model_nearest_index", Type::Int),
                FunctionKind::ModelIndexOf => ("model_index_of", Type::Int),
                _ => {
                    let upper = matches!(function.kind, FunctionKind::ModelMaxField);
                    args.push(ir::Expr::literal(Type::Bool, upper.to_string(), call.span));
                    ("model_numeric_bound", Type::Float)
                }
            };
            return Ok(ir::Expr {
                value: field,
                ..ir::Expr::operation(op, ty, args, call.span)
            });
        }
        FunctionKind::ModelFilter | FunctionKind::ModelLookup | FunctionKind::ModelSortBy => {
            let Type::Record(record) = row else {
                return fail(
                    call.span,
                    format!("{} requires a record model", call.callee),
                );
            };
            let field = (args[1].op == "literal")
                .then(|| serde_json::from_str::<String>(&args[1].value).ok())
                .flatten()
                .ok_or_else(|| {
                    Diagnostic::new(
                        call.arguments[1].span,
                        "model projection field must be a constant string path".into(),
                    )
                })?;
            let field_ty = record_field_type(&scope.records, &record, &field);
            let text_key = !matches!(function.kind, FunctionKind::ModelSortBy);
            if !matches!(field_ty, Some(Type::String))
                && (text_key || !matches!(field_ty, Some(Type::Int)))
            {
                return fail(
                    call.arguments[1].span,
                    format!(
                        "{} requires {}",
                        call.callee,
                        if text_key {
                            "a string field"
                        } else {
                            "an int or string field"
                        }
                    ),
                );
            }
            args.remove(1);
            return Ok(ir::Expr {
                value: field,
                ..ir::Expr::operation(
                    match function.kind {
                        FunctionKind::ModelFilter => "model_filter",
                        FunctionKind::ModelLookup => "model_lookup",
                        _ => "model_sort_by",
                    },
                    Type::RecordList(record),
                    args,
                    call.span,
                )
            });
        }
        FunctionKind::ModelCount => ("model_count", Type::Int),
        FunctionKind::ModelIsEmpty => ("model_is_empty", Type::Bool),
        FunctionKind::ModelAt => {
            let Some(fallback) = args.pop() else {
                return fail(call.span, "Model.at requires a fallback value");
            };
            let fallback = coerce(fallback, row.clone())?;
            args.push(fallback);
            ("model_at", row)
        }
        _ => unreachable!(),
    };
    Ok(ir::Expr::operation(op, result, args, call.span))
}

pub(super) fn math_call(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    function: &builtins::Function,
    kind: MathFunction,
) -> Result<ir::Expr> {
    let mut args = builtin_arguments(call, scope, owner, function)?;
    let first = args[0].ty.clone();
    let integral = matches!(kind, MathFunction::Floor | MathFunction::Ceil);
    let ty = if matches!(first, Type::Int | Type::Float)
        && args
            .iter()
            .all(|arg| matches!(arg.ty, Type::Int | Type::Float))
    {
        if args.iter().any(|arg| arg.ty == Type::Float) {
            Type::Float
        } else {
            Type::Int
        }
    } else if !integral
        && matches!(first, Type::Length | Type::Percent)
        && args.iter().all(|arg| arg.ty == first)
    {
        first
    } else {
        return fail(
            call.span,
            format!(
                "{}: arguments must share a numeric type and unit",
                call.callee
            ),
        );
    };
    if integral && ty == Type::Int {
        return Ok(args.remove(0));
    }
    let args = args
        .into_iter()
        .map(|arg| coerce(arg, ty.clone()))
        .collect::<Result<_>>()?;
    Ok(ir::Expr {
        value: kind.name().into(),
        ..ir::Expr::operation(
            "math_function",
            if integral {
                Type::Int
            } else if kind == MathFunction::IsFinite {
                Type::Bool
            } else {
                ty
            },
            args,
            call.span,
        )
    })
}

pub(super) fn format_call(call: &ast::Call, scope: &Scope<'_>, owner: &str) -> Result<ir::Expr> {
    let Some((template, values)) = call.arguments.split_first() else {
        return fail(call.span, "Strings.format expects a string literal");
    };
    let ExprKind::Literal {
        ty: Type::String,
        value,
    } = &template.kind
    else {
        return fail(
            template.span,
            "Strings.format expects a string literal as its first argument",
        );
    };
    let pattern: String = serde_json::from_str(value).map_err(|error| {
        Diagnostic::new(template.span, format!("invalid format string: {error}"))
    })?;
    let literal =
        |text: &str| ir::Expr::literal(Type::String, string_literal_spelling(text), template.span);
    let mut chars = pattern.chars().peekable();
    let mut values_iter = values.iter();
    let mut parts = Vec::new();
    let mut text = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '{' | '}' if chars.next_if_eq(&ch).is_some() => text.push(ch),
            '{' => {
                let precision = if chars.next_if_eq(&'}').is_some() {
                    None
                } else if chars.next_if_eq(&':').is_some() && chars.next_if_eq(&'.').is_some() {
                    let digits: String =
                        std::iter::from_fn(|| chars.next_if(|ch| ch.is_ascii_digit())).collect();
                    let precision = digits.parse::<usize>().ok().filter(|value| *value <= 20);
                    if precision.is_none() || chars.next_if_eq(&'}').is_none() {
                        return fail(
                            template.span,
                            "Strings.format precision must be between 0 and 20",
                        );
                    }
                    precision
                } else {
                    return fail(
                        template.span,
                        "Strings.format accepts {}, {:.N}, {{ and }} in a format string",
                    );
                };
                if !text.is_empty() {
                    parts.push(literal(&text));
                    text.clear();
                }
                let Some(value) = values_iter.next() else {
                    return fail(
                        template.span,
                        "Strings.format has more placeholders than arguments",
                    );
                };
                let value = expression(value, scope, owner)?;
                if let Some(precision) = precision {
                    if !matches!(value.ty, Type::Int | Type::Float) {
                        return fail(
                            value.span,
                            "Strings.format fixed precision requires an int or float",
                        );
                    }
                    parts.push(ir::Expr {
                        value: precision.to_string(),
                        ..ir::Expr::operation("format_fixed", Type::String, vec![value], call.span)
                    });
                } else {
                    parts.push(stringify(value, "Strings.format")?);
                }
            }
            '}' => {
                return fail(
                    template.span,
                    "Strings.format accepts {}, {:.N}, {{ and }} in a format string",
                );
            }
            _ => text.push(ch),
        }
    }
    if let Some(extra) = values_iter.next() {
        return fail(
            extra.span,
            "Strings.format has more arguments than placeholders",
        );
    }
    if !text.is_empty() || parts.is_empty() {
        parts.push(literal(&text));
    }
    parts
        .into_iter()
        .reduce(|left, right| ir::Expr {
            value: "+".into(),
            ..ir::Expr::operation("binary", Type::String, vec![left, right], call.span)
        })
        .ok_or_else(|| Diagnostic::new(call.span, "format includes no parts".into()))
}

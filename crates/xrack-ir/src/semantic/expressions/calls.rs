use super::*;

fn scene_mount_arguments(
    values: &[ast::Expr],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Vec<ir::Expr>> {
    if values.len() != builtins::SCENE_MOUNT_PROPERTIES.len() {
        return fail(span, "invalid 3D scene placement");
    }
    values
        .iter()
        .zip(builtins::SCENE_MOUNT_PROPERTIES)
        .map(|(value, (_, ty))| expression_as(value, scope, owner, ty.clone()))
        .collect()
}

pub(super) fn call(
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<ir::Expr> {
    if call.callee == REPEATER_3D_COUNT_CALL {
        return Ok(ir::Expr {
            owner: Some(owner.into()),
            value: "count:scene".into(),
            ..ir::Expr::operation("dynamic_read", Type::Int, Vec::new(), span)
        });
    }
    if call.callee == REPEATER_3D_SCENE_CALL {
        let inputs = if call.arguments.is_empty() {
            Vec::new()
        } else {
            scene_mount_arguments(&call.arguments, scope, owner, span)?
        };
        return Ok(ir::Expr {
            owner: Some(owner.into()),
            ..ir::Expr::operation("repeater_3d_scene", Type::SceneModel3D, inputs, span)
        });
    }
    if call.callee == LOADER_EXTERNAL_STATUS_CALL {
        let [source] = call.arguments.as_slice() else {
            return fail(span, "invalid Loader source");
        };
        return Ok(ir::Expr {
            owner: Some(owner.into()),
            ..ir::Expr::operation(
                "loader_external_status",
                Type::String,
                vec![expression_as(source, scope, owner, Type::String)?],
                span,
            )
        });
    }
    if matches!(
        call.callee.as_str(),
        LOADER_SCENE_CALL | LOADER_EXTERNAL_SCENE_CALL
    ) {
        let [input] = call.arguments.as_slice() else {
            return fail(span, "invalid Loader scene selection");
        };
        let (op, input_type) = if call.callee == LOADER_SCENE_CALL {
            ("loader_scene", Type::Int)
        } else {
            ("loader_external_scene", Type::String)
        };
        return Ok(ir::Expr {
            owner: Some(owner.into()),
            ..ir::Expr::operation(
                op,
                Type::SceneModel3D,
                vec![expression_as(input, scope, owner, input_type)?],
                span,
            )
        });
    }
    if matches!(
        call.callee.as_str(),
        LOADER3D_SCENE_CALL | LOADER3D_EXTERNAL_SCENE_CALL
    ) {
        let [source, placement @ ..] = call.arguments.as_slice() else {
            return fail(span, "invalid Loader3D placement");
        };
        let external = call.callee == LOADER3D_EXTERNAL_SCENE_CALL;
        let (operation, source_type) = if external {
            ("loader_3d_external_scene", Type::String)
        } else {
            ("loader_3d_scene", Type::Int)
        };
        let mut inputs = vec![expression_as(source, scope, owner, source_type)?];
        inputs.extend(scene_mount_arguments(placement, scope, owner, span)?);
        return Ok(ir::Expr {
            owner: Some(owner.into()),
            ..ir::Expr::operation(operation, Type::SceneModel3D, inputs, span)
        });
    }
    if call.callee == LOADER3D_PROGRESS_CALL {
        let [source] = call.arguments.as_slice() else {
            return fail(span, "invalid Loader3D progress source");
        };
        return Ok(ir::Expr {
            owner: Some(owner.into()),
            ..ir::Expr::operation(
                "loader_3d_progress",
                Type::Float,
                vec![expression_as(source, scope, owner, Type::String)?],
                span,
            )
        });
    }
    if call.callee == LOADER_MOUNTED_CALL {
        let [selection] = call.arguments.as_slice() else {
            return fail(span, "invalid Loader selection");
        };
        return Ok(ir::Expr {
            owner: Some(owner.into()),
            ..ir::Expr::operation(
                "loader_mounted",
                Type::Bool,
                vec![expression_as(selection, scope, owner, Type::Int)?],
                span,
            )
        });
    }
    if let Some(method) = call.callee.strip_prefix("Model.")
        && !scope.owners.contains_key("Model")
        && !scope.parameters.contains_key("Model")
        && call
            .arguments
            .iter()
            .any(|arg| matches!(arg.kind, ExprKind::Lambda { .. }))
    {
        return functions::model_lambda(call, method, scope, owner);
    }
    if let Some(value) = scope.dynamic_call(call, owner)? {
        return Ok(value);
    }
    if let Some(value) = scope.game_action_call(call, owner)? {
        return Ok(value);
    }
    if let Some(value) = scope.text_query_call(call, owner)? {
        return Ok(value);
    }
    if let Some(value) = scope.camera_2d_call(call, owner)? {
        return Ok(value);
    }
    if let Some(value) = scope.spatial_pose_call(call, owner)? {
        return Ok(value);
    }
    if let Some(value) = scope.scene_view_call(call, owner)? {
        return Ok(value);
    }
    if let Some(function) = scope.builtin_call(call)? {
        return builtin(function, call, scope, owner, span);
    }
    if let Some(state) = scope.split_state_read(call, owner)? {
        return Ok(state);
    }
    if let Some(query) = scope.tree_query(call, owner)? {
        return Ok(query);
    }
    if let Some(query) = scope.view_index_query(call, owner)? {
        return Ok(query);
    }
    let (call, result) = scope.call(call, owner)?;
    let ty = result.ok_or_else(|| {
        Diagnostic::new(
            span,
            format!("callback `{}` has no return value", call.name),
        )
    })?;
    Ok(ir::Expr {
        op: "call".into(),
        value: call.name,
        owner: Some(call.owner),
        ty,
        args: call.args,
        span,
    })
}

fn builtin(
    function: &builtins::Function,
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<ir::Expr> {
    match function.kind {
        FunctionKind::Format => format_call(call, scope, owner),
        FunctionKind::Math(kind) => math_call(call, scope, owner, function, kind),
        FunctionKind::Geometry(kind) => geometry::check(kind, function, call, scope, owner, span),
        FunctionKind::Physics(kind) => physics_call(call, scope, owner, function, kind),
        FunctionKind::String(kind) => {
            let args = builtin_arguments(call, scope, owner, function)?;
            let operation = match kind {
                builtins::StringFunction::Split => "string_split",
                builtins::StringFunction::Join => "string_join",
                _ => "string_function",
            };
            Ok(ir::Expr {
                value: kind.name().into(),
                ..ir::Expr::operation(operation, kind.result(), args, span)
            })
        }
        FunctionKind::SceneMeasurePath => {
            let args = builtin_arguments(call, scope, owner, function)?;
            let Type::RecordList(record) = &args[1].ty else {
                return fail(
                    args[1].span,
                    "Scene3D.measure-path requires a list of measurement records",
                );
            };
            for (field, ty) in [
                ("position", Type::Point3D),
                ("follow", Type::Bool),
                ("anchor", Type::SurfaceAnchor3D),
                ("valid", Type::Bool),
                ("segment", Type::Float),
                ("distance", Type::Float),
            ] {
                if record_field_type(&scope.records, record, field).as_ref() != Some(&ty) {
                    return fail(
                        args[1].span,
                        format!(
                            "Scene3D.measure-path field `{field}` requires type {}",
                            ty.name(),
                        ),
                    );
                }
            }
            Ok(ir::Expr::operation(
                "scene_measure_path",
                args[1].ty.clone(),
                args,
                span,
            ))
        }
        FunctionKind::ModelCount
        | FunctionKind::ModelIsEmpty
        | FunctionKind::ModelAt
        | FunctionKind::ModelSumPrefix
        | FunctionKind::ModelMinField
        | FunctionKind::ModelMaxField
        | FunctionKind::ModelNearestIndex
        | FunctionKind::ModelIndexOf
        | FunctionKind::ModelFilter
        | FunctionKind::ModelLookup
        | FunctionKind::ModelSortBy => model_call(call, scope, owner, function),
        FunctionKind::ModelEdit(_) => fail(
            span,
            format!("{} requires a statement in an impure callback", call.callee),
        ),
        FunctionKind::Color(kind) => {
            let args = builtin_arguments(call, scope, owner, function)?;
            Ok(ir::Expr {
                value: kind.name().into(),
                ..ir::Expr::operation("color_function", Type::Color, args, span)
            })
        }
        FunctionKind::DateIsValid
        | FunctionKind::DateAddDays
        | FunctionKind::DateAddMonths
        | FunctionKind::DateWeekday
        | FunctionKind::DateMonths
        | FunctionKind::DateMonthIndex
        | FunctionKind::DateParseIso
        | FunctionKind::DateIsSelectable => {
            let (op, result) = match function.kind {
                FunctionKind::DateIsValid => ("date_is_valid", Type::Bool),
                FunctionKind::DateAddDays => ("date_add_days", Type::Date),
                FunctionKind::DateAddMonths => ("date_add_months", Type::Date),
                FunctionKind::DateWeekday => ("date_weekday", Type::Int),
                FunctionKind::DateMonths => ("date_months", Type::DateList),
                FunctionKind::DateMonthIndex => ("date_month_index", Type::Int),
                FunctionKind::DateParseIso => ("date_parse_iso", Type::Date),
                FunctionKind::DateIsSelectable => ("date_is_selectable", Type::Bool),
                _ => unreachable!(),
            };
            let args = builtin_arguments(call, scope, owner, function)?;
            Ok(ir::Expr::operation(op, result, args, span))
        }
        FunctionKind::TimeParseIso
        | FunctionKind::TimeIsValidIso
        | FunctionKind::TimeFormatIso
        | FunctionKind::TimeInRange => {
            let (op, result) = match function.kind {
                FunctionKind::TimeParseIso => ("time_parse_iso", Type::Time),
                FunctionKind::TimeIsValidIso => ("time_is_valid_iso", Type::Bool),
                FunctionKind::TimeFormatIso => ("time_format_iso", Type::String),
                FunctionKind::TimeInRange => ("time_in_range", Type::Bool),
                _ => unreachable!(),
            };
            let args = builtin_arguments(call, scope, owner, function)?;
            Ok(ir::Expr::operation(op, result, args, span))
        }
        FunctionKind::Locale => Ok(ir::Expr::operation(
            "locale",
            Type::String,
            builtin_arguments(call, scope, owner, function)?,
            span,
        )),
        FunctionKind::SystemAppearance(property) => Ok(ir::Expr::operation(
            property.operation(),
            property.result(),
            builtin_arguments(call, scope, owner, function)?,
            span,
        )),
        FunctionKind::FormatNumber => {
            let args = builtin_arguments(call, scope, owner, function)?;
            if !matches!(args[0].ty, Type::Int | Type::Float) {
                return fail(args[0].span, "I18n.format-number requires an int or float");
            }
            Ok(ir::Expr::operation(
                "format_number",
                Type::String,
                args,
                span,
            ))
        }
        FunctionKind::ParseNumber => Ok(ir::Expr::operation(
            "parse_number",
            Type::Float,
            builtin_arguments(call, scope, owner, function)?,
            span,
        )),
        FunctionKind::Round => {
            let [operand] = call.arguments.as_slice() else {
                return fail(span, "Math.round expects one argument");
            };
            let operand = expression(operand, scope, owner)?;
            match operand.ty {
                Type::Int => Ok(operand),
                Type::Float => Ok(ir::Expr::operation("round", Type::Int, vec![operand], span)),
                _ => fail(operand.span, "Math.round requires an int or float"),
            }
        }
        FunctionKind::Log | FunctionKind::LogAt(_) => fail(
            span,
            format!(
                "{} can only be used as a statement in an effectful handler",
                call.callee
            ),
        ),
    }
}

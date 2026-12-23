use super::*;

pub(super) fn check(
    kind: builtins::GeometryFunction,
    function: &builtins::Function,
    call: &ast::Call,
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<ir::Expr> {
    if matches!(
        kind,
        builtins::GeometryFunction::CanvasTextWidth | builtins::GeometryFunction::CanvasTextOutline
    ) && !scope.effects_allowed
    {
        return fail(span, "Canvas text queries require an effectful callback");
    }
    let args = builtin_arguments(call, scope, owner, function)?;
    check_canvas(kind, &args, scope, span)?;
    check_mesh(kind, &args, scope, span)?;
    check_navigation(kind, &args, scope)?;
    check_instances(kind, &args, scope, call)?;
    let result = world_result(kind, &args, scope, call, span)?;
    Ok(ir::Expr {
        value: kind.name().into(),
        ..ir::Expr::operation("geometry_function", result, args, span)
    })
}

fn check_canvas(
    kind: builtins::GeometryFunction,
    args: &[ir::Expr],
    scope: &Scope<'_>,
    span: Span,
) -> Result<()> {
    if kind == builtins::GeometryFunction::CanvasImageData && !scope.effects_allowed {
        return fail(span, "Canvas image decoding requires an effectful callback");
    }
    if matches!(
        kind,
        builtins::GeometryFunction::CanvasFrameHandle
            | builtins::GeometryFunction::CanvasFrameTimestamp
            | builtins::GeometryFunction::CanvasFrameCutoff
            | builtins::GeometryFunction::CanvasPinSource
            | builtins::GeometryFunction::CanvasSourceItemSize
    ) && !scope.effects_allowed
    {
        return fail(
            span,
            "Canvas frame operations require an effectful callback",
        );
    }
    if matches!(
        kind,
        builtins::GeometryFunction::CanvasPinSource
            | builtins::GeometryFunction::CanvasSourceItemSize
    ) {
        let Type::Record(source) = &args[0].ty else {
            return fail(span, "Canvas source operations require a snapshot source");
        };
        validate_canvas_snapshot_source(scope, source, span)?;
    }
    let canvas_read = matches!(
        kind,
        builtins::GeometryFunction::CanvasReadPixels
            | builtins::GeometryFunction::CanvasReadViewportPixels
    );
    if canvas_read
        || matches!(
            kind,
            builtins::GeometryFunction::CanvasDataUrl | builtins::GeometryFunction::CanvasSave
        )
    {
        let action = if canvas_read {
            "Canvas pixel reads"
        } else {
            "Canvas exports"
        };
        if !scope.effects_allowed {
            return fail(span, format!("{action} require an effectful callback"));
        }
        let (Type::Record(drawing), Type::RecordList(sources)) = (&args[0].ty, &args[1].ty) else {
            return fail(
                span,
                format!("{action} require a snapshot source and a source model"),
            );
        };
        validate_canvas_snapshot_source(scope, drawing, span)?;
        if drawing != sources {
            validate_canvas_snapshot_source(scope, sources, span)?;
        }
        if record_field_type(&scope.records, drawing, "commands")
            != record_field_type(&scope.records, sources, "commands")
        {
            return fail(
                span,
                format!("{action} must use the same command model type for drawing and sources"),
            );
        }
    }
    Ok(())
}

fn check_mesh(
    kind: builtins::GeometryFunction,
    args: &[ir::Expr],
    scope: &Scope<'_>,
    span: Span,
) -> Result<()> {
    if kind.uses_mesh_asset()
        && let Some(asset) = args.first()
        && !matches!(asset.ty, Type::MeshAsset3D | Type::String)
    {
        return fail(asset.span, "expected a meshasset3d or asset key");
    }
    if kind.uses_material_record() {
        let Some(properties) = args.last() else {
            return fail(span, "3D material properties require a record");
        };
        let Type::Record(record) = &properties.ty else {
            return fail(properties.span, "3D material properties require a record");
        };
        validate_scene_material(properties, scope, record)?;
    }
    let selector = match kind {
        builtins::GeometryFunction::MeshNode3D => args.get(1),
        builtins::GeometryFunction::SceneNode3D => args.get(2),
        _ => None,
    };
    if let Some(selector) = selector
        && !matches!(selector.ty, Type::Int | Type::String)
    {
        return fail(selector.span, "expected a node name, path or integer index");
    }
    Ok(())
}

fn check_navigation(
    kind: builtins::GeometryFunction,
    args: &[ir::Expr],
    scope: &Scope<'_>,
) -> Result<()> {
    if kind == builtins::GeometryFunction::QuaternionTrack
        && let Some(keys) = args.first()
    {
        validate_scene_records(
            keys,
            scope,
            "Quaternion3D.track",
            builtins::ROTATION_KEY_FIELDS,
            &[],
        )?;
    }
    if matches!(
        kind,
        builtins::GeometryFunction::FindNavigationPath3D
            | builtins::GeometryFunction::PlanNavigationTraffic3D
            | builtins::GeometryFunction::NearestReachableWaypoint3D
    ) {
        let method = match kind {
            builtins::GeometryFunction::FindNavigationPath3D => "Navigation3D.find-path",
            builtins::GeometryFunction::PlanNavigationTraffic3D => "Navigation3D.plan-traffic",
            _ => "Navigation3D.nearest-reachable",
        };
        validate_scene_records(
            &args[0],
            scope,
            &format!("{method} points"),
            builtins::PATH3D_WAYPOINT_FIELDS,
            &[],
        )?;
        validate_scene_records(
            &args[1],
            scope,
            &format!("{method} links"),
            builtins::NAVIGATION_LINK3D_FIELDS,
            builtins::NAVIGATION_LINK3D_OPTIONS,
        )?;
    }
    Ok(())
}

fn check_instances(
    kind: builtins::GeometryFunction,
    args: &[ir::Expr],
    scope: &Scope<'_>,
    call: &ast::Call,
) -> Result<()> {
    if kind == builtins::GeometryFunction::PrepareInstanceTable3D
        && let Some(rows) = args.first()
    {
        if let Type::RecordList(name) = &rows.ty
            && scope
                .records
                .get(name.as_ref())
                .is_some_and(|schema| !schema.variants.is_empty())
        {
            return fail(
                rows.span,
                "Scene3D.instance-table requires a list of struct records",
            );
        }
        validate_scene_records(
            rows,
            scope,
            "Scene3D.instance-table",
            &[],
            builtins::INSTANCE_TABLE_ROW_FIELDS,
        )?;
    }
    if kind == builtins::GeometryFunction::RepeatRows3D
        && let Some(rows) = args.get(1)
    {
        validate_scene_records(
            rows,
            scope,
            "Scene3D.repeat-rows",
            builtins::SCENE_REPEAT_POSITION_FIELDS,
            builtins::SCENE_REPEAT_OPTIONAL_FIELDS,
        )?;
    }
    if kind == builtins::GeometryFunction::RandomInstanceTable3D
        && let Some(settings) = args.first()
    {
        validate_random_instance_settings(settings.ty.clone(), settings.span, scope)?;
    }
    if kind.uses_scene_model()
        && let Some(model) = args.first()
    {
        if matches!(
            kind,
            builtins::GeometryFunction::Prepare3D | builtins::GeometryFunction::Fragment3D
        ) && !matches!(model.ty, Type::RecordList(_))
        {
            return fail(
                model.span,
                format!("{} requires a scene object record list", call.callee),
            );
        }
        validate_scene_model(model, scope)?;
    }
    Ok(())
}

fn world_result(
    kind: builtins::GeometryFunction,
    args: &[ir::Expr],
    scope: &Scope<'_>,
    call: &ast::Call,
    span: Span,
) -> Result<Type> {
    let result = if let Some((layouts, result)) = kind.world_layouts() {
        use builtins::GeometryFunction::{SpawnApply, SpawnBodies, SpawnSensors, WorldApply};
        if (matches!(kind, WorldApply | SpawnApply | SpawnBodies | SpawnSensors)
            || matches!(kind, builtins::GeometryFunction::Native(op) if op.signature().mutates))
            && !scope.effects_allowed
        {
            return fail(
                span,
                format!("{} requires an effectful callback", call.callee),
            );
        }
        for (arg, schema) in args.iter().zip(layouts) {
            if !schema.is_empty()
                && !xrack_syntax::world::check_layout(&arg.ty, schema, &scope.records)
            {
                return fail(
                    arg.span,
                    format!("{} requires a {schema} record", call.callee),
                );
            }
        }
        result.map_or_else(|| kind.result(), |i| args[i].ty.clone())
    } else {
        kind.result()
    };
    Ok(result)
}

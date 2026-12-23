use super::*;

pub(super) fn reference(s: &str, scope: &Scope<'_>, owner: &str, span: Span) -> Result<ir::Expr> {
    if let Some((namespace, member)) = s.split_once('.')
        && !scope.owners.contains_key(namespace)
        && !scope.parameters.contains_key(namespace)
        && builtins::NAMESPACES.contains(&namespace)
    {
        return match builtins::constant(namespace, member) {
            Some(constant) => Ok(ir::Expr::literal(
                Type::Float,
                constant.value.to_string(),
                span,
            )),
            None => fail(span, format!("unknown built-in value `{s}`")),
        };
    }
    if let Some(value) = enum_constant(s, span)? {
        return Ok(value);
    }
    if let Some((base, field)) = s.rsplit_once('.')
        && let Some(record) = projection_base(base, scope, owner, span)?
    {
        return project_field(s, field, record, scope, span);
    }
    if !s.contains('.')
        && let Some(value) = scope.enum_locals.get(s)
    {
        if let Some(declaration) = scope.parameter_sites.get(s) {
            scope.reference(span, s, 0, *declaration, s);
        }
        return Ok(value.clone());
    }
    if !s.contains('.')
        && let Some(ty) = scope.parameters.get(s)
    {
        if let Some(declaration) = scope.parameter_sites.get(s) {
            scope.reference(span, s, 0, *declaration, s);
        }
        return Ok(ir::Expr {
            op: if scope.let_locals.contains_key(s) {
                "local_read"
            } else if scope.loop_locals.contains(s) {
                "loop_param"
            } else {
                "param"
            }
            .into(),
            value: scope
                .let_locals
                .get(s)
                .or_else(|| scope.slot_aliases.get(s))
                .map_or(s, String::as_str)
                .to_owned(),
            owner: None,
            ty: ty.clone(),
            args: vec![],
            span,
        });
    }
    if let Some(read) = scope
        .focus_read(owner, s, span)?
        .or(scope.control_state_read(owner, s, span)?)
        .or(scope.viewport_read(owner, s, span)?)
        .or(scope.scroll_control_read(owner, s, span)?)
        .or(scope.geometry_read(owner, s, span)?)
        .or_else(|| scope.game_clock_read(owner, s, span))
        .or(scope.area_2d_read(owner, s, span)?)
        .or(scope.gesture_read(owner, s, span)?)
        .or(scope.split_resizing(owner, s, span)?)
        .or(scope.check_group_read(s, span)?)
        .or(scope.action_group_read(owner, s, span)?)
        .or(scope.text_validation(owner, s, span)?)
    {
        return Ok(read);
    }
    if let Some(read) = scope.table_selection_read(owner, s, span)? {
        return Ok(read);
    }
    if let Some(read) = scope.table_sort_read(owner, s, span)? {
        return Ok(read);
    }
    if let Some(read) = scope.table_history_read(owner, s, span)? {
        return Ok(read);
    }
    if let Some(read) = scope
        .stack_read(owner, s, span)
        .or_else(|| scope.image_playback_read(owner, s, span))
        .or_else(|| scope.media_read(owner, s, span))
        .or_else(|| scope.window_read(owner, s, span))
        .or_else(|| scope.native_dialog_read(owner, s, span))
        .or_else(|| scope.mesh_loader_read(owner, s, span))
    {
        return Ok(read);
    }
    let (property, ty) = scope.property(owner, s, false, span)?;
    Ok(ir::Expr::read(property, ty, span))
}

fn enum_constant(s: &str, span: Span) -> Result<Option<ir::Expr>> {
    if let Some((namespace, name)) = s.split_once('.')
        && matches!(
            namespace,
            "LogLevel"
                | "ImageFit"
                | "ImageTileMode"
                | "ImageHorizontalAlignment"
                | "ImageVerticalAlignment"
                | "ImageRendering"
                | "ButtonDisplay"
                | "LayoutAlignment"
                | "CrossAxisAlignment"
                | "Orientation"
                | "FlickDirection"
                | "FlickBoundsBehavior"
                | "FlickBoundsMovement"
                | "LayoutDirection"
                | "FlexboxLayoutDirection"
                | "FlexboxLayoutWrap"
                | "DialInputMode"
                | "ScrollBarPolicy"
                | "ScrollSnapMode"
                | "ScrollAlignment"
                | "TextWrap"
                | "MouseSelectionMode"
                | "InputValidity"
                | "TextHorizontalAlignment"
                | "TextVerticalAlignment"
                | "TextOverflow"
                | "InputType"
                | "InputPurpose"
                | "KeyboardCapitalization"
                | "ReturnKey"
                | "AccessibleLive"
                | "CursorShape"
                | "PointerEventKind"
                | "PointerButton"
                | "ColorScheme"
                | "ApplicationState"
                | "SceneToneMap"
                | "FileDialogMode"
                | "MessageLevel"
                | "MessageButtons"
                | "CheckState"
                | "DialogRole"
                | "StandardButtonKind"
                | "SwipeSide"
                | "DragAction"
                | "EventResult"
                | "FocusReason"
                | "DrawerEdge"
                | "PopupPlacement"
                | "SelectionTarget"
                | "SelectionGesture"
        )
    {
        let Some(ty) = Type::parse(namespace) else {
            return fail(span, format!("unknown enum {namespace}"));
        };
        if !ty.enum_variants().contains(&name) {
            return fail(span, format!("unknown {namespace} value `{name}`"));
        }
        return Ok(Some(ir::Expr::literal(ty, name, span)));
    }
    Ok(None)
}

fn projection_base(
    base: &str,
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Option<ir::Expr>> {
    let base_reference = ast::Expr {
        kind: ExprKind::Reference(base.into()),
        span,
    };
    let record = match expression(&base_reference, scope, owner) {
        Ok(value)
            if matches!(
                value.ty,
                Type::Record(_)
                    | Type::Date
                    | Type::Time
                    | Type::Font
                    | Type::Image
                    | Type::KeyEvent
                    | Type::KeyModifiers
                    | Type::WheelEvent
                    | Type::PointerEvent
                    | Type::TouchPoint
                    | Type::Point2D
                    | Type::Point3D
                    | Type::Vector3D
                    | Type::Quaternion3D
                    | Type::Transform3D
                    | Type::RotationTrack3D
                    | Type::Hit3D
                    | Type::PhysicsContact3D
                    | Type::PhysicsHit3D
                    | Type::Bounds2D
                    | Type::ViewRay3D
                    | Type::ProjectedPoint3D
                    | Type::SurfaceAnchor3D
                    | Type::RenderStats3D
                    | Type::Instance3D
                    | Type::InstanceTable3D
                    | Type::TextureData2D
                    | Type::TextureData3D
                    | Type::Bounds3D
                    | Type::MeshAsset3D
                    | Type::MeshNode3D
                    | Type::MeshMaterial3D
                    | Type::WalkResult3D
                    | Type::Vector2D
            ) =>
        {
            Some(value)
        }
        Err(error)
            if base.split_once('.').is_some_and(|(item, _)| {
                matches!(scope.parameters.get(item), Some(Type::Record(_)))
            }) =>
        {
            return Err(error);
        }
        _ => None,
    };
    Ok(record)
}

fn project_field(
    s: &str,
    field: &str,
    record: ir::Expr,
    scope: &Scope<'_>,
    span: Span,
) -> Result<ir::Expr> {
    if record.ty == Type::Image {
        if !matches!(field, "width" | "height") {
            return fail(span, format!("image has no field `{field}`"));
        }
        return Ok(ir::Expr {
            value: field.into(),
            ..ir::Expr::operation("image_dimension", Type::Int, vec![record], span)
        });
    }
    if !matches!(record.ty, Type::Record(_)) {
        let Some((op, ty)) = record.ty.builtin_field(field) else {
            let owner = match record.ty {
                Type::Date => "Date".into(),
                Type::Time => "Time".into(),
                Type::Font => "Font".into(),
                _ => record.ty.name(),
            };
            return fail(span, format!("{owner} has no field `{field}`"));
        };
        return Ok(ir::Expr {
            value: field.into(),
            ..ir::Expr::operation(op, ty, vec![record], span)
        });
    }
    let Type::Record(name) = &record.ty else {
        unreachable!()
    };
    let schema = scope.records[name.as_ref()];
    if !schema.variants.is_empty() {
        return fail(span, format!("enum {name} does not expose record fields"));
    }
    let definition = schema
        .fields
        .iter()
        .find(|definition| definition.name == field)
        .ok_or_else(|| Diagnostic {
            span,
            message: format!("record `{name}` has no field `{field}`"),
        })?;
    scope.reference(span, s, s.split('.').count() - 1, definition.span, field);
    let ty = definition.ty.clone();
    Ok(ir::Expr {
        value: field.into(),
        ..ir::Expr::operation("get_field", ty, vec![record], span)
    })
}

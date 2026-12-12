use super::*;

pub(super) const FONT_FIELDS: &[(&str, Type)] = &[
    ("family", Type::String),
    ("size", Type::Length),
    ("weight", Type::Int),
    ("italic", Type::Bool),
];

pub(super) fn default(ty: Type, span: Span) -> ir::Expr {
    if ty == Type::Font {
        let fields = FONT_FIELDS
            .iter()
            .zip([r#""sans-serif""#, "16", "400", "false"])
            .map(|((_, ty), value)| ir::Expr::literal(ty.clone(), value, span))
            .collect();
        return ir::Expr::operation("make_font", ty, fields, span);
    }
    let civil = match ty {
        Type::Date => Some(("make_date", ["1970", "1", "1"])),
        Type::Time => Some(("make_time", ["0", "0", "0"])),
        _ => None,
    };
    if let Some((op, parts)) = civil {
        let parts = parts
            .into_iter()
            .map(|part| ir::Expr::literal(Type::Int, part, span))
            .collect();
        return ir::Expr::operation(op, ty, parts, span);
    }
    if ty == Type::StringList {
        return ir::Expr::operation("array", ty, vec![], span);
    }
    if let Some(op) = match ty {
        Type::IntList => Some("int_array"),
        Type::DateList => Some("date_array"),
        Type::Hit3DList => Some("hit3d_array"),
        Type::PhysicsContact3DList => Some("physics_contact3d_array"),
        Type::PhysicsHit3DList => Some("physics_hit3d_array"),
        _ => None,
    } {
        return ir::Expr::operation(op, ty, vec![], span);
    }
    if ty == Type::PointerButtons {
        return ir::Expr::operation("pointer_buttons", ty, vec![], span);
    }
    if matches!(ty, Type::RecordList(_)) {
        return ir::Expr::operation("record_array", ty, vec![], span);
    }
    if matches!(ty, Type::Record(_)) {
        return ir::Expr::operation("default_record", ty, vec![], span);
    }
    if ty == Type::StyledText {
        return ir::Expr::operation("markdown", ty, vec![], span);
    }
    if ty == Type::Image {
        return ir::Expr::operation("image_url", Type::Image, vec![], span);
    }
    if ty == Type::Brush {
        return ir::Expr::operation(
            "solid_brush",
            Type::Brush,
            vec![default(Type::Color, span)],
            span,
        );
    }
    let value = match &ty {
        Type::MeshNode3D | Type::MeshMaterial3D => "",
        Type::Bounds3D => "",
        Type::Instance3D
        | Type::InstanceTable3D
        | Type::TextureData2D
        | Type::TextureData3D
        | Type::MeshAsset3D
        | Type::RotationTrack3D => "",
        Type::Point2D | Type::Vector2D => "0 0",
        Type::Point3D | Type::Vector3D => "0 0 0",
        Type::Quaternion3D => "0 0 0 1",
        Type::Bounds2D
        | Type::ViewRay3D
        | Type::ProjectedPoint3D
        | Type::SurfaceAnchor3D
        | Type::RenderStats3D
        | Type::Hit3D
        | Type::WalkResult3D
        | Type::PhysicsWorld3D
        | Type::SceneModel3D
        | Type::PhysicsContact3D
        | Type::PhysicsHit3D => "",
        Type::Transform2D => "1 0 0 1 0 0",
        Type::Transform3D => "1 0 0 0 1 0 0 0 1 0 0 0",
        Type::String => "\"\"",
        Type::Bool => "false",
        Type::Color => "#00000000",
        Type::LogLevel => "info",
        Type::ImageFit => "contain",
        Type::ImageTileMode => "stretch",
        Type::ImageHorizontalAlignment | Type::ImageVerticalAlignment => "center",
        Type::ImageRendering => "smooth",
        Type::ButtonDisplay => "text-beside-icon",
        Type::LayoutAlignment => "stretch",
        Type::CrossAxisAlignment => "auto",
        Type::Orientation => "horizontal",
        Type::LayoutDirection => "left-to-right",
        Type::FlexboxLayoutDirection => "row",
        Type::FlexboxLayoutWrap => "wrap",
        Type::DialInputMode => "circular",
        Type::ScrollBarPolicy => "as-needed",
        Type::FlickDirection => "both",
        Type::FlickBoundsBehavior => "stop-at-bounds",
        Type::FlickBoundsMovement => "follow-bounds-behavior",
        Type::ScrollSnapMode => "none",
        Type::ScrollAlignment => "contain",
        Type::TextWrap => "word-wrap",
        Type::MouseSelectionMode => "characters",
        Type::InputValidity => "invalid",
        Type::TextHorizontalAlignment => "start",
        Type::TextVerticalAlignment => "top",
        Type::TextOverflow => "clip",
        Type::InputType => "text",
        Type::InputPurpose => "auto",
        Type::KeyboardCapitalization => "auto",
        Type::ReturnKey => "auto",
        Type::AccessibleLive => "off",
        Type::CursorShape => "auto",
        Type::ColorScheme => "system",
        Type::ApplicationState => "background",
        Type::SceneToneMap => "reinhard",
        Type::FileDialogMode => "open-file",
        Type::MessageLevel => "info",
        Type::MessageButtons => "ok",
        Type::CheckState => "unchecked",
        Type::DialogRole => "accept",
        Type::StandardButtonKind => "ok",
        Type::SwipeSide => "closed",
        Type::DragAction => "none",
        Type::KeyEvent
        | Type::KeyModifiers
        | Type::WheelEvent
        | Type::PointerEvent
        | Type::TouchPoint
        | Type::TouchPoints => "",
        Type::PointerEventKind => "cancel",
        Type::PointerButton => "primary",
        Type::EventResult => "reject",
        Type::FocusReason => "programmatic",
        Type::DrawerEdge => "left",
        Type::PopupPlacement => "below",
        Type::SelectionTarget => "rows",
        Type::SelectionGesture => "auto",
        _ => "0",
    };
    ir::Expr::literal(ty, value, span)
}

pub(super) fn expression_as(
    e: &ast::Expr,
    scope: &Scope<'_>,
    owner: &str,
    expected: Type,
) -> Result<ir::Expr> {
    if let ExprKind::Conditional { condition, yes, no } = &e.kind
        && (matches!(
            expected,
            Type::Brush
                | Type::PointerButtons
                | Type::TouchPoints
                | Type::IntList
                | Type::DateList
                | Type::Hit3DList
                | Type::PhysicsContact3DList
                | Type::PhysicsHit3DList
        ) || !expected.enum_variants().is_empty())
    {
        let condition = expression_as(condition, scope, owner, Type::Bool)?;
        let yes = expression_as(yes, scope, owner, expected.clone())?;
        let no = expression_as(no, scope, owner, expected.clone())?;
        return Ok(ir::Expr::operation(
            "select",
            expected,
            vec![condition, yes, no],
            e.span,
        ));
    }
    if let ExprKind::Match { selector, arms } = &e.kind {
        return match_enum(selector, arms, e.span, scope, owner, Some(expected));
    }
    if let ExprKind::Array(items) = &e.kind
        && let Type::RecordList(name) = &expected
    {
        let items = items
            .iter()
            .map(|item| expression_as(item, scope, owner, Type::Record(name.clone())))
            .collect::<Result<Vec<_>>>()?;
        return Ok(ir::Expr::operation("record_array", expected, items, e.span));
    }
    if let ExprKind::Array(items) = &e.kind
        && let Some((op, item_type)) = match expected {
            Type::IntList => Some(("int_array", Type::Int)),
            Type::DateList => Some(("date_array", Type::Date)),
            Type::Hit3DList => Some(("hit3d_array", Type::Hit3D)),
            Type::PhysicsContact3DList => Some(("physics_contact3d_array", Type::PhysicsContact3D)),
            Type::PhysicsHit3DList => Some(("physics_hit3d_array", Type::PhysicsHit3D)),
            _ => None,
        }
    {
        let items = items
            .iter()
            .map(|item| expression_as(item, scope, owner, item_type.clone()))
            .collect::<Result<Vec<_>>>()?;
        return Ok(ir::Expr::operation(op, expected, items, e.span));
    }
    if let ExprKind::Array(items) = &e.kind
        && expected == Type::PointerButtons
    {
        let items = items
            .iter()
            .map(|item| expression_as(item, scope, owner, Type::PointerButton))
            .collect::<Result<Vec<_>>>()?;
        return Ok(ir::Expr::operation(
            "pointer_buttons",
            expected,
            items,
            e.span,
        ));
    }
    if let ExprKind::Array(items) = &e.kind
        && items.is_empty()
        && expected == Type::TouchPoints
    {
        return Ok(ir::Expr::literal(Type::TouchPoints, "", e.span));
    }
    if let ExprKind::Reference(name) = &e.kind
        && expected.enum_variants().contains(&name.as_str())
        && !scope.parameters.contains_key(name)
        && scope.property(owner, name, false, e.span).is_err()
    {
        return Ok(ir::Expr::literal(expected, name, e.span));
    }
    coerce(expression(e, scope, owner)?, expected)
}

pub(super) fn coerce(e: ir::Expr, expected: Type) -> Result<ir::Expr> {
    let op = match (&e.ty, &expected) {
        (actual, expected) if actual == expected => return Ok(e),
        (Type::Int, Type::Float) => "cast",
        (Type::Color, Type::Brush) => "solid_brush",
        (Type::Percent, Type::Float) => "to_ratio",
        _ => {
            return fail(
                e.span,
                format!(
                    "type mismatch: expected {}, found {}",
                    expected.name(),
                    e.ty.name()
                ),
            );
        }
    };
    let span = e.span;
    Ok(ir::Expr::operation(op, expected, vec![e], span))
}

pub(super) fn gradient_stops(
    stops: &[ast::GradientStop],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Vec<ir::Expr>> {
    if stops.is_empty() {
        return fail(span, "a gradient requires at least one color stop");
    }
    let mut offsets = stops
        .iter()
        .map(|stop| {
            stop.position
                .as_deref()
                .map(|position| {
                    let offset = position
                        .parse::<f64>()
                        .ok()
                        .filter(|v| (0.0..=100.0).contains(v))
                        .ok_or_else(|| Diagnostic {
                            span: stop.span,
                            message: "gradient stop must be between 0% and 100%".into(),
                        })?;
                    Ok(offset / 100.0)
                })
                .transpose()
        })
        .collect::<Result<Vec<_>>>()?;
    offsets[0].get_or_insert(0.0);
    let last = offsets.len() - 1;
    offsets[last].get_or_insert(1.0);
    let mut start = 0;
    for end in 1..offsets.len() {
        let Some(to) = offsets[end] else {
            continue;
        };
        #[expect(
            clippy::expect_used,
            reason = "start is initialized to the first filled stop and advances only to a filled stop"
        )]
        let from = offsets[start].expect("gradient interpolation start");
        if to < from {
            return fail(
                stops[end].span,
                "gradient stop positions must be nondecreasing",
            );
        }
        let step = (to - from) / (end - start) as f64;
        for (i, offset) in offsets[start + 1..end].iter_mut().enumerate() {
            *offset = Some(from + step * (i + 1) as f64);
        }
        start = end;
    }
    stops
        .iter()
        .zip(offsets)
        .map(|(stop, offset)| {
            let color = coerce(expression(&stop.color, scope, owner)?, Type::Color)?;
            #[expect(
                clippy::expect_used,
                reason = "interpolation fills every stop between the two initialized endpoints"
            )]
            let offset = offset.expect("interpolated gradient offset");
            let offset = ir::Expr::literal(Type::Float, offset.to_string(), stop.span);
            Ok(ir::Expr::operation(
                "gradient_stop",
                Type::GradientStop,
                vec![color, offset],
                stop.span,
            ))
        })
        .collect()
}

pub(super) fn dynamic_member_name(expr: &ast::Expr) -> Result<String> {
    if let ExprKind::Literal {
        ty: Type::String,
        value,
    } = &expr.kind
    {
        return serde_json::from_str(value).map_err(|error| Diagnostic {
            span: expr.span,
            message: error.to_string(),
        });
    }
    fail(expr.span, "expected a literal component member name")
}

pub(super) fn string_literal_spelling(text: &str) -> String {
    serde_json::Value::String(text.into()).to_string()
}

fn numeric(t: &Type) -> bool {
    matches!(t, Type::Int | Type::Float)
}

pub(super) fn promote(a: ir::Expr, b: ir::Expr) -> Result<(ir::Expr, ir::Expr)> {
    match (&a.ty, &b.ty) {
        (Type::Float, Type::Int) => Ok((a, coerce(b, Type::Float)?)),
        (Type::Int, Type::Float) => Ok((coerce(a, Type::Float)?, b)),
        (Type::Brush, Type::Color) => Ok((a, coerce(b, Type::Brush)?)),
        (Type::Color, Type::Brush) => Ok((coerce(a, Type::Brush)?, b)),
        _ => Ok((a, b)),
    }
}

pub(super) fn stringify(e: ir::Expr, operation: &str) -> Result<ir::Expr> {
    match e.ty {
        Type::String => Ok(e),
        Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time => {
            let span = e.span;
            Ok(ir::Expr::operation(
                "stringify",
                Type::String,
                vec![e],
                span,
            ))
        }
        _ => fail(
            e.span,
            format!("{operation} accepts string, int, float, bool, Date or Time"),
        ),
    }
}

pub(super) fn binary(op: &str, a: ir::Expr, b: ir::Expr, span: Span) -> Result<ir::Expr> {
    if op == "+" && (a.ty == Type::String || b.ty == Type::String) {
        return Ok(ir::Expr {
            op: "binary".into(),
            value: op.into(),
            owner: None,
            ty: Type::String,
            args: vec![
                stringify(a, "string concatenation")?,
                stringify(b, "string concatenation")?,
            ],
            span,
        });
    }
    let (mut a, mut b) = promote(a, b)?;
    let ty = match op {
        "&&" | "||" if a.ty == Type::Bool && b.ty == Type::Bool => Type::Bool,
        "==" | "!=" if a.ty == b.ty => Type::Bool,
        "<" | "<=" | ">" | ">="
            if a.ty == b.ty
                && (numeric(&a.ty) || matches!(a.ty, Type::Length | Type::Date | Type::Time)) =>
        {
            Type::Bool
        }
        "+" if a.ty == Type::String && b.ty == Type::String => Type::String,
        "+" | "-" if a.ty == Type::Length && b.ty == Type::Length => Type::Length,
        "*" | "/" if a.ty == Type::Length && numeric(&b.ty) => {
            b = coerce(b, Type::Float)?;
            Type::Length
        }
        "*" if numeric(&a.ty) && b.ty == Type::Length => {
            a = coerce(a, Type::Float)?;
            Type::Length
        }
        "/" if a.ty == Type::Length && b.ty == Type::Length => Type::Float,
        "+" | "-" | "*" | "/" if numeric(&a.ty) && a.ty == b.ty => a.ty.clone(),
        "%" if a.ty == Type::Int && b.ty == Type::Int => Type::Int,
        _ => {
            return fail(
                span,
                format!(
                    "invalid operands to `{op}`: {} and {}",
                    a.ty.name(),
                    b.ty.name()
                ),
            );
        }
    };
    Ok(ir::Expr {
        op: "binary".into(),
        value: op.into(),
        owner: None,
        ty,
        args: vec![a, b],
        span,
    })
}

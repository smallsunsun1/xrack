use super::*;

pub(super) fn translation(
    id: &str,
    arguments: &[ast::RecordValue],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<ir::Expr> {
    let id = serde_json::from_str::<String>(id).map_err(|error| Diagnostic {
        span,
        message: format!("invalid translation ID: {error}"),
    })?;
    if !id.starts_with(|c: char| c.is_ascii_alphabetic())
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return fail(span, format!("invalid Fluent message ID `{id}`"));
    }
    let mut names = Vec::new();
    let mut args = Vec::new();
    for argument in arguments {
        if names.contains(&argument.name.as_str()) {
            return fail(
                argument.value.span,
                format!("duplicate translation argument `{}`", argument.name),
            );
        }
        let value = expression(&argument.value, scope, owner)?;
        if !matches!(value.ty, Type::String | Type::Int | Type::Float) {
            return fail(
                value.span,
                "translation arguments require string, int or float values",
            );
        }
        names.push(argument.name.as_str());
        args.push(value);
    }
    Ok(ir::Expr {
        value: serde_json::to_string(&(id, names)).map_err(|error| Diagnostic {
            span,
            message: error.to_string(),
        })?,
        ..ir::Expr::operation("translate", Type::String, args, span)
    })
}

pub(super) fn array(
    items: &[ast::Expr],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<ir::Expr> {
    let items = items
        .iter()
        .map(|item| expression(item, scope, owner))
        .collect::<Result<Vec<_>>>()?;
    let (op, ty, item_ty) = match items.first().map(|item| &item.ty) {
        Some(Type::PointerButton) => ("pointer_buttons", Type::PointerButtons, Type::PointerButton),
        Some(Type::Record(name)) => (
            "record_array",
            Type::RecordList(name.clone()),
            Type::Record(name.clone()),
        ),
        Some(Type::Int) => ("int_array", Type::IntList, Type::Int),
        Some(Type::Date) => ("date_array", Type::DateList, Type::Date),
        Some(Type::Hit3D) => ("hit3d_array", Type::Hit3DList, Type::Hit3D),
        Some(Type::PhysicsContact3D) => (
            "physics_contact3d_array",
            Type::PhysicsContact3DList,
            Type::PhysicsContact3D,
        ),
        Some(Type::PhysicsHit3D) => (
            "physics_hit3d_array",
            Type::PhysicsHit3DList,
            Type::PhysicsHit3D,
        ),
        _ => ("array", Type::StringList, Type::String),
    };
    let items = items
        .into_iter()
        .map(|item| coerce(item, item_ty.clone()))
        .collect::<Result<_>>()?;
    Ok(ir::Expr::operation(op, ty, items, span))
}

pub(super) fn record(
    name: &str,
    fields: &[ast::RecordValue],
    base: Option<&ast::Expr>,
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<ir::Expr> {
    if scope
        .records
        .get(name)
        .is_some_and(|record| !record.variants.is_empty())
    {
        return fail(span, "construct enum values with EnumName::Variant");
    }
    if scope.records.contains_key("ExternalComponentHandle")
        && (name == "ExternalComponentHandle"
            || name.strip_suffix("Handle").is_some_and(|base| {
                scope
                    .definitions
                    .is_some_and(|definitions| definitions.contains_key(base))
            }))
    {
        return fail(
            span,
            "component handles are returned by DynamicContainer mount methods",
        );
    }
    let builtin = match name {
        "Date" => Some((
            "make_date",
            Type::Date,
            &[
                ("year", Type::Int),
                ("month", Type::Int),
                ("day", Type::Int),
            ][..],
        )),
        "Time" => Some((
            "make_time",
            Type::Time,
            &[
                ("hour", Type::Int),
                ("minute", Type::Int),
                ("second", Type::Int),
            ][..],
        )),
        "Font" => Some(("make_font", Type::Font, FONT_FIELDS)),
        _ => None,
    };
    let schema = if let Some((_, _, fields)) = &builtin {
        fields.to_vec()
    } else {
        scope
            .records
            .get(name)
            .ok_or_else(|| Diagnostic {
                span,
                message: format!("unknown record `{name}`"),
            })?
            .fields
            .iter()
            .map(|field| (field.name.as_str(), field.ty.clone()))
            .collect()
    };
    if let Some(record) = scope.records.get(name) {
        scope.reference(span, "", 0, record.span, &record.name);
        for value in fields {
            if let Some(field) = record.fields.iter().find(|field| field.name == value.name) {
                scope.reference(value.span, &value.name, 0, field.span, &field.name);
            }
        }
    }
    let mut values = BTreeMap::new();
    for field in fields {
        if values.insert(field.name.as_str(), &field.value).is_some() {
            return fail(
                field.value.span,
                format!("duplicate record field `{}`", field.name),
            );
        }
    }
    if let Some(base) = base {
        if builtin.is_some() {
            return fail(base.span, "record updates require a struct type");
        }
        let ty = Type::Record(name.into());
        let mut args = fields
            .iter()
            .map(|field| {
                let (_, ty) = schema
                    .iter()
                    .find(|(name, _)| *name == field.name)
                    .ok_or_else(|| Diagnostic {
                        span: field.span,
                        message: format!("unknown record field `{}`", field.name),
                    })?;
                expression_as(&field.value, scope, owner, ty.clone())
            })
            .collect::<Result<Vec<_>>>()?;
        args.push(expression_as(base, scope, owner, ty.clone())?);
        return Ok(ir::Expr {
            value: fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>()
                .join(","),
            ..ir::Expr::operation("update_record", ty, args, span)
        });
    }
    let is_canvas_type = |name: &str, source_name: &str| {
        name == source_name
            || name
                .strip_prefix("XrImport")
                .and_then(|name| name.split_once('-'))
                .is_some_and(|(index, name)| index.parse::<usize>().is_ok() && name == source_name)
    };
    let canvas_source = is_canvas_type(name, "CanvasSnapshotSource");
    let args = schema
        .into_iter()
        .map(|(field, ty)| {
            if name == "Time" && !values.contains_key(field) {
                return Ok(ir::Expr::literal(Type::Int, "0", span));
            }
            if canvas_source && !values.contains_key(field) {
                let default_type = match field {
                    "item-bounds" => Some("CanvasSnapshotItemBounds"),
                    "layout-axes" => Some("CanvasSnapshotLayoutAxes"),
                    _ => None,
                };
                if let Type::Record(record) = &ty
                    && default_type.is_some_and(|name| is_canvas_type(record, name))
                {
                    return Ok(ir::Expr::operation("default_record", ty, vec![], span));
                }
            }
            let value = values.remove(field).ok_or_else(|| Diagnostic {
                span,
                message: format!("missing record field `{field}`"),
            })?;
            expression_as(value, scope, owner, ty)
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some((unknown, value)) = values.into_iter().next() {
        return fail(value.span, format!("unknown record field `{unknown}`"));
    }
    let (op, ty) = builtin
        .map(|(op, ty, _)| (op, ty))
        .unwrap_or_else(|| ("make_record", Type::Record(name.into())));
    Ok(ir::Expr::operation(op, ty, args, span))
}

pub(super) fn enum_value(
    name: &str,
    variant: &ast::EnumVariant,
    shape: &ast::EnumShape,
    fields: &[ast::RecordValue],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<ir::Expr> {
    let definition = scope
        .records
        .get(name)
        .filter(|record| !record.variants.is_empty())
        .ok_or_else(|| Diagnostic {
            span,
            message: format!("unknown enum {name}"),
        })?;
    let (index, declaration) = enum_variant(scope, definition, variant)?;
    scope.reference(span, "", 0, definition.span, &definition.name);
    if *shape != declaration.shape || fields.len() != declaration.fields.len() {
        return fail(
            variant.span,
            format!(
                "{} requires {} payload field(s) in the declared form",
                declaration.name,
                declaration.fields.len()
            ),
        );
    }
    let mut values = Vec::new();
    let mut used = BTreeSet::new();
    for field in fields {
        if !used.insert(field.name.as_str()) {
            return fail(
                field.span,
                format!("duplicate payload field {}", field.name),
            );
        }
        let target = declaration
            .fields
            .iter()
            .find(|target| target.name == field.name)
            .ok_or_else(|| Diagnostic {
                span: field.span,
                message: format!("unknown payload field {}", field.name),
            })?;
        if *shape == ast::EnumShape::Named {
            scope.reference(field.span, &field.name, 0, target.span, &field.name);
        }
        values.push(expression_as(
            &field.value,
            scope,
            owner,
            target.ty.clone(),
        )?);
    }
    let field_order = fields
        .iter()
        .map(|field| field.name.as_str())
        .collect::<Vec<_>>();
    Ok(ir::Expr {
        value: serde_json::to_string(&(index, field_order)).map_err(|error| Diagnostic {
            span,
            message: error.to_string(),
        })?,
        ..ir::Expr::operation("enum_construct", Type::Record(name.into()), values, span)
    })
}

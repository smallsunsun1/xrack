use super::*;

pub(super) fn enum_definition<'a>(
    scope: &Scope<'a>,
    selector: &ir::Expr,
) -> Result<&'a ast::RecordDef> {
    let definition = match &selector.ty {
        Type::Record(name) => scope.records.get(name.as_ref()).copied(),
        _ => None,
    };
    definition
        .filter(|record| !record.variants.is_empty())
        .ok_or_else(|| Diagnostic {
            span: selector.span,
            message: "match requires a user-defined enum".into(),
        })
}

pub(super) fn enum_variant<'a>(
    scope: &Scope<'_>,
    definition: &'a ast::RecordDef,
    name: &ast::EnumVariant,
) -> Result<(usize, &'a ast::EnumVariantDef)> {
    let result = definition
        .variants
        .iter()
        .enumerate()
        .find(|(_, decl)| decl.name == name.name)
        .ok_or_else(|| Diagnostic {
            span: name.span,
            message: format!("unknown {} variant {}", definition.name, name.name),
        })?;
    scope.reference(name.span, &name.name, 0, result.1.span, &name.name);
    Ok(result)
}

pub(super) fn enum_pattern_fields<'a>(
    scope: &Scope<'_>,
    variant: &'a ast::EnumVariantDef,
    pattern: &'a ast::EnumPattern,
) -> Result<Vec<(usize, &'a ast::RecordField, &'a ast::EnumPatternField)>> {
    if pattern.shape != variant.shape || pattern.fields.len() != variant.fields.len() {
        return fail(
            pattern.variant.span,
            format!(
                "pattern for {} must destructure {} payload field(s) in the declared form",
                variant.name,
                variant.fields.len()
            ),
        );
    }
    let mut field_names = BTreeSet::new();
    let mut bindings = BTreeSet::new();
    pattern
        .fields
        .iter()
        .map(|field| {
            if !field_names.insert(field.name.as_str()) {
                return fail(
                    field.span,
                    format!("duplicate enum pattern field {}", field.name),
                );
            }
            if field.binding != "_" {
                check_name(&field.binding, field.binding_span)?;
                if !bindings.insert(field.binding.as_str()) {
                    return fail(
                        field.binding_span,
                        format!("duplicate match binding {}", field.binding),
                    );
                }
            }
            let (index, declaration) = variant
                .fields
                .iter()
                .enumerate()
                .find(|(_, item)| item.name == field.name)
                .ok_or_else(|| Diagnostic {
                    span: field.span,
                    message: format!("unknown payload field {}", field.name),
                })?;
            if pattern.shape == ast::EnumShape::Named {
                scope.reference(field.span, &field.name, 0, declaration.span, &field.name);
            }
            Ok((index, declaration, field))
        })
        .collect()
}

pub(super) fn enum_case_name(span: Span, ordinal: usize) -> String {
    format!(
        "enum_{}_{}_{}_{ordinal}",
        span.source, span.line, span.column
    )
}

pub(super) fn enum_parameter(case: &str, index: usize, ty: Type, span: Span) -> ir::Expr {
    ir::Expr {
        value: format!("{case}_{index}"),
        ..ir::Expr::operation("enum_parameter", ty, Vec::new(), span)
    }
}

pub(super) fn enum_case(name: String, value: ir::Expr) -> ir::Expr {
    ir::Expr {
        op: "enum_case".into(),
        value: name,
        ty: value.ty.clone(),
        span: value.span,
        args: vec![value],
        owner: None,
    }
}

pub(super) fn bind_enum_local(
    scope: &mut Scope<'_>,
    field: &ast::EnumPatternField,
    value: ir::Expr,
) {
    scope
        .parameters
        .insert(field.binding.clone(), value.ty.clone());
    scope
        .parameter_sites
        .insert(field.binding.clone(), field.binding_span);
    scope.let_locals.remove(&field.binding);
    scope.loop_locals.remove(&field.binding);
    scope.enum_locals.insert(field.binding.clone(), value);
}

pub(super) fn match_enum(
    selector: &ast::Expr,
    arms: &[ast::MatchArm],
    span: Span,
    scope: &Scope<'_>,
    owner: &str,
    expected: Option<Type>,
) -> Result<ir::Expr> {
    let selector = expression(selector, scope, owner)?;
    let definition = enum_definition(scope, &selector)?;
    let mut branches = BTreeMap::new();
    for arm in arms {
        let (ordinal, variant) = enum_variant(scope, definition, &arm.pattern.variant)?;
        if branches.contains_key(&ordinal) {
            return fail(
                arm.pattern.variant.span,
                format!("duplicate match arm {}", variant.name),
            );
        }
        let name = enum_case_name(span, ordinal);
        let mut local = scope.clone();
        for (index, declaration, field) in enum_pattern_fields(scope, variant, &arm.pattern)? {
            if field.binding != "_" {
                let value =
                    enum_parameter(&name, index, declaration.ty.clone(), field.binding_span);
                bind_enum_local(&mut local, field, value);
            }
        }
        let value = match &expected {
            Some(ty) => expression_as(&arm.result, &local, owner, ty.clone())?,
            None => expression(&arm.result, &local, owner)?,
        };
        branches.insert(ordinal, (name, value));
    }
    for (ordinal, variant) in definition.variants.iter().enumerate() {
        if !branches.contains_key(&ordinal) {
            return fail(
                span,
                format!("non-exhaustive match, missing {}", variant.name),
            );
        }
    }
    let Some((_, first)) = branches.values().next() else {
        return fail(span, "match requires at least one arm");
    };
    let ty = if first.ty == Type::Int && branches.values().any(|(_, value)| value.ty == Type::Float)
    {
        Type::Float
    } else {
        first.ty.clone()
    };
    let mut arguments = vec![selector];
    for (_, (name, value)) in branches {
        arguments.push(enum_case(name, coerce(value, ty.clone())?));
    }
    Ok(ir::Expr::operation("enum_match", ty, arguments, span))
}

use super::*;

pub(super) fn custom_clipboard_paste(
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
) -> Result<Option<ir::ClipboardPaste>> {
    let target = members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == "clipboard-target" => Some(binding),
        _ => None,
    });
    let handler = members.iter().find_map(|member| match member {
        Member::Handler(handler) if handler.name == "clipboard-paste" => Some(handler),
        _ => None,
    });
    let (target, handler) = match (target, handler) {
        (None, None) => return Ok(None),
        (Some(target), Some(handler)) => (target, handler),
        (Some(target), None) => {
            return fail(
                target.span,
                "clipboard-target requires a clipboard-paste handler",
            );
        }
        (None, Some(handler)) => {
            return fail(handler.span, "clipboard-paste requires clipboard-target");
        }
    };
    let ExprKind::Literal {
        value,
        ty: Type::String,
    } = &target.value.kind
    else {
        return fail(
            target.span,
            "clipboard-target requires a constant property name",
        );
    };
    if target.two_way {
        return fail(
            target.span,
            "clipboard-target requires a constant property name",
        );
    }
    let name: String = serde_json::from_str(value).map_err(|error| Diagnostic {
        span: target.span,
        message: error.to_string(),
    })?;
    let Some(row) = &scope.repeat_source else {
        return fail(
            target.span,
            "clipboard-target requires a repeated table row",
        );
    };
    let declaration = scope.owners[owner].properties.get(name.as_str());
    let linked = members.iter().any(|member| {
        matches!(member, Member::Binding(binding)
        if binding.name == name && binding.two_way
        && matches!(&binding.value.kind, ExprKind::Reference(reference)
            if reference.split('.').next() == Some(row.item.as_str())))
    });
    let Some(declaration) =
        declaration.filter(|property| property.visibility == "in-out" && linked)
    else {
        return fail(
            target.span,
            "clipboard-target must name an in-out property linked to the current model row",
        );
    };
    let [text] = handler.parameters.as_slice() else {
        return fail(handler.span, "clipboard-paste expects one string parameter");
    };
    check_name(text, handler.span)?;
    if scope
        .parameters
        .keys()
        .any(|name| rust_name(name) == rust_name(text))
    {
        return fail(
            handler.span,
            "clipboard-paste parameter must differ from the row item and index",
        );
    }
    let Some(result) = handler
        .result
        .as_ref()
        .filter(|_| handler.statements.is_empty())
    else {
        return fail(
            handler.span,
            "clipboard-paste requires one pure result expression",
        );
    };
    let mut parser = scope.clone();
    parser.effects_allowed = false;
    parser.parameters.insert(text.clone(), Type::String);
    Rc::make_mut(&mut parser.owners).retain(|key, _| {
        let mut current = Some(key.as_str());
        while let Some(key) = current {
            let element = &scope.owners[key];
            if element.repeated {
                return false;
            }
            current = element.parent.as_deref();
        }
        true
    });
    let result = expression(result, &parser, "root")?;
    let schema = match &result.ty {
        Type::Record(name) => scope.records.get(name.as_ref()).copied(),
        _ => None,
    };
    if !schema.is_some_and(|record| {
        record.fields.len() == 2
            && record
                .fields
                .iter()
                .any(|field| field.name == "accepted" && field.ty == Type::Bool)
            && record
                .fields
                .iter()
                .any(|field| field.name == "value" && field.ty == declaration.ty)
    }) {
        return fail(
            result.span,
            format!(
                "clipboard-paste must return a record with accepted: bool and value: {}",
                declaration.ty.name()
            ),
        );
    }
    Ok(Some(ir::ClipboardPaste {
        target: name,
        text_parameter: text.clone(),
        result,
        span: handler.span,
    }))
}

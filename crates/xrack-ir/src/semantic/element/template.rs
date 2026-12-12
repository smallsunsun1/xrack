//! Validate and prepare the lexical scope of a repeated element.
use super::super::{
    ExprKind, LOADER_REPEAT_ITEM, LoweredMember, Member, RepeatSource, Result, RowTemplate, Scope,
    Span, Type, ast, check_name, expression, fail, row_editor_type, rust_name, validate_template,
};

pub(super) enum RepeatKind {
    VirtualDelegate,
    Instance,
    Element,
}

pub(super) fn repeat_scope<'a, 'scope>(
    scope: &Scope<'scope>,
    (kind, id, span): (&'a str, Option<&'a str>, Span),
    members: &'a [Member],
    owner: &str,
    repeat: &ast::Repeat,
    template_kind: RepeatKind,
    lowered: &mut Vec<LoweredMember<'a>>,
) -> Result<Scope<'scope>> {
    if matches!(template_kind, RepeatKind::VirtualDelegate) {
        if id.is_some()
            || members.iter().any(|member| match member {
                Member::Binding(_)
                | Member::Animation(_)
                | Member::States(_)
                | Member::Handler(_) => false,
                Member::Element(part)
                    if kind == "Switch"
                        && matches!(part.ty.as_str(), "ToggleIndicator" | "SwitchThumb") =>
                {
                    part.id.is_some()
                        || part.repeat.is_some()
                        || part.condition.is_some()
                        || part.members.iter().any(|member| {
                            !matches!(
                                member,
                                Member::Binding(_) | Member::Animation(_) | Member::States(_)
                            )
                        })
                }
                _ => true,
            })
        {
            return fail(
                span,
                "virtual item delegates require an anonymous template with only supported visual parts",
            );
        }
        if matches!(kind, "CheckBox" | "Switch")
            && !members.iter().any(|member| {
                matches!(member, Member::Binding(binding)
                    if binding.two_way && row_editor_type(kind, &binding.name).is_some())
            })
        {
            return fail(
                span,
                "a virtual toggle delegate requires a two-way binding to a writable row field",
            );
        }
    } else if matches!(template_kind, RepeatKind::Element) {
        validate_template(
            kind,
            id,
            members,
            span,
            kind == "TreeRow",
            matches!(
                kind,
                "TableRow" | "TreeRow" | "TabButton" | "SwipePage" | "Tab" | "StackItem"
            ),
        )?;
    }
    let loader_candidate = repeat.item == LOADER_REPEAT_ITEM
        && scope.owners[owner].parent.as_deref().is_some_and(|parent| {
            matches!(scope.owners[parent].kind.as_str(), "Loader" | "Loader3D")
        });
    if !loader_candidate {
        check_name(&repeat.item, span)?;
    }
    if let Some(index) = &repeat.index {
        check_name(index, span)?;
        if rust_name(index) == rust_name(&repeat.item) {
            return fail(span, "repeat item and index must have different names");
        }
    }
    let parent = scope.owners[owner]
        .placement
        .and_then(|placement| placement.caller.as_ref().map(|caller| caller.1.as_str()))
        .or_else(|| scope.lexical_parent(owner))
        .unwrap_or("root");
    let parent = if loader_candidate {
        scope.owners[owner].parent.as_deref().unwrap_or(parent)
    } else {
        parent
    };
    let model = expression(&repeat.model, scope, parent)?;
    if kind == "TreeRow" {
        if !matches!(model.ty, Type::RecordList(_)) {
            return fail(model.span, "TreeRow requires a record list model");
        }
        for role in ["key", "parent-key"] {
            if !members.iter().any(|member| matches!(member, Member::Binding(binding)
                    if binding.name == role && !binding.two_way && matches!(&binding.value.kind, ExprKind::Reference(reference)
                        if reference.split_once('.').is_some_and(|(item, _)| item == repeat.item))))
                {
                    return fail(span, format!("TreeRow {role} requires an integer field of the repeated record"));
                }
        }
    }
    let Some(item_type) = model.ty.repeat_item() else {
        return fail(model.span, "repeat expects an integer or a list model");
    };
    let mut template = scope.clone();
    template.row_template = match kind {
        "TableRow" => Some(RowTemplate::Table),
        "TreeRow" => Some(RowTemplate::Tree),
        _ if matches!(template_kind, RepeatKind::VirtualDelegate) => Some(RowTemplate::List),
        _ => None,
    };
    template.repeat_source = Some(RepeatSource {
        item: repeat.item.clone(),
        owner: parent.into(),
        property: match &repeat.model.kind {
            ExprKind::Reference(reference) if model.op == "read" => {
                Some((reference.clone(), repeat.model.span))
            }
            _ => None,
        },
    });
    template.writable_row = match &repeat.model.kind {
        ExprKind::Reference(reference)
            if template.row_template.is_some()
                && model.op == "read"
                && matches!(model.ty, Type::StringList | Type::RecordList(_))
                && scope.property(parent, reference, true, model.span).is_ok() =>
        {
            Some(repeat.item.clone())
        }
        _ => None,
    };
    if !loader_candidate {
        template.parameters.insert(repeat.item.clone(), item_type);
        template.slot_aliases.remove(&repeat.item);
        template.enum_locals.remove(&repeat.item);
    }
    if template.references.is_some() {
        if !loader_candidate {
            template
                .parameter_sites
                .insert(repeat.item.clone(), repeat.item_span);
        }
        if let Some(index) = &repeat.index {
            template
                .parameter_sites
                .insert(index.clone(), repeat.index_span);
        }
    }
    if let Some(index) = &repeat.index {
        template.parameters.insert(index.clone(), Type::Int);
        template.slot_aliases.remove(index);
        template.enum_locals.remove(index);
    }
    lowered.push(LoweredMember::Repeat {
        model,
        item: repeat.item.clone(),
        index: repeat.index.clone(),
    });
    Ok(template)
}

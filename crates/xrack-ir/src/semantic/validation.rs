use super::*;

pub(super) fn key(e: &ast::Element, parent: &str, index: usize) -> String {
    if let Some(placement) = &e.placement_scope {
        return placement.key.clone();
    }
    match &e.id {
        Some(id) => id.clone(),
        None => format!("__{parent}_{index}"),
    }
}

pub(super) fn check_element_type(
    definitions: &BTreeMap<&str, &ast::Component>,
    element: &ast::Element,
) -> Result<()> {
    if !is_builtin(&element.ty) && !definitions.contains_key(element.ty.as_str()) {
        return Err(Diagnostic::unknown_component(
            element.type_span,
            &element.ty,
            format!("unknown element or component `{}`", element.ty),
        ));
    }
    Ok(())
}

pub(super) fn contains_element<'a>(
    kind: &'a str,
    members: &'a [Member],
    definitions: &BTreeMap<&str, &'a ast::Component>,
    visited: &mut BTreeSet<&'a str>,
    matches_kind: impl Fn(&str) -> bool + Copy,
) -> bool {
    if matches_kind(kind) {
        return true;
    }
    if let Some(component) = definitions.get(kind)
        && !is_builtin(kind)
        && visited.insert(kind)
        && contains_element(
            &component.base,
            &component.members,
            definitions,
            visited,
            matches_kind,
        )
    {
        return true;
    }
    members.iter().any(|member| {
        matches!(member, Member::Element(child)
        if contains_element(&child.ty, &child.members, definitions, visited, matches_kind))
    })
}

pub(super) fn validate_table(kind: &str, members: &[Member], span: Span) -> Result<()> {
    let standard = kind == "StandardTableView";
    let column_model = standard
        .then(|| named_binding(members, "columns-model"))
        .flatten();
    let mut columns = 0;
    let mut row = None;
    for element in members.iter().filter_map(|member| match member {
        Member::Element(element) if !nonvisual_element(&element.ty) => Some(element),
        _ => None,
    }) {
        match element.ty.as_str() {
            "EmptyState" | "SelectionStartHandle" | "SelectionEndHandle" => {}
            "TableColumn" if element.repeat.is_none() && element.condition.is_none() => {
                // Header artwork is a single visual root. The table keeps
                // ownership of selection, sorting and resize gestures.
                validate_visual_template("TableColumn", &element.members)?;
                if element
                    .members
                    .iter()
                    .filter(|member| matches!(member, Member::Element(_)))
                    .count()
                    > 1
                {
                    return fail(element.span, "TableColumn accepts one visual header root");
                }
                if !standard && element.members.iter().any(|member| {
                    matches!(member, Member::Binding(binding) if binding.name == "field")
                }) {
                    return fail(element.span, "TableColumn.field requires StandardTableView");
                }
                if !standard && element.members.iter().any(|member| {
                    matches!(member, Member::Binding(binding) if binding.name == "editable")
                }) {
                    return fail(element.span, "TableColumn.editable requires StandardTableView");
                }
                columns += 1;
            }
            "TableRow"
                if !standard
                    && row.is_none()
                    && element.repeat.is_some()
                    && element.condition.is_none() =>
            {
                row = Some(element);
            }
            _ => {
                if standard {
                    return fail(
                        element.span,
                        "StandardTableView accepts static TableColumn children",
                    );
                }
                return fail(
                    element.span,
                    "TableView requires static TableColumn children and one repeated TableRow",
                );
            }
        }
    }
    if standard {
        if let Some(model) = column_model {
            if columns != 0 {
                return fail(
                    model.span,
                    "columns-model cannot be combined with TableColumn children",
                );
            }
            if model.two_way {
                return fail(model.span, "columns-model takes a one-way model binding");
            }
            if let Some(binding) = named_binding(members, "movable-columns") {
                return fail(
                    binding.span,
                    "reorder columns-model directly to change column order",
                );
            }
        }
        if (columns == 0 && column_model.is_none())
            || !members
                .iter()
                .any(|member| matches!(member, Member::Binding(binding) if binding.name == "model"))
        {
            return fail(
                span,
                "StandardTableView requires a record model and at least one TableColumn",
            );
        }
        return Ok(());
    }
    let Some(row) = row.filter(|_| columns > 0) else {
        return fail(
            span,
            "TableView requires at least one TableColumn and one repeated TableRow",
        );
    };
    let cells = row.members.iter().filter_map(|member| match member {
        Member::Element(cell) => Some(cell),
        _ => None,
    });
    if cells.clone().count() != columns || cells.into_iter().any(|cell| cell.repeat.is_some()) {
        return fail(row.span, "TableRow requires one cell element per column");
    }
    fn parsers(members: &[Member]) -> usize {
        members
            .iter()
            .map(|member| match member {
                Member::Handler(handler) if handler.name == "clipboard-paste" => 1,
                Member::Element(element) => parsers(&element.members),
                _ => 0,
            })
            .sum()
    }
    for member in &row.members {
        if let Member::Element(cell) = member
            && parsers(&cell.members) > 1
        {
            return fail(
                cell.span,
                "each table column accepts only one clipboard-paste handler",
            );
        }
    }
    Ok(())
}

pub(super) fn swipe_slot(kind: &str) -> bool {
    matches!(kind, "SwipeContent" | "SwipeLeft" | "SwipeRight")
}

pub fn nonvisual_element(kind: &str) -> bool {
    item_nonvisual_element(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub fn item_nonvisual_element(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Action
            | ItemKind::ActionGroup
            | ItemKind::ButtonGroup
            | ItemKind::Timer
            | ItemKind::FrameAnimation
            | ItemKind::GameClock
            | ItemKind::SoundEffect
            | ItemKind::MeshLoader3D
            | ItemKind::Repeater3D
            | ItemKind::Loader3D
            | ItemKind::SecondaryWindow
    ) || item_native_dialog(kind)
}

pub(super) fn exclusive_binding(members: &[Member]) -> Option<&ast::Binding> {
    named_binding(members, "exclusive")
}

pub(super) fn named_binding<'a>(members: &'a [Member], name: &str) -> Option<&'a ast::Binding> {
    members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == name => Some(binding),
        _ => None,
    })
}

pub(super) fn non_exclusive_group(members: &[Member]) -> bool {
    exclusive_binding(members).is_some_and(|binding| {
        matches!(&binding.value.kind,
        ExprKind::Literal { value, ty: Type::Bool } if value == "false")
    })
}

pub(super) fn native_dialog(kind: &str) -> bool {
    item_native_dialog(ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")))
}

pub(super) fn item_native_dialog(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::FileDialog | ItemKind::MessageDialog)
}

pub fn native_dialog_property(kind: &str, name: &str) -> Option<Type> {
    match (kind, name) {
        ("FileDialog" | "MessageDialog", "pending") => Some(Type::Bool),
        ("FileDialog", "selected-file") => Some(Type::String),
        ("FileDialog", "selected-files") => Some(Type::StringList),
        _ => None,
    }
}

pub(super) fn validate_swipe_delegate(members: &[Member], span: Span) -> Result<()> {
    let mut slots = BTreeSet::new();
    for member in members {
        let Member::Element(element) = member else {
            continue;
        };
        if nonvisual_element(&element.ty) {
            continue;
        }
        if !swipe_slot(&element.ty) || element.condition.is_some() || element.repeat.is_some() {
            return fail(
                element.span,
                "SwipeDelegate requires static SwipeContent, SwipeLeft or SwipeRight slots",
            );
        }
        if !slots.insert(element.ty.as_str()) {
            return fail(element.span, format!("duplicate {} slot", element.ty));
        }
    }
    if slots.len() < 2 || !slots.contains("SwipeContent") {
        return fail(
            span,
            "SwipeDelegate requires SwipeContent and at least one action slot",
        );
    }
    Ok(())
}

use super::*;

pub(super) fn record_combo(
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
) -> Result<Option<RecordCombo>> {
    let kind = &scope.owners[owner].kind;
    let binding = |name| {
        members.iter().find_map(|member| match member {
            Member::Binding(binding) if binding.name == name => Some(binding),
            _ => None,
        })
    };
    let text_role = binding("text-role");
    let value_role = binding("value-role");
    let enabled_role = binding("enabled-role");
    let model = binding("model")
        .map(|model| expression(&model.value, scope, owner))
        .transpose()?;
    let Some(model) = model else {
        if let Some(role) = text_role.or(value_role).or(enabled_role) {
            return fail(role.span, format!("{kind} roles require a record model"));
        }
        return Ok(None);
    };
    let Type::RecordList(name) = &model.ty else {
        if let Some(role) = text_role.or(value_role).or(enabled_role) {
            return fail(role.span, format!("{kind} roles require a record model"));
        }
        if model.ty != Type::StringList {
            return fail(
                model.span,
                format!("{kind} requires [string] or a record list"),
            );
        }
        return Ok(None);
    };
    let role_name = |role: &ast::Binding| {
        if let ExprKind::Literal {
            value,
            ty: Type::String,
        } = &role.value.kind
            && !role.two_way
        {
            return serde_json::from_str::<String>(value).map_err(|error| Diagnostic {
                span: role.span,
                message: error.to_string(),
            });
        }
        fail(
            role.span,
            format!("{kind} {} requires a constant string field name", role.name),
        )
    };
    let text = text_role
        .map(role_name)
        .transpose()?
        .unwrap_or_else(|| "text".into());
    let value = value_role
        .map(role_name)
        .transpose()?
        .unwrap_or_else(|| text.clone());
    if let Some(role) = enabled_role {
        let field = role_name(role)?;
        if record_field_type(&scope.records, name, &field) != Some(Type::Bool) {
            return fail(
                role.span,
                format!("{kind} enabled-role requires a bool field named `{field}`"),
            );
        }
    }
    if record_field_type(&scope.records, name, &text) != Some(Type::String) {
        return fail(
            model.span,
            format!("{kind} text-role requires a string field named `{text}`"),
        );
    }
    let Some(value_type) = record_field_type(&scope.records, name, &value) else {
        return fail(
            model.span,
            format!("{kind} value-role has no record field named `{value}`"),
        );
    };
    if !matches!(
        value_type,
        Type::String | Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time
    ) {
        return fail(
            model.span,
            format!("{kind} value-role requires a string, int, float, bool, Date or Time field"),
        );
    }
    Ok(Some(RecordCombo { model, value_type }))
}

pub(super) fn standard_list_role(members: &[Member]) -> Result<Option<String>> {
    let Some(role) = members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == "text-role" => Some(binding),
        _ => None,
    }) else {
        return Ok(None);
    };
    if !members
        .iter()
        .any(|member| matches!(member, Member::Binding(binding) if binding.name == "model"))
    {
        return fail(
            role.span,
            "StandardListView text-role requires a record model",
        );
    }
    match &role.value.kind {
        ExprKind::Literal {
            value,
            ty: Type::String,
        } if !role.two_way => serde_json::from_str(value)
            .map(Some)
            .map_err(|error| Diagnostic {
                span: role.span,
                message: error.to_string(),
            }),
        _ => fail(
            role.span,
            "StandardListView text-role requires a constant string field name",
        ),
    }
}

pub(super) fn check_view_record_field(
    kind: &str,
    members: &[Member],
    scope: &Scope<'_>,
    owner: &str,
    property: &str,
    expected: Type,
) -> Result<()> {
    let Some(role) = members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == property => Some(binding),
        _ => None,
    }) else {
        return Ok(());
    };
    let ExprKind::Literal {
        value,
        ty: Type::String,
    } = &role.value.kind
    else {
        return fail(
            role.span,
            format!("{property} requires a constant string field name"),
        );
    };
    if role.two_way {
        return fail(
            role.span,
            format!("{property} requires a constant string field name"),
        );
    }
    let name: String = serde_json::from_str(value).map_err(|error| Diagnostic {
        span: role.span,
        message: error.to_string(),
    })?;
    let model = if matches!(kind, "StandardListView" | "StandardTableView") {
        members.iter().find_map(|member| match member {
            Member::Binding(binding) if binding.name == "model" => Some(&binding.value),
            _ => None,
        })
    } else {
        members.iter().find_map(|member| match member {
            Member::Element(element) => element.repeat.as_ref().map(|repeat| &repeat.model),
            _ => None,
        })
    };
    let Some(model) = model else {
        return fail(role.span, format!("{property} requires a record model"));
    };
    let Type::RecordList(record) = expression(model, scope, owner)?.ty else {
        return fail(role.span, format!("{property} requires a record model"));
    };
    if record_field_type(&scope.records, &record, &name) != Some(expected.clone()) {
        return fail(
            role.span,
            format!(
                "{property} requires a {} field named `{name}`",
                expected.name()
            ),
        );
    }
    Ok(())
}

pub(super) fn collect_table_column_fields(
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
    parent: &str,
    fields: &mut Vec<String>,
) {
    let Some(schema) = records
        .get(record)
        .filter(|schema| schema.variants.is_empty())
    else {
        return;
    };
    for field in &schema.fields {
        let path = format!("{parent}{}", field.name);
        match &field.ty {
            Type::Record(nested) => {
                collect_table_column_fields(records, nested, &format!("{path}."), fields)
            }
            Type::String | Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time => {
                fields.push(path)
            }
            _ => {}
        }
    }
}

pub(super) fn lower_model_columns(
    binding: &ast::Binding,
    row: &str,
    scope: &Scope<'_>,
    owner: &str,
    lowered: &mut Vec<LoweredMember>,
) -> Result<bool> {
    let span = binding.span;
    let model = expression(&binding.value, scope, owner)?;
    let Type::RecordList(descriptor) = &model.ty else {
        return fail(span, "columns-model requires a record list");
    };
    let Some(schema) = scope.records.get(descriptor.as_ref()) else {
        return fail(span, "columns-model requires a record schema");
    };
    let has = |name: &str| schema.fields.iter().any(|field| field.name == name);
    let required = [("field", Type::String), ("title", Type::String)];
    let optional = [
        ("width", Type::Length),
        ("preferred-width", Type::Length),
        ("min-width", Type::Length),
        ("max-width", Type::Length),
        ("visible", Type::Bool),
        ("editable", Type::Bool),
        ("sortable", Type::Bool),
        ("resizable", Type::Bool),
    ];
    for (name, expected) in required
        .iter()
        .chain(optional.iter().filter(|(name, _)| has(name)))
    {
        if record_field_type(&scope.records, descriptor, name) != Some(expected.clone()) {
            return fail(
                span,
                format!(
                    "columns-model requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }

    let mut fields = Vec::new();
    collect_table_column_fields(&scope.records, row, "", &mut fields);
    if fields.is_empty() {
        return fail(
            span,
            "columns-model requires at least one displayable row field",
        );
    }
    let literal =
        |value: &str| ir::Expr::literal(Type::String, string_literal_spelling(value), span);
    let entry_type = Type::Record(descriptor.clone());
    let editable = has("editable");
    let mut names: BTreeSet<_> = scope.owners[owner]
        .properties
        .keys()
        .chain(scope.owners[owner].callbacks.keys())
        .map(|name| rust_name(name))
        .collect();
    let mut unique = |mut name: String| {
        while !names.insert(rust_name(&name)) {
            name.push_str("-generated");
        }
        name
    };
    let cache = |name: &str, init: ir::Expr, lowered: &mut Vec<_>| {
        let ty = init.ty.clone();
        lowered.push(LoweredMember::Property(ir::Property {
            mode: ast::PropertyMode::Formula,
            name: name.into(),
            ty: ty.clone(),
            visibility: "private".into(),
            init,
            alias: false,
            composed_body: false,
            span,
        }));
        ty
    };
    let read_property = |owner: &str, name: &str, ty| {
        ir::Expr::read(
            ir::PropertyRef {
                owner: owner.into(),
                name: name.into(),
            },
            ty,
            span,
        )
    };
    let model_name = unique("xrack-columns-model".into());
    let model = read_property(owner, &model_name, cache(&model_name, model, lowered));
    for (index, field) in fields.into_iter().enumerate() {
        let column = format!("__{owner}_model_column_{index}");
        let rank = ir::Expr {
            value: "field".into(),
            ..ir::Expr::operation(
                "model_index_of",
                Type::Int,
                vec![model.clone(), literal(&field)],
                span,
            )
        };
        let rank_name = unique(format!("xrack-column-{index}-rank"));
        let rank = read_property(owner, &rank_name, cache(&rank_name, rank, lowered));
        let entry = ir::Expr::operation(
            "model_at",
            entry_type.clone(),
            vec![
                model.clone(),
                rank.clone(),
                default(entry_type.clone(), span),
            ],
            span,
        );
        let entry_name = unique(format!("xrack-column-{index}-entry"));
        let entry = read_property(owner, &entry_name, cache(&entry_name, entry, lowered));
        let read = |name: &str, ty| ir::Expr {
            value: name.into(),
            ..ir::Expr::operation("get_field", ty, vec![entry.clone()], span)
        };
        let present = binary(
            ">=",
            rank.clone(),
            ir::Expr::literal(Type::Int, "0", span),
            span,
        )?;
        let visible = if has("visible") {
            binary("&&", present.clone(), read("visible", Type::Bool), span)?
        } else {
            present.clone()
        };
        lowered.push(LoweredMember::BeginElement {
            kind: LoweredElementKind::Builtin(ItemKind::TableColumn),
            layout_target: None,
            nonvisual: false,
            delegate: None,
            id: None,
            key: column.clone(),
            span,
        });
        for (name, value) in [
            ("field", literal(&field)),
            ("title", read("title", Type::String)),
            ("visible", visible.clone()),
            ("__column-rank", rank),
        ] {
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: false,
                name: name.into(),
                value,
                span,
            }));
        }
        for (name, ty) in optional
            .iter()
            .filter(|(name, _)| *name != "visible" && has(name))
        {
            let value = if matches!(*name, "editable" | "sortable" | "resizable") {
                binary("&&", visible.clone(), read(name, ty.clone()), span)?
            } else {
                read(name, ty.clone())
            };
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: false,
                name: (*name).into(),
                value,
                span,
            }));
        }
        lowered.push(LoweredMember::EndElement);
    }
    Ok(editable)
}

pub(super) fn check_standard_column(
    column: &ast::Element,
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
) -> Result<()> {
    let Some(field) = column.members.iter().find_map(|member| match member {
        Member::Binding(binding) if binding.name == "field" => Some(binding),
        _ => None,
    }) else {
        return fail(column.span, "StandardTableView column requires a field");
    };
    check_table_display_field(field, records, record, "TableColumn.field")
}

pub(super) fn check_table_display_field(
    field: &ast::Binding,
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
    role: &str,
) -> Result<()> {
    let ExprKind::Literal {
        value,
        ty: Type::String,
    } = &field.value.kind
    else {
        return fail(
            field.span,
            format!("{role} requires a constant string field name"),
        );
    };
    let name: String = serde_json::from_str(value).map_err(|error| Diagnostic {
        span: field.span,
        message: error.to_string(),
    })?;
    let Some(field_type) = record_field_type(records, record, &name) else {
        return fail(
            field.span,
            format!("record `{record}` has no field `{name}`"),
        );
    };
    if !matches!(
        field_type,
        Type::String | Type::Int | Type::Float | Type::Bool | Type::Date | Type::Time
    ) {
        return fail(
            field.span,
            format!("{role} `{name}` requires a string, int, float, bool, Date or Time field"),
        );
    }
    Ok(())
}

pub(super) fn is_record_projection(mut value: &ir::Expr, item: &str) -> bool {
    while value.op == "get_field" {
        value = &value.args[0];
    }
    value.op == "param" && value.value == item
}

fn row_editor_binding(kind: &str) -> Option<(&'static str, Type)> {
    match kind {
        "SpinBox" => Some(("value", Type::Int)),
        "Slider" | "Dial" | "DoubleSpinBox" => Some(("value", Type::Float)),
        "CheckBox" | "Switch" => Some(("checked", Type::Bool)),
        _ => None,
    }
}

pub fn day_cell_inputs() -> [(&'static str, Type); 12] {
    [
        ("cell-date", Type::Date),
        ("cell-index", Type::Int),
        ("cell-weekday", Type::Int),
        ("cell-week", Type::Int),
        ("cell-week-year", Type::Int),
        ("cell-selected", Type::Bool),
        ("cell-today", Type::Bool),
        ("cell-in-month", Type::Bool),
        ("cell-enabled", Type::Bool),
        ("cell-in-range", Type::Bool),
        ("cell-range-start", Type::Bool),
        ("cell-range-end", Type::Bool),
    ]
}

pub fn split_handle_inputs() -> [(&'static str, Type); 4] {
    [
        ("handle-index", Type::Int),
        ("handle-orientation", Type::Orientation),
        ("handle-hovered", Type::Bool),
        ("handle-pressed", Type::Bool),
    ]
}

pub fn section_header_inputs() -> [(&'static str, Type); 4] {
    [
        ("section-label", Type::String),
        ("section-first-index", Type::Int),
        ("section-count", Type::Int),
        ("section-pinned", Type::Bool),
    ]
}

pub fn combo_option_inputs() -> [(&'static str, Type); 5] {
    [
        ("option-text", Type::String),
        ("option-index", Type::Int),
        ("option-enabled", Type::Bool),
        ("option-selected", Type::Bool),
        ("option-highlighted", Type::Bool),
    ]
}

pub fn tumbler_option_inputs() -> [(&'static str, Type); 5] {
    [
        ("option-text", Type::String),
        ("option-index", Type::Int),
        ("option-enabled", Type::Bool),
        ("option-selected", Type::Bool),
        ("option-displacement", Type::Float),
    ]
}

pub fn visual_template_inputs(kind: &str) -> Option<Vec<(&'static str, Type)>> {
    ItemKind::from_name(kind).and_then(item_visual_template_inputs)
}

pub fn item_visual_template_inputs(kind: ItemKind) -> Option<Vec<(&'static str, Type)>> {
    Some(match kind {
        ItemKind::DayCell => day_cell_inputs().to_vec(),
        ItemKind::SplitHandle => split_handle_inputs().to_vec(),
        ItemKind::SectionHeader => section_header_inputs().to_vec(),
        ItemKind::ComboOption => combo_option_inputs().to_vec(),
        ItemKind::TumblerOption => tumbler_option_inputs().to_vec(),
        ItemKind::PathViewOption => tumbler_option_inputs()
            .into_iter()
            .chain([("option-progress", Type::Float)])
            .collect(),
        _ => return None,
    })
}

/// Passive subtrees used as artwork in controls and table headings.
pub fn visual_template_item(kind: &str) -> bool {
    matches!(
        ItemKind::from_name(kind),
        Some(
            ItemKind::Rectangle
                | ItemKind::Text
                | ItemKind::Label
                | ItemKind::Image
                | ItemKind::Sprite2D
                | ItemKind::Path
                | ItemKind::StyledText
                | ItemKind::GridLayout
                | ItemKind::Row
                | ItemKind::FlowLayout
                | ItemKind::FlexboxLayout
                | ItemKind::VerticalBox
                | ItemKind::HorizontalBox
                | ItemKind::VerticalLayout
                | ItemKind::HorizontalLayout
        )
    )
}

pub(super) fn validate_visual_template(kind: &str, members: &[Member]) -> Result<()> {
    for member in members {
        match member {
            Member::Binding(binding) if !binding.two_way => {}
            Member::Element(element)
                if element.id.is_none()
                    && element.repeat.is_none()
                    && visual_template_item(&element.ty) =>
            {
                validate_visual_template(kind, &element.members)?;
            }
            _ => {
                return fail(
                    member.span(),
                    format!("{kind} accepts visual elements and read-only bindings"),
                );
            }
        }
    }
    Ok(())
}

pub(super) fn row_editor_type(kind: &str, name: &str) -> Option<Type> {
    if (kind, name) == ("CheckBox", "check-state") {
        Some(Type::CheckState)
    } else {
        row_editor_binding(kind)
            .filter(|(property, _)| *property == name)
            .map(|(_, ty)| ty)
    }
}

pub(super) fn validate_template(
    kind: &str,
    id: Option<&str>,
    members: &[Member],
    span: Span,
    tree: bool,
    allow_delegate: bool,
) -> Result<()> {
    if allow_delegate && !is_builtin(kind) {
        if id.is_some()
            || members
                .iter()
                .any(|member| !matches!(member, Member::Binding(_) | Member::Handler(_)))
        {
            return fail(
                span,
                "row component delegates require an anonymous instance with inputs and callback handlers",
            );
        }
        return Ok(());
    }
    if kind == "TreeCell" && !tree {
        return fail(
            span,
            "TreeCell requires a stable child path within a TreeRow",
        );
    }
    let checkable_button =
        builtins::push_button(kind) && named_binding(members, "checkable").is_some();
    if id.is_some()
        || !is_builtin(kind)
        || text_input(kind)
        || builtins::indexed_selector(kind)
        || (builtins::push_button(kind) && !checkable_button)
        || matches!(
            kind,
            "Window"
                | "ApplicationWindow"
                | "StandardButton"
                | "DelayButton"
                | "DialogButton"
                | "Dialog"
                | "Drawer"
                | "PopupWindow"
                | "MenuBar"
                | "Menu"
                | "MenuItem"
                | "MenuSeparator"
                | "Shortcut"
                | "ContextMenuArea"
                | "TouchArea"
                | "ScaleRotateGestureHandler"
                | "SwipeGestureHandler"
                | "WheelHandler"
                | "HoverHandler"
                | "CheckBox"
                | "Switch"
                | "Slider"
                | "ScrollBar"
                | "ScrollIndicator"
                | "Dial"
                | "RangeSlider"
                | "SpinBox"
                | "DoubleSpinBox"
                | "ComboBox"
                | "RadioGroup"
                | "TabWidget"
                | "TabBar"
                | "SwipeView"
                | "SwipeDelegate"
                | "Calendar"
                | "MonthGrid"
                | "DayOfWeekRow"
                | "WeekNumberColumn"
                | "TimePicker"
                | "TimePickerPopup"
                | "DatePickerPopup"
                | "ColorPickerPopup"
                | "FontPickerPopup"
                | "Tumbler"
                | "PathView"
                | "StackView"
                | "ListView"
                | "GridView"
                | "StandardListView"
                | "TreeView"
                | "TableView"
                | "StandardTableView"
                | "TableColumn"
                | "SplitView"
                | "Row"
        )
    {
        return fail(span, "repeat templates require anonymous display elements");
    }
    for member in members {
        match member {
            Member::Binding(_) | Member::Animation(_) | Member::States(_) => {}
            Member::Handler(handler)
                if checkable_button && matches!(handler.name.as_str(), "clicked" | "toggled")
                    || kind == "StyledText"
                        && matches!(handler.name.as_str(), "link-activated" | "link-hovered") => {}
            Member::Element(child) => {
                if (kind == "TableRow" || tree)
                    && let Some((property, _)) = row_editor_binding(&child.ty)
                {
                    if child.id.is_some() || child.repeat.is_some()
                        || child.members.iter().any(|member| !matches!(member, Member::Binding(_) | Member::Animation(_)))
                        || !child.members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.two_way && row_editor_type(&child.ty, &binding.name).is_some()))
                    {
                        let row = if tree { "tree" } else { "table" };
                        return fail(child.span, format!("{} {row} cells require an anonymous editor with `{property} <-> row.field`", child.ty));
                    }
                } else {
                    validate_template(
                        &child.ty,
                        child.id.as_deref(),
                        &child.members,
                        child.span,
                        tree && child.repeat.is_none() && child.ty != "Tooltip",
                        allow_delegate && child.repeat.is_none() && child.ty != "Tooltip",
                    )?;
                }
            }
            _ => {
                return fail(
                    member.span(),
                    "repeat templates cannot declare state or handle events",
                );
            }
        }
    }
    Ok(())
}

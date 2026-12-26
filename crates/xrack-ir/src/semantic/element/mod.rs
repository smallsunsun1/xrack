//! Resolve element scopes, then lower members in declaration order.
use super::{
    BTreeSet, CANVAS_RESOURCE_DIRECTORY, Diagnostic, ItemKind, LoweredElementKind, LoweredMember,
    Member, RecordCombo, Result, RowTemplate, Scope, Span, Type, animation_target_error, ast,
    bind_enum_local, canvas_source_directory, check_view_record_field, control_event,
    custom_clipboard_paste, default, delegate_base, enum_case, enum_case_name, enum_definition,
    enum_parameter, enum_pattern_fields, enum_variant, event_relay, expression, expression_as,
    fail, has_canvas_resource_directory, has_scroll_target, ir, key, lower_animation,
    lower_callable, lower_local_callbacks, lower_states, named_binding, property, record_combo,
    row_height_view, row_key_view, row_visibility_view, scroll_control, selection_list,
    standard_list_role, string_literal_spelling, supports_linked_action, validate_visual_template,
    visual_template_inputs,
};
mod binding;
mod controls;
mod handler;
mod scene;
mod template;
/// Read-only facts shared by the ordered member checks on one element.
#[derive(Clone, Copy)]
struct MemberContext<'a, 's> {
    source_kind: &'a str,
    kind: &'a str,
    id: Option<&'a str>,
    members: &'a [Member],
    owner: &'s str,
    virtual_delegate: bool,
    root: bool,
    instance: bool,
    secondary_content: bool,
    action_group: Option<&'s ir::ActionGroupRef>,
    combo: Option<&'s RecordCombo>,
    text_role: Option<&'s str>,
    has_action: bool,
    clipboard_parser: bool,
    scroll_control: bool,
    attached_scroll: bool,
}
/// Mutable state that must survive between declarations on the same element.
#[derive(Default)]
struct BindingTargets<'a> {
    bindings: BTreeSet<&'a str>,
    range_target: Option<ir::PropertyRef>,
    viewport_target: Option<ir::PropertyRef>,
    calendar_target: Option<ir::PropertyRef>,
    combo_text_target: Option<ir::PropertyRef>,
}
fn layout_target(members: &[Member], scope: &Scope<'_>, owner: &str, span: Span) -> Result<String> {
    let Some(b) = named_binding(members, "target") else {
        return fail(span, "LayoutItemProxy requires target: item-id");
    };
    let ast::ExprKind::Reference(target) = &b.value.kind else {
        return fail(b.value.span, "LayoutItemProxy target requires an item id");
    };
    let Some(source) = scope.owners.get(target.as_str()) else {
        return fail(b.value.span, format!("unknown layout target `{target}`"));
    };
    if b.two_way
        || target == "root"
        || source.nonvisual
        || source.kind == "LayoutItemProxy"
        || !source.instance && !super::geometry_owner(&source.kind)
    {
        return fail(
            b.span,
            "LayoutItemProxy needs a visual target in this component",
        );
    }
    if scope.containing_repeat(owner).is_some() || scope.containing_repeat(target).is_some() {
        return fail(
            span,
            "LayoutItemProxy requires a stable slot outside repeated delegates",
        );
    }
    let mut parent = Some(owner);
    while let Some(key) = parent {
        if key == target {
            return fail(
                b.span,
                "a layout proxy cannot move its ancestor into itself",
            );
        }
        parent = scope.owners.get(key).and_then(|p| p.parent.as_deref());
    }
    if let Some(child) = members.iter().find_map(|m| {
        if let Member::Element(e) = m {
            Some(e.span)
        } else {
            None
        }
    }) {
        return fail(child, "LayoutItemProxy cannot contain children");
    }
    scope.reference(b.value.span, target, 0, source.span, target);
    Ok(target.clone())
}

pub(super) fn element<'a>(
    (kind, id, span, view_match): (&'a str, Option<&'a str>, Span, Option<&ast::ViewMatch>),
    members: &'a [Member],
    scope: &Scope<'_>,
    owner: &str,
    condition: Option<&ast::Expr>,
    repeat: Option<&ast::Repeat>,
    lowered: &mut Vec<LoweredMember>,
) -> Result<()> {
    let slot_scope;
    let scope = if let Some(placement) = scope.owners[owner].placement
        && !placement.slot_parameters.is_empty()
    {
        let mut nested = scope.clone();
        for (name, (argument, declaration)) in &placement.slot_parameters {
            let ty = scope.parameters.get(argument).ok_or_else(|| Diagnostic {
                span: *declaration,
                message: format!("slot argument {argument} is out of scope"),
            })?;
            nested.parameters.insert(name.clone(), ty.clone());
            nested.parameter_sites.insert(name.clone(), *declaration);
            nested.slot_aliases.insert(name.clone(), argument.clone());
            nested.enum_locals.remove(name);
        }
        slot_scope = nested;
        &slot_scope
    } else {
        scope
    };
    let source_kind = kind;
    let delegate = delegate_base(kind).map(|_| kind);
    let kind = delegate_base(kind).unwrap_or(kind);
    if matches!(
        kind,
        "ComboOption" | "TumblerOption" | "PathViewOption" | "Expander" | "CustomItem"
    ) && scope.containing_repeat(owner).is_some()
    {
        return fail(
            span,
            format!("{kind} in a repeated control requires a component delegate"),
        );
    }
    if kind == "TreeDisclosure" {
        validate_visual_template(kind, members)?;
    }
    if kind == "ComboPopup" {
        let custom = members
            .iter()
            .any(|member| matches!(member, Member::Element(_)));
        if custom && scope.containing_repeat(owner).is_some() {
            return fail(
                span,
                "A custom ComboPopup in a repeated control requires a component delegate",
            );
        }
        for member in members {
            match member {
                Member::Element(_) => {}
                Member::Binding(binding) if !binding.two_way => match binding.name.as_str() {
                    "row-height" | "scroll-indicator" if custom => {
                        return fail(
                            binding.span,
                            "Custom ComboPopup content owns its rows and scrolling",
                        );
                    }
                    "height" | "spacing" | "close-on-escape" | "close-on-outside" if !custom => {
                        return fail(
                            binding.span,
                            "This ComboPopup property requires custom content",
                        );
                    }
                    _ => {}
                },
                _ => {
                    return fail(
                        member.span(),
                        "ComboPopup accepts only one-way property bindings and visual children",
                    );
                }
            }
        }
    }
    let visual_template_scope;
    let scope = if let Some(inputs) = visual_template_inputs(kind) {
        validate_visual_template(kind, members)?;
        let mut template = scope.clone();
        template
            .parameters
            .extend(inputs.into_iter().map(|(name, ty)| (name.into(), ty)));
        if matches!(kind, "ComboOption" | "TumblerOption" | "PathViewOption")
            && let Some(parent) = scope.owners[owner].parent.as_deref()
        {
            let members = scope.owners[parent].members;
            let numeric = kind != "ComboOption" && named_binding(members, "model").is_none();
            let item = record_combo(members, scope, parent)?
                .and_then(|combo| combo.model.ty.list_item())
                .unwrap_or(if numeric { Type::Int } else { Type::String });
            template.parameters.insert("option-data".into(), item);
        }
        visual_template_scope = template;
        &visual_template_scope
    } else {
        scope
    };
    let virtual_delegate = delegate.is_some()
        && repeat.is_some()
        && scope.owners[owner].parent.as_deref().is_some_and(|parent| {
            matches!(scope.owners[parent].kind.as_str(), "ListView" | "GridView")
        });
    let root = owner == "root";
    let instance = scope.owners[owner].instance;
    let secondary_content = scope.owners[owner]
        .parent
        .as_deref()
        .is_some_and(|parent| scope.owners[parent].kind == "SecondaryWindow");
    if kind == "TreeCell" && (scope.row_template != Some(RowTemplate::Tree) || repeat.is_some()) {
        return fail(
            span,
            "TreeCell requires a stable child path within a TreeRow",
        );
    }
    if matches!(kind, "AnimatedImage" | "MediaPlayer") {
        let mut current = Some(owner);
        while let Some(key) = current {
            let element = &scope.owners[key];
            if element.repeated {
                return fail(
                    span,
                    format!("{kind} in a repetition requires a component delegate"),
                );
            }
            current = element.parent.as_deref();
        }
    }
    let element_kind = if instance {
        LoweredElementKind::Component(kind.to_owned())
    } else {
        let Some(kind) = ItemKind::from_builtin_name(kind) else {
            return fail(span, format!("unknown built-in item `{kind}`"));
        };
        LoweredElementKind::Builtin(kind)
    };
    let nonvisual = instance && scope.owners[owner].nonvisual;
    if nonvisual {
        if id.is_none()
            || repeat.is_some()
            || condition.is_some()
            || scope.containing_repeat(owner).is_some()
        {
            return fail(
                span,
                "Object requires a named instance outside a view condition or loop",
            );
        }
        for member in members {
            match member {
                Member::Binding(binding)
                    if scope.owners[owner]
                        .properties
                        .contains_key(binding.name.as_str()) => {}
                Member::Handler(_) => {}
                _ => {
                    return fail(
                        member.span(),
                        "Object instances accept only declared inputs and callback handlers",
                    );
                }
            }
        }
    }
    lowered.push(LoweredMember::BeginElement {
        layout_target: if element_kind == LoweredElementKind::Builtin(ItemKind::LayoutItemProxy) {
            Some(layout_target(members, scope, owner, span)?)
        } else {
            None
        },
        kind: element_kind,
        nonvisual,
        delegate: delegate.map(str::to_owned),
        id: id.map(str::to_owned),
        key: owner.into(),
        span,
    });
    if instance
        && named_binding(members, CANVAS_RESOURCE_DIRECTORY).is_none()
        && scope
            .definitions
            .and_then(|definitions| definitions.get(kind))
            .is_some_and(|definition| has_canvas_resource_directory(definition))
    {
        lowered.push(LoweredMember::Binding(ir::Binding {
            initial: true,
            name: CANVAS_RESOURCE_DIRECTORY.into(),
            value: canvas_source_directory(span),
            span,
        }));
    }
    let action_group = scope.action_groups.members.get(owner);
    if let Some(membership) = action_group {
        lowered.push(LoweredMember::ActionGroupRef {
            membership: membership.clone(),
            span,
        });
    }
    if let Some(initial) = scope.action_groups.initial.get(owner) {
        lowered.push(LoweredMember::Binding(ir::Binding {
            initial: false,
            name: "current-value".into(),
            value: ir::Expr::literal(Type::String, string_literal_spelling(initial), span),
            span,
        }));
    }
    if let Some(condition) = condition {
        let parent = scope.owners[owner]
            .placement
            .and_then(|placement| placement.caller.as_ref().map(|caller| caller.1.as_str()))
            .or_else(|| scope.lexical_parent(owner))
            .unwrap_or("root");
        lowered.push(LoweredMember::Condition(expression_as(
            condition,
            scope,
            parent,
            Type::Bool,
        )?));
    }
    let match_scope;
    let scope = if let Some(arm) = view_match {
        let parent = scope.owners[owner]
            .placement
            .and_then(|placement| placement.caller.as_ref().map(|caller| caller.1.as_str()))
            .or_else(|| scope.lexical_parent(owner))
            .unwrap_or("root");
        let selector = expression(&arm.selector, scope, parent)?;
        let definition = enum_definition(scope, &selector)?;
        let (selected, declaration) = enum_variant(scope, definition, &arm.pattern.variant)?;
        let mut local = scope.clone();
        for (field_index, field_type, field) in
            enum_pattern_fields(scope, declaration, &arm.pattern)?
        {
            if field.binding == "_" {
                continue;
            }
            let span = field.binding_span;
            let ty = field_type.ty.clone();
            let mut operands = vec![selector.clone()];
            for index in 0..definition.variants.len() {
                let name = enum_case_name(span, index);
                let value = if index == selected {
                    enum_parameter(&name, field_index, ty.clone(), span)
                } else {
                    default(ty.clone(), span)
                };
                operands.push(enum_case(name, value));
            }
            bind_enum_local(
                &mut local,
                field,
                ir::Expr::operation("enum_match", ty, operands, span),
            );
        }
        if let Some(guard) = &arm.guard {
            lowered.push(LoweredMember::Condition(expression_as(
                guard,
                &local,
                parent,
                Type::Bool,
            )?));
        }
        match_scope = local;
        &match_scope
    } else {
        scope
    };
    let repeated_scope;
    let scope = if let Some(repeat) = repeat {
        repeated_scope = template::repeat_scope(
            scope,
            (kind, id, span),
            members,
            owner,
            repeat,
            if virtual_delegate {
                template::RepeatKind::VirtualDelegate
            } else if instance {
                template::RepeatKind::Instance
            } else {
                template::RepeatKind::Element
            },
            lowered,
        )?;
        &repeated_scope
    } else {
        scope
    };
    let state_scope;
    let scope = if let Some((selection, targets)) = lower_states(members, scope, owner, span)? {
        lowered.push(LoweredMember::StateSelection(selection));
        let mut nested = scope.clone();
        for (owner, state) in targets {
            let target = std::rc::Rc::make_mut(&mut nested.state_targets)
                .entry(owner)
                .or_default();
            target.bindings.extend(state.bindings);
            target.timings.extend(state.timings);
        }
        state_scope = nested;
        &state_scope
    } else {
        scope
    };
    if let Some(state) = scope.state_targets.get(owner) {
        lowered.extend(
            state
                .bindings
                .iter()
                .cloned()
                .map(LoweredMember::StateBinding),
        );
        lowered.extend(
            state
                .timings
                .iter()
                .cloned()
                .map(LoweredMember::StateTiming),
        );
    }
    let mut targets = BindingTargets::default();
    let mut handlers = BTreeSet::new();
    let mut animations = BTreeSet::new();
    let text_role = if kind == "StandardListView" {
        standard_list_role(members)?
    } else {
        None
    };
    if !instance && row_height_view(kind) {
        check_view_record_field(
            kind,
            members,
            scope,
            owner,
            "row-height-field",
            Type::Length,
        )?;
    }
    if !instance && matches!(kind, "ListView" | "StandardListView") {
        check_view_record_field(kind, members, scope, owner, "section-field", Type::String)?;
    }
    if !instance && row_visibility_view(kind) {
        check_view_record_field(kind, members, scope, owner, "row-visible-field", Type::Bool)?;
    }
    if !instance && selection_list(kind) {
        let key = members.iter().find_map(|member| match member {
            Member::Binding(binding) if binding.name == "current-key" => Some(binding),
            _ => None,
        });
        if let Some(key) = key
            && !members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "row-key-field"))
        {
            return fail(key.span, format!("{kind} current-key requires row-key-field"));
        }
        check_view_record_field(kind, members, scope, owner, "typeahead-field", Type::String)?;
    }
    if !instance && row_key_view(kind) {
        check_view_record_field(kind, members, scope, owner, "row-key-field", Type::Int)?;
    }
    if !instance && matches!(kind, "TreeView" | "StandardTableView") {
        let has_binding = |name| {
            members
                .iter()
                .any(|member| matches!(member, Member::Binding(binding) if binding.name == name))
        };
        if has_binding("filter-text") && !has_binding("filter-field") {
            return fail(span, format!("{kind} filter-text requires filter-field"));
        }
        check_view_record_field(kind, members, scope, owner, "filter-field", Type::String)?;
    }
    if kind == "StackLayout" {
        scope.require_static_viewport(owner, span)?;
    }
    if matches!(kind, "TabBar" | "TabWidget")
        && let Some(binding) = named_binding(members, "reorderable")
    {
        scope.require_writable_navigation_model(
            owner,
            binding.span,
            &format!("reorderable {kind}"),
        )?;
    }
    let combo = if matches!(kind, "ComboBox" | "Tumbler" | "PathView") {
        record_combo(members, scope, owner)?
    } else {
        None
    };
    let has_action = supports_linked_action(kind) && named_binding(members, "action").is_some();
    let clipboard = if instance && scope.row_template == Some(RowTemplate::Table) {
        custom_clipboard_paste(members, scope, owner)?
    } else {
        None
    };
    let clipboard_parser = clipboard.is_some();
    let scroll_control = scroll_control(kind);
    let attached_scroll = scroll_control && has_scroll_target(members);
    if let Some(clipboard) = clipboard {
        lowered.push(LoweredMember::ClipboardPaste(clipboard));
    }
    if !instance {
        if !root {
            lower_local_callbacks(members, scope, owner, lowered)?;
        }
        for event in scope.local_callbacks(owner).filter(|info| info.builtin) {
            lowered.push(LoweredMember::Handler(event_relay(event, owner)?));
        }
    }

    let context = MemberContext {
        source_kind,
        kind,
        id,
        members,
        owner,
        virtual_delegate,
        root,
        instance,
        secondary_content,
        action_group,
        combo: combo.as_ref(),
        text_role: text_role.as_deref(),
        has_action,
        clipboard_parser,
        scroll_control,
        attached_scroll,
    };
    for (index, m) in members.iter().enumerate() {
        context.check_member(m)?;
        match m {
            Member::Binding(b) => context.lower_binding(b, scope, &mut targets, lowered)?,
            Member::Element(e) => element(
                (&e.ty, e.id.as_deref(), e.span, e.view_match.as_ref()),
                &e.members,
                scope,
                &key(e, owner, index),
                e.condition.as_ref(),
                e.repeat.as_ref(),
                lowered,
            )?,
            Member::Handler(h) if clipboard_parser && h.name == "clipboard-paste" => {}
            Member::Handler(h) if instance => {
                let info = scope
                    .callback_info(owner, &h.name)
                    .ok_or_else(|| Diagnostic {
                        span: h.span,
                        message: format!("unknown callback `{kind}.{}`", h.name),
                    })?;
                if !info.signature.signal && !handlers.insert(&h.name) {
                    return fail(h.span, "duplicate instance callback handler");
                }
                if info.signature.method {
                    return fail(
                        h.span,
                        "a function has a fixed implementation and cannot be overridden",
                    );
                }
                let mut callback = lower_callable(info, Some(h), scope, owner)?;
                callback.span = h.span;
                callback.alias = None;
                lowered.push(LoweredMember::InstanceHandler(callback));
            }
            Member::Handler(h) if scope.callback_info(owner, &h.name).is_some() => {}
            Member::Handler(h) if !root || control_event(kind, &h.name) => {
                context.lower_handler(h, scope, &mut handlers, lowered)?;
            }
            Member::Property(p) if !root => {
                lowered.push(LoweredMember::Property(property(p, scope, owner)?));
            }
            Member::Animation(animation) => {
                let target = &animation.property;
                if !animations.insert(target) {
                    return fail(
                        animation.span,
                        format!("duplicate animation for `{target}`"),
                    );
                }
                if let Some(error) = animation_target_error(kind, target, root) {
                    return fail(animation.span, error);
                }
                lowered.push(LoweredMember::Animation(lower_animation(
                    animation, scope, owner,
                )?));
            }
            _ => {}
        }
    }
    lowered.push(LoweredMember::EndElement);
    Ok(())
}

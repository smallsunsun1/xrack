//! Lower an element after resolving its component and template context.

use super::*;

pub(super) fn element<'a>(
    (kind, id, span, view_match): (&'a str, Option<&'a str>, Span, Option<&ast::ViewMatch>),
    members: &'a [Member],
    scope: &Scope<'_>,
    owner: &str,
    condition: Option<&ast::Expr>,
    repeat: Option<&ast::Repeat>,
    lowered: &mut Vec<LoweredMember<'a>>,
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
    if kind == "ComboPopup"
        && let Some(member) = members
            .iter()
            .find(|member| !matches!(member, Member::Binding(binding) if !binding.two_way))
    {
        return fail(
            member.span(),
            "ComboPopup accepts only one-way property bindings",
        );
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
        LoweredElementKind::Component(kind)
    } else {
        let Some(kind) = ItemKind::from_builtin_name(kind) else {
            return fail(span, format!("unknown built-in item `{kind}`"));
        };
        LoweredElementKind::Builtin(kind)
    };
    lowered.push(LoweredMember::BeginElement {
        kind: element_kind,
        delegate,
        id,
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
        if virtual_delegate {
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
        } else if !instance {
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
            _ if virtual_delegate => Some(RowTemplate::List),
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
        repeated_scope = template;
        &repeated_scope
    } else {
        scope
    };
    let state_scope;
    let scope = if let Some((selection, targets)) = lower_states(members, scope, owner, span)? {
        lowered.push(LoweredMember::StateSelection(selection));
        let mut nested = scope.clone();
        for (owner, state) in targets {
            let target = nested.state_targets.entry(owner).or_default();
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
    let mut bindings = BTreeSet::new();
    let mut handlers = BTreeSet::new();
    let mut animations = BTreeSet::new();
    let mut range_target = None;
    let mut viewport_target = None;
    let mut calendar_target = None;
    let mut combo_text_target = None;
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
    for (index, m) in members.iter().enumerate() {
        if scroll_control
            && matches!(m, Member::Element(child) if !matches!(child.ty.as_str(), "ScrollTrack" | "ScrollThumb"))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts ScrollTrack and ScrollThumb children"),
            );
        }
        if attached_scroll && matches!(m, Member::Handler(h) if control_event(kind, &h.name)) {
            return fail(
                m.span(),
                "handle scrolling on the target viewport with scrolled()",
            );
        }
        if kind == "ButtonGroup" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "ButtonGroup only accepts property bindings and selected(value)",
            );
        }
        if kind == "ButtonGroup"
            && non_exclusive_group(members)
            && matches!(m, Member::Handler(handler) if handler.name == "selected")
        {
            return fail(
                m.span(),
                "selected(value) requires an exclusive ButtonGroup",
            );
        }
        if kind == "Action" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "Action only accepts property bindings and activated()",
            );
        }
        if kind == "ActionGroup"
            && !matches!(m, Member::Binding(_) | Member::Handler(_))
            && !matches!(m, Member::Element(child) if child.ty == "Action")
        {
            return fail(
                m.span(),
                "ActionGroup only accepts bindings, Actions and activated(value)",
            );
        }
        if matches!(kind, "SoundEffect" | "MeshLoader3D")
            && !matches!(m, Member::Binding(b) if !b.two_way)
            && !(kind == "MeshLoader3D"
                && matches!(m, Member::Property(property)
                    if builtins::scene_mount_property(&property.name).is_some()))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts one-way property bindings"),
            );
        }
        if matches!(kind, "Timer" | "FrameAnimation" | "GameClock")
            && !matches!(m, Member::Binding(_) | Member::Handler(_))
        {
            return fail(
                m.span(),
                format!("{kind} only accepts bindings and its clock handler"),
            );
        }
        if native_dialog(kind) && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                format!("{kind} only accepts bindings and result handlers"),
            );
        }
        if kind == "SecondaryWindow" && !matches!(m, Member::Binding(_) | Member::Element(_)) {
            return fail(
                m.span(),
                "SecondaryWindow only accepts visibility and a Window instance",
            );
        }
        if kind == "Shortcut" && !matches!(m, Member::Binding(_) | Member::Handler(_)) {
            return fail(
                m.span(),
                "Shortcut only accepts bindings and activation handlers",
            );
        }
        if instance
            && !matches!(
                m,
                Member::Binding(_) | Member::Handler(_) | Member::States(_)
            )
        {
            return fail(
                m.span(),
                "a component instance body only supports inputs, layout bindings, states, and callback handlers",
            );
        }
        match m {
            Member::Binding(b) => {
                let caller = scope.for_caller(owner, &b.name);
                let scope = caller.as_ref().unwrap_or(scope);
                if virtual_delegate && kind == "RadioButton" && b.name == "checked" {
                    return fail(
                        b.span,
                        "virtual RadioDelegate checked state follows the view's current-index",
                    );
                }
                if kind == "ButtonGroup" {
                    if b.name == "check-state" {
                        return fail(
                            b.span,
                            "ButtonGroup check-state is read-only; use set-check-state()",
                        );
                    }
                    if non_exclusive_group(members)
                        && matches!(b.name.as_str(), "current-index" | "current-value")
                    {
                        return fail(
                            b.span,
                            "current-index and current-value require an exclusive ButtonGroup",
                        );
                    }
                }
                if kind == "StackPage" && b.name == "visible" {
                    return fail(b.span, "StackView manages StackPage visibility");
                }
                let viewport_offset = viewport_offset_property(kind, &b.name);
                if geometry_property(&b.name).is_some()
                    || kind == "GameClock" && b.name == "tick"
                    || builtins::area_2d_occupancy_property(kind, &b.name).is_some()
                    || spatial_pose_property_for(
                        ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
                        &b.name,
                    )
                    .is_some()
                    || scale_rotate_property(kind, &b.name).is_some()
                    || swipe_property(kind, &b.name).is_some()
                    || hover_property(kind, &b.name).is_some()
                    || touch_area_property(kind, &b.name).is_some()
                    || kind == "SplitView" && b.name == "resizing"
                    || flick_motion_property(kind, &b.name).is_some()
                    || focus_property(kind, &b.name)
                    || scroll_visual_property(kind, &b.name)
                    || scroll_state_property(kind, &b.name)
                    || range_position_property(kind, &b.name)
                    || text_selection_property(kind, &b.name).is_some()
                    || text_command_property(kind, &b.name)
                    || view_count_property(kind, &b.name)
                    || list_selection_property(kind, &b.name)
                    || builtins::navigation_group(kind) && b.name == "count"
                    || kind == "StackLayout" && b.name == "active-index"
                    || is_window(kind)
                        && (window_status_property(&b.name)
                            || window_observed_property(&b.name).is_some()
                                && !scope.owners[owner].properties.contains_key(b.name.as_str()))
                    || viewport_property(kind, &b.name) && !viewport_offset
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if viewport_offset {
                    scope.require_static_viewport(owner, b.span)?;
                }
                if kind == "AnimatedImage" && playback_property(&b.name) {
                    return fail(
                        b.span,
                        format!("property `AnimatedImage.{}` is read-only", b.name),
                    );
                }
                if media_object_read_type(kind, &b.name).is_some()
                    || (builtins::text_submission_editor(kind)
                        && matches!(b.name.as_str(), "acceptable-input" | "input-validity"))
                    || combo_popup_property(kind, &b.name).is_some()
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if table_sort_property(kind, &b.name).is_some()
                    || table_selection_property(kind, &b.name).is_some()
                    || table_history_property(kind, &b.name).is_some()
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if kind == "StackView" && stack_read_type(&b.name).is_some()
                    || kind == "StackPage" && stack_page_read_type(&b.name).is_some()
                {
                    return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
                }
                if b.name == "input-mask"
                    && builtins::text_mask_editor(kind)
                    && let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &b.value.kind
                    && let Ok(mask) = serde_json::from_str::<String>(value)
                    && !mask.is_empty()
                {
                    let mut escaped = false;
                    let mut slot = false;
                    for character in mask.chars() {
                        if !escaped {
                            slot |= matches!(character, '9' | 'A' | 'N' | 'H' | 'X');
                        }
                        escaped = !escaped && character == '\\';
                    }
                    if !slot || escaped || mask.chars().any(char::is_control) {
                        return fail(
                            b.value.span,
                            "input-mask requires at least one slot (9, A, N, H or X) and complete escapes",
                        );
                    }
                }
                if b.name == "input-pattern"
                    && builtins::text_submission_editor(kind)
                    && let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &b.value.kind
                    && let Ok(pattern) = serde_json::from_str::<String>(value)
                    && !pattern.is_empty()
                {
                    use regex_automata::{
                        MatchKind,
                        dfa::{StartKind, dense},
                        nfa::thompson,
                    };
                    let result = dense::Builder::new()
                        .thompson(thompson::Config::new().nfa_size_limit(Some(1024 * 1024)))
                        .configure(
                            dense::Config::new()
                                .start_kind(StartKind::Anchored)
                                .match_kind(MatchKind::All)
                                .dfa_size_limit(Some(1024 * 1024))
                                .determinize_size_limit(Some(4 * 1024 * 1024)),
                        )
                        .build(&pattern);
                    if let Err(error) = result {
                        let detail = std::error::Error::source(&error)
                            .map_or_else(|| error.to_string(), ToString::to_string);
                        return fail(b.value.span, format!("invalid input-pattern: {detail}"));
                    }
                }
                if !bindings.insert(b.name.as_str()) {
                    return fail(b.span, format!("duplicate binding `{}`", b.name));
                }
                if let Some(membership) = action_group
                    && (matches!(b.name.as_str(), "group" | "value")
                        || b.name == "checked"
                            && !non_exclusive_group(scope.owners[&membership.group].members))
                {
                    continue;
                }
                if matches!(kind, "Tumbler" | "PathView") {
                    if b.name == "current-value" && combo.is_none() {
                        return fail(
                            b.span,
                            format!("current-value requires a record {kind} model"),
                        );
                    }
                    if b.name == "current-text" {
                        return fail(b.span, format!("{kind} current-text is read-only"));
                    }
                }
                if kind == "ActionGroup"
                    && b.name == "current-value"
                    && non_exclusive_group(members)
                {
                    return fail(
                        b.span,
                        "ActionGroup current-value requires an exclusive group",
                    );
                }
                if scroll_control && b.name == "target" {
                    if !b.two_way
                        && let ExprKind::Reference(target) = &b.value.kind
                        && scope.owners.get(target).is_some_and(|element| {
                            !element.instance && viewport_kind(&element.kind)
                        })
                    {
                        scope.require_static_viewport(owner, b.span)?;
                        scope.require_static_viewport(target, b.span)?;
                        lowered.push(LoweredMember::ScrollTarget {
                            target: target.clone(),
                            span: b.span,
                        });
                        continue;
                    }
                    return fail(
                        b.span,
                        "target requires the id of a viewport in this component",
                    );
                }
                if kind == "SplitView" && b.name == "fill-pane" {
                    if !b.two_way
                        && let ExprKind::Reference(target) = &b.value.kind
                        && scope.owners.get(target).is_some_and(|pane| {
                            pane.parent.as_deref() == Some(owner)
                                && !pane.repeated
                                && !nonvisual_element(&pane.kind)
                                && !matches!(
                                    pane.kind.as_str(),
                                    "Menu"
                                        | "Tooltip"
                                        | "Dialog"
                                        | "Drawer"
                                        | "PopupWindow"
                                        | "Shortcut"
                                )
                        })
                    {
                        scope.require_static_viewport(owner, b.span)?;
                        lowered.push(LoweredMember::SplitFill {
                            target: target.clone(),
                            span: b.span,
                        });
                        continue;
                    }
                    return fail(
                        b.span,
                        "fill-pane requires a named direct pane of this SplitView",
                    );
                }
                if attached_scroll && matches!(b.name.as_str(), "position" | "size") {
                    return fail(
                        b.span,
                        "attached scroll controls derive their range from the viewport",
                    );
                }
                if clipboard_parser && b.name == "clipboard-target" {
                    continue;
                }
                if b.name == "clipboard-text"
                    && (!instance
                        || scope.owners[owner]
                            .parent
                            .as_deref()
                            .is_some_and(|parent| scope.owners[parent].kind == "TableRow"))
                {
                    if b.two_way
                        || !scope.owners[owner]
                            .parent
                            .as_deref()
                            .is_some_and(|parent| scope.owners[parent].kind == "TableRow")
                    {
                        return fail(
                            b.span,
                            "clipboard-text requires a string binding on a direct table cell",
                        );
                    }
                    let value = expression_as(&b.value, scope, owner, Type::String)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if b.name == "initial-focus" && kind == "FocusScope" {
                    let ExprKind::Reference(target) = &b.value.kind else {
                        return fail(b.span, "initial-focus requires a descendant element id");
                    };
                    let Some(element) = scope
                        .owners
                        .get(target)
                        .filter(|element| !element.instance && focus_target_kind(&element.kind))
                    else {
                        return fail(
                            b.span,
                            "initial-focus requires a focusable descendant element",
                        );
                    };
                    let mut current = element;
                    if target == owner {
                        return fail(b.span, "initial-focus cannot refer to the scope itself");
                    }
                    loop {
                        if current.repeated || current.instance {
                            return fail(
                                b.span,
                                "initial-focus cannot cross a component or repetition boundary",
                            );
                        }
                        let Some(parent) = &current.parent else {
                            return fail(b.span, "initial-focus requires a descendant element");
                        };
                        if parent == owner {
                            break;
                        }
                        current = &scope.owners[parent];
                    }
                    if b.two_way {
                        return fail(b.span, "initial-focus cannot be two-way");
                    }
                    lowered.push(LoweredMember::InitialFocus {
                        target: target.clone(),
                        span: b.span,
                    });
                    continue;
                }
                if b.name == "action"
                    && matches!(
                        kind,
                        "Button" | "ToolButton" | "RoundButton" | "MenuItem" | "Shortcut"
                    )
                {
                    if !b.two_way
                        && let ExprKind::Reference(reference) = &b.value.kind
                        && scope
                            .owners
                            .get(reference)
                            .is_some_and(|target| target.kind == "Action")
                    {
                        lowered.push(LoweredMember::ActionRef {
                            owner: reference.clone(),
                            span: b.span,
                        });
                        continue;
                    }
                    return fail(
                        b.span,
                        "action requires the id of an Action in this component",
                    );
                }
                if builtins::button_group_member(kind) && b.name == "group" {
                    let mut current = &scope.owners[owner];
                    if current
                        .parent
                        .as_deref()
                        .is_some_and(|parent| scope.owners[parent].kind == "RadioGroup")
                    {
                        return fail(
                            b.span,
                            "RadioButton already belongs to its parent RadioGroup",
                        );
                    }
                    loop {
                        if current.repeated {
                            return fail(
                                b.span,
                                "ButtonGroup membership requires a stable element path",
                            );
                        }
                        let Some(parent) = current.parent.as_deref() else {
                            break;
                        };
                        current = &scope.owners[parent];
                    }
                    if !b.two_way
                        && let ExprKind::Reference(reference) = &b.value.kind
                        && let Some(group) = scope
                            .owners
                            .get(reference)
                            .filter(|target| target.kind == "ButtonGroup")
                    {
                        let non_exclusive = non_exclusive_group(group.members);
                        let push_button = builtins::push_button(kind);
                        if !push_button && (kind == "RadioButton") == non_exclusive {
                            return fail(
                                b.span,
                                if non_exclusive {
                                    "RadioButton requires an exclusive ButtonGroup"
                                } else {
                                    "CheckBox and Switch require a non-exclusive ButtonGroup"
                                },
                            );
                        }
                        if push_button {
                            if has_action {
                                return fail(
                                    b.span,
                                    "a button linked to an Action cannot also join a ButtonGroup",
                                );
                            }
                            if let Some(checkable) = named_binding(members, "checkable")
                                && !matches!(&checkable.value.kind, ExprKind::Literal { value, ty: Type::Bool } if value == "true")
                            {
                                return fail(checkable.span, "ButtonGroup members are checkable");
                            }
                            if !non_exclusive
                                && let Some(checked) = named_binding(members, "checked")
                            {
                                return fail(
                                    checked.span,
                                    "bind the exclusive ButtonGroup selection instead of checked",
                                );
                            }
                        }
                        if non_exclusive {
                            if members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "check-state" && !binding.two_way)) {
                                return fail(b.span, "ButtonGroup members require writable check-state; use a two-way binding");
                            }
                            let property = if kind == "CheckBox" && members.iter().any(|member| matches!(member, Member::Binding(binding) if matches!(binding.name.as_str(), "check-state" | "tristate"))) { "check-state" } else { "checked" };
                            lowered.push(LoweredMember::CheckGroupRef {
                                group: reference.clone(),
                                property,
                                span: b.span,
                            });
                        } else {
                            lowered.push(LoweredMember::RadioGroupRef {
                                group: reference.clone(),
                                span: b.span,
                            });
                        }
                        continue;
                    }
                    return fail(
                        b.span,
                        "group requires the id of a ButtonGroup in this component",
                    );
                }
                if has_action && linked_action_owns_property(&b.name) {
                    return fail(
                        b.span,
                        "checked, checkable and shortcut belong to the linked Action",
                    );
                }
                if let Some(error) = control_binding_conflict(kind, |name| bindings.contains(name))
                {
                    return fail(b.span, error);
                }
                if b.two_way {
                    if instance {
                        let declaration = scope.owners[owner].properties.get(b.name.as_str())
                            .filter(|property| property.visibility == "in-out" && property.mode != ast::PropertyMode::Formula)
                            .ok_or_else(|| Diagnostic {
                                span: b.span,
                                message: format!("two-way binding requires an in-out component property `{kind}.{}`", b.name),
                            })?;
                        scope.reference(b.span, &b.name, 0, declaration.span, &b.name);
                        let ExprKind::Reference(reference) = &b.value.kind else {
                            return fail(b.span, "two-way binding requires a property reference");
                        };
                        let head = reference
                            .split_once('.')
                            .map_or(reference.as_str(), |(head, _)| head);
                        let value = if scope.parameters.contains_key(head) {
                            let Some(repeat) = scope
                                .repeat_source
                                .as_ref()
                                .filter(|repeat| repeat.item == head)
                            else {
                                return fail(
                                    b.span,
                                    "only the repeated item or one of its fields can be linked",
                                );
                            };
                            let Some((model, span)) = &repeat.property else {
                                return fail(
                                    b.span,
                                    "delegate links require a writable model property",
                                );
                            };
                            let (_, model_type) =
                                scope.property(&repeat.owner, model, true, *span)?;
                            if !matches!(model_type, Type::StringList | Type::RecordList(_)) {
                                return fail(
                                    b.span,
                                    "delegate links require a writable string or record model",
                                );
                            }
                            let value = expression(&b.value, scope, owner)?;
                            if !is_record_projection(&value, head) {
                                return fail(
                                    b.span,
                                    "delegate links require a writable model field",
                                );
                            }
                            value
                        } else {
                            let (target, ty) =
                                scope.property(owner, reference, true, b.value.span)?;
                            ir::Expr::read(target, ty, b.value.span)
                        };
                        if value.ty != declaration.ty {
                            return fail(
                                b.value.span,
                                format!(
                                    "two-way binding requires a writable {} property or model field, found {}",
                                    declaration.ty.name(),
                                    value.ty.name()
                                ),
                            );
                        }
                        lowered.push(LoweredMember::InstanceLink(ir::Binding {
                            initial: b.initial,
                            name: b.name.clone(),
                            value,
                            span: b.span,
                        }));
                        continue;
                    }
                    let field_type = match (kind, b.name.as_str()) {
                        ("TableCell" | "TreeCell", "text") => Some(Type::String),
                        _ if scope.row_template.is_some() => row_editor_type(kind, &b.name),
                        _ => None,
                    };
                    if let Some(field_type) = field_type {
                        let Some(item) = scope.writable_row.as_deref().filter(|item| {
                            matches!(&b.value.kind, ExprKind::Reference(reference)
                                if reference.split('.').next() == Some(*item)
                                    && (kind == "TableCell" || reference.contains('.')))
                        }) else {
                            let message = if kind == "TableCell" {
                                "editable TableCell text requires the repeated item of a writable [string] property or a string field of a writable record list"
                            } else if kind == "TreeCell" {
                                "editable TreeCell text requires a string field of a writable record list"
                            } else if scope.row_template == Some(RowTemplate::Tree) {
                                "tree editor binding requires a matching field of a writable record list"
                            } else if scope.row_template == Some(RowTemplate::List) {
                                "a virtual toggle delegate requires a matching field of a writable record list"
                            } else {
                                "table editor binding requires a matching field of a writable record list"
                            };
                            return fail(b.span, message);
                        };
                        let value = expression(&b.value, scope, owner)?;
                        if !is_record_projection(&value, item) {
                            return fail(b.span, "row editor requires a writable model field");
                        }
                        if value.ty != field_type {
                            let editor = if kind == "TreeCell" {
                                "TreeCell"
                            } else if scope.row_template == Some(RowTemplate::Tree) {
                                kind
                            } else {
                                "table"
                            };
                            return fail(
                                b.value.span,
                                format!(
                                    "type mismatch: {editor} editor expects {}, found {}",
                                    field_type.name(),
                                    value.ty.name()
                                ),
                            );
                        }
                        lowered.push(LoweredMember::RowLink(ir::Binding {
                            initial: b.initial,
                            name: b.name.clone(),
                            value,
                            span: b.span,
                        }));
                        continue;
                    }
                    let expected = match (kind, b.name.as_str()) {
                        _ if viewport_offset => Type::Length,
                        (kind, "text") if text_input(kind) => Type::String,
                        ("CheckBox" | "Switch", "checked") | ("Expander", "expanded") => Type::Bool,
                        ("CheckBox", "check-state") => Type::CheckState,
                        (kind, "checked")
                            if matches!(
                                kind,
                                "MenuItem" | "Action" | "DelayButton" | "GroupBox"
                            ) || builtins::push_button(kind) =>
                        {
                            Type::Bool
                        }
                        (kind, "open")
                            if matches!(kind, "Dialog" | "Drawer" | "PopupWindow")
                                || picker_popup(kind) =>
                        {
                            Type::Bool
                        }
                        ("TableView" | "StandardTableView", "current-row") => Type::Int,
                        (kind, "current-key") if kind == "TreeView" || selection_list(kind) => {
                            Type::Int
                        }
                        ("SwipeDelegate", "open-side") => Type::SwipeSide,
                        ("Timer" | "FrameAnimation" | "GameClock", "running") => Type::Bool,
                        ("SecondaryWindow", "visible") => Type::Bool,
                        ("PageIndicator" | "Tumbler" | "PathView", "current-index") => Type::Int,
                        ("Calendar" | "MonthGrid", "date" | "display-month")
                        | ("DatePickerPopup", "date") => Type::Date,
                        ("TimePicker" | "TimePickerPopup", "time") => Type::Time,
                        ("ColorPickerPopup", "color") => Type::Color,
                        ("FontPickerPopup", "font") => Type::Font,
                        ("Slider" | "Dial" | "DoubleSpinBox", "value") => Type::Float,
                        ("ScrollBar", "position") => Type::Float,
                        ("RangeSlider", "lower-value" | "upper-value") => Type::Float,
                        ("SpinBox", "value")
                        | (
                            "ComboBox" | "RadioGroup" | "ButtonGroup" | "TabWidget" | "TabBar"
                            | "SwipeView" | "StackLayout" | "ListView" | "GridView"
                            | "StandardListView",
                            "current-index",
                        ) => Type::Int,
                        ("ComboBox" | "Tumbler" | "PathView", "current-value") => combo
                            .as_ref()
                            .map_or(Type::String, |combo| combo.value_type.clone()),
                        (kind, "current-value") if builtins::navigation_group(kind) => Type::String,
                        ("RadioGroup" | "ButtonGroup", "current-value") => Type::String,
                        ("ActionGroup", "current-value") => Type::String,
                        ("ComboBox", "edit-text") => Type::String,
                        _ => {
                            return fail(
                                b.span,
                                "two-way binding requires an editable control property",
                            );
                        }
                    };
                    let ExprKind::Reference(reference) = &b.value.kind else {
                        return fail(b.span, "two-way binding requires a property reference");
                    };
                    if kind == "CheckBox"
                        && b.name == "check-state"
                        && let Some(value) = scope.check_group_read(reference, b.span)?
                    {
                        if members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "tristate")) {
                            return fail(b.span, "an aggregate CheckBox uses the group's three-state value without tristate");
                        }
                        lowered.push(LoweredMember::ControlLink(ir::Binding {
                            initial: b.initial,
                            name: b.name.clone(),
                            value,
                            span: b.span,
                        }));
                        continue;
                    }
                    let (target, ty) = scope.property(owner, reference, true, b.value.span)?;
                    if viewport_offset
                        && viewport_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(b.span, "viewport axes require distinct writable properties");
                    }
                    if kind == "RangeSlider"
                        && range_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(
                            b.span,
                            "RangeSlider endpoints require distinct writable properties",
                        );
                    }
                    if matches!(kind, "Calendar" | "MonthGrid")
                        && calendar_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(
                            b.span,
                            "Calendar date and display-month require distinct writable properties",
                        );
                    }
                    if kind == "ComboBox"
                        && matches!(b.name.as_str(), "current-value" | "edit-text")
                        && combo_text_target.replace(target.clone()).as_ref() == Some(&target)
                    {
                        return fail(
                            b.span,
                            "ComboBox edit-text and current-value require distinct writable properties",
                        );
                    }
                    if ty != expected {
                        return fail(
                            b.span,
                            format!(
                                "two-way binding requires a writable {} property",
                                expected.name()
                            ),
                        );
                    }
                    lowered.push(LoweredMember::ControlLink(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value: ir::Expr::read(target, ty, b.value.span),
                        span: b.span,
                    }));
                    continue;
                }
                if b.name == "model"
                    && let Some(combo) = &combo
                {
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value: combo.model.clone(),
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "FocusScope" && b.name == "game-actions" {
                    scope.require_static_viewport(owner, b.span)?;
                    let value = expression(&b.value, scope, owner)?;
                    validate_scene_record_list_type(
                        &value.ty,
                        value.span,
                        scope,
                        "FocusScope.game-actions",
                        builtins::GAME_ACTION_FIELDS,
                        &[],
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if b.name == "preload-textures" && builtin_property(kind, &b.name).is_some() {
                    let value = expression(&b.value, scope, owner)?;
                    validate_shader_texture_inputs(&value, scope, &value.ty, &b.name)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D"
                    && matches!(
                        b.name.as_str(),
                        "animation-layers"
                            | "animation-node-overrides"
                            | "skin-joints"
                            | "imported-camera-overrides"
                            | "imported-light-overrides"
                    )
                {
                    let value = expression(&b.value, scope, owner)?;
                    match b.name.as_str() {
                        "animation-layers" => {
                            validate_animation_layers(&value.ty, value.span, scope)?
                        }
                        "animation-node-overrides" => validate_scene_record_list_type(
                            &value.ty,
                            value.span,
                            scope,
                            "Model3D animation-node-overrides",
                            &[("node", Type::String)],
                            builtins::SCENE_ANIMATION_NODE_OVERRIDE_OPTIONAL_FIELDS,
                        )?,
                        "imported-camera-overrides" => validate_scene_record_list_type(
                            &value.ty,
                            value.span,
                            scope,
                            "Model3D imported-camera-overrides",
                            &[("node", Type::String)],
                            builtins::SCENE_IMPORTED_CAMERA_OVERRIDE_OPTIONAL_FIELDS,
                        )?,
                        "imported-light-overrides" => validate_scene_record_list_type(
                            &value.ty,
                            value.span,
                            scope,
                            "Model3D imported-light-overrides",
                            &[("node", Type::String)],
                            builtins::SCENE_IMPORTED_LIGHT_OVERRIDE_OPTIONAL_FIELDS,
                        )?,
                        _ => {
                            validate_skin_joints(&value.ty, value.span, scope)?;
                            if !members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "geometry")) {
                                return fail(value.span, "Model3D skin-joints requires geometry.skin-weights");
                            }
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && matches!(b.name.as_str(), "geometry" | "morph-weights") {
                    let value = expression(&b.value, scope, owner)?;
                    if b.name == "geometry" {
                        let has_joints = members.iter().any(|member| {
                            matches!(
                                member, Member::Binding(binding) if binding.name == "skin-joints"
                            )
                        });
                        let weighted = validate_scene_geometry_record(
                            &value.ty, value.span, scope, has_joints,
                        )?;
                        if has_joints && !weighted {
                            return fail(
                                value.span,
                                "Model3D skin-joints requires geometry.skin-weights",
                            );
                        }
                    } else if !matches!(&value.ty, Type::Record(weights) if scope.records.get(weights.as_ref()).is_some_and(|schema| {
                        schema.variants.is_empty() && schema.fields.iter().all(|field| field.ty == Type::Float)
                    })) {
                        return fail(
                            value.span,
                            "Model3D morph-weights requires a record with float fields",
                        );
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && b.name == "random-instances" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_random_instance_settings(value.ty.clone(), value.span, scope)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && b.name == "instance-data" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_instance_channels(
                        value.ty.clone(),
                        scope,
                        value.span,
                        "instance-data",
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Camera3D" && b.name == "camera-projection" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_camera_projection(&value.ty, value.span, scope)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if let Some((required, optional)) = match (kind, b.name.as_str()) {
                    ("RigidBody3D", "inertia-matrix") => {
                        Some((builtins::PHYSICS_INERTIA_MATRIX_FIELDS, &[][..]))
                    }
                    ("RigidBody3D" | "CharacterController3D", "physics-material") => {
                        Some((&[][..], builtins::PHYSICS_MATERIAL_FIELDS))
                    }
                    _ => None,
                } {
                    let value = expression(&b.value, scope, owner)?;
                    let subject = format!("{kind} {}", b.name);
                    let Type::Record(record) = &value.ty else {
                        return fail(value.span, format!("{subject} requires a record"));
                    };
                    validate_scene_record_fields(
                        record, value.span, scope, &subject, required, optional,
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "RigidBody3D"
                    && b.name == "mass-mode"
                    && let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &b.value.kind
                    && serde_json::from_str::<String>(value).is_ok_and(|mode| {
                        !builtins::SCENE_PHYSICS_MASS_MODES
                            .iter()
                            .any(|(name, _)| *name == mode)
                    })
                {
                    return fail(b.value.span, "unknown RigidBody3D mass-mode");
                }
                if kind == "SceneView3D" && b.name == "environment-settings" {
                    let value = expression(&b.value, scope, owner)?;
                    let Type::Record(record) = &value.ty else {
                        return fail(
                            value.span,
                            "SceneView3D environment-settings requires a record",
                        );
                    };
                    let Some(schema) = scope
                        .records
                        .get(record.as_ref())
                        .filter(|schema| schema.variants.is_empty())
                    else {
                        return fail(
                            value.span,
                            "SceneView3D environment-settings requires a record",
                        );
                    };
                    for field in &schema.fields {
                        let Some((_, expected)) = builtins::SCENE_ENVIRONMENT_FIELDS
                            .iter()
                            .find(|(name, _)| *name == field.name)
                        else {
                            return fail(
                                value.span,
                                format!("unknown 3D environment field `{}`", field.name),
                            );
                        };
                        if &field.ty != expected {
                            return fail(
                                value.span,
                                format!(
                                    "3D environment field `{}` requires type {}",
                                    field.name,
                                    expected.name()
                                ),
                            );
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Model3D" && matches!(b.name.as_str(), "material" | "material-slots")
                    || matches!(kind, "Path3D" | "Decal3D") && b.name == "material"
                {
                    let value = expression(&b.value, scope, owner)?;
                    match &value.ty {
                        Type::MeshMaterial3D if b.name == "material" => {}
                        Type::Record(record) if b.name == "material" => {
                            validate_scene_material(&value, scope, record)?;
                        }
                        Type::Record(record) => {
                            validate_scene_material_slots(&value, scope, record)?;
                        }
                        _ => {
                            return fail(
                                value.span,
                                format!(
                                    "{kind} material bindings require a record or a meshmaterial3d material"
                                ),
                            );
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Path3D" && b.name == "path-points" {
                    let value = expression(&b.value, scope, owner)?;
                    validate_scene_records(
                        &value,
                        scope,
                        "3D path points",
                        builtins::PATH3D_WAYPOINT_FIELDS,
                        &[],
                    )?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "SceneView3D"
                    && matches!(
                        b.name.as_str(),
                        "model"
                            | "render-models"
                            | "scissor-rect"
                            | "lights"
                            | "environment-sky"
                            | "skybox-sky"
                            | "reflection-probes"
                            | "fog-volumes"
                            | "section-planes"
                            | "scene-effects"
                            | "scene-captures"
                            | "particle-emitters"
                            | "particle-instance-models"
                            | "particle-affectors"
                    )
                {
                    let value = expression(&b.value, scope, owner)?;
                    if b.name == "render-models" {
                        let Type::Record(record) = &value.ty else {
                            return fail(value.span, "3D viewport render-models requires a record");
                        };
                        validate_model_selection(
                            record,
                            scope,
                            value.span,
                            "3D viewport render-models",
                            &[],
                        )?;
                    } else if b.name == "scissor-rect" {
                        let Type::Record(record) = &value.ty else {
                            return fail(
                                value.span,
                                "3D viewport scissor requires a rectangle record",
                            );
                        };
                        for (field, expected) in builtins::SCENE_SCISSOR_FIELDS {
                            let actual = record_field_type(&scope.records, record, field);
                            if actual.as_ref() != Some(expected)
                                && !(*field == "enabled" && actual.is_none())
                            {
                                return fail(
                                    value.span,
                                    format!(
                                        "3D viewport scissor requires a {} field named `{field}`",
                                        expected.name()
                                    ),
                                );
                            }
                        }
                    } else if matches!(b.name.as_str(), "environment-sky" | "skybox-sky") {
                        let Type::Record(sky) = &value.ty else {
                            return fail(value.span, "3D sky input requires a sky record");
                        };
                        let Some(schema) = scope
                            .records
                            .get(sky.as_ref())
                            .filter(|schema| schema.variants.is_empty())
                        else {
                            return fail(value.span, "3D sky input requires a sky record");
                        };
                        for (name, expected) in builtins::SCENE_SKY_FIELDS {
                            if let Some(field) =
                                schema.fields.iter().find(|field| field.name == *name)
                                && field.ty != *expected
                            {
                                return fail(
                                    value.span,
                                    format!(
                                        "3D sky record requires a {} field named `{name}`",
                                        expected.name()
                                    ),
                                );
                            }
                        }
                        if let Some(uniforms) = schema
                            .fields
                            .iter()
                            .find(|field| field.name == "shader-uniforms")
                        {
                            let Type::Record(record) = &uniforms.ty else {
                                return fail(
                                    value.span,
                                    "3D sky shader-uniforms requires a record",
                                );
                            };
                            let Some(layout) = scope
                                .records
                                .get(record.as_ref())
                                .filter(|record| record.variants.is_empty())
                            else {
                                return fail(
                                    value.span,
                                    "3D sky shader-uniforms requires a record",
                                );
                            };
                            for field in &layout.fields {
                                if !builtins::SHADER_UNIFORM_TYPES.contains(&field.ty) {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D sky uniform `{}` has unsupported type {}",
                                            field.name,
                                            field.ty.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Some(textures) = schema
                            .fields
                            .iter()
                            .find(|field| field.name == "shader-textures")
                        {
                            validate_shader_texture_inputs(
                                &value,
                                scope,
                                &textures.ty,
                                "sky shader-textures",
                            )?;
                        }
                    } else if b.name == "lights" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D lights",
                            builtins::SCENE_LIGHT_FIELDS,
                            builtins::SCENE_LIGHT_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "particle-instance-models" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D particle instance models",
                            builtins::SCENE_PARTICLE_INSTANCE_MODEL_FIELDS,
                            &[],
                        )?;
                    } else if b.name == "particle-emitters" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D particle emitters",
                            builtins::SCENE_PARTICLE_FIELDS,
                            builtins::SCENE_PARTICLE_OPTIONAL_FIELDS,
                        )?;
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(lights) =
                                record_field_type(&scope.records, emitter, "particle-lights")
                        {
                            validate_scene_record_list_type(
                                &lights,
                                value.span,
                                scope,
                                "3D particle-lights",
                                builtins::SCENE_LIGHT_FIELDS,
                                builtins::SCENE_LIGHT_OPTIONAL_FIELDS,
                            )?;
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(variation) =
                                record_field_type(&scope.records, emitter, "color-variation")
                        {
                            let schema = match variation {
                                Type::Record(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(schema) = schema else {
                                return fail(
                                    value.span,
                                    "3D particle color-variation requires an RGBA record",
                                );
                            };
                            for (channel, expected) in
                                builtins::SCENE_PARTICLE_COLOR_VARIATION_FIELDS
                            {
                                if let Some(field) =
                                    schema.fields.iter().find(|field| field.name == *channel)
                                    && field.ty != *expected
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D particle color-variation requires a {} field named `{channel}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(bursts) =
                                record_field_type(&scope.records, emitter, "bursts")
                        {
                            let schema = match bursts {
                                Type::RecordList(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(schema) = schema else {
                                return fail(
                                    value.span,
                                    "3D bursts requires a list of emission event records",
                                );
                            };
                            let declares =
                                |name| schema.fields.iter().any(|field| field.name == name);
                            if declares("orientation") && !declares("position") {
                                return fail(
                                    value.span,
                                    "3D burst orientation requires a world position",
                                );
                            }
                            let required = builtins::SCENE_PARTICLE_BURST_FIELDS;
                            let optional = builtins::SCENE_PARTICLE_BURST_OPTIONAL_FIELDS;
                            for (name, expected) in required.iter().chain(optional) {
                                let field = schema.fields.iter().find(|field| field.name == *name);
                                if (required.iter().any(|(field, _)| field == name)
                                    || field.is_some())
                                    && field.map(|field| &field.ty) != Some(expected)
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D bursts requires a {} field named `{name}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(track) =
                                record_field_type(&scope.records, emitter, "emission-track")
                        {
                            let keys = match track {
                                Type::RecordList(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(keys) = keys else {
                                return fail(
                                    value.span,
                                    "3D emission-track requires a list of keyframe records",
                                );
                            };
                            for (name, expected) in builtins::SCENE_PARTICLE_EMISSION_KEY_FIELDS {
                                let field = keys.fields.iter().find(|field| field.name == *name);
                                if (*name != "orientation" || field.is_some())
                                    && field.map(|field| &field.ty) != Some(expected)
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D emission-track requires a {} field named `{name}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                        if let Type::RecordList(emitter) = &value.ty
                            && let Some(animation) =
                                record_field_type(&scope.records, emitter, "emission-animation")
                        {
                            let schema = match animation {
                                Type::Record(name) => scope
                                    .records
                                    .get(name.as_ref())
                                    .filter(|schema| schema.variants.is_empty()),
                                _ => None,
                            };
                            let Some(schema) = schema else {
                                return fail(value.span, "3D emission-animation requires a record");
                            };
                            if !schema
                                .fields
                                .iter()
                                .any(|field| matches!(field.name.as_str(), "mesh" | "mesh-asset"))
                            {
                                return fail(
                                    value.span,
                                    "3D emission-animation requires mesh or mesh-asset",
                                );
                            }
                            for (name, expected) in
                                builtins::SCENE_PARTICLE_EMISSION_ANIMATION_FIELDS
                            {
                                let field = schema.fields.iter().find(|field| field.name == *name);
                                if (matches!(*name, "node" | "clip") || field.is_some())
                                    && field.map(|field| &field.ty) != Some(expected)
                                {
                                    return fail(
                                        value.span,
                                        format!(
                                            "3D emission-animation requires a {} field named `{name}`",
                                            expected.name()
                                        ),
                                    );
                                }
                            }
                        }
                    } else if b.name == "particle-affectors" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D particle affectors",
                            builtins::SCENE_PARTICLE_AFFECTOR_FIELDS,
                            builtins::SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "section-planes" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D section planes",
                            builtins::SCENE_SECTION_PLANE_FIELDS,
                            builtins::SCENE_SECTION_PLANE_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "fog-volumes" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D fog volumes",
                            builtins::SCENE_FOG_VOLUME_FIELDS,
                            builtins::SCENE_FOG_VOLUME_OPTIONAL_FIELDS,
                        )?;
                    } else if b.name == "scene-captures" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D scene captures",
                            builtins::SCENE_CAPTURE_FIELDS,
                            builtins::SCENE_CAPTURE_OPTIONAL_FIELDS,
                        )?;
                        if let Type::RecordList(capture) = &value.ty
                            && let Some(effects) =
                                record_field_type(&scope.records, capture, "effects")
                        {
                            validate_scene_effect_list(
                                &effects,
                                value.span,
                                scope,
                                "3D capture effects",
                            )?;
                        }
                        if let Type::RecordList(capture) = &value.ty
                            && let Some(material) =
                                record_field_type(&scope.records, capture, "override-material")
                        {
                            validate_capture_material(&value, scope, &material)?;
                        }
                        if let Type::RecordList(capture) = &value.ty
                            && let Some(textures) =
                                record_field_type(&scope.records, capture, "augment-textures")
                        {
                            validate_shader_texture_inputs(
                                &value,
                                scope,
                                &textures,
                                "augment-textures",
                            )?;
                        }
                        if let Type::RecordList(capture) = &value.ty {
                            if let Some(outputs) =
                                record_field_type(&scope.records, capture, "color-attachments")
                            {
                                validate_scene_record_list_type(
                                    &outputs,
                                    value.span,
                                    scope,
                                    "3D capture color attachments",
                                    &[("name", Type::String)],
                                    &[("format", Type::String), ("main", Type::Bool)],
                                )?;
                            }
                            if let Some(attachment) = record_field_type(
                                &scope.records,
                                capture,
                                "depth-stencil-attachment",
                            ) {
                                let Type::Record(record) = attachment else {
                                    return fail(
                                        value.span,
                                        "3D capture depth-stencil-attachment requires a record",
                                    );
                                };
                                validate_scene_record_fields(
                                    &record,
                                    value.span,
                                    scope,
                                    "3D capture depth-stencil-attachment",
                                    &[],
                                    &[
                                        ("depth-name", Type::String),
                                        ("stencil-name", Type::String),
                                        ("format", Type::String),
                                    ],
                                )?;
                            }
                            validate_capture_models(capture, scope, value.span)?;
                            validate_capture_shader_constants(capture, scope, value.span)?;
                            if let Some(uniforms) =
                                record_field_type(&scope.records, capture, "augment-uniforms")
                            {
                                validate_shader_uniform_record(
                                    &uniforms,
                                    scope,
                                    value.span,
                                    "3D capture augment-uniforms",
                                )?;
                            }
                            if let Some(state) =
                                record_field_type(&scope.records, capture, "pipeline-state")
                            {
                                validate_capture_pipeline_state(state, scope, value.span, false)?;
                            }
                            if let Some(subpasses) =
                                record_field_type(&scope.records, capture, "subpasses")
                            {
                                validate_scene_record_list_type(
                                    &subpasses,
                                    value.span,
                                    scope,
                                    "3D capture subpasses",
                                    &[],
                                    builtins::SCENE_CAPTURE_SUBPASS_FIELDS,
                                )?;
                                if let Type::RecordList(subpass) = subpasses {
                                    validate_capture_models(&subpass, scope, value.span)?;
                                    validate_capture_shader_constants(&subpass, scope, value.span)?;
                                    if let Some(uniforms) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "augment-uniforms",
                                    ) {
                                        validate_shader_uniform_record(
                                            &uniforms,
                                            scope,
                                            value.span,
                                            "3D capture subpass augment-uniforms",
                                        )?;
                                    }
                                    if let Some(textures) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "augment-textures",
                                    ) {
                                        validate_shader_texture_inputs(
                                            &value,
                                            scope,
                                            &textures,
                                            "augment-textures",
                                        )?;
                                    }
                                    if let Some(state) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "pipeline-state",
                                    ) {
                                        validate_capture_pipeline_state(
                                            state, scope, value.span, true,
                                        )?;
                                    }
                                    if let Some(material) = record_field_type(
                                        &scope.records,
                                        &subpass,
                                        "override-material",
                                    ) {
                                        validate_capture_material(&value, scope, &material)?;
                                    }
                                }
                            }
                        }
                    } else if b.name == "scene-effects" {
                        validate_scene_effect_list(
                            &value.ty,
                            value.span,
                            scope,
                            "3D effect passes",
                        )?;
                    } else if b.name == "reflection-probes" {
                        validate_scene_records(
                            &value,
                            scope,
                            "3D reflection probes",
                            builtins::SCENE_REFLECTION_FIELDS,
                            builtins::SCENE_REFLECTION_OPTIONAL_FIELDS,
                        )?;
                    } else {
                        validate_scene_model(&value, scope)?;
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if matches!(
                    (kind, b.name.as_str()),
                    ("CustomRender", "shader-uniforms") | ("SceneView3D", "scene-effect-uniforms")
                ) {
                    if b.two_way {
                        return fail(
                            b.span,
                            format!("{} requires a one-way record binding", b.name),
                        );
                    }
                    let value = expression(&b.value, scope, owner)?;
                    validate_shader_uniform_record(&value.ty, scope, value.span, &b.name)?;
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "Rectangle"
                    && matches!(
                        b.name.as_str(),
                        "canvas-commands"
                            | "canvas-request-commands"
                            | "canvas-request-sources"
                            | "canvas-image-requests"
                    )
                {
                    if b.two_way {
                        return fail(
                            b.span,
                            format!("{} requires a one-way model binding", b.name),
                        );
                    }
                    let value = expression(&b.value, scope, owner)?;
                    let Type::RecordList(outer) = &value.ty else {
                        return fail(b.span, format!("{} requires a record model", b.name));
                    };
                    match b.name.as_str() {
                        "canvas-image-requests" => {
                            for (field, ty) in builtins::CANVAS_IMAGE_REQUEST_FIELDS {
                                if record_field_type(&scope.records, outer, field).as_ref()
                                    != Some(ty)
                                {
                                    return fail(
                                        b.span,
                                        format!(
                                            "Canvas image request requires a {} field named `{field}`",
                                            ty.name()
                                        ),
                                    );
                                }
                            }
                        }
                        "canvas-request-sources" => {
                            validate_canvas_snapshot_source(scope, outer, b.span)?
                        }
                        _ => validate_canvas_commands(scope, outer, b.span)?,
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "StandardTableView" && b.name == "columns-model" {
                    // Lowered together with the row schema from the model binding.
                    continue;
                }
                if kind == "StandardTableView" && b.name == "model" {
                    let value = expression(&b.value, scope, owner)?;
                    let Type::RecordList(name) = &value.ty else {
                        return fail(b.span, "StandardTableView model requires a record list");
                    };
                    let mut editable = false;
                    for member in members {
                        if let Member::Binding(field) = member
                            && field.name == "row-header-field"
                        {
                            check_table_display_field(
                                field,
                                &scope.records,
                                name,
                                "row-header-field",
                            )?;
                        }
                        let Member::Element(column) = member else {
                            continue;
                        };
                        if column.ty != "TableColumn" {
                            continue;
                        }
                        check_standard_column(column, &scope.records, name)?;
                        editable |= column.members.iter().any(|member| {
                            matches!(member, Member::Binding(binding) if binding.name == "editable")
                        });
                    }
                    if let Some(columns) = named_binding(members, "columns-model") {
                        editable |= lower_model_columns(columns, name, scope, owner, lowered)?;
                    }
                    if editable {
                        let ExprKind::Reference(reference) = &b.value.kind else {
                            return fail(
                                b.span,
                                "editable columns require a writable model property",
                            );
                        };
                        scope.property(owner, reference, true, b.value.span)?;
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                if kind == "StandardListView" && b.name == "model" {
                    let value = expression(&b.value, scope, owner)?;
                    match &value.ty {
                        Type::StringList if text_role.is_none() => {}
                        Type::RecordList(name) => {
                            let field = text_role.as_deref().unwrap_or("text");
                            if record_field_type(&scope.records, name, field) != Some(Type::String)
                            {
                                return fail(
                                    b.span,
                                    format!(
                                        "StandardListView model requires a string field named `{field}`"
                                    ),
                                );
                            }
                        }
                        Type::StringList => {
                            return fail(
                                b.span,
                                "StandardListView text-role requires a record model",
                            );
                        }
                        _ => {
                            return fail(
                                b.span,
                                "StandardListView model requires [string] or a record list",
                            );
                        }
                    }
                    lowered.push(LoweredMember::Binding(ir::Binding {
                        initial: b.initial,
                        name: b.name.clone(),
                        value,
                        span: b.span,
                    }));
                    continue;
                }
                let placement = if instance && !secondary_content {
                    layout_item_property(&b.name)
                } else {
                    None
                };
                let ty = if b.name == "current-value"
                    && let Some(combo) = &combo
                {
                    combo.value_type.clone()
                } else if let Some(ty) = &placement {
                    ty.clone()
                } else if instance {
                    let (_, ty) =
                        scope.property(owner, &format!("self.{}", b.name), false, b.span)?;
                    if let Some(declaration) = scope.owners[owner].properties.get(b.name.as_str()) {
                        if !matches!(declaration.visibility.as_str(), "in" | "in-out")
                            || declaration.mode == ast::PropertyMode::Formula
                        {
                            return fail(b.span, format!("property `{}` is read-only", b.name));
                        }
                        scope.reference(b.span, &b.name, 0, declaration.span, &b.name);
                    }
                    ty
                } else {
                    builtin_property(source_kind, &b.name).ok_or_else(|| Diagnostic {
                        span: b.span,
                        message: format!("unknown property `{}.{}`", kind, b.name),
                    })?
                };
                let value = if let Some(value) = anchor_reference(&b.name, &b.value, scope, owner)?
                {
                    value
                } else if relative_size(kind, &b.name, &ty) {
                    let value = expression(&b.value, scope, owner)?;
                    if value.ty == Type::Percent {
                        value
                    } else {
                        coerce(value, ty)?
                    }
                } else {
                    expression_as(&b.value, scope, owner, ty)?
                };
                if kind == "StackView" && b.name == "initial-page" {
                    scope.check_stack_route(owner, &value)?;
                }
                if kind == "Area2D"
                    && b.name == "area-shape"
                    && value.op == "literal"
                    && !serde_json::from_str::<String>(&value.value).is_ok_and(|name| {
                        builtins::AREA_2D_SHAPES
                            .iter()
                            .any(|(shape, _)| *shape == name)
                    })
                {
                    return fail(
                        b.value.span,
                        "Area2D area-shape requires rectangle, ellipse, or capsule",
                    );
                }
                if kind == "TreeRow"
                    && matches!(b.name.as_str(), "key" | "parent-key")
                    && !scope.repeat_source.as_ref().is_some_and(|repeat| {
                        value.op == "get_field" && is_record_projection(&value, &repeat.item)
                    })
                {
                    return fail(
                        b.span,
                        format!(
                            "TreeRow {} requires an integer field of the repeated record",
                            b.name
                        ),
                    );
                }
                if b.name == "cross-axis-alignment"
                    && value.op == "literal"
                    && value.value == "auto"
                {
                    return fail(b.span, "`auto` is only valid for cross-axis-self-alignment");
                }
                let binding = ir::Binding {
                    initial: b.initial,
                    name: b.name.clone(),
                    value,
                    span: b.span,
                };
                lowered.push(if placement.is_some() {
                    LoweredMember::InstanceLayout(binding)
                } else {
                    LoweredMember::Binding(binding)
                });
            }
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
                if !handlers.insert(&h.name) {
                    return fail(h.span, "duplicate instance callback handler");
                }
                let mut callback = lower_callable(info, Some(h), scope, owner)?;
                callback.span = h.span;
                callback.alias = None;
                lowered.push(LoweredMember::InstanceHandler(callback));
            }
            Member::Handler(h) if scope.callback_info(owner, &h.name).is_some() => {}
            Member::Handler(h) if !root || control_event(kind, &h.name) => {
                if has_action && linked_action_owns_handler(&h.name) {
                    return fail(h.span, "activation handler belongs to the linked Action");
                }
                if !builtin_event(kind, &h.name) {
                    return fail(h.span, format!("unknown event `{kind}.{}`", h.name));
                }
                let close_requested = is_window(kind) && h.name == "close-requested";
                let gamepad_changed = is_window(kind) && h.name == builtins::GAMEPAD_CHANGED;
                let application_state_changed =
                    is_window(kind) && h.name == builtins::APPLICATION_STATE_CHANGED;
                let leave_requested = kind == "StackPage" && h.name == "leave-requested";
                let scrolled = matches!(h.name.as_str(), "scrolled" | "flicked");
                let row_link_event = kind == "StyledText"
                    && h.name == "link-activated"
                    && scope.repeat_source.is_some();
                if (close_requested || gamepad_changed || application_state_changed) && !root {
                    return fail(
                        h.span,
                        format!("{} requires the component's root Window", h.name),
                    );
                }
                if id.is_none()
                    && !virtual_delegate
                    && !matches!(kind, "MenuItem" | "Shortcut")
                    && !close_requested
                    && !gamepad_changed
                    && !application_state_changed
                    && !(builtins::push_button(kind)
                        && named_binding(members, "checkable").is_some()
                        && matches!(h.name.as_str(), "clicked" | "toggled"))
                    && !row_link_event
                    && !(root && scrolled)
                    && !(root
                        && matches!(
                            kind,
                            "ListView"
                                | "GridView"
                                | "StandardListView"
                                | "SwipeView"
                                | "SwipeDelegate"
                                | "TabBar"
                                | "PageIndicator"
                                | "Calendar"
                                | "MonthGrid"
                                | "TimePicker"
                                | "TimePickerPopup"
                                | "DatePickerPopup"
                                | "ColorPickerPopup"
                                | "FontPickerPopup"
                                | "StackView"
                                | "TreeView"
                                | "TableView"
                                | "StandardTableView"
                                | "TextEdit"
                                | "TextArea"
                                | "Dialog"
                                | "Drawer"
                                | "SplitView"
                                | "RangeSlider"
                                | "Dial"
                                | "DoubleSpinBox"
                                | "SearchField"
                                | "Tumbler"
                                | "PathView"
                                | "DelayButton"
                                | "CheckBox"
                                | "GroupBox"
                                | "Expander"
                                | "FocusScope"
                                | "WheelHandler"
                                | "HoverHandler"
                                | "TouchArea"
                        ))
                {
                    return fail(
                        h.span,
                        "elements with handlers require an id (`name := Button { ... }`)",
                    );
                }
                let scene_parameters = if kind == "Repeater3D" {
                    let delegate = scene_repeater_delegate(members).ok_or_else(|| Diagnostic {
                        span: h.span,
                        message: "invalid Repeater3D delegate".into(),
                    })?;
                    Some(builtins::scene_repeater_event_types(delegate))
                } else {
                    None
                };
                let parameter_types = if let Some(types) = &scene_parameters {
                    types.as_slice()
                } else if let Some(types) =
                    builtins::area_2d_crossing_parameters(kind, &h.name, h.parameters.len())
                {
                    types
                } else {
                    event_parameters(
                        kind,
                        &h.name,
                        combo.as_ref().map(|combo| &combo.value_type),
                        h.span,
                    )?
                };
                if h.parameters.len() != parameter_types.len() {
                    let message = if kind == "Area2D" && h.name == "area-crossed" {
                        "event area-crossed expects a string tag, an int handle and an optional float fraction".into()
                    } else if parameter_types.is_empty() {
                        format!("event {} takes no parameters", h.name)
                    } else if kind == "Repeater3D" {
                        format!(
                            "event {} expects an int index and a {} handle",
                            h.name,
                            parameter_types[1].name()
                        )
                    } else if kind == "GameClock" {
                        "event step expects delta: float, elapsed: float and tick: int".into()
                    } else if kind == "FrameAnimation" {
                        "event triggered expects frame-time: float, elapsed-time: float and current-frame: int".into()
                    } else if kind == "RangeSlider" {
                        format!("event {} expects two float parameters", h.name)
                    } else if matches!(
                        h.name.as_str(),
                        "current-cell-changed" | "column-moved" | "tab-moved" | "page-moved"
                    ) {
                        format!("event {} expects two int parameters", h.name)
                    } else if h.name == "tab-close-requested" {
                        "event tab-close-requested expects an int index and a string value".into()
                    } else if gamepad_changed {
                        format!(
                            "event {} expects {} parameters",
                            h.name,
                            parameter_types.len()
                        )
                    } else if h.name == "row-moved" {
                        "event row-moved expects three int parameters".into()
                    } else if kind == "StackView" {
                        format!("event {} expects a string page and an int depth", h.name)
                    } else if leave_requested {
                        "event leave-requested expects a string destination and a bool removing flag".into()
                    } else {
                        format!(
                            "event {} expects one {} parameter",
                            h.name,
                            parameter_types[0].name()
                        )
                    };
                    return fail(h.span, message);
                }
                let parameters = h
                    .parameters
                    .iter()
                    .zip(parameter_types)
                    .map(|(name, ty)| {
                        check_name(name, h.span)?;
                        Ok(ast::Parameter {
                            name: name.clone(),
                            ty: ty.clone(),
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                if !handlers.insert(&h.name) {
                    return fail(h.span, "duplicate event handler");
                }
                let mut handler_scope = scope.clone();
                let hit_test = kind == "TouchArea" && h.name == "hit-test";
                handler_scope.effects_allowed = !hit_test;
                let row_button_event =
                    builtins::push_button(kind) && matches!(h.name.as_str(), "clicked" | "toggled");
                if !virtual_delegate && !row_button_event && !row_link_event {
                    handler_scope.parameters.clear();
                    handler_scope.parameter_sites.clear();
                    handler_scope.slot_aliases.clear();
                }
                handler_scope.record_handler_parameters(h);
                handler_scope.parameters.extend(
                    parameters
                        .iter()
                        .map(|parameter| (parameter.name.clone(), parameter.ty.clone())),
                );
                let mut body = statement_block(&h.statements, &mut handler_scope, owner)?;
                let result = if let Some(ty) = event_return_type(kind, &h.name) {
                    let Some(expr) = &h.result else {
                        let message = if ty == Type::Bool {
                            format!("{} must return a bool", h.name)
                        } else {
                            "input handlers must return EventResult.accept or EventResult.reject"
                                .into()
                        };
                        return fail(h.span, message);
                    };
                    Some(expression_as(expr, &handler_scope, owner, ty)?)
                } else {
                    if let Some(expr) = &h.result {
                        body.push(discarded_call(expr, &handler_scope, owner)?);
                    }
                    None
                };
                lowered.push(LoweredMember::Handler(ir::Callback {
                    name: h.name.clone(),
                    parameters,
                    body,
                    span: h.span,
                    result,
                    pure: false,
                    alias: None,
                    has_handler: true,
                    composed_body: handler_scope.caller_lexical_scope(owner) != 0,
                }));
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

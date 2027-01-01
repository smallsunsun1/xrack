//! Complete qualified properties, states, fields, and receiver methods.

use super::*;

pub(super) fn add_state_properties(
    index: &Index<'_>,
    owner: usize,
    timing: bool,
    items: &mut Items<'_>,
) {
    let role = index.scopes[owner].role;
    let kind = match role {
        Role::Element { kind, .. } => kind,
        Role::Component { base, .. } => index.builtin_base(base).map_or(base, |kind| kind.name()),
        _ => return,
    };
    let instance = matches!(role, Role::Element { .. }) && !is_builtin(kind);
    let properties = xrack_ir::builtin_schema::named(kind)
        .into_iter()
        .flat_map(|spec| &spec.properties)
        .map(|prop| prop.name());
    let layout = instance
        .then(xrack_ir::semantic::layout_item_property_names)
        .into_iter()
        .flatten();
    for property in properties.chain(layout) {
        if !anchor_completion_allowed(index, owner, property) {
            continue;
        }
        let ty = if instance {
            layout_item_property(property)
        } else {
            state_property(kind, property)
        };
        if let Some(ty) = ty
            && (!timing || builtins::animation_value_type(&ty))
        {
            items.add(property, PROPERTY, &ty.name());
        }
    }
    if instance && !timing {
        for member in index.members(owner, true) {
            if matches!(member.visibility.as_str(), "in" | "in-out") && member.ty.is_some() {
                items.member(member);
            }
        }
    }
}

pub(super) fn qualified<'a>(
    index: &Index<'a>,
    scope: usize,
    head: &[&Token<'a>],
    items: &mut Items<'a>,
    workspace: Option<(&Workspace<'_>, &[Token<'_>])>,
) {
    let in_handler = matches!(
        index.scopes[scope].role,
        Role::Handler | Role::StatementBlock
    );
    let mut receiver = Vec::new();
    for pair in head.rchunks_exact(2) {
        if pair[1].text != "." || !name(pair[0].text) {
            break;
        }
        receiver.push(pair[0].text);
    }
    let Some(first) = receiver.pop() else {
        return;
    };
    if head.first().is_some_and(|t| t.text == "on")
        && receiver.is_empty()
        && let Some(owner) = index.item_owner(scope, first)
    {
        for member in index
            .members(owner, true)
            .into_iter()
            .filter(|member| member.is_signal)
        {
            items.callback_handler(member);
        }
        return;
    }
    if first == "root"
        && let [name] = receiver.as_slice()
        && let Some(owner) = index.component(scope)
        && let Some(signal) = index
            .members(owner, false)
            .into_iter()
            .find(|m| m.is_signal && m.name == *name)
    {
        if in_handler && index.effects_allowed(scope) {
            items.add("emit", FUNCTION, &signal.signature("emit"));
        }
        return;
    }
    if receiver.is_empty()
        && head.iter().any(|token| token.text == "<->")
        && let Some(declaration) = head.windows(2).find(|pair| pair[0].text == "callback")
    {
        // Aliases have two static endpoints. Global callbacks are callable
        // but cannot be aliased. Built-in events always have side effects.
        let Some(owner) = index.item_owner(scope, first) else {
            return;
        };
        let context = index.item_context(owner);
        if context.repeated || index.item_context(scope).repeated {
            return;
        }
        let pure = head.iter().any(|token| token.text == "pure");
        let kind = match index.scopes[owner].role {
            Role::Element { kind, .. } | Role::Component { base: kind, .. } => kind,
            _ => return,
        };
        if !pure
            && !index.action_links.contains(&owner)
            && let Some(spec) = xrack_ir::builtin_schema::named(kind)
        {
            for event in &spec.events {
                if context.permits_event(event) {
                    items.add(event.name, FUNCTION, "event");
                }
            }
        }
        for member in index.members(owner, true) {
            if member.is_callback
                && (member.file.is_some() || member.range != declaration[1].range)
                && (!pure || index.callback_is_pure(member))
            {
                items.member(member);
            }
        }
        return;
    }
    if let Some(global) = index.declared_component(first)
        && matches!(
            index.scopes[global].role,
            Role::Component { base: "global", .. }
        )
        && receiver.is_empty()
    {
        for member in index.members(global, true) {
            items.member(member);
        }
        return;
    }
    if receiver.is_empty()
        && index.imported_globals.contains(first)
        && let Some(members) = index.imported_members.get(first)
    {
        for member in members {
            items.member(member);
        }
        return;
    }
    if receiver.is_empty()
        && builtins::NAMESPACES.contains(&first)
        && index.builtin_namespace_visible(scope, first)
    {
        let statement = in_handler && head.len() == 2 && index.effects_allowed(scope);
        if first == "Model" {
            for function in builtins::MODEL_LAMBDAS {
                if function.name != "filter" {
                    items.add(function.name, FUNCTION, &function.signature());
                }
            }
        }
        for function in builtins::FUNCTIONS
            .iter()
            .filter(|function| function.namespace == first)
        {
            if function.result.is_some() || statement {
                items.add(function.member, FUNCTION, &function.signature());
            }
        }
        for constant in builtins::CONSTANTS
            .iter()
            .filter(|constant| constant.namespace == first)
        {
            items.add(constant.member, FIELD, "float constant");
        }
        return;
    }
    if receiver.is_empty()
        && let Some(ty) = Type::parse(first)
    {
        for &variant in ty.enum_variants() {
            items.add(variant, ENUM_MEMBER, first);
        }
    }
    if receiver.is_empty()
        && index.ancestors(scope).any(|scope| {
            index
                .members(scope, false)
                .into_iter()
                .any(|member| member.name == first && member.ty == Some(Type::Image))
        })
    {
        items.words("width height", FIELD, "read-only int");
        return;
    }
    if let Some(ty) = index
        .ancestors(scope)
        .find_map(|scope| {
            index
                .members(scope, false)
                .into_iter()
                .find(|member| member.name == first)?
                .ty
                .clone()
        })
        .filter(|ty| {
            ty.builtin_fields()
                .iter()
                .any(|field| ty.input_field(field).is_some())
        })
    {
        complete_builtin_fields(ty, receiver.iter().rev().copied(), items);
        return;
    }
    if receiver.is_empty()
        && let Some(arrow) = head.iter().rposition(|t| t.text == "=>")
        && let [model, comma, parameter] = &head[arrow.saturating_sub(3)..arrow]
        && parameter.text == first
        && comma.text == ","
        && let Some(component) = index.component(scope)
        && let Some((Type::RecordList(row), _)) = index.typed_member(component, model.text)
    {
        let row = row.split('<').next().unwrap_or(&row);
        for field in index
            .imported_members
            .get(row)
            .map_or_else(|| index.record(row), Vec::as_slice)
        {
            items.member(field);
        }
        return;
    }
    let owner = index.item_owner(scope, first);
    let role = index.scopes[scope].role;
    if receiver.is_empty()
        && let Some(owner) = owner
        && matches!(role, Role::State | Role::StateTransition)
        && !head.iter().any(|token| matches!(token.text, ":" | "<-"))
    {
        add_state_properties(index, owner, matches!(role, Role::StateTransition), items);
        return;
    }
    if receiver.is_empty()
        && let Some(owner) = owner
        && head.iter().any(|token| token.text == "<->")
        && head.iter().any(|token| token.text == "property")
    {
        let kind = match index.scopes[owner].role {
            Role::Element { kind, .. } | Role::Component { base: kind, .. } => kind,
            _ => "",
        };
        for property in xrack_ir::builtin_schema::named(kind)
            .into_iter()
            .flat_map(|spec| &spec.properties)
        {
            let property = property.name();
            if property == "text" && index.writable_styled_content.contains(&owner) {
                continue;
            }
            if let Some(ty) = control_alias_type(kind, property) {
                items.add(property, PROPERTY, &ty.name());
            }
        }
    }
    if receiver.is_empty()
        && let Some(owner) = owner
    {
        let kind = match index.scopes[owner].role {
            Role::Element { kind, .. } | Role::Component { base: kind, .. } => kind,
            _ => "",
        };
        builtin::receiver(
            index,
            owner,
            kind,
            in_handler && index.effects_allowed(scope),
            head.len() == 2,
            items,
        );
    }
    let mut fields = receiver.into_iter().rev().peekable();
    let receiver_type = if let Some(owner) = owner {
        let Some(field) = fields.next() else {
            for member in index.members(owner, false) {
                if member.is_signal {
                    if first == "root" && in_handler && index.effects_allowed(scope) {
                        items.add(
                            &member.name,
                            FUNCTION,
                            &format!("signal {}", member.signature(&member.name)),
                        );
                    }
                } else {
                    items.member(member);
                }
            }
            let kind = match index.scopes[owner].role {
                Role::Element { kind, .. } => kind,
                Role::Component { base, .. } => {
                    index.builtin_base(base).map_or(base, |kind| kind.name())
                }
                _ => return,
            };
            if matches!(index.scopes[owner].role, Role::Component { .. }) {
                builtin::receiver(
                    index,
                    owner,
                    kind,
                    in_handler && index.effects_allowed(scope),
                    head.len() == 2,
                    items,
                );
            }
            return;
        };
        index.typed_member(owner, field)
    } else if index.imported_globals.contains(first) {
        // A global exposes properties whose record types may be private to
        // its defining module. Resolve the remaining path in that module.
        fields.next().and_then(|field| {
            let member = index
                .imported_members
                .get(first)?
                .iter()
                .find(|m| m.name == field)?;
            Some((member.ty.clone()?, member.type_file.clone()))
        })
    } else if let Some(global) = index.declared_component(first)
        && matches!(
            index.scopes[global].role,
            Role::Component { base: "global", .. }
        )
    {
        fields
            .next()
            .and_then(|field| index.typed_member(global, field))
    } else if first == "option-data" {
        index
            .combo_option_data(scope)
            .and_then(|(ty, file)| Some((ty?, file)))
    } else {
        index.ancestors(scope).find_map(|scope| {
            let member = index
                .members(scope, false)
                .into_iter()
                .find(|member| member.name == first)?;
            Some((member.ty.clone()?, member.type_file.clone()))
        })
    };
    let Some((mut ty, mut file)) = receiver_type else {
        return;
    };
    let mut imports = None;
    let mut modules = BTreeMap::new();
    loop {
        match ty {
            Type::Record(record) => {
                let local = index.record(&record);
                let members = if file.is_none() && !local.is_empty() {
                    local
                } else if let Some((workspace, tokens)) = workspace {
                    let imports = imports.get_or_insert_with(|| workspace.import_targets(tokens));
                    workspace
                        .record_fields(&record, file.as_deref(), imports, &mut modules)
                        .unwrap_or_default()
                } else {
                    return;
                };
                let Some(field) = fields.next() else {
                    for member in members {
                        items.member(member);
                    }
                    return;
                };
                let Some(member) = members.iter().find(|member| member.name == field) else {
                    return;
                };
                let Some(next) = member.ty.clone() else {
                    return;
                };
                ty = next;
                file.clone_from(&member.type_file);
            }
            Type::Image if fields.peek().is_none() => {
                items.words("width height", FIELD, "read-only int");
                return;
            }
            ty if !ty.builtin_fields().is_empty() => {
                complete_builtin_fields(ty, fields, items);
                return;
            }
            _ => return,
        }
    }
}

fn complete_builtin_fields<'a>(
    mut ty: Type,
    fields: impl Iterator<Item = &'a str>,
    items: &mut Items,
) {
    for field in fields {
        let Some(next) = ty.builtin_field(field).map(|field| field.ty) else {
            return;
        };
        ty = next;
    }
    for &field in ty.builtin_fields() {
        if let Some(result) = ty.builtin_field(field).map(|field| field.ty) {
            let detail = if result == Type::Hit3DList {
                "[hit3d]".into()
            } else {
                result.name()
            };
            items.add(field, FIELD, &detail);
        }
    }
}

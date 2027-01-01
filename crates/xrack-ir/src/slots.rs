use std::collections::{BTreeMap, BTreeSet};

use xrack_syntax::ast::{
    Binding, Component, Diagnostic, Element, Expr, ExprKind, Handler, Member, PlacementCaller,
    PlacementScope, Property, PropertyMode, Span,
};

use crate::semantic::{is_builtin, layout_item_property};

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Names {
    pub root: String,
    pub ids: BTreeMap<String, String>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct PlacedComponent {
    pub component: Component,
    pub scopes: Vec<Names>,
}

type Result<T> = std::result::Result<T, Diagnostic>;

fn error(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(span, message.into())
}

type SlotContents = BTreeMap<String, Vec<Member>>;
type SlotDeclarations = BTreeMap<String, Vec<String>>;

#[derive(Default)]
struct SlotFill {
    members: Vec<Member>,
    parameters: BTreeMap<String, (String, Span)>,
}

type SlotFills = BTreeMap<String, SlotFill>;

fn split_content(
    members: Vec<Member>,
    component: &str,
    declarations: &SlotDeclarations,
) -> Result<(SlotFills, Vec<Member>)> {
    let mut content = SlotFills::new();
    let mut overrides = Vec::new();
    for member in members {
        match member {
            Member::Element(_) | Member::Children(_) | Member::SlotMarker { .. } => {
                content
                    .entry(String::new())
                    .or_default()
                    .members
                    .push(member);
            }
            Member::SlotFill {
                name,
                parameters,
                members,
                span,
            } => {
                let arguments = declarations.get(&name).ok_or_else(|| {
                    error(span, format!("component {component} has no slot {name}"))
                })?;
                if arguments.len() != parameters.len() {
                    return Err(error(
                        span,
                        format!("slot {name} expects {} parameters", arguments.len()),
                    ));
                }
                let mut aliases = BTreeMap::new();
                for ((parameter, span), argument) in parameters.into_iter().zip(arguments) {
                    crate::semantic::check_name(&parameter, span)?;
                    if aliases
                        .insert(parameter.clone(), (argument.clone(), span))
                        .is_some()
                    {
                        return Err(error(span, format!("duplicate slot parameter {parameter}")));
                    }
                }
                if content
                    .insert(
                        name.clone(),
                        SlotFill {
                            members,
                            parameters: aliases,
                        },
                    )
                    .is_some()
                {
                    return Err(error(
                        span,
                        format!("slot {name} was supplied more than once"),
                    ));
                }
            }
            _ => overrides.push(member),
        }
    }
    Ok((content, overrides))
}

fn collect_slots(
    members: &[Member],
    declared: &mut SlotDeclarations,
    repeat_parameters: &BTreeSet<String>,
    conditional_or_repeated: bool,
) -> Result<()> {
    for member in members {
        let (name, arguments, span) = match member {
            Member::Children(span) => ("", &[][..], *span),
            Member::SlotMarker {
                name,
                arguments,
                span,
            } => (name.as_str(), arguments.as_slice(), *span),
            Member::Element(element) => {
                let mut available = repeat_parameters.clone();
                if let Some(repeat) = &element.repeat {
                    available.insert(repeat.item.clone());
                    available.extend(repeat.index.iter().cloned());
                }
                collect_slots(
                    &element.members,
                    declared,
                    &available,
                    conditional_or_repeated
                        || element.condition.is_some()
                        || element.repeat.is_some(),
                )?;
                continue;
            }
            _ => continue,
        };
        if name.is_empty() && conditional_or_repeated {
            return Err(error(
                span,
                "@children requires an unconditional, non-repeated parent",
            ));
        }
        if let Some(argument) = arguments
            .iter()
            .find(|arg| !repeat_parameters.contains(*arg))
        {
            return Err(error(
                span,
                format!("slot argument {argument} must be a surrounding repeat item or index"),
            ));
        }
        if declared.insert(name.into(), arguments.to_vec()).is_some() {
            let message = if name.is_empty() {
                "a component can declare @children only once".into()
            } else {
                format!("duplicate slot {name}")
            };
            return Err(error(span, message));
        }
    }
    Ok(())
}

/// Resolve child placement before lowering so both backends see the same tree.
/// Names and source positions remain attached to their original lexical scope.
pub(crate) fn place(
    components: Vec<Component>,
    mut row_content: BTreeMap<String, Vec<Member>>,
) -> Result<Vec<PlacedComponent>> {
    let mut definitions = BTreeMap::new();
    for component in &components {
        let mut slots = SlotDeclarations::new();
        collect_slots(&component.members, &mut slots, &BTreeSet::new(), false)?;
        definitions.insert(component.name.as_str(), (component, slots));
    }
    components
        .iter()
        .map(|component| {
            let mut placement = Placement {
                definitions: &definitions,
                scopes: vec![Names {
                    root: "root".into(),
                    ids: BTreeMap::new(),
                }],
                active: Vec::new(),
            };
            let mut component = component.clone();
            component.members = if let Some(content) = row_content.remove(&component.name) {
                // The generated row shares the storage of the delegate's root,
                // while its supplied children retain a distinct id namespace.
                let scope = placement.scopes.len();
                placement.scopes.push(Names {
                    root: "root".into(),
                    ids: BTreeMap::new(),
                });
                let (_, declarations) = &definitions[component.name.as_str()];
                let (fills, overrides) = split_content(content, &component.name, declarations)?;
                if let Some(member) = overrides.first() {
                    return Err(error(
                        member.span(),
                        "invalid supplied content for a repeated component",
                    ));
                }
                let mut supplied = placement.place_content(fills, "root", scope, "root", None)?;
                let mut members =
                    placement.members(component.members, "root", 0, Some(&mut supplied))?;
                if let Some(content) = supplied.remove("") {
                    members.extend(content);
                }
                members
            } else {
                placement.members(component.members, "root", 0, None)?
            };
            Ok(PlacedComponent {
                component,
                scopes: placement.scopes,
            })
        })
        .collect()
}

struct Placement<'a> {
    definitions: &'a BTreeMap<&'a str, (&'a Component, SlotDeclarations)>,
    scopes: Vec<Names>,
    active: Vec<String>,
}

impl Placement<'_> {
    fn members(
        &mut self,
        members: Vec<Member>,
        parent: &str,
        scope: usize,
        mut supplied: Option<&mut SlotContents>,
    ) -> Result<Vec<Member>> {
        let mut result = Vec::new();
        for member in members {
            match member {
                Member::Children(_) => {
                    if let Some(items) = supplied.as_deref_mut().and_then(|slots| slots.remove(""))
                    {
                        result.extend(items);
                    }
                }
                Member::SlotMarker { name, .. } => {
                    if let Some(items) = supplied
                        .as_deref_mut()
                        .and_then(|slots| slots.remove(&name))
                    {
                        result.extend(items);
                    }
                }
                Member::SlotFill { span, .. } => {
                    return Err(error(
                        span,
                        "slot content requires a user component instance",
                    ));
                }
                Member::Element(element) => {
                    let element = self.element(
                        element,
                        parent,
                        scope,
                        result.len(),
                        supplied.as_deref_mut(),
                    )?;
                    result.push(Member::Element(element));
                }
                other => result.push(other),
            }
        }
        Ok(result)
    }

    fn element(
        &mut self,
        mut element: Element,
        parent: &str,
        scope: usize,
        index: usize,
        supplied: Option<&mut SlotContents>,
    ) -> Result<Element> {
        let key = match &element.id {
            Some(id) if scope == 0 => id.clone(),
            Some(id) => {
                let key = format!("__slot_{scope}_{id}");
                if self.scopes[scope]
                    .ids
                    .insert(id.clone(), key.clone())
                    .is_some()
                {
                    return Err(error(element.span, format!("duplicate element id `{id}`")));
                }
                key
            }
            None => format!("__{parent}_{index}"),
        };
        let Some((definition, declarations)) = self.definitions.get(element.ty.as_str()) else {
            if !is_builtin(&element.ty) && supplied.is_some() {
                return Err(Diagnostic::unknown_component(
                    element.type_span,
                    &element.ty,
                    format!("unknown element or component `{}`", element.ty),
                ));
            }
            element.members = self.members(element.members, &key, scope, supplied)?;
            if scope != 0 {
                element.placement_scope = Some(PlacementScope {
                    key,
                    lexical_scope: scope,
                    lexical_parent: Some(parent.into()),
                    source_component: None,
                    caller: None,
                    caller_members: BTreeMap::new(),
                    slot_parameters: BTreeMap::new(),
                });
            }
            return Ok(element);
        };

        if definition.global {
            return Err(error(
                element.span,
                "global declarations cannot be instantiated as elements",
            ));
        }
        let has_content = element.members.iter().any(|member| {
            matches!(
                member,
                Member::Element(_)
                    | Member::Children(_)
                    | Member::SlotMarker { .. }
                    | Member::SlotFill { .. }
            )
        });
        if !has_content {
            if scope != 0 {
                element.placement_scope = Some(PlacementScope {
                    key,
                    lexical_scope: scope,
                    lexical_parent: Some(parent.into()),
                    source_component: None,
                    caller: None,
                    caller_members: BTreeMap::new(),
                    slot_parameters: BTreeMap::new(),
                });
            }
            return Ok(element);
        }
        if self.active.contains(&element.ty) {
            return Err(error(
                element.span,
                format!("cyclic component placement involving `{}`", element.ty),
            ));
        }

        let (fills, overrides) = split_content(element.members, &element.ty, declarations)?;
        let mut content = self.place_content(fills, &key, scope, parent, supplied)?;
        let inner = self.scopes.len();
        self.scopes.push(Names {
            root: key.clone(),
            ids: BTreeMap::new(),
        });
        self.active.push(element.ty.clone());
        let mut members =
            self.members(definition.members.clone(), &key, inner, Some(&mut content))?;
        self.active.pop();
        if let Some(default) = content.remove("") {
            members.extend(default);
        }
        let caller = PlacementCaller {
            scope,
            owner: key.clone(),
            parent: parent.into(),
        };
        let source_component = Some(std::mem::replace(&mut element.ty, definition.base.clone()));
        element.members = members;
        element.placement_scope = Some(PlacementScope {
            key,
            lexical_scope: inner,
            lexical_parent: None,
            source_component,
            caller: Some((scope, parent.into())),
            caller_members: BTreeMap::new(),
            slot_parameters: BTreeMap::new(),
        });
        self.apply_inputs(&mut element, overrides, &caller)?;
        Ok(element)
    }

    fn place_content(
        &mut self,
        fills: SlotFills,
        key: &str,
        scope: usize,
        parent: &str,
        mut supplied: Option<&mut SlotContents>,
    ) -> Result<SlotContents> {
        // Keep supplied children in the caller's scope and reserve their
        // anonymous keys before inserting them at the component's slot sites.
        fills
            .into_iter()
            .map(|(name, fill)| {
                let content_parent = if name.is_empty() {
                    format!("__content_{key}")
                } else {
                    format!("__content_{key}_slot_{name}")
                };
                let mut items = self.members(
                    fill.members,
                    &content_parent,
                    scope,
                    supplied.as_deref_mut(),
                )?;
                for (index, member) in items.iter_mut().enumerate() {
                    let Member::Element(child) = member else {
                        continue;
                    };
                    if child.placement_scope.is_some() {
                        reparent_caller(child, &content_parent, parent);
                    }
                    let placement = child.placement_scope.get_or_insert_with(|| PlacementScope {
                        key: child
                            .id
                            .clone()
                            .unwrap_or_else(|| format!("__{content_parent}_{index}")),
                        lexical_scope: scope,
                        lexical_parent: Some(parent.into()),
                        source_component: None,
                        caller: None,
                        caller_members: BTreeMap::new(),
                        slot_parameters: BTreeMap::new(),
                    });
                    placement.slot_parameters.extend(fill.parameters.clone());
                }
                Ok((name, items))
            })
            .collect()
    }

    fn apply_inputs(
        &self,
        element: &mut Element,
        overrides: Vec<Member>,
        caller: &PlacementCaller,
    ) -> Result<()> {
        let mut inputs = BTreeSet::new();
        let mut handlers = BTreeSet::new();
        for member in overrides {
            match member {
                Member::Binding(mut binding) => {
                    let storage = if let Some(property) = declared_property(element, &binding.name)
                    {
                        if !matches!(property.visibility.as_str(), "in" | "in-out")
                            || property.mode == PropertyMode::Formula
                            || (binding.two_way && property.visibility != "in-out")
                        {
                            return Err(error(
                                binding.span,
                                format!("cannot bind component input `{}`", binding.name),
                            ));
                        }
                        self.binding_storage(element, &binding)?
                    } else if !binding.two_way && layout_item_property(&binding.name).is_some() {
                        BindingStorage {
                            owner: Vec::new(),
                            name: binding.name.clone(),
                            property: false,
                        }
                    } else {
                        return Err(error(
                            binding.span,
                            format!("unknown component input `{}`", binding.name),
                        ));
                    };
                    if !inputs.insert((storage.owner.clone(), storage.name.clone())) {
                        return Err(error(
                            binding.span,
                            format!("duplicate input for storage `{}`", storage.name),
                        ));
                    }
                    let target = element_at_mut(element, &storage.owner)
                        .ok_or_else(|| error(binding.span, "missing storage for composed input"))?;
                    binding.name = storage.name;
                    mark_caller(target, &binding.name, caller, binding.span)?;
                    if storage.property {
                        let property = target
                            .members
                            .iter_mut()
                            .find_map(|member| match member {
                                Member::Property(property) if property.name == binding.name => {
                                    Some(property)
                                }
                                _ => None,
                            })
                            .ok_or_else(|| {
                                error(binding.span, "missing property for composed input")
                            })?;
                        property.value = Some(binding.value);
                        property.two_way = binding.two_way;
                        property.mode = if binding.two_way {
                            PropertyMode::Stored
                        } else if binding.initial {
                            PropertyMode::Once
                        } else if property.visibility == "in" {
                            PropertyMode::Formula
                        } else {
                            PropertyMode::BoundInput
                        };
                    } else if let Some(existing) =
                        target.members.iter_mut().find_map(|member| match member {
                            Member::Binding(existing) if existing.name == binding.name => {
                                Some(existing)
                            }
                            _ => None,
                        })
                    {
                        *existing = binding;
                    } else {
                        target.members.push(Member::Binding(binding));
                    }
                }
                Member::Handler(handler) => {
                    let Some(declaration) =
                        element.members.iter().find_map(|member| match member {
                            Member::Callback(cb) if cb.name == handler.name => Some(cb),
                            _ => None,
                        })
                    else {
                        return Err(error(
                            handler.span,
                            format!("unknown component callback `{}`", handler.name),
                        ));
                    };
                    if declaration.method || declaration.private {
                        return Err(error(
                            handler.span,
                            "a function has a fixed implementation and cannot be overridden",
                        ));
                    }
                    if declaration.signal {
                        // A signal may already have local handlers. Only the listener supplied
                        // by this caller changes lexical scope, and it never replaces a peer.
                        mark_caller(element, &listener_key(&handler), caller, handler.span)?;
                        element.members.push(Member::Handler(handler));
                        continue;
                    }
                    if !handlers.insert(handler.name.clone()) {
                        return Err(error(
                            handler.span,
                            format!("duplicate handler `{}`", handler.name),
                        ));
                    }
                    mark_caller(element, &handler.name, caller, handler.span)?;
                    if let Some(existing) =
                        element.members.iter_mut().find_map(|member| match member {
                            Member::Handler(existing) if existing.name == handler.name => {
                                Some(existing)
                            }
                            _ => None,
                        })
                    {
                        *existing = handler;
                    } else {
                        element.members.push(Member::Handler(handler));
                    }
                }
                _ => {
                    return Err(error(
                        member.span(),
                        "slotted component instances accept children, inputs, and callback handlers",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Follow the original alias declarations before installing a caller's input.
    /// An opaque instance already resolves its own alias graph during lowering.
    fn binding_storage(&self, root: &Element, binding: &Binding) -> Result<BindingStorage> {
        let mut owner = Vec::new();
        let mut name = binding.name.clone();
        let mut visited = BTreeSet::new();
        loop {
            let element = element_at(root, &owner)
                .ok_or_else(|| error(binding.span, "missing owner for composed alias"))?;
            let Some(property) = declared_property(element, &name) else {
                if self
                    .definitions
                    .get(element.ty.as_str())
                    .is_some_and(|(definition, _)| {
                        definition.members.iter().any(|member| {
                            matches!(member,
                        Member::Property(property) if property.name == name)
                        })
                    })
                {
                    return Ok(BindingStorage {
                        owner,
                        name,
                        property: false,
                    });
                }
                return Err(error(
                    binding.span,
                    format!(
                        "composed input `{}` requires a declared storage property",
                        binding.name
                    ),
                ));
            };
            if !property.two_way {
                return Ok(BindingStorage {
                    owner,
                    name,
                    property: true,
                });
            }
            if !visited.insert((owner.clone(), name.clone())) {
                return Err(error(
                    binding.span,
                    format!("cyclic property alias `{}`", binding.name),
                ));
            }
            let Some(Expr {
                kind: ExprKind::Reference(reference),
                ..
            }) = &property.value
            else {
                return Err(error(
                    property.span,
                    "property alias requires a property reference",
                ));
            };
            let placement = element
                .placement_scope
                .as_ref()
                .ok_or_else(|| error(property.span, "missing scope for composed alias"))?;
            let caller = placement.caller_members.get(&name);
            let (lexical_scope, lexical_parent) = caller.map_or(
                (placement.lexical_scope, placement.lexical_parent.as_deref()),
                |caller| (caller.scope, Some(caller.parent.as_str())),
            );
            let caller_owner = caller.and_then(|caller| element_path(root, &caller.owner));
            let Some((next, target)) = self.alias_target(
                root,
                caller_owner.as_deref().unwrap_or(&owner),
                reference,
                lexical_scope,
                lexical_parent,
            ) else {
                return Err(error(
                    property.span,
                    format!(
                        "cannot resolve storage for alias `{}` inside the composed component",
                        reference
                    ),
                ));
            };
            owner = next;
            name = target.to_owned();
        }
    }

    fn alias_target<'a>(
        &self,
        root: &Element,
        owner: &[usize],
        reference: &'a str,
        lexical_scope: usize,
        lexical_parent: Option<&str>,
    ) -> Option<(Vec<usize>, &'a str)> {
        if let Some((receiver, member)) = reference.split_once('.') {
            let names = self.scopes.get(lexical_scope)?;
            let path = match receiver {
                "self" => owner.to_vec(),
                "root" => element_path(root, &names.root)?,
                other => {
                    let key = names
                        .ids
                        .get(other)
                        .map(String::as_str)
                        .or_else(|| (lexical_scope == 0).then_some(other))?;
                    element_path(root, key)?
                }
            };
            return Some((path, member));
        }
        if declared_property(element_at(root, owner)?, reference).is_some() {
            return Some((owner.to_vec(), reference));
        }
        let mut parent = lexical_parent;
        while let Some(key) = parent {
            let path = element_path(root, key)?;
            let element = element_at(root, &path)?;
            if declared_property(element, reference).is_some() {
                return Some((path, reference));
            }
            parent = element.placement_scope.as_ref()?.lexical_parent.as_deref();
        }
        None
    }
}

struct BindingStorage {
    owner: Vec<usize>,
    name: String,
    property: bool,
}

fn declared_property<'a>(element: &'a Element, name: &str) -> Option<&'a Property> {
    element.members.iter().find_map(|member| match member {
        Member::Property(property) if property.name == name => Some(property),
        _ => None,
    })
}

fn reparent_caller(element: &mut Element, old_parent: &str, parent: &str) {
    if let Some(placement) = &mut element.placement_scope {
        if placement.lexical_parent.as_deref() == Some(old_parent) {
            placement.lexical_parent = Some(parent.into());
        }
        if let Some((_, caller_parent)) = &mut placement.caller
            && caller_parent == old_parent
        {
            *caller_parent = parent.into();
        }
        for caller in placement.caller_members.values_mut() {
            if caller.parent == old_parent {
                caller.parent = parent.into();
            }
        }
    }
    for member in &mut element.members {
        if let Member::Element(child) = member {
            reparent_caller(child, old_parent, parent);
        }
    }
}

pub(crate) fn listener_key(handler: &Handler) -> String {
    let Span {
        source,
        line,
        column,
    } = handler.span;
    format!("@listener:{source}:{line}:{column}:{}", handler.name)
}

fn mark_caller(
    element: &mut Element,
    name: &str,
    caller: &PlacementCaller,
    span: Span,
) -> Result<()> {
    let placement = element
        .placement_scope
        .as_mut()
        .ok_or_else(|| error(span, "missing caller scope for composed input"))?;
    placement.caller_members.insert(name.into(), caller.clone());
    Ok(())
}

fn element_at<'a>(mut element: &'a Element, path: &[usize]) -> Option<&'a Element> {
    for &index in path {
        let Member::Element(child) = element.members.get(index)? else {
            return None;
        };
        element = child;
    }
    Some(element)
}

fn element_at_mut<'a>(mut element: &'a mut Element, path: &[usize]) -> Option<&'a mut Element> {
    for &index in path {
        let Member::Element(child) = element.members.get_mut(index)? else {
            return None;
        };
        element = child;
    }
    Some(element)
}

fn element_path(root: &Element, key: &str) -> Option<Vec<usize>> {
    fn search(element: &Element, key: &str, path: &mut Vec<usize>) -> bool {
        if element
            .placement_scope
            .as_ref()
            .is_some_and(|scope| scope.key == key)
        {
            return true;
        }
        for (index, member) in element.members.iter().enumerate() {
            if let Member::Element(child) = member {
                path.push(index);
                if search(child, key, path) {
                    return true;
                }
                path.pop();
            }
        }
        false
    }
    let mut path = Vec::new();
    search(root, key, &mut path).then_some(path)
}

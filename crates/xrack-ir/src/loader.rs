use crate::semantic::{
    LOADER_ASYNC, LOADER_EXTERNAL_SCENE_CALL, LOADER_EXTERNAL_STATUS_CALL, LOADER_MOUNTED_CALL,
    LOADER_REPEAT_ITEM, LOADER_SCENE_CALL, LOADER_SELECTED, LOADER_SOURCE,
    LOADER3D_EXTERNAL_SCENE_CALL, LOADER3D_PROGRESS_CALL, LOADER3D_SCENE_CALL,
    REPEATER_3D_COUNT_CALL, REPEATER_3D_SCENE_CALL, check_name, is_builtin,
};
use std::collections::{BTreeMap, BTreeSet};
use xrack_syntax::ast::{
    Binding, Call, Component, Diagnostic, Expr, ExprKind, Member, Property, Repeat, Span, Type,
};
use xrack_syntax::builtins::{
    SCENE_MOUNT_PROPERTIES, SCENE_REPEATER_ACCESS_MODES, SCENE_REPEATER_MODEL_ACCESS,
    SCENE_REPEATER_READ_WRITE, scene_mount_property,
};

pub(crate) fn elaborate(component: &mut Component) -> Result<(), Diagnostic> {
    elaborate_members(&component.base, &mut component.members, component.span)
}

fn elaborate_members(kind: &str, members: &mut Vec<Member>, span: Span) -> Result<(), Diagnostic> {
    if matches!(kind, "Loader" | "Loader3D") {
        elaborate_loader(members, span, kind == "Loader3D")?;
    } else if kind == "MeshLoader3D" {
        let mut placement = BTreeMap::new();
        for member in std::mem::take(members) {
            match member {
                Member::Binding(binding) if scene_mount_property(&binding.name).is_some() => {
                    add_placement_binding(&mut placement, binding, kind)?;
                }
                member => members.push(member),
            }
        }
        append_placement(members, placement, span);
    } else if kind == "Repeater3D" {
        let mut mode = None;
        let mut placement = BTreeMap::new();
        let mut retained = Vec::with_capacity(members.len() + 3);
        for member in std::mem::take(members) {
            match member {
                Member::Binding(binding) if binding.name == SCENE_REPEATER_MODEL_ACCESS => {
                    if binding.two_way || mode.is_some() {
                        return Err(error(
                            binding.span,
                            "delegate-model-access accepts one one-way binding",
                        ));
                    }
                    if let ExprKind::Literal {
                        value,
                        ty: Type::String,
                    } = &binding.value.kind
                        && !serde_json::from_str::<String>(value).is_ok_and(|mode| {
                            SCENE_REPEATER_ACCESS_MODES
                                .iter()
                                .any(|(name, _)| *name == mode)
                        })
                    {
                        return Err(error(
                            binding.span,
                            "delegate-model-access requires read-only or read-write",
                        ));
                    }
                    let initial = binding.initial;
                    let Member::Property(mut access) = property(
                        SCENE_REPEATER_MODEL_ACCESS,
                        Type::String,
                        "out",
                        binding.value,
                    ) else {
                        return Err(error(binding.span, "invalid delegate-model-access"));
                    };
                    if initial {
                        access.mode = xrack_syntax::ast::PropertyMode::Once;
                    }
                    mode = Some(Member::Property(access));
                }
                Member::Binding(binding) if scene_mount_property(&binding.name).is_some() => {
                    add_placement_binding(&mut placement, binding, "Repeater3D")?;
                }
                member => retained.push(member),
            }
        }
        retained.push(mode.unwrap_or_else(|| {
            property(
                SCENE_REPEATER_MODEL_ACCESS,
                Type::String,
                "out",
                string(SCENE_REPEATER_READ_WRITE, span),
            )
        }));
        let mounted = !placement.is_empty();
        append_placement(&mut retained, placement, span);
        *members = retained;
        members.push(property(
            "scene-model",
            Type::SceneModel3D,
            "out",
            Expr {
                kind: ExprKind::Call(Call {
                    callee: REPEATER_3D_SCENE_CALL.into(),
                    arguments: if mounted {
                        placement_arguments(span).collect()
                    } else {
                        Vec::new()
                    },
                    span,
                }),
                span,
            },
        ));
        members.push(property(
            "count",
            Type::Int,
            "out",
            Expr {
                kind: ExprKind::Call(Call {
                    callee: REPEATER_3D_COUNT_CALL.into(),
                    arguments: Vec::new(),
                    span,
                }),
                span,
            },
        ));
    }
    for member in members {
        if let Member::Element(element) = member {
            elaborate_members(&element.ty, &mut element.members, element.span)?;
        }
    }
    Ok(())
}

pub(crate) fn verify_scene_components(
    component: &Component,
    definitions: &BTreeMap<&str, &Component>,
) -> Result<(), Diagnostic> {
    fn visit(
        members: &[Member],
        definitions: &BTreeMap<&str, &Component>,
        dynamic_parent: bool,
    ) -> Result<(), Diagnostic> {
        for element in members.iter().filter_map(|member| match member {
            Member::Element(element) => Some(element),
            _ => None,
        }) {
            if element.ty == "Loader3D" {
                if dynamic_parent
                    || element.id.is_none()
                    || element.repeat.is_some()
                    || element.condition.is_some()
                {
                    return Err(error(
                        element.span,
                        "Loader3D requires a named, statically declared instance",
                    ));
                }
                for member in &element.members {
                    match member {
                        Member::Element(candidate)
                            if exports_scene(definitions, &candidate.ty)
                                || has_scene_view_root(definitions, &candidate.ty) => {}
                        Member::Element(candidate) => {
                            return Err(error(
                                candidate.span,
                                "Loader3D candidates must expose a public scenemodel3d property named scene or inherit SceneView3D",
                            ));
                        }
                        Member::Binding(binding)
                            if matches!(
                                binding.name.as_str(),
                                "active"
                                    | "source"
                                    | "source-url"
                                    | "asynchronous"
                                    | "status"
                                    | "scene-model"
                            ) => {}
                        Member::Binding(binding)
                            if binding.name == "progress"
                                || scene_mount_property(&binding.name).is_some() => {}
                        Member::Handler(_) => {}
                        member => {
                            return Err(error(
                                member.span(),
                                "Loader3D accepts loading and placement properties, component candidates, loaded() and unloaded()",
                            ));
                        }
                    }
                }
            }
            if element.ty == "Repeater3D" {
                if dynamic_parent
                    || element.id.is_none()
                    || element.repeat.is_some()
                    || element.condition.is_some()
                {
                    return Err(error(
                        element.span,
                        "Repeater3D requires a named, statically declared instance",
                    ));
                }
                let mut templates = element.members.iter().filter_map(|member| match member {
                    Member::Element(element) => Some(element),
                    _ => None,
                });
                let Some(delegate) = templates.next().filter(|_| templates.next().is_none()) else {
                    return Err(error(
                        element.span,
                        "Repeater3D requires one anonymous component delegate with a for clause",
                    ));
                };
                if let Some(member) = element.members.iter().find(|member| {
                    !matches!(member, Member::Element(_) | Member::Handler(_))
                        && !matches!(member, Member::Binding(binding)
                                if binding.name == SCENE_REPEATER_MODEL_ACCESS
                                    || scene_mount_property(&binding.name).is_some())
                }) {
                    return Err(error(
                        member.span(),
                        "Repeater3D accepts a delegate, lifecycle handlers, placement properties and delegate-model-access",
                    ));
                }
                if delegate.id.is_some()
                    || delegate.repeat.is_none()
                    || delegate.condition.is_some()
                {
                    return Err(error(
                        delegate.span,
                        "Repeater3D requires one anonymous component delegate with a for clause",
                    ));
                }
                if !exports_scene(definitions, &delegate.ty)
                    && !has_scene_view_root(definitions, &delegate.ty)
                {
                    return Err(error(
                        delegate.span,
                        "Repeater3D delegate must expose a public scenemodel3d property named scene or inherit SceneView3D",
                    ));
                }
            }
            visit(
                &element.members,
                definitions,
                dynamic_parent || element.repeat.is_some() || element.condition.is_some(),
            )?;
        }
        Ok(())
    }
    visit(&component.members, definitions, false)
}

fn has_scene_view_root<'a>(definitions: &BTreeMap<&str, &'a Component>, mut name: &'a str) -> bool {
    for _ in 0..definitions.len() {
        let Some(component) = definitions.get(name) else {
            return false;
        };
        if component.base == "SceneView3D" {
            return true;
        }
        name = &component.base;
    }
    false
}

fn exports_scene(definitions: &BTreeMap<&str, &Component>, name: &str) -> bool {
    definitions.get(name).is_some_and(|definition| {
        definition.members.iter().any(|member| {
            matches!(member,
            Member::Property(property) if property.name == "scene"
                && property.ty == Type::SceneModel3D
                && property.visibility != "private")
        })
    })
}

fn elaborate_loader(members: &mut Vec<Member>, span: Span, scene: bool) -> Result<(), Diagnostic> {
    let mut active = None;
    let mut source = None;
    let mut source_url = None;
    let mut asynchronous = None;
    let mut placement = BTreeMap::new();
    let mut ordinary_members = Vec::new();
    for member in std::mem::take(members) {
        match member {
            Member::Binding(binding)
                if matches!(
                    binding.name.as_str(),
                    "active" | "source" | "asynchronous" | "source-url"
                ) =>
            {
                let slot = match binding.name.as_str() {
                    "active" => &mut active,
                    "source" => &mut source,
                    "source-url" => &mut source_url,
                    _ => &mut asynchronous,
                };
                if binding.two_way || slot.is_some() {
                    return Err(error(
                        binding.span,
                        format!("Loader {} accepts one one-way binding", binding.name),
                    ));
                }
                *slot = Some(binding);
            }
            Member::Binding(binding) if scene && scene_mount_property(&binding.name).is_some() => {
                add_placement_binding(&mut placement, binding, "Loader3D")?;
            }
            Member::Binding(binding)
                if xrack_syntax::builtins::loader_output_type(
                    if scene { "Loader3D" } else { "Loader" },
                    &binding.name,
                )
                .is_some() =>
            {
                return Err(error(
                    binding.span,
                    format!("Loader {} is read-only", binding.name),
                ));
            }
            Member::Property(property)
                if matches!(
                    property.name.as_str(),
                    "status" | "scene-model" | LOADER_SELECTED | LOADER_SOURCE | LOADER_ASYNC
                ) =>
            {
                return Err(error(property.span, "property name is reserved by Loader"));
            }
            Member::Children(span)
            | Member::SlotMarker { span, .. }
            | Member::SlotFill { span, .. } => {
                return Err(error(
                    span,
                    "Loader requires explicitly declared component candidates",
                ));
            }
            other => ordinary_members.push(other),
        }
    }

    if scene {
        append_placement(&mut ordinary_members, placement, span);
    }
    let count = ordinary_members
        .iter()
        .filter(|member| matches!(member, Member::Element(_)))
        .count();
    if let Some(url) = source_url {
        if source.is_some() || count != 0 {
            return Err(error(
                url.span,
                "Loader source-url requires a Loader without declared candidates",
            ));
        }
        if let Some(binding) = asynchronous {
            return Err(error(
                binding.span,
                "Loader source-url always loads asynchronously",
            ));
        }
        let span = url.span;
        let url = if let Some(active) = active {
            select(active.value, url.value, string("", span), span)
        } else {
            url.value
        };
        ordinary_members.push(property(LOADER_SOURCE, Type::String, "private", url));
        ordinary_members.push(Member::Binding(Binding {
            initial: false,
            name: "source-url".into(),
            value: read(LOADER_SOURCE, span),
            span,
            two_way: false,
        }));
        ordinary_members.push(property(
            "status",
            Type::String,
            "out",
            Expr {
                kind: ExprKind::Call(Call {
                    callee: LOADER_EXTERNAL_STATUS_CALL.into(),
                    arguments: vec![read(LOADER_SOURCE, span)],
                    span,
                }),
                span,
            },
        ));
        ordinary_members.push(scene_output(
            LOADER_EXTERNAL_SCENE_CALL,
            LOADER_SOURCE,
            span,
            scene,
        ));
        if scene {
            ordinary_members.push(property(
                "progress",
                Type::Float,
                "out",
                call(
                    LOADER3D_PROGRESS_CALL,
                    vec![read(LOADER_SOURCE, span)],
                    span,
                ),
            ));
        }
        *members = ordinary_members;
        return Ok(());
    }

    let mut ids = BTreeSet::new();
    let mut names = Vec::new();
    for member in &mut ordinary_members {
        let Member::Element(candidate) = member else {
            continue;
        };
        let span = candidate.span;
        if is_builtin(&candidate.ty) || candidate.repeat.is_some() || candidate.condition.is_some()
        {
            return Err(error(
                span,
                "Loader candidates must be declared component instances without if or for",
            ));
        }
        let id = candidate.id.take();
        if let Some(id) = &id {
            check_name(id, span)?;
            if !ids.insert(id.clone()) {
                return Err(error(span, format!("duplicate Loader candidate `{id}`")));
            }
        } else if source.is_some() || count > 1 {
            return Err(error(
                span,
                "Loader candidates must be named when using source or multiple candidates",
            ));
        }

        let index = names.len();
        names.push(id);
        // Loader repeat modes: hidden (0), synchronous (1), after a frame (2).
        let mode = if asynchronous.is_some() {
            select(read(LOADER_ASYNC, span), int(2, span), int(1, span), span)
        } else {
            int(1, span)
        };
        candidate.repeat = Some(Repeat {
            item: LOADER_REPEAT_ITEM.into(),
            index: None,
            model: select(
                binary("==", read(LOADER_SELECTED, span), int(index, span), span),
                mode,
                int(0, span),
                span,
            ),
            item_span: Span::default(),
            index_span: Span::default(),
        });
    }

    let empty = literal(Type::Int, "-1".into(), span);
    let invalid = literal(Type::Int, "-2".into(), span);
    let selected = if let Some(source) = source {
        let span = source.value.span;
        ordinary_members.push(property(
            LOADER_SOURCE,
            Type::String,
            "private",
            source.value,
        ));
        names.into_iter().enumerate().rev().fold(
            select(
                binary("==", read(LOADER_SOURCE, span), string("", span), span),
                empty.clone(),
                invalid.clone(),
                span,
            ),
            |next, (index, name)| {
                let Some(name) = name else { return next };
                select(
                    binary("==", read(LOADER_SOURCE, span), string(&name, span), span),
                    int(index, span),
                    next,
                    span,
                )
            },
        )
    } else if count == 0 {
        empty.clone()
    } else {
        int(0, span)
    };
    let selected = if let Some(active) = active {
        select(active.value, selected, empty, span)
    } else {
        selected
    };
    ordinary_members.push(property(LOADER_SELECTED, Type::Int, "private", selected));
    let ready = string("ready", span);
    let defer = asynchronous.is_some();
    if let Some(asynchronous) = asynchronous {
        ordinary_members.push(property(
            LOADER_ASYNC,
            Type::Bool,
            "private",
            asynchronous.value,
        ));
    }
    let valid = if scene || defer {
        let mounted = Expr {
            kind: ExprKind::Call(Call {
                callee: LOADER_MOUNTED_CALL.into(),
                arguments: vec![read(LOADER_SELECTED, span)],
                span,
            }),
            span,
        };
        let status = select(mounted, ready.clone(), string("loading", span), span);
        if scene {
            status
        } else {
            select(read(LOADER_ASYNC, span), status, ready, span)
        }
    } else {
        ready
    };
    let status = select(
        binary(">=", read(LOADER_SELECTED, span), int(0, span), span),
        valid,
        select(
            binary("==", read(LOADER_SELECTED, span), invalid, span),
            string("error", span),
            string("null", span),
            span,
        ),
        span,
    );
    ordinary_members.push(property("status", Type::String, "out", status));
    ordinary_members.push(scene_output(
        LOADER_SCENE_CALL,
        LOADER_SELECTED,
        span,
        scene,
    ));
    if scene {
        ordinary_members.push(property(
            "progress",
            Type::Float,
            "out",
            select(
                binary("==", read("status", span), string("ready", span), span),
                literal(Type::Float, "1.0".into(), span),
                literal(Type::Float, "0.0".into(), span),
                span,
            ),
        ));
    }
    *members = ordinary_members;
    Ok(())
}

fn call(callee: &str, arguments: Vec<Expr>, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Call(Call {
            callee: callee.into(),
            arguments,
            span,
        }),
        span,
    }
}

fn scene_output(callee: &str, input: &str, span: Span, place: bool) -> Member {
    let mut args = vec![read(input, span)];
    let callee = if place {
        args.extend(placement_arguments(span));
        if callee == LOADER_EXTERNAL_SCENE_CALL {
            LOADER3D_EXTERNAL_SCENE_CALL
        } else {
            LOADER3D_SCENE_CALL
        }
    } else {
        callee
    };
    property(
        "scene-model",
        Type::SceneModel3D,
        "out",
        call(callee, args, span),
    )
}

fn placement_arguments(span: Span) -> impl Iterator<Item = Expr> {
    SCENE_MOUNT_PROPERTIES
        .iter()
        .map(move |(name, _)| read(name, span))
}

fn add_placement_binding(
    bindings: &mut BTreeMap<String, Binding>,
    binding: Binding,
    kind: &str,
) -> Result<(), Diagnostic> {
    if binding.two_way || bindings.contains_key(&binding.name) {
        return Err(error(
            binding.span,
            format!("{kind} {} accepts one one-way binding", binding.name),
        ));
    }
    bindings.insert(binding.name.clone(), binding);
    Ok(())
}

fn append_placement(
    members: &mut Vec<Member>,
    mut bindings: BTreeMap<String, Binding>,
    span: Span,
) {
    for (name, ty) in SCENE_MOUNT_PROPERTIES {
        let default = || match *name {
            "orientation" => call("Quaternion3D.identity", Vec::new(), span),
            "scale" => call("Vector3D.new", vec![int(1, span); 3], span),
            "opacity" => literal(Type::Float, "1.0".into(), span),
            "visible" => literal(Type::Bool, "true".into(), span),
            _ => call("Point3D.new", vec![int(0, span); 3], span),
        };
        let binding = bindings.remove(*name);
        let initial = binding.as_ref().is_some_and(|binding| binding.initial);
        let value = binding.map_or_else(default, |binding| binding.value);
        let mut declaration = property(name, ty.clone(), "out", value);
        if initial && let Member::Property(property) = &mut declaration {
            property.mode = xrack_syntax::ast::PropertyMode::Once;
        }
        members.push(declaration);
    }
}

fn property(name: &str, ty: Type, visibility: &str, value: Expr) -> Member {
    let span = value.span;
    Member::Property(Property {
        mode: xrack_syntax::ast::PropertyMode::Formula,
        name: name.into(),
        ty,
        type_span: span,
        visibility: visibility.into(),
        value: Some(value),
        two_way: false,
        span,
    })
}

fn read(name: &str, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Reference(format!("self.{name}")),
        span,
    }
}

fn select(condition: Expr, yes: Expr, no: Expr, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Conditional {
            condition: Box::new(condition),
            yes: Box::new(yes),
            no: Box::new(no),
        },
        span,
    }
}

fn int(value: usize, span: Span) -> Expr {
    literal(Type::Int, value.to_string(), span)
}

fn string(value: &str, span: Span) -> Expr {
    literal(Type::String, format!("\"{value}\""), span)
}

fn literal(ty: Type, value: String, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Literal { value, ty },
        span,
    }
}

fn binary(op: &str, left: Expr, right: Expr, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
        },
        span,
    }
}

fn error(span: Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        span,
        message: message.into(),
    }
}

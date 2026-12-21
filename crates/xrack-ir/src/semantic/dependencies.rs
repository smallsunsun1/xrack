//! Check binding cycles, geometry feedback, and property ownership.

use super::*;

pub(super) type Dependencies = BTreeMap<String, (Span, Vec<String>)>;

pub(super) fn check_cycles(edges: &Dependencies, description: &str) -> Result<()> {
    if let Some(name) = dependency_cycle(edges) {
        return fail(
            edges[name].0,
            format!("cyclic {description} involving `{name}`"),
        );
    }
    Ok(())
}

/// Find a member that participates in a dependency cycle.
pub fn dependency_cycle<T>(edges: &BTreeMap<String, (T, Vec<String>)>) -> Option<&str> {
    // Keep the diagnostic order of the sorted map and the original adjacency
    // lists. Only use the index for lookup. Leaf endpoints cannot form cycles.
    let mut index = std::collections::HashMap::with_capacity(edges.len());
    let mut nodes = Vec::new();
    for (name, (_, next)) in edges {
        if !next.is_empty() {
            index.insert(name.as_str(), nodes.len());
            nodes.push(next.as_slice());
        }
    }
    #[derive(Clone, Copy)]
    enum Visit {
        New,
        Active,
        Done,
    }
    let mut state = vec![Visit::New; nodes.len()];
    // Long chains of forwarded properties must not exhaust the compiler stack.
    let mut stack = Vec::new();
    for (id, next) in nodes.iter().enumerate() {
        if !matches!(state[id], Visit::New) {
            continue;
        }
        state[id] = Visit::Active;
        stack.push((id, next.iter()));
        while let Some((current, adjacent)) = stack.last_mut() {
            let Some(dependency) = adjacent.next() else {
                state[*current] = Visit::Done;
                stack.pop();
                continue;
            };
            let Some(&target) = index.get(dependency.as_str()) else {
                continue;
            };
            match state[target] {
                Visit::Active => return Some(dependency),
                Visit::Done => {}
                Visit::New => {
                    state[target] = Visit::Active;
                    stack.push((target, nodes[target].iter()));
                }
            }
        }
    }
    None
}

/// Resolve a global's local or cross-global dependency to a module-wide name.
pub fn qualify_global_dependency(component: &str, path: &str) -> String {
    path.strip_prefix("__global_").map_or_else(
        || format!("{component}.{path}"),
        |name| {
            let (global, member) = name.split_once('.').unwrap_or((name, ""));
            format!("{global}.root.{member}")
        },
    )
}

pub(super) fn check_composition(
    components: &[(&ast::Component, Vec<LoweredMember>)],
    source_files: &[String],
) -> Result<()> {
    let definitions: BTreeMap<_, _> = components
        .iter()
        .map(|(c, members)| (c.name.as_str(), members.as_slice()))
        .collect();
    let types = components
        .iter()
        .map(|(c, members)| {
            let instances = members
                .iter()
                .filter_map(|m| match m {
                    LoweredMember::BeginElement {
                        kind: LoweredElementKind::Component(symbol),
                        ..
                    } => Some(symbol.clone()),
                    _ => None,
                })
                .collect();
            (c.name.clone(), (c.span, instances))
        })
        .collect();
    check_cycles(&types, "component instantiation")?;
    let mut globals = Dependencies::new();
    for (component, members) in components.iter().filter(|(component, _)| component.global) {
        let mut edges = Dependencies::new();
        let mut links = BTreeMap::new();
        collect_bindings(
            members,
            &definitions,
            "",
            &mut edges,
            &mut links,
            &mut BindingChecks::default(),
            false,
        );
        for (key, (span, dependencies)) in edges {
            globals.insert(
                qualify_global_dependency(&component.name, &key),
                (
                    span,
                    dependencies
                        .iter()
                        .map(|name| qualify_global_dependency(&component.name, name))
                        .collect(),
                ),
            );
        }
    }
    check_cycles(&globals, "global binding or callback call")?;
    for members in definitions.values() {
        let mut edges = Dependencies::new();
        let mut links = BTreeMap::new();
        let mut checks = BindingChecks::default();
        collect_bindings(
            members,
            &definitions,
            "",
            &mut edges,
            &mut links,
            &mut checks,
            false,
        );
        let overlays: Vec<_> = edges
            .extract_if(.., |key, _| key.starts_with("@state-input:"))
            .collect();
        for (key, (span, dependencies)) in overlays {
            let Some(destination) = key.strip_prefix("@state-input:") else {
                continue;
            };
            if links.contains_key(destination) {
                return fail(span, "state cannot override a two-way component input");
            }
            edges
                .entry(destination.into())
                .or_insert((span, Vec::new()))
                .1
                .extend(dependencies);
        }
        check_cycles(&edges, "property binding or callback call")?;
        checks.geometry.validate(&edges)?;
        checks
            .ownership
            .validate(|endpoint| terminal_binding(endpoint, &links), source_files)?;
    }
    Ok(())
}

#[derive(Default)]
struct BindingChecks {
    geometry: GeometryFlow,
    ownership: crate::ownership::OwnershipChecks,
}

#[derive(Default)]
struct GeometryFlow {
    overlays: BTreeMap<String, bool>,
    sinks: Vec<(String, String, Span)>,
}

impl GeometryFlow {
    fn validate(&self, edges: &Dependencies) -> Result<()> {
        fn sources<'a>(
            name: &'a str,
            edges: &'a Dependencies,
            flow: &GeometryFlow,
            memo: &mut BTreeMap<&'a str, u8>,
        ) -> u8 {
            if let Some(&cached) = memo.get(name) {
                return cached;
            }
            let mask = if let Some(source) = name.strip_prefix("@geometry:") {
                let owner = source
                    .rsplit_once('.')
                    .map(|(owner, _)| owner)
                    .unwrap_or_default();
                if flow.overlays.get(owner).copied().unwrap_or(false) {
                    2
                } else {
                    1
                }
            } else if let Some((_, dependencies)) = edges.get(name) {
                dependencies.iter().fold(0, |mask, dependency| {
                    mask | sources(dependency, edges, flow, memo)
                })
            } else {
                0
            };
            memo.insert(name, mask);
            mask
        }

        let mut memo = BTreeMap::new();
        for (owner, value, span) in &self.sinks {
            let overlay = self.overlays.get(owner).copied().unwrap_or(false);
            let invalid_sources = if overlay { 2 } else { 3 };
            if sources(value, edges, self, &mut memo) & invalid_sources != 0 {
                return fail(
                    *span,
                    "layout feedback: a layout binding cannot depend on geometry from its own or a later layout phase",
                );
            }
        }
        Ok(())
    }
}

#[expect(
    clippy::expect_used,
    reason = "binding analysis seeds each stack with a root and only pops matched element scopes"
)]
pub(super) fn binding_scope<T>(stack: &[T]) -> &T {
    stack.last().expect("active binding scope")
}

fn geometry_sensitive_parts(members: &[LoweredMember]) -> (BTreeSet<&str>, BTreeSet<&str>) {
    let mut axes = BTreeMap::<&str, u8>::new();
    let mut layout_progress = BTreeSet::new();
    let mut owners = vec!["root"];
    for member in members {
        match member {
            LoweredMember::BeginElement { key, kind, .. } => {
                if *kind == LoweredElementKind::Builtin(ItemKind::ProgressFill) {
                    layout_progress.insert(*binding_scope(&owners));
                }
                owners.push(key);
                if matches!(
                    kind,
                    LoweredElementKind::Builtin(
                        ItemKind::Text | ItemKind::Label | ItemKind::StyledText
                    )
                ) {
                    axes.insert(key, 0);
                }
            }
            LoweredMember::EndElement => {
                owners.pop();
            }
            LoweredMember::Binding(binding)
                if binding.value.op == "literal" && binding.value.ty == Type::Length =>
            {
                if let Some(flags) = axes.get_mut(binding_scope(&owners)) {
                    match binding.name.as_str() {
                        "width" => *flags |= 1,
                        "height" => *flags |= 2,
                        _ => {}
                    }
                }
            }
            LoweredMember::StateBinding(state)
                if matches!(state.binding.name.as_str(), "width" | "height") =>
            {
                if let Some(flags) = axes.get_mut(binding_scope(&owners)) {
                    *flags |= 4;
                }
            }
            _ => {}
        }
    }
    let fixed_labels = axes
        .into_iter()
        .filter_map(|(owner, flags)| (flags == 3).then_some(owner))
        .collect();
    (fixed_labels, layout_progress)
}

fn geometry_safe_binding(kind: Option<ItemKind>, property: &str, fixed_label: bool) -> bool {
    matches!(
        property,
        "background"
            | "color"
            | "border-color"
            | "link-color"
            | "selection-color"
            | "selected-text-color"
            | "accessible-name"
            | "accessible-description"
            | "opacity"
            | "cache-rendering-hint"
            | "z"
            // Canvas painting and backing extents are separate from Rectangle measurement.
            | "canvas-commands"
            | "canvas-viewport-w"
            | "canvas-viewport-h"
            | "canvas-item-w"
            | "canvas-item-h"
            | "canvas-view-w"
            | "canvas-view-h"
            | "canvas-content-w"
            | "canvas-content-h"
    ) || kind.is_some_and(ItemKind::is_frame_clock) && property == "running"
        || kind.is_some_and(item_scroll_control)
            && matches!(property, "position" | "size" | "minimum-size" | "policy")
        || matches!(kind, Some(ItemKind::ProgressIndicator | ItemKind::Spinner))
            && property == "progress"
        || kind.is_some_and(item_is_window) && property == "title"
        || property == "text" && fixed_label
}

fn collect_bindings(
    members: &[LoweredMember],
    definitions: &BTreeMap<&str, &[LoweredMember]>,
    prefix: &str,
    edges: &mut Dependencies,
    links: &mut BTreeMap<String, String>,
    checks: &mut BindingChecks,
    inherited_overlay: bool,
) {
    let instances: BTreeSet<_> = members
        .iter()
        .filter_map(|m| match m {
            LoweredMember::BeginElement {
                key,
                kind: LoweredElementKind::Component(_),
                ..
            } => Some(key.as_str()),
            _ => None,
        })
        .collect();
    let stacks: BTreeSet<_> = members
        .iter()
        .filter_map(|member| match member {
            LoweredMember::BeginElement {
                key,
                kind: LoweredElementKind::Builtin(ItemKind::StackView),
                ..
            } => Some(key.as_str()),
            _ => None,
        })
        .collect();
    let path = |owner: &str, name: &str| {
        if instances.contains(owner) {
            format!("{prefix}{owner}/root.{name}")
        } else {
            format!("{prefix}{owner}.{name}")
        }
    };
    let scope_path = |owner: &str| path(owner, "").trim_end_matches('.').to_owned();
    let (fixed_labels, layout_progress) = geometry_sensitive_parts(members);
    let safe_binding = |owner: &str, kind, property, fixed_label| {
        geometry_safe_binding(kind, property, fixed_label)
            && !(property == "progress" && layout_progress.contains(owner))
    };

    fn dependencies(e: &ir::Expr, path: &impl Fn(&str, &str) -> String, out: &mut Vec<String>) {
        if e.op == "viewport_read" && scroll_view_bar_metric("ScrollView", &e.value) {
            if let Some(owner) = &e.owner {
                out.push(format!("@geometry:{}", path(owner, &e.value)));
            }
            return;
        }
        // The host publishes these values, so they are inputs to the graph.
        if matches!(
            e.op.as_str(),
            "focus_read"
                | "game_clock_read"
                | "area_2d_read"
                | "trigger_3d_read"
                | "combo_popup_read"
                | "button_pressed"
                | "text_selection_read"
                | "text_command_available"
                | "image_playback_read"
                | "scale_rotate_read"
                | "swipe_read"
                | "hover_read"
                | "touch_area_read"
                | "split_resizing"
                | "flick_motion_read"
        ) || e.op == "viewport_read" && !matches!(e.value.as_str(), "content-x" | "content-y")
        {
            return;
        }
        if let Some(owner) = &e.owner {
            if e.op == "combo_state_read" {
                let input = match e.value.as_str() {
                    "count" => "model",
                    "current-value" => "@combo-value",
                    "edit-text" => "@combo-draft",
                    _ => "@combo-selection",
                };
                out.push(path(owner, input));
                return;
            }
            if e.op == "range_position_read" {
                out.push(path(owner, "@range-position"));
                if e.value.contains("visual") {
                    out.push(path(owner, "@range-direction"));
                }
                return;
            }
            if e.op == "toggle_state_read" {
                out.extend(["checked", "check-state"].map(|name| path(owner, name)));
                return;
            }
            if matches!(e.op.as_str(), "text_accepts" | "text_validity") {
                out.extend(
                    builtins::TEXT_SUBMISSION_INPUTS
                        .iter()
                        .map(|name| path(owner, name)),
                );
                out.extend(["editable", "@combo-draft"].map(|name| path(owner, name)));
                return;
            }
            if matches!(
                e.op.as_str(),
                "list_selection_read"
                    | "list_row_selected"
                    | "tree_selection_keys"
                    | "list_selection_keys"
            ) || e.op == "tree_query"
                && matches!(e.value.as_str(), "is-row-selected" | "is-key-selected")
                || e.op == "table_selection_read"
                    && matches!(
                        e.value.as_str(),
                        "selection-count"
                            | "has-selection"
                            | "selection-active"
                            | "selection-dragging"
                    )
            {
                out.extend(
                    [
                        "@view-rows",
                        "current-index",
                        "current-key",
                        "current-row",
                        "multi-select",
                        "selection-target",
                    ]
                    .map(|name| path(owner, name)),
                );
                for argument in &e.args {
                    dependencies(argument, path, out);
                }
                return;
            }
            if e.op == "scroll_control_read" && e.value == "position" {
                out.push(path(owner, "size"));
            }
            let name = if e.op == "tree_query" {
                "@tree"
            } else if e.op == "view_count" && e.value == "source-row-count" {
                "@view-source"
            } else if matches!(e.op.as_str(), "view_count" | "view_index") {
                "@view-rows"
            } else if e.op == "stack_read" {
                "@stack"
            } else if e.op == "radio_checked" {
                "checked"
            } else if e.op == "navigation_active" {
                "@navigation-active"
            } else if e.op == "navigation_index" {
                "@navigation-choice"
            } else if e.op == "navigation_count" {
                "@navigation-count"
            } else {
                &e.value
            };
            let target = path(owner, name);
            out.push(
                if matches!(e.op.as_str(), "geometry_read" | "spatial_pose_query")
                    || e.op == "scene_view_query" && e.value != "render-stats"
                    || e.op == "scroll_control_read"
                        && (e.ty == Type::Bool || e.value.starts_with("visual-"))
                {
                    format!("@geometry:{target}")
                } else if e.op == "call" {
                    format!("{target}()")
                } else {
                    target
                },
            );
        }
        for argument in &e.args {
            dependencies(argument, path, out);
        }
    }

    let mut owners = vec!["root"];
    let mut layout_scopes = vec![(None, inherited_overlay)];
    let mut alias_handlers = Vec::new();
    let mut action_groups = Vec::new();
    let mut non_exclusive_groups = BTreeSet::new();
    let mut radio_groups = BTreeMap::<&str, Vec<(&str, Span, Vec<&str>)>>::new();
    let mut selection_controls = BTreeMap::<&str, (Span, Vec<(&str, Span)>)>::new();
    let mut state_inputs = BTreeMap::<(&str, &str), Vec<String>>::new();
    let mut kinds = BTreeMap::new();
    let mut swipe_pages = BTreeMap::<&str, Vec<&str>>::new();
    let mut range_directions = Vec::new();
    let mut preview_ranges = BTreeSet::new();
    for m in members {
        let (name, value, span): (&str, &ir::Expr, Span) = match m {
            LoweredMember::BeginElement {
                key, kind, span, ..
            } => {
                let item_kind = kind.builtin();
                if let Some(item_kind) = item_kind {
                    kinds.insert(key.as_str(), item_kind);
                }
                if let Some(item_kind) = item_kind.filter(|kind| item_scroll_control(*kind)) {
                    for metric in ["visual-position", "visual-size"] {
                        let mut inputs = ["size", "minimum-size", "policy"]
                            .map(|name| path(key, name))
                            .to_vec();
                        if metric == "visual-position" {
                            inputs.push(path(key, "position"));
                        }
                        edges.insert(format!("@geometry:{}", path(key, metric)), (*span, inputs));
                    }
                    for metric in ["active", "pressed", "hovered"] {
                        if item_scroll_state_property(item_kind, metric) {
                            let mut inputs = ["size", "policy", "interactive", "enabled"]
                                .map(|name| path(key, name))
                                .to_vec();
                            if metric == "active" {
                                inputs.push(path(key, "position"));
                            }
                            edges.insert(
                                format!("@geometry:{}", path(key, metric)),
                                (*span, inputs),
                            );
                        }
                    }
                }
                if *kind == LoweredElementKind::Builtin(ItemKind::ProgressIndicator) {
                    let inputs = ["minimum", "maximum", "progress"]
                        .map(|name| path(key, name))
                        .to_vec();
                    edges.insert(path(key, "@range-position"), (*span, inputs));
                    let mut scopes = owners.clone();
                    scopes.push(key);
                    range_directions.push((key.as_str(), *span, scopes));
                }
                if matches!(
                    kind,
                    LoweredElementKind::Builtin(
                        ItemKind::Slider | ItemKind::RangeSlider | ItemKind::Dial
                    )
                ) {
                    let mut inputs = vec![path(key, "minimum"), path(key, "maximum")];
                    if *kind == LoweredElementKind::Builtin(ItemKind::RangeSlider) {
                        inputs.extend(["lower-value", "upper-value"].map(|name| path(key, name)));
                    } else {
                        inputs.push(path(key, "value"));
                    }
                    if *kind != LoweredElementKind::Builtin(ItemKind::Dial) {
                        inputs.push(path(key, "live"));
                    }
                    edges.insert(path(key, "@range-position"), (*span, inputs));
                    let mut scopes = owners.clone();
                    scopes.push(key);
                    range_directions.push((key.as_str(), *span, scopes));
                }
                if item_kind == Some(ItemKind::StackLayout) {
                    selection_controls.entry(key).or_insert((*span, Vec::new()));
                }
                if let Some(parent) = owners.last()
                    && matches!(
                        (item_kind, kinds.get(parent).copied()),
                        (
                            Some(ItemKind::RadioButton),
                            Some(ItemKind::RadioGroup | ItemKind::ListView | ItemKind::GridView)
                        ) | (Some(ItemKind::TabButton), Some(ItemKind::TabBar))
                            | (Some(ItemKind::Tab), Some(ItemKind::TabWidget))
                            | (Some(ItemKind::SwipePage), Some(ItemKind::SwipeView))
                            | (_, Some(ItemKind::StackLayout))
                    )
                    && !item_kind.is_some_and(item_nonvisual_element)
                {
                    selection_controls
                        .entry(parent)
                        .or_insert_with(|| (*span, Vec::new()))
                        .1
                        .push((key, *span));
                }
                if *kind == LoweredElementKind::Builtin(ItemKind::SwipePage) {
                    swipe_pages
                        .entry(binding_scope(&owners))
                        .or_default()
                        .push(key);
                }
                if matches!(
                    kind,
                    LoweredElementKind::Builtin(ItemKind::TableView | ItemKind::StandardTableView)
                ) {
                    let mut inputs = vec![path(key, "undoable"), path(key, "pasteable")];
                    if *kind == LoweredElementKind::Builtin(ItemKind::StandardTableView) {
                        inputs.push(path(key, "model"));
                    }
                    for name in ["can-undo", "can-redo"] {
                        edges.insert(path(key, name), (*span, inputs.clone()));
                    }
                } else if *kind == LoweredElementKind::Builtin(ItemKind::TableRow) {
                    let table = binding_scope(&owners);
                    for name in ["can-undo", "can-redo"] {
                        if let Some((_, inputs)) = edges.get_mut(&path(table, name)) {
                            inputs.push(path(key, "@model"));
                        }
                    }
                }
                if *kind == LoweredElementKind::Builtin(ItemKind::TreeRow)
                    && binding_scope(&layout_scopes).0 == Some(ItemKind::TreeView)
                {
                    let tree = binding_scope(&owners);
                    edges.insert(
                        path(tree, "@tree"),
                        (
                            *span,
                            vec![
                                path(key, "@model"),
                                path(tree, "root-key"),
                                path(tree, "filter-text"),
                            ],
                        ),
                    );
                }
                if item_kind
                    .is_some_and(|kind| item_viewport_kind(kind) && !item_content_viewport(kind))
                {
                    let source = match *kind {
                        LoweredElementKind::Builtin(
                            ItemKind::StandardListView | ItemKind::StandardTableView,
                        ) => vec![path(key, "model")],
                        _ => Vec::new(),
                    };
                    edges.insert(path(key, "@view-source"), (*span, source));
                    let mut rows = vec![path(key, "@view-source")];
                    match *kind {
                        LoweredElementKind::Builtin(ItemKind::TreeView) => {
                            rows.push(path(key, "@tree"))
                        }
                        LoweredElementKind::Builtin(ItemKind::StandardTableView) => {
                            rows.extend([path(key, "filter-text"), path(key, "auto-sort")]);
                        }
                        _ => {}
                    }
                    edges.insert(path(key, "@view-rows"), (*span, rows));
                }
                owners.push(key);
                let overlay = binding_scope(&layout_scopes).1
                    || matches!(
                        kind,
                        LoweredElementKind::Builtin(ItemKind::PopupWindow | ItemKind::Tooltip)
                    );
                layout_scopes.push((item_kind, overlay));
                checks.geometry.overlays.insert(scope_path(key), overlay);
                if let LoweredElementKind::Component(symbol) = kind {
                    collect_bindings(
                        definitions[symbol.as_str()],
                        definitions,
                        &format!("{prefix}{key}/"),
                        edges,
                        links,
                        checks,
                        overlay,
                    );
                } else if item_kind.is_some_and(item_viewport_kind) {
                    for offset in ["content-x", "content-y"] {
                        edges.insert(path(key, offset), (*span, Vec::new()));
                    }
                }
                continue;
            }
            LoweredMember::ScrollTarget { target, span } => {
                let owner = binding_scope(&owners);
                let source = format!("@geometry:{}", path(target, "scroll-range"));
                for metric in ["position", "size"] {
                    edges.insert(
                        path(owner, metric),
                        (*span, vec![source.clone(), path(owner, "orientation")]),
                    );
                }
                continue;
            }
            LoweredMember::EndElement => {
                owners.pop();
                layout_scopes.pop();
                continue;
            }
            LoweredMember::ActionRef { owner, span } => {
                edges.insert(
                    path(binding_scope(&owners), "checked"),
                    (*span, vec![path(owner, "checked")]),
                );
                continue;
            }
            LoweredMember::ActionGroupRef { membership, span } => {
                action_groups.push((*binding_scope(&owners), membership.group.as_str(), *span));
                continue;
            }
            LoweredMember::RadioGroupRef { group, span } => {
                radio_groups.entry(group).or_default().push((
                    *binding_scope(&owners),
                    *span,
                    owners.clone(),
                ));
                continue;
            }
            LoweredMember::CheckGroupRef {
                group,
                property,
                span,
            } => {
                let member = binding_scope(&owners);
                edges
                    .entry(path(group, "check-state"))
                    .or_insert((*span, Vec::new()))
                    .1
                    .push(path(member, property));
                continue;
            }
            LoweredMember::Condition(value) | LoweredMember::Repeat { model: value, .. } => {
                let owner = binding_scope(&owners);
                let key = path(
                    owner,
                    if matches!(m, LoweredMember::Condition(_)) {
                        "@visible"
                    } else {
                        "@model"
                    },
                );
                let mut deps = Vec::new();
                dependencies(value, &path, &mut deps);
                edges.insert(key.clone(), (value.span, deps));
                if matches!(m, LoweredMember::Repeat { .. })
                    && let [.., parent, _] = owners.as_slice()
                    && let Some((_, inputs)) = edges.get_mut(&path(parent, "@view-source"))
                {
                    inputs.push(key.clone());
                }
                checks
                    .geometry
                    .sinks
                    .push((scope_path(owner), key, value.span));
                continue;
            }
            LoweredMember::StateSelection(selection) => {
                let mut deps = Vec::new();
                for (_, condition) in &selection.cases {
                    dependencies(condition, &path, &mut deps);
                }
                edges.insert(path(&selection.owner, "@state"), (selection.span, deps));
                continue;
            }
            LoweredMember::StateBinding(state) => {
                let owner = binding_scope(&owners);
                let binding = &state.binding;
                if matches!(
                    binding.name.as_str(),
                    "text" | "visible" | "enabled" | "layout-direction"
                ) || (kinds.get(owner) == Some(&ItemKind::ProgressIndicator)
                    && matches!(binding.name.as_str(), "minimum" | "maximum" | "progress"))
                {
                    let inputs = state_inputs
                        .entry((owner, binding.name.as_str()))
                        .or_default();
                    inputs.push(path(&state.owner, "@state"));
                    dependencies(&binding.value, &path, inputs);
                }
                if state.instance_input {
                    let destination = instance_storage(
                        path(owner, &binding.name),
                        &format!("{prefix}{owner}/"),
                        links,
                    );
                    let mut deps = vec![path(&state.owner, "@state")];
                    dependencies(&binding.value, &path, &mut deps);
                    edges
                        .entry(format!("@state-input:{destination}"))
                        .or_insert((binding.span, Vec::new()))
                        .1
                        .extend(deps);
                } else if !safe_binding(
                    owner,
                    binding_scope(&layout_scopes).0,
                    &binding.name,
                    fixed_labels.contains(owner),
                ) {
                    let key = path(owner, &format!("@state.{}.{}", state.case, binding.name));
                    let mut deps = vec![path(&state.owner, "@state")];
                    dependencies(&binding.value, &path, &mut deps);
                    edges.insert(key.clone(), (binding.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, binding.span));
                }
                continue;
            }
            LoweredMember::InstanceLayout(binding) => {
                let owner = binding_scope(&owners);
                if !safe_binding(owner, binding_scope(&layout_scopes).0, &binding.name, false) {
                    let key = path(owner, &format!("@layout.{}", binding.name));
                    let mut deps = Vec::new();
                    dependencies(&binding.value, &path, &mut deps);
                    edges.insert(key.clone(), (binding.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, binding.span));
                }
                continue;
            }
            LoweredMember::Animation(animation) => {
                let Some(enabled) = &animation.enabled else {
                    continue;
                };
                let owner = binding_scope(&owners);
                if !safe_binding(
                    owner,
                    binding_scope(&layout_scopes).0,
                    &animation.property,
                    false,
                ) {
                    let key = path(owner, &format!("@animate.{}", animation.property));
                    let mut deps = Vec::new();
                    dependencies(enabled, &path, &mut deps);
                    edges.insert(key.clone(), (animation.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, animation.span));
                }
                continue;
            }
            LoweredMember::StateTiming(timing) => {
                let owner = binding_scope(&owners);
                let animation = &timing.animation;
                if !safe_binding(
                    owner,
                    binding_scope(&layout_scopes).0,
                    &animation.property,
                    false,
                ) {
                    let key = path(
                        owner,
                        &format!(
                            "@transition.{}.{}.{}",
                            timing.case, timing.direction, animation.property
                        ),
                    );
                    let mut deps = vec![path(&timing.owner, "@state")];
                    if let Some(enabled) = &animation.enabled {
                        dependencies(enabled, &path, &mut deps);
                    }
                    edges.insert(key.clone(), (animation.span, deps));
                    checks
                        .geometry
                        .sinks
                        .push((scope_path(owner), key, animation.span));
                }
                continue;
            }
            LoweredMember::Property(p) => (&p.name, &p.init, p.span),
            LoweredMember::Handler(callback) => {
                checks
                    .ownership
                    .callback(None, callback, prefix.is_empty(), &path);
                continue;
            }
            LoweredMember::Callback(callback) | LoweredMember::InstanceHandler(callback) => {
                let owner = binding_scope(&owners);
                let endpoint = matches!(m, LoweredMember::Callback(_))
                    .then(|| format!("{}()", path(owner, &callback.name)));
                checks
                    .ownership
                    .callback(endpoint, callback, prefix.is_empty(), &path);
                let mut deps = Vec::new();
                for statement in ir::walk_statements(&callback.body) {
                    match statement {
                        ir::Statement::If { condition, .. } => {
                            dependencies(condition, &path, &mut deps)
                        }
                        ir::Statement::Jump { value: None, .. } => {}
                        ir::Statement::Jump {
                            value: Some(model), ..
                        }
                        | ir::Statement::StoreLocal { value: model, .. }
                        | ir::Statement::For { model, .. }
                        | ir::Statement::Let { value: model, .. } => {
                            dependencies(model, &path, &mut deps);
                        }
                        ir::Statement::Assignment(assignment) => {
                            dependencies(&assignment.value, &path, &mut deps)
                        }
                        ir::Statement::Evaluate { evaluate } => {
                            dependencies(evaluate, &path, &mut deps);
                        }
                        ir::Statement::Emit { signal: call } | ir::Statement::Invoke(call) => {
                            deps.push(format!("{}()", path(&call.owner, &call.name)));
                            for arg in &call.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::Log { level, message, .. } => {
                            dependencies(level, &path, &mut deps);
                            dependencies(message, &path, &mut deps);
                        }
                        ir::Statement::Navigate(navigation) => {
                            if let Some(page) = &navigation.page {
                                dependencies(page, &path, &mut deps);
                            }
                            if let Some(argument) = &navigation.argument {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::SceneTouch(command) => {
                            for arg in command.input.operands() {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::ScrollCommand(command) => {
                            for arg in &command.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::PositionChild(command) => {
                            for alignment in &command.alignments {
                                dependencies(alignment, &path, &mut deps);
                            }
                        }
                        ir::Statement::SourceSelection(command) => {
                            for arg in &command.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::TextCommand(command) => {
                            for arg in &command.args {
                                dependencies(arg, &path, &mut deps);
                            }
                        }
                        ir::Statement::MoveColumn(command) | ir::Statement::MoveRow(command) => {
                            for position in &command.positions {
                                dependencies(position, &path, &mut deps);
                            }
                        }
                        ir::Statement::ModelEdit {
                            model, arguments, ..
                        } => {
                            dependencies(model, &path, &mut deps);
                            for argument in arguments {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::MoveNavigationItem { positions, .. } => {
                            for position in positions {
                                dependencies(position, &path, &mut deps);
                            }
                        }
                        ir::Statement::SetRowHeight(command) => {
                            for argument in &command.arguments {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::TableSelectionCommand(command) => {
                            for argument in &command.args {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::TableSortCommand(command) => {
                            for argument in &command.args {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::RestoreSplit(command) => {
                            dependencies(&command.state, &path, &mut deps);
                        }
                        ir::Statement::TreeCommand(command) => {
                            for argument in &command.args {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::WindowCommand(command) => {
                            if let Some(argument) = &command.argument {
                                dependencies(argument, &path, &mut deps);
                            }
                        }
                        ir::Statement::Media(command) => {
                            if let Some(position) = &command.position {
                                dependencies(position, &path, &mut deps);
                            }
                        }
                        ir::Statement::CheckGroupCommand(command) => {
                            dependencies(&command.state, &path, &mut deps)
                        }
                        ir::Statement::Timer(_)
                        | ir::Statement::Popup(_)
                        | ir::Statement::NativeDialogOpen(_)
                        | ir::Statement::SecondaryWindowCommand(_)
                        | ir::Statement::FocusCommand(_)
                        | ir::Statement::ButtonClick(_)
                        | ir::Statement::ButtonToggle { .. }
                        | ir::Statement::TableHistoryCommand { .. }
                        | ir::Statement::SwipeCancel { .. }
                        | ir::Statement::CancelFlick { .. }
                        | ir::Statement::ReturnToBounds { .. }
                        | ir::Statement::WindowClose { .. } => {}
                    }
                }
                if let Some(result) = &callback.result {
                    dependencies(result, &path, &mut deps);
                }
                let owner = binding_scope(&owners);
                let slot = format!("{}()", path(owner, &callback.name));
                if let Some(target) = &callback.alias {
                    let target = format!("{}()", path(&target.owner, &target.name));
                    if callback.has_handler {
                        alias_handlers.push((target.clone(), callback.span, deps));
                    }
                    links.insert(slot.clone(), target.clone());
                    edges.insert(slot, (callback.span, vec![target]));
                } else if matches!(m, LoweredMember::InstanceHandler(_)) {
                    let destination = terminal_binding(slot, links);
                    edges
                        .entry(destination)
                        .or_insert((callback.span, Vec::new()))
                        .1
                        .extend(deps);
                } else {
                    edges.insert(slot, (callback.span, deps));
                }
                continue;
            }
            LoweredMember::Binding(b) | LoweredMember::InstanceLink(b)
                if instances.contains(binding_scope(&owners)) =>
            {
                (&b.name, &b.value, b.span)
            }
            LoweredMember::Binding(b)
                if b.name == "initial-page" && stacks.contains(binding_scope(&owners)) =>
            {
                ("@stack", &b.value, b.span)
            }
            LoweredMember::Binding(b) | LoweredMember::ControlLink(b) => {
                (&b.name, &b.value, b.span)
            }
            _ => continue,
        };
        let mut deps = Vec::new();
        dependencies(value, &path, &mut deps);
        let owner = binding_scope(&owners);
        if name == "exclusive" && value.op == "literal" && value.value == "false" {
            non_exclusive_groups.insert(*owner);
        }
        if name == "live" && !(value.op == "literal" && value.value == "true") {
            preview_ranges.insert(*owner);
        }
        let mut destination = path(owner, name);
        if let LoweredMember::Property(property) = m
            && property.mode == ast::PropertyMode::BoundInput
        {
            checks
                .ownership
                .inputs
                .insert(destination.clone(), property.init.span);
        }
        if !instances.contains(owner)
            && matches!(m, LoweredMember::Binding(_) | LoweredMember::ControlLink(_))
            && !safe_binding(
                owner,
                binding_scope(&layout_scopes).0,
                name,
                fixed_labels.contains(owner),
            )
        {
            checks
                .geometry
                .sinks
                .push((scope_path(owner), destination.clone(), span));
        }
        if value.op == "control_read"
            && let Some(target) = &value.owner
        {
            checks
                .geometry
                .sinks
                .push((scope_path(target), path(target, &value.value), span));
        }
        if instances.contains(owner) {
            // Keep alias edges in the instance. The caller replaces the
            // initializer at the storage endpoint reached by those edges.
            destination = instance_storage(destination, &format!("{prefix}{owner}/"), links);
            if matches!(m, LoweredMember::Binding(binding) if !binding.initial) {
                checks.ownership.inputs.insert(destination.clone(), span);
            }
        }
        let forwards = matches!(m, LoweredMember::Property(p) if p.alias)
            || matches!(
                m,
                LoweredMember::ControlLink(_) | LoweredMember::InstanceLink(_)
            );
        if forwards
            && value.op != "check_group_read"
            && let [target] = deps.as_slice()
        {
            if prefix.is_empty()
                && !matches!(m, LoweredMember::Property(property) if property.composed_body)
            {
                checks
                    .ownership
                    .links
                    .push(crate::ownership::Access::new(target.clone(), span));
            }
            links.insert(destination.clone(), target.clone());
        }
        edges.insert(destination, (span, deps));
    }
    for (&key, &kind) in &kinds {
        if !matches!(
            kind,
            ItemKind::ComboBox | ItemKind::Tumbler | ItemKind::PathView
        ) {
            continue;
        }
        let value = path(key, "current-value");
        let index = path(key, "current-index");
        let draft = path(key, "edit-text");
        let by_value = edges.contains_key(&value);
        let selection = path(key, "@combo-selection");
        let span = edges
            .get(&value)
            .or_else(|| edges.get(&index))
            .map(|(span, _)| *span)
            .unwrap_or_default();
        edges.insert(
            selection.clone(),
            (
                span,
                vec![
                    path(key, "model"),
                    if by_value { value.clone() } else { index },
                ],
            ),
        );
        let value_source = if by_value { value } else { selection.clone() };
        edges.insert(path(key, "@combo-value"), (span, vec![value_source]));
        let draft_source = if edges.contains_key(&draft) {
            draft
        } else {
            selection
        };
        edges.insert(path(key, "@combo-draft"), (span, vec![draft_source]));
    }
    for (range, span, ancestors) in range_directions {
        if kinds[range] == "ProgressIndicator" {
            if let Some((_, inputs)) = edges.get_mut(&path(range, "@range-position")) {
                for name in ["minimum", "maximum", "progress"] {
                    inputs.extend(
                        state_inputs
                            .get(&(range, name))
                            .into_iter()
                            .flatten()
                            .cloned(),
                    );
                }
            }
        }
        if preview_ranges.contains(range)
            && kinds[range] != "Dial"
            && let Some((_, inputs)) = edges.get_mut(&path(range, "@range-position"))
        {
            inputs.extend(["step", "snap-mode"].map(|name| path(range, name)));
        }
        let mut directions = vec![path(range, "orientation")];
        for owner in ancestors {
            directions.push(path(owner, "layout-direction"));
            directions.extend(
                state_inputs
                    .get(&(owner, "layout-direction"))
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
        }
        edges.insert(path(range, "@range-direction"), (span, directions));
    }
    for (action, group, span) in action_groups {
        if !non_exclusive_groups.contains(group) {
            edges.insert(
                path(action, "checked"),
                (
                    span,
                    vec![path(action, "checkable"), path(group, "current-value")],
                ),
            );
        }
    }
    for (group, options) in radio_groups {
        let value_selection = path(group, "current-value");
        if !edges.contains_key(&value_selection) {
            let index_selection = path(group, "current-index");
            for (option, span, _) in options {
                edges.insert(
                    path(option, "checked"),
                    (span, vec![index_selection.clone()]),
                );
            }
            continue;
        }
        // A value selects the first mounted matching option. A later option
        // depends on the preceding candidates, while an earlier one can read
        // its selection without evaluating later labels.
        let mut previous = None;
        for (option, span, ancestors) in options {
            let value = path(option, "value");
            let mut inputs = if edges.contains_key(&value) {
                vec![value]
            } else {
                let mut inputs = state_inputs
                    .get(&(option, "text"))
                    .cloned()
                    .unwrap_or_default();
                inputs.push(path(option, "text"));
                inputs
            };
            let mut read_flag = |owner, name| {
                inputs.push(path(owner, name));
                inputs.extend(
                    state_inputs
                        .get(&(owner, name))
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
            };
            for (index, &ancestor) in ancestors.iter().enumerate() {
                read_flag(ancestor, "@visible");
                match kinds.get(ancestor) {
                    Some(ItemKind::Tab | ItemKind::StackPage | ItemKind::SwipePage) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "enabled");
                    }
                    Some(ItemKind::Dialog | ItemKind::Drawer | ItemKind::PopupWindow) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "open");
                    }
                    Some(ItemKind::StackView) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "@stack");
                    }
                    Some(ItemKind::TabWidget) => read_flag(ancestor, "current-index"),
                    Some(ItemKind::StackLayout) => read_flag(ancestor, "@navigation-choice"),
                    Some(ItemKind::SwipeView) => {
                        read_flag(ancestor, "visible");
                        read_flag(ancestor, "current-index");
                        for page in swipe_pages.get(ancestor).into_iter().flatten() {
                            read_flag(page, "visible");
                            read_flag(page, "enabled");
                            read_flag(page, "@visible");
                        }
                    }
                    Some(ItemKind::EmptyState) if index > 0 => {
                        read_flag(ancestors[index - 1], "@view-rows")
                    }
                    _ => {}
                }
            }
            inputs.extend(previous.take());
            let candidate = path(option, "@group-candidate");
            edges.insert(candidate.clone(), (span, inputs));
            edges.insert(
                path(option, "checked"),
                (span, vec![candidate.clone(), value_selection.clone()]),
            );
            previous = Some(candidate);
        }
    }
    for (group, (group_span, options)) in selection_controls {
        let kind = kinds[group];
        let navigation = kind.is_navigation_group();
        let choice = if navigation {
            "@navigation-choice"
        } else {
            "@radio-selected"
        };
        let selection = path(group, choice);
        let value = path(group, "current-value");
        let by_value = edges.contains_key(&value);
        let mut inputs = if by_value {
            vec![value]
        } else {
            vec![path(group, "current-index")]
        };
        if navigation {
            edges.insert(
                path(group, "@navigation-count"),
                (
                    group_span,
                    options
                        .iter()
                        .map(|(option, _)| path(option, "@model"))
                        .collect(),
                ),
            );
        }
        if kind == ItemKind::RadioGroup || navigation {
            if kind == ItemKind::SwipeView {
                inputs.push(path(group, "visible"));
                inputs.extend(
                    state_inputs
                        .get(&(group, "visible"))
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
            }
            for (option, span) in options {
                let flags: &[_] = if kind == ItemKind::StackLayout {
                    &["@model"]
                } else {
                    &["@model", "@visible", "visible", "enabled"]
                };
                for &flag in flags {
                    inputs.push(path(option, flag));
                    inputs.extend(
                        state_inputs
                            .get(&(option, flag))
                            .into_iter()
                            .flatten()
                            .cloned(),
                    );
                }
                if by_value {
                    let key = path(option, "value");
                    if edges.contains_key(&key) {
                        inputs.push(key);
                    } else {
                        inputs.push(path(option, "text"));
                        inputs.extend(
                            state_inputs
                                .get(&(option, "text"))
                                .into_iter()
                                .flatten()
                                .cloned(),
                        );
                    }
                }
                edges.insert(
                    path(
                        option,
                        if navigation {
                            "@navigation-active"
                        } else {
                            "checked"
                        },
                    ),
                    (span, vec![selection.clone()]),
                );
            }
        } else {
            inputs.extend(["current-key", "@view-rows"].map(|name| path(group, name)));
            for (option, span) in options {
                edges.insert(path(option, "checked"), (span, vec![selection.clone()]));
            }
        }
        edges.insert(selection, (group_span, inputs));
    }
    for (target, span, dependencies) in alias_handlers {
        edges
            .entry(terminal_binding(target, links))
            .or_insert((span, Vec::new()))
            .1
            .extend(dependencies);
    }
}

fn terminal_binding(mut name: String, links: &BTreeMap<String, String>) -> String {
    let mut seen = BTreeSet::new();
    while let Some(next) = links.get(&name)
        && seen.insert(name.clone())
    {
        name = next.clone();
    }
    name
}

fn instance_storage(mut name: String, scope: &str, links: &BTreeMap<String, String>) -> String {
    let mut seen = BTreeSet::new();
    while let Some(next) = links.get(&name)
        && next.starts_with(scope)
        && seen.insert(name.clone())
    {
        name = next.clone();
    }
    name
}

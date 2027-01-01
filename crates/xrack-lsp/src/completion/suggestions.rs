//! Choose candidates for unqualified expressions and declarations.

use super::*;

pub(super) fn suggest<'a>(
    index: &Index<'a>,
    scope: usize,
    head: &[&Token<'a>],
    items: &mut Items<'a>,
    workspace: Option<(&Workspace<'_>, &[Token<'_>])>,
) {
    let role = index.scopes[scope].role;
    let radio_group = matches!(
        role,
        Role::Component {
            base: "RadioGroup",
            ..
        } | Role::Element {
            kind: "RadioGroup",
            ..
        }
    );
    if items.prefix.starts_with('@') {
        if head.is_empty()
            && matches!(role, Role::Component { .. } | Role::Element { .. })
            && !index
                .ancestors(scope)
                .any(|ancestor| !index.scopes[ancestor].repeat_model.is_empty())
        {
            items.add("@children", KEYWORD, catalog::CHILDREN_DOC);
        } else {
            items.special_forms();
        }
        if head.is_empty() && matches!(role, Role::Component { .. } | Role::Element { .. }) {
            items.add("@slot", KEYWORD, "named component slot");
        }
        return;
    }
    let head = if matches!(role, Role::Record { .. } | Role::RecordValue(_)) {
        &head[head
            .iter()
            .rposition(|t| t.text == ",")
            .map_or(0, |i| i + 1)..]
    } else {
        head
    };
    let first = head.first().map_or("", |t| t.text);
    let last = head.last().map_or("", |t| t.text);
    if scope == 0 {
        let declaration = match head {
            [export, rest @ ..] if export.text == "export" => rest,
            _ => head,
        };
        match declaration {
            [component, id] if component.text == "component" && name(id.text) => {
                items.add("inherits", KEYWORD, "base component");
            }
            [component, id, inherits]
                if component.text == "component"
                    && name(id.text)
                    && inherits.text == "inherits" =>
            {
                items.add(
                    "Object",
                    CLASS,
                    "nonvisual component with independent state",
                );
                items.elements(index, |kind| !nonvisual_element(kind));
            }
            [] => items.words(
                if first == "export" {
                    "component global struct enum"
                } else {
                    "import translations export component global struct enum type"
                },
                KEYWORD,
                "XRack declaration",
            ),
            _ => {}
        }
        return;
    }
    if let [_, op] = head
        && matches!(op.text, ":" | "<-")
        && let Role::Element { kind, .. } = index.scopes[scope].role
        && let Some(item) = builtins::ItemKind::from_name(kind)
        && let Some(
            target @ (xrack_ir::semantic::BindingTarget::LayoutItem
            | xrack_ir::semantic::BindingTarget::AccessibleLabel),
        ) = xrack_ir::semantic::binding_target(item, first)
    {
        let component = index.component(scope);
        for (slot, candidate) in index.scopes.iter().enumerate() {
            if let Role::Element { id: Some(id), kind } = candidate.role
                && component == index.component(slot)
                && kind != "LayoutItemProxy"
                && xrack_ir::semantic::geometry_owner(kind)
                && !index.ancestors(scope).any(|parent| parent == slot)
                && index
                    .ancestors(slot)
                    .all(|i| index.scopes[i].repeat_model.is_empty())
            {
                if target == xrack_ir::semantic::BindingTarget::AccessibleLabel {
                    if matches!(kind, "Label" | "Text" | "StyledText") {
                        items.add(id, VARIABLE, "accessible label");
                    }
                } else {
                    items.add(id, VARIABLE, "layout target");
                }
            }
        }
        return;
    }
    if let Some(lines) = xrack_ir::semantic::anchor_target_lines(first)
        && let [_, operator, rest @ ..] = head
        && matches!(operator.text, ":" | "<-")
        && anchor_completion_allowed(index, scope, first)
    {
        let parent = index.scopes[scope].parent;
        let siblings = index
            .scopes
            .iter()
            .enumerate()
            .filter_map(|(i, candidate)| {
                if candidate.parent == parent
                    && i != scope
                    && let Role::Element { id: Some(id), kind } = candidate.role
                    && xrack_ir::semantic::geometry_owner(kind)
                {
                    Some(id)
                } else {
                    None
                }
            });
        if rest.is_empty() {
            items.add("parent", VARIABLE, "layout parent");
            for id in siblings {
                items.add(id, VARIABLE, "anchor target");
            }
        } else if let [target, dot] = rest
            && dot.text == "."
            && (target.text == "parent" || siblings.into_iter().any(|id| id == target.text))
        {
            items.words(lines, PROPERTY, "anchor line");
            return;
        }
    }
    if last == "." {
        qualified(index, scope, head, items, workspace);
        return;
    }
    let view = matches!(
        role,
        Role::Component { .. } | Role::Element { .. } | Role::ViewBlock
    );
    let clause = view.then(|| view_clause(head)).flatten();
    let child_head = clause.map_or(head, |(separator, _)| &head[separator + 1..]);
    let full_width = view && full_width_assignment(head).is_some();
    if view && (last == ":=" || full_width || clause.is_some() && child_head.is_empty()) {
        let named = matches!(child_head, [id, assign] if name(id.text) && assign.text == ":=")
            || full_width;
        child_types(index, scope, items, named, clause.map(|(_, kind)| kind));
        return;
    }
    if last == "->"
        || matches!(role, Role::Record { .. }) && last == ":"
        || first == "let"
            && matches!(role, Role::Handler | Role::StatementBlock)
            && matches!(last, ":" | "[")
            && !head.iter().any(|token| token.text == "=")
        || head.iter().any(|t| t.text == "property") && matches!(last, "<" | "[")
        || head
            .iter()
            .any(|t| matches!(t.text, "callback" | "function" | "signal"))
            && last == ":"
    {
        items.types(index);
        return;
    }
    let kind = match role {
        Role::Component { base, .. } => index.builtin_base(base).map_or(base, |kind| kind.name()),
        Role::Element { kind, .. } => kind,
        Role::States if !head.iter().any(|t| t.text == "when") => {
            items.add("when", KEYWORD, "state condition");
            return;
        }
        Role::State | Role::StateTransition
            if !head.iter().any(|token| matches!(token.text, ":" | "<-")) =>
        {
            let timing = matches!(role, Role::StateTransition);
            if timing && first != "animate" {
                items.add("animate", KEYWORD, "state transition");
                return;
            }
            if timing {
                items.add("*", PROPERTY, "all animatable state properties");
            } else {
                items.words("in out in-out", KEYWORD, "transition direction");
            }
            if let Some(element) = index.element(scope) {
                add_state_properties(index, element, timing, items);
            }
            if let Some(component) = index.component(scope) {
                for (i, candidate) in index.scopes.iter().enumerate() {
                    if let Role::Element { id: Some(id), .. } = candidate.role
                        && index.component(i) == Some(component)
                    {
                        items.add(id, VARIABLE, "state target");
                    }
                }
            }
            return;
        }
        Role::Animation
            if first == "enabled" && head.iter().any(|token| matches!(token.text, ":" | "<-")) =>
        {
            ""
        }
        Role::Animation => {
            if first == "easing" && head.iter().any(|token| matches!(token.text, ":" | "<-")) {
                items.words(
                    "linear ease ease-in ease-out ease-in-out cubic-bezier",
                    ENUM_MEMBER,
                    "easing curve",
                );
            } else {
                items.words(
                    "duration delay easing enabled",
                    PROPERTY,
                    "animation option",
                );
            }
            return;
        }
        _ => "",
    };
    if (builtins::button_group_member(kind) || kind == "Action")
        && first == "group"
        && head.iter().any(|token| matches!(token.text, ":" | "<-"))
    {
        let group_kind = if kind == "Action" {
            "ActionGroup"
        } else {
            "ButtonGroup"
        };
        if let Some(component) = index.component(scope) {
            for (i, candidate) in index.scopes.iter().enumerate() {
                if let Role::Element { kind, id: Some(id) } = candidate.role
                    && kind == group_kind
                    && index.component(i) == Some(component)
                {
                    items.add(id, VARIABLE, group_kind);
                }
            }
        }
        return;
    }
    if kind == "SplitView" && first == "fill-pane" && last == ":" {
        for candidate in &index.scopes {
            if candidate.parent == scope
                && let Role::Element { id: Some(id), kind } = candidate.role
                && !matches!(
                    kind,
                    "Shortcut" | "Tooltip" | "Dialog" | "Drawer" | "PopupWindow" | "Menu"
                )
            {
                items.add(id, VARIABLE, "direct pane");
            }
        }
        return;
    }
    let in_handler = matches!(role, Role::Handler | Role::StatementBlock);
    let expression = in_handler
        || matches!(role, Role::States | Role::ExpressionBlock)
        || matches!(first, "if" | "for" | "..")
        || head
            .iter()
            .any(|t| matches!(t.text, ":" | "<-" | "<->" | "=" | "+=" | "-="));
    if expression {
        items.expected_value = expected_value_type(index, scope, head);
        if in_handler && matches!(head, [keyword] if keyword.text == "let") {
            items.add("mut", KEYWORD, "allow reassignment in this lexical scope");
        }
        if in_handler && head.is_empty() {
            items.words(
                "if for let break continue return",
                KEYWORD,
                "XRack statement",
            );
            items.add("let mut", KEYWORD, "declare a mutable local variable");
        }
        items.add("match", KEYWORD, "exhaustive enum expression");
        if let Some((ty, _)) = index.combo_option_data(scope) {
            let detail = ty
                .as_ref()
                .map_or_else(|| "ComboBox model item".into(), completion_type_name);
            items.value("option-data", VARIABLE, &detail, ty.as_ref());
        }
        if let Some(inputs) = index.template_inputs(scope) {
            for (name, ty) in inputs {
                items.add_ranked(name, VARIABLE, &ty.name(), items.value_rank(Some(&ty)));
            }
        }
        if let Some(ty) =
            expected_type(index, scope, head, kind).or_else(|| items.expected_value.clone())
        {
            for &variant in ty.enum_variants() {
                items.value(variant, ENUM_MEMBER, &ty.name(), Some(&ty));
            }
        }
        for ancestor in index.ancestors(scope) {
            for member in index.members(ancestor, false) {
                items.member(member);
            }
        }
        if let Some(component) = index.component(scope) {
            for (i, candidate) in index.scopes.iter().enumerate() {
                if let Role::Element { id: Some(id), .. } = candidate.role
                    && index.component(i) == Some(component)
                {
                    items.add(id, VARIABLE, "element id");
                }
            }
        }
        items.words("root self", KEYWORD, "XRack expression");
        if items
            .expected_value
            .as_ref()
            .is_none_or(|ty| *ty == Type::Bool)
            || !items.prefix.is_empty()
        {
            for value in ["true", "false"] {
                items.value(value, KEYWORD, "bool", Some(&Type::Bool));
            }
        }
        items.special_forms();
        for scope in &index.scopes {
            if let Role::Component {
                name,
                base: "global",
                ..
            } = scope.role
            {
                items.add(name, VARIABLE, "shared global");
            }
        }
        for namespace in builtins::NAMESPACES {
            let statements_allowed = in_handler && head.is_empty() && index.effects_allowed(scope);
            let has_member = builtins::FUNCTIONS.iter().any(|function| {
                function.namespace == *namespace
                    && (statements_allowed || function.result.is_some())
            }) || builtins::CONSTANTS
                .iter()
                .any(|constant| constant.namespace == *namespace);
            if has_member && index.builtin_namespace_visible(scope, namespace) {
                items.add(namespace, CLASS, "built-in namespace");
            }
        }
        return;
    }
    if let Role::RecordValue(record) = role {
        for member in index.record(record) {
            items.member(member);
        }
        return;
    }
    if matches!(role, Role::ViewBlock) {
        child_types(index, scope, items, false, None);
        items.words("if for match", KEYWORD, "XRack view");
        return;
    }
    if !kind.is_empty() {
        let animation = first == "animate";
        if animation && matches!(kind, "Loader3D" | "Repeater3D" | "MeshLoader3D") {
            return;
        }
        let mesh_attachment_allowed = matches!(role, Role::Element { .. })
            && index
                .element(index.scopes[scope].parent)
                .is_some_and(|parent| {
                    matches!(
                        index.scopes[parent].role,
                        Role::Element {
                            kind: "Model3D",
                            ..
                        } | Role::Component {
                            base: "Model3D",
                            ..
                        }
                    )
                });
        let spec = xrack_ir::builtin_schema::named(kind);
        if let Some(spec) = spec {
            builtin::bindings(
                index,
                scope,
                items,
                spec,
                animation,
                mesh_attachment_allowed,
            );
        } else {
            for name in xrack_ir::semantic::layout_item_property_names() {
                if let Some(ty) = layout_item_property(name)
                    && anchor_completion_allowed(index, scope, name)
                    && (!animation || builtins::animation_value_type(&ty))
                    && (animation
                        || !index
                            .bound
                            .get(&scope)
                            .is_some_and(|set| set.contains_key(name)))
                {
                    items.add(name, PROPERTY, &completion_type_name(&ty));
                }
            }
        }
        if matches!(kind, "Loader" | "Loader3D") && !animation {
            builtin::handlers(index, scope, items, spec);
            items.components(index);
            return;
        }
        if kind == "SoundEffect" {
            return;
        }
        if matches!(kind, "ComboPopup" | "TableColumn") {
            if !animation {
                child_types(index, scope, items, false, None);
            }
            return;
        }
        if spec.is_some_and(|spec| spec.kind.is_timer()) {
            if !animation {
                builtin::handlers(index, scope, items, spec);
            }
            return;
        }
        if !animation {
            let instance = matches!(role, Role::Element { .. }) && !is_builtin(kind);
            if matches!(
                index.scopes[index.scopes[scope].parent].role,
                Role::Element {
                    kind: "TableRow",
                    ..
                }
            ) {
                items.add("clipboard-text", PROPERTY, "string");
            }
            if instance
                && index.ancestors(scope).any(|ancestor| {
                    matches!(
                        index.scopes[ancestor].role,
                        Role::Element {
                            kind: "TableRow",
                            ..
                        }
                    )
                })
            {
                items.add(
                    "clipboard-target",
                    PROPERTY,
                    "string · row-linked in-out property",
                );
                items.add(
                    "clipboard-paste",
                    FUNCTION,
                    "(string) → { accepted, value }",
                );
            }
            if kind == "SplitView" {
                items.add("SplitHandle", CLASS, "split handle template");
            }
            for member in index.members(scope, false) {
                if member.is_callback || member.is_signal {
                    items.callback_handler(member);
                } else if instance
                    && member.visibility == "in-out"
                    && let Some(ty) = &member.ty
                {
                    items.add(
                        &member.name,
                        member.kind,
                        &format!("{} · supports two-way binding", ty.name()),
                    );
                } else if matches!(member.visibility.as_str(), "in" | "in-out") {
                    items.member(member);
                }
            }
            if instance {
                items.add("states", KEYWORD, "conditional component inputs and layout");
                items.elements(index, |kind| !nonvisual_element(kind));
                return;
            }
            if let Some(owner) = builtins::ItemKind::from_name(kind) {
                for part in builtins::ItemKind::BUILTINS {
                    if let Some(spec) = part.control_part().filter(|part| part.accepts(owner)) {
                        items.add(part.name(), CLASS, spec.description);
                    }
                }
            }
            items.add("@children", KEYWORD, catalog::CHILDREN_DOC);
            items.add("@slot", KEYWORD, "named component slot");
            items.add("slot", KEYWORD, "supply content to a named slot");
            items.add("match", KEYWORD, "enum-based component branches");
            if matches!(role, Role::Component { .. }) {
                items.words(
                    "mounted activated unmounted",
                    FUNCTION,
                    "component lifecycle handler",
                );
                items.add(
                    "signal",
                    KEYWORD,
                    "declare a typed event with multiple listeners",
                );
                items.add("on", KEYWORD, "listen to on source.signal(args) => { ... }");
                items.add(
                    "changed",
                    KEYWORD,
                    "observe a property after the frame commits",
                );
            }
            for declaration in ["function", "public function"] {
                items.add(declaration, KEYWORD, "component callable");
            }
            items.add(
                "private function",
                KEYWORD,
                "component-local implementation",
            );
            items.add(
                "private pure function",
                KEYWORD,
                "component-local calculation",
            );
            items.add(
                "pure function",
                KEYWORD,
                "component function with no side effects",
            );
            builtin::handlers(index, scope, items, spec);
            if radio_group {
                items.add("RadioButton", CLASS, "RadioGroup option");
            } else {
                child_types(index, scope, items, false, None);
            }
            items.words(
                "property callback pure in out in-out private if for animate states",
                KEYWORD,
                "XRack member",
            );
        }
    }
}

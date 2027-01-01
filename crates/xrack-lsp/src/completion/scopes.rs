//! Index lexical scopes, locals, signatures, and member visibility.

use super::*;

impl<'a> Index<'a> {
    pub(super) fn new(tokens: &[&Token<'a>], end: usize) -> Self {
        Self::build(tokens, end, None)
    }

    pub(super) fn build(
        tokens: &[&Token<'a>],
        end: usize,
        source: Option<(&str, &[Token<'a>])>,
    ) -> Self {
        let mut scopes = vec![Scope {
            role: Role::File,
            parent: 0,
            header: 0..0,
            body: 0,
            close: end,
            statement: 0,
            brackets: 0,
            members: vec![],
            repeat_model: vec![],
        }];
        let mut imports = Vec::new();
        let mut combo_models = BTreeMap::new();
        let mut value_navigation = BTreeSet::new();
        let mut non_exclusive = BTreeSet::new();
        let mut handler_names = BTreeMap::new();
        let mut action_links = BTreeSet::new();
        let mut writable_styled_content = BTreeSet::new();
        let mut bound = BTreeMap::<usize, BTreeMap<&str, usize>>::new();
        let mut handled = BTreeMap::<usize, BTreeMap<&str, usize>>::new();
        let mut current = 0;
        for (i, token) in tokens.iter().enumerate() {
            if matches!(
                scopes[current].role,
                Role::Element { .. } | Role::Component { .. }
            ) && tokens
                .get(i + 1)
                .is_some_and(|next| matches!(next.text, ":" | "<-" | "<->"))
                && name(token.text)
                && (scopes[current].statement == i
                    || source.is_some_and(|(text, _)| {
                        i > 0
                            && text[tokens[i - 1].range.end..token.range.start]
                                .contains(['\n', '\r'])
                    }))
            {
                if token.text == "exclusive"
                    && tokens.get(i + 2).is_some_and(|t| t.text == "false")
                    && tokens
                        .get(i + 3)
                        .is_none_or(|t| matches!(t.text, ";" | "}"))
                {
                    non_exclusive.insert(current);
                }
                if token.text == "styled-content" && tokens[i + 1].text == "<->" {
                    writable_styled_content.insert(current);
                }
                bound
                    .entry(current)
                    .or_default()
                    .insert(token.text, token.range.start);
            }
            match token.text {
                "[" if matches!(&tokens[scopes[current].statement..i], [name] if name.text == "states") =>
                {
                    scopes.push(Scope {
                        role: Role::States,
                        parent: current,
                        header: i..i,
                        body: token.range.end,
                        close: end,
                        statement: i + 1,
                        brackets: 1,
                        members: vec![],
                        repeat_model: vec![],
                    });
                    current = scopes.len() - 1;
                }
                "[" if matches!(scopes[current].role, Role::States) => {
                    scopes[current].brackets += 1
                }
                "]" if matches!(scopes[current].role, Role::States) => {
                    let scope = &mut scopes[current];
                    scope.brackets -= 1;
                    if scope.brackets == 0 {
                        scope.close = token.range.start;
                        current = scope.parent;
                        scopes[current].statement = i + 1;
                    }
                }
                "{" => {
                    let head = &tokens[scopes[current].statement..i];
                    let head = if matches!(
                        scopes[current].role,
                        Role::Component { .. } | Role::Element { .. }
                    ) && let Some((text, source_tokens)) = source
                        && let Some(last) = head.last()
                        && let Some(recovered) =
                            after_binding_line(text, source_tokens, head, last.range.start)
                                .filter(|head| matches!(role(head, false), Role::Element { .. }))
                    {
                        recovered
                    } else {
                        head
                    };
                    let role = match scopes[current].role {
                        Role::States
                            if scopes[current].brackets == 1
                                && head
                                    .last()
                                    .is_some_and(|token| matches!(token.text, ":" | "<-")) =>
                        {
                            Role::State
                        }
                        Role::State if matches!(head, [name] if matches!(name.text, "in" | "out" | "in-out")) => {
                            Role::StateTransition
                        }
                        Role::Handler | Role::StatementBlock if control_block(head) => {
                            Role::StatementBlock
                        }
                        _ => role(head, current == 0),
                    };
                    if matches!(role, Role::Handler)
                        && let Some(event) = head.first()
                    {
                        let qualifier = if matches!(event.text, "private" | "public")
                            && head.get(1).is_some_and(|token| token.text == "pure")
                        {
                            head[1].text
                        } else {
                            event.text
                        };
                        handler_names.insert(scopes.len(), qualifier);
                        handled
                            .entry(current)
                            .or_default()
                            .insert(event.text, event.range.start);
                    }
                    let mut members = locals(head, role);
                    if let Role::Element { kind, .. } = role
                        && head.last().is_some_and(|token| token.text == ">")
                    {
                        members.extend(collection_members(kind, head));
                    }
                    let header = (i - head.len())..i;
                    scopes.push(Scope {
                        role,
                        parent: current,
                        header,
                        body: token.range.end,
                        close: end,
                        statement: i + 1,
                        brackets: 0,
                        members,
                        repeat_model: repeat_model(head, role),
                    });
                    current = scopes.len() - 1;
                }
                "}" if current != 0 => {
                    let scope = &mut scopes[current];
                    scope.close = token.range.start;
                    if matches!(scope.role, Role::Import) {
                        imports.extend(
                            tokens[scope.statement..i]
                                .split(|t| t.text == ",")
                                .filter_map(|names| {
                                    names.last().filter(|t| name(t.text)).map(|t| t.text)
                                }),
                        );
                    }
                    let role = scope.role;
                    current = scope.parent;
                    let parent = &mut scopes[current];
                    let control_header =
                        matches!(parent.role, Role::Handler | Role::StatementBlock)
                            && tokens
                                .get(parent.statement)
                                .is_some_and(|token| matches!(token.text, "if" | "else" | "for"));
                    if !matches!(role, Role::ExpressionBlock)
                        && (!matches!(role, Role::RecordValue(_)) || !control_header)
                    {
                        parent.statement = i + 1;
                    }
                }
                ";" => scopes[current].statement = i + 1,
                "action"
                    if (scopes[current].statement == i
                        || source.is_some_and(|(text, source_tokens)| {
                            let head = &tokens[scopes[current].statement..i];
                            let start = token.range.start;
                            matches!(head, [partial] if name(partial.text)
                                && text[partial.range.end..start].contains(['\n', '\r']))
                                || after_binding_line(text, source_tokens, head, start)
                                    .is_some_and(|current| current.is_empty())
                        }))
                        && tokens
                            .get(i + 1)
                            .is_some_and(|op| matches!(op.text, ":" | "<-" | "<->"))
                        && match scopes[current].role {
                            Role::Element { kind, .. } | Role::Component { base: kind, .. } => {
                                supports_linked_action(kind)
                            }
                            _ => false,
                        } =>
                {
                    action_links.insert(current);
                }
                "current-value"
                    if scopes[current].statement == i
                        && tokens
                            .get(i + 1)
                            .is_some_and(|op| matches!(op.text, ":" | "<-" | "<->"))
                        && match scopes[current].role {
                            Role::Element { kind, .. } | Role::Component { base: kind, .. } => {
                                builtins::navigation_group(kind)
                            }
                            _ => false,
                        } =>
                {
                    value_navigation.insert(current);
                }
                "model"
                    if scopes[current].statement == i
                        && matches!(
                            scopes[current].role,
                            Role::Element {
                                kind: "ComboBox" | "Tumbler" | "PathView",
                                ..
                            } | Role::Component {
                                base: "ComboBox" | "Tumbler" | "PathView",
                                ..
                            }
                        )
                        && tokens
                            .get(i + 1)
                            .is_some_and(|next| matches!(next.text, ":" | "<-")) =>
                {
                    let spelling =
                        |offset: usize| tokens.get(i + offset).map_or("", |token| token.text);
                    let hint = match (spelling(2), spelling(3), spelling(4)) {
                        ("[", record, "{") if name(record) => ComboModelHint::RecordLiteral(record),
                        ("[", _, _) => ComboModelHint::Strings,
                        (owner, ".", field) if name(owner) && name(field) => {
                            ComboModelHint::Reference(Some(owner), field)
                        }
                        (field, ";" | "}" | "", _) if name(field) => {
                            ComboModelHint::Reference(None, field)
                        }
                        _ => ComboModelHint::Unresolved,
                    };
                    combo_models.insert(current, hint);
                }
                "property"
                    if matches!(
                        scopes[current].role,
                        Role::Component { .. } | Role::Element { .. }
                    ) =>
                {
                    let declaration = &tokens[i + 1..];
                    if let Some((ty, consumed)) = property_type(declaration)
                        && let Some(member) = declaration.get(consumed).filter(|t| name(t.text))
                    {
                        let visibility = match i.checked_sub(1).map(|i| tokens[i].text) {
                            Some("in") => "in",
                            Some("out") => "out",
                            Some("in-out") => "in-out",
                            _ => "private",
                        };
                        scopes[current].members.push(Member {
                            name: member.text.into(),
                            ty: Some(ty),
                            visibility: visibility.into(),
                            kind: PROPERTY,
                            is_callback: false,
                            is_signal: false,
                            pure: false,
                            range: member.range.clone(),
                            file: None,
                            type_file: None,
                            parameters: vec![],
                            parameter_labels: vec![],
                            return_label: None,
                            callback_alias: None,
                        });
                    }
                }
                "callback" | "function" | "signal"
                    if matches!(
                        scopes[current].role,
                        Role::Component { .. } | Role::Element { .. }
                    ) =>
                {
                    if let Some(member) = tokens.get(i + 1).filter(|t| name(t.text)) {
                        let signature = callback_signature(&tokens[i + 2..]);
                        scopes[current].members.push(Member {
                            name: member.text.into(),
                            ty: None,
                            visibility: if token.text == "function"
                                && (i > 0 && tokens[i - 1].text == "private"
                                    || i > 1
                                        && tokens[i - 2].text == "private"
                                        && tokens[i - 1].text == "pure")
                            {
                                "private".into()
                            } else {
                                "out".into()
                            },
                            kind: FUNCTION,
                            is_callback: token.text == "callback",
                            is_signal: token.text == "signal",
                            pure: i > 0 && tokens[i - 1].text == "pure",
                            range: member.range.clone(),
                            file: None,
                            type_file: None,
                            parameters: signature.parameters,
                            parameter_labels: signature.labels,
                            return_label: signature.result,
                            callback_alias: signature.alias,
                        });
                    }
                }
                _ if matches!(scopes[current].role, Role::Record { .. })
                    && name(token.text)
                    && tokens
                        .get(i + 1)
                        .is_some_and(|t| matches!(t.text, ":" | "<-")) =>
                {
                    if let Some(ty) = read_type(&tokens[i + 2..]) {
                        scopes[current].members.push(Member {
                            name: token.text.into(),
                            ty: Some(ty),
                            visibility: "in-out".into(),
                            kind: FIELD,
                            is_callback: false,
                            is_signal: false,
                            pure: false,
                            range: token.range.clone(),
                            file: None,
                            type_file: None,
                            parameters: vec![],
                            parameter_labels: vec![],
                            return_label: None,
                            callback_alias: None,
                        });
                    }
                }
                _ => {}
            }
        }
        Self {
            scopes,
            imports,
            combo_models,
            value_navigation,
            handler_names,
            non_exclusive,
            action_links,
            writable_styled_content,
            bound,
            handled,
            choice_roles: BTreeMap::new(),
            imported_members: BTreeMap::new(),
            imported_bases: BTreeMap::new(),
            imported_globals: BTreeSet::new(),
            imported_record: None,
        }
    }

    pub(super) fn item_owner(&self, scope: usize, name: &str) -> Option<usize> {
        match name {
            "root" => self.component(scope),
            "self" => self.element(scope),
            id => self.named_element(scope, id),
        }
    }

    // An alias inherits purity even if it omitted the explicit modifier.
    // Only resolve chains when needed, and stop on cycles in unfinished code.
    pub(super) fn callback_is_pure<'b>(&'b self, mut member: &'b Member) -> bool {
        let mut visited = BTreeSet::new();
        while !member.pure {
            let Some(alias) = &member.callback_alias else {
                return false;
            };
            if member.file.is_some() || !visited.insert(member.range.start) {
                return false;
            }
            let scope = self.scope_at(member.range.start);
            let find = |scope, name: &str| {
                self.members(scope, false)
                    .into_iter()
                    .find(|m| m.kind == FUNCTION && m.name == name)
            };
            let target = match alias.split_once('.') {
                Some((owner, name)) => self.item_owner(scope, owner).and_then(|i| find(i, name)),
                None => self.ancestors(scope).find_map(|i| find(i, alias)),
            };
            let Some(next) = target else { return false };
            member = next;
        }
        true
    }

    pub(super) fn effects_allowed(&self, scope: usize) -> bool {
        let Some(handler) = self
            .ancestors(scope)
            .find(|&i| matches!(self.scopes[i].role, Role::Handler))
        else {
            return false;
        };
        let Some(&name) = self.handler_names.get(&handler) else {
            return false;
        };
        if name == "pure" {
            return false;
        }
        let owner = self.scopes[handler].parent;
        if name == "hit-test"
            && matches!(
                self.scopes[owner].role,
                Role::Element {
                    kind: "TouchArea",
                    ..
                } | Role::Component {
                    base: "TouchArea",
                    ..
                }
            )
        {
            return false;
        }
        !self
            .members(owner, false)
            .iter()
            .any(|m| m.is_callback && m.name == name && self.callback_is_pure(m))
    }

    pub(super) fn scope_at(&self, cursor: usize) -> usize {
        let previous = self.scopes.partition_point(|scope| scope.body <= cursor) - 1;
        self.ancestors(previous)
            .find(|&scope| cursor <= self.scopes[scope].close)
            .unwrap_or(0)
    }

    pub(super) fn ancestors(&self, scope: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(scope), |&i| (i != 0).then_some(self.scopes[i].parent))
    }

    pub(super) fn template_inputs(&self, scope: usize) -> Option<Vec<(&'static str, Type)>> {
        self.ancestors(scope).find_map(|ancestor| {
            let Role::Element { kind, .. } = self.scopes[ancestor].role else {
                return None;
            };
            xrack_ir::semantic::visual_template_inputs(kind)
        })
    }
}

fn role<'a>(head: &[&Token<'a>], top_level: bool) -> Role<'a> {
    let exported = head.first().is_some_and(|t| t.text == "export");
    let head = match head {
        [first, rest @ ..] if first.text == "export" => rest,
        _ => head,
    };
    let first = head.first().map_or("", |t| t.text);
    let last = head.last().map_or("", |t| t.text);
    if top_level {
        return match first {
            "import" => Role::Import,
            "struct" | "enum" => Role::Record {
                name: head.get(1).map_or("", |t| t.text),
                exported,
            },
            "component" | "global" => Role::Component {
                name: head.get(1).map_or("", |t| t.text),
                base: if first == "global" { "global" } else { last },
                exported,
            },
            _ => Role::Block,
        };
    }
    if last == "=>"
        || head
            .iter()
            .take_while(|token| matches!(token.text, "private" | "public" | "pure" | "function"))
            .any(|token| token.text == "function")
    {
        return Role::Handler;
    }
    if first == "animate" {
        return Role::Animation;
    }
    if first == "else" && control_block(head) {
        return Role::ViewBlock;
    }
    let target = match first {
        "if" | "for" => head
            .iter()
            .rposition(|t| matches!(t.text, ":" | "<-"))
            .map(|i| &head[i + 1..]),
        _ => Some(head),
    };
    match target {
        Some([id, assign, kind, open, .., close])
            if assign.text == ":=" && name(kind.text) && open.text == "<" && close.text == ">" =>
        {
            Role::Element {
                kind: kind.text,
                id: Some(id.text),
            }
        }
        Some([kind]) if name(kind.text) => Role::Element {
            kind: kind.text,
            id: None,
        },
        Some([id, assign, kind]) if assign.text == ":=" && name(kind.text) => Role::Element {
            kind: kind.text,
            id: Some(id.text),
        },
        _ if control_block(head) => Role::ViewBlock,
        _ if head.iter().any(|token| token.text == "if") => Role::ExpressionBlock,
        _ if name(last) => Role::RecordValue(last),
        _ => Role::Block,
    }
}

fn locals(head: &[&Token<'_>], role: Role<'_>) -> Vec<Member> {
    let repeat = matches!(
        role,
        Role::Element { .. } | Role::StatementBlock | Role::ViewBlock
    ) && head.first().is_some_and(|t| t.text == "for");
    let names: &[&Token<'_>] = match role {
        Role::Handler => head
            .iter()
            .position(|t| t.text == "(")
            .map_or(&[], |start| &head[start + 1..]),
        _ if repeat => head
            .iter()
            .position(|t| t.text == "in")
            .map_or(&[], |end| &head[1..end]),
        _ => &[],
    };
    let key_handler = matches!(role, Role::Handler)
        && head.first().is_some_and(|token| {
            matches!(
                token.text,
                "capture-key-pressed" | "capture-key-released" | "key-pressed" | "key-released"
            )
        });
    let wheel_handler = matches!(role, Role::Handler)
        && head
            .first()
            .is_some_and(|token| matches!(token.text, "wheel" | "scroll-event"));
    let pointer_handler = matches!(role, Role::Handler)
        && head
            .first()
            .is_some_and(|token| token.text == "pointer-event");
    let head = match head {
        [prefix, rest @ ..] if matches!(prefix.text, "private" | "public") => rest,
        _ => head,
    };
    let signature = matches!(head, [first, ..] if matches!(first.text, "callback" | "function"))
        || matches!(head, [pure, declaration, ..]
            if pure.text == "pure" && matches!(declaration.text, "callback" | "function"));
    let declarations: Vec<_> = if signature {
        let end = names
            .iter()
            .position(|token| token.text == ")")
            .unwrap_or(names.len());
        names[..end]
            .split(|token| token.text == ",")
            .filter_map(|parameter| {
                let [name, colon, ty @ ..] = parameter else {
                    return None;
                };
                (matches!(colon.text, ":" | "<-")).then(|| (*name, read_type(ty)))
            })
            .collect()
    } else {
        names
            .iter()
            .filter(|token| name(token.text))
            .map(|token| (*token, None))
            .collect()
    };
    declarations
        .into_iter()
        .enumerate()
        .map(|(i, (t, parameter_ty))| Member {
            name: t.text.into(),
            ty: if repeat && i == 1 {
                Some(Type::Int)
            } else if parameter_ty.is_some() {
                parameter_ty
            } else {
                wheel_handler
                    .then_some(Type::WheelEvent)
                    .or_else(|| pointer_handler.then_some(Type::PointerEvent))
                    .or_else(|| key_handler.then_some(Type::KeyEvent))
            },
            visibility: "private".into(),
            kind: VARIABLE,
            is_callback: false,
            is_signal: false,
            pure: false,
            range: t.range.clone(),
            file: None,
            type_file: None,
            parameters: vec![],
            parameter_labels: vec![],
            return_label: None,
            callback_alias: None,
        })
        .collect()
}

fn control_block(head: &[&Token<'_>]) -> bool {
    if !head
        .first()
        .is_some_and(|token| matches!(token.text, "if" | "else" | "for"))
    {
        return false;
    }
    let depth = head.iter().fold(0, |depth, token| match token.text {
        "[" | "(" => depth + 1,
        "]" | ")" => depth - 1,
        _ => depth,
    });
    depth == 0
}

fn repeat_model<'a>(head: &[&Token<'a>], role: Role<'_>) -> Vec<&'a str> {
    if head.first().is_none_or(|token| token.text != "for") {
        return vec![];
    }
    let start = head.iter().position(|t| t.text == "in");
    let end = if matches!(role, Role::StatementBlock | Role::ViewBlock) {
        Some(head.len())
    } else {
        head.iter().rposition(|t| matches!(t.text, ":" | "<-"))
    };
    start
        .zip(end)
        .filter(|(start, end)| start < end)
        .map_or_else(Vec::new, |(start, end)| {
            head[start + 1..end]
                .iter()
                .map(|token| token.text)
                .collect()
        })
}

fn callback_signature(tokens: &[&Token<'_>]) -> CallbackSignature {
    let mut signature = CallbackSignature::default();
    let [open, tail @ ..] = tokens else {
        return signature;
    };
    if open.text == "<->" {
        let target = tail
            .iter()
            .take_while(|token| token.text != ";")
            .take_while(|token| name(token.text) || token.text == ".")
            .map(|token| token.text)
            .collect::<String>();
        signature.alias = (!target.is_empty()).then_some(target);
        return signature;
    }
    if open.text != "(" {
        return signature;
    }
    let end = tail
        .iter()
        .position(|token| matches!(token.text, ")" | ";" | "{" | "}"))
        .unwrap_or(tail.len());
    for parameter in split_types(&tail[..end]) {
        let (name, ty) = match parameter {
            [name, colon, ty @ ..] if matches!(colon.text, ":" | "<-") => (Some(name.text), ty),
            _ => (None, parameter),
        };
        if let Some(kind) = read_type(ty) {
            let label = type_spelling(ty);
            signature
                .labels
                .push(name.map_or_else(|| label.clone(), |name| format!("{name}: {label}")));
            signature.parameters.push(kind);
        }
    }
    if let [close, arrow, ty @ ..] = &tail[end..]
        && close.text == ")"
        && arrow.text == "->"
        && read_type(ty).is_some()
    {
        signature.result = Some(type_spelling(ty));
    }
    signature
}

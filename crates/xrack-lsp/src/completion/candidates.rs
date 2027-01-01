//! Create and rank completion items and their edits.

use super::*;

impl<'a> Items<'a> {
    pub(super) fn add(&mut self, label: &str, kind: u32, detail: &str) {
        self.add_ranked(label, kind, detail, 1);
    }

    pub(super) fn add_ranked(&mut self, label: &str, kind: u32, detail: &str, rank: u8) {
        self.insert(label, kind, detail, rank, false);
    }

    pub(super) fn insert(&mut self, label: &str, kind: u32, detail: &str, rank: u8, handler: bool) {
        // Events and ordinary members have different insertion syntax even
        // when they share the same spelling.
        let seen = if handler {
            &mut self.seen_handlers
        } else {
            &mut self.seen
        };
        let direct = prefix_matches(label, self.prefix, matches!(kind, CLASS | STRUCT | ENUM));
        let matches = direct || abbreviated_match(label, self.prefix, kind);
        if matches && seen.insert(label.into()) {
            let mut item = json!({
                "label": label, "kind": kind, "detail": detail,
                "textEdit": { "range": self.range, "newText": label },
            });
            if !direct {
                item["filterText"] = json!(self.prefix);
                item["sortText"] = json!(format!("3:{label}"));
            } else if self.expected_value.is_some() {
                item["sortText"] = json!(format!("{rank}:{label}"));
            } else if self.member_body {
                let group = u8::from(!matches!(kind, PROPERTY | FUNCTION));
                item["sortText"] = json!(format!("{group}:{label}"));
            }
            if kind == PROPERTY && self.property_snippet {
                item["insertTextFormat"] = json!(2);
                item["textEdit"]["newText"] = json!(format!("{label}: $0;"));
            }
            self.values.push(item);
        }
    }

    pub(super) fn value(&mut self, label: &str, kind: u32, detail: &str, ty: Option<&Type>) {
        let rank = self.value_rank(ty);
        if rank == 2
            && self.prefix.is_empty()
            && self.expected_value.as_ref().is_some_and(|expected| {
                *expected == Type::Bool || !expected.enum_variants().is_empty()
            })
        {
            return;
        }
        self.add_ranked(label, kind, detail, rank);
    }

    pub(super) fn value_rank(&self, ty: Option<&Type>) -> u8 {
        match (self.expected_value.as_ref(), ty) {
            (Some(expected), Some(actual)) if actual == expected => 0,
            (Some(Type::Float), Some(Type::Int | Type::Percent))
            | (Some(Type::Brush), Some(Type::Color)) => 1,
            (Some(_), Some(_)) => 2,
            _ => 1,
        }
    }

    pub(super) fn snippet(
        &mut self,
        trigger: &str,
        label: &str,
        replacement: &str,
        edits: Option<Value>,
    ) {
        let mut item = json!({
            "label": label, "kind": SNIPPET, "detail": "XRack snippet",
            "filterText": trigger, "sortText": format!("2:{trigger}"),
            "insertTextFormat": 2,
            "textEdit": { "range": self.range, "newText": replacement },
        });
        if let Some(edits) = edits {
            item["additionalTextEdits"] = edits;
        }
        self.values.push(item);
    }

    pub(super) fn handler(
        &mut self,
        label: &str,
        detail: &str,
        parameters: Option<&[Type]>,
        parameter_labels: &[String],
        result: Option<&Type>,
    ) {
        let count = self.values.len();
        self.insert(label, FUNCTION, detail, 1, true);
        if self.handler_snippet
            && let Some(parameters) = parameters
            && let Some(item) = self.values.get_mut(count)
        {
            let arguments = if parameters.is_empty() {
                String::new()
            } else {
                let arguments = parameters
                    .iter()
                    .enumerate()
                    .map(|(i, ty)| {
                        let name = parameter_labels
                            .get(i)
                            .and_then(|label| {
                                label.split_once(": ").map(|(name, _)| name.to_owned())
                            })
                            .unwrap_or_else(|| match ty {
                                Type::KeyEvent | Type::WheelEvent | Type::PointerEvent => {
                                    "event".into()
                                }
                                Type::Int if label == "tab-reselected" => "index".into(),
                                _ if parameters.len() == 1 => "value".into(),
                                _ => format!("arg{}", i + 1),
                            });
                        format!("${{{}:{name}}}", i + 1)
                    })
                    .collect::<Vec<_>>();
                format!("({})", arguments.join(", "))
            };
            let default = match result {
                Some(Type::Bool) if matches!(label, "close-requested" | "leave-requested") => {
                    Some("true")
                }
                Some(Type::Bool) => Some("false"),
                Some(Type::EventResult) => Some("reject"),
                Some(Type::String) => Some("\"\""),
                Some(Type::Int) => Some("0"),
                Some(Type::Float) => Some("0.0"),
                Some(Type::Length) => Some("0px"),
                _ => None,
            };
            let body = default.map_or_else(
                || "$0".to_owned(),
                |value| format!("${{{}:{value}}}$0", parameters.len() + 1),
            );
            item["insertTextFormat"] = json!(2);
            item["textEdit"]["newText"] = json!(format!("{label}{arguments} => {{\n\t{body}\n}}"));
            if let Some(edit) = &self.handler_id_edit {
                item["additionalTextEdits"] = json!([edit]);
            }
        }
    }

    pub(super) fn callback_handler(&mut self, member: &Member) {
        if member.callback_alias.is_some() {
            self.member(member);
            return;
        }
        let result = member.return_label.as_deref().map(Type::from_source);
        self.handler(
            &member.name,
            &member.signature(&member.name),
            Some(&member.parameters),
            &member.parameter_labels,
            result.as_ref(),
        );
    }

    pub(super) fn member(&mut self, member: &Member) {
        if member.is_signal {
            return;
        }
        if member.kind == FUNCTION && member.callback_alias.is_none() {
            self.add(&member.name, FUNCTION, &member.signature(&member.name));
            return;
        }
        let detail = member.ty.as_ref().map_or_else(
            || {
                if member.kind == FUNCTION {
                    "callback".into()
                } else {
                    "local binding".into()
                }
            },
            completion_type_name,
        );
        self.value(&member.name, member.kind, &detail, member.ty.as_ref());
    }

    pub(super) fn words(&mut self, words: &'a str, kind: u32, detail: &str) {
        for word in words.split_ascii_whitespace() {
            self.add(word, kind, detail);
        }
    }

    pub(super) fn special_forms(&mut self) {
        for function in catalog::FUNCTIONS {
            if function.name.starts_with(self.prefix) {
                self.add(function.name, FUNCTION, &function.signature());
            }
        }
    }

    pub(super) fn elements(&mut self, index: &Index<'a>, allowed: impl Fn(&str) -> bool) {
        self.builtin_elements(allowed);
        self.components(index);
    }

    pub(super) fn builtin_elements(&mut self, allowed: impl Fn(&str) -> bool) {
        let prefix = self.prefix;
        for kind in builtins::ItemKind::language_items()
            .map(builtins::ItemKind::name)
            .filter(|kind| {
                (prefix_matches(kind, prefix, true) || abbreviated_match(kind, prefix, CLASS))
                    && !matches!(*kind, "SoundEffect" | "SplitHandle")
                    && xrack_ir::semantic::control_part_parents(kind).is_empty()
                    && builtins::spatial_physics_parents(kind).is_empty()
                    && !builtins::ItemKind::from_name(kind)
                        .is_some_and(builtins::ItemKind::is_particle_system_member)
                    && allowed(kind)
            })
        {
            self.add(kind, CLASS, "built-in element");
        }
    }

    pub(super) fn spatial_child_items(&mut self, parent: &str) {
        for kind in builtins::ItemKind::language_items().map(builtins::ItemKind::name) {
            if builtins::spatial_physics_parents(kind).contains(&parent) {
                self.add(kind, CLASS, "declarative physics item");
            } else if parent == "ParticleSystem3D"
                && builtins::ItemKind::from_name(kind)
                    .is_some_and(builtins::ItemKind::is_particle_system_member)
            {
                self.add(kind, CLASS, "particle system member");
            }
        }
    }

    pub(super) fn components(&mut self, index: &Index<'a>) {
        self.import_kind = Some(CLASS);
        for scope in &index.scopes {
            if let Role::Component { name, base, .. } = scope.role
                && base != "global"
            {
                self.add(name, CLASS, "component");
            }
        }
        for &name in &index.imports {
            self.add(name, CLASS, "import");
        }
    }

    pub(super) fn types(&mut self, index: &Index<'a>) {
        self.import_kind = Some(STRUCT);
        for (name, signature) in [("Option", "Option<T>"), ("Result", "Result<T, E>")] {
            self.add(name, CLASS, signature);
        }
        for &name in Type::SOURCE_NAMES {
            self.add(name, CLASS, "XRack type");
        }
        let dynamic = index.scopes.iter().any(|scope| {
            matches!(
                scope.role,
                Role::Element {
                    kind: "DynamicContainer",
                    ..
                } | Role::Component {
                    base: "DynamicContainer",
                    ..
                }
            )
        });
        let has_handles = dynamic
            || index.scopes.iter().any(|scope| {
                matches!(
                    scope.role,
                    Role::Element {
                        kind: "Repeater3D",
                        ..
                    }
                )
            });
        if dynamic {
            self.add(
                "ExternalComponentHandle",
                STRUCT,
                "external component handle",
            );
        }
        for scope in &index.scopes {
            if has_handles
                && let Role::Component { name, base, .. } = scope.role
                && base != "global"
            {
                self.add(&format!("{name}Handle"), STRUCT, "component handle");
            }
            if let Role::Record { name, .. } = scope.role {
                self.add(name, STRUCT, "record");
            }
        }
        for &name in &index.imports {
            self.add(name, CLASS, "import");
        }
    }
}

fn prefix_matches(label: &str, prefix: &str, ignore_case: bool) -> bool {
    label
        .get(..prefix.len())
        .is_some_and(|start| start == prefix || ignore_case && start.eq_ignore_ascii_case(prefix))
}

fn abbreviated_match(label: &str, prefix: &str, kind: u32) -> bool {
    match kind {
        CLASS if prefix.len() >= 2 && prefix.bytes().all(|b| b.is_ascii_uppercase()) => label
            .bytes()
            .filter(u8::is_ascii_uppercase)
            .eq(prefix.bytes()),
        PROPERTY | FIELD if prefix.contains('-') => {
            label
                .split('-')
                .zip(prefix.split('-'))
                .all(|(word, part)| !part.is_empty() && word.starts_with(part))
                && label.split('-').count() >= prefix.split('-').count()
        }
        _ => false,
    }
}

pub(super) fn handler_id_edit(
    index: &Index<'_>,
    scope: usize,
    code: &[&Token<'_>],
    source: &Source<'_>,
) -> Option<Value> {
    let current = &index.scopes[scope];
    let Role::Element { kind, id: None } = current.role else {
        return None;
    };
    if !is_builtin(kind) || matches!(kind, "MenuItem" | "Shortcut") {
        return None;
    }
    let component = index.component(scope)?;
    let type_token = code.get(current.header.end.checked_sub(1)?)?;
    let mut occupied: BTreeSet<_> = index
        .members(component, false)
        .iter()
        .map(|member| xrack_ir::semantic::rust_name(&member.name))
        .collect();
    for (scope, entry) in index.scopes.iter().enumerate() {
        if let Role::Element { id: Some(id), .. } = entry.role
            && index.component(scope) == Some(component)
        {
            occupied.insert(xrack_ir::semantic::rust_name(id));
        }
    }
    let stem = kind.to_ascii_lowercase();
    let id = if occupied.contains(&stem) {
        (2..)
            .map(|suffix| format!("{stem}{suffix}"))
            .find(|id| !occupied.contains(id))?
    } else {
        stem
    };
    let offset = type_token.range.start;
    Some(json!({ "range": source.range(offset, offset), "newText": format!("{id} := ") }))
}

pub(super) fn full_width_assignment<'a, 't>(head: &[&'t Token<'a>]) -> Option<&'t Token<'a>> {
    match head {
        [id, colon, equals]
            if name(id.text)
                && colon.text == "："
                && equals.text == "="
                && colon.range.end == equals.range.start =>
        {
            Some(colon)
        }
        _ => None,
    }
}

pub(super) fn member_head<'a, 't>(
    text: &str,
    tokens: &[Token<'a>],
    head: &'t [&'t Token<'a>],
    start: usize,
    role: Role<'a>,
) -> &'t [&'t Token<'a>] {
    if !matches!(role, Role::Component { .. } | Role::Element { .. }) {
        return head;
    }
    after_binding_line(text, tokens, head, start)
        .filter(|current| {
            current.is_empty()
                || matches!(current, [id, assign] if name(id.text) && assign.text == ":=")
                || full_width_assignment(current).is_some()
        })
        .unwrap_or(head)
}

pub(super) fn after_binding_line<'a, 't>(
    text: &str,
    tokens: &[Token<'a>],
    head: &'t [&'t Token<'a>],
    start: usize,
) -> Option<&'t [&'t Token<'a>]> {
    let line = text[..start].rfind(['\n', '\r']).map_or(0, |end| end + 1);
    let (previous, current) = head.split_at(head.partition_point(|token| token.range.end <= line));
    let binding = previous
        .iter()
        .position(|token| matches!(token.text, ":" | "<-" | "<->" | "="))?;
    if previous[binding + 1..]
        .first()
        .is_some_and(|token| matches!(token.text, "if" | "match"))
    {
        return None;
    }
    // A complete binding on the preceding line may be missing its semicolon.
    // Keep the original expression context for continuations and open calls.
    let last = tokens[..tokens.partition_point(|token| token.range.end <= line)]
        .iter()
        .rfind(|token| token.code() || token.quoted());
    if last.is_none_or(|token| {
        token.range.start < previous[binding].range.end
            || !(token.quoted()
                || name(token.text)
                || token
                    .text
                    .starts_with(|c: char| c.is_ascii_digit() || c == '#')
                || matches!(token.text, ")" | "]"))
    }) {
        return None;
    }
    let mut open = Vec::new();
    for token in &previous[binding + 1..] {
        match token.text {
            "(" => open.push(")"),
            "[" => open.push("]"),
            "?" => open.push(":"),
            ")" | "]" | ":" => {
                if open.pop() != Some(token.text) {
                    return None;
                }
            }
            _ => {}
        }
    }
    open.is_empty().then_some(current)
}

pub(super) fn import_names(index: &Index<'_>) -> BTreeSet<String> {
    index
        .imports
        .iter()
        .copied()
        .chain(index.scopes.iter().filter_map(|scope| match scope.role {
            Role::Component { name, .. } | Role::Record { name, .. } => Some(name),
            _ => None,
        }))
        .map(xrack_ir::semantic::rust_name)
        .collect()
}

pub(super) fn import_edit(
    source: &Source<'_>,
    text: &str,
    tokens: &[Token<'_>],
    name: &str,
    path: &str,
) -> Value {
    let first = tokens
        .iter()
        .find(|token| token.code())
        .map_or(0, |token| token.range.start);
    let insertion = text[..first].rfind('\n').map_or_else(
        || usize::from(text.starts_with('\u{feff}')) * '\u{feff}'.len_utf8(),
        |offset| offset + 1,
    );
    let line_break = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let path = Value::String(path.into()).to_string();
    json!({"range": source.range(insertion, insertion), "newText": format!("import {{ {name} }} from {path};{line_break}")})
}

pub(crate) fn import_fixes(
    uri: &str,
    text: &str,
    version: i64,
    diagnostics: &[Value],
    params: &Value,
    mut exports: impl FnMut(&str, u32) -> Vec<(String, String)>,
) -> Vec<Value> {
    if params["context"]["only"]
        .as_array()
        .is_some_and(|kinds| !kinds.iter().any(|kind| kind == "quickfix"))
    {
        return vec![];
    }
    let Some(requested) = params["context"]["diagnostics"].as_array() else {
        return vec![];
    };
    let source = Source::new(text);
    let tokens = editor_tokens::scan(text);
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let occupied = import_names(&Index::new(&code, text.len()));
    let mut fixes = Vec::new();
    let mut seen = BTreeSet::new();
    for diagnostic in diagnostics {
        let Some(name) = diagnostic["data"]["missingComponent"].as_str() else {
            continue;
        };
        if occupied.contains(&xrack_ir::semantic::rust_name(name))
            || !requested.iter().any(|item| {
                item["range"] == diagnostic["range"]
                    && item["message"] == diagnostic["message"]
                    && item["code"] == diagnostic["code"]
                    && item["source"] == "xrack"
            })
        {
            continue;
        }
        for (candidate, path) in exports(name, CLASS) {
            if candidate != name || !seen.insert((candidate, path.clone())) {
                continue;
            }
            let edit = import_edit(&source, text, &tokens, name, &path);
            fixes.push(json!({
                "title": format!("Import {name} from {path}"),
                "kind": "quickfix", "diagnostics": [diagnostic],
                "edit": { "documentChanges": [{ "textDocument": {"uri": uri, "version": version}, "edits": [edit] }] },
            }));
        }
    }
    fixes
}

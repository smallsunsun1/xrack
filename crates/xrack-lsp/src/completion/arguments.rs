//! Complete child positions, shortcuts, asset options, and loader arguments.

use super::*;

pub(super) fn suggest_position_child_argument<'a>(
    index: &Index<'a>,
    scope: usize,
    prior: &[&Token<'a>],
    items: &mut Items<'a>,
) -> bool {
    let Some((callee, argument)) = symbols::active_calls(prior.iter().copied()).next() else {
        return false;
    };
    if callee < 2
        || prior[callee - 1].text != "."
        || prior[callee].text != catalog::POSITION_CHILD_METHOD.name
    {
        return false;
    }
    let receiver = match prior[callee - 2].text {
        "root" => index.component(scope),
        "self" => index.element(scope),
        name => index.named_element(scope, name),
    };
    let Some(receiver) = receiver else {
        return false;
    };
    let kind = match index.scopes[receiver].role {
        Role::Element { kind, .. } | Role::Component { base: kind, .. } => kind,
        _ => return false,
    };
    if !content_viewport(kind)
        || index.members(receiver, false).iter().any(|member| {
            member.name == catalog::POSITION_CHILD_METHOD.name && member.kind == FUNCTION
        })
    {
        return false;
    }
    if argument != 0 {
        items.add("ScrollAlignment", ENUM, "expected enum");
        return false;
    }
    for (candidate, data) in index.scopes.iter().enumerate() {
        let Role::Element { id: Some(id), .. } = data.role else {
            continue;
        };
        if candidate == receiver
            || !index
                .ancestors(candidate)
                .any(|ancestor| ancestor == receiver)
        {
            continue;
        }
        let drawable = index
            .ancestors(candidate)
            .take_while(|&ancestor| ancestor != receiver)
            .all(|ancestor| {
                let entry = &index.scopes[ancestor];
                entry.repeat_model.is_empty()
                    && match entry.role {
                        Role::Element { kind, .. } => {
                            xrack_ir::semantic::visual_state_target(kind)
                                && xrack_ir::semantic::control_part_parents(kind).is_empty()
                                && !matches!(
                                    kind,
                                    "Tooltip"
                                        | "Menu"
                                        | "PopupWindow"
                                        | "Dialog"
                                        | "Drawer"
                                        | "Shortcut"
                                )
                        }
                        _ => true,
                    }
            });
        if drawable {
            items.add(id, VARIABLE, "viewport descendant");
        }
    }
    true
}

pub(super) fn shortcut_values(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    code: &[&Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    let literal = tokens.iter().find(|token| token.blocks_completion(cursor));
    if literal.is_some_and(|token| !token.text.starts_with('"')) {
        return None;
    }
    let start = literal.map_or(cursor, |token| token.range.start);
    let before = &code[..code.partition_point(|token| token.range.end <= start)];
    let statement = before
        .iter()
        .rposition(|token| matches!(token.text, "{" | "}" | ";"))
        .map_or(before, |position| &before[position + 1..]);
    let name = match statement {
        [binding, separator]
            if matches!(separator.text, ":" | "<-")
                && matches!(binding.text, "shortcut" | "sequence") =>
        {
            binding.text
        }
        [binding, separator, list, rest @ ..]
            if binding.text == "sequences"
                && matches!(separator.text, ":" | "<-")
                && list.text == "["
                && rest.iter().all(|token| token.text == ",") =>
        {
            binding.text
        }
        _ => return None,
    };
    let index = Index::new(code, text.len());
    let owner = match index.scopes[index.scope_at(start)].role {
        Role::Element { kind, .. } | Role::Component { base: kind, .. } => kind,
        _ => return None,
    };
    if !matches!(
        (owner, name),
        ("Shortcut", "sequence" | "sequences") | ("MenuItem" | "Action", "shortcut")
    ) {
        return None;
    }
    let (edit_start, edit_end) = literal.map_or((cursor, cursor), |token| {
        (
            token.range.start + 1,
            token.range.end - usize::from(token.quoted()),
        )
    });
    let prefix = &text[edit_start..cursor];
    let range = source.range(edit_start, edit_end);
    Some(
        [
            ("Primary+[", "Modified left bracket"),
            ("Primary+]", "Modified right bracket"),
            ("Ctrl+Tab", "Switch tab with a modified Tab key"),
            (
                "Ctrl+Shift+Tab",
                "Switch tab backward with a modified Tab key",
            ),
            ("MouseBack", "Mouse back button"),
            ("MouseForward", "Mouse forward button"),
        ]
        .into_iter()
        .filter(|(value, _)| value.starts_with(prefix))
        .map(|(value, detail)| {
            let new_text = if literal.is_some() {
                value.to_owned()
            } else {
                format!("\"{value}\"")
            };
            json!({"label": value, "kind": ENUM_MEMBER, "detail": detail,
            "textEdit": {"range": range, "newText": new_text}})
        })
        .collect(),
    )
}

pub(super) fn asset_options(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    for (index, window) in tokens.windows(4).enumerate().rev() {
        let [url, open, path, delimiter] = window else {
            continue;
        };
        let options = match url.text {
            "@mesh-url" => builtins::MESH_URL_OPTIONS,
            "@texture-url" => builtins::TEXTURE_URL_OPTIONS,
            _ => continue,
        };
        if open.text != "("
            || !path.quoted()
            || delimiter.text != ","
            || delimiter.range.end > cursor
        {
            continue;
        }
        let before = &tokens[index + 4..tokens.partition_point(|token| token.range.start < cursor)];
        let mut used = BTreeSet::new();
        let mut start = delimiter.range.end;
        let mut completed = true;
        let mut pairs = before.chunks_exact(2);
        for pair in &mut pairs {
            if !name(pair[0].text) || pair[1].text != "," {
                completed = false;
                break;
            }
            used.insert(pair[0].text);
            start = pair[1].range.end;
        }
        if !completed
            || pairs
                .remainder()
                .first()
                .is_some_and(|token| !name(token.text))
        {
            continue;
        }
        let prefix = text.get(start..cursor)?.trim_start();
        let start = cursor - prefix.len();
        let end = tokens
            .iter()
            .find(|token| token.range.start == start && name(token.text))
            .map_or(cursor, |token| token.range.end);
        return Some(
            options
                .iter()
                .filter(|(option, _)| option.starts_with(prefix) && !used.contains(option))
                .map(|(option, description)| {
                    json!({
                        "label": option, "kind": KEYWORD, "detail": description,
                        "textEdit": { "range": source.range(start, end), "newText": option }
                    })
                })
                .collect(),
        );
    }
    None
}

pub(super) fn loader_item_types(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    let end = tokens.partition_point(|token| token.range.start < cursor);
    let [receiver, dot, method, open, literal] = tokens.get(end.checked_sub(5)?..end)? else {
        return None;
    };
    if dot.text != "."
        || method.text != "item"
        || open.text != "("
        || !literal.text.starts_with('"')
        || !literal.blocks_completion(cursor)
    {
        return None;
    }
    let code: Vec<_> = tokens.iter().filter(|token| token.code()).collect();
    let index = Index::new(&code, text.len());
    let scope = index.scope_at(cursor);
    let owner = match receiver.text {
        "self" => index.element(scope),
        id => index.named_element(scope, id),
    }?;
    if !matches!(
        index.scopes[owner].role,
        Role::Element {
            kind: "Loader3D",
            ..
        }
    ) {
        return None;
    }
    let prefix = &text[literal.range.start + 1..cursor];
    let range = source.range(
        literal.range.start + 1,
        literal.range.end - usize::from(literal.quoted()),
    );
    let types: BTreeSet<_> = index
        .scopes
        .iter()
        .filter_map(|scope| {
            if scope.parent == owner
                && let Role::Element { kind, .. } = scope.role
                && kind.starts_with(prefix)
                && !is_builtin(kind)
            {
                Some(kind)
            } else {
                None
            }
        })
        .collect();
    Some(types.into_iter().map(|kind| json!({
        "label": kind, "kind": CLASS, "detail": format!("{kind}Handle"),
        "textEdit": {"range": range, "newText": if literal.quoted() { kind.to_owned() } else { format!("{kind}\"") }}
    })).collect())
}

//! Literal state and event names belong to one GameStateMachine or GameAnimationGraph.
//! Dynamic models and computed strings are left to ordinary expression completion.
use super::{Index, Role, Source, Token, VARIABLE, Value, imports, json, symbols};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn may_apply(text: &str) -> bool {
    text.contains("state_machine.xr") || text.contains("animation_graph.xr")
}

struct Choices<'a> {
    literal: &'a Token<'a>,
    declarations: Vec<&'a Token<'a>>,
    detail: &'static str,
}

fn aliases<'a>(tokens: &[&Token<'a>]) -> BTreeMap<&'a str, &'a str> {
    let mut names = BTreeMap::new();
    for clause in imports::named_imports(tokens) {
        if !matches!(
            clause.source.text.trim_matches('"').rsplit('/').next(),
            Some("state_machine.xr" | "animation_graph.xr")
        ) {
            continue;
        }
        for item in clause.names.split(|token| token.text == ",") {
            match item {
                [name] => {
                    names.insert(name.text, name.text);
                }
                [name, keyword, alias] if keyword.text == "as" => {
                    names.insert(alias.text, name.text);
                }
                _ => {}
            }
        }
    }
    names
}

fn field<'a>(body: &[&'a Token<'a>], name: &str) -> Option<&'a Token<'a>> {
    body.windows(3).enumerate().find_map(|(i, parts)| {
        (parts[0].text == name
            && parts[1].text == ":"
            && parts[2].quoted()
            && body.get(i + 3).is_none_or(|next| next.text == ","))
        .then_some(parts[2])
    })
}

fn choices<'a>(tokens: &'a [Token<'a>], index: &Index<'_>, cursor: usize) -> Option<Choices<'a>> {
    let items: Vec<_> = tokens
        .iter()
        .filter(|t| t.code() || t.text.starts_with('"'))
        .collect();
    let pos = items
        .iter()
        .position(|t| t.blocks_completion(cursor) && t.text.starts_with('"'))?;
    let literal = items[pos];
    let before = &items[..pos];
    let after = items.get(pos + 1).map(|t| t.text);
    let aliases = aliases(&items);
    let kind = |scope: usize| match index.scopes[scope].role {
        Role::RecordValue(name) | Role::Element { kind: name, .. } => aliases.get(name).copied(),
        _ => None,
    };
    let body = |scope: usize| {
        let node = &index.scopes[scope];
        let start = items.partition_point(|t| t.range.start < node.body);
        let end = items.partition_point(|t| t.range.start < node.close);
        &items[start..end]
    };
    let scope = index.scope_at(cursor);
    let (owner, usage) = match before {
        [.., field, colon] if colon.text == ":" && matches!(after, None | Some("," | "}")) => {
            match (kind(scope)?, field.text) {
                ("GameState", "parent" | "initial")
                | ("GameTransition" | "AnimationTransition", "from" | "to") => {
                    (index.scopes[scope].parent, field.text)
                }
                _ => return None,
            }
        }
        [.., delimiter]
            if matches!(delimiter.text, "(" | ",") && matches!(after, None | Some(")")) =>
        {
            let (callee, argument) = symbols::active_calls(before.iter().copied()).next()?;
            let [.., receiver, dot, method] = &before[..=callee] else {
                return None;
            };
            if dot.text != "." {
                return None;
            }
            let owner = match receiver.text {
                "self" => index.element(scope)?,
                name => index.named_element(scope, name)?,
            };
            let usage = match (kind(owner)?, method.text, argument) {
                ("GameStateMachine", "start" | "ticks-in" | "active", 0)
                | ("GameAnimationGraph", "start" | "named", 0) => "state",
                ("GameStateMachine", "send", 0)
                | ("GameStateMachine", "send-if", 1)
                | ("GameAnimationGraph", "signal", 0) => "event",
                _ => return None,
            };
            (owner, usage)
        }
        _ => return None,
    };
    let (state, transition, trigger, variant) = match kind(owner)? {
        "GameStateMachine" => ("GameState", "GameTransition", "StateTrigger", "Event"),
        "GameAnimationGraph" => (
            "AnimationState",
            "AnimationTransition",
            "AnimationTransitionOn",
            "Signal",
        ),
        _ => return None,
    };
    let direct_parent = if usage == "initial" {
        field(body(scope), "id")
    } else {
        None
    };
    let mut declarations = Vec::new();
    for (id, node) in index
        .scopes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.parent == owner)
    {
        if usage == "event" {
            if kind(id) != Some(transition) {
                continue;
            }
            for part in body(id).windows(8) {
                if part[0].text == "on"
                    && part[1].text == ":"
                    && aliases.get(part[2].text) == Some(&trigger)
                    && part[3].text == "::"
                    && part[4].text == variant
                    && part[5].text == "("
                    && part[6].quoted()
                    && part[7].text == ")"
                {
                    declarations.push(part[6]);
                }
            }
        } else if kind(id) == Some(state) {
            if usage == "parent" && node.body >= index.scopes[scope].body {
                continue;
            }
            if usage == "initial"
                && (id == scope
                    || direct_parent.is_some_and(|parent| {
                        field(body(id), "parent").is_none_or(|p| p.text != parent.text)
                    }))
            {
                continue;
            }
            if let Some(name) = field(body(id), "id") {
                declarations.push(name);
            }
        }
    }
    Some(Choices {
        literal,
        declarations,
        detail: match (state, usage) {
            ("AnimationState", "event") => "Animation signal",
            ("AnimationState", _) => "Animation state",
            (_, "event") => "State machine event",
            _ => "Game state",
        },
    })
}

pub(super) fn complete(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    code: &[&Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    if !may_apply(text) || !tokens.iter().any(|t| t.blocks_completion(cursor)) {
        return None;
    }
    let values = choices(tokens, &Index::new(code, text.len()), cursor)?;
    let literal = values.literal;
    let start = literal.range.start + 1;
    let range = source.range(start, literal.range.end - usize::from(literal.quoted()));
    let prefix = &text[start..cursor];
    let mut seen = BTreeSet::new();
    Some(
        values
            .declarations
            .into_iter()
            .filter_map(|t| {
                let key = &t.text[1..t.text.len() - 1];
                if key.is_empty() || !key.starts_with(prefix) || !seen.insert(key) {
                    return None;
                }
                let replacement = if literal.quoted() {
                    key.to_owned()
                } else {
                    format!("{key}\"")
                };
                Some(json!({
                    "label": key, "kind": VARIABLE, "detail": values.detail,
                    "textEdit": { "range": range, "newText": replacement },
                }))
            })
            .collect(),
    )
}

pub(super) fn definition(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    index: &Index<'_>,
    cursor: usize,
    uri: &str,
) -> Option<Value> {
    let values = choices(tokens, index, cursor)?;
    let mut sites: Vec<_> = values
        .declarations
        .into_iter()
        .filter(|t| t.text == values.literal.text && t.text != "\"\"")
        .map(|t| json!({ "uri": uri, "range": source.range(t.range.start + 1, t.range.end - 1) }))
        .collect();
    match sites.len() {
        0 => None,
        1 => sites.pop(),
        _ => Some(Value::Array(sites)),
    }
}

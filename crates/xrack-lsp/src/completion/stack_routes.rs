//! StackPage IDs inside direct navigation arguments and initial-page bindings.
use super::{Index, Role, Source, Token, VARIABLE, Value, json};
use std::{collections::BTreeMap, ops::Range};

pub(super) struct Reference {
    pub range: Range<usize>,
    pub declaration: Range<usize>,
}

struct Routes<'a> {
    owner: usize,
    literals: Vec<&'a Token<'a>>,
}

fn is_stack(index: &Index<'_>, owner: usize) -> bool {
    matches!(
        index.scopes[owner].role,
        Role::Element {
            kind: "StackView",
            ..
        } | Role::Component {
            base: "StackView",
            ..
        }
    )
}

fn path_entries<'a>(items: &[&'a Token<'a>]) -> Vec<&'a Token<'a>> {
    let mut literals = Vec::new();
    let mut start = 0;
    let mut depth = 0;
    for (i, token) in items.iter().enumerate() {
        match token.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" if depth > 0 => depth -= 1,
            "," | "]" | ")" | ";" | "}" if depth == 0 => {
                if let [literal] = &items[start..i]
                    && literal.quoted()
                {
                    literals.push(*literal);
                }
                if token.text != "," {
                    return literals;
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if let [literal] = &items[start..]
        && literal.text.starts_with('"')
    {
        literals.push(*literal);
    }
    literals
}

fn route_arguments<'a>(index: &Index<'a>, tokens: &'a [Token<'a>]) -> Vec<Routes<'a>> {
    let tokens: Vec<_> = tokens
        .iter()
        .filter(|t| t.code() || t.text.starts_with('"'))
        .collect();
    let mut groups = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let tail = &tokens[i..];
        let (owner, args, list) = match tail {
            [binding, separator, literal, rest @ ..]
                if binding.text == "initial-page"
                    && matches!(separator.text, ":" | "<-")
                    && literal.text.starts_with('"')
                    && rest.first().is_none_or(|t| matches!(t.text, ";" | "}")) =>
            {
                (index.scope_at(token.range.start), &tail[2..3], false)
            }
            [receiver, dot, method, open, rest @ ..]
                if dot.text == "."
                    && open.text == "("
                    && matches!(
                        method.text,
                        "push" | "replace" | "reset" | "pop-to" | "push-pages" | "reset-to"
                    ) =>
            {
                let scope = index.scope_at(receiver.range.start);
                let owner = match receiver.text {
                    "root" => index.component(scope),
                    "self" => index.element(scope),
                    id => index.named_element(scope, id),
                };
                let Some(owner) = owner else { continue };
                (
                    owner,
                    rest,
                    matches!(method.text, "push-pages" | "reset-to"),
                )
            }
            _ => continue,
        };
        if !is_stack(index, owner) {
            continue;
        }
        // A computed string may contain a page name as ordinary data. Only
        // associate a literal if it constitutes the entire argument or entry.
        let literals = if list {
            let [open, rest @ ..] = args else { continue };
            if open.text != "[" {
                continue;
            }
            path_entries(rest)
        } else {
            let [literal, rest @ ..] = args else { continue };
            if !literal.text.starts_with('"') || rest.first().is_some_and(|t| t.text != ")") {
                continue;
            }
            vec![*literal]
        };
        groups.push(Routes { owner, literals });
    }
    groups
}

fn pages<'a>(
    index: &'a Index<'_>,
    code: &'a [&'a Token<'a>],
) -> impl Iterator<Item = (usize, &'a Token<'a>)> {
    index.scopes.iter().filter_map(move |scope| {
        let Role::Element {
            kind: "StackPage",
            id: Some(id),
        } = scope.role
        else {
            return None;
        };
        let token = code[scope.header.clone()].iter().rev().nth(2)?;
        (token.text == id).then_some((scope.parent, *token))
    })
}

pub(super) fn references(
    index: &Index<'_>,
    code: &[&Token<'_>],
    tokens: &[Token<'_>],
) -> Vec<Reference> {
    let declarations: BTreeMap<_, _> = pages(index, code)
        .map(|(owner, page)| ((owner, page.text), page.range.clone()))
        .collect();
    if declarations.is_empty() {
        return Vec::new();
    }
    let mut references = Vec::new();
    for group in route_arguments(index, tokens) {
        for literal in group.literals {
            if !literal.quoted() {
                continue;
            }
            let name = &literal.text[1..literal.text.len() - 1];
            if let Some(declaration) = declarations.get(&(group.owner, name)) {
                references.push(Reference {
                    range: literal.range.start + 1..literal.range.end - 1,
                    declaration: declaration.clone(),
                });
            }
        }
    }
    references
}

pub(super) fn complete(
    text: &str,
    source: &Source<'_>,
    tokens: &[Token<'_>],
    code: &[&Token<'_>],
    cursor: usize,
) -> Option<Vec<Value>> {
    let literal = tokens
        .iter()
        .find(|t| t.blocks_completion(cursor) && t.text.starts_with('"'))?;
    if !code.iter().any(|token| token.text == "StackPage") {
        return None;
    }
    let index = Index::new(code, text.len());
    let group = route_arguments(&index, tokens)
        .into_iter()
        .find(|group| group.literals.iter().any(|t| t.range == literal.range))?;
    let start = literal.range.start + 1;
    let range = source.range(start, literal.range.end - usize::from(literal.quoted()));
    let prefix = &text[start..cursor];
    let used = group
        .literals
        .iter()
        .filter(|other| other.range != literal.range && other.quoted())
        .map(|other| &other.text[1..other.text.len() - 1])
        .collect::<std::collections::BTreeSet<_>>();
    let items = pages(&index, code)
        .filter(|(owner, page)| *owner == group.owner && page.text.starts_with(prefix))
        .filter(|(_, page)| !used.contains(page.text))
        .map(|(_, page)| {
            let mut replacement = page.text.to_owned();
            if !literal.quoted() {
                replacement.push('"');
            }
            json!({
                "label": page.text, "kind": VARIABLE, "detail": "StackPage route",
                "textEdit": { "range": range, "newText": replacement },
            })
        })
        .collect();
    Some(items)
}

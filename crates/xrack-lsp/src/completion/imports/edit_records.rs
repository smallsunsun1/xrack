//! Typed inline record lists and exact UTF-16 edit locations shared by the visual editors.
use super::{Target, Workspace, rows::literal_field_value};
use crate::completion::{Index, Role};
use crate::{
    analysis::Source,
    editor_tokens::{self, Token},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub(super) struct Document<'a> {
    pub(super) source: Source<'a>,
    text: &'a str,
    pub(super) tokens: Vec<Token<'a>>,
}

// A guard can contain a call, a record initializer or a match with commas.
// Stop only at a delimiter belonging to the outer record.
pub(super) fn end_expression(tokens: &[Token<'_>], start: usize) -> Option<usize> {
    let mut stack = Vec::new();
    for (i, token) in tokens.iter().enumerate().skip(start) {
        match token.text {
            "{" => stack.push("}"),
            "[" => stack.push("]"),
            "(" => stack.push(")"),
            "," | "}" | "]" if stack.is_empty() => return (i > start).then_some(i),
            ")" | "]" | "}" => {
                if stack.pop()? != token.text {
                    return None;
                }
            }
            ";" => return None,
            _ => {}
        }
    }
    None
}

pub(super) fn number(expr: &[Token<'_>]) -> Option<f64> {
    let n = match expr {
        [n] => n.text.parse::<f64>().ok()?,
        [minus, n] if minus.text == "-" => -n.text.parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

pub(super) fn coordinate(part: &[Token<'_>], pixels: bool) -> Option<f64> {
    Some(if pixels {
        let (last, prefix) = part.split_last()?;
        if last.text == "px" {
            number(prefix)?
        } else {
            let value = last.text.strip_suffix("px")?.parse::<f64>().ok()?;
            if !value.is_finite() {
                return None;
            }
            match prefix {
                [] => value,
                [minus] if minus.text == "-" => -value,
                _ => return None,
            }
        }
    } else {
        number(part)?
    })
}

impl<'a> Document<'a> {
    pub(super) fn expression(&self, open: usize, name: &str) -> Option<(usize, usize)> {
        let start = literal_field_value(&self.tokens, open, name)?;
        let len = self
            .tokens
            .get(start..)?
            .iter()
            .position(|t| t.text == ";")?;
        Some((start, start + len))
    }

    pub(super) fn new(text: &'a str) -> Self {
        Self {
            source: Source::new(text),
            text,
            tokens: editor_tokens::scan(text)
                .into_iter()
                .filter(|t| t.code() || t.quoted())
                .collect(),
        }
    }
    pub(super) fn field(&self, expr: &[Token<'_>], value: Option<Value>) -> Option<Value> {
        let start = expr.first()?.range.start;
        let end = expr.last()?.range.end;
        let expected = self.text.get(start..end)?;
        Some(json!({
            "value":value,"expected":expected,"range":self.source.range(start,end),
            "comment":expr.windows(2).any(|pair| !self.text[pair[0].range.end..pair[1].range.start].trim().is_empty())
        }))
    }

    pub(super) fn table(
        &self,
        body: usize,
        key: &str,
        kind: &str,
        fields: &[&str],
        parse: impl Fn(&str, &[Token<'_>]) -> Option<Value>,
    ) -> Option<Value> {
        let open = literal_field_value(&self.tokens, body, key)?;
        let close = self.tokens[open..].iter().position(|t| t.text == ";")? + open;
        self.inline_table(&self.tokens[open..close], kind, fields, parse)
    }

    // The same literal list can be a field inside another record. Require
    // the closing bracket to end this exact expression, even for nested lists.
    pub(super) fn inline_table(
        &self,
        expr: &[Token<'_>],
        kind: &str,
        fields: &[&str],
        parse: impl Fn(&str, &[Token<'_>]) -> Option<Value>,
    ) -> Option<Value> {
        let tokens = &self.tokens;
        let start = expr.first()?.range.start;
        let open = tokens
            .binary_search_by_key(&start, |t| t.range.start)
            .ok()?;
        if open == 0 || tokens.get(open)?.text != "[" {
            return None;
        }
        let mut i = open + 1;
        let mut rows = Vec::new();
        while tokens.get(i)?.text != "]" {
            if tokens[i].text != kind || tokens.get(i + 1)?.text != "{" || rows.len() >= 512 {
                return None;
            }
            let start = tokens[i].range.start;
            i += 2;
            let mut values = BTreeMap::new();
            while tokens.get(i)?.text != "}" {
                let name = tokens[i].text;
                if !fields.contains(&name) || tokens.get(i + 1)?.text != ":" {
                    return None;
                }
                i += 2;
                let end = end_expression(tokens, i)?;
                let expr = &tokens[i..end];
                let parsed = parse(name, expr);
                if matches!(name, "id" | "from" | "to" | "time") && parsed.is_none() {
                    return None;
                }
                let field = self.field(expr, parsed)?;
                if values.insert(name, field).is_some() {
                    return None;
                }
                i = end + usize::from(tokens[end].text == ",");
            }
            if values.len() != fields.len() {
                return None;
            }
            let end = tokens[i].range.end;
            i += 1;
            let comma = match tokens.get(i)?.text {
                "," => {
                    i += 1;
                    Some(
                        self.source
                            .range(tokens[i - 1].range.start, tokens[i - 1].range.end),
                    )
                }
                "]" => None,
                _ => return None,
            };
            rows.push(json!({"range":self.source.range(start,end),"comma":comma,"fields":values}));
        }
        if i + 1 != open + expr.len() {
            return None;
        }
        let close = tokens[i].range.start;
        Some(
            json!({"kind":kind,"rows":rows,"end":self.source.range(close,close),
            "binding":self.field(&tokens[open-1..open],None)?, "range":self.source.range(tokens[open].range.start,tokens[i].range.end)}),
        )
    }
}

#[derive(Clone, Serialize)]
pub(super) struct Name {
    pub(super) name: String,
    pub(super) range: Value,
}
pub(super) fn body(doc: &Document<'_>, position: usize) -> Option<usize> {
    doc.tokens
        .binary_search_by_key(&position, |t| t.range.end)
        .ok()
}

pub(super) struct Context<'a, 'b> {
    pub(super) workspace: &'a Workspace<'b>,
    pub(super) document: &'a Document<'a>,
    pub(super) index: &'a Index<'a>,
    pub(super) imports: &'a BTreeMap<String, Target>,
}

impl Context<'_, '_> {
    pub(super) fn list_source<T>(
        &self,
        owner: usize,
        component_type: &str,
        property: &str,
        read: impl Fn(&Document<'_>, usize, &str, &Path, &BTreeMap<String, Target>) -> Option<Vec<T>>,
    ) -> Option<(String, Vec<T>)> {
        let doc = self.document;
        let scope = &self.index.scopes[owner];
        let Role::Element { kind, .. } = scope.role else {
            return None;
        };
        let controller = self.imports.get(kind)?;
        if controller.name != component_type {
            return None;
        }
        let open = body(doc, scope.body)?;
        let (a, b) = doc.expression(open, property)?;
        let workspace = self.workspace;
        let local = |row, field: &str| {
            Some((
                workspace.uri(&workspace.entry)?,
                read(doc, row, field, &controller.file, self.imports)?,
            ))
        };
        if doc.tokens.get(a)?.text == "[" {
            return local(open, property);
        }
        let [receiver, dot, member] = &doc.tokens[a..b] else {
            return None;
        };
        if dot.text != "." {
            return None;
        }
        if receiver.text == "root" {
            return local(
                body(doc, self.index.scopes[self.index.component(owner)?].body)?,
                member.text,
            );
        }
        let instance = self.index.named_element(owner, receiver.text)?;
        let Role::Element { kind, .. } = self.index.scopes[instance].role else {
            return None;
        };
        if let Some(target) = self.imports.get(kind) {
            let text = workspace.load(&target.file)?;
            let source = Document::new(&text);
            let imports = workspace
                .for_entry(&target.file)
                .import_targets(&source.tokens);
            let code = source
                .tokens
                .iter()
                .filter(|t| t.code())
                .collect::<Vec<_>>();
            let index = Index::new(&code, text.len());
            let component = index
                .scopes
                .iter()
                .find(|s| matches!(s.role,Role::Component{name,..} if name==target.name))?;
            let row = body(&source, component.body)?;
            return Some((
                workspace.uri(&target.file)?,
                read(&source, row, member.text, &controller.file, &imports)?,
            ));
        }
        let component = self
            .index
            .scopes
            .iter()
            .find(|s| matches!(s.role,Role::Component{name,..} if name==kind))?;
        local(body(doc, component.body)?, member.text)
    }
}

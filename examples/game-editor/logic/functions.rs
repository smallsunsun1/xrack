//! Reusable graph expressions live in standard private pure XRack functions.
//! The editor only owns source ranges and reads inferred local types from MLIR.
use super::{
    invalid,
    ports::{self, Port},
    source::{FILE, Projection},
};
use std::{collections::BTreeMap, io, ops::Range};
use studio_ui::{Studio, XrField};
use xrack_compiler::mlir::OperationKind;
use xrack_ecs::ScalarType;
use xrack_parser::FormatToken;

pub(super) struct Definition {
    pub whole: Range<usize>,
    pub body: Range<usize>,
}
pub(super) fn discover(
    source: &str,
    tokens: &[FormatToken],
) -> io::Result<BTreeMap<String, Definition>> {
    let token = |t: &FormatToken| &source[t.offset..t.offset + t.byte_len];
    let mut defs = BTreeMap::new();
    for (i, prefix) in tokens.windows(4).enumerate() {
        if token(&prefix[0]) != "private"
            || token(&prefix[1]) != "pure"
            || token(&prefix[2]) != "function"
        {
            continue;
        }
        let mut tail = tokens[i + 4..].iter().skip_while(|t| token(t) != "{");
        let bad = || invalid("Pure function expression not found");
        let open = tail.next().ok_or_else(bad)?;
        let close = tail.find(|t| token(t) == "}").ok_or_else(bad)?;
        defs.insert(
            token(&prefix[3]).to_owned(),
            Definition {
                whole: prefix[0].offset..close.offset + close.byte_len,
                body: open.offset + open.byte_len..close.offset,
            },
        );
    }
    Ok(defs)
}
impl Projection {
    pub fn extract(&self, key: usize, name: &str) -> io::Result<String> {
        let node = self.node(key)?;
        if node.port.is_some()
            || node.access.is_some()
            || node.parent.is_none()
            || node.outputs.len() != 1
            || node.inputs.len() != 1
        {
            return Err(invalid("Select a standard let expression node"));
        }
        let name = name.trim();
        if !ports::available(name) || self.ports.contains_key(name) {
            return Err(invalid("Choose an unused function name, e.g. rotate-step"));
        }
        let input = &node.inputs[0];
        if input.links.len() > 2 {
            return Err(invalid(
                "Expression references more than two variables, Split first",
            ));
        }
        let ast = xrack_compiler::parse_document(&self.text, FILE, Some(&[]))
            .map_err(io::Error::other)?;
        let module = xrack_compiler::mlir::lower_module(&ast, FILE)
            .map_err(|d| io::Error::other(xrack_compiler::format_diagnostics(FILE, &d)))?;
        let mut locals = BTreeMap::new();
        let mut queue: Vec<_> = module.operations().collect();
        while let Some(op) = queue.pop() {
            queue.extend(op.children());
            if op.kind() == OperationKind::Local {
                let span = op.span();
                if let Some(ty) = op
                    .result(0)
                    .and_then(|v| v.xr_type().ok())
                    .and_then(|ty| ports::kind(&ty))
                {
                    locals.insert((span.line, span.column), ty);
                }
            }
        }
        let infer = |idx: usize, pin: usize| -> io::Result<ScalarType> {
            let n = self.node(idx)?;
            if n.parent.is_none() {
                if let Some(p) = self.event(idx) {
                    return p
                        .parameters
                        .get(pin)
                        .map(|(_, ty)| *ty)
                        .ok_or_else(|| invalid("Missing event parameters"));
                }
                return Ok(ScalarType::Int);
            }
            locals
                .get(&(n.span.line, n.span.column))
                .copied()
                .ok_or_else(|| {
                    io::Error::other(format!("Cannot retrieve {} local scalar type", n.span.line))
                })
        };
        let mut parameters = vec![];
        let mut args = vec![];
        for &(idx, pin) in &input.links {
            let local = self
                .node(idx)?
                .outputs
                .get(pin)
                .ok_or_else(|| invalid("Variable changed"))?
                .clone();
            parameters.push((local.clone(), infer(idx, pin)?));
            args.push(local);
        }
        let port = Port {
            name: name.into(),
            event: false,
            pure: true,
            parameters,
            result: Some(infer(key, 0)?),
        };
        let body = &self.text[input.text.clone()];
        let mut text = self.text.clone();
        text.insert_str(
            self.end,
            &format!(
                "\n    private pure function {} {{\n        {body}\n    }}\n",
                port.signature()
            ),
        );
        text.replace_range(
            input.text.clone(),
            &format!("root.{name}({})", args.join(", ")),
        );
        Ok(text)
    }
    pub fn change_function(&self, name: &str, body: Option<&str>) -> io::Result<String> {
        let definition = self
            .defs
            .get(name)
            .ok_or_else(|| invalid("Function changed"))?;
        let mut next = self.text.clone();
        if let Some(value) = body {
            let value = value.trim();
            if value.is_empty()
                || value.contains(['{', '}', ';', '\n', '\r'])
                || value.contains("//")
                || value.contains("/*")
            {
                return Err(invalid("Enter a complete scalar expression"));
            }
            next.replace_range(definition.body.clone(), &format!("\n        {value}\n    "));
        } else {
            if self.nodes.iter().any(|n| n.port.as_deref() == Some(name)) {
                return Err(invalid(
                    "Nodes still call this function, Handle call sites first",
                ));
            }
            next.replace_range(definition.whole.clone(), "");
        }
        Ok(next)
    }
    pub fn browse(&self, mode: i64, query: &str) -> Vec<XrField> {
        let mut result = Vec::new();
        if mode == 3 {
            for (name, def) in &self.defs {
                let port = &self.ports[name];
                let sig = port.signature();
                let body = self.text[def.body.clone()].trim();
                if !format!("{sig} {body}").to_lowercase().contains(query) {
                    continue;
                }
                let uses = self
                    .nodes
                    .iter()
                    .filter(|n| n.port.as_deref() == Some(name))
                    .count();
                result.push(XrField {
                    slot: result.len() as i64,
                    owner: "ƒ".into(),
                    path: name.clone(),
                    kind: port.result.map(ports::spelling).unwrap_or_default().into(),
                    caption: sig,
                    value: format!("{uses} calls"),
                    writable: uses == 0,
                    watching: false,
                });
            }
        } else {
            for (i, entry, line) in self.matches(query) {
                let n = &self.nodes[i];
                result.push(XrField {
                    slot: result.len() as i64,
                    owner: format!("L{}", n.span.line),
                    path: n.label.clone(),
                    caption: line.chars().take(42).collect(),
                    kind: String::new(),
                    value: entry.into(),
                    writable: false,
                    watching: false,
                });
            }
        }
        result
    }
    fn matches<'a>(&'a self, query: &'a str) -> impl Iterator<Item = (usize, &'a str, &'a str)> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(move |(index, node)| {
                let entry = self.event(index).map_or("tick", |p| p.name.as_str());
                let text = &self.text[node.range.clone()];
                let line = text.lines().next().unwrap_or_default();
                let detail = node
                    .access
                    .as_ref()
                    .map(|a| a.full_name())
                    .unwrap_or_default();
                let content = if node.parent.is_none() || node.branch() {
                    line
                } else {
                    text
                };
                format!(
                    "{} {entry} {content} {detail} L{}",
                    node.label, node.span.line
                )
                .to_lowercase()
                .contains(query)
                .then_some((index, entry, line))
            })
    }
    pub fn search_key(&self, query: &str, slot: usize) -> io::Result<usize> {
        let query = query.trim().to_lowercase();
        self.matches(&query)
            .nth(slot)
            .map(|(index, ..)| index)
            .ok_or_else(|| invalid("No matching node"))
    }
    pub fn function_row<'a>(&'a self, ui: &Studio, slot: usize) -> io::Result<&'a Port> {
        let rows = ui.get_xr_fields();
        let row = rows
            .get(slot)
            .filter(|_| ui.get_xr_mode() == 3 && ui.get_xr_palette())
            .ok_or_else(|| invalid("Select a pure function"))?;
        self.ports
            .get(&row.path)
            .filter(|p| p.pure)
            .ok_or_else(|| invalid("Function removed"))
    }
}

use super::{
    invalid,
    ports::{self, Port},
    source::Projection,
};
use crate::studio_ui::{Studio, XrField};
use std::io;
pub(super) trait FunctionRows {
    fn browse(&self, mode: i64, query: &str) -> Vec<XrField>;
    fn function_row<'a>(&'a self, ui: &Studio, slot: usize) -> io::Result<&'a Port>;
}
impl FunctionRows for Projection {
    fn browse(&self, mode: i64, query: &str) -> Vec<XrField> {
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
    fn function_row<'a>(&'a self, ui: &Studio, slot: usize) -> io::Result<&'a Port> {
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

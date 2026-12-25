//! Scalar actor properties are ordinary XRack declarations. Preserve source
//! ranges instead of keeping a second copy of the program in the graph.
use super::{
    invalid, ports,
    source::{Projection, check_expression},
};
use std::{collections::BTreeMap, io, ops::Range};
use xrack_ecs::ScalarType;
use xrack_parser::{
    FormatToken,
    ast::{Document, Member, PropertyMode},
};

pub struct Variable {
    pub kind: ScalarType,
    pub visibility: String,
    pub initial: String,
    whole: Range<usize>,
    value: Option<Range<usize>>,
}
impl Variable {
    pub fn writable(&self) -> bool {
        self.visibility != "in"
    }
}

pub fn default_value(kind: ScalarType) -> &'static str {
    match kind {
        ScalarType::Bool => "false",
        ScalarType::Float => "0.0",
        ScalarType::Int => "0",
        ScalarType::EntityRef => "EntityRef { id: 0 }",
        ScalarType::Text => "\"\"",
        ScalarType::Vector3D => "Vector3D.new(0.0, 0.0, 0.0)",
    }
}

pub(super) fn discover(
    text: &str,
    doc: &Document,
    tokens: &[FormatToken],
) -> io::Result<BTreeMap<String, Variable>> {
    let mut result = BTreeMap::new();
    let token = |t: &FormatToken| &text[t.offset..t.offset + t.byte_len];
    let bad = || invalid("Use a stored scalar actor property with a constant initial value");
    let mut next = 0;
    for property in doc
        .components
        .iter()
        .flat_map(|c| &c.members)
        .filter_map(|m| match m {
            Member::Property(p) => Some(p),
            _ => None,
        })
    {
        if property.two_way
            || !matches!(property.mode, PropertyMode::Stored | PropertyMode::Once)
            || result.len() >= 48
        {
            return Err(bad());
        }
        let kind = ports::kind(&property.ty).ok_or_else(bad)?;
        let start = next
            + tokens[next..]
                .windows(5)
                .position(|w| {
                    token(&w[0]) == "property"
                        && token(&w[1]) == "<"
                        && token(&w[3]) == ">"
                        && token(&w[4]) == property.name
                })
                .ok_or_else(bad)?;
        let end = start
            + 5
            + tokens[start + 5..]
                .iter()
                .position(|t| token(t) == ";")
                .ok_or_else(bad)?;
        let first = if start > 0 && token(&tokens[start - 1]) == property.visibility {
            start - 1
        } else {
            start
        };
        let whole = tokens[first].offset..tokens[end].offset + tokens[end].byte_len;
        let value = if property.value.is_some() {
            if end <= start + 6 || token(&tokens[start + 5]) != ":" {
                return Err(bad());
            }
            Some(tokens[start + 6].offset..tokens[end - 1].offset + tokens[end - 1].byte_len)
        } else {
            None
        };
        let initial = value.clone().map_or_else(
            || default_value(kind).into(),
            |range| text[range].to_owned(),
        );
        let var = Variable {
            kind,
            visibility: property.visibility.clone(),
            initial,
            whole,
            value,
        };
        if result.insert(property.name.clone(), var).is_some() {
            return Err(invalid("Duplicate actor property"));
        }
        next = end + 1;
    }
    Ok(result)
}

impl Projection {
    /// Only the initializer is replaced when editing an existing property.
    /// Changing a public type requires reviewing all linked actor instances.
    pub fn set_variable(
        &self,
        name: &str,
        kind: ScalarType,
        visibility: &str,
        initial: &str,
    ) -> io::Result<String> {
        if self.source_only.is_some()
            || !ports::identifier(name)
            || !matches!(visibility, "private" | "in" | "in-out" | "out")
        {
            return Err(invalid("Choose a valid actor property name and visibility"));
        }
        let initial = if initial.is_empty() {
            default_value(kind)
        } else {
            initial
        };
        check_expression(initial)?;
        let mut text = self.text.clone();
        if let Some(property) = self.variables.get(name) {
            if property.kind != kind || property.visibility != visibility {
                return Err(invalid(
                    "Change an existing property's type or visibility in source view",
                ));
            }
            if let Some(range) = &property.value {
                text.replace_range(range.clone(), initial);
            } else {
                text.insert_str(property.whole.end - 1, &format!(": {initial}"));
            }
        } else {
            let ty = ports::spelling(kind);
            text.insert_str(
                self.header,
                &format!("\n    {visibility} property <{ty}> {name}: {initial};"),
            );
        }
        Ok(text)
    }

    pub fn remove_variable(&self, name: &str) -> io::Result<String> {
        let property = self
            .variables
            .get(name)
            .filter(|_| self.source_only.is_none())
            .ok_or_else(|| invalid("Select an editable actor property"))?;
        let mut text = self.text.clone();
        text.replace_range(property.whole.clone(), "");
        Ok(text)
    }

    pub fn use_variable(
        &self,
        name: &str,
        write: bool,
        key: usize,
        pin: usize,
    ) -> io::Result<String> {
        let property = self
            .variables
            .get(name)
            .ok_or_else(|| invalid("Unknown actor property"))?;
        if write && !property.writable() {
            return Err(invalid("Input properties are read-only"));
        }
        let statement = if write {
            format!("root.{name} = {};", property.initial)
        } else {
            format!("let {} = root.{name};", self.local()?)
        };
        self.add(key, pin, &statement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::source::EXAMPLE;

    #[test]
    fn state_nodes_edit_only_the_selected_declaration_and_expression() -> io::Result<()> {
        let mut graph = Projection::parse(EXAMPLE)?;
        for (name, kind, visibility, value) in [
            ("hits", ScalarType::Int, "private", "1"),
            ("rate", ScalarType::Float, "in", "0.75"),
            (
                "title",
                ScalarType::Text,
                "in-out",
                "\"clock; {on root.tick}\"",
            ),
            ("armed", ScalarType::Bool, "out", "false"),
            (
                "origin",
                ScalarType::Vector3D,
                "private",
                "Vector3D.new(1.0, 0.0, 0.0)",
            ),
        ] {
            graph = Projection::parse(&graph.set_variable(name, kind, visibility, value)?)?;
        }
        assert_eq!(graph.variables.len(), 5);
        assert!(graph.use_variable("rate", true, 0, 0).is_err());
        assert!(
            graph
                .set_variable("bad;", ScalarType::Int, "in", "1")
                .is_err()
        );
        assert!(
            graph
                .set_variable("hits", ScalarType::Int, "in", "1")
                .is_err()
        );
        assert!(
            graph
                .set_variable("hits", ScalarType::Int, "private", "2; root.pose.emit(0,0)")
                .is_err()
        );
        let updated = graph.set_variable("hits", ScalarType::Int, "private", "7")?;
        assert_eq!(updated, graph.text.replace("hits: 1;", "hits: 7;"));
        graph = Projection::parse(&updated)?;
        graph = Projection::parse(&graph.use_variable("hits", true, 0, 0)?)?;
        assert!(graph.text.contains("root.hits = 7;"));
        let index = graph
            .nodes
            .iter()
            .position(|n| n.assignment.as_deref() == Some("root.hits"))
            .unwrap();
        let loaded = graph.use_variable("hits", false, index, 0)?;
        assert!(loaded.contains("let value1 = root.hits;"));
        let assigned = loaded.replace("root.hits = 7;", "root.hits += 2;");
        let mut graph = Projection::parse(&assigned)?;
        let checked = crate::GameProfile::new()?;
        crate::logic::host::check(&graph, &checked)?;
        for name in ["title", "armed", "origin", "rate"] {
            graph = Projection::parse(&graph.remove_variable(name)?)?;
        }
        assert_eq!(graph.variables.len(), 1);
        assert_eq!(graph.variables["hits"].initial, "7");
        assert!(Projection::parse(&graph.remove_variable("hits")?).is_err());
        Ok(())
    }
}

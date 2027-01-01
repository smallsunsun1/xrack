use crate::{ItemKind, Node, PropertyId as Prop};

pub fn combo_editable(node: &Node) -> bool {
    node.combo_box_properties()
        .is_some_and(|props| props.editable)
}

pub fn text_input_value(node: &Node) -> &str {
    if combo_editable(node) {
        node.text("edit-text")
            .unwrap_or_else(|| crate::combo_text(node))
    } else {
        node.text(Prop::TEXT).unwrap_or("")
    }
}

/// Suggestions can be tagged with the query that produced them.
pub fn search_suggestions(node: &Node) -> &[String] {
    let text = text_input_value(node);
    if node.kind != ItemKind::SearchField
        || node.boolean("read-only", false)
        || text.is_empty()
        || node
            .text("suggestions-for")
            .is_some_and(|query| query != text)
    {
        &[]
    } else {
        node.strings("suggestions")
    }
}

pub fn search_suggestion(node: &Node, index: usize) -> Option<&str> {
    let value = search_suggestions(node).get(index)?;
    (!value.is_empty() && !value.chars().any(char::is_control)).then_some(value.as_str())
}

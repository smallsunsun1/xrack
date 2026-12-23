use crate::{Node, PropertyId as Prop};

pub fn page_indicator_count(node: &Node) -> usize {
    usize::try_from(node.int("count").unwrap_or(0).max(0)).unwrap_or(usize::MAX)
}

pub fn page_indicator_index(node: &Node) -> Option<usize> {
    let index = usize::try_from(node.int(Prop::CURRENT_INDEX).unwrap_or(0)).ok()?;
    (index < page_indicator_count(node)).then_some(index)
}

/// Select the adjacent page in logical order. An invalid selection starts at the first page.
#[doc(hidden)]
pub fn page_indicator_step(node: &Node, forward: bool) -> Option<usize> {
    if !node.boolean(Prop::INTERACTIVE, false) || !node.boolean(Prop::ENABLED, true) {
        return None;
    }
    let last = page_indicator_count(node).checked_sub(1)?;
    let current = page_indicator_index(node);
    let next = current.map_or(0, |index| {
        if forward {
            (index + 1).min(last)
        } else {
            index.saturating_sub(1)
        }
    });
    (current != Some(next)).then_some(next)
}

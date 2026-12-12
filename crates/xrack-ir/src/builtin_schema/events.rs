pub use xrack_syntax::item_schema::{EventDecl as EventSpec, EventParameters};
use xrack_syntax::{builtins::ItemKind, item_schema::EventRoute};
pub(super) fn for_item(kind: ItemKind) -> Vec<&'static EventSpec> {
    kind.declaration()
        .events
        .iter()
        .filter(|event| event.route != EventRoute::Internal)
        .collect()
}

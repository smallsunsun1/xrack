pub mod builtin_schema;
mod debug_hir;
mod frontend;
pub use frontend::{CheckedDocument, FrontendSession};
pub use modules::{SourceContext, SourceDependencies};
pub mod game_module;
pub mod host;
mod loader;
pub mod model;
pub mod modules;
#[doc(hidden)]
pub mod ownership;
mod row_slots;
pub mod semantic;
mod slots;
mod spatial;
pub use model::*;

mod dynamic;
pub use dynamic::declare_handles;

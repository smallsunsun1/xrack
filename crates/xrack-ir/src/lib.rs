pub mod builtin_schema;
mod debug_hir;
pub mod game_module;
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

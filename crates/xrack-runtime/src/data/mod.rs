//! Execution-independent UI declarations. The compiler uses this same
//! vocabulary to validate operations and emit the runtime's typed calls.
//! Implementations that read properties or dispatch events stay with the host.

mod appearance;
mod controls;
mod images;
mod input;
mod views;
mod window;

pub use appearance::*;
pub use controls::*;
pub use images::*;
pub use input::*;
pub use views::*;
pub use window::*;

/// Compatibility level expected by the Rust code emitted by xrackc.
#[doc(hidden)]
pub const CODEGEN_ABI_VERSION: u32 = 139;

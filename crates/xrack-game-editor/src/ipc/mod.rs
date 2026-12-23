//! Studio owns GPU sharing and asset transfers. The game owns the wire types.
pub use xrack_game::studio::*;
#[cfg(not(feature = "bazel_headless"))]
pub mod frames;
pub mod pack;

//! Native AOT resource packs. The game links a schema and asset keys.
//! Cooking, verification and loading the actual art are separate operations.
mod animation;
mod archive;
mod source;
pub use source::Source;
mod value;
mod writer;
pub use archive::{Pack, Writer};
mod material;
mod player;
pub use player::stage_player_assets;
mod mesh;
mod wire;

use std::io;
use xrack_runtime::scene3d::MeshImage;
/// Typed literals indexed by compilation unit and slot. Executable
/// behavior is always supplied by the compiled Rust program.
pub type AotValues = Vec<(Vec<u64>, Vec<String>)>;
pub type TextureEncoder = fn(&MeshImage) -> Result<Vec<u8>, String>;

fn bad(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

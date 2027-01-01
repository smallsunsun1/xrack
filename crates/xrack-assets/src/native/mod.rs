//! Native AOT resource packs. The game links a schema and asset keys.
//! Cooking, verification and loading the actual art are separate operations.
mod animation;
mod archive;
#[cfg(not(xrack_compiler_data))]
pub use crate::project::Source;
#[cfg(not(xrack_compiler_data))]
mod value;
mod writer;
#[cfg(not(xrack_compiler_data))]
pub use archive::Pack;
pub use archive::Writer;
mod material;
#[cfg(not(xrack_compiler_data))]
mod player;
#[cfg(not(xrack_compiler_data))]
pub use player::stage_player_assets;
mod mesh;
mod wire;

use xrack_runtime::scene3d::MeshImage;
/// Typed literals indexed by compilation unit and slot. Executable
/// behavior is always supplied by the compiled Rust program.
pub type AotValues = Vec<(Vec<u64>, Vec<String>)>;
pub type TextureEncoder = fn(&MeshImage) -> Result<Vec<u8>, String>;

use crate::project::format::bad;

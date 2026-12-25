//! XRack actor source, binding, execution and source-level debug capture.
use super::invalid;
pub mod fields;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod files;
#[cfg(not(target_arch = "wasm32"))]
pub mod functions;
pub mod host;
#[cfg(not(target_arch = "wasm32"))]
pub mod kit;
#[cfg(not(target_arch = "wasm32"))]
pub mod marks;
pub mod ports;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod script;
#[cfg(not(target_arch = "wasm32"))]
pub mod source;
#[cfg(not(target_arch = "wasm32"))]
pub mod variables;
#[cfg(not(target_arch = "wasm32"))]
pub use marks::{Marks, SceneMarks};
#[cfg(not(target_arch = "wasm32"))]
use source::Projection;
use xrack_ecs::{Component, Reflect};
#[cfg(target_arch = "wasm32")]
pub type SceneMarks = std::collections::BTreeMap<u32, ()>;
pub const NAME: &str = "XRack";
#[derive(Component, Reflect, Clone)]
pub struct ActorSource {
    #[inspect(label = "Source .xr")]
    pub source: String,
    #[inspect(label = "Shared component")]
    pub shared: String,
    pub blueprint: String,
    pub parameters: String,
}
impl Default for ActorSource {
    fn default() -> Self {
        Self {
            source: include_str!("actor.xr").into(),
            shared: String::new(),
            blueprint: String::new(),
            parameters: String::new(),
        }
    }
}

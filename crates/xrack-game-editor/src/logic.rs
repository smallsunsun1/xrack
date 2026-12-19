//! XRack actor source, binding, execution and source-level debug capture.
use super::invalid;
pub mod fields;
pub(crate) mod files;
pub mod functions;
pub mod host;
pub mod marks;
pub mod ports;
pub mod source;
pub use marks::{Marks, SceneMarks};
use source::Projection;
use xrack_ecs::{Component, Reflect};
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
            source: source::EXAMPLE.into(),
            shared: String::new(),
            blueprint: String::new(),
            parameters: String::new(),
        }
    }
}

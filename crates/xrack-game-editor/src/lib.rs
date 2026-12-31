//! Headless authoring runtime shared by Studio and independent game players.
//! No window, editor model or application-specific types are required.
#[cfg(not(target_arch = "wasm32"))]
pub mod atelier;
#[cfg(feature = "desktop")]
pub mod desktop;
#[cfg(not(target_arch = "wasm32"))]
pub mod game_content;
#[cfg(not(target_arch = "wasm32"))]
mod game_project;
#[cfg(not(target_arch = "wasm32"))]
mod player_runtime;
#[cfg(not(target_arch = "wasm32"))]
pub use player_runtime::register_player_runtime;
#[cfg(not(target_arch = "wasm32"))]
pub mod ipc;
#[cfg(not(target_arch = "wasm32"))]
pub use game_project::{GameProject, ProjectDocument, cook_game, install_game};
#[cfg(not(target_arch = "wasm32"))]
pub mod interface;
pub mod logic;
#[cfg(feature = "desktop")]
pub use desktop::*;
#[cfg(all(feature = "desktop", feature = "bazel_ui"))]
pub extern crate studio_ui;
#[cfg(all(feature = "desktop", not(feature = "bazel_ui")))]
pub mod studio_ui {
    xrack::include_modules!("studio");
}
#[cfg(target_arch = "wasm32")]
pub mod portable;
#[cfg(target_arch = "wasm32")]
pub use portable::assets;
pub mod materials;
pub mod motion;
pub mod nodes;
pub mod play;
#[cfg(not(target_arch = "wasm32"))]
pub mod state_channel;
#[cfg(not(target_arch = "wasm32"))]
pub use state_channel::{
    StateAccess, StateClient, StateConfig, StateReply, StateServer, StateStatus, StateTiming,
    StateTraffic,
};
#[cfg(not(target_arch = "wasm32"))]
pub use xrack_game::studio::plugin_api;
#[cfg(not(target_arch = "wasm32"))]
pub mod resources;
pub mod transfer;
use std::io;
use xrack_game::map::WorldMap;
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s)
}
pub fn dimensions(map: &WorldMap) -> (f64, f64, f64) {
    map.scene_units()
}

#[cfg(not(target_arch = "wasm32"))]
pub mod assets;
pub mod board;
pub mod scenery;
mod simulation;
#[cfg(not(target_arch = "wasm32"))]
mod sound_cache;
pub use play::{GameModule, GameProfile};
#[cfg(not(target_arch = "wasm32"))]
pub use simulation::Checkpoint;
pub use simulation::Simulation;
#[cfg(not(target_arch = "wasm32"))]
pub use simulation::player;

//! Headless authoring runtime shared by Studio and independent game players.
//! No window, editor model or application-specific types are required.
#[cfg(feature = "desktop")]
pub mod desktop;
mod game_project;
pub mod ipc;
pub use game_project::{GameProject, ProjectDocument, cook_game, install_game};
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
pub mod materials;
pub mod motion;
pub mod nodes;
pub mod play;
pub mod plugin_api;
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

pub mod assets;
pub mod board;
pub mod scenery;
mod simulation;
pub use play::{GameModule, GameProfile};
pub use simulation::player;
pub use simulation::{Checkpoint, Simulation};

//! Shared native implementations for generated and interpreted XR.
pub mod animation;
pub mod archive;
pub mod audit;
pub mod blend;
pub mod canvas;
pub mod character;
pub mod economy;
pub mod effects;
pub mod game;
pub mod gameplay;
pub mod graphics;
pub mod history;
pub mod input;
pub mod level;
pub mod machine;
pub mod maze;
pub mod mesh;
pub mod motion;
pub mod navigation;
pub mod particles;
pub mod platform;
pub mod policy;
pub mod portal;
pub mod racing;
pub mod replay;
pub mod rooms;
pub mod skeleton;
pub mod stage;
pub mod tactics;
pub mod transition;

#[cfg(test)]
mod tests;

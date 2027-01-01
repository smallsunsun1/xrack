//! Mesh data, materials, import plumbing, and deformation.

pub(crate) mod animation;
pub(super) mod asset;
pub(crate) mod authored;
mod axis_grid;
pub(super) mod basis;
pub(super) mod blocks;
mod catalog;
pub(super) mod cubemap;
pub(super) mod data;
pub(super) mod extrusion;
pub(super) mod geometry;
pub(crate) mod indices;
pub(crate) mod joints;
pub(crate) mod loader;
pub(crate) mod material;
pub(crate) mod material_snapshot;
pub(crate) mod morph;
pub(crate) mod nodes;
pub(super) mod options;
pub(crate) mod parametric;
mod path;
pub(crate) mod primitives;
pub(crate) mod skin;
pub(crate) mod text;
pub(super) mod texture_data;
mod worker;

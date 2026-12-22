//! Fixed-step ground physics shared by Studio, headless hosts and players.
//! The gameplay plane is XZ. Height remains the 3D solver's responsibility.
mod area;
mod dynamics;
use super::{AreaPhase, CollisionObject};
pub(in crate::physics) use dynamics::Plane;
pub use dynamics::{
    BodyKind2D, ConstraintSample2D, Joint2D, JointKind2D, RigidBody2D, validate_planar_bodies,
};
mod index;
mod ray;
mod shape;
mod space;
pub use area::{Area2D, AreaEvent2D, AreaPlugin};
pub use ray::{RayCast2D, RayChanged2D, RayHit2D};
pub use shape::{Footprint, Projection, Shape2D, Sweep2D};
pub(crate) use shape::{add, dot, mul, sub};
pub use space::{Collider2D, GroundSurface, Hit2D, Query2D, Space2D};
#[cfg(test)]
mod tests;

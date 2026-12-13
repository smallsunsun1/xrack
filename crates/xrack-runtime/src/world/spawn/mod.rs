//! One native pool per component. Only committed row deltas cross the DSL boundary.
use super::*;
use crate::{
    ChangeSignal, PhysicsBodyDrive3D, PhysicsBodyMotion3D, PhysicsBodySpec, PhysicsShapeSpec,
    scene3d::physics::PhysicsBodyScope,
};
use std::cell::RefCell;

mod archive;
mod physics;
mod pool;
#[cfg(test)]
mod tests;
pub use physics::{GameSpawnBodies, GameSpawnSensors};
pub use pool::GameSpawnPool;

#[derive(Default)]
pub(crate) struct SpawnContext {
    pub pool: RefCell<GameSpawnPool>,
    pub changed: ChangeSignal,
    pub bodies: RefCell<GameSpawnBodies>,
    pub sensors: RefCell<GameSpawnSensors>,
}

impl GameSpawnSlot {
    pub fn handle(&self) -> GameSpawnHandle {
        if self.active {
            GameSpawnHandle {
                slot: self.slot,
                ticket: self.ticket,
            }
        } else {
            GameSpawnHandle::INVALID
        }
    }
    pub fn pose(&self) -> GameSpawnPose {
        GameSpawnPose {
            center: self.center,
            position: self.position,
            orientation: self.orientation,
        }
    }
    fn with_pose(&mut self, p: GameSpawnPose) {
        self.center = p.center;
        self.position = p.position;
        self.orientation = p.orientation;
    }
    fn vacant(slot: usize) -> Self {
        Self {
            slot: slot as i64,
            ..Default::default()
        }
    }
}

pub(super) const LIMIT: usize = 2048;

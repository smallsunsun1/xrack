//! Plain solver outputs shared by asset compilation and live worlds.
use crate::{Point3D, Vector3D};
use std::sync::Arc;
/// One contact. The normal and any impulse point toward the receiving body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhysicsContact3D {
    /// The other body's handle, or zero for an empty value.
    pub body: i64,
    pub position: Point3D,
    pub normal: Vector3D,
    /// The world-space impulse in the report's normal convention.
    pub impulse: Vector3D,
    pub normal_impulse: f64,
}

/// One query contact on a rigid body. A body handle of zero denotes a miss.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhysicsHit3D {
    pub body: i64,
    pub distance: f64,
    pub position: Point3D,
    pub normal: Vector3D,
    pub sensor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsDebugVertex {
    pub position: [f32; 3],
    pub color: [u8; 4],
}

#[derive(Clone, Debug)]
pub struct PhysicsDebugLines(Arc<[PhysicsDebugVertex]>);

impl PhysicsDebugLines {
    pub(crate) fn from_vertices(vertices: Vec<PhysicsDebugVertex>) -> Self {
        Self(vertices.into())
    }

    pub fn vertices(&self) -> &Arc<[PhysicsDebugVertex]> {
        &self.0
    }
}

impl PartialEq for PhysicsDebugLines {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

use std::sync::Arc;

use nalgebra::{Rotation3, UnitQuaternion};
use rapier3d::prelude::{Pose, Rotation, Vector};

use crate::{MountedItemId, RowKey};

use super::{BodyAttachment, SceneModel, SceneTransform};
use crate::scene3d::spatial::{PhysicsDeclarations, scoped_id};

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum LoadedPhysicsKey {
    Item(Arc<str>, MountedItemId),
    SourceRow(Arc<str>, RowKey),
    ScenePart(String),
}

#[derive(Debug, PartialEq)]
pub(in crate::scene3d) struct LoadedPhysics {
    pub(in crate::scene3d) owner: MountedItemId,
    placement: Pose,
    declarations: PhysicsDeclarations,
}

impl LoadedPhysics {
    pub(super) fn new(
        declarations: &PhysicsDeclarations,
        owner: MountedItemId,
        transform: SceneTransform,
        rotation: Rotation3<f32>,
    ) -> Option<Self> {
        // Only a rigid placement can reuse the same collider and joint frames.
        if (transform.linear - rotation.matrix()).abs().max() > 1.0e-4 {
            return None;
        }
        if declarations.has_character()
            && (rotation * nalgebra::Vector3::y() - nalgebra::Vector3::y()).norm_squared() > 1.0e-6
        {
            return None;
        }
        let q = UnitQuaternion::from_rotation_matrix(&rotation);
        let q = q.quaternion();
        Some(Self {
            owner,
            placement: Pose::from_parts(
                Vector::from_array(transform.origin.into()),
                Rotation::from_xyzw(q.i, q.j, q.k, q.w),
            ),
            declarations: declarations.scoped(owner),
        })
    }

    pub(super) fn scope_attachment(&self, link: &mut BodyAttachment) {
        let name = link
            .id
            .split_once('\0')
            .map_or(link.id.as_str(), |(_, name)| name);
        link.id = scoped_id(self.owner, name);
    }

    pub(in crate::scene3d) fn declarations(&self) -> &PhysicsDeclarations {
        &self.declarations
    }

    pub(in crate::scene3d) fn placement(&self) -> Pose {
        self.placement
    }
}

impl SceneModel {
    pub(in crate::scene3d) fn has_loaded_physics(&self) -> bool {
        self.loaded_physics.is_some()
            || self
                .composition()
                .is_some_and(|parts| parts.has_loaded_physics)
    }

    pub(in crate::scene3d) fn visit_loaded_physics(&self, visit: &mut impl FnMut(&LoadedPhysics)) {
        if let Some(loaded) = &self.loaded_physics {
            visit(loaded);
        } else if let Some(parts) = self.composition()
            && parts.has_loaded_physics
        {
            parts.visit_loaded_physics(visit);
        }
    }
}

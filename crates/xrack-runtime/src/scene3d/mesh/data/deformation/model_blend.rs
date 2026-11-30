//! Particle model blending and settled transforms.

use std::sync::Arc;

use crate::scene3d::{ModelBlend, ModelBlendPose, hierarchy::SceneTransform};

use super::super::{Mesh3D, materials::model_blend_primitive_materials};

impl Mesh3D {
    pub(crate) fn with_model_blend(
        self,
        blend: Option<&ModelBlend>,
        transform: SceneTransform,
        row: SceneTransform,
    ) -> (Self, SceneTransform) {
        let Some(blend) = blend.filter(|_| {
            self.skin_geometry().is_none()
                && self.morph_geometry().is_none()
                && self
                    .parts()
                    .iter()
                    .all(|part| part.topology == crate::scene3d::MeshTopology::Triangles)
        }) else {
            return (self, transform);
        };
        let Some(pose) = blend.pose(
            self.bounds(),
            (self.vertices().len() / 3) as u32,
            transform,
            row,
        ) else {
            return (self, transform);
        };
        if let Some(landed) = pose
            .settled_transform()
            .and_then(|end| transform.child(end))
        {
            return (self, landed);
        }
        let Some(source) = self.material_source() else {
            return (self, transform);
        };
        let mut data = source.as_ref().clone();
        if matches!(self, Self::Box | Self::Sphere) {
            data.materials = model_blend_primitive_materials().clone();
            data.has_face_culling = false;
        }
        data.model_blend = Some(Arc::new(pose));
        (Self::Imported(Arc::new(data)), transform)
    }

    #[doc(hidden)]
    pub fn model_blend(&self) -> Option<ModelBlendPose> {
        let Self::Imported(mesh) = self else {
            return None;
        };
        mesh.model_blend.as_deref().copied()
    }
}

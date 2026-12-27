//! Object poses and geometry derived from them.

mod blend;
mod particle_mesh;
mod surface_key;
mod vertex_deformation;

pub(crate) use surface_key::ParticleTriangleSource;
pub(super) use vertex_deformation::VertexDeformation;

use std::sync::Arc;

use super::SceneObject;
use crate::scene3d::{
    JointPalette, MorphWeights,
    mesh::{morph::MorphPose, skin::SkinPose},
};

impl SceneObject {
    pub(crate) fn with_morph(mut self, weights: MorphWeights) -> Option<Self> {
        if weights.iter().any(|weight| *weight != 0.0) {
            self.morph = Some(Arc::new(MorphPose::new(
                self.mesh.morph_geometry()?,
                weights,
                self.mesh.bounds(),
            )?));
            self.update_styled_blend_centers(true);
        }
        Some(self)
    }

    pub fn morph_weights(&self) -> Option<&MorphWeights> {
        self.morph.as_ref().map(|pose| &pose.weights)
    }

    pub(crate) fn with_skin(mut self, palette: JointPalette) -> Option<Self> {
        self.skin = Some(Arc::new(SkinPose::new(
            self.mesh.skin_geometry()?,
            palette,
            self.morph.as_deref(),
        )?));
        self.update_styled_blend_centers(true);
        Some(self)
    }

    pub(crate) fn with_placement_skin(
        mut self,
        placement: &crate::scene3d::mesh::animation::MeshPlacement,
    ) -> Option<Self> {
        let palette = placement.skin.as_ref()?;
        if self.morph.is_some() {
            return self.with_skin(palette.clone());
        }
        // World transform, tint and styled blend centers belong to the
        // instance. Joint bounds are immutable in mesh space.
        let pose = placement.prepared_skin.get_or_init(|| {
            let mut pose = SkinPose::new(self.mesh.skin_geometry()?, palette.clone(), None)?;
            pose.frame = placement.frame.clone();
            Some(Arc::new(pose))
        });
        self.skin = Some(pose.as_ref()?.clone());
        self.update_styled_blend_centers(true);
        Some(self)
    }

    /// Joint world matrices and inverse bind transforms, in skin slot order.
    #[doc(hidden)]
    pub fn skin_frame(&self) -> Option<&(JointPalette, JointPalette)> {
        self.skin.as_ref()?.frame.as_ref()
    }

    pub fn skin_palette(&self) -> Option<&JointPalette> {
        self.skin.as_ref().map(|skin| &skin.palette)
    }
}

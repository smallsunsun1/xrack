//! Skin weights and shared skin geometry.

use std::sync::Arc;

use crate::scene3d::mesh::skin::{MeshInfluence, SkinGeometry};

use super::super::Mesh3D;

impl Mesh3D {
    #[doc(hidden)]
    pub fn with_skin_weights(mut self, weights: Vec<MeshInfluence>) -> Option<Self> {
        let Self::Imported(mesh) = &mut self else {
            return None;
        };
        let mesh = Arc::get_mut(mesh)?;
        let skin = SkinGeometry::new(
            weights,
            &mesh.vertices,
            mesh.blended_parts
                .iter()
                .map(|(part, _)| (*part, mesh.parts[*part].vertices.clone())),
        )?;
        let geometry = Arc::get_mut(&mut mesh.geometry)?;
        Arc::get_mut(&mut geometry.streams)?.invalidate_indices();
        geometry.skin = Some(Arc::new(skin));
        Some(self)
    }

    #[doc(hidden)]
    pub fn with_packed_skin(self, bytes: &[u8]) -> Option<Self> {
        if !bytes.len().is_multiple_of(MeshInfluence::STRIDE) {
            return None;
        }
        let weights = bytes
            .as_chunks::<{ MeshInfluence::STRIDE }>()
            .0
            .iter()
            .copied()
            .map(MeshInfluence::from_packed)
            .collect();
        self.with_skin_weights(weights)
    }

    pub fn influences(&self) -> Option<&[MeshInfluence]> {
        self.skin_geometry()
            .map(|geometry| geometry.weights.as_slice())
    }

    pub(crate) fn skin_geometry(&self) -> Option<&SkinGeometry> {
        match self {
            Self::Imported(mesh) => mesh.skin.as_deref(),
            _ => None,
        }
    }
}

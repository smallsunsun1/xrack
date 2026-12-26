//! Geometry dependencies of a scene object's particle sampling surface.

use std::sync::{Arc, Weak};

use super::SceneObject;
use crate::scene3d::{
    JointPalette, Mesh3D, MeshGeometry, ModelBlendPose, MorphWeights, SceneTransform,
};

#[derive(Debug)]
pub(crate) struct ParticleTriangleSource {
    mesh: SamplingMesh,
    transform: SceneTransform,
    skin: Option<JointPalette>,
    morph: Option<MorphWeights>,
}

#[derive(Debug)]
enum SamplingMesh {
    Box,
    Sphere,
    Imported {
        geometry: Weak<MeshGeometry>,
        blend: Option<Box<ModelBlendPose>>,
    },
}

impl ParticleTriangleSource {
    pub(crate) fn new(object: &SceneObject) -> Self {
        let mesh = match &object.mesh {
            Mesh3D::Box => SamplingMesh::Box,
            Mesh3D::Sphere => SamplingMesh::Sphere,
            Mesh3D::Imported(data) => SamplingMesh::Imported {
                geometry: Arc::downgrade(data.geometry()),
                blend: object.mesh.model_blend().map(Box::new),
            },
        };
        Self {
            mesh,
            transform: object.world_transform(),
            skin: object.skin.as_ref().map(|pose| pose.palette.clone()),
            morph: position_weights(object).cloned(),
        }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        let skin = self.skin.as_deref().map_or(0, std::mem::size_of_val);
        let morph = self.morph.as_deref().map_or(0, std::mem::size_of_val);
        let blend = match &self.mesh {
            SamplingMesh::Imported { blend: Some(_), .. } => std::mem::size_of::<ModelBlendPose>(),
            _ => 0,
        };
        std::mem::size_of::<Self>() + skin + morph + blend
    }

    pub(crate) fn matches(&self, object: &SceneObject) -> bool {
        self.transform == object.world_transform()
            && self.skin.as_ref() == object.skin.as_ref().map(|pose| &pose.palette)
            && self.morph.as_ref() == position_weights(object)
            && match (&self.mesh, &object.mesh) {
                (SamplingMesh::Box, Mesh3D::Box) | (SamplingMesh::Sphere, Mesh3D::Sphere) => true,
                (SamplingMesh::Imported { geometry, blend }, Mesh3D::Imported(data)) => {
                    geometry.as_ptr() == Arc::as_ptr(data.geometry())
                        && blend.as_deref().copied() == object.mesh.model_blend()
                }
                _ => false,
            }
    }
}

fn position_weights(object: &SceneObject) -> Option<&MorphWeights> {
    let pose = object.morph.as_ref()?;
    pose.moves_positions().then_some(&pose.weights)
}

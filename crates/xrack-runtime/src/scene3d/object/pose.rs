//! Mesh deformation shared by rendering and scene queries.

mod blend;
mod particle_mesh;
mod surface_key;

pub(crate) use surface_key::ParticleTriangleSource;

use crate::Color;
use nalgebra::Vector3;
use std::sync::Arc;

use super::SceneObject;
use crate::scene3d::{
    JointPalette, Mesh3D, MeshInfluence, MeshVertex, ModelBlendPose, MorphGeometry, MorphWeights,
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

    pub fn skin_palette(&self) -> Option<&JointPalette> {
        self.skin.as_ref().map(|skin| &skin.palette)
    }

    pub(crate) fn with_capture_mesh(mut self, mesh: Mesh3D) -> Self {
        self.mesh = mesh;
        self.color = Color(0xffffffff);
        self.styled_blend_centers = None;
        self.update_styled_blend_centers(false);
        self
    }

    pub(crate) fn posed_triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        let deformation = self.pick_pose();
        self.mesh
            .triangle_sections()
            .flat_map(|(range, _)| range.step_by(3))
            .map(move |vertex| {
                let mut points = deformation
                    .deform::<false>(vertex, *self.mesh.triangle_at(vertex))
                    .map(|vertex| {
                        (self.transform.origin
                            + self.transform.linear * Vector3::from(vertex.position))
                        .into()
                    });
                if self.is_reflected() {
                    points.swap(1, 2);
                }
                points
            })
    }

    pub(super) fn pick_pose(&self) -> PickPose<'_> {
        PickPose {
            skin: self.skin.as_deref().zip(self.mesh.influences()),
            morph: self.morph.as_deref().zip(self.mesh.morph_geometry()),
            blend: self.mesh.model_blend(),
        }
    }
}

pub(super) struct PickPose<'a> {
    skin: Option<(&'a SkinPose, &'a [MeshInfluence])>,
    morph: Option<(&'a MorphPose, &'a MorphGeometry)>,
    blend: Option<ModelBlendPose>,
}

impl PickPose<'_> {
    pub(super) fn is_deformed(&self) -> bool {
        self.skin.is_some() || self.morph.is_some() || self.blend.is_some()
    }

    pub(super) fn moves_positions(&self) -> bool {
        self.skin.is_some()
            || self.blend.is_some()
            || self.morph.is_some_and(|(pose, _)| pose.moves_positions())
    }

    pub(super) fn material_vertices<const N: usize>(
        &self,
        vertex: usize,
        mut vertices: [MeshVertex; N],
    ) -> [MeshVertex; N] {
        if let Some((pose, geometry)) = self.morph {
            for (i, point) in vertices.iter_mut().enumerate() {
                *point = geometry.deform_surface(vertex + i, &pose.weights, *point);
            }
        }
        vertices
    }

    pub(super) fn deform<const NORMALS: bool>(
        &self,
        vertex: usize,
        triangle: [MeshVertex; 3],
    ) -> [MeshVertex; 3] {
        let triangle = self.deform_vertices::<NORMALS, 3>(vertex, triangle);
        self.blend.map_or(triangle, |blend| {
            blend.deform::<NORMALS>((vertex / 3) as u32, triangle)
        })
    }

    pub(super) fn deform_vertices<const NORMALS: bool, const N: usize>(
        &self,
        vertex: usize,
        mut vertices: [MeshVertex; N],
    ) -> [MeshVertex; N] {
        if let Some((pose, geometry)) = self.morph
            && (NORMALS || pose.moves_positions())
        {
            for (i, point) in vertices.iter_mut().enumerate() {
                *point = geometry.deform::<NORMALS, NORMALS>(vertex + i, &pose.weights, *point);
            }
        }
        if let Some((pose, weights)) = self.skin {
            for (i, point) in vertices.iter_mut().enumerate() {
                *point = pose.deform::<NORMALS>(weights[vertex + i], *point);
            }
        }
        vertices
    }
}

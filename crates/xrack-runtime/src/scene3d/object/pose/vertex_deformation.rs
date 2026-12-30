//! Borrowed vertex deformation shared by picking, baking, and particle geometry.

use nalgebra::Vector3;

use super::SceneObject;
use crate::scene3d::{
    MeshInfluence, MeshVertex, ModelBlendPose, MorphGeometry, Point3D,
    mesh::{morph::MorphPose, skin::SkinPose},
};

impl SceneObject {
    pub(in crate::scene3d::object) fn vertex_deformation(&self) -> VertexDeformation<'_> {
        VertexDeformation {
            skin: self.skin.as_deref().zip(self.mesh.influences()),
            morph: self.morph.as_deref().zip(self.mesh.morph_geometry()),
            blend: self.mesh.model_blend(),
        }
    }

    /// First vertex and material for each opaque triangle, in the same order
    /// for GPU skinning and the CPU fallback.
    #[doc(hidden)]
    pub fn ray_triangle_indices(&self) -> impl Iterator<Item = (usize, [f32; 4])> + '_ {
        self.ray_sections(false).flat_map(|(range, material)| {
            let mut response = material.map_or([1.0; 4], |m| m.base_color);
            response[3] = material
                .and_then(|m| m.pbr.as_ref())
                .map_or(0.8, |p| p.roughness);
            range.step_by(3).map(move |vertex| (vertex, response))
        })
    }

    /// The reference path integrator also traces transmissive surfaces.
    /// Keep the face order identical for rigid geometry and GPU skinning.
    #[doc(hidden)]
    pub fn ray_sections(
        &self,
        glass: bool,
    ) -> impl Iterator<
        Item = (
            std::ops::Range<usize>,
            Option<&crate::scene3d::MeshMaterial>,
        ),
    > {
        self.mesh.triangle_sections().filter(move |(_, m)| {
            m.is_none_or(|m| {
                if glass && m.transmission_blur().is_some() {
                    m.is_visible()
                        && !m.is_blended()
                        && m.opacity == 1.
                        && m.opacity_texture.is_none()
                } else {
                    m.depth_coverage() == Some(crate::scene3d::MeshDepthCoverage::Opaque)
                        && !m.is_blended()
                        && m.transmission_blur().is_none()
                }
            })
        })
    }

    #[doc(hidden)]
    pub fn ray_section_triangles(
        &self,
        glass: bool,
    ) -> impl Iterator<Item = ([[f32; 3]; 3], Option<&crate::scene3d::MeshMaterial>)> {
        self.ray_sections(glass).flat_map(move |(range, m)| {
            let deformation = self.vertex_deformation();
            range.step_by(3).map(move |i| {
                let tri = deformation.deform::<false>(i, *self.mesh.triangle_at(i));
                (tri.map(|v| v.position), m)
            })
        })
    }

    /// Local triangles share the picking pose. Keep instance transforms out of the BLAS.
    #[doc(hidden)]
    pub fn ray_triangles(&self) -> impl Iterator<Item = ([[f32; 3]; 3], [f32; 4])> + '_ {
        let deformation = self.vertex_deformation();
        self.ray_triangle_indices().map(move |(vertex, response)| {
            let points = deformation.deform::<false>(vertex, *self.mesh.triangle_at(vertex));
            (points.map(|v| v.position), response)
        })
    }

    /// World-space surface triangles in material order. Bake all posed
    /// vertex attributes before cutting an object into independent pieces.
    pub fn surface_triangles(
        &self,
    ) -> impl Iterator<Item = ([MeshVertex; 3], Option<&crate::scene3d::MeshMaterial>)> + '_ {
        let linear = self.world_linear();
        let normal = linear.try_inverse().map(|v| v.transpose());
        self.mesh
            .triangle_sections()
            .flat_map(move |(range, material)| {
                let deformation = self.vertex_deformation();
                range.step_by(3).map(move |vertex| {
                    let mut triangle =
                        deformation.deform::<true>(vertex, *self.mesh.triangle_at(vertex));
                    for point in &mut triangle {
                        point.position =
                            (self.transform.origin + linear * Vector3::from(point.position)).into();
                        if let Some(matrix) = normal {
                            let v = matrix * Vector3::from(point.normal);
                            if let Some(n) = v.try_normalize(1e-9) {
                                point.normal = n.into();
                            }
                        }
                    }
                    if self.is_reflected() {
                        triangle.swap(1, 2);
                    }
                    (triangle, material)
                })
            })
    }
    /// Solid collision geometry in world coordinates, deformed by the
    /// same skin, morph and instance transform as picking.
    pub fn collision_triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        self.posed_triangles().take(if self.collision_enabled() {
            usize::MAX
        } else {
            0
        })
    }
    pub fn collision_enabled(&self) -> bool {
        self.collidable && !self.trigger
    }
    pub(crate) fn posed_triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        let deformation = self.vertex_deformation();
        self.mesh
            .triangle_sections()
            .flat_map(|(range, _)| range.step_by(3))
            .map(move |vertex| {
                let mut points = deformation
                    .deform::<false>(vertex, *self.mesh.triangle_at(vertex))
                    .map(|vertex| {
                        (self.transform.origin
                            + self.world_linear() * Vector3::from(vertex.position))
                        .into()
                    });
                if self.is_reflected() {
                    points.swap(1, 2);
                }
                points
            })
    }

    pub(in crate::scene3d) fn anchored_triangle_position(
        &self,
        vertex: usize,
        positions: [[f32; 3]; 3],
        [a, b, c]: [f32; 3],
    ) -> Option<Point3D> {
        let base: [MeshVertex; 3] = self
            .mesh
            .vertices()
            .get(vertex..vertex.checked_add(3)?)?
            .try_into()
            .ok()?;
        if base.map(|v| v.position) != positions
            || !self
                .mesh
                .triangle_sections()
                .any(|(range, _)| range.contains(&vertex))
        {
            return None;
        }
        let [va, vb, vc] = self.vertex_deformation().deform::<false>(vertex, base);
        let local = Vector3::from(va.position) * a
            + Vector3::from(vb.position) * b
            + Vector3::from(vc.position) * c;
        let world = self.transform.origin + self.world_linear() * local;
        world
            .iter()
            .all(|coordinate| coordinate.is_finite())
            .then(|| Point3D::new(world.x.into(), world.y.into(), world.z.into()))
    }
}

pub(in crate::scene3d::object) struct VertexDeformation<'a> {
    pub(super) skin: Option<(&'a SkinPose, &'a [MeshInfluence])>,
    pub(super) morph: Option<(&'a MorphPose, &'a MorphGeometry)>,
    pub(super) blend: Option<ModelBlendPose>,
}

impl VertexDeformation<'_> {
    pub(in crate::scene3d::object) fn is_deformed(&self) -> bool {
        self.skin.is_some() || self.morph.is_some() || self.blend.is_some()
    }

    pub(in crate::scene3d::object) fn moves_positions(&self) -> bool {
        self.skin.is_some()
            || self.blend.is_some()
            || self.morph.is_some_and(|(pose, _)| pose.moves_positions())
    }

    pub(in crate::scene3d::object) fn material_vertices<const N: usize>(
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

    pub(in crate::scene3d::object) fn deform<const NORMALS: bool>(
        &self,
        vertex: usize,
        triangle: [MeshVertex; 3],
    ) -> [MeshVertex; 3] {
        let triangle = self.deform_vertices::<NORMALS, 3>(vertex, triangle);
        self.blend.map_or(triangle, |blend| {
            blend.deform::<NORMALS>((vertex / 3) as u32, triangle)
        })
    }

    pub(in crate::scene3d::object) fn deform_vertices<const NORMALS: bool, const N: usize>(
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

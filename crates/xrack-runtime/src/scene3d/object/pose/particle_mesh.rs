//! Baking a posed scene object into a particle prototype mesh.

use nalgebra::{Matrix3, Vector3};
use std::sync::Arc;

use super::{SceneObject, VertexDeformation};
use crate::scene3d::{Mesh3D, MeshPbr, MeshTangent, MeshTopology, MeshVertex};

impl SceneObject {
    pub(crate) fn particle_prototype(&self) -> Option<Mesh3D> {
        let pose = self.vertex_deformation();
        if self.transform.linear == Matrix3::identity()
            && self.transform.origin == Vector3::zeros()
            && !pose.is_deformed()
        {
            return self.mesh.clone().with_particle_tint(self.color);
        }
        let mesh = self.mesh.material_source()?;
        let mut vertices = Vec::with_capacity(self.mesh.vertices().len());
        let normal_transform = self.transform.inverse.transpose();
        let mut triangle_bases = Vec::new();
        let mut parts = Mesh3D::Imported(mesh.clone()).parts().to_vec();
        let mut push = |mut vertex: MeshVertex| {
            vertex.position = (self.transform.origin
                + self.transform.linear * Vector3::from(vertex.position))
            .into();
            let normal = normal_transform * Vector3::from(vertex.normal);
            vertex.normal = normal.try_normalize(1e-12).unwrap_or(Vector3::y()).into();
            vertices.push(vertex);
        };
        for part in &parts {
            if part.topology != MeshTopology::Triangles {
                for vertex in part.vertices.clone() {
                    let [posed] =
                        pose.deform_vertices::<true, 1>(vertex, [self.mesh.vertices()[vertex]]);
                    push(posed);
                }
                continue;
            }
            for vertex in part.vertices.clone().step_by(3) {
                let triangle = *self.mesh.triangle_at(vertex);
                let vertices_in_pose = if let Some(blend) = pose.blend
                    && !self.mesh.tangents().is_empty()
                {
                    let (deformed, basis) =
                        blend.deform_with_basis::<true, true>((vertex / 3) as u32, triangle);
                    triangle_bases.push(basis);
                    deformed
                } else {
                    pose.deform::<true>(vertex, triangle)
                };
                vertices_in_pose.into_iter().for_each(&mut push);
            }
        }
        let (mut tangents, mut binormals) =
            self.bake_particle_tangent_frame(&pose, &triangle_bases);
        if self.is_reflected() {
            for range in parts
                .iter()
                .filter(|part| part.topology == MeshTopology::Triangles)
                .map(|part| part.vertices.clone())
            {
                for triangle in vertices[range.clone()].as_chunks_mut::<3>().0 {
                    triangle.swap(1, 2);
                }
                if let Some(tangents) = tangents.get_mut(range.clone()) {
                    for triangle in tangents.as_chunks_mut::<3>().0 {
                        triangle.swap(1, 2);
                    }
                }
                if let Some(binormals) = binormals.get_mut(range) {
                    for triangle in binormals.as_chunks_mut::<3>().0 {
                        triangle.swap(1, 2);
                    }
                }
            }
        }
        for part in &mut parts {
            let material = &mesh.materials[part.material];
            if material.pbr.as_ref().and_then(MeshPbr::volume).is_some() {
                let previous = material
                    .volume_inverse(part.volume_inverse)
                    .map_or_else(Matrix3::identity, |rows| {
                        Matrix3::from_fn(|r, c| rows[r][c])
                    });
                let inverse = previous * self.transform.inverse;
                part.volume_inverse = Some(std::array::from_fn(|r| {
                    std::array::from_fn(|c| inverse[(r, c)])
                }));
            }
        }
        let mut materials = mesh.materials.clone();
        if materials.iter().any(|material| {
            material
                .pbr
                .as_ref()
                .and_then(MeshPbr::volume)
                .is_some_and(|volume| volume.thickness_in_prepared_space)
        }) {
            // The prepared model was baked again as a particle prototype.
            // Its parts now carry the resolved optical basis.
            for material in Arc::make_mut(&mut materials) {
                if let Some(volume) = material
                    .pbr
                    .as_mut()
                    .and_then(|pbr| pbr.transmission.as_deref_mut())
                    .and_then(|term| term.volume.as_deref_mut())
                {
                    volume.thickness_in_prepared_space = false;
                }
            }
        }
        Mesh3D::imported_shared(vertices, tangents, parts, materials)
            .ok()?
            .with_material_slots(mesh.material_slots.clone())?
            .with_particle_basis(binormals, mesh)?
            .with_particle_tint(self.color)
    }

    fn bake_particle_tangent_frame(
        &self,
        pose: &VertexDeformation<'_>,
        triangle_bases: &[Option<(Matrix3<f32>, bool)>],
    ) -> (Vec<MeshTangent>, Vec<MeshTangent>) {
        let tangents = self.mesh.tangents();
        let binormals = self.mesh.binormals();
        let explicit = !binormals.is_empty()
            || pose
                .morph
                .is_some_and(|(_, geometry)| geometry.has_binormals());
        let mut baked_tangents = Vec::with_capacity(tangents.len());
        let mut baked_binormals = Vec::with_capacity(if explicit { tangents.len() } else { 0 });
        for destination in 0..tangents.len() {
            let basis = triangle_bases.get(destination / 3).copied().flatten();
            let reflected = basis.is_some_and(|(_, reflected)| reflected);
            let corner = destination % 3;
            let index = if reflected && corner != 0 {
                destination - corner + 3 - corner
            } else {
                destination
            };
            let [x, y, z, original_sign] = tangents[index];
            let tangent = Vector3::new(f32::from(x), f32::from(y), f32::from(z)) / 32767.0;
            let (tangent_delta, binormal_delta) = pose
                .morph
                .map(|(pose, geometry)| geometry.frame_displacement(index, &pose.weights))
                .unwrap_or_default();
            let skin = pose
                .skin
                .and_then(|(pose, influences)| influences[index].deformation_rows(&pose.palette))
                .map(|rows| Matrix3::from_fn(|row, col| rows[row][col]));
            let mirrored = self.is_reflected()
                ^ reflected
                ^ skin.is_some_and(|linear| linear.determinant() < 0.);
            let local = basis.map(|(linear, _)| linear).or(skin);
            let transform = local.map_or(self.transform.linear, |linear| {
                self.transform.linear * linear
            });
            let sign = if mirrored {
                original_sign.saturating_neg()
            } else {
                original_sign
            };
            baked_tangents.push(pack_direction(transform * (tangent + tangent_delta), sign));
            if explicit {
                let rest = if let Some([x, y, z, _]) = binormals.get(index).copied() {
                    Vector3::new(f32::from(x), f32::from(y), f32::from(z)) / 32767.0
                } else {
                    let normal = Vector3::from(self.mesh.vertices()[index].normal);
                    (normal.cross(&tangent))
                        .try_normalize(1e-8)
                        .unwrap_or_default()
                        * (f32::from(original_sign) / 32767.0)
                };
                baked_binormals.push(pack_direction(transform * (rest + binormal_delta), 0));
            }
        }
        (baked_tangents, baked_binormals)
    }
}

fn pack_direction(direction: Vector3<f32>, fourth: i16) -> MeshTangent {
    let Some(direction) = direction.try_normalize(1e-12) else {
        return [0; 4];
    };
    let [x, y, z] =
        [direction.x, direction.y, direction.z].map(|axis| (axis * 32767.0).round() as i16);
    [x, y, z, fourth]
}

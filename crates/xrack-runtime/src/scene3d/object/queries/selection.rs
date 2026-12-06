//! Rectangle selection against the camera frustum.

use nalgebra::Vector3;

use super::super::SceneObject;
use crate::scene3d::{
    Mesh3D, MeshCullMode, MeshMaterial, SceneCamera, effect::CaptureRenderables,
    visibility::Frustum,
};

impl SceneObject {
    pub(crate) fn intersects_selection(
        &self,
        camera: &SceneCamera,
        region: &Frustum,
        planes: u16,
        renderables: CaptureRenderables,
    ) -> bool {
        if !renderables.includes_3d()
            || !self.pickable
            || !self.mesh.has_triangle_surface()
            || self.color.0 as u8 == 0
                && matches!(&self.mesh, Mesh3D::Imported(mesh) if mesh.instance_blended)
        {
            return false;
        }
        let test_faces = !renderables.includes(true)
            || !renderables.includes(false)
            || matches!(&self.mesh, Mesh3D::Imported(mesh)
                if mesh.has_face_culling || mesh.materials.iter().any(|material| !material.is_visible()));
        if planes == 0 && !test_faces {
            return true;
        }
        let pose = self.vertex_deformation();
        let intersects = |vertex, material: Option<&MeshMaterial>, planes| {
            if !renderables.includes(material.is_some_and(MeshMaterial::is_blended))
                || material.is_some_and(|material| !material.is_visible())
            {
                return false;
            }
            let vertices = pose.deform::<false>(vertex, *self.mesh.triangle_at(vertex));
            let points = vertices.map(|vertex| {
                self.transform.linear * Vector3::from(vertex.position) + self.transform.origin
            });
            let cull = material.map_or(MeshCullMode::None, |material| material.cull_mode);
            if cull != MeshCullMode::None {
                let [a, b, c] = points;
                let facing = (b - a).cross(&(c - a)).dot(&camera.toward_viewer(a));
                if facing == 0.0 || !cull.accepts((facing > 0.0) ^ self.is_reflected()) {
                    return false;
                }
            }
            region.triangle_intersects(points.map(Into::into), planes)
        };
        if !pose.moves_positions()
            && let Some(tree) = self.mesh.pick_tree()
        {
            tree.intersects_selection(
                region,
                self.transform_rows(),
                planes,
                test_faces,
                |triangle, planes| {
                    let material = self
                        .mesh
                        .parts()
                        .get(triangle.part as usize)
                        .map(|part| &self.mesh.materials()[part.material]);
                    intersects(triangle.vertex as usize, material, planes)
                },
            )
        } else {
            self.mesh.triangle_sections().any(|(range, material)| {
                range
                    .step_by(3)
                    .any(|vertex| intersects(vertex, material, planes))
            })
        }
    }
}

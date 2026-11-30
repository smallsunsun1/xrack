//! Posed bounds centers for depth-sorted transparent mesh parts.

use super::SceneObject;
use crate::scene3d::{Mesh3D, MeshTopology, MeshVertex};

impl SceneObject {
    pub(in crate::scene3d::object) fn update_styled_blend_centers(&mut self, inherit: bool) {
        let Mesh3D::Imported(mesh) = &self.mesh else {
            return;
        };
        if (inherit && mesh.authored.is_none())
            || self.mesh.blended_parts().is_empty()
            || self.skin.is_none() && self.morph.is_none()
        {
            return;
        }
        let inherited = self
            .skin
            .as_ref()
            .map(|skin| skin.blended_parts.as_slice())
            .or_else(|| {
                self.morph
                    .as_ref()
                    .map(|morph| morph.blended_parts.as_slice())
            })
            .unwrap_or_default();
        if inherit
            && inherited.iter().map(|(index, _)| index).eq(self
                .mesh
                .blended_parts()
                .iter()
                .map(|(index, _)| index))
        {
            self.styled_blend_centers = None;
            return;
        }
        let pose = self.vertex_deformation();
        self.styled_blend_centers = Some(
            self.mesh
                .blended_parts()
                .iter()
                .map(|&(index, _)| {
                    if inherit
                        && let Ok(old) = inherited.binary_search_by_key(&index, |(part, _)| *part)
                    {
                        return inherited[old];
                    }
                    let mut min = [f32::INFINITY; 3];
                    let mut max = [f32::NEG_INFINITY; 3];
                    let part = &self.mesh.parts()[index];
                    let mut include = |vertex: MeshVertex| {
                        for axis in 0..3 {
                            min[axis] = min[axis].min(vertex.position[axis]);
                            max[axis] = max[axis].max(vertex.position[axis]);
                        }
                    };
                    if part.topology == MeshTopology::Triangles {
                        for vertex in part.vertices.clone().step_by(3) {
                            for vertex in
                                pose.deform::<false>(vertex, *self.mesh.triangle_at(vertex))
                            {
                                include(vertex);
                            }
                        }
                    } else {
                        for vertex in part.vertices.clone() {
                            include(
                                pose.deform_vertices::<false, 1>(
                                    vertex,
                                    [self.mesh.vertices()[vertex]],
                                )[0],
                            );
                        }
                    }
                    (
                        index,
                        std::array::from_fn(|axis| f32::midpoint(min[axis], max[axis])),
                    )
                })
                .collect(),
        );
    }

    pub fn blended_parts(&self) -> &[(usize, [f32; 3])] {
        if let Some(centers) = &self.styled_blend_centers {
            centers
        } else if self.mesh.blended_parts().is_empty() {
            &[]
        } else if let Some(skin) = &self.skin {
            &skin.blended_parts
        } else if let Some(morph) = &self.morph {
            &morph.blended_parts
        } else {
            self.mesh.blended_parts()
        }
    }
}

//! Local mesh bounds and cached triangle and screen-space acceleration trees.

use std::sync::{Arc, OnceLock};

use super::{Mesh3D, MeshGeometry};
use crate::scene3d::{
    mesh::material::{MeshPart, MeshTopology},
    pick::{MIN_BVH_TRIANGLES, PickTree},
    screen_pick::RasterTree,
};

impl MeshGeometry {
    fn pick_tree(&self) -> &PickTree {
        self.pick_tree
            .get_or_init(|| Arc::new(PickTree::new(&self.vertices, &self.parts)))
    }
}

impl Mesh3D {
    pub(crate) fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        match self {
            Self::Box => ([-0.5; 3], [0.5; 3]),
            Self::Sphere => ([-1.0; 3], [1.0; 3]),
            Self::Imported(mesh) => {
                let rest = (mesh.min, mesh.max);
                mesh.model_blend
                    .as_deref()
                    .map_or(rest, |pose| pose.bounds(rest))
            }
        }
    }

    pub(in crate::scene3d) fn pick_tree(&self) -> Option<&PickTree> {
        if self.model_blend().is_some() {
            return None;
        }
        match self {
            Self::Imported(mesh)
                if mesh.vertices.len() / 3 >= MIN_BVH_TRIANGLES && self.has_triangle_surface() =>
            {
                Some(mesh.pick_tree())
            }
            Self::Sphere => {
                static TREE: OnceLock<PickTree> = OnceLock::new();
                Some(TREE.get_or_init(|| {
                    let vertices = self.vertices();
                    PickTree::new(
                        vertices,
                        &[MeshPart {
                            lighting: Default::default(),
                            topology: MeshTopology::Triangles,
                            vertices: 0..vertices.len(),
                            material: 0,
                            volume_inverse: None,
                        }],
                    )
                }))
            }
            _ => None,
        }
    }

    pub(in crate::scene3d) fn raster_size(&self) -> f32 {
        match self {
            Self::Imported(mesh) => mesh.raster_size,
            _ => 0.0,
        }
    }

    pub(in crate::scene3d) fn raster_tree(&self) -> Option<&RasterTree> {
        let Self::Imported(mesh) = self else {
            return None;
        };
        if mesh.raster_size == 0.0 || mesh.vertices.len() < MIN_BVH_TRIANGLES {
            return None;
        }
        Some(
            mesh.raster_tree
                .get_or_init(|| Arc::new(RasterTree::new(&mesh.vertices, &mesh.parts))),
        )
    }
}

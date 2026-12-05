//! Cached GPU draw indices and render pass coverage.

use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};

use super::{Mesh3D, MeshData};
use crate::scene3d::mesh::{indices::MeshDrawIndices, material::MeshTopology};

impl Mesh3D {
    /// Prepare reusable draw indices without changing the triangle data used for picking.
    #[doc(hidden)]
    pub fn draw_indices(&self) -> Option<&MeshDrawIndices> {
        if self.model_blend().is_some() {
            return None;
        }
        static SPHERE: OnceLock<Option<MeshDrawIndices>> = OnceLock::new();
        let slot = match self {
            Self::Sphere => &SPHERE,
            Self::Imported(mesh) => mesh.streams.draw_indices.as_deref()?,
            Self::Box => return None,
        };
        slot.get_or_init(|| {
            MeshDrawIndices::prepare(
                self.vertices(),
                self.tangents(),
                self.binormals(),
                self.lightmap_uvs(),
                self.influences(),
                self.morph_geometry(),
            )
        })
        .as_ref()
    }

    /// Work still needed to populate the CPU draw-index cache.
    #[doc(hidden)]
    pub fn pending_index_vertices(&self) -> usize {
        let Self::Imported(mesh) = self else {
            return 0;
        };
        if mesh.model_blend.is_some()
            || !mesh
                .streams
                .draw_indices
                .as_deref()
                .is_some_and(|slot| slot.get().is_none())
        {
            return 0;
        }
        mesh.streams.vertices.len()
    }

    pub fn transmission_blur(&self) -> Option<f32> {
        match self {
            Self::Imported(mesh) => mesh.transmission_blur,
            _ => None,
        }
    }

    pub fn has_volume(&self) -> bool {
        matches!(self, Self::Imported(mesh) if mesh.has_volume)
    }

    pub fn has_depth_writing_transmission(&self) -> bool {
        matches!(self, Self::Imported(mesh) if mesh.has_depth_writing_transmission)
    }

    #[doc(hidden)]
    pub fn shader_displacement(&self) -> f32 {
        match self {
            Self::Imported(mesh) => mesh.shader_displacement,
            _ => 0.0,
        }
    }

    /// Geometry and material state used by the scene's depth-only passes.
    #[doc(hidden)]
    pub fn same_shadow_mesh(&self, other: &Self) -> bool {
        self == other
            || match (self, other) {
                (Self::Imported(a), Self::Imported(b)) => {
                    Arc::ptr_eq(a.vertex_streams(), b.vertex_streams())
                        && a.model_blend == b.model_blend
                        && a.parts.len() == b.parts.len()
                        && a.parts.iter().zip(&b.parts).all(|(left, right)| {
                            let before = &a.materials[left.material];
                            let after = &b.materials[right.material];
                            let same_size = match left.topology {
                                MeshTopology::Triangles => true,
                                MeshTopology::Points => before.point_size == after.point_size,
                                MeshTopology::Lines => before.line_width == after.line_width,
                            };
                            left.vertices == right.vertices
                                && left.topology == right.topology
                                && same_size
                                && before.same_shadow_surface(after)
                        })
                }
                _ => false,
            }
    }

    #[doc(hidden)]
    pub fn has_auxiliary_depth(&self) -> bool {
        match self {
            Self::Imported(mesh) => mesh.has_auxiliary_depth,
            _ => true,
        }
    }

    #[doc(hidden)]
    pub fn has_opaque_depth_prepass(&self) -> bool {
        match self {
            Self::Imported(mesh) => mesh.has_opaque_depth_prepass,
            _ => true,
        }
    }

    #[doc(hidden)]
    pub fn depth_participation(&self) -> ([bool; 2], bool) {
        match self {
            Self::Imported(mesh) => (mesh.depth_prepasses, mesh.blended_depth),
            _ => ([false; 2], false),
        }
    }

    pub fn has_opaque_parts(&self) -> bool {
        match self {
            Self::Imported(mesh) => mesh.has_opaque_parts,
            _ => true,
        }
    }

    /// Model-space bounds centers of all draw parts, in source order.
    #[doc(hidden)]
    pub fn part_centers(&self) -> &[[f32; 3]] {
        match self {
            Self::Imported(mesh) => &mesh.part_centers,
            Self::Box | Self::Sphere => &[[0.0; 3]],
        }
    }

    /// Model-space bounds centers of the blend parts, in source order.
    pub fn blended_parts(&self) -> &[(usize, [f32; 3])] {
        match self {
            Self::Imported(mesh) => &mesh.blended_parts,
            _ => &[],
        }
    }
}

impl MeshData {
    #[doc(hidden)]
    pub fn wide_points(&self) -> Option<&Arc<[Range<usize>]>> {
        self.wide_points.as_ref()
    }

    #[doc(hidden)]
    pub fn wide_lines(&self) -> Option<&Arc<[Range<usize>]>> {
        self.wide_lines.as_ref()
    }
}

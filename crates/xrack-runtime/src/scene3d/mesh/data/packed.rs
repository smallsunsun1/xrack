//! Decode the packed mesh buffers embedded by the AOT resource compiler.

use super::{MAX_IMPORTED_VERTICES, Mesh3D, MeshVertex};
use crate::scene3d::mesh::material::{MeshMaterial, MeshPart};

impl Mesh3D {
    /// Read the compact triangle data emitted by the AOT resource compiler.
    #[doc(hidden)]
    pub fn from_packed(
        bytes: &[u8],
        tangent_bytes: &[u8],
        parts: Vec<MeshPart>,
        materials: Vec<MeshMaterial>,
    ) -> Option<Self> {
        if !bytes.len().is_multiple_of(MeshVertex::STRIDE)
            || bytes.len() / MeshVertex::STRIDE > MAX_IMPORTED_VERTICES
            || !tangent_bytes.len().is_multiple_of(8)
            || tangent_bytes.len() / 8 > MAX_IMPORTED_VERTICES
        {
            return None;
        }
        let vertices = bytes
            .as_chunks::<{ MeshVertex::STRIDE }>()
            .0
            .iter()
            .map(|row| {
                let [x, y, z, nx, ny, nz, u, v, r, g, b, a, u1, v1] = row.as_chunks::<4>().0 else {
                    unreachable!()
                };
                MeshVertex {
                    position: [*x, *y, *z].map(f32::from_le_bytes),
                    normal: [*nx, *ny, *nz].map(f32::from_le_bytes),
                    uv: [*u, *v].map(f32::from_le_bytes),
                    uv1: [*u1, *v1].map(f32::from_le_bytes),
                    color: [*r, *g, *b, *a].map(f32::from_le_bytes),
                }
            })
            .collect();
        let tangents = tangent_bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|bytes| {
                let [x, y, z, w] = bytes.as_chunks::<2>().0 else {
                    unreachable!()
                };
                [*x, *y, *z, *w].map(i16::from_le_bytes)
            })
            .collect();
        Self::imported(vertices, tangents, parts, materials).ok()
    }
}

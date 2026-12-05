//! Validation of imported mesh vertices, parts, and materials.

use nalgebra::Vector3;
use std::sync::{Arc, OnceLock};

use super::{
    MAX_IMPORTED_VERTICES, Mesh3D, MeshData, MeshGeometry, MeshTangent, MeshVertex,
    MeshVertexStreams,
};
use crate::scene3d::mesh::{
    indices::MIN_INDEXED_VERTICES,
    material::{MeshMaterial, MeshPart, MeshPbr},
};

impl Mesh3D {
    pub fn imported(
        vertices: Vec<MeshVertex>,
        tangents: Vec<MeshTangent>,
        parts: Vec<MeshPart>,
        materials: Vec<MeshMaterial>,
    ) -> Result<Self, &'static str> {
        Self::imported_shared(vertices, tangents, parts, materials.into())
    }

    #[doc(hidden)]
    pub fn imported_shared(
        vertices: Vec<MeshVertex>,
        tangents: Vec<MeshTangent>,
        parts: Vec<MeshPart>,
        materials: Arc<[MeshMaterial]>,
    ) -> Result<Self, &'static str> {
        if !(1..=MAX_IMPORTED_VERTICES).contains(&vertices.len()) {
            return Err("mesh must contain vertices within the vertex limit");
        }
        let mut end = 0;
        for part in &parts {
            if part.vertices.start != end
                || part.vertices.is_empty()
                || !part
                    .vertices
                    .len()
                    .is_multiple_of(part.topology.vertices_per_primitive())
                || part.material >= materials.len()
            {
                return Err(
                    "mesh parts must cover contiguous complete primitives with valid materials",
                );
            }
            end = part.vertices.end;
        }
        if end != vertices.len() {
            return Err("mesh parts do not cover the vertex buffer");
        }
        let needs_tangents = parts.iter().any(|part| {
            part.topology == crate::scene3d::MeshTopology::Triangles
                && materials[part.material]
                    .pbr
                    .as_ref()
                    .and_then(MeshPbr::tangent_normal_map)
                    .is_some()
        });
        if (needs_tangents || !tangents.is_empty()) && tangents.len() != vertices.len() {
            return Err("mesh tangent data does not match the vertex buffer");
        }
        if materials.iter().any(|material| {
            !material.point_size.is_finite()
                || material.point_size < 1.0
                || !material.line_width.is_finite()
                || material.line_width < 1.0
                || !(0.0..=1.0).contains(&material.opacity)
                || material
                    .opacity_texture
                    .as_ref()
                    .is_some_and(|texture| !texture.is_valid())
                || !material
                    .base_color
                    .iter()
                    .all(|channel| (0.0..=1.0).contains(channel))
                || material
                    .alpha_mode
                    .cutoff()
                    .is_some_and(|alpha| !alpha.is_finite() || alpha < 0.0)
                || material
                    .base_texture
                    .as_ref()
                    .is_some_and(|texture| !texture.is_valid())
                || material.pbr.as_ref().is_some_and(|pbr| !pbr.is_valid())
        }) {
            return Err("mesh contains an invalid material factor");
        }
        if parts
            .iter()
            .filter_map(|part| part.volume_inverse)
            .flat_map(|inverse| inverse.into_iter().flatten())
            .any(|value| !value.is_finite())
        {
            return Err("invalid mesh volume transform");
        }
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let mut part_centers = Vec::with_capacity(parts.len());
        for part in &parts {
            let mut low = [f32::INFINITY; 3];
            let mut high = [f32::NEG_INFINITY; 3];
            for vertex in &vertices[part.vertices.clone()] {
                if !vertex
                    .position
                    .into_iter()
                    .chain(vertex.normal)
                    .chain(vertex.uv)
                    .chain(vertex.uv1)
                    .all(f32::is_finite)
                    || !vertex
                        .color
                        .iter()
                        .all(|channel| (0.0..=1.0).contains(channel))
                    || Vector3::from(vertex.normal).norm_squared() < 1e-8
                {
                    return Err("mesh contains an invalid position or normal");
                }
                for axis in 0..3 {
                    low[axis] = low[axis].min(vertex.position[axis]);
                    high[axis] = high[axis].max(vertex.position[axis]);
                }
            }
            for axis in 0..3 {
                min[axis] = min[axis].min(low[axis]);
                max[axis] = max[axis].max(high[axis]);
            }
            part_centers.push(std::array::from_fn(|axis| {
                f32::midpoint(low[axis], high[axis])
            }));
        }
        let geometry = Arc::new(MeshGeometry {
            streams: Arc::new(MeshVertexStreams {
                draw_indices: (vertices.len() >= MIN_INDEXED_VERTICES).then(Box::default),
                vertices,
                tangents,
                binormals: Vec::new(),
                lightmap_uv: Vec::new(),
            }),
            parts,
            part_centers,
            volume_bases: Arc::from([]),
            volume_sections: OnceLock::new(),
            lightmap_min_size: 0,
            min,
            max,
            skin: None,
            morph: None,
            heightfield: None,
            node_catalog: None,
            pick_tree: OnceLock::new(),
            raster_tree: OnceLock::new(),
            primitive: None,
            authored_tangents: false,
        });
        Ok(Self::Imported(Arc::new(MeshData::with_materials(
            geometry, materials, None,
        ))))
    }
}

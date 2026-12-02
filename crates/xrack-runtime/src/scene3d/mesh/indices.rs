//! Compact GPU draw data for triangle meshes.
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
};

use crate::scene3d::{MeshInfluence, MeshTangent, MeshVertex, MorphDelta, MorphGeometry};

use super::morph::MorphAttributes;

pub(crate) const MIN_INDEXED_VERTICES: usize = 64;
const MIN_SAVED_BYTES: usize = 256;

/// Source rows for compact attribute buffers and elements in original triangle order.
#[doc(hidden)]
#[derive(Debug)]
pub struct MeshDrawIndices {
    pub rows: Box<[u32]>,
    pub elements: MeshIndexElements,
}

#[doc(hidden)]
#[derive(Debug)]
pub enum MeshIndexElements {
    U16(Box<[u16]>),
    U32(Box<[u32]>),
}

struct VertexKey<'a> {
    vertex: &'a MeshVertex,
    tangent: Option<&'a MeshTangent>,
    binormal: Option<&'a MeshTangent>,
    lightmap_uv: Option<&'a [f32; 2]>,
    influence: Option<&'a MeshInfluence>,
    deltas: &'a [MorphDelta],
    attributes: &'a [MorphAttributes],
}

impl VertexKey<'_> {
    fn attribute_words(&self) -> [u32; MeshVertex::STRIDE / 4] {
        let [x, y, z] = self.vertex.position;
        let [nx, ny, nz] = self.vertex.normal;
        let [u, v] = self.vertex.uv;
        let [u1, v1] = self.vertex.uv1;
        let [r, g, b, a] = self.vertex.color;
        [x, y, z, nx, ny, nz, u, v, u1, v1, r, g, b, a].map(f32::to_bits)
    }

    fn lightmap_words(&self) -> Option<[u32; 2]> {
        self.lightmap_uv.map(|uv| uv.map(f32::to_bits))
    }

    fn influence_bytes(&self) -> Option<[u8; MeshInfluence::STRIDE]> {
        self.influence.copied().map(MeshInfluence::packed)
    }
}

impl Hash for VertexKey<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Hash the fixed vertex record in one write. SipHash still protects
        // the dictionary for externally supplied geometry.
        u32::hash_slice(&self.attribute_words(), state);
        self.lightmap_words().hash(state);
        self.tangent.hash(state);
        self.binormal.hash(state);
        self.influence_bytes().hash(state);
        self.deltas.len().hash(state);
        self.deltas
            .iter()
            .for_each(|delta| delta.words().hash(state));
        self.attributes
            .iter()
            .for_each(|delta| delta.words().hash(state));
    }
}

impl PartialEq for VertexKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.attribute_words() == other.attribute_words()
            && self.lightmap_words() == other.lightmap_words()
            && self.tangent == other.tangent
            && self.binormal == other.binormal
            && self.influence_bytes() == other.influence_bytes()
            && self
                .deltas
                .iter()
                .map(MorphDelta::words)
                .eq(other.deltas.iter().map(MorphDelta::words))
            && self
                .attributes
                .iter()
                .map(MorphAttributes::words)
                .eq(other.attributes.iter().map(MorphAttributes::words))
    }
}

impl Eq for VertexKey<'_> {}

impl MeshDrawIndices {
    pub(crate) fn prepare(
        vertices: &[MeshVertex],
        tangents: &[MeshTangent],
        binormals: &[MeshTangent],
        lightmap_uv: &[[f32; 2]],
        influences: Option<&[MeshInfluence]>,
        morph: Option<&MorphGeometry>,
    ) -> Option<Self> {
        if vertices.len() < MIN_INDEXED_VERTICES {
            return None;
        }
        let estimated_unique = vertices.len() / 3;
        let mut unique = HashMap::with_capacity(estimated_unique);
        let mut rows = Vec::with_capacity(estimated_unique);
        let mut elements = Vec::with_capacity(vertices.len());
        for (row, vertex) in vertices.iter().enumerate() {
            let key = VertexKey {
                vertex,
                tangent: tangents.get(row),
                binormal: binormals.get(row),
                lightmap_uv: lightmap_uv.get(row),
                influence: influences.map(|weights| &weights[row]),
                deltas: morph.map_or(&[], |morph| morph.vertex(row)),
                attributes: morph.map_or(&[], |morph| morph.vertex_attributes(row)),
            };
            let index = *unique.entry(key).or_insert_with(|| {
                let index = rows.len() as u32;
                rows.push(row as u32);
                index
            });
            elements.push(index);
        }
        let compact_short = rows.len() <= usize::from(u16::MAX) + 1;
        // Lightmap coordinates are uploaded only when a draw needs them.
        let vertex_stride = MeshVertex::STRIDE
            + if tangents.is_empty() {
                0
            } else {
                size_of::<MeshTangent>()
            }
            + usize::from(!binormals.is_empty()) * size_of::<MeshTangent>()
            + influences.map_or(0, |_| MeshInfluence::STRIDE);
        let removed_morph_bytes = morph.map_or(0, |morph| {
            let retained_deltas: usize = rows
                .iter()
                .map(|&row| morph.vertex(row as usize).len())
                .sum();
            (morph.delta_count() - retained_deltas) * morph.record_words() * size_of::<u32>()
                + (vertices.len() - rows.len()) * size_of::<u32>()
        });
        let removed = (vertices.len() - rows.len()) * vertex_stride + removed_morph_bytes;
        let index_bytes = elements.len()
            * if compact_short {
                size_of::<u16>()
            } else {
                size_of::<u32>()
            };
        if removed < index_bytes + MIN_SAVED_BYTES {
            return None;
        }
        let elements = if compact_short {
            MeshIndexElements::U16(elements.into_iter().map(|index| index as u16).collect())
        } else {
            MeshIndexElements::U32(elements.into_boxed_slice())
        };
        Some(Self {
            rows: rows.into_boxed_slice(),
            elements,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::mesh::primitives::vertex;

    #[test]
    fn indices_keep_morph_uv_and_color_seams_separate() {
        use super::super::morph::MorphTable;

        let point = vertex([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 2]);
        let vertices = vec![point; 72];
        let offsets = (0..=vertices.len() as u32).collect();
        let mut attributes = [MorphAttributes::default(); 3];
        attributes[1].uv1 = [0.25, 0.5];
        attributes[2].color[3] = -1.0;
        let geometry = MorphGeometry::new(
            1,
            Default::default(),
            MorphTable {
                offsets,
                deltas: vec![MorphDelta::default(); vertices.len()],
                attributes: attributes.repeat(24),
            },
            &vertices,
            std::iter::empty(),
        )
        .unwrap();
        let mesh =
            MeshDrawIndices::prepare(&vertices, &[], &[], &[], None, Some(&geometry)).unwrap();
        assert_eq!(&*mesh.rows, &[0, 1, 2]);
        let packed: Vec<_> = geometry.packed_draw_rows(&mesh.rows).collect();
        let stride = geometry.record_words();
        assert_eq!(&packed[..4], &[0, 1, 2, 3]);
        assert_eq!(
            &packed[4 + stride + 10..4 + 2 * stride],
            &attributes[1].words()
        );
        assert_eq!(&packed[4 + 2 * stride + 10..], &attributes[2].words());
    }

    #[test]
    fn indices_preserve_all_vertex_attributes_and_triangle_order() {
        let point = vertex([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 2]);
        let variant = MeshVertex {
            uv1: [0.4, 0.8],
            ..point
        };
        let vertices = [point, variant].repeat(60);
        let mut tangents = vec![[0, 0, 0, 32767]; vertices.len()];
        tangents[0][3] = -32767;
        let mut lightmap_uv = vec![[0.5, 0.5]; vertices.len()];
        lightmap_uv[1] = [1.0, 0.5];
        let mesh =
            MeshDrawIndices::prepare(&vertices, &tangents, &[], &lightmap_uv, None, None).unwrap();
        let MeshIndexElements::U16(elements) = mesh.elements else {
            panic!("four compact rows should use 16-bit indices");
        };
        assert_eq!(mesh.rows.len(), 4);
        assert_eq!(elements.len(), vertices.len());
        for (row, index) in elements.iter().copied().enumerate() {
            let index = mesh.rows[usize::from(index)] as usize;
            assert_eq!(vertices[row], vertices[index]);
            assert_eq!(tangents[row], tangents[index]);
            assert_eq!(lightmap_uv[row], lightmap_uv[index]);
        }
    }

    #[test]
    fn deformation_distinguishes_equal_vertices_and_packs_sparse_rows() {
        let point = vertex([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 2]);
        let vertices = vec![point; 96];
        let unchanged = MeshInfluence {
            joints: [0; 8],
            weights: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        };
        let different_joint = MeshInfluence {
            joints: [1, 0, 0, 0, 0, 0, 0, 0],
            ..unchanged
        };
        let influences = [unchanged, unchanged, different_joint, unchanged].repeat(24);
        let mut offsets = vec![0];
        let mut deltas = Vec::new();
        for row in 0..vertices.len() {
            match row % 4 {
                0 => {}
                other => deltas.push(MorphDelta {
                    target: u32::from(other == 3),
                    position: [0.25, 0.0, 0.0],
                    ..Default::default()
                }),
            }
            offsets.push(deltas.len() as u32);
        }
        let morph = MorphGeometry::new(
            2,
            Default::default(),
            super::super::morph::MorphTable {
                offsets,
                deltas,
                ..Default::default()
            },
            &vertices,
            std::iter::empty(),
        )
        .unwrap();
        let mesh =
            MeshDrawIndices::prepare(&vertices, &[], &[], &[], Some(&influences), Some(&morph))
                .unwrap();
        assert_eq!(&*mesh.rows, &[0, 1, 2, 3]);
        let MeshIndexElements::U16(elements) = mesh.elements else {
            panic!("four compact rows should use 16-bit indices");
        };
        assert_eq!(&*elements, &[0, 1, 2, 3].repeat(24));
        let packed = morph.packed_draw_rows(&mesh.rows).collect::<Vec<_>>();
        assert_eq!(&packed[..5], &[0, 0, 1, 2, 3]);
        assert_eq!(packed.len(), 35);
        assert_eq!(packed[5], 0);
        assert_eq!(packed[25], 1);
        assert_eq!(packed[26], 0.25f32.to_bits());
    }

    #[test]
    fn large_compact_streams_preserve_indices_above_u16_max() {
        let source: Vec<_> = (0..65_538)
            .map(|index| vertex([index as f32, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 2]))
            .collect();
        let mesh = MeshDrawIndices::prepare(&source.repeat(2), &[], &[], &[], None, None).unwrap();
        let MeshIndexElements::U32(elements) = mesh.elements else {
            panic!("large compact buffers need 32-bit indices");
        };
        assert_eq!(mesh.rows.len(), source.len());
        assert_eq!(elements[source.len() - 1], 65_537);
        assert_eq!(elements[source.len()], 0);
    }

    #[test]
    fn unique_geometry_retains_its_direct_vertex_stream() {
        let vertices: Vec<_> = (0..128)
            .map(|i| vertex([i as f32, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 2]))
            .collect();
        assert!(MeshDrawIndices::prepare(&vertices, &[], &[], &[], None, None).is_none());
    }

    #[test]
    fn savings_do_not_depend_on_uploading_optional_lightmap_uvs() {
        let mut vertices: Vec<_> = (0..89)
            .map(|i| vertex([i as f32, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 2]))
            .collect();
        vertices.resize(96, vertices[0]);
        let lightmap_uv = [[0.5; 2]; 96];
        assert!(MeshDrawIndices::prepare(&vertices, &[], &[], &lightmap_uv, None, None).is_none());
    }
}

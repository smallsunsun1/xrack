//! Reuse transformed vertices without changing the triangle-addressed storage
//! consumed by picking, voxelization, and shadow passes.
use super::*;
use std::collections::HashMap;

#[derive(PartialEq, Eq, Hash)]
struct Key {
    positions: [u32; 3],
    normal: [u32; 3],
    uv: [u32; 2],
    bones: [u32; 8],
    weights: [u32; 8],
    surface: u32,
}
impl Key {
    fn of(v: &Vertex, surface: u32) -> Self {
        Self {
            positions: v.position.map(f32::to_bits),
            normal: v.normal.map(f32::to_bits),
            uv: v.uv.map(f32::to_bits),
            bones: v.bones,
            weights: v.weights.map(f32::to_bits),
            surface,
        }
    }
}
pub(super) struct Indices {
    pub buffer: Buffer,
    pub unique: u32,
}
impl Indices {
    pub fn build(device: &Device, batch: &Batch, cat: &Catalog) -> Option<Self> {
        if cat.scene.meshlets || !cat.indexed {
            return None;
        }
        let mut bytes = Vec::with_capacity(cat.vertices * 4);
        let mut cache = HashMap::new();
        let mut unique = 0;
        let mut index = 0u32;
        for vertices in cat.geometry(batch) {
            // LOD and mesh boundaries are part of the vertex identity.
            cache.clear();
            for v in vertices {
                if cache.len() >= 4096 {
                    cache.clear();
                }
                let material = cat
                    .palette
                    .triangles
                    .get(index as usize / 3)
                    .copied()
                    .unwrap_or(0);
                let source = *cache.entry(Key::of(v, material)).or_insert_with(|| {
                    unique += 1;
                    index
                });
                bytes.extend_from_slice(&source.to_le_bytes());
                index += 1;
            }
        }
        if unique >= index {
            return None;
        }
        Some(Self {
            buffer: buffer(device, "Reusable skin vertices", &bytes, Use::INDEX),
            unique,
        })
    }
}

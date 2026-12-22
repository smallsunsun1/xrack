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
    pub format: wgpu::IndexFormat,
}
impl Indices {
    pub fn build(device: &Device, batch: &Batch, cat: &Catalog) -> Option<Self> {
        if cat.scene.meshlets || !cat.indexed {
            return None;
        }
        Self::collect(device, batch, cat, false, cat.vertices as u32)
    }

    /// Shadow vertices carry no UVs, normals or surface indices into the
    /// depth-only pipeline. Keep every influence, bit pattern and range
    /// boundary that can affect the light-space position.
    pub fn shadows(
        device: &Device,
        batch: &Batch,
        cat: &Catalog,
        color: Option<&Self>,
    ) -> Option<Self> {
        if !cat.use_depth_indices() {
            return None;
        }
        Self::collect(
            device,
            batch,
            cat,
            true,
            color.map_or(cat.vertices as u32, |i| i.unique),
        )
    }

    fn collect(
        device: &Device,
        batch: &Batch,
        cat: &Catalog,
        depth: bool,
        limit: u32,
    ) -> Option<Self> {
        let narrow = depth && cat.vertices <= 65536;
        let mut bytes = Vec::with_capacity(cat.vertices * if narrow { 2 } else { 4 });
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
                let mut key = Key::of(v, material);
                if depth {
                    key.normal = [0; 3];
                    key.uv = [0; 2];
                    key.surface = 0;
                }
                let source = *cache.entry(key).or_insert_with(|| {
                    unique += 1;
                    index
                });
                if narrow {
                    bytes.extend_from_slice(&(source as u16).to_le_bytes());
                } else {
                    bytes.extend_from_slice(&source.to_le_bytes());
                }
                index += 1;
            }
        }
        if unique >= limit {
            return None;
        }
        let name = if depth {
            "Shadow vertex indices"
        } else {
            "Reusable skin vertices"
        };
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        Some(Self {
            buffer: buffer(device, name, &bytes, Use::INDEX),
            format: if narrow {
                wgpu::IndexFormat::Uint16
            } else {
                wgpu::IndexFormat::Uint32
            },
            unique,
        })
    }
}

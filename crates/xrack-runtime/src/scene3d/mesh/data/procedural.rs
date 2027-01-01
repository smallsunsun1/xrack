//! Resolve authored parts into an immutable procedural mesh.
use super::{Mesh3D, MeshData, MeshGeometry};
use crate::scene3d::mesh::{
    authored::SceneMeshPart,
    material::{MeshMaterialSlot, MeshPart},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

impl Mesh3D {
    pub(crate) fn with_procedural_layout(&self, layout: &[SceneMeshPart]) -> Option<Self> {
        let Self::Imported(base) = self else {
            return None;
        };
        let material = base.materials.first()?;
        let topology = base.parts.first()?.topology;
        let mut part_centers = Vec::with_capacity(layout.len());
        let mut parts = Vec::with_capacity(layout.len());
        let mut slots = Vec::new();
        let mut indices = BTreeMap::<&str, usize>::new();
        for part in layout {
            let slot = *indices.entry(&part.name).or_insert_with(|| {
                let index = slots.len();
                slots.push(MeshMaterialSlot {
                    source_index: Some(index as u32),
                    name: Some(part.name.clone()),
                });
                index
            });
            let mut low = [f32::INFINITY; 3];
            let mut high = [f32::NEG_INFINITY; 3];
            for vertex in base.vertices.get(part.range.clone())? {
                for axis in 0..3 {
                    low[axis] = low[axis].min(vertex.position[axis]);
                    high[axis] = high[axis].max(vertex.position[axis]);
                }
            }
            part_centers.push(std::array::from_fn(|axis| {
                f32::midpoint(low[axis], high[axis])
            }));
            parts.push(MeshPart {
                lighting: Default::default(),
                topology,
                vertices: part.range.clone(),
                material: slot,
                volume_inverse: None,
            });
        }
        let geometry = Arc::new(MeshGeometry {
            parts,
            part_centers,
            volume_sections: OnceLock::new(),
            queries: Default::default(),
            ..(*base.geometry).clone()
        });
        let materials = vec![material.clone(); slots.len()].into();
        let mut mesh = MeshData::with_materials(geometry, materials, None);
        mesh.material_slots = slots.into();
        Some(Self::Imported(Arc::new(mesh)))
    }
}

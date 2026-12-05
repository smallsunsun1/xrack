//! Optional source coordinates for volume materials on baked mesh transforms.

use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};

use super::{MAX_IMPORTED_VERTICES, Mesh3D, MeshGeometry, MeshMaterial, MeshPart};
use crate::scene3d::MeshLighting;

/// A range sharing a nonidentity map back to the imported mesh coordinates.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct MeshVolumeBasis {
    pub vertices: Range<usize>,
    pub inverse: [[f32; 3]; 3],
}

impl MeshVolumeBasis {
    pub fn append(bases: &mut Vec<Self>, vertices: Range<usize>, inverse: [[f32; 3]; 3]) {
        if let Some(previous) = bases.last_mut()
            && previous.vertices.end == vertices.start
            && previous.inverse == inverse
        {
            previous.vertices.end = vertices.end;
        } else {
            bases.push(Self { vertices, inverse });
        }
    }
}

#[derive(Debug)]
pub(super) struct VolumeSection {
    part: MeshPart,
    center: [f32; 3],
}

pub(super) type VolumeSections = Arc<[Box<[VolumeSection]>]>;

impl Mesh3D {
    #[doc(hidden)]
    pub fn volume_bases(&self) -> &[MeshVolumeBasis] {
        match self {
            Self::Imported(mesh) => &mesh.volume_bases,
            _ => &[],
        }
    }

    #[doc(hidden)]
    pub fn with_volume_bases(mut self, bases: Vec<MeshVolumeBasis>) -> Option<Self> {
        if bases.is_empty() {
            return Some(self);
        }
        let Self::Imported(mesh) = &mut self else {
            return None;
        };
        let boundary = |vertex| {
            let index = mesh
                .parts
                .partition_point(|part| part.vertices.end <= vertex);
            mesh.parts
                .get(index)
                .map_or(vertex == mesh.vertices.len(), |part| {
                    vertex >= part.vertices.start
                        && (vertex - part.vertices.start)
                            .is_multiple_of(part.topology.vertices_per_primitive())
                })
        };
        let mut end = 0;
        for basis in &bases {
            if basis.vertices.is_empty()
                || basis.vertices.start < end
                || !boundary(basis.vertices.start)
                || !boundary(basis.vertices.end)
                || basis.inverse.iter().flatten().any(|v| !v.is_finite())
            {
                return None;
            }
            end = basis.vertices.end;
        }
        let geometry = Arc::make_mut(&mut Arc::make_mut(mesh).geometry);
        geometry.volume_bases = bases.into();
        geometry.volume_sections.take();
        Some(self)
    }

    #[doc(hidden)]
    pub fn with_packed_volume_bases(self, bytes: &[u8]) -> Option<Self> {
        let (bases, remainder) = bytes.as_chunks::<44>();
        if !remainder.is_empty() || bases.len() > MAX_IMPORTED_VERTICES {
            return None;
        }
        self.with_volume_bases(
            bases
                .iter()
                .map(|bytes| {
                    let words = bytes.as_chunks::<4>().0;
                    let start = u32::from_le_bytes(words[0]) as usize;
                    let end = u32::from_le_bytes(words[1]) as usize;
                    let inverse = std::array::from_fn(|row| {
                        std::array::from_fn(|column| {
                            f32::from_le_bytes(words[2 + row * 3 + column])
                        })
                    });
                    MeshVolumeBasis {
                        vertices: start..end,
                        inverse,
                    }
                })
                .collect(),
        )
    }

    /// Keep simplification within a single source basis. The caller can
    /// combine these ranges back into their original opaque draw parts.
    #[doc(hidden)]
    pub fn volume_lod_parts(&self) -> impl Iterator<Item = (usize, &MeshPart)> {
        let layout = match self {
            Self::Imported(mesh) if !mesh.volume_bases.is_empty() => Some(mesh.volume_sections()),
            _ => None,
        };
        self.parts()
            .iter()
            .enumerate()
            .flat_map(move |(index, part)| {
                let sections = layout
                    .map(|layout| layout[index].as_ref())
                    .unwrap_or_default();
                sections
                    .iter()
                    .map(|section| &section.part)
                    .chain(sections.is_empty().then_some(part))
                    .map(move |part| (index, part))
            })
    }
}

impl MeshGeometry {
    fn volume_sections(&self) -> &[Box<[VolumeSection]>] {
        self.volume_sections.get_or_init(|| {
            self.parts
                .iter()
                .map(|part| self.sections_for_part(part))
                .collect()
        })
    }

    fn sections_for_part(&self, part: &MeshPart) -> Box<[VolumeSection]> {
        if part.volume_inverse.is_some() || part.lighting == MeshLighting::BaseAndEmission {
            return Box::default();
        }
        let first = self
            .volume_bases
            .partition_point(|basis| basis.vertices.end <= part.vertices.start);
        let mut sections = Vec::new();
        let mut cursor = part.vertices.start;
        for basis in self.volume_bases[first..]
            .iter()
            .take_while(|basis| basis.vertices.start < part.vertices.end)
        {
            let start = basis.vertices.start.max(cursor);
            let end = basis.vertices.end.min(part.vertices.end);
            if cursor < start {
                sections.push(self.volume_section(part, cursor..start, None));
            }
            sections.push(self.volume_section(part, start..end, Some(basis.inverse)));
            cursor = end;
        }
        if !sections.is_empty() && cursor < part.vertices.end {
            sections.push(self.volume_section(part, cursor..part.vertices.end, None));
        }
        sections.into_boxed_slice()
    }

    fn volume_section(
        &self,
        part: &MeshPart,
        vertices: Range<usize>,
        inverse: Option<[[f32; 3]; 3]>,
    ) -> VolumeSection {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for vertex in &self.vertices[vertices.clone()] {
            for (axis, position) in vertex.position.into_iter().enumerate() {
                low[axis] = low[axis].min(position);
                high[axis] = high[axis].max(position);
            }
        }
        VolumeSection {
            part: MeshPart {
                vertices,
                volume_inverse: inverse,
                ..part.clone()
            },
            center: std::array::from_fn(|axis| f32::midpoint(low[axis], high[axis])),
        }
    }

    pub(super) fn with_material_volume_sections(
        self: Arc<Self>,
        materials: &[MeshMaterial],
    ) -> Arc<Self> {
        if self.volume_bases.is_empty()
            || !self.parts.iter().any(|part| {
                part.volume_inverse.is_none() && materials[part.material].uses_local_volume_basis()
            })
        {
            return self;
        }
        let sections = self.volume_sections();
        let uses_sections = |index: usize, part: &MeshPart| {
            !sections[index].is_empty() && materials[part.material].uses_local_volume_basis()
        };
        if !self
            .parts
            .iter()
            .enumerate()
            .any(|(index, part)| uses_sections(index, part))
        {
            return self;
        }
        let mut parts = Vec::new();
        let mut part_centers = Vec::new();
        for (index, part) in self.parts.iter().enumerate() {
            if uses_sections(index, part) {
                parts.extend(sections[index].iter().map(|section| section.part.clone()));
                part_centers.extend(sections[index].iter().map(|section| section.center));
            } else {
                parts.push(part.clone());
                part_centers.push(self.part_centers[index]);
            }
        }
        Arc::new(Self {
            parts,
            part_centers,
            volume_sections: OnceLock::new(),
            pick_tree: OnceLock::new(),
            raster_tree: OnceLock::new(),
            ..(*self).clone()
        })
    }

    pub(super) fn remap_volume_bases(
        &self,
        vertices: &[usize],
        parts: &[MeshPart],
    ) -> Option<Vec<MeshVolumeBasis>> {
        let inverse = |vertex| {
            let index = self
                .volume_bases
                .partition_point(|basis| basis.vertices.end <= vertex);
            self.volume_bases
                .get(index)
                .filter(|basis| basis.vertices.contains(&vertex))
                .map(|basis| basis.inverse)
        };
        let mut bases = Vec::new();
        for part in parts {
            let stride = part.topology.vertices_per_primitive();
            for (index, primitive) in vertices
                .get(part.vertices.clone())?
                .chunks_exact(stride)
                .enumerate()
            {
                let basis = inverse(primitive[0]);
                if primitive[1..]
                    .iter()
                    .any(|&vertex| inverse(vertex) != basis)
                {
                    return None;
                }
                if let Some(basis) = basis {
                    let start = part.vertices.start + index * stride;
                    MeshVolumeBasis::append(&mut bases, start..start + stride, basis);
                }
            }
        }
        Some(bases)
    }
}

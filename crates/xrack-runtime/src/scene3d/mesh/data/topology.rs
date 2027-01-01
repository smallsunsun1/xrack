//! Mesh part layouts, triangle subsets, and sharing of unchanged vertex streams.
use super::Mesh3D;
use crate::scene3d::mesh::material::{MeshMaterial, MeshPart, MeshTopology};
use std::{ops::Range, sync::Arc};

impl Mesh3D {
    pub fn parts(&self) -> &[MeshPart] {
        match self {
            Self::Imported(mesh) => &mesh.parts,
            _ => &[],
        }
    }

    pub(in crate::scene3d) fn material_at(&self, vertex: usize) -> Option<&MeshMaterial> {
        let parts = self.parts();
        let index = parts.partition_point(|part| part.vertices.end <= vertex);
        let part = parts
            .get(index)
            .filter(|part| part.vertices.contains(&vertex))?;
        self.materials().get(part.material)
    }

    pub(in crate::scene3d) fn has_triangle_surface(&self) -> bool {
        !matches!(self, Self::Imported(mesh)
            if !mesh.parts.iter().any(|part| part.topology == MeshTopology::Triangles))
    }

    pub(in crate::scene3d) fn triangle_at(&self, vertex: usize) -> &[super::MeshVertex; 3] {
        &self.vertices()[vertex..].as_chunks::<3>().0[0]
    }

    pub fn sections(&self) -> impl Iterator<Item = (Range<usize>, Option<&MeshMaterial>)> {
        self.sections_with_topology()
            .map(|(_, vertices, material)| (vertices, material))
    }

    /// Sections with surface area, used by CPU geometry queries and lightmapping.
    #[doc(hidden)]
    pub fn triangle_sections(&self) -> impl Iterator<Item = (Range<usize>, Option<&MeshMaterial>)> {
        self.sections_with_topology()
            .filter_map(|(topology, vertices, material)| {
                (topology == MeshTopology::Triangles).then_some((vertices, material))
            })
    }

    fn sections_with_topology(
        &self,
    ) -> impl Iterator<Item = (MeshTopology, Range<usize>, Option<&MeshMaterial>)> {
        let builtin = self
            .parts()
            .is_empty()
            .then(|| (MeshTopology::Triangles, 0..self.vertices().len(), None));
        builtin.into_iter().chain(self.parts().iter().map(|part| {
            (
                part.topology,
                part.vertices.clone(),
                Some(&self.materials()[part.material]),
            )
        }))
    }

    /// Share immutable buffers between preparations of the same imported mesh.
    #[doc(hidden)]
    pub fn share_variant_streams(&mut self, reference: &Self) {
        let (Self::Imported(mesh), Self::Imported(reference)) = (&mut *self, reference) else {
            return;
        };
        if Arc::ptr_eq(mesh.vertex_streams(), reference.vertex_streams())
            || mesh.vertices != reference.vertices
            || mesh.tangents != reference.tangents
            || mesh.binormals != reference.binormals
            || mesh.lightmap_uv != reference.lightmap_uv
            || mesh.skin.as_ref().map(|skin| &skin.weights)
                != reference.skin.as_ref().map(|skin| &skin.weights)
            || match (&mesh.morph, &reference.morph) {
                (None, None) => false,
                (Some(a), Some(b)) => !a.packed_words().eq(b.packed_words()),
                _ => true,
            }
        {
            return;
        }
        Arc::make_mut(&mut Arc::make_mut(mesh).geometry).streams =
            reference.vertex_streams().clone();
    }

    /// Rebuild selected primitives with the original materials and vertex deformation data.
    #[doc(hidden)]
    pub fn primitive_subset(&self, vertices: &[usize], parts: Vec<MeshPart>) -> Option<Self> {
        let Self::Imported(source) = self else {
            return None;
        };
        let geometry = vertices
            .iter()
            .map(|&index| source.vertices.get(index).copied())
            .collect::<Option<_>>()?;
        let tangents = if source.tangents.is_empty() {
            Vec::new()
        } else {
            vertices
                .iter()
                .map(|&index| source.tangents.get(index).copied())
                .collect::<Option<_>>()?
        };
        let mut mesh = Self::imported_shared(geometry, tangents, parts, source.materials.clone())
            .ok()?
            .with_material_slots(source.material_slots.clone())?;
        if !source.volume_bases.is_empty() {
            let bases = source.remap_volume_bases(vertices, mesh.parts())?;
            mesh = mesh.with_volume_bases(bases)?;
        }
        if !source.binormals.is_empty() {
            let reordered = vertices
                .iter()
                .map(|&index| source.binormals.get(index).copied())
                .collect::<Option<_>>()?;
            mesh = mesh.with_particle_basis(reordered, source)?;
        }
        if source.authored_tangents {
            let Self::Imported(data) = &mut mesh else {
                return None;
            };
            Arc::get_mut(&mut Arc::get_mut(data)?.geometry)?.authored_tangents = true;
        }
        if !source.lightmap_uv.is_empty() {
            let uv = vertices
                .iter()
                .map(|&index| source.lightmap_uv[index])
                .collect();
            mesh = mesh.attach_lightmap_uv(uv, source.lightmap_min_size)?;
        }
        if let Some(skin) = &source.skin {
            let weights = vertices
                .iter()
                .map(|&index| skin.weights.get(index).copied())
                .collect::<Option<_>>()?;
            mesh = mesh.with_skin_weights(weights)?;
        }
        if let Some(morph) = &source.morph {
            mesh = mesh.with_morph_table(
                morph.target_count(),
                morph.target_names().clone(),
                morph.subset(vertices)?,
            )?;
        }
        Some(mesh)
    }
}

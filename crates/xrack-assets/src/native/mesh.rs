//! One independently addressable, cooked mesh asset per logical key.
//! Stream references and shared images are local to this record. No offsets,
//! vertex counts, skin bindings or material constants enter generated Rust.
use super::{
    bad,
    wire::{Decoder, Encoder, Wire},
};
use std::{io::Result, sync::Arc};
use xrack_runtime::scene3d::*;

pub(super) fn write_catalog(w: &mut Encoder, catalog: Option<&MeshNodeCatalog>) -> Result<()> {
    w.field(&catalog.is_some())?;
    if let Some(catalog) = catalog {
        w.bytes(&catalog.packed())?;
        w.list(catalog.textures())?;
    }
    Ok(())
}
pub(super) fn read_catalog(r: &mut Decoder<'_>) -> Result<Option<Arc<MeshNodeCatalog>>> {
    if !r.field()? {
        return Ok(None);
    }
    let catalog =
        MeshNodeCatalog::from_packed(r.bytes()?).ok_or_else(|| bad("invalid mesh catalog"))?;
    Ok(Some(catalog.with_textures(r.field()?)))
}

impl Wire for MeshAsset {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        match self {
            Self::Static(mesh) => {
                w.field(&0u8)?;
                w.field(mesh)
            }
            Self::Animated(rig) => {
                w.field(&1u8)?;
                w.field(&**rig)
            }
            Self::Lods(lods) => {
                w.field(&2u8)?;
                w.field(lods.primary())?;
                w.field(&lods.levels().len())?;
                for level in lods.levels() {
                    w.field(&level.max_size)?;
                    w.list(&level.meshes)?;
                }
                Ok(())
            }
            Self::Variants(variants) => {
                w.field(&3u8)?;
                w.field(variants.primary())?;
                w.field(&variants.alternatives().len())?;
                for (name, value) in variants.alternatives() {
                    w.text(name)?;
                    // An alternative rig changes the materials of the primary
                    // geometry while sharing its nodes, skins and animation.
                    if matches!(variants.primary(), Self::Animated(_))
                        && let Some(Self::Animated(rig)) = value
                    {
                        w.field(&true)?;
                        w.list(rig.meshes())?;
                    } else {
                        w.field(&false)?;
                        w.field(value)?;
                    }
                }
                Ok(())
            }
        }
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        if r.depth >= 16 {
            return Err(bad("invalid nested mesh asset"));
        }
        r.depth += 1;
        let asset = match r.field::<u8>()? {
            0 => Self::Static(r.field()?),
            1 => Self::Animated(Arc::new(r.field()?)),
            2 => {
                let primary = Self::read(r)?;
                primary.with_lods(r.field()?)
            }
            3 => {
                let primary = Self::read(r)?;
                let mut variants = Vec::new();
                for _ in 0..r.count()? {
                    let name = r.field()?;
                    let entry = if r.field()? {
                        let Self::Animated(rig) = &primary else {
                            return Err(bad("expected an animated variant"));
                        };
                        let meshes: Vec<Mesh3D> = r.field()?;
                        if meshes.len() != rig.meshes().len() {
                            return Err(bad("invalid variant geometry count"));
                        }
                        Some(Self::Animated(Arc::new(rig.with_meshes(meshes))))
                    } else {
                        r.field()?
                    };
                    variants.push((name, entry));
                }
                primary.with_material_variants(variants)
            }
            _ => return Err(bad("invalid mesh asset tag")),
        };
        r.depth -= 1;
        Ok(asset)
    }
}

fn write_geometry(w: &mut Encoder, mesh: &Mesh3D) -> Result<()> {
    w.block(|out| {
        for vertex in mesh.vertices() {
            out.extend(
                vertex
                    .position
                    .into_iter()
                    .chain(vertex.normal)
                    .chain(vertex.uv)
                    .chain(vertex.color)
                    .chain(vertex.uv1)
                    .flat_map(f32::to_le_bytes),
            );
        }
    })?;
    w.block(|out| {
        out.extend(
            mesh.tangents()
                .iter()
                .flatten()
                .copied()
                .flat_map(i16::to_le_bytes),
        )
    })
}

fn write_attributes(w: &mut Encoder, mesh: &Mesh3D) -> Result<()> {
    w.block(|out| {
        for b in mesh.volume_bases() {
            out.extend_from_slice(&(b.vertices.start as u32).to_le_bytes());
            out.extend_from_slice(&(b.vertices.end as u32).to_le_bytes());
            out.extend(b.inverse.into_iter().flatten().flat_map(f32::to_le_bytes));
        }
    })?;
    w.list(mesh.material_slots())?;
    w.block(|out| {
        out.extend(
            mesh.lightmap_uvs()
                .iter()
                .flatten()
                .copied()
                .flat_map(f32::to_le_bytes),
        )
    })?;
    if !mesh.lightmap_uvs().is_empty() {
        w.field(&mesh.lightmap_min_size())?;
    }
    w.field(&mesh.heightfield().is_some())?;
    if let Some(field) = mesh.heightfield() {
        w.field(&field.dimensions())?;
        w.block(|out| out.extend(field.samples().iter().copied().flat_map(f32::to_le_bytes)))?;
    }
    w.field(&mesh.influences().is_some())?;
    if let Some(weights) = mesh.influences() {
        w.block(|out| out.extend(weights.iter().copied().flat_map(|v| v.packed())))?;
    }
    w.field(&mesh.morph_geometry().is_some())?;
    if let Some(morph) = mesh.morph_geometry() {
        w.field(&morph.target_count())?;
        w.list(morph.target_names())?;
        w.block(|out| out.extend(morph.packed_words().flat_map(u32::to_le_bytes)))?;
    }
    write_catalog(w, mesh.node_catalog())
}
fn read_attributes(r: &mut Decoder<'_>, mut mesh: Mesh3D) -> Result<Mesh3D> {
    let bases = r.bytes()?;
    if !bases.is_empty() {
        mesh = mesh
            .with_packed_volume_bases(bases)
            .ok_or_else(|| bad("invalid volume bases"))?;
    }
    let slots: Vec<MeshMaterialSlot> = r.field()?;
    if !slots.is_empty() {
        mesh = mesh
            .with_material_slots(slots.into())
            .ok_or_else(|| bad("invalid material slots"))?;
    }
    let uv = r.bytes()?;
    if !uv.is_empty() {
        mesh = mesh
            .with_packed_lightmap_uv(uv, r.field()?)
            .ok_or_else(|| bad("invalid lightmap coordinates"))?;
    }
    if r.field()? {
        mesh = mesh
            .with_packed_heightfield(r.field()?, r.bytes()?)
            .ok_or_else(|| bad("invalid height field"))?;
    }
    if r.field()? {
        mesh = mesh
            .with_packed_skin(r.bytes()?)
            .ok_or_else(|| bad("invalid skin weights"))?;
    }
    if r.field()? {
        let count = r.field()?;
        let mut names = vec![];
        for _ in 0..r.count()? {
            names.push(r.text()?);
        }
        mesh = mesh
            .with_packed_morph(count, &names, r.bytes()?)
            .ok_or_else(|| bad("invalid morph geometry"))?;
    }
    if let Some(catalog) = read_catalog(r)? {
        mesh = mesh.with_node_catalog(catalog);
    }
    Ok(mesh)
}

impl Wire for Mesh3D {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        let (identity, vertices) = match self {
            Self::Imported(data) => (
                Arc::as_ptr(data) as usize,
                Arc::as_ptr(data.vertex_streams()) as usize,
            ),
            _ => (
                self.vertices().as_ptr() as usize,
                self.vertices().as_ptr() as usize,
            ),
        };
        if let Some(&i) = w.geometry.get(&identity) {
            return w.field(&i);
        }
        let i = w.geometry.len();
        w.geometry.insert(identity, i);
        w.field(&i)?;
        let stream = *w.streams.entry(vertices).or_insert(i);
        w.field(&stream)?;
        if stream == i {
            write_geometry(w, self)?;
        }
        w.list(self.parts())?;
        w.list(self.materials())?;
        write_attributes(w, self)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        let i: usize = r.field()?;
        if i != r.geometry.len() {
            return r
                .geometry
                .get(i)
                .cloned()
                .ok_or_else(|| bad("invalid mesh reference"));
        }
        let stream: usize = r.field()?;
        let (vertices, tangents) = if stream == i {
            (r.bytes()?, r.bytes()?)
        } else {
            *r.streams
                .get(stream)
                .ok_or_else(|| bad("invalid vertex reference"))?
        };
        let mesh = Self::from_packed(vertices, tangents, r.field()?, r.field()?)
            .ok_or_else(|| bad("invalid mesh geometry"))?;
        let mut mesh = read_attributes(r, mesh)?;
        if stream != i {
            mesh.share_variant_streams(&r.geometry[stream]);
        }
        r.streams.push((vertices, tangents));
        r.geometry.push(mesh.clone());
        Ok(mesh)
    }
}

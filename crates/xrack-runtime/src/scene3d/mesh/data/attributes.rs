//! Tangent frames, lightmap coordinates, and terrain samples.

use std::sync::Arc;

use super::{MAX_IMPORTED_VERTICES, Mesh3D, MeshData, MeshTangent};

/// The normalized terrain samples in the original PNG's row order.
#[doc(hidden)]
#[derive(Debug)]
pub struct MeshHeightField {
    dimensions: [usize; 2],
    samples: Box<[f32]>,
}

impl MeshHeightField {
    pub fn dimensions(&self) -> [usize; 2] {
        self.dimensions
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }
}

impl Mesh3D {
    pub fn tangents(&self) -> &[[i16; 4]] {
        match self {
            Self::Imported(mesh) => &mesh.tangents,
            _ => &[],
        }
    }

    /// Independent bitangents for baked geometry with an authored tangent frame.
    #[doc(hidden)]
    pub fn binormals(&self) -> &[MeshTangent] {
        match self {
            Self::Imported(mesh) => &mesh.binormals,
            _ => &[],
        }
    }

    pub(in crate::scene3d) fn with_particle_basis(
        mut self,
        binormals: Vec<MeshTangent>,
        source: &MeshData,
    ) -> Option<Self> {
        let Self::Imported(data) = &mut self else {
            return None;
        };
        let data = Arc::get_mut(data)?;
        data.derivative_normals
            .clone_from(&source.derivative_normals);
        if !binormals.is_empty() {
            let geometry = Arc::get_mut(&mut data.geometry)?;
            let streams = Arc::get_mut(&mut geometry.streams)?;
            if streams.tangents.len() != streams.vertices.len()
                || binormals.len() != streams.vertices.len()
            {
                return None;
            }
            streams.binormals = binormals;
            streams.invalidate_indices();
        }
        Some(self)
    }

    /// Authored or generated lightmap coordinates, independent of material UV slots.
    pub fn lightmap_uvs(&self) -> &[[f32; 2]] {
        match self {
            Self::Imported(mesh) => &mesh.lightmap_uv,
            _ => &[],
        }
    }

    pub fn lightmap_min_size(&self) -> u32 {
        match self {
            Self::Imported(mesh) => mesh.lightmap_min_size,
            _ => 0,
        }
    }

    #[doc(hidden)]
    pub fn with_lightmap_uv(self, uv: Vec<[f32; 2]>) -> Option<Self> {
        self.attach_lightmap_uv(uv, 0)
    }

    #[doc(hidden)]
    pub fn heightfield(&self) -> Option<&MeshHeightField> {
        let Self::Imported(data) = self else {
            return None;
        };
        data.heightfield.as_deref()
    }

    #[doc(hidden)]
    pub fn with_heightfield(self, dimensions: [usize; 2], samples: Vec<f32>) -> Option<Self> {
        let [width, height] = dimensions;
        if width < 2
            || height < 2
            || width.checked_mul(height)? != samples.len()
            || samples.iter().any(|height| !(0.0..=1.0).contains(height))
        {
            return None;
        }
        self.attach_heightfield(Arc::new(MeshHeightField {
            dimensions,
            samples: samples.into_boxed_slice(),
        }))
    }

    #[doc(hidden)]
    pub fn with_packed_heightfield(self, dimensions: [usize; 2], bytes: &[u8]) -> Option<Self> {
        let (words, remainder) = bytes.as_chunks::<4>();
        if !remainder.is_empty() {
            return None;
        }
        self.with_heightfield(
            dimensions,
            words.iter().copied().map(f32::from_le_bytes).collect(),
        )
    }

    fn attach_heightfield(mut self, heightfield: Arc<MeshHeightField>) -> Option<Self> {
        let Self::Imported(data) = &mut self else {
            return None;
        };
        Arc::make_mut(&mut Arc::make_mut(data).geometry).heightfield = Some(heightfield);
        Some(self)
    }

    #[doc(hidden)]
    pub fn with_generated_lightmap_uv(mut self, uv: Vec<[f32; 2]>, min_size: u32) -> Option<Self> {
        let Self::Imported(source) = &mut self else {
            return None;
        };
        if source.skin.is_some() || source.morph.is_some() {
            return None;
        }
        if Arc::get_mut(source).is_some() {
            return self.attach_lightmap_uv(uv, min_size);
        }
        let mut mesh = Self::imported_shared(
            source.vertices.clone(),
            source.tangents.clone(),
            source.parts.clone(),
            source.materials.clone(),
        )
        .ok()?
        .with_material_slots(source.material_slots.clone())?
        .with_volume_bases(source.volume_bases.to_vec())?;
        if let Some(heightfield) = &source.heightfield {
            mesh = mesh.attach_heightfield(heightfield.clone())?;
        }
        mesh.attach_lightmap_uv(uv, min_size)
    }

    pub(super) fn attach_lightmap_uv(mut self, uv: Vec<[f32; 2]>, min_size: u32) -> Option<Self> {
        if uv.is_empty() {
            return Some(self);
        }
        let Self::Imported(mesh) = &mut self else {
            return None;
        };
        let data = Arc::get_mut(&mut Arc::get_mut(mesh)?.geometry)?;
        if uv.len() != data.vertices.len() || !uv.iter().flatten().all(|value| value.is_finite()) {
            return None;
        }
        let streams = Arc::get_mut(&mut data.streams)?;
        streams.lightmap_uv = uv;
        streams.invalidate_indices();
        data.lightmap_min_size = min_size;
        Some(self)
    }

    #[doc(hidden)]
    pub fn with_packed_lightmap_uv(self, bytes: &[u8], min_size: u32) -> Option<Self> {
        let (coordinates, rest) = bytes.as_chunks::<8>();
        if !rest.is_empty() || coordinates.len() > MAX_IMPORTED_VERTICES {
            return None;
        }
        self.attach_lightmap_uv(
            coordinates
                .iter()
                .map(|uv| {
                    let [x, y] = uv.as_chunks::<4>().0 else {
                        unreachable!()
                    };
                    [*x, *y].map(f32::from_le_bytes)
                })
                .collect(),
            min_size,
        )
    }
}

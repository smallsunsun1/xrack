//! Validated triangle lists in logical item coordinates. No device objects
//! or renderer dependencies are part of a control's public interface.
mod updates;
use crate::{Color, ImageAsset};
use std::{
    any::Any,
    sync::{Arc, OnceLock},
};
pub use updates::PaintGeometryEdits;

/// One local vertex. UV coordinates are normalized. Colors are straight RGBA
/// and are premultiplied before interpolation by the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintVertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    pub color: Color,
}

impl PaintVertex {
    pub const fn new(x: f32, y: f32) -> Self {
        Self {
            position: [x, y],
            uv: [0., 0.],
            color: Color(0xffffffff),
        }
    }
    pub const fn with_uv(mut self, u: f32, v: f32) -> Self {
        self.uv = [u, v];
        self
    }
    pub const fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

/// Material colors and sampled texels multiply the interpolated vertex color.
#[derive(Clone, Debug, PartialEq)]
pub enum PaintMaterial {
    /// A WGSL mesh program registered on the host UI thread. Uniform edits
    /// reuse the same program and geometry. The optional image supplies UV samples.
    Shader {
        name: String,
        uniforms: [f32; 4],
        image: Option<ImageAsset>,
    },
    /// White preserves the vertex colors.
    Solid(Color),
    /// Interpolate premultiplied colors along the clamped U coordinate.
    Gradient { start: Color, end: Color },
    /// Sample the first frame over the full image, with clamp-to-edge UVs.
    Image { image: ImageAsset, tint: Color },
}

impl From<Color> for PaintMaterial {
    fn from(color: Color) -> Self {
        Self::Solid(color)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PaintGeometryError {
    #[error("paint geometry update is outside the reserved buffer")]
    InvalidRange,
    #[error("expected a nonempty list of triangle indices, got {0} indices")]
    InvalidIndexCount(usize),
    #[error("vertex {0} has a non-finite position or UV coordinate")]
    NonFiniteVertex(usize),
    #[error(
        "index at offset {offset} references vertex {index}, but there are {vertices} vertices"
    )]
    IndexOutOfBounds {
        offset: usize,
        index: u32,
        vertices: usize,
    },
    #[error("split paint meshes larger than 128 MiB of packed geometry into smaller meshes")]
    TooLarge,
}

struct Data {
    family: u64,
    // A range edit never detaches the untouched stream. Keep Vec ownership
    // to avoid copying caller buffers when publishing the initial snapshot.
    vertices: Arc<Vec<PaintVertex>>,
    indices: Arc<Vec<u32>>,
    // CPU preparation is shared even across mounts. Device buffers are
    // owned separately by each renderer and may be evicted independently.
    prepared: OnceLock<updates::Prepared>,
    pending: Option<Box<updates::Pending>>,
}

/// Immutable indexed triangles. Keep a clone to draw the same geometry
/// with another material or placement. Both winding orders are supported.
#[derive(Clone)]
pub struct PaintGeometry(Arc<Data>, usize, usize);

impl Clone for Data {
    fn clone(&self) -> Self {
        Self {
            vertices: self.vertices.clone(),
            indices: self.indices.clone(),
            family: self.family,
            prepared: self.prepared.clone(),
            pending: None,
        }
    }
}

impl std::fmt::Debug for PaintGeometry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaintGeometry")
            .field("vertices", &self.vertices().len())
            .field("indices", &self.indices().len())
            .finish()
    }
}

impl PaintGeometry {
    pub fn new(vertices: Vec<PaintVertex>, indices: Vec<u32>) -> Result<Self, PaintGeometryError> {
        if indices.is_empty() || !indices.len().is_multiple_of(3) {
            return Err(PaintGeometryError::InvalidIndexCount(indices.len()));
        }
        // GPU layout has six geometry floats and four color floats per vertex.
        if vertices
            .len()
            .saturating_mul(40)
            .saturating_add(indices.len().saturating_mul(4))
            > 128 * 1024 * 1024
        {
            return Err(PaintGeometryError::TooLarge);
        }
        if let Some(i) = vertices
            .iter()
            .position(|v| !v.position.into_iter().chain(v.uv).all(f32::is_finite))
        {
            return Err(PaintGeometryError::NonFiniteVertex(i));
        }
        if let Some((offset, &index)) = indices
            .iter()
            .enumerate()
            .find(|(_, i)| **i as usize >= vertices.len())
        {
            return Err(PaintGeometryError::IndexOutOfBounds {
                offset,
                index,
                vertices: vertices.len(),
            });
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let counts = (vertices.len(), indices.len());
        Ok(Self(
            Arc::new(Data {
                vertices: Arc::new(vertices),
                indices: Arc::new(indices),
                prepared: OnceLock::new(),
                pending: None,
                family: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            }),
            counts.0,
            counts.1,
        ))
    }

    /// Range writes retain a stable device cache key. Published snapshots
    /// retain their old vertices until the last consumer releases them.
    pub fn update_vertices(
        &mut self,
        start: usize,
        values: &[PaintVertex],
    ) -> Result<(), PaintGeometryError> {
        let end = start
            .checked_add(values.len())
            .ok_or(PaintGeometryError::InvalidRange)?;
        let current = self
            .0
            .vertices
            .get(start..end)
            .ok_or(PaintGeometryError::InvalidRange)?;
        if let Some(i) = values
            .iter()
            .position(|v| !v.position.into_iter().chain(v.uv).all(f32::is_finite))
        {
            return Err(PaintGeometryError::NonFiniteVertex(start + i));
        }
        if current != values {
            let data = Arc::make_mut(&mut self.0);
            Arc::make_mut(&mut data.vertices)[start..end].copy_from_slice(values);
            data.modified(true, start..end);
        }
        Ok(())
    }
    pub fn update_indices(
        &mut self,
        start: usize,
        values: &[u32],
    ) -> Result<(), PaintGeometryError> {
        let end = start
            .checked_add(values.len())
            .ok_or(PaintGeometryError::InvalidRange)?;
        let current = self
            .0
            .indices
            .get(start..end)
            .ok_or(PaintGeometryError::InvalidRange)?;
        for (p, &index) in values.iter().enumerate() {
            let offset = p + start;
            let vertices = if offset < self.2 {
                self.1
            } else {
                self.0.vertices.len()
            };
            if index as usize >= vertices {
                return Err(PaintGeometryError::IndexOutOfBounds {
                    offset,
                    index,
                    vertices,
                });
            }
        }
        if current != values {
            let data = Arc::make_mut(&mut self.0);
            Arc::make_mut(&mut data.indices)[start..end].copy_from_slice(values);
            data.modified(false, start..end);
        }
        Ok(())
    }
    pub fn set_counts(
        &mut self,
        vertices: usize,
        indices: usize,
    ) -> Result<(), PaintGeometryError> {
        if vertices > self.0.vertices.len() || indices > self.0.indices.len() {
            return Err(PaintGeometryError::InvalidRange);
        }
        if !indices.is_multiple_of(3) {
            return Err(PaintGeometryError::InvalidIndexCount(indices));
        }
        if let Some((offset, &index)) = self.0.indices[..indices]
            .iter()
            .enumerate()
            .find(|(_, i)| **i as usize >= vertices)
        {
            return Err(PaintGeometryError::IndexOutOfBounds {
                offset,
                index,
                vertices,
            });
        }
        self.1 = vertices;
        self.2 = indices;
        Ok(())
    }
    pub fn set_vertex_count(&mut self, count: usize) -> Result<(), PaintGeometryError> {
        self.set_counts(count, self.2)
    }
    pub fn set_index_count(&mut self, count: usize) -> Result<(), PaintGeometryError> {
        self.set_counts(self.1, count)
    }
    pub fn vertex_count(&self) -> usize {
        self.1
    }
    pub fn index_count(&self) -> usize {
        self.2
    }
    #[doc(hidden)]
    pub fn stream_id(&self) -> u64 {
        self.0.family
    }

    pub fn vertices(&self) -> &[PaintVertex] {
        &self.0.vertices
    }
    pub fn indices(&self) -> &[u32] {
        &self.0.indices
    }
    /// Indexed painters can retain the validated buffer without repacking it.
    #[doc(hidden)]
    pub fn shared_indices(&self) -> Arc<Vec<u32>> {
        self.0.indices.clone()
    }

    pub fn shares_vertices_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0.vertices, &other.0.vertices)
    }
    pub fn shares_indices_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0.indices, &other.0.indices)
    }

    pub fn shares_storage_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Backend hook for an immutable, device-independent packed representation.
    #[doc(hidden)]
    pub fn prepared<T: Send + Sync + 'static>(&self, build: impl FnOnce() -> T) -> Option<&T> {
        self.prepared_with_edits(|_| build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CustomItemDrawing, CustomItemRect, PaintNode};

    fn vertices() -> Vec<PaintVertex> {
        vec![
            PaintVertex::new(0., 0.),
            PaintVertex::new(10., 0.),
            PaintVertex::new(0., 10.),
        ]
    }

    #[test]
    fn vertex_and_index_edits_detach_only_their_own_stream() {
        let mut mesh = PaintGeometry::new(vertices(), vec![0, 1, 2]).unwrap();
        let first = mesh.clone();
        mesh.update_vertices(0, &[PaintVertex::new(9., 10.)])
            .unwrap();
        assert!(!first.shares_vertices_with(&mesh));
        assert!(first.shares_indices_with(&mesh));
        let next = mesh.clone();
        mesh.update_indices(0, &[1, 0]).unwrap();
        assert!(next.shares_vertices_with(&mesh));
        assert!(!next.shares_indices_with(&mesh));
        assert_eq!(first.indices(), &[0, 1, 2]);
        assert_eq!(next.indices(), &[0, 1, 2]);
        assert_eq!(mesh.indices(), &[1, 0, 2]);
        let part = mesh.clone();
        mesh.update_indices(1, &[0]).unwrap();
        assert!(part.shares_storage_with(&mesh));
        assert!(mesh.update_indices(1, &[42]).is_err());
        assert!(part.shares_storage_with(&mesh));
    }

    #[test]
    fn edits_are_atomic_and_keep_old_frames_immutable() {
        let mut mesh = PaintGeometry::new(vertices(), vec![0, 1, 2]).unwrap();
        let saved = mesh.clone();
        assert!(
            mesh.update_vertices(2, &[PaintVertex::new(f32::NAN, 1.)])
                .is_err()
        );
        assert!(mesh.update_indices(0, &[2, 9]).is_err());
        assert!(mesh.shares_storage_with(&saved));
        mesh.update_vertices(1, &[PaintVertex::new(12., 1.)])
            .unwrap();
        assert_ne!(saved.vertices(), mesh.vertices());
        assert_eq!(saved.stream_id(), mesh.stream_id());
        assert!(mesh.set_vertex_count(2).is_err());
        mesh.set_counts(2, 0).unwrap();
        assert!(mesh.set_index_count(3).is_err());
        mesh.set_counts(3, 3).unwrap();
        assert_eq!(saved.indices(), mesh.indices());
    }

    #[test]
    fn mesh_rejects_bad_indices_and_nonfinite_coordinates_before_submission() {
        for indices in [vec![], vec![0, 1], vec![0, 1, 2, 0]] {
            assert!(matches!(
                PaintGeometry::new(vertices(), indices),
                Err(PaintGeometryError::InvalidIndexCount(_))
            ));
        }
        for bad in [3, u32::MAX] {
            assert_eq!(
                PaintGeometry::new(vertices(), vec![1, 0, bad]).unwrap_err(),
                PaintGeometryError::IndexOutOfBounds {
                    offset: 2,
                    index: bad,
                    vertices: 3
                }
            );
        }
        for invalid in [
            PaintVertex::new(f32::NAN, 0.),
            PaintVertex::new(0., 1.).with_uv(0., f32::INFINITY),
        ] {
            let mut vertices = vertices();
            vertices[1] = invalid;
            assert_eq!(
                PaintGeometry::new(vertices, vec![0, 1, 2]).unwrap_err(),
                PaintGeometryError::NonFiniteVertex(1)
            );
        }
    }

    #[test]
    fn independent_material_and_geometry_updates_keep_shared_input_immutable() {
        let original = PaintGeometry::new(vertices(), vec![0, 1, 2]).unwrap();
        let other = PaintGeometry::new(vertices(), vec![2, 1, 0]).unwrap();
        let mut paint = PaintNode::default();
        paint.fill(CustomItemRect::default(), Color(0));
        let slot = paint.mesh(original.clone(), Color(0xffffffff));
        assert!(!paint.set_material(0, Color(0)));
        assert!(!paint.set_geometry(7, other.clone()));
        let gradient = PaintMaterial::Gradient {
            start: Color(1),
            end: Color(2),
        };
        assert!(paint.set_material(slot, gradient.clone()));
        assert!(!paint.set_color(slot, Color(3)));
        let CustomItemDrawing::Mesh { geometry, .. } = &paint.drawings()[slot] else {
            panic!()
        };
        assert!(geometry.shares_storage_with(&original));
        assert_eq!(geometry.prepared(|| 12_u32), original.prepared(|| 34_u32));
        assert!(paint.set_geometry(slot, other.clone()));
        let CustomItemDrawing::Mesh { geometry, material } = &paint.drawings()[slot] else {
            panic!()
        };
        assert!(geometry.shares_storage_with(&other));
        assert_eq!(material, &gradient);
        assert_eq!(original.indices(), &[0, 1, 2]);
        paint.clear();
        assert!(!paint.set_color(slot, Color(1)));
    }
}

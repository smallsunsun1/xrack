//! Cached mesh projections for scene captures with a replacement material.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock, Weak},
};

use super::{Mesh3D, MeshData, materials::default_mesh_material};
use crate::scene3d::{
    effect::CaptureRenderables,
    mesh::material::{MeshMaterial, SceneMaterial},
};

#[derive(Debug)]
#[doc(hidden)]
pub struct CaptureMaterial {
    style: SceneMaterial,
    replacement: Arc<[MeshMaterial]>,
    meshes: Mutex<VecDeque<CaptureMesh>>,
}

#[derive(Debug)]
struct CaptureMesh {
    source: Weak<MeshData>,
    filter: CaptureRenderables,
    mesh: Option<Mesh3D>,
}

impl PartialEq for CaptureMaterial {
    fn eq(&self, other: &Self) -> bool {
        self.style == other.style
    }
}

impl CaptureMaterial {
    pub fn new(style: SceneMaterial) -> Arc<Self> {
        let replacement = Arc::from([style.prepare(&default_mesh_material())]);
        Arc::new(Self {
            style,
            replacement,
            meshes: Mutex::default(),
        })
    }

    pub fn material(&self) -> &MeshMaterial {
        &self.replacement[0]
    }

    pub fn project(&self, mesh: &Mesh3D, filter: CaptureRenderables) -> Option<Mesh3D> {
        let source = mesh.material_source()?;
        let mut meshes = self
            .meshes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = meshes.iter().position(|entry| {
            entry.source.as_ptr() == Arc::as_ptr(source) && entry.filter == filter
        }) && let Some(entry) = meshes.remove(index)
        {
            let mesh = entry.mesh.clone();
            meshes.push_front(entry);
            return mesh;
        }
        let mut geometry = source.geometry.as_ref().clone();
        let sections = geometry
            .parts
            .drain(..)
            .zip(geometry.part_centers.drain(..))
            .filter(|(part, _)| filter.includes(source.materials[part.material].is_blended()))
            .map(|(mut part, center)| {
                part.material = 0;
                (part, center)
            });
        let (parts, centers): (Vec<_>, Vec<_>) = sections.unzip();
        let mesh = (!parts.is_empty()).then(|| {
            geometry.parts = parts;
            geometry.part_centers = centers;
            geometry.volume_sections.take();
            geometry.pick_tree = OnceLock::new();
            geometry.raster_tree = OnceLock::new();
            let mut data =
                MeshData::with_materials(Arc::new(geometry), self.replacement.clone(), None);
            data.model_blend.clone_from(&source.model_blend);
            data.derivative_normals = vec![self.style.overrides_normal_texture()];
            Mesh3D::Imported(Arc::new(data))
        });
        meshes.retain(|entry| entry.source.strong_count() > 0);
        meshes.truncate(63);
        meshes.push_front(CaptureMesh {
            source: Arc::downgrade(source),
            filter,
            mesh: mesh.clone(),
        });
        mesh
    }
}

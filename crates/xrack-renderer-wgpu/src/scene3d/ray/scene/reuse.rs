//! Reuse a ray input only when its geometry, triangle order and packed
//! material factors match. A new raster material wrapper can share all three.
use super::super::path;
use super::{Mesh, SceneObject};
use std::sync::Arc;
use xrack_runtime::scene3d::Mesh3D;

pub(super) fn shared_geometry(old: &SceneObject, new: &SceneObject) -> bool {
    let (Mesh3D::Imported(a), Mesh3D::Imported(b)) = (&old.mesh, &new.mesh) else {
        return false;
    };
    // Geometry owns the influence table, morph deltas and section layout.
    // An equal vertex address alone is insufficient.
    Arc::ptr_eq(a.geometry(), b.geometry())
        && old.mesh.model_blend().is_none()
        && new.mesh.model_blend().is_none()
}

pub(super) fn same_inputs(old: &SceneObject, new: &SceneObject) -> bool {
    if old.mesh == new.mesh {
        return true;
    }
    let trace_glass = path::enabled();
    shared_geometry(old, new)
        && old
            .ray_sections(trace_glass)
            .map(|(span, material)| (span, path::material(material)))
            .eq(new
                .ray_sections(trace_glass)
                .map(|(span, material)| (span, path::material(material))))
}

impl Mesh {
    // Preserve the new wrapper for map and lighting invalidation. The
    // packed immutable vertices and BLAS can still match across raster edits.
    pub(super) fn rebind_rigid(&self, object: &SceneObject) -> Option<Self> {
        if self.blas.is_none()
            || self.source.skin_palette().is_some()
            || self.source.morph_weights().is_some()
            || self.source.mesh.model_blend().is_some()
            || !same_inputs(&self.source, object)
        {
            return None;
        }
        Some(Self {
            source: object.clone(),
            count: self.count,
            packed: self.packed.clone(),
            blas: self.blas.clone(),
            pose: None,
            hierarchy: Default::default(),
        })
    }
}

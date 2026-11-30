//! Mesh variants, identity, and imported node catalogs.

use std::sync::Arc;

use super::MeshData;
use crate::scene3d::mesh::nodes::MeshNodeCatalog;

#[derive(Clone, Debug)]
pub enum Mesh3D {
    Box,
    Sphere,
    Imported(Arc<MeshData>),
}

impl PartialEq for Mesh3D {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Box, Self::Box) | (Self::Sphere, Self::Sphere) => true,
            (Self::Imported(left), Self::Imported(right)) => {
                Arc::ptr_eq(left, right)
                    || Arc::ptr_eq(&left.geometry, &right.geometry)
                        && left.model_blend == right.model_blend
                        && left.instance_blended == right.instance_blended
                        && left.authored == right.authored
                        && (left.model_blend.is_some()
                            && Arc::ptr_eq(&left.materials, &right.materials)
                            && left.derivative_normals == right.derivative_normals
                            || left
                                .source_materials
                                .as_ref()
                                .zip(right.source_materials.as_ref())
                                .is_some_and(|(left, right)| Arc::ptr_eq(left, right)))
            }
            _ => false,
        }
    }
}

impl Mesh3D {
    #[doc(hidden)]
    pub fn with_node_catalog(mut self, catalog: Arc<MeshNodeCatalog>) -> Self {
        if let Self::Imported(data) = &mut self {
            Arc::make_mut(&mut Arc::make_mut(data).geometry).node_catalog = Some(catalog);
        }
        self
    }

    #[doc(hidden)]
    pub(crate) fn shared_node_catalog(&self) -> Option<Arc<MeshNodeCatalog>> {
        match self {
            Self::Imported(data) => data.node_catalog.clone(),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn node_catalog(&self) -> Option<&MeshNodeCatalog> {
        match self {
            Self::Imported(data) => data.node_catalog.as_deref(),
            _ => None,
        }
    }
}

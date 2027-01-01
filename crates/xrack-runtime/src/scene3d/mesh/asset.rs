//! Host mesh assets and import resource keys.

pub use super::options::{MeshImportOptions, mesh_resource_key};
use super::{animation::MeshAsset, nodes::MeshNodeCatalog};
use crate::{MeshMaterial3D, VecModel, scene3d::SceneMeshInputs};

/// An immutable mesh supplied by a host at runtime. Clones share the prepared
/// geometry and textures. The default is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshAsset3D {
    asset: Option<MeshAsset>,
    bounds: crate::Bounds3D,
}

impl MeshAsset3D {
    #[doc(hidden)]
    pub fn new(asset: MeshAsset) -> Self {
        let bounds = crate::scene3d::hierarchy::rest_mesh_bounds(&asset);
        Self {
            asset: Some(asset),
            bounds,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.asset.is_some()
    }

    /// The primary mesh in its initial pose, before placement in a scene.
    pub fn bounds(&self) -> crate::Bounds3D {
        self.bounds
    }

    pub fn node(&self, selector: &str) -> crate::MeshNode3D {
        self.asset
            .as_ref()
            .map_or_else(crate::MeshNode3D::default, |asset| asset.node(selector))
    }

    pub fn node_at(&self, source: i64) -> crate::MeshNode3D {
        self.asset
            .as_ref()
            .map_or_else(crate::MeshNode3D::default, |asset| asset.node_at(source))
    }

    pub fn node_indices(&self, kind: &str) -> crate::VecModel<i64> {
        self.asset
            .as_ref()
            .map_or_else(crate::VecModel::default, |asset| asset.node_indices(kind))
    }

    pub fn mesh_nodes(&self, kind: &str) -> Vec<crate::MeshNode3D> {
        self.asset
            .as_ref()
            .map_or_else(Vec::new, |asset| asset.mesh_nodes(kind))
    }

    pub fn texture_selectors(&self) -> crate::VecModel<String> {
        self.asset
            .as_ref()
            .map_or_else(crate::VecModel::default, MeshAsset::texture_selectors)
    }

    pub fn texture(&self, selector: &str) -> super::texture_data::TextureData2D {
        self.asset
            .as_ref()
            .map_or_else(super::texture_data::TextureData2D::default, |asset| {
                asset.texture(selector)
            })
    }

    pub fn material_slot_selectors(&self, variant: &str) -> crate::VecModel<String> {
        self.asset
            .as_ref()
            .map_or_else(crate::VecModel::default, |asset| {
                asset.material_slot_selectors(variant)
            })
    }

    pub fn material(&self, slot: &str, variant: &str) -> crate::MeshMaterial3D {
        self.asset
            .as_ref()
            .map_or_else(crate::MeshMaterial3D::default, |asset| {
                asset.material(slot, variant)
            })
    }

    pub fn material_variant_selectors(&self) -> crate::VecModel<String> {
        self.asset.as_ref().map_or_else(
            crate::VecModel::default,
            MeshAsset::material_variant_selectors,
        )
    }

    pub fn animation_clip_selectors(&self) -> crate::VecModel<String> {
        self.asset.as_ref().map_or_else(
            crate::VecModel::default,
            MeshAsset::animation_clip_selectors,
        )
    }

    pub fn animation_duration(&self, selector: &str) -> f64 {
        self.asset
            .as_ref()
            .map_or(0.0, |asset| asset.animation_duration(selector))
    }

    pub fn animation_node(&self, clip: &str, time: f64, selector: &str) -> crate::MeshNode3D {
        self.asset
            .as_ref()
            .map_or_else(crate::MeshNode3D::default, |asset| {
                asset.animation_node(clip, time, selector)
            })
    }

    #[doc(hidden)]
    pub fn asset(&self) -> Option<&MeshAsset> {
        self.asset.as_ref()
    }
}

impl MeshNodeCatalog {
    pub fn indices(&self, kind: &str) -> VecModel<i64> {
        self.nodes(kind)
            .map(|node| node.source_index)
            .collect::<Vec<_>>()
            .into()
    }
}
#[doc(hidden)]
pub fn prepare_imported_node_overrides<T: 'static, Edit>(
    inputs: &SceneMeshInputs,
    model: &VecModel<T>,
    prepare: impl FnMut(&T) -> Edit,
) -> Vec<Edit> {
    inputs.remember(model);
    model
        .inspect_rows(0, super::animation::MAX_ANIMATION_NODES, prepare)
        .1
}

impl MeshMaterial3D {
    /// Texture roles present in the selected source material.
    pub fn map_names(&self) -> VecModel<String> {
        self.texture_roles()
            .map(str::to_owned)
            .collect::<Vec<_>>()
            .into()
    }
}

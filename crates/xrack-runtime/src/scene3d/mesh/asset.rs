//! Host mesh assets and import resource keys.

use super::animation::MeshAsset;

/// Import-time preparation for a mesh file. Both options default to false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshImportOptions {
    pub automatic_lod: bool,
    pub lightmap_uv: bool,
}

impl MeshImportOptions {
    pub fn from_operation(name: &str) -> Option<Self> {
        Self::from_operation_kind(xrack_syntax::operation::OperationKind::parse(name))
    }

    pub fn from_operation_kind(name: xrack_syntax::operation::OperationKind) -> Option<Self> {
        use xrack_syntax::operation::OperationKind;
        let [automatic_lod, lightmap_uv] = match name {
            OperationKind::MeshUrl => [false, false],
            OperationKind::MeshLodUrl => [true, false],
            OperationKind::MeshLightmapUrl => [false, true],
            OperationKind::MeshLodLightmapUrl => [true, true],
            _ => return None,
        };
        Some(Self {
            automatic_lod,
            lightmap_uv,
        })
    }
}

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

pub fn mesh_resource_key(path: &str, options: MeshImportOptions) -> String {
    let prefix = match (options.automatic_lod, options.lightmap_uv) {
        (false, false) => "asset",
        (true, false) => "asset-lod",
        (false, true) => "asset-lightmap",
        (true, true) => "asset-lod-lightmap",
    };
    format!("{prefix}:{path}")
}

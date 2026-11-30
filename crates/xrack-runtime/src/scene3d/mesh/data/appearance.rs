//! Material variants for authored appearances, tint, and instance blending.

use crate::Color;
use crate::scene3d::mesh::material::{MeshAlphaMode, MeshCullMode, MeshPbr, SceneAppearance};
use std::sync::Arc;

use super::{Mesh3D, MeshData};

impl Mesh3D {
    pub(crate) fn styled(self, style: Option<&Arc<SceneAppearance>>) -> Self {
        let Some(style) = style else {
            return self;
        };
        let Some(source) = self.material_source() else {
            return self;
        };
        let mut changed = false;
        let mut derivative_normals = Vec::with_capacity(source.materials.len());
        let materials = source
            .materials
            .iter()
            .enumerate()
            .map(|(index, material)| {
                let style = style
                    .styles(source.material_slots.get(index), index)
                    .cloned()
                    .reduce(|mut before, later| {
                        before.overlay(&later);
                        before
                    });
                let Some(resolved) = style else {
                    derivative_normals.push(false);
                    return material.clone();
                };
                changed = true;
                let prepared = resolved.prepare(material);
                let authored_basis = source.authored_tangents
                    && prepared
                        .pbr
                        .as_ref()
                        .and_then(MeshPbr::tangent_normal_map)
                        .is_some_and(|map| {
                            let texture = &map.texture;
                            texture.uv_slot == 0
                                && texture.transform.map_linear([1.0, 0.0]) == [1.0, 0.0]
                                && texture.transform.map_linear([0.0, 1.0]) == [0.0, 1.0]
                        });
                derivative_normals.push(resolved.overrides_normal_texture() && !authored_basis);
                prepared
            })
            .collect();
        if !changed {
            return self;
        }
        let mut result =
            MeshData::with_materials(source.geometry.clone(), materials, Some(style.clone()));
        result.source_materials = Some(source.materials.clone());
        result.model_blend.clone_from(&source.model_blend);
        result.derivative_normals = derivative_normals;
        result.material_slots = source.material_slots.clone();
        Self::Imported(Arc::new(result))
    }

    pub(in crate::scene3d) fn with_particle_tint(self, tint: Color) -> Option<Self> {
        if tint.0 == 0xffffffff {
            return Some(self);
        }
        let source = self.material_source()?;
        let [r, g, b] = crate::scene3d::lighting::linear_color(tint);
        let rgba = [r, g, b, f32::from(tint.0 as u8) / 255.0];
        let materials = source
            .materials
            .iter()
            .cloned()
            .map(|mut material| {
                for (value, scale) in material.base_color.iter_mut().zip(rgba) {
                    *value *= scale;
                }
                material
            })
            .collect();
        let mut result = MeshData::with_materials(source.geometry.clone(), materials, None);
        result
            .derivative_normals
            .clone_from(&source.derivative_normals);
        result.material_slots = source.material_slots.clone();
        Some(Self::Imported(Arc::new(result)))
    }

    pub(crate) fn with_instance_blending(self) -> Self {
        let builtin = matches!(self, Self::Box | Self::Sphere);
        let Some(source) = self.material_source() else {
            return self;
        };
        if source.materials.iter().all(|material| {
            matches!(
                material.effective_alpha_mode(),
                MeshAlphaMode::Blend | MeshAlphaMode::InstanceBlend { .. }
            )
        }) {
            return self;
        }
        let materials = source
            .materials
            .iter()
            .cloned()
            .map(|mut material| {
                material.alpha_mode = match material.alpha_mode {
                    MeshAlphaMode::Default => MeshAlphaMode::InstanceBlend {
                        cutoff: None,
                        builtin: false,
                        source_alpha: true,
                    },
                    MeshAlphaMode::Opaque => MeshAlphaMode::InstanceBlend {
                        cutoff: None,
                        builtin,
                        source_alpha: false,
                    },
                    MeshAlphaMode::Mask(cutoff) => MeshAlphaMode::InstanceBlend {
                        cutoff: Some(cutoff),
                        builtin,
                        source_alpha: false,
                    },
                    mode => mode,
                };
                if builtin {
                    material.pbr = None;
                    material.cull_mode = MeshCullMode::None;
                }
                material
            })
            .collect();
        let mut mesh =
            MeshData::with_materials(source.geometry.clone(), materials, source.authored.clone());
        mesh.model_blend.clone_from(&source.model_blend);
        mesh.derivative_normals
            .clone_from(&source.derivative_normals);
        mesh.material_slots = source.material_slots.clone();
        mesh.source_materials = Some(
            source
                .source_materials
                .as_ref()
                .unwrap_or(&source.materials)
                .clone(),
        );
        Self::Imported(Arc::new(mesh))
    }
}

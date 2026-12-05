//! Material assignment, named slots, and cached render metadata.

use std::sync::{Arc, OnceLock};

use super::{Mesh3D, MeshData, MeshGeometry, Primitive};
use crate::scene3d::mesh::material::{
    MeshAlphaMode, MeshCullMode, MeshDepthDraw, MeshLighting, MeshMaterial, MeshMaterialSlot,
    MeshPart, MeshPbr, MeshShader, MeshTopology, SceneAppearance, SceneItemTexture,
};

impl MeshData {
    #[doc(hidden)]
    pub fn instance_blend_primitive(&self) -> Option<Mesh3D> {
        if !matches!(&*self.materials,
            [material] if matches!(material.alpha_mode, MeshAlphaMode::InstanceBlend { builtin: true, .. })
        ) {
            return None;
        }
        match self.geometry.primitive? {
            Primitive::Box => Some(Mesh3D::Box),
            Primitive::Sphere => Some(Mesh3D::Sphere),
            _ => None,
        }
    }

    /// A bare built-in primitive keeps its ordinary surface shading when posed.
    #[doc(hidden)]
    pub fn model_blend_primitive(&self) -> Option<Mesh3D> {
        self.model_blend.as_ref()?;
        if !Arc::ptr_eq(&self.materials, model_blend_primitive_materials()) {
            return None;
        }
        match self.geometry.primitive? {
            Primitive::Box => Some(Mesh3D::Box),
            Primitive::Sphere => Some(Mesh3D::Sphere),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn uses_base_items(&self) -> bool {
        self.uses_base_items
    }

    #[doc(hidden)]
    pub fn uses_item_textures(&self) -> bool {
        !self.item_sources.is_empty()
    }

    #[doc(hidden)]
    pub fn item_sources(&self) -> &[String] {
        &self.item_sources
    }

    #[doc(hidden)]
    pub fn capture_sources(&self) -> &[crate::scene3d::effect::CaptureRequest] {
        &self.capture_sources
    }

    #[doc(hidden)]
    pub fn uses_capture_positions(&self) -> bool {
        self.capture_positions
    }

    pub(super) fn with_materials(
        geometry: Arc<MeshGeometry>,
        materials: Arc<[MeshMaterial]>,
        authored: Option<Arc<SceneAppearance>>,
    ) -> Self {
        let geometry = geometry.with_material_volume_sections(&materials);
        let mut blended_parts = Vec::new();
        let mut transmission_blur = None::<f32>;
        let mut has_opaque_parts = geometry.parts.is_empty();
        let mut raster_size = 0.0_f32;
        let mut wide_points = Vec::new();
        let mut wide_lines = Vec::new();
        let mut has_auxiliary_depth = geometry.parts.is_empty();
        let mut has_opaque_depth_prepass = geometry.parts.is_empty();
        let mut has_face_culling = false;
        let mut depth_prepasses = [false; 2];
        let mut blended_depth = false;
        let mut has_depth_writing_transmission = false;
        let mut has_volume = false;
        for (index, part) in geometry.parts.iter().enumerate() {
            let material = &materials[part.material];
            if !material.is_visible() {
                continue;
            }
            raster_size = raster_size.max(match part.topology {
                MeshTopology::Triangles => 0.0,
                MeshTopology::Points => material.point_size,
                MeshTopology::Lines => material.line_width,
            });
            match part.topology {
                MeshTopology::Points if material.point_size > 1.0 => {
                    wide_points.push(part.vertices.clone())
                }
                MeshTopology::Lines if material.line_width > 1.0 => {
                    wide_lines.push(part.vertices.clone())
                }
                _ => {}
            }
            let blended = material.is_blended();
            let writes_depth = material.depth_coverage().is_some();
            has_face_culling |= material.cull_mode != MeshCullMode::None;
            has_auxiliary_depth |= writes_depth;
            blended_depth |= writes_depth && blended;
            let transmission = (part.lighting != MeshLighting::BaseAndEmission)
                .then(|| material.transmission_blur())
                .flatten();
            has_opaque_depth_prepass |= material
                .depth_draw_mode
                .admits_opaque_prepass(blended, transmission.is_some());
            if writes_depth && material.depth_draw_mode == MeshDepthDraw::OpaquePrepass {
                depth_prepasses[usize::from(transmission.is_some())] = true;
            }
            if blended {
                blended_parts.push((index, geometry.part_centers[index]));
            }
            if let Some(blur) = transmission {
                transmission_blur = Some(transmission_blur.map_or(blur, |before| before.max(blur)));
                has_depth_writing_transmission |= !blended;
                has_volume |= material.pbr.as_ref().and_then(MeshPbr::volume).is_some();
            } else if !blended {
                has_opaque_parts = true;
            }
        }
        Self {
            geometry,
            model_blend: None,
            material_slots: Arc::from([]),
            slot_selectors: Default::default(),
            has_material_probe: materials.iter().any(|material| {
                material
                    .pbr
                    .as_ref()
                    .is_some_and(|pbr| pbr.light_probe.is_some())
            }),
            uses_base_items: materials.iter().any(|material| {
                material.base_item.is_some()
                    || material
                        .pbr
                        .as_ref()
                        .and_then(|pbr| pbr.specular_reflection.as_deref())
                        .is_some_and(|reflection| reflection.item.is_some())
            }),
            item_sources: materials
                .iter()
                .flat_map(|material| {
                    material
                        .base_item
                        .as_deref()
                        .map(SceneItemTexture::source)
                        .into_iter()
                        .chain(
                            material
                                .pbr
                                .as_ref()
                                .and_then(|pbr| pbr.specular_reflection.as_deref())
                                .and_then(|reflection| reflection.item.as_deref())
                                .map(SceneItemTexture::source),
                        )
                        .chain(material.shader.iter().flat_map(MeshShader::item_sources))
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            capture_positions: materials
                .iter()
                .filter_map(|material| material.shader.as_ref())
                .any(|shader| {
                    crate::scene3d::material_shader::MaterialHooks::from_source(&shader.source)
                        .capture_position
                        && shader
                            .capture_sources(crate::scene3d::material_shader::MAX_TEXTURES)
                            .any(|read| {
                                matches!(
                                    read.output,
                                    crate::scene3d::effect::CaptureOutput::Named(_)
                                        | crate::scene3d::effect::CaptureOutput::Builtin(
                                            crate::scene3d::effect::CaptureAttachment::Depth,
                                        )
                                )
                            })
                }),
            capture_sources: materials
                .iter()
                .filter_map(|material| material.shader.as_ref())
                .flat_map(|shader| {
                    shader.capture_sources(crate::scene3d::material_shader::MAX_TEXTURES)
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .cloned()
                .collect(),
            shader_displacement: materials
                .iter()
                .map(|material| material.vertex_parameters()[3])
                .fold(0.0, f32::max),
            instance_blended: materials
                .iter()
                .any(|material| matches!(material.alpha_mode, MeshAlphaMode::InstanceBlend { .. })),
            materials,
            source_materials: None,
            blended_parts,
            transmission_blur,
            has_opaque_parts,
            raster_size,
            wide_points: (!wide_points.is_empty()).then(|| wide_points.into()),
            wide_lines: (!wide_lines.is_empty()).then(|| wide_lines.into()),
            has_auxiliary_depth,
            has_opaque_depth_prepass,
            has_face_culling,
            depth_prepasses,
            blended_depth,
            has_depth_writing_transmission,
            has_volume,
            authored,
            derivative_normals: Vec::new(),
        }
    }
}

pub(in crate::scene3d::mesh) fn default_mesh_material() -> MeshMaterial {
    MeshMaterial {
        point_size: 1.0,
        line_width: 1.0,
        opacity: 1.0,
        opacity_texture: None,
        invert_opacity_map_value: false,
        shader: None,
        channels: Default::default(),
        vertex_colors: true,
        vertex_masks: Default::default(),
        cull_mode: MeshCullMode::Back,
        depth_draw_mode: Default::default(),
        blend_mode: Default::default(),
        base_color: [1.0; 4],
        base_texture: None,
        base_item: None,
        alpha_mode: MeshAlphaMode::Opaque,
        pbr: Some(MeshPbr::principled()),
    }
}

pub(super) fn model_blend_primitive_materials() -> &'static Arc<[MeshMaterial]> {
    static MATERIALS: OnceLock<Arc<[MeshMaterial]>> = OnceLock::new();
    MATERIALS.get_or_init(|| {
        Arc::from([MeshMaterial {
            cull_mode: MeshCullMode::None,
            pbr: None,
            ..default_mesh_material()
        }])
    })
}

impl Mesh3D {
    pub(in crate::scene3d) fn material_source(&self) -> Option<&Arc<MeshData>> {
        let builtin = |mesh: &Mesh3D| {
            let vertices = mesh.vertices().to_vec();
            let parts = vec![MeshPart {
                lighting: Default::default(),
                topology: crate::scene3d::MeshTopology::Triangles,
                vertices: 0..vertices.len(),
                material: 0,
                volume_inverse: None,
            }];
            let materials = vec![default_mesh_material()];
            let Self::Imported(mut source) =
                Self::imported(vertices, Vec::new(), parts, materials).ok()?
            else {
                return None;
            };
            Arc::get_mut(&mut Arc::get_mut(&mut source)?.geometry)?.primitive = mesh.primitive();
            Some(source)
        };
        static BOX: OnceLock<Option<Arc<MeshData>>> = OnceLock::new();
        static SPHERE: OnceLock<Option<Arc<MeshData>>> = OnceLock::new();
        match self {
            Self::Box => BOX.get_or_init(|| builtin(self)).as_ref(),
            Self::Sphere => SPHERE.get_or_init(|| builtin(self)).as_ref(),
            Self::Imported(data) => Some(data),
        }
    }

    #[doc(hidden)]
    pub fn material_slots(&self) -> &[MeshMaterialSlot] {
        match self {
            Self::Imported(data) => &data.material_slots,
            _ => &[],
        }
    }

    pub(in crate::scene3d::mesh) fn slot_selectors(&self) -> &[String] {
        match self {
            Self::Imported(data) => data.slot_selectors.get_or_init(|| {
                crate::scene3d::mesh::catalog::material_slots(std::slice::from_ref(self)).into()
            }),
            _ => &[],
        }
    }

    #[doc(hidden)]
    pub fn with_material_slots(mut self, slots: Arc<[MeshMaterialSlot]>) -> Option<Self> {
        if slots.is_empty() {
            return Some(self);
        }
        let Self::Imported(mesh) = &mut self else {
            return None;
        };
        let data = Arc::get_mut(mesh)?;
        if slots.len() != data.materials.len() {
            return None;
        }
        data.material_slots = slots;
        data.slot_selectors.take();
        Some(self)
    }

    #[doc(hidden)]
    pub fn uses_base_items(&self) -> bool {
        matches!(self, Self::Imported(mesh) if mesh.uses_base_items())
    }

    #[doc(hidden)]
    pub fn has_material_probe(&self) -> bool {
        matches!(self, Self::Imported(mesh) if mesh.has_material_probe)
    }

    pub fn materials(&self) -> &[MeshMaterial] {
        match self {
            Self::Imported(mesh) => &mesh.materials,
            _ => &[],
        }
    }

    /// Authored normal maps use the exact transformed UV derivatives.
    #[doc(hidden)]
    pub fn uses_vertex_tangents(&self, material: usize) -> bool {
        matches!(self, Self::Imported(mesh) if !mesh.tangents.is_empty()
            && !mesh.derivative_normals.get(material).copied().unwrap_or(false))
    }
}

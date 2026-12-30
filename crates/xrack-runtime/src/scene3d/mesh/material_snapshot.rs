use std::{
    ops::Deref,
    sync::{Arc, LazyLock},
};

use super::{
    data::{Mesh3D, default_mesh_material},
    material::{
        MeshAlphaMode, MeshClearcoat, MeshCullMode, MeshDielectric, MeshDiffuseTransmission,
        MeshIridescence, MeshMaterial, MeshPbr, MeshSheen, MeshTexture, MeshVolume, MeshWorkflow,
        SceneMaterial, SceneMaterialMaps, SceneTexture, SlotSelector, mip_encode,
    },
    texture_data::TextureData2D,
};
use crate::{Color, VecModel, Vector3D};

/// Imported material factors before scene-level overrides and lighting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshMaterial3D(Option<Arc<MeshMaterial3DData>>);

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct MeshMaterial3DData {
    pub valid: bool,
    pub source_index: i64,
    pub slot: String,
    pub name: String,
    pub workflow: String,
    pub base_color: Color,
    pub base_color_map: TextureData2D,
    pub opacity: f64,
    pub alpha_mode: String,
    pub alpha_cutoff: f64,
    pub metalness: f64,
    pub roughness: f64,
    pub glossiness: f64,
    pub emissive_factor: Vector3D,
    pub double_sided: bool,
    material: Option<MeshMaterial>,
    maps: Box<[(&'static str, TextureData2D)]>,
}

impl Default for MeshMaterial3DData {
    fn default() -> Self {
        Self {
            valid: false,
            source_index: -1,
            slot: String::new(),
            name: String::new(),
            workflow: String::new(),
            base_color: Color::default(),
            base_color_map: TextureData2D::default(),
            opacity: 0.0,
            alpha_mode: String::new(),
            alpha_cutoff: 0.0,
            metalness: 0.0,
            roughness: 0.0,
            glossiness: 0.0,
            emissive_factor: Vector3D::default(),
            double_sided: false,
            material: None,
            maps: Box::default(),
        }
    }
}

impl Deref for MeshMaterial3D {
    type Target = MeshMaterial3DData;

    fn deref(&self) -> &Self::Target {
        static MISSING: LazyLock<MeshMaterial3DData> = LazyLock::new(Default::default);
        self.0.as_deref().unwrap_or(&MISSING)
    }
}

impl MeshMaterial3D {
    /// Create a reusable material from declarative settings and the PBR defaults.
    #[doc(hidden)]
    pub fn from_style(style: Option<SceneMaterial>) -> Self {
        style.map_or_else(Self::default, |style| {
            let material = style.normalized().prepare(&default_mesh_material());
            Self::from_material(-1, String::new(), String::new(), material)
        })
    }

    /// Apply declarative overrides while retaining the snapshot's source identity.
    #[doc(hidden)]
    pub fn with_style(&self, style: Option<SceneMaterial>) -> Self {
        let (Some(source), Some(style)) = (self.material(), style) else {
            return self.clone();
        };
        let edited = style.normalized().prepare(source);
        if edited == *source {
            return self.clone();
        }
        Self::from_material(
            self.source_index,
            self.slot.clone(),
            self.name.clone(),
            edited,
        )
    }

    pub(super) fn material(&self) -> Option<&MeshMaterial> {
        self.0.as_ref()?.material.as_ref()
    }

    fn pbr(&self) -> Option<&MeshPbr> {
        self.material()?.pbr.as_ref()
    }

    fn dielectric(&self) -> Option<&MeshDielectric> {
        self.pbr()?.dielectric.as_deref()
    }

    fn coat(&self) -> Option<&MeshClearcoat> {
        self.pbr()?.clearcoat.as_ref()
    }

    fn volume(&self) -> Option<&MeshVolume> {
        self.pbr()?.volume()
    }

    fn sheen(&self) -> Option<&MeshSheen> {
        self.pbr()?.sheen.as_deref()
    }

    fn iridescence(&self) -> Option<&MeshIridescence> {
        self.pbr()?.iridescence.as_deref()
    }

    fn diffuse_transmission_term(&self) -> Option<&MeshDiffuseTransmission> {
        self.pbr()?.diffuse_transmission.as_deref()
    }

    pub fn normal_strength(&self) -> f64 {
        f64::from(
            self.pbr()
                .and_then(|pbr| pbr.normal_map.as_ref())
                .map_or(1.0, |normal| normal.scale),
        )
    }

    pub fn clearcoat_normal_strength(&self) -> f64 {
        f64::from(
            self.coat()
                .and_then(|coat| coat.normal_map.as_ref())
                .map_or(1.0, |normal| normal.scale),
        )
    }

    pub fn occlusion_amount(&self) -> f64 {
        f64::from(self.pbr().map_or(1.0, |pbr| pbr.occlusion_strength))
    }

    pub fn specular_amount(&self) -> f64 {
        f64::from(self.dielectric().map_or(1.0, |term| term.specular))
    }

    pub fn specular_tint(&self) -> f64 {
        f64::from(self.dielectric().map_or(0.0, |term| term.tint))
    }

    pub fn specular_color(&self) -> Color {
        linear_swatch(self.dielectric().map_or([1.0; 3], |term| term.color))
    }

    pub fn clearcoat(&self) -> f64 {
        f64::from(self.coat().map_or(0.0, |coat| coat.amount))
    }

    pub fn clearcoat_roughness(&self) -> f64 {
        f64::from(self.coat().map_or(0.0, |coat| coat.roughness))
    }

    pub fn transmission(&self) -> f64 {
        f64::from(
            self.pbr()
                .and_then(|pbr| pbr.transmission.as_deref())
                .map_or(0.0, |term| term.factor),
        )
    }

    pub fn index_of_refraction(&self) -> f64 {
        f64::from(
            self.pbr()
                .map_or(MeshDielectric::DEFAULT_IOR, |pbr| pbr.index_of_refraction()),
        )
    }

    pub fn thickness(&self) -> f64 {
        f64::from(self.volume().map_or(0.0, |volume| volume.thickness))
    }

    pub fn attenuation_distance(&self) -> f64 {
        f64::from(
            self.volume()
                .and_then(|volume| volume.attenuation_distance)
                .unwrap_or(0.0),
        )
    }

    pub fn attenuation_color(&self) -> Color {
        linear_swatch(
            self.volume()
                .map_or([1.0; 3], |volume| volume.attenuation_color),
        )
    }

    pub fn dispersion(&self) -> f64 {
        f64::from(self.volume().map_or(0.0, |volume| volume.dispersion))
    }

    pub fn anisotropy_strength(&self) -> f64 {
        f64::from(
            self.pbr()
                .and_then(|pbr| pbr.anisotropy.as_deref())
                .map_or(0.0, |term| term.strength),
        )
    }

    pub fn anisotropy_rotation(&self) -> f64 {
        f64::from(
            self.pbr()
                .and_then(|pbr| pbr.anisotropy.as_deref())
                .map_or(0.0, |term| term.rotation),
        )
        .to_degrees()
    }

    pub fn sheen_color(&self) -> Color {
        linear_swatch(self.sheen().map_or([0.0; 3], |sheen| sheen.color))
    }

    fn scattering(&self) -> super::material::MeshScattering {
        self.pbr()
            .and_then(|p| p.scattering.as_deref())
            .copied()
            .unwrap_or_default()
    }

    pub fn subsurface(&self) -> f64 {
        self.scattering().subsurface.into()
    }

    pub fn subsurface_radius(&self) -> f64 {
        self.scattering().radius_mm.into()
    }

    pub fn hair_strength(&self) -> f64 {
        self.scattering().hair_strength.into()
    }

    pub fn hair_tangent(&self) -> Vector3D {
        let [x, y, z] = self.scattering().hair_tangent.map(f64::from);
        Vector3D::new(x, y, z)
    }

    pub fn sheen_roughness(&self) -> f64 {
        f64::from(self.sheen().map_or(0.0, |sheen| sheen.roughness))
    }

    pub fn diffuse_transmission(&self) -> f64 {
        f64::from(
            self.diffuse_transmission_term()
                .map_or(0.0, |term| term.factor),
        )
    }

    pub fn diffuse_transmission_color(&self) -> Color {
        linear_swatch(
            self.diffuse_transmission_term()
                .map_or([1.0; 3], |term| term.color),
        )
    }

    pub fn iridescence_factor(&self) -> f64 {
        f64::from(self.iridescence().map_or(0.0, |film| film.factor))
    }

    pub fn iridescence_index_of_refraction(&self) -> f64 {
        f64::from(self.iridescence().map_or(1.3, |film| film.ior))
    }

    pub fn iridescence_thickness_minimum(&self) -> f64 {
        f64::from(
            self.iridescence()
                .map_or(100.0, |film| film.thickness_nm[0]),
        )
    }

    pub fn iridescence_thickness_maximum(&self) -> f64 {
        f64::from(
            self.iridescence()
                .map_or(400.0, |film| film.thickness_nm[1]),
        )
    }

    /// Texture roles present in the selected source material.
    pub fn map_names(&self) -> VecModel<String> {
        self.maps
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect::<Vec<_>>()
            .into()
    }

    /// Image, sampler and UV mapping attached to a material role.
    pub fn map(&self, role: &str) -> TextureData2D {
        self.maps
            .iter()
            .find(|(name, _)| *name == role)
            .map_or_else(TextureData2D::default, |(_, map)| map.clone())
    }

    /// Replace a named texture role with the image, sampler and UV settings of `data`.
    pub fn with_map(&self, role: &str, data: &TextureData2D) -> Self {
        let sampler = SceneTexture {
            data: Some(data),
            ..SceneTexture::default().with_source_settings(data, true)
        };
        let Some(texture) = sampler.prepare(|_| None) else {
            return self.clone();
        };
        self.edit_map(role, Some(texture))
    }

    /// Remove one texture role while preserving the other textures and factors.
    pub fn without_map(&self, role: &str) -> Self {
        if !self.maps.iter().any(|(name, _)| *name == role) {
            return self.clone();
        }
        self.edit_map(role, None)
    }

    fn edit_map(&self, role: &str, map: Option<MeshTexture>) -> Self {
        let mut maps = SceneMaterialMaps::default();
        let Some(slot) = maps.slot_mut(role) else {
            return self.clone();
        };
        *slot = Some(map);
        self.with_style(Some(SceneMaterial {
            maps: Some(Arc::new(maps)),
            ..Default::default()
        }))
    }

    pub(super) fn find(meshes: &[Mesh3D], selectors: &[String], selector: &str) -> Self {
        let Some(target) = SlotSelector::parse(selector) else {
            return Self::default();
        };
        if let SlotSelector::Name(name) = &target {
            let escaped = if name.starts_with('#') || name.starts_with("name:") {
                format!("name:{name}")
            } else {
                name.clone()
            };
            if !selectors.contains(&escaped) {
                return Self::default();
            }
        }
        for mesh in meshes {
            for (index, material) in mesh.materials().iter().enumerate() {
                let slot = mesh.material_slots().get(index);
                if target.matches(slot, index as u32) {
                    let source = slot.map_or(Some(index as u32), |slot| slot.source_index);
                    return Self::from_material(
                        source.map_or(-1, i64::from),
                        source.map_or_else(|| "#default".into(), |index| format!("#{index}")),
                        slot.and_then(|slot| slot.name.as_deref())
                            .unwrap_or_default()
                            .to_owned(),
                        material.clone(),
                    );
                }
            }
        }
        Self::default()
    }

    fn from_material(
        source_index: i64,
        slot: String,
        name: String,
        material: MeshMaterial,
    ) -> Self {
        let [r, g, b, a] = material.base_color;
        let base_color = Color(u32::from_be_bytes([
            mip_encode(r, true),
            mip_encode(g, true),
            mip_encode(b, true),
            (a * 255.0).round() as u8,
        ]));
        let (workflow, metalness, roughness, emissive_factor) = match &material.pbr {
            Some(pbr) => {
                let workflow = match pbr.workflow {
                    MeshWorkflow::MetallicRoughness => "metallic-roughness",
                    MeshWorkflow::SpecularGlossiness => "specular-glossiness",
                };
                let [x, y, z] = pbr.emissive.map(f64::from);
                (
                    workflow,
                    f64::from(pbr.metallic),
                    f64::from(pbr.roughness),
                    Vector3D::new(x, y, z),
                )
            }
            None => ("unlit", 0.0, 0.0, Vector3D::default()),
        };
        let alpha_mode = match material.alpha_mode {
            MeshAlphaMode::Default => "default",
            MeshAlphaMode::Opaque => "opaque",
            MeshAlphaMode::Mask(_) => "mask",
            MeshAlphaMode::Blend | MeshAlphaMode::InstanceBlend { .. } => "blend",
        };
        let maps: Box<[_]> = xrack_syntax::builtins::SCENE_MATERIAL_MAP_FIELDS
            .iter()
            .filter_map(|&name| {
                let map = source_map(&material, name)?;
                Some((name, TextureData2D::from_mesh_texture(map)))
            })
            .collect();
        let base_color_map = maps
            .iter()
            .find(|(name, _)| *name == "base-color-map")
            .map_or_else(TextureData2D::default, |(_, map)| map.clone());
        Self(Some(Arc::new(MeshMaterial3DData {
            valid: true,
            source_index,
            slot,
            name,
            workflow: workflow.into(),
            base_color,
            base_color_map,
            opacity: f64::from(material.opacity),
            alpha_mode: alpha_mode.into(),
            alpha_cutoff: f64::from(material.alpha_mode.cutoff().unwrap_or(0.0)),
            metalness,
            roughness,
            glossiness: if material.pbr.is_some() {
                1.0 - roughness
            } else {
                0.0
            },
            emissive_factor,
            double_sided: material.cull_mode == MeshCullMode::None,
            material: Some(material),
            maps,
        })))
    }
}

fn linear_swatch(color: [f32; 3]) -> Color {
    let [r, g, b] = color.map(|value| mip_encode(value, true));
    Color(u32::from_be_bytes([r, g, b, 255]))
}

fn source_map<'a>(material: &'a MeshMaterial, name: &str) -> Option<&'a MeshTexture> {
    match name {
        "base-color-map" => return material.base_texture.as_ref(),
        "opacity-map" => return material.opacity_texture.as_ref(),
        _ => {}
    }
    let pbr = material.pbr.as_ref()?;
    match name {
        "height-map" => Some(&pbr.height_map.as_ref()?.texture),
        "sheen-color-map" => pbr.sheen.as_ref()?.color_texture.as_ref(),
        "sheen-roughness-map" => pbr.sheen.as_ref()?.roughness_texture.as_ref(),
        "diffuse-transmission-map" => pbr.diffuse_transmission.as_ref()?.factor_texture.as_ref(),
        "diffuse-transmission-color-map" => {
            pbr.diffuse_transmission.as_ref()?.color_texture.as_ref()
        }
        "iridescence-map" => pbr.iridescence.as_ref()?.factor_texture.as_ref(),
        "iridescence-thickness-map" => pbr.iridescence.as_ref()?.thickness_texture.as_ref(),
        "metallic-roughness-map" if pbr.workflow == MeshWorkflow::MetallicRoughness => {
            pbr.surface_texture.as_ref()
        }
        "metalness-map" => pbr.separate_surface_maps.as_ref()?.metalness.as_ref(),
        "roughness-map" => pbr.separate_surface_maps.as_ref()?.roughness.as_ref(),
        "glossiness-map" if pbr.workflow == MeshWorkflow::SpecularGlossiness => {
            pbr.surface_texture.as_ref()
        }
        "emissive-map" => pbr.emissive_texture.as_ref(),
        "occlusion-map" => pbr.occlusion_texture.as_ref(),
        "normal-map" => Some(&pbr.normal_map.as_ref()?.texture),
        "clearcoat-map" => pbr.clearcoat.as_ref()?.amount_texture.as_ref(),
        "clearcoat-roughness-map" => pbr.clearcoat.as_ref()?.roughness_texture.as_ref(),
        "clearcoat-normal-map" => Some(&pbr.clearcoat.as_ref()?.normal_map.as_ref()?.texture),
        "transmission-map" => pbr.transmission.as_ref()?.texture.as_ref(),
        "specular-map" => pbr.dielectric.as_ref()?.specular_texture.as_ref(),
        "specular-color-map" => pbr.dielectric.as_ref()?.color_texture.as_ref(),
        "specular-reflection-map" => pbr.specular_reflection.as_ref()?.image.as_ref(),
        "thickness-map" => pbr.transmission.as_ref()?.volume.as_ref()?.texture.as_ref(),
        "anisotropy-map" => pbr.anisotropy.as_ref()?.texture.as_ref(),
        _ => None,
    }
}

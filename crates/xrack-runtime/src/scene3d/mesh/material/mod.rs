//! Material data shared by 3D resources, rendering, and picking.

mod coverage;
mod layers;
mod pixels;
mod sampling;

use layers::factor;
pub(super) use pixels::{mip_color_decode, mip_encode, mip_extents};
pub use sampling::texture_resource_key;

#[cfg(not(xrack_compiler_data))]
mod bindings;
use super::{basis::MeshBasisTexture, blocks::MeshTextureBlocks, texture_data::TextureData2D};
use crate::{
    Color, MeshMaterial3D, Vector3D,
    scene3d::effect::{BufferInput, CaptureRequest, ExternalTexture},
    scene3d::material_shader::{MAX_TEXTURES, MaterialHooks},
    scene3d::{EnvironmentProbe, lighting::linear_color},
};
use std::{
    io::Read,
    ops::Range,
    sync::{Arc, OnceLock},
};

pub const MAX_MESH_TEXTURE_DIMENSION: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureWrap {
    Clamp,
    Repeat,
    Mirror,
}

impl TextureWrap {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Clamp => "clamp",
            Self::Repeat => "repeat",
            Self::Mirror => "mirror",
        }
    }

    pub(crate) fn parse(mode: &str) -> Option<Self> {
        match mode {
            "clamp" => Some(Self::Clamp),
            "repeat" => Some(Self::Repeat),
            "mirror" => Some(Self::Mirror),
            _ => None,
        }
    }

    fn offset(self, texel: i64, size: i64) -> usize {
        (match self {
            Self::Clamp => texel.clamp(0, size - 1),
            Self::Repeat => texel.rem_euclid(size),
            Self::Mirror => {
                let repeated = texel.rem_euclid(2 * size);
                repeated.min(2 * size - 1 - repeated)
            }
        }) as usize
    }

    fn coordinate(self, value: f64) -> f64 {
        match self {
            Self::Clamp => value.clamp(0.0, 1.0),
            Self::Repeat => value.rem_euclid(1.0),
            Self::Mirror => value.rem_euclid(2.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureFilter {
    Nearest,
    Linear,
}

impl TextureFilter {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Linear => "linear",
        }
    }

    pub(crate) fn parse(mode: &str) -> Self {
        if mode == "nearest" {
            Self::Nearest
        } else {
            Self::Linear
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureColorSpace {
    Linear,
    Srgb,
}

impl TextureColorSpace {
    pub const ALL: [Self; 2] = [Self::Linear, Self::Srgb];

    pub const fn slot(self) -> usize {
        self as usize
    }
}

#[derive(Debug)]
pub struct MeshImage {
    size: [u32; 2],
    pixels: MeshPixels,
    mips: [OnceLock<Box<[u8]>>; 2],
}

#[derive(Debug)]
enum MeshPixels {
    Rgba {
        base: Arc<Vec<u8>>,
        authored_levels: Option<u32>,
    },
    Compressed(Encoded<CompressedPixels>),
    Basis(Encoded<MeshBasisTexture>),
}

// Attach the decoder when the asset is constructed. Reading ordinary UI
// pixels then has no direct call edge to the KTX or Basis transcoders.
#[derive(Debug)]
struct Encoded<T> {
    data: Box<T>,
    read: fn(&T, [u32; 2]) -> &[u8],
}

#[derive(Debug)]
struct CompressedPixels {
    blocks: MeshTextureBlocks,
    rgba: OnceLock<Box<[u8]>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureTransform {
    pub rows: [[f32; 3]; 2],
}

#[derive(Clone, Debug)]
pub struct MeshTexture {
    pub image: Arc<MeshImage>,
    pub sampling: TextureSampling,
    /// Texture coordinate slot in the prepared vertex buffer.
    pub uv_slot: u8,
    pub transform: TextureTransform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureSampling {
    pub wrap: [TextureWrap; 2],
    pub min_filter: TextureFilter,
    pub mag_filter: TextureFilter,
    /// None restricts sampling to the base level.
    pub mip_filter: Option<TextureFilter>,
    pub max_anisotropy: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneItemTexture {
    source: Arc<str>,
    pub sampling: TextureSampling,
    pub uv_slot: u8,
    pub transform: TextureTransform,
}

/// Material sampler and UV parameters in authored coordinates.
#[doc(hidden)]
pub struct SceneTexture<'a> {
    pub source: &'a str,
    pub data: Option<&'a TextureData2D>,
    pub wrap_u: &'a str,
    pub wrap_v: &'a str,
    pub min_filter: &'a str,
    pub mag_filter: &'a str,
    pub mip_filter: &'a str,
    pub max_anisotropy: i64,
    pub uv_set: i64,
    pub uv_scale_u: f64,
    pub uv_scale_v: f64,
    pub uv_pivot_u: f64,
    pub uv_pivot_v: f64,
    pub uv_offset_u: f64,
    pub uv_offset_v: f64,
    pub uv_rotation: f64,
    pub uv_flip_u: bool,
    pub uv_flip_v: bool,
    pub inherited_uv_transform: Option<TextureTransform>,
}

#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneMaterialMaps {
    // None inherits. Some(None) clears the inherited map.
    pub base_color_map: Option<Option<MeshTexture>>,
    pub opacity_map: Option<Option<MeshTexture>>,
    pub height_map: Option<Option<MeshTexture>>,
    pub sheen_color_map: Option<Option<MeshTexture>>,
    pub sheen_roughness_map: Option<Option<MeshTexture>>,
    pub diffuse_transmission_map: Option<Option<MeshTexture>>,
    pub diffuse_transmission_color_map: Option<Option<MeshTexture>>,
    pub iridescence_map: Option<Option<MeshTexture>>,
    pub iridescence_thickness_map: Option<Option<MeshTexture>>,
    pub metallic_roughness_map: Option<Option<MeshTexture>>,
    pub metalness_map: Option<Option<MeshTexture>>,
    pub roughness_map: Option<Option<MeshTexture>>,
    pub glossiness_map: Option<Option<MeshTexture>>,
    pub emissive_map: Option<Option<MeshTexture>>,
    pub occlusion_map: Option<Option<MeshTexture>>,
    pub normal_map: Option<Option<MeshTexture>>,
    pub clearcoat_map: Option<Option<MeshTexture>>,
    pub clearcoat_roughness_map: Option<Option<MeshTexture>>,
    pub clearcoat_normal_map: Option<Option<MeshTexture>>,
    pub transmission_map: Option<Option<MeshTexture>>,
    pub thickness_map: Option<Option<MeshTexture>>,
    pub anisotropy_map: Option<Option<MeshTexture>>,
    pub specular_color_map: Option<Option<MeshTexture>>,
    pub specular_reflection_map: Option<Option<MeshTexture>>,
    pub specular_map: Option<Option<MeshTexture>>,
}

/// Color compositing, independent of a material's alpha coverage.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MeshBlendMode {
    #[default]
    SourceOver,
    Screen,
    Multiply,
}

impl MeshBlendMode {
    #[doc(hidden)]
    pub fn named(value: &str) -> Option<Self> {
        match value {
            "source-over" => Some(Self::SourceOver),
            "screen" => Some(Self::Screen),
            "multiply" => Some(Self::Multiply),
            _ => None,
        }
    }
}

/// Controls when a material contributes to the scene depth.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MeshDepthDraw {
    #[default]
    OpaqueOnly,
    Always,
    Never,
    OpaquePrepass,
}

impl MeshDepthDraw {
    #[doc(hidden)]
    pub fn named(value: &str) -> Option<Self> {
        match value {
            "opaque-only" => Some(Self::OpaqueOnly),
            "always" => Some(Self::Always),
            "never" => Some(Self::Never),
            "opaque-prepass" => Some(Self::OpaquePrepass),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn writes_color_depth(self, blended: bool) -> bool {
        match self {
            Self::OpaqueOnly => !blended,
            Self::Always => true,
            Self::Never | Self::OpaquePrepass => false,
        }
    }

    #[doc(hidden)]
    pub fn admits_opaque_prepass(self, blended: bool, transmission: bool) -> bool {
        !blended && !transmission && self.writes_color_depth(false)
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MeshDepthCoverage {
    Opaque,
    Mask,
    NonzeroAlpha,
    OpaqueAlpha,
}

impl MeshDepthCoverage {
    pub fn samples_alpha(self) -> bool {
        self != Self::Opaque
    }
}

/// Which winding to discard after projecting a triangle.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MeshCullMode {
    #[default]
    Back,
    Front,
    None,
}

impl MeshCullMode {
    #[doc(hidden)]
    pub fn named(value: &str) -> Option<Self> {
        match value {
            "back" => Some(Self::Back),
            "front" => Some(Self::Front),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub(crate) fn accepts(self, front: bool) -> bool {
        match self {
            Self::Back => front,
            Self::Front => !front,
            Self::None => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum TextureChannel {
    Red,
    Green,
    Blue,
    Alpha,
    Rgb,
}

impl TextureChannel {
    fn named(name: &str) -> Option<Self> {
        match name {
            "r" => Some(Self::Red),
            "g" => Some(Self::Green),
            "b" => Some(Self::Blue),
            "a" => Some(Self::Alpha),
            "rgb" => Some(Self::Rgb),
            _ => None,
        }
    }
}

/// Texture roles that support a material-level channel override.
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub enum MaterialChannel {
    BaseColor,
    Emissive,
    Metalness,
    Roughness,
    Occlusion,
    Specular,
    SpecularColor,
    Transmission,
    Thickness,
    Clearcoat,
    ClearcoatRoughness,
    Glossiness,
    Opacity,
    Height,
    Iridescence,
    IridescenceThickness,
    SheenRoughness,
    DiffuseTransmission,
}

const CHANNEL_FIELDS: [(&str, TextureChannel); 18] = [
    ("base-color-channel", TextureChannel::Rgb),
    ("emissive-channel", TextureChannel::Rgb),
    ("metalness-channel", TextureChannel::Blue),
    ("roughness-channel", TextureChannel::Green),
    ("occlusion-channel", TextureChannel::Red),
    ("specular-channel", TextureChannel::Alpha),
    ("specular-color-channel", TextureChannel::Rgb),
    ("transmission-channel", TextureChannel::Red),
    ("thickness-channel", TextureChannel::Green),
    ("clearcoat-channel", TextureChannel::Red),
    ("clearcoat-roughness-channel", TextureChannel::Green),
    ("glossiness-channel", TextureChannel::Alpha),
    ("opacity-channel", TextureChannel::Alpha),
    ("height-channel", TextureChannel::Red),
    ("iridescence-channel", TextureChannel::Red),
    ("iridescence-thickness-channel", TextureChannel::Green),
    ("sheen-roughness-channel", TextureChannel::Alpha),
    ("diffuse-transmission-channel", TextureChannel::Alpha),
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MaterialChannels {
    overrides: [Option<TextureChannel>; CHANNEL_FIELDS.len()],
}

impl MaterialChannels {
    #[doc(hidden)]
    pub fn from_fields<'a>(fields: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut result = Self::default();
        for (name, value) in fields {
            if let Some(index) = CHANNEL_FIELDS.iter().position(|(field, _)| *field == name) {
                result.overrides[index] = TextureChannel::named(value).filter(|channel| {
                    *channel != TextureChannel::Rgb
                        || CHANNEL_FIELDS[index].1 == TextureChannel::Rgb
                });
            }
        }
        result
    }

    pub fn channel(&self, role: MaterialChannel) -> TextureChannel {
        let index = role as usize;
        self.overrides[index].unwrap_or(CHANNEL_FIELDS[index].1)
    }

    fn overlay(&mut self, later: Self) {
        for (value, over) in self.overrides.iter_mut().zip(later.overrides) {
            *value = over.or(*value);
        }
    }

    #[doc(hidden)]
    pub fn authored_fields(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        CHANNEL_FIELDS
            .iter()
            .zip(self.overrides)
            .filter_map(|((name, _), channel)| {
                let value = match channel? {
                    TextureChannel::Red => "r",
                    TextureChannel::Green => "g",
                    TextureChannel::Blue => "b",
                    TextureChannel::Alpha => "a",
                    TextureChannel::Rgb => "rgb",
                };
                Some((*name, value))
            })
    }

    /// Four bits per role, with eight roles per uniform word.
    #[doc(hidden)]
    pub fn gpu_words(&self) -> [u32; 4] {
        let mut words = [0; 4];
        for (index, (_, default)) in CHANNEL_FIELDS.iter().enumerate() {
            let channel = self.overrides[index].unwrap_or(*default);
            words[index / 8] |= (channel as u32) << (4 * (index % 8));
        }
        words
    }

    #[doc(hidden)]
    pub fn has_remapping(&self) -> bool {
        self.overrides
            .iter()
            .zip(CHANNEL_FIELDS)
            // Packed scalar channels are selected during GPU upload.
            .take(MaterialChannel::Opacity as usize)
            .any(|(channel, (_, default))| channel.is_some_and(|value| value != default))
    }
}

// Order matches the vertex-mask role indices in scene.wgsl.
const VERTEX_MASK_FIELDS: [&str; 10] = [
    "vertex-metalness-channel",
    "vertex-roughness-channel",
    "vertex-occlusion-channel",
    "vertex-specular-channel",
    "vertex-normal-channel",
    "vertex-clearcoat-channel",
    "vertex-clearcoat-roughness-channel",
    "vertex-clearcoat-normal-channel",
    "vertex-transmission-channel",
    "vertex-thickness-channel",
];

/// Per-role vertex color multipliers. Three bits encode inherit, none or RGBA.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VertexColorMasks(u32);

impl VertexColorMasks {
    const OPTIONS: [&'static str; 6] = ["", "none", "r", "g", "b", "a"];

    #[doc(hidden)]
    pub fn from_fields<'a>(fields: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut result = Self::default();
        for (name, channel) in fields {
            if let Some(role) = VERTEX_MASK_FIELDS.iter().position(|field| *field == name)
                && let Some(value) = Self::OPTIONS.iter().position(|option| *option == channel)
            {
                result.set(role, value as u32);
            }
        }
        result
    }

    fn field(&self, role: usize) -> u32 {
        (self.0 >> (3 * role)) & 7
    }

    fn set(&mut self, role: usize, value: u32) {
        let shift = 3 * role;
        self.0 = (self.0 & !(7 << shift)) | (value << shift);
    }

    fn overlay(&mut self, later: Self) {
        if later.0 == 0 {
            return;
        }
        for role in 0..VERTEX_MASK_FIELDS.len() {
            let value = later.field(role);
            if value != 0 {
                self.set(role, value);
            }
        }
    }

    fn masks_metalness(&self) -> bool {
        self.field(0) >= 2
    }

    #[doc(hidden)]
    pub fn masks_roughness(&self) -> bool {
        self.field(1) >= 2
    }

    #[doc(hidden)]
    pub fn masks_clearcoat_roughness(&self) -> bool {
        self.field(6) >= 2
    }

    pub(crate) fn metalness(&self, color: [f32; 4]) -> f32 {
        self.multiplier(0, color)
    }

    pub(crate) fn specular(&self, color: [f32; 4]) -> f32 {
        self.multiplier(3, color)
    }

    fn multiplier(&self, role: usize, color: [f32; 4]) -> f32 {
        match self.field(role) {
            channel @ 2..=5 => color[(channel - 2) as usize].clamp(0.0, 1.0),
            _ => 1.0,
        }
    }

    #[doc(hidden)]
    pub fn authored_fields(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        VERTEX_MASK_FIELDS
            .into_iter()
            .enumerate()
            .filter_map(|(role, name)| {
                let value = self.field(role) as usize;
                (value != 0).then(|| (name, Self::OPTIONS[value]))
            })
    }

    #[doc(hidden)]
    pub fn gpu_word(&self, vertex_colors: bool) -> u32 {
        self.0 | (u32::from(!vertex_colors) << 31)
    }

    #[doc(hidden)]
    pub fn uses_vertex_masks(&self) -> bool {
        (0..VERTEX_MASK_FIELDS.len()).any(|role| self.field(role) >= 2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshMaterial {
    /// Diameter of point primitives in render-target pixels.
    pub point_size: f32,
    /// Width of line primitives in render-target pixels.
    pub line_width: f32,
    pub base_color: [f32; 4],
    pub opacity: f32,
    pub opacity_texture: Option<MeshTexture>,
    pub invert_opacity_map_value: bool,
    pub base_texture: Option<MeshTexture>,
    pub base_item: Option<Arc<SceneItemTexture>>,
    pub channels: MaterialChannels,
    pub vertex_colors: bool,
    pub vertex_masks: VertexColorMasks,
    pub alpha_mode: MeshAlphaMode,
    pub blend_mode: MeshBlendMode,
    pub depth_draw_mode: MeshDepthDraw,
    pub cull_mode: MeshCullMode,
    /// Absent for glTF KHR_materials_unlit.
    pub pbr: Option<MeshPbr>,
    pub shader: Option<MeshShader>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshShader {
    pub source: Arc<str>,
    pub parameters: [f32; 3],
    pub displacement: f32,
    pub textures: Arc<[BufferInput]>,
}

impl MeshShader {
    pub fn vertex_program(&self) -> Option<&Arc<str>> {
        MaterialHooks::from_source(&self.source)
            .vertex
            .then_some(&self.source)
    }

    pub fn vertex_parameters(&self) -> [f32; 4] {
        let [x, y, z] = self.parameters;
        [x, y, z, self.displacement]
    }

    pub fn capture_sources(&self, slots: usize) -> impl Iterator<Item = &CaptureRequest> {
        self.textures
            .iter()
            .take(if MaterialHooks::from_source(&self.source).fragment() {
                slots.min(MAX_TEXTURES)
            } else {
                0
            })
            .filter_map(|input| match input.external_texture() {
                Some(ExternalTexture::Capture(name)) => Some(name),
                _ => None,
            })
    }

    pub fn item_sources(&self) -> impl Iterator<Item = &str> {
        self.textures
            .iter()
            .take(MAX_TEXTURES)
            .filter_map(|input| match input.external_texture() {
                Some(ExternalTexture::Item(name)) => Some(name),
                _ => None,
            })
    }
}

/// Directional roughness of the base specular lobe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshAnisotropy {
    pub strength: f32,
    /// Radians in tangent space, counterclockwise from the tangent.
    pub rotation: f32,
    pub texture: Option<MeshTexture>,
}

impl MeshAnisotropy {
    fn is_valid(&self) -> bool {
        (0.0..=1.0).contains(&self.strength)
            && self.rotation.is_finite()
            && self.texture.as_ref().is_none_or(MeshTexture::is_valid)
    }
}

/// Angle-dependent reflectance controls shared by base reflectance and clearcoat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshFresnel {
    pub power: f32,
    pub scale: f32,
    pub bias: f32,
    pub scale_bias_enabled: bool,
}

impl Default for MeshFresnel {
    fn default() -> Self {
        Self {
            power: 5.0,
            scale: 1.0,
            bias: 0.0,
            scale_bias_enabled: false,
        }
    }
}

impl MeshFresnel {
    const POWER_RANGE: [f64; 2] = [0.125, 64.0];
    const SCALE_RANGE: [f64; 2] = [0.0, 8.0];
    const BIAS_RANGE: [f64; 2] = [-1.0, 1.0];

    fn with_overrides(
        self,
        power: Option<f64>,
        scale: Option<f64>,
        bias: Option<f64>,
        enabled: Option<bool>,
    ) -> Self {
        let [min_power, max_power] = Self::POWER_RANGE;
        let [min_scale, max_scale] = Self::SCALE_RANGE;
        let [min_bias, max_bias] = Self::BIAS_RANGE;
        Self {
            power: factor(power, self.power, min_power, max_power),
            scale: factor(scale, self.scale, min_scale, max_scale),
            bias: factor(bias, self.bias, min_bias, max_bias),
            scale_bias_enabled: enabled.unwrap_or(self.scale_bias_enabled),
        }
    }

    fn is_valid(self) -> bool {
        let in_range = |value: f32, [min, max]: [f64; 2]| (min..=max).contains(&f64::from(value));
        in_range(self.power, Self::POWER_RANGE)
            && in_range(self.scale, Self::SCALE_RANGE)
            && in_range(self.bias, Self::BIAS_RANGE)
    }

    #[doc(hidden)]
    pub fn is_custom(self) -> bool {
        self.power != 5.0 || (self.scale_bias_enabled && (self.scale != 1.0 || self.bias != 0.0))
    }

    #[doc(hidden)]
    pub fn gpu_factors(self) -> [f32; 4] {
        if self.scale_bias_enabled {
            [self.power, self.scale, self.bias, 0.0]
        } else {
            [self.power, 1.0, 0.0, 0.0]
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MeshWorkflow {
    #[default]
    MetallicRoughness,
    SpecularGlossiness,
}

impl MeshWorkflow {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "metallic-roughness" => Some(Self::MetallicRoughness),
            "specular-glossiness" => Some(Self::SpecularGlossiness),
            _ => None,
        }
    }
}

/// Uniform dielectric response. The tangent is expressed in object space
/// so a rigid instance and its reflection use the same strand orientation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshScattering {
    pub subsurface: f32,
    pub radius_mm: f32,
    pub hair_strength: f32,
    pub hair_tangent: [f32; 3],
}

impl Default for MeshScattering {
    fn default() -> Self {
        Self {
            subsurface: 0.,
            radius_mm: 1.,
            hair_strength: 0.,
            hair_tangent: [0., 1., 0.],
        }
    }
}

impl MeshScattering {
    /// Positive W selects a strand tangent. Negative W selects tissue.
    /// Both the raster uniform and the off-screen ray table use these words.
    pub fn shader_words(&self) -> [f32; 4] {
        if self.hair_strength > 0. && self.hair_strength.is_finite() {
            let [x, y, z] = self.hair_tangent;
            let square = x * x + y * y + z * z;
            if square > 1e-12 && square.is_finite() {
                let scale = square.sqrt().recip();
                return [x * scale, y * scale, z * scale, self.hair_strength.min(1.)];
            }
        }
        if self.subsurface > 0. && self.subsurface.is_finite() {
            let radius = if self.radius_mm.is_finite() {
                self.radius_mm.clamp(0.25, 8.)
            } else {
                1.
            };
            return [self.subsurface.min(1.), radius, 0., -1.];
        }
        [0.; 4]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshPbr {
    pub workflow: MeshWorkflow,
    pub scattering: Option<Box<MeshScattering>>,
    pub anisotropy: Option<Box<MeshAnisotropy>>,
    pub fresnel: MeshFresnel,
    pub metallic: f32,
    pub roughness: f32,
    /// Linear emission with the glTF emissive strength already applied.
    pub emissive: [f32; 3],
    pub occlusion_strength: f32,
    /// Linear G/B roughness and metallic, or the selected glossiness channel.
    pub surface_texture: Option<MeshTexture>,
    pub height_map: Option<Box<MeshHeightMap>>,
    pub iridescence: Option<Box<MeshIridescence>>,
    pub sheen: Option<Box<MeshSheen>>,
    pub diffuse_transmission: Option<Box<MeshDiffuseTransmission>>,
    pub specular_reflection: Option<Box<MeshSpecularReflection>>,
    pub light_probe: Option<Arc<EnvironmentProbe>>,
    pub separate_surface_maps: Option<Box<MeshSurfaceMaps>>,
    pub emissive_texture: Option<MeshTexture>,
    pub occlusion_texture: Option<MeshTexture>,
    pub normal_map: Option<MeshNormalMap>,
    pub clearcoat: Option<MeshClearcoat>,
    pub dielectric: Option<Box<MeshDielectric>>,
    pub transmission: Option<Box<MeshTransmission>>,
}

/// Diffuse light transmitted through a thin surface from its opposite hemisphere.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshDiffuseTransmission {
    pub factor: f32,
    pub color: [f32; 3],
    pub factor_texture: Option<MeshTexture>,
    pub color_texture: Option<MeshTexture>,
}

impl Default for MeshDiffuseTransmission {
    fn default() -> Self {
        Self {
            factor: 0.0,
            color: [1.0; 3],
            factor_texture: None,
            color_texture: None,
        }
    }
}

impl MeshDiffuseTransmission {
    #[doc(hidden)]
    pub fn is_valid(&self) -> bool {
        (0.0..=1.0).contains(&self.factor)
            && self
                .color
                .into_iter()
                .all(|value| (0.0..=1.0).contains(&value))
            && [&self.factor_texture, &self.color_texture]
                .into_iter()
                .flatten()
                .all(MeshTexture::is_valid)
    }
}

/// A fabric layer with a linear RGB tint and perceptual roughness.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshSheen {
    pub color: [f32; 3],
    pub roughness: f32,
    pub color_texture: Option<MeshTexture>,
    pub roughness_texture: Option<MeshTexture>,
}

impl MeshSheen {
    #[doc(hidden)]
    pub fn is_active(&self) -> bool {
        self.color.into_iter().any(|component| component > 0.0)
    }

    #[doc(hidden)]
    pub fn is_valid(&self) -> bool {
        self.color
            .into_iter()
            .chain([self.roughness])
            .all(|value| (0.0..=1.0).contains(&value))
            && [&self.color_texture, &self.roughness_texture]
                .into_iter()
                .flatten()
                .all(MeshTexture::is_valid)
    }
}

/// Dielectric thin film as specified by KHR_materials_iridescence.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshIridescence {
    pub factor: f32,
    pub ior: f32,
    pub thickness_nm: [f32; 2],
    pub factor_texture: Option<MeshTexture>,
    pub thickness_texture: Option<MeshTexture>,
}

impl Default for MeshIridescence {
    fn default() -> Self {
        Self {
            factor: 0.0,
            ior: 1.3,
            thickness_nm: [100.0, 400.0],
            factor_texture: None,
            thickness_texture: None,
        }
    }
}

impl MeshIridescence {
    #[doc(hidden)]
    pub fn is_active(&self) -> bool {
        self.factor > 0.0
            && (self.thickness_nm[1] > 0.0
                || self.thickness_texture.is_some() && self.thickness_nm[0] > 0.0)
    }

    #[doc(hidden)]
    pub fn is_valid(&self) -> bool {
        (0.0..=1.0).contains(&self.factor)
            && self.ior.is_finite()
            && self.ior >= 1.0
            && self
                .thickness_nm
                .into_iter()
                .all(|value| value.is_finite() && value >= 0.0)
            && [&self.factor_texture, &self.thickness_texture]
                .into_iter()
                .flatten()
                .all(MeshTexture::is_valid)
    }
}

/// Linear height data and the bounded number of steps in its parallax ray.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshHeightMap {
    pub texture: MeshTexture,
    pub amount: f32,
    pub samples: [u8; 2],
}

impl MeshHeightMap {
    const DEFAULT_SAMPLES: [u8; 2] = [8, 32];
    const MAX_SAMPLES: u8 = 64;

    fn is_valid(&self) -> bool {
        self.texture.is_valid()
            && (0.0..=1.0).contains(&self.amount)
            && (1..=Self::MAX_SAMPLES).contains(&self.samples[1])
            && (1..=self.samples[1]).contains(&self.samples[0])
    }
}

/// A material-owned reflection panorama with an optional live UI source.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshSpecularReflection {
    pub image: Option<MeshTexture>,
    pub item: Option<Arc<SceneItemTexture>>,
}

/// Individual metalness and roughness inputs, each with its own sampler.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshSurfaceMaps {
    pub metalness: Option<MeshTexture>,
    pub roughness: Option<MeshTexture>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshTransmission {
    pub factor: f32,
    pub texture: Option<MeshTexture>,
    pub volume: Option<Box<MeshVolume>>,
}

impl MeshTransmission {
    fn is_valid(&self) -> bool {
        (0.0..=1.0).contains(&self.factor)
            && self.texture.as_ref().is_none_or(MeshTexture::is_valid)
            && self.volume.as_deref().is_none_or(MeshVolume::is_valid)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshVolume {
    pub thickness: f32,
    /// Authored thickness is in the prepared XRack model, after static glTF node transforms.
    pub thickness_in_prepared_space: bool,
    pub dispersion: f32,
    pub texture: Option<MeshTexture>,
    pub attenuation_distance: Option<f32>,
    pub attenuation_color: [f32; 3],
}

impl MeshVolume {
    fn is_valid(&self) -> bool {
        self.thickness.is_finite()
            && self.thickness >= 0.0
            && self.dispersion.is_finite()
            && self.dispersion >= 0.0
            && self
                .attenuation_distance
                .is_none_or(|v| v.is_finite() && v > 0.0)
            && self
                .attenuation_color
                .into_iter()
                .all(|v| (0.0..=1.0).contains(&v))
            && self.texture.as_ref().is_none_or(MeshTexture::is_valid)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshDielectric {
    /// glTF uses zero to represent an infinite index of refraction.
    pub ior: f32,
    pub specular: f32,
    pub tint: f32,
    pub color: [f32; 3],
    pub specular_texture: Option<MeshTexture>,
    pub color_texture: Option<MeshTexture>,
}

impl MeshDielectric {
    pub const DEFAULT_IOR: f32 = 1.5;
    pub const DEFAULT_F0: f32 = 0.04;

    /// Mix white and linear base color for the dielectric Fresnel response.
    pub fn base_color_tint(&self, base: [f32; 3]) -> [f32; 3] {
        let white = 1.0 - self.tint;
        base.map(|value| white + value * self.tint)
    }

    pub fn normal_reflectance(&self) -> f32 {
        if self.ior == 0.0 {
            return 1.0;
        }
        let ior = f64::from(self.ior);
        let ratio = (ior - 1.0) / (ior + 1.0);
        (ratio * ratio) as f32
    }

    pub fn valid_ior(ior: f32) -> bool {
        ior == 0.0 || (ior.is_finite() && ior >= 1.0)
    }

    fn is_valid(&self) -> bool {
        Self::valid_ior(self.ior)
            && (0.0..=1.0).contains(&self.specular)
            && (0.0..=1.0).contains(&self.tint)
            && self
                .color
                .into_iter()
                .all(|value| value.is_finite() && value >= 0.0)
            && [&self.specular_texture, &self.color_texture]
                .into_iter()
                .flatten()
                .all(MeshTexture::is_valid)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshClearcoat {
    pub fresnel: MeshFresnel,
    pub amount: f32,
    pub roughness: f32,
    pub amount_texture: Option<MeshTexture>,
    pub roughness_texture: Option<MeshTexture>,
    pub normal_map: Option<MeshNormalMap>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshNormalMap {
    pub texture: MeshTexture,
    pub scale: f32,
}

#[derive(Clone, Copy)]
pub struct RefractionChannels {
    pub inverse_ior: [f32; 3],
    pub blur_scale: [f32; 3],
}

impl Default for RefractionChannels {
    fn default() -> Self {
        Self::new(MeshDielectric::DEFAULT_IOR, 0.0)
    }
}

impl RefractionChannels {
    fn new(ior: f32, dispersion: f32) -> Self {
        if ior == 0.0 {
            // glTF uses zero to represent an infinite index of refraction.
            return Self {
                inverse_ior: [0.0; 3],
                blur_scale: [1.0; 3],
            };
        }
        let ior = f64::from(ior);
        // The glTF extension stores 20/Abbe; use the standardized RGB approximation.
        let half_spread = (ior - 1.0) * f64::from(dispersion) / 40.0;
        let iors = [(ior - half_spread).max(1.0), ior, ior + half_spread];
        Self {
            inverse_ior: iors.map(|ior| ior.recip() as f32),
            blur_scale: iors.map(|ior| (2.0 * (ior - 1.0)).clamp(0.0, 1.0) as f32),
        }
    }

    pub fn dispersive(self) -> bool {
        self.inverse_ior[0] != self.inverse_ior[2]
    }
}

impl MeshPbr {
    pub fn volume(&self) -> Option<&MeshVolume> {
        self.transmission
            .as_ref()?
            .volume
            .as_deref()
            .filter(|volume| volume.thickness > 0.0)
    }

    pub fn index_of_refraction(&self) -> f32 {
        self.dielectric
            .as_ref()
            .map_or(MeshDielectric::DEFAULT_IOR, |term| term.ior)
    }

    pub fn refraction_channels(&self) -> RefractionChannels {
        RefractionChannels::new(
            self.index_of_refraction(),
            self.volume().map_or(0.0, |volume| volume.dispersion),
        )
    }

    pub(in crate::scene3d) fn metalness_texture(&self) -> Option<&MeshTexture> {
        self.separate_surface_maps
            .as_deref()
            .and_then(|maps| maps.metalness.as_ref())
            .or(self.surface_texture.as_ref())
    }

    /// Select the UV set of the mesh's authored or generated tangent frame.
    pub fn tangent_normal_map(&self) -> Option<&MeshNormalMap> {
        self.normal_map
            .as_ref()
            .or_else(|| self.clearcoat.as_ref()?.normal_map.as_ref())
    }

    pub(in crate::scene3d) fn is_valid(&self) -> bool {
        self.fresnel.is_valid()
            && self
                .anisotropy
                .as_deref()
                .is_none_or(MeshAnisotropy::is_valid)
            && [self.metallic, self.roughness, self.occlusion_strength]
                .into_iter()
                .all(|value| (0.0..=1.0).contains(&value))
            && self.emissive.into_iter().all(|v| v.is_finite() && v >= 0.0)
            && [
                &self.surface_texture,
                &self.emissive_texture,
                &self.occlusion_texture,
            ]
            .into_iter()
            .flatten()
            .all(MeshTexture::is_valid)
            && self.separate_surface_maps.as_deref().is_none_or(|maps| {
                self.workflow == MeshWorkflow::MetallicRoughness
                    && [&maps.metalness, &maps.roughness]
                        .into_iter()
                        .flatten()
                        .all(MeshTexture::is_valid)
            })
            && self
                .specular_reflection
                .as_deref()
                .is_none_or(|reflection| {
                    reflection.image.as_ref().is_none_or(MeshTexture::is_valid)
                })
            && self
                .height_map
                .as_deref()
                .is_none_or(MeshHeightMap::is_valid)
            && self.sheen.as_deref().is_none_or(|sheen| {
                self.workflow == MeshWorkflow::MetallicRoughness && sheen.is_valid()
            })
            && self.diffuse_transmission.as_deref().is_none_or(|term| {
                self.workflow == MeshWorkflow::MetallicRoughness && term.is_valid()
            })
            && self.iridescence.as_deref().is_none_or(|film| {
                self.workflow == MeshWorkflow::MetallicRoughness && film.is_valid()
            })
            && self.normal_map.as_ref().is_none_or(MeshNormalMap::is_valid)
            && self.clearcoat.as_ref().is_none_or(MeshClearcoat::is_valid)
            && self
                .dielectric
                .as_deref()
                .is_none_or(MeshDielectric::is_valid)
            && self
                .transmission
                .as_deref()
                .is_none_or(MeshTransmission::is_valid)
    }
}

impl MeshNormalMap {
    fn is_valid(&self) -> bool {
        self.scale.is_finite() && self.texture.is_valid()
    }
}

impl MeshClearcoat {
    fn is_valid(&self) -> bool {
        self.fresnel.is_valid()
            && [self.amount, self.roughness]
                .into_iter()
                .all(|value| (0.0..=1.0).contains(&value))
            && [&self.amount_texture, &self.roughness_texture]
                .into_iter()
                .flatten()
                .all(MeshTexture::is_valid)
            && self.normal_map.as_ref().is_none_or(MeshNormalMap::is_valid)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MeshAlphaMode {
    /// Preserve source alpha when another material or instance setting enables blending.
    Default,
    Opaque,
    Mask(f32),
    Blend,
    #[doc(hidden)]
    InstanceBlend {
        cutoff: Option<f32>,
        builtin: bool,
        source_alpha: bool,
    },
}

impl MeshAlphaMode {
    pub fn cutoff(self) -> Option<f32> {
        match self {
            Self::Mask(cutoff) => Some(cutoff),
            Self::InstanceBlend { cutoff, .. } => cutoff,
            _ => None,
        }
    }
}

/// Original material identity from a source asset, independent of draw order.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshMaterialSlot {
    pub source_index: Option<u32>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SlotSelector {
    Default,
    Index(u32),
    Name(String),
}

impl SlotSelector {
    pub(super) fn parse(slot: &str) -> Option<Self> {
        match slot {
            "" => None,
            "#default" => Some(Self::Default),
            value if value.starts_with("name:") => Some(Self::Name(value[5..].to_owned())),
            value if value.starts_with('#') => Some(Self::Index(value[1..].parse().ok()?)),
            value => Some(Self::Name(value.to_owned())),
        }
    }

    pub(super) fn matches(&self, slot: Option<&MeshMaterialSlot>, fallback: u32) -> bool {
        match (self, slot) {
            (Self::Default, Some(slot)) => slot.source_index.is_none(),
            (Self::Index(index), Some(slot)) => slot.source_index == Some(*index),
            (Self::Index(index), None) => *index == fallback,
            (Self::Name(name), Some(slot)) => slot.name.as_ref() == Some(name),
            _ => false,
        }
    }
}

#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct SceneMaterialBinding {
    target: SlotSelector,
    style: SceneMaterial,
}

impl SceneMaterialBinding {
    pub fn new(slot: &str, style: SceneMaterial) -> Option<Self> {
        Some(Self {
            target: SlotSelector::parse(slot)?,
            style: style.normalized(),
        })
    }

    pub fn for_field(field: &str, slot: Option<&str>, style: SceneMaterial) -> Option<Self> {
        if let Some(slot) = slot.filter(|slot| !slot.is_empty()) {
            return Self::new(slot, style);
        }
        let target = if field == "default-slot" {
            SlotSelector::Default
        } else if let Some(index) = field
            .strip_prefix("slot-")
            .and_then(|text| text.parse().ok())
        {
            SlotSelector::Index(index)
        } else {
            SlotSelector::Name(field.to_owned())
        };
        Some(Self {
            target,
            style: style.normalized(),
        })
    }

    fn matches(&self, slot: Option<&MeshMaterialSlot>, fallback: u32) -> bool {
        self.target.matches(slot, fallback)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SceneAppearance {
    pub material: Option<SceneMaterial>,
    pub bindings: Vec<SceneMaterialBinding>,
}

impl SceneAppearance {
    pub(crate) fn new(
        material: Option<SceneMaterial>,
        bindings: Vec<SceneMaterialBinding>,
    ) -> Option<Arc<Self>> {
        if material.is_none() && bindings.is_empty() {
            None
        } else {
            Some(Arc::new(Self {
                material: material.map(SceneMaterial::normalized),
                bindings,
            }))
        }
    }

    pub(crate) fn styles<'a>(
        &'a self,
        slot: Option<&'a MeshMaterialSlot>,
        index: usize,
    ) -> impl Iterator<Item = &'a SceneMaterial> {
        self.material.iter().chain(
            self.bindings
                .iter()
                .filter(move |binding| binding.matches(slot, index as u32))
                .map(|binding| &binding.style),
        )
    }
}

/// Per-node authored factors. Unspecified factors inherit the source material.
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneMaterial {
    pub source_material: Option<MeshMaterial3D>,
    pub point_size: Option<f64>,
    pub line_width: Option<f64>,
    pub base_item: Option<Option<Arc<SceneItemTexture>>>,
    pub specular_reflection_item: Option<Option<Arc<SceneItemTexture>>>,
    pub light_probe: Option<Option<Arc<EnvironmentProbe>>>,
    pub channels: MaterialChannels,
    pub vertex_colors: Option<bool>,
    pub vertex_masks: VertexColorMasks,
    pub maps: Option<Arc<SceneMaterialMaps>>,
    pub normal_strength: Option<f64>,
    pub clearcoat_normal_strength: Option<f64>,
    pub base_color: Option<Color>,
    pub opacity: Option<f64>,
    pub invert_opacity_map_value: Option<bool>,
    pub height_amount: Option<f64>,
    pub sheen_color: Option<Color>,
    pub sheen_roughness: Option<f64>,
    pub subsurface: Option<f64>,
    pub subsurface_radius: Option<f64>,
    pub hair_strength: Option<f64>,
    pub hair_tangent: Option<Vector3D>,
    pub diffuse_transmission: Option<f64>,
    pub diffuse_transmission_color: Option<Color>,
    pub iridescence_factor: Option<f64>,
    pub iridescence_index_of_refraction: Option<f64>,
    pub iridescence_thickness_minimum: Option<f64>,
    pub iridescence_thickness_maximum: Option<f64>,
    pub min_height_map_samples: Option<i64>,
    pub max_height_map_samples: Option<i64>,
    pub workflow: Option<MeshWorkflow>,
    pub glossiness: Option<f64>,
    pub metalness: Option<f64>,
    pub anisotropy_strength: Option<f64>,
    pub anisotropy_rotation: Option<f64>,
    pub roughness: Option<f64>,
    pub emissive_color: Option<Color>,
    pub emissive_factor: Option<Vector3D>,
    pub emissive_strength: Option<f64>,
    pub alpha_mode: Option<MeshAlphaMode>,
    pub blend_mode: Option<MeshBlendMode>,
    pub depth_draw_mode: Option<MeshDepthDraw>,
    pub alpha_cutoff: Option<f64>,
    pub cull_mode: Option<MeshCullMode>,
    pub unlit: Option<bool>,
    pub clearcoat: Option<f64>,
    pub clearcoat_roughness: Option<f64>,
    pub transmission: Option<f64>,
    pub index_of_refraction: Option<f64>,
    pub clearcoat_fresnel_scale_bias_enabled: Option<bool>,
    pub clearcoat_fresnel_bias: Option<f64>,
    pub clearcoat_fresnel_scale: Option<f64>,
    pub clearcoat_fresnel_power: Option<f64>,
    pub fresnel_scale_bias_enabled: Option<bool>,
    pub fresnel_bias: Option<f64>,
    pub fresnel_scale: Option<f64>,
    pub fresnel_power: Option<f64>,
    pub dispersion: Option<f64>,
    pub attenuation_distance: Option<f64>,
    pub attenuation_color: Option<Color>,
    pub thickness: Option<f64>,
    pub specular_color: Option<Color>,
    pub specular_amount: Option<f64>,
    pub specular_tint: Option<f64>,
    pub occlusion_amount: Option<f64>,
    pub material_shader: Option<Option<Arc<str>>>,
    pub shader_parameters: Option<Vector3D>,
    pub shader_displacement: Option<f64>,
    pub shader_textures: Option<Arc<[BufferInput]>>,
}

/// Primitive topology for a contiguous mesh section. Strips and loops are expanded on import.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MeshTopology {
    #[default]
    Triangles,
    Lines,
    Points,
}

impl MeshTopology {
    pub const fn vertices_per_primitive(self) -> usize {
        match self {
            Self::Triangles => 3,
            Self::Lines => 2,
            Self::Points => 1,
        }
    }
}

/// Per-part shading imposed by the primitive's available vertex attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MeshLighting {
    #[default]
    Material,
    VertexNormal,
    BaseAndEmission,
}

#[derive(Clone, Debug)]
pub struct MeshPart {
    pub lighting: MeshLighting,
    pub topology: MeshTopology,
    pub vertices: Range<usize>,
    pub material: usize,
    /// Maps directions from the prepared geometry back into the glTF mesh space.
    /// Only needed when a static node transform was baked into volume geometry.
    pub volume_inverse: Option<[[f32; 3]; 3]>,
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod material_slot_tests;

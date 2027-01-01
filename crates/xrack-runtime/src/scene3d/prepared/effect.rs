//! Typed material inputs stored in cooked scene resources.
use crate::scene3d::{
    CubeTexture3D, MeshImage, TextureColorSpace, TextureFilter, TextureWrap, VolumeImage3D,
};
use std::sync::Arc;
pub use xrack_core::scene_effect::*;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub enum CaptureAttachment {
    #[default]
    Color,
    Depth,
    NormalRoughness,
    BaseColorMetalness,
    EmissiveOcclusion,
    Stencil,
    MaterialData,
    MaterialData1,
    MaterialData2,
}

pub const MATERIAL_DATA_ATTACHMENTS: [CaptureAttachment; 3] = [
    CaptureAttachment::MaterialData,
    CaptureAttachment::MaterialData1,
    CaptureAttachment::MaterialData2,
];
pub const MATERIAL_DATA_FORMAT_FIELDS: [&str; MATERIAL_DATA_ATTACHMENTS.len()] = [
    "material-data-format",
    "material-data-1-format",
    "material-data-2-format",
];

impl CaptureAttachment {
    pub const ALL: [Self; 9] = [
        Self::Color,
        Self::Depth,
        Self::NormalRoughness,
        Self::BaseColorMetalness,
        Self::EmissiveOcclusion,
        Self::Stencil,
        Self::MaterialData,
        Self::MaterialData1,
        Self::MaterialData2,
    ];

    pub fn parse(name: &str) -> Self {
        Self::from_texture_name(name).unwrap_or_default()
    }

    /// Float-sampled attachments that can be published as window textures.
    pub fn from_texture_name(name: &str) -> Option<Self> {
        Some(match name {
            "color" => Self::Color,
            "depth" => Self::Depth,
            "normal-roughness" => Self::NormalRoughness,
            "base-color-metalness" => Self::BaseColorMetalness,
            "emissive-occlusion" => Self::EmissiveOcclusion,
            "material-data" => Self::MaterialData,
            "material-data-1" => Self::MaterialData1,
            "material-data-2" => Self::MaterialData2,
            _ => return None,
        })
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn material_data_slot(self) -> Option<usize> {
        match self {
            Self::MaterialData => Some(0),
            Self::MaterialData1 => Some(1),
            Self::MaterialData2 => Some(2),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct CaptureRead {
    pub name: Arc<str>,
    pub attachment: CaptureAttachment,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum CaptureOutput {
    Builtin(CaptureAttachment),
    Named(Arc<str>),
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct CaptureRequest {
    pub name: Arc<str>,
    pub output: CaptureOutput,
}

impl CaptureRequest {
    pub fn builtin_read(&self) -> Option<CaptureRead> {
        let CaptureOutput::Builtin(attachment) = self.output else {
            return None;
        };
        Some(CaptureRead {
            name: self.name.clone(),
            attachment,
        })
    }
}

impl From<CaptureRead> for CaptureRequest {
    fn from(read: CaptureRead) -> Self {
        Self {
            name: read.name,
            output: CaptureOutput::Builtin(read.attachment),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferSampling {
    pub min_filter: TextureFilter,
    pub mag_filter: TextureFilter,
    pub wrap: [TextureWrap; 2],
    pub wrap_w: TextureWrap,
    pub mip_filter: Option<TextureFilter>,
    pub max_anisotropy: u8,
}

impl BufferSampling {
    pub const DEFAULT: Self = Self {
        min_filter: TextureFilter::Linear,
        mag_filter: TextureFilter::Linear,
        wrap: [TextureWrap::Clamp; 2],
        wrap_w: TextureWrap::Clamp,
        mip_filter: None,
        max_anisotropy: 1,
    };

    pub fn new(filter: &str, wrap_u: &str, wrap_v: &str) -> Self {
        let filter = TextureFilter::parse(filter);
        Self {
            min_filter: filter,
            mag_filter: filter,
            wrap: [wrap_u, wrap_v]
                .map(|mode| TextureWrap::parse(mode).unwrap_or(TextureWrap::Clamp)),
            wrap_w: TextureWrap::Clamp,
            mip_filter: None,
            max_anisotropy: 1,
        }
    }
    pub fn with_filters(mut self, minimum: &str, maximum: &str) -> Self {
        if let Some(filter) = sampling_filter(minimum) {
            self.min_filter = filter;
        }
        if let Some(filter) = sampling_filter(maximum) {
            self.mag_filter = filter;
        }
        self
    }

    pub fn with_mip_filter(mut self, value: &str) -> Self {
        self.mip_filter = sampling_filter(value);
        self
    }

    pub fn with_wrap_w(mut self, value: &str) -> Self {
        self.wrap_w = TextureWrap::parse(value).unwrap_or(TextureWrap::Clamp);
        self
    }
    pub fn with_max_anisotropy(mut self, maximum: i64) -> Self {
        self.max_anisotropy = maximum.clamp(1, 16) as u8;
        self
    }

    #[doc(hidden)]
    pub fn anisotropy_bits(self) -> u32 {
        u32::from(self.max_anisotropy.saturating_sub(1).min(15))
    }
}

fn sampling_filter(value: &str) -> Option<TextureFilter> {
    match value {
        "nearest" => Some(TextureFilter::Nearest),
        "linear" => Some(TextureFilter::Linear),
        _ => None,
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct BufferInput {
    pub(in crate::scene3d) source: BufferInputSource,
    pub sampling: BufferSampling,
}

pub enum ExternalTexture<'a> {
    Image(&'a EffectImage),
    Cubemap(&'a Arc<CubeTexture3D>),
    Volume(&'a EffectVolume),
    Item(&'a str),
    Capture(&'a CaptureRequest),
}

impl BufferInput {
    pub fn external_texture(&self) -> Option<ExternalTexture<'_>> {
        match &self.source {
            BufferInputSource::Image(image) => Some(ExternalTexture::Image(image)),
            BufferInputSource::Cubemap(texture) => Some(ExternalTexture::Cubemap(texture)),
            BufferInputSource::Volume(texture) => Some(ExternalTexture::Volume(texture)),
            BufferInputSource::Item(item) => Some(ExternalTexture::Item(item)),
            BufferInputSource::Capture(name) => Some(ExternalTexture::Capture(name)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::scene3d) enum BufferInputSource {
    Named { name: String, previous_frame: bool },
    Image(EffectImage),
    Cubemap(Arc<CubeTexture3D>),
    Volume(EffectVolume),
    Item(Arc<str>),
    Capture(CaptureRequest),
    Unavailable,
}

#[derive(Clone, Debug)]
pub struct EffectImage {
    pub image: Arc<MeshImage>,
    pub color: TextureColorSpace,
}

impl PartialEq for EffectImage {
    fn eq(&self, other: &Self) -> bool {
        self.color == other.color && Arc::ptr_eq(&self.image, &other.image)
    }
}
impl Eq for EffectImage {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectVolume {
    pub image: Arc<VolumeImage3D>,
    pub color: TextureColorSpace,
}

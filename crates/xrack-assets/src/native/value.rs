//! Runtime representations of individual cooked sections.
use super::{
    archive::{Kind, Pack},
    bad,
    wire::{Decoder, Encoder, Wire, choices, fields},
};
use std::{
    collections::BTreeMap,
    io::Result,
    sync::{Arc, OnceLock},
};
use xrack_runtime::{
    EmbeddedFonts, Image, ImageAnimation, ImageAnimationFrame, ImageFormat, TranslationCatalog,
    scene3d::*,
};

choices!(SkyUniformType {0=>Bool,1=>Int,2=>Uint,3=>Float,4=>Vec2,5=>Vec3,6=>Vec4,7=>Mat3});
fields!(SkyUniformField { name, kind });
choices!(ImageFormat {0=>Png,1=>Svg,2=>Rgba8});

pub(super) struct Picture {
    size: [u32; 2],
    format: ImageFormat,
    plays: u32,
    data: Vec<(u32, Vec<u8>)>,
    frames: OnceLock<Vec<ImageAnimationFrame>>,
    animation: OnceLock<ImageAnimation>,
}

impl Picture {
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        let size: [u32; 2] = r.field()?;
        let format: ImageFormat = r.field()?;
        let plays = r.field()?;
        let count = r.count()?;
        if count == 0 || size.contains(&0) {
            return Err(bad("invalid native image"));
        }
        let mut data = Vec::new();
        let mut previous = 0;
        for _ in 0..count {
            let end = r.field()?;
            if (count > 1 || end != 0) && (end <= previous || format != ImageFormat::Png) {
                return Err(bad("invalid native animation time"));
            }
            previous = end;
            let bytes = r.bytes()?;
            if bytes.is_empty() {
                return Err(bad("empty native image"));
            }
            data.push((end, bytes.to_vec()));
        }
        Ok(Self {
            size,
            format,
            plays,
            data,
            frames: OnceLock::new(),
            animation: OnceLock::new(),
        })
    }
    fn image(&'static self) -> Image {
        if let [(0, data)] = self.data.as_slice() {
            return Image::Embedded {
                size: self.size,
                format: self.format,
                bytes: data,
            };
        }
        let frames = self.frames.get_or_init(|| {
            self.data
                .iter()
                .map(|(end_ms, png)| ImageAnimationFrame {
                    end_ms: *end_ms,
                    png,
                })
                .collect()
        });
        Image::Animated(
            self.animation
                .get_or_init(|| ImageAnimation::new(self.size, frames, self.plays)),
        )
    }
}

pub(super) enum Value {
    Mesh(MeshAsset),
    Texture(TextureAsset3D),
    Environment(Arc<EnvironmentProbe>),
    Sky(Arc<SkyShader>),
    Text(Arc<str>),
    Points(ParticlePointCloud),
    Instances(InstanceTable3D),
    Image(Picture),
    Fonts(Vec<Vec<u8>>, OnceLock<Vec<&'static [u8]>>),
    Translations(String, BTreeMap<String, String>),
    Values(super::AotValues),
    File(Vec<u8>),
}

impl Value {
    pub fn read(kind: Kind, bytes: Vec<u8>) -> Result<Self> {
        let mut r = Decoder::new(&bytes);
        let v = match kind {
            Kind::File => return Ok(Self::File(bytes)),
            Kind::Mesh => Self::Mesh(r.field()?),
            Kind::Texture => {
                if r.field()? {
                    let cube = CubeTexture3D::from_packed(r.field()?, r.field()?, r.bytes()?)
                        .ok_or_else(|| bad("invalid native cubemap"))?;
                    Self::Texture(TextureAsset3D::Cubemap(Arc::new(cube)))
                } else {
                    Self::Texture(TextureAsset3D::Image(r.field()?))
                }
            }
            Kind::Environment => Self::Environment(Arc::new(
                EnvironmentProbe::from_packed(r.field()?, r.field()?, r.bytes()?)
                    .ok_or_else(|| bad("invalid native light probe"))?,
            )),
            Kind::Shader | Kind::Effect => Self::Text(Arc::from(r.text()?)),
            Kind::Sky => Self::Sky(Arc::new(SkyShader::new(Arc::from(r.text()?), r.field()?))),
            Kind::Points => Self::Points(
                ParticlePointCloud::from_packed(r.bytes()?)
                    .ok_or_else(|| bad("invalid particle list"))?,
            ),
            Kind::Instances => Self::Instances(
                InstanceTable3D::from_packed(r.bytes()?)
                    .ok_or_else(|| bad("invalid instance table"))?,
            ),
            Kind::Image => Self::Image(Picture::read(&mut r)?),
            Kind::Fonts => {
                let mut fonts = Vec::new();
                for _ in 0..r.count()? {
                    fonts.push(r.bytes()?.to_vec());
                }
                Self::Fonts(fonts, OnceLock::new())
            }
            Kind::Values => Self::Values(r.field()?),
            Kind::Translations => {
                let default: String = r.field()?;
                let mut sources = BTreeMap::new();
                for _ in 0..r.count()? {
                    if sources.insert(r.field()?, r.field()?).is_some() {
                        return Err(bad("duplicate locale"));
                    }
                }
                if !sources.contains_key(&default) {
                    return Err(bad("missing default translation"));
                }
                Self::Translations(default, sources)
            }
        };
        r.finish()?;
        Ok(v)
    }
}

macro_rules! lookup {
    ($method:ident,$kind:ident,$variant:ident,$type:ty) => {
        pub fn $method(&self, key: &str) -> Option<$type> {
            let Value::$variant(value) = self.value(Kind::$kind, key)? else {
                return None;
            };
            Some(value.clone())
        }
    };
}

impl Pack {
    pub fn values(&self, shape: &[(usize, usize)]) -> Result<&super::AotValues> {
        let Some(Value::Values(values)) = self.value(Kind::Values, "") else {
            return Err(bad("missing AOT values"));
        };
        if values
            .iter()
            .map(|(words, strings)| (words.len(), strings.len()))
            .ne(shape.iter().copied())
        {
            return Err(bad("AOT value table does not match the linked UI"));
        }
        Ok(values)
    }
    lookup!(mesh, Mesh, Mesh, MeshAsset);
    lookup!(texture, Texture, Texture, TextureAsset3D);
    lookup!(environment, Environment, Environment, Arc<EnvironmentProbe>);
    lookup!(sky, Sky, Sky, Arc<SkyShader>);
    lookup!(shader, Shader, Text, Arc<str>);
    lookup!(points, Points, Points, ParticlePointCloud);
    lookup!(instances, Instances, Instances, InstanceTable3D);
    pub fn effect(&self, key: &str) -> Option<&str> {
        let Value::Text(source) = self.value(Kind::Effect, key)? else {
            return None;
        };
        Some(source)
    }
    /// The generated image and font types borrow from the library's static
    /// pack. Their encoded storage is held by these initialized slots only.
    pub fn image(&'static self, key: &str) -> Option<Image> {
        let Value::Image(picture) = self.value(Kind::Image, key)? else {
            return None;
        };
        Some(picture.image())
    }
    pub fn fonts(&'static self) -> EmbeddedFonts {
        let Some(Value::Fonts(data, views)) = self.value(Kind::Fonts, "") else {
            return EmbeddedFonts::new(&[]);
        };
        EmbeddedFonts::new(views.get_or_init(|| data.iter().map(Vec::as_slice).collect()))
    }
    pub fn locale(&self, locale: &str) -> Option<&str> {
        let Value::Translations(_, sources) = self.value(Kind::Translations, "")? else {
            return None;
        };
        sources.get(locale).map(String::as_str)
    }
    pub fn translations(&self) -> Result<TranslationCatalog> {
        let Some(Value::Translations(default, sources)) = self.value(Kind::Translations, "") else {
            return Err(bad("missing translations"));
        };
        TranslationCatalog::from_owned(default, sources.clone()).map_err(bad)
    }
}

//! Project scene textures and resolve texture sampling and channel masks.

use super::*;

impl TextureTransform {
    pub const IDENTITY: Self = Self {
        rows: [[1., 0., 0.], [0., 1., 0.]],
    };

    pub fn map_linear(self, [u, v]: [f32; 2]) -> [f32; 2] {
        self.rows.map(|[a, b, _]| a * u + b * v)
    }

    pub fn map(self, uv: [f32; 2]) -> [f32; 2] {
        if self == Self::IDENTITY {
            return uv;
        }
        let [u, v] = self.map_linear(uv);
        [u + self.rows[0][2], v + self.rows[1][2]]
    }

    pub(crate) fn is_valid(self) -> bool {
        self.rows.into_iter().flatten().all(f32::is_finite)
    }
}

impl SceneItemTexture {
    pub fn source(&self) -> &str {
        &self.source
    }

    pub(crate) fn source_key(&self) -> Arc<str> {
        Arc::clone(&self.source)
    }

    pub(crate) fn project(&self, uv: [f32; 2]) -> Option<([f32; 2], [i64; 2])> {
        let mapped = self.transform.map(uv);
        if !mapped.into_iter().all(f32::is_finite) {
            return None;
        }
        let mut tile = [0; 2];
        let uv = std::array::from_fn(|axis| {
            let value = f64::from(mapped[axis]);
            let wrap = self.sampling.wrap[axis];
            if wrap != TextureWrap::Clamp {
                tile[axis] = value.floor() as i64;
            }
            let coordinate = wrap.coordinate(value);
            if wrap == TextureWrap::Mirror {
                coordinate.min(2.0 - coordinate) as f32
            } else {
                coordinate as f32
            }
        });
        Some((uv, tile))
    }
}

impl PartialEq for MeshTexture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.image, &other.image)
            && self.sampling == other.sampling
            && self.uv_slot == other.uv_slot
            && self.transform == other.transform
    }
}

pub fn texture_resource_key(
    path: &str,
    mipmaps: xrack_syntax::texture_source::TextureMipmaps,
) -> String {
    use xrack_syntax::texture_source::TextureMipmaps;
    let prefix = match mipmaps {
        TextureMipmaps::Authored => "texture:",
        TextureMipmaps::Generate => "texture-mipmapped:",
    };
    format!("{prefix}{path}")
}

impl Default for SceneTexture<'_> {
    fn default() -> Self {
        Self {
            source: "",
            data: None,
            wrap_u: "repeat",
            wrap_v: "repeat",
            min_filter: "linear",
            mag_filter: "linear",
            mip_filter: "linear",
            max_anisotropy: 1,
            uv_set: 0,
            uv_scale_u: 1.0,
            uv_scale_v: 1.0,
            uv_pivot_u: 0.0,
            uv_pivot_v: 0.0,
            uv_offset_u: 0.0,
            uv_offset_v: 0.0,
            uv_rotation: 0.0,
            uv_flip_u: false,
            uv_flip_v: false,
            inherited_uv_transform: None,
        }
    }
}

impl SceneTexture<'_> {
    pub fn item_defaults() -> Self {
        Self {
            wrap_u: "clamp",
            wrap_v: "clamp",
            ..Self::default()
        }
    }

    pub fn prepare(self, resolve: impl Fn(&str) -> Option<Arc<MeshImage>>) -> Option<MeshTexture> {
        Some(MeshTexture {
            image: self
                .data
                .and_then(TextureData2D::image)
                .or_else(|| resolve(self.source))?,
            sampling: self.sampling(),
            uv_slot: self.uv_set.clamp(0, 1) as u8,
            transform: self.transform(),
        })
    }

    pub fn prepare_item(self) -> Option<Arc<SceneItemTexture>> {
        (!self.source.is_empty()).then(|| {
            Arc::new(SceneItemTexture {
                source: Arc::from(self.source),
                sampling: self.sampling(),
                uv_slot: self.uv_set.clamp(0, 1) as u8,
                transform: self.transform(),
            })
        })
    }

    pub(in crate::scene3d::mesh) fn sampling(&self) -> TextureSampling {
        let wrap = |mode| TextureWrap::parse(mode).unwrap_or(TextureWrap::Repeat);
        TextureSampling {
            wrap: [wrap(self.wrap_u), wrap(self.wrap_v)],
            min_filter: TextureFilter::parse(self.min_filter),
            mag_filter: TextureFilter::parse(self.mag_filter),
            mip_filter: (self.mip_filter != "none").then(|| TextureFilter::parse(self.mip_filter)),
            max_anisotropy: self.max_anisotropy.clamp(1, 16) as u8,
        }
    }

    pub(super) fn transform(&self) -> TextureTransform {
        if let Some(transform) = self.inherited_uv_transform {
            return transform;
        }
        let angle = if self.uv_rotation.is_finite() {
            self.uv_rotation.rem_euclid(360.0).to_radians()
        } else {
            0.0
        };
        let (sin, cos) = angle.sin_cos();
        let [u, v] = [self.uv_scale_u, self.uv_scale_v];
        let [x, y] = [self.uv_offset_u, self.uv_offset_v];
        let pivot = [self.uv_pivot_u, self.uv_pivot_v];
        let flip = [self.uv_flip_u, self.uv_flip_v];
        let mut rows = [[cos * u, -sin * v, x], [sin * u, cos * v, y]];
        // Scale and rotate about the pivot, translate, then mirror the sampling axes.
        for (axis, [a, b, offset]) in rows.iter_mut().enumerate() {
            *offset += pivot[axis] - (*a * pivot[0] + *b * pivot[1]);
            if flip[axis] {
                *a = -*a;
                *b = -*b;
                *offset = 1.0 - *offset;
            }
        }
        let transform = TextureTransform {
            rows: rows.map(|row| row.map(|v| v as f32)),
        };
        if transform.is_valid() {
            transform
        } else {
            TextureTransform::IDENTITY
        }
    }

    #[doc(hidden)]
    pub fn with_source_settings(mut self, data: &TextureData2D, inherit_transform: bool) -> Self {
        if let Some(source) = data.source_settings() {
            let sampling = source.sampling;
            self.wrap_u = sampling.wrap[0].name();
            self.wrap_v = sampling.wrap[1].name();
            self.min_filter = sampling.min_filter.name();
            self.mag_filter = sampling.mag_filter.name();
            self.mip_filter = sampling.mip_filter.map_or("none", TextureFilter::name);
            self.max_anisotropy = i64::from(sampling.max_anisotropy);
            self.uv_set = i64::from(source.uv_slot);
            self.inherited_uv_transform = inherit_transform.then_some(source.transform);
        }
        self
    }
}

impl SceneMaterialMaps {
    pub(in crate::scene3d::mesh) fn slot_mut(
        &mut self,
        name: &str,
    ) -> Option<&mut Option<Option<MeshTexture>>> {
        Some(match name {
            "base-color-map" => &mut self.base_color_map,
            "opacity-map" => &mut self.opacity_map,
            "height-map" => &mut self.height_map,
            "sheen-color-map" => &mut self.sheen_color_map,
            "sheen-roughness-map" => &mut self.sheen_roughness_map,
            "diffuse-transmission-map" => &mut self.diffuse_transmission_map,
            "diffuse-transmission-color-map" => &mut self.diffuse_transmission_color_map,
            "iridescence-map" => &mut self.iridescence_map,
            "iridescence-thickness-map" => &mut self.iridescence_thickness_map,
            "metallic-roughness-map" => &mut self.metallic_roughness_map,
            "metalness-map" => &mut self.metalness_map,
            "roughness-map" => &mut self.roughness_map,
            "glossiness-map" => &mut self.glossiness_map,
            "emissive-map" => &mut self.emissive_map,
            "occlusion-map" => &mut self.occlusion_map,
            "normal-map" => &mut self.normal_map,
            "clearcoat-map" => &mut self.clearcoat_map,
            "clearcoat-roughness-map" => &mut self.clearcoat_roughness_map,
            "clearcoat-normal-map" => &mut self.clearcoat_normal_map,
            "transmission-map" => &mut self.transmission_map,
            "thickness-map" => &mut self.thickness_map,
            "anisotropy-map" => &mut self.anisotropy_map,
            "specular-color-map" => &mut self.specular_color_map,
            "specular-reflection-map" => &mut self.specular_reflection_map,
            "specular-map" => &mut self.specular_map,
            _ => return None,
        })
    }
}

impl MeshTexture {
    pub(in crate::scene3d::mesh) fn is_valid(&self) -> bool {
        self.uv_slot <= 1 && self.transform.is_valid()
    }

    pub(super) fn alpha_at(&self, uv: [f32; 2]) -> f32 {
        self.sample(uv, |pixel| [f32::from(pixel[3]) / 255.0])[0]
    }

    pub(crate) fn rgb_at(&self, uv: [f32; 2], srgb: bool) -> [f32; 3] {
        self.sample(uv, |pixel| {
            if srgb {
                crate::scene3d::lighting::linear_color(crate::Color(u32::from_be_bytes(pixel)))
            } else {
                [pixel[0], pixel[1], pixel[2]].map(|value| f32::from(value) / 255.0)
            }
        })
    }

    pub(crate) fn channel_color(&self, uv: [f32; 2], channel: TextureChannel) -> [f32; 3] {
        match channel {
            TextureChannel::Rgb => self.rgb_at(uv, true),
            TextureChannel::Alpha => [self.alpha_at(uv); 3],
            TextureChannel::Red | TextureChannel::Green | TextureChannel::Blue => {
                [self.rgb_at(uv, true)[channel as usize]; 3]
            }
        }
    }

    pub(crate) fn scalar_at(&self, uv: [f32; 2], channel: TextureChannel) -> f32 {
        self.sample(uv, |pixel| {
            [f32::from(pixel[(channel as usize).min(3)]) / 255.0]
        })[0]
    }

    fn sample<const N: usize>(
        &self,
        uv: [f32; 2],
        convert: impl Fn([u8; 4]) -> [f32; N],
    ) -> [f32; N] {
        let uv = self.transform.map(uv);
        let [width, height] = self.image.size.map(i64::from);
        let [wrap_u, wrap_v] = self.sampling.wrap;
        let x = wrap_u.coordinate(f64::from(uv[0])) * width as f64;
        let y = wrap_v.coordinate(f64::from(uv[1])) * height as f64;
        let rgba = self.image.rgba();
        let texel = |x, y| {
            let column = wrap_u.offset(x, width);
            let row = wrap_v.offset(y, height);
            let start = (row * width as usize + column) * 4;
            convert(std::array::from_fn(|channel| rgba[start + channel]))
        };
        if self.sampling.mag_filter == TextureFilter::Nearest {
            return texel(x.floor() as i64, y.floor() as i64);
        }
        let [x, y] = [x - 0.5, y - 0.5];
        let [left, top] = [x.floor() as i64, y.floor() as i64];
        let [u, v] = [(x - x.floor()) as f32, (y - y.floor()) as f32];
        let [tl, tr, bl, br] = [
            texel(left, top),
            texel(left + 1, top),
            texel(left, top + 1),
            texel(left + 1, top + 1),
        ];
        std::array::from_fn(|i| {
            let top = tl[i] * (1.0 - u) + tr[i] * u;
            let bottom = bl[i] * (1.0 - u) + br[i] * u;
            top * (1.0 - v) + bottom * v
        })
    }
}

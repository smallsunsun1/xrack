//! Resolve scene records into authored material inputs.
use super::*;
use crate::scene3d::TextureAsset3D;
use crate::{RecordValue, Value, scene3d::effect::record_buffer_inputs};

impl SceneTexture<'_> {
    fn from_value(
        value: &Value,
        resolve: &impl Fn(&str) -> Option<TextureAsset3D>,
    ) -> Option<MeshTexture> {
        SceneTexture::authored(value, SceneTexture::default())?
            .prepare(|key| resolve(key)?.into_image())
    }

    fn authored<'a>(value: &'a Value, defaults: SceneTexture<'a>) -> Option<SceneTexture<'a>> {
        let record = match value {
            Value::String(source) => return Some(SceneTexture { source, ..defaults }),
            Value::TextureData2D(data) => {
                return Some(SceneTexture {
                    data: Some(data),
                    ..defaults.with_source_settings(data, true)
                });
            }
            Value::Record(record) => record,
            _ => return None,
        };
        let string = |key| match record.field(key) {
            Some(Value::String(value)) => Some(value.as_str()),
            _ => None,
        };
        let number = |key| match record.field(key) {
            Some(Value::Float(value)) => Some(*value),
            _ => None,
        };
        let data = match record.field("data") {
            Some(Value::TextureData2D(data)) => Some(data),
            _ => defaults.data,
        };
        let defaults = match data {
            Some(data) => {
                let inherit_transform = !xrack_syntax::builtins::SCENE_TEXTURE_UV_TRANSFORM_FIELDS
                    .iter()
                    .any(|field| record.field(field).is_some());
                defaults.with_source_settings(data, inherit_transform)
            }
            None => defaults,
        };
        let source = match string("source") {
            Some(source) => source,
            None if data.is_some() => defaults.source,
            None => return None,
        };
        Some(SceneTexture {
            data,
            source,
            wrap_u: string("wrap-u").unwrap_or(defaults.wrap_u),
            wrap_v: string("wrap-v").unwrap_or(defaults.wrap_v),
            min_filter: string("min-filter").unwrap_or(defaults.min_filter),
            mag_filter: string("mag-filter").unwrap_or(defaults.mag_filter),
            mip_filter: string("mip-filter").unwrap_or(defaults.mip_filter),
            max_anisotropy: match record.field("max-anisotropy") {
                Some(Value::Int(maximum)) => *maximum,
                _ => defaults.max_anisotropy,
            },
            uv_set: match record.field("uv-set") {
                Some(Value::Int(i)) => *i,
                _ => defaults.uv_set,
            },
            uv_scale_u: number("uv-scale-u").unwrap_or(1.0),
            uv_scale_v: number("uv-scale-v").unwrap_or(1.0),
            uv_pivot_u: number("uv-pivot-u").unwrap_or(defaults.uv_pivot_u),
            uv_pivot_v: number("uv-pivot-v").unwrap_or(defaults.uv_pivot_v),
            uv_offset_u: number("uv-offset-u").unwrap_or(0.0),
            uv_offset_v: number("uv-offset-v").unwrap_or(0.0),
            uv_rotation: number("uv-rotation").unwrap_or(0.0),
            uv_flip_u: matches!(record.field("uv-flip-u"), Some(Value::Bool(true))),
            uv_flip_v: matches!(record.field("uv-flip-v"), Some(Value::Bool(true))),
            inherited_uv_transform: defaults.inherited_uv_transform,
        })
    }
}

impl SceneMaterialMaps {
    fn from_record(
        record: &RecordValue,
        resolve: &impl Fn(&str) -> Option<TextureAsset3D>,
    ) -> Option<Arc<Self>> {
        let mut maps = Self::default();
        for (name, value) in record.fields() {
            if let Some(slot) = maps.slot_mut(name) {
                *slot = Some(SceneTexture::from_value(value, resolve));
            }
        }
        (maps != Self::default()).then(|| Arc::new(maps))
    }
}

impl SceneMaterialBinding {
    #[doc(hidden)]
    pub fn palette_from_record(
        palette: &RecordValue,
        textures: &impl Fn(&str) -> Option<TextureAsset3D>,
        shaders: &impl Fn(&str) -> Option<Arc<str>>,
        probes: &impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
    ) -> Vec<Self> {
        palette
            .fields()
            .filter_map(|(name, value)| {
                let style = SceneMaterial::from_value(value, textures, shaders, probes)?;
                let slot = match value {
                    Value::Record(record) => match record.field("slot") {
                        Some(Value::String(slot)) => Some(slot.as_str()),
                        _ => None,
                    },
                    _ => None,
                };
                Self::for_field(name, slot, style)
            })
            .collect()
    }
}

impl SceneMaterial {
    #[doc(hidden)]
    pub fn from_value(
        value: &Value,
        textures: &impl Fn(&str) -> Option<TextureAsset3D>,
        shaders: &impl Fn(&str) -> Option<Arc<str>>,
        probes: &impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
    ) -> Option<Self> {
        match value {
            Value::Record(record) => Self::from_record(record, textures, shaders, probes),
            Value::MeshMaterial3D(snapshot) => Self::from_snapshot(snapshot.clone()),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn from_record(
        record: &RecordValue,
        textures: &impl Fn(&str) -> Option<TextureAsset3D>,
        shaders: &impl Fn(&str) -> Option<Arc<str>>,
        probes: &impl Fn(&str) -> Option<Arc<EnvironmentProbe>>,
    ) -> Option<Self> {
        let boolean = |name| match record.field(name) {
            Some(Value::Bool(value)) => Some(*value),
            _ => None,
        };
        if boolean("enabled") == Some(false) {
            return None;
        }
        let number = |name| match record.field(name) {
            Some(Value::Float(value)) => Some(*value),
            _ => None,
        };
        let color = |name| match record.field(name) {
            Some(Value::Color(value)) => Some(*value),
            _ => None,
        };
        let alpha_cutoff = number("alpha-cutoff");
        Some(Self {
            source_material: match record.field("source-material") {
                Some(Value::MeshMaterial3D(material)) => Some(material.clone()),
                _ => None,
            },
            light_probe: match record.field("light-probe") {
                Some(Value::String(key)) => Some(probes(key)),
                _ => None,
            },
            material_shader: match record.field("material-shader") {
                Some(Value::String(key)) => Some(shaders(key)),
                _ => None,
            },
            shader_parameters: match record.field("shader-parameters") {
                Some(Value::Vector3D(parameters)) => Some(*parameters),
                _ => None,
            },
            shader_displacement: number("shader-displacement"),
            shader_textures: match record.field("shader-textures") {
                Some(Value::RecordList(list)) => {
                    Some(record_buffer_inputs(list, MAX_TEXTURES, textures).into())
                }
                _ => None,
            },
            base_item: record
                .field("base-item")
                .and_then(|value| SceneTexture::authored(value, SceneTexture::item_defaults()))
                .map(SceneTexture::prepare_item),
            specular_reflection_item: record
                .field("specular-reflection-item")
                .and_then(|value| SceneTexture::authored(value, SceneTexture::item_defaults()))
                .map(SceneTexture::prepare_item),
            maps: SceneMaterialMaps::from_record(record, textures),
            channels: MaterialChannels::from_fields(CHANNEL_FIELDS.iter().filter_map(
                |(name, _)| match record.field(name)? {
                    Value::String(value) => Some((*name, value.as_str())),
                    _ => None,
                },
            )),
            vertex_colors: boolean("vertex-colors"),
            vertex_masks: VertexColorMasks::from_fields(VERTEX_MASK_FIELDS.iter().filter_map(
                |name| match record.field(name)? {
                    Value::String(value) => Some((*name, value.as_str())),
                    _ => None,
                },
            )),
            point_size: number("point-size"),
            line_width: number("line-width"),
            normal_strength: number("normal-strength"),
            clearcoat_normal_strength: number("clearcoat-normal-strength"),
            base_color: color("base-color"),
            opacity: number("opacity"),
            invert_opacity_map_value: boolean("invert-opacity-map-value"),
            height_amount: number("height-amount"),
            sheen_color: color("sheen-color"),
            sheen_roughness: number("sheen-roughness"),
            subsurface: number("subsurface"),
            subsurface_radius: number("subsurface-radius"),
            hair_strength: number("hair-strength"),
            hair_tangent: match record.field("hair-tangent") {
                Some(Value::Vector3D(tangent)) => Some(*tangent),
                _ => None,
            },
            diffuse_transmission: number("diffuse-transmission"),
            diffuse_transmission_color: color("diffuse-transmission-color"),
            iridescence_factor: number("iridescence-factor"),
            iridescence_index_of_refraction: number("iridescence-index-of-refraction"),
            iridescence_thickness_minimum: number("iridescence-thickness-minimum"),
            iridescence_thickness_maximum: number("iridescence-thickness-maximum"),
            min_height_map_samples: match record.field("min-height-map-samples") {
                Some(Value::Int(value)) => Some(*value),
                _ => None,
            },
            max_height_map_samples: match record.field("max-height-map-samples") {
                Some(Value::Int(value)) => Some(*value),
                _ => None,
            },
            workflow: match record.field("material-workflow") {
                Some(Value::String(name)) => MeshWorkflow::named(name),
                _ => None,
            },
            glossiness: number("glossiness"),
            metalness: number("metalness"),
            anisotropy_strength: number("anisotropy-strength"),
            anisotropy_rotation: number("anisotropy-rotation"),
            roughness: number("roughness"),
            emissive_color: color("emissive-color"),
            emissive_factor: match record.field("emissive-factor") {
                Some(Value::Vector3D(factor)) => Some(*factor),
                _ => None,
            },
            emissive_strength: number("emissive-strength"),
            alpha_mode: match record.field("alpha-mode") {
                Some(Value::String(name)) => Self::alpha(name, alpha_cutoff),
                _ => None,
            },
            blend_mode: match record.field("blend-mode") {
                Some(Value::String(name)) => MeshBlendMode::named(name),
                _ => None,
            },
            depth_draw_mode: match record.field("depth-draw-mode") {
                Some(Value::String(name)) => MeshDepthDraw::named(name),
                _ => None,
            },
            alpha_cutoff,
            cull_mode: match record.field("cull-mode") {
                Some(Value::String(name)) => MeshCullMode::named(name),
                _ => None,
            },
            unlit: boolean("unlit"),
            clearcoat: number("clearcoat"),
            clearcoat_roughness: number("clearcoat-roughness"),
            transmission: number("transmission"),
            index_of_refraction: number("index-of-refraction"),
            clearcoat_fresnel_scale_bias_enabled: boolean("clearcoat-fresnel-scale-bias-enabled"),
            clearcoat_fresnel_bias: number("clearcoat-fresnel-bias"),
            clearcoat_fresnel_scale: number("clearcoat-fresnel-scale"),
            clearcoat_fresnel_power: number("clearcoat-fresnel-power"),
            fresnel_scale_bias_enabled: boolean("fresnel-scale-bias-enabled"),
            fresnel_bias: number("fresnel-bias"),
            fresnel_scale: number("fresnel-scale"),
            fresnel_power: number("fresnel-power"),
            dispersion: number("dispersion"),
            attenuation_distance: number("attenuation-distance"),
            attenuation_color: color("attenuation-color"),
            thickness: number("thickness"),
            specular_color: color("specular-color"),
            specular_amount: number("specular-amount"),
            specular_tint: number("specular-tint"),
            occlusion_amount: number("occlusion-amount"),
        })
    }
}

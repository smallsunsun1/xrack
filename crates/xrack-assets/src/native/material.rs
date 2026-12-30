//! Imported material parameters and texture sampling are data as well.
//! A change of roughness or authoring workflow must not recompile Rust.
use super::{
    bad,
    wire::{Decoder, Encoder, Wire, choices, fields},
};
use std::{io::Result, sync::Arc};
use xrack_runtime::scene3d::*;

choices!(MeshLighting {0=>Material,1=>VertexNormal,2=>BaseAndEmission});
choices!(MeshTopology {0=>Triangles,1=>Lines,2=>Points});
choices!(TextureWrap {0=>Clamp,1=>Repeat,2=>Mirror});
choices!(TextureFilter {0=>Nearest,1=>Linear});
choices!(MeshCullMode {0=>Back,1=>Front,2=>None});
choices!(MeshDepthDraw {0=>OpaqueOnly,1=>Always,2=>Never,3=>OpaquePrepass});
choices!(MeshBlendMode {0=>SourceOver,1=>Screen,2=>Multiply});
choices!(MeshWorkflow {0=>MetallicRoughness,1=>SpecularGlossiness});
fields!(MeshPart {
    lighting,
    topology,
    vertices,
    material,
    volume_inverse
});
fields!(MeshMaterialSlot { source_index, name });
fields!(MeshAssetTexture {
    source_index,
    selector,
    texture
});
fields!(TextureTransform { rows });
fields!(MeshTexture {
    image,
    sampling,
    uv_slot,
    transform
});
fields!(MeshMaterial {
    point_size,line_width,base_color,opacity,opacity_texture,
    invert_opacity_map_value,base_texture,channels,vertex_colors,vertex_masks,
    alpha_mode,blend_mode,depth_draw_mode,cull_mode,pbr
} without base_item,shader);
fields!(MeshScattering {
    subsurface,
    radius_mm,
    hair_strength,
    hair_tangent
});
fields!(MeshPbr {
    workflow,scattering,anisotropy,fresnel,metallic,roughness,emissive,occlusion_strength,
    surface_texture,height_map,iridescence,sheen,diffuse_transmission,specular_reflection,
    separate_surface_maps,emissive_texture,occlusion_texture,normal_map,clearcoat,
    dielectric,transmission
} without light_probe);
fields!(MeshSheen {
    color,
    roughness,
    color_texture,
    roughness_texture
});
fields!(MeshAnisotropy {
    strength,
    rotation,
    texture
});
fields!(MeshDiffuseTransmission {
    factor,
    color,
    factor_texture,
    color_texture
});
fields!(MeshIridescence {
    factor,
    ior,
    thickness_nm,
    factor_texture,
    thickness_texture
});
fields!(MeshHeightMap {
    texture,
    amount,
    samples
});
fields!(MeshFresnel {
    power,
    scale,
    bias,
    scale_bias_enabled
});
fields!(MeshSpecularReflection {image} without item);
fields!(MeshSurfaceMaps {
    metalness,
    roughness
});
fields!(MeshTransmission {
    factor,
    texture,
    volume
});
fields!(MeshVolume {
    thickness,
    thickness_in_prepared_space,
    dispersion,
    texture,
    attenuation_distance,
    attenuation_color
});
fields!(MeshDielectric {
    ior,
    specular,
    tint,
    color,
    specular_texture,
    color_texture
});
fields!(MeshClearcoat {
    fresnel,
    amount,
    roughness,
    amount_texture,
    roughness_texture,
    normal_map
});
fields!(MeshNormalMap { texture, scale });

impl Wire for TextureSampling {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&self.wrap[0])?;
        w.field(&self.wrap[1])?;
        w.field(&self.min_filter)?;
        w.field(&self.mag_filter)?;
        w.field(&self.mip_filter)?;
        w.field(&self.max_anisotropy)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(Self {
            wrap: [r.field()?, r.field()?],
            min_filter: r.field()?,
            mag_filter: r.field()?,
            mip_filter: r.field()?,
            max_anisotropy: r.field()?,
        })
    }
}

impl Wire for MeshAlphaMode {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        match self {
            Self::Default => w.field(&0u8),
            Self::Opaque => w.field(&1u8),
            Self::Mask(cutoff) => {
                w.field(&2u8)?;
                w.field(cutoff)
            }
            Self::Blend => w.field(&3u8),
            Self::InstanceBlend {
                cutoff,
                builtin,
                source_alpha,
            } => {
                w.field(&4u8)?;
                w.field(cutoff)?;
                w.field(builtin)?;
                w.field(source_alpha)
            }
        }
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        match r.field::<u8>()? {
            0 => Ok(Self::Default),
            1 => Ok(Self::Opaque),
            2 => Ok(Self::Mask(r.field()?)),
            3 => Ok(Self::Blend),
            4 => Ok(Self::InstanceBlend {
                cutoff: r.field()?,
                builtin: r.field()?,
                source_alpha: r.field()?,
            }),
            _ => Err(bad("invalid alpha mode")),
        }
    }
}

macro_rules! overrides {
    ($t:ty) => {
        impl Wire for $t {
            fn write(&self, w: &mut Encoder) -> Result<()> {
                w.field(&self.authored_fields().count())?;
                for (k, v) in self.authored_fields() {
                    w.text(k)?;
                    w.text(v)?;
                }
                Ok(())
            }
            fn read(r: &mut Decoder<'_>) -> Result<Self> {
                let n = r.count()?;
                let mut fields = Vec::new();
                for _ in 0..n {
                    fields.push((r.text()?, r.text()?));
                }
                let value = Self::from_fields(fields.iter().copied());
                if value.authored_fields().count() != fields.len()
                    || value
                        .authored_fields()
                        .zip(fields)
                        .any(|((k, v), (a, b))| k != a || v != b)
                {
                    return Err(bad("invalid material override"));
                }
                Ok(value)
            }
        }
    };
}
overrides!(MaterialChannels);
overrides!(VertexColorMasks);

// References can only point to an image already decoded in the same record.
// Repeated texture slots and the node catalog share a single decoded image.
impl Wire for Arc<MeshImage> {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        let key = Arc::as_ptr(self) as usize;
        if let Some(&i) = w.images.get(&key) {
            return w.field(&i);
        }
        let i = w.images.len();
        w.images.insert(key, i);
        w.field(&i)?;
        w.field(&self.size())?;
        let data = (w.encode_image)(self).map_err(bad)?;
        w.bytes(&data)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        let index: usize = r.field()?;
        if index != r.images.len() {
            return r
                .images
                .get(index)
                .cloned()
                .ok_or_else(|| bad("invalid texture reference"));
        }
        let size = r.field()?;
        let image = MeshImage::from_packed(size, r.bytes()?)
            .ok_or_else(|| bad("invalid texture payload"))?;
        let value = Arc::new(image);
        r.images.push(value.clone());
        Ok(value)
    }
}

#[test]
fn optical_materials_round_trip_in_the_external_mesh_stream() -> Result<()> {
    use xrack_runtime::{Color, RecordList, RecordValue, Value, Vector3D};
    let style = RecordValue::new(
        "Finish",
        [
            ("subsurface".into(), Value::Float(0.75)),
            ("subsurface-radius".into(), Value::Float(2.5)),
            ("hair-strength".into(), Value::Float(0.625)),
            (
                "hair-tangent".into(),
                Value::Vector3D(Vector3D::new(0., 0., -2.)),
            ),
        ]
        .into(),
    );
    let row = RecordValue::new(
        "Object",
        [
            ("id".into(), Value::String("strand".into())),
            ("mesh".into(), Value::String("primitive:box".into())),
            ("x".into(), Value::Float(0.)),
            ("y".into(), Value::Float(0.)),
            ("z".into(), Value::Float(0.)),
            ("yaw".into(), Value::Float(0.)),
            ("pitch".into(), Value::Float(0.)),
            ("roll".into(), Value::Float(0.)),
            ("scale-x".into(), Value::Float(1.)),
            ("scale-y".into(), Value::Float(1.)),
            ("scale-z".into(), Value::Float(1.)),
            ("color".into(), Value::Color(Color(0xffffffff))),
            ("material".into(), Value::Record(style)),
        ]
        .into(),
    );
    let model = record_objects(&RecordList::new("Object", vec![row]), |_| None, |_| None);
    let source = &model.objects()[0].mesh.materials()[0];
    let mut output = Encoder::new(|_| unreachable!("no image in optical profile"));
    output.field(source)?;
    let mut stream = Decoder::new(&output.data);
    let decoded = stream.field::<MeshMaterial>()?;
    stream.finish()?;
    assert_eq!(&decoded, source);
    let optical = decoded.pbr.unwrap().scattering.unwrap();
    assert_eq!(optical.shader_words(), [0., 0., -1., 0.625]);
    assert_eq!((optical.subsurface, optical.radius_mm), (0.75, 2.5));
    assert!(
        Decoder::new(&output.data[..output.data.len() - 1])
            .field::<MeshMaterial>()
            .is_err()
    );
    Ok(())
}

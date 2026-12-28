//! Prepared animation data. Preserve authoring indices and the exact samples
//! used by the interpreter, including sparse morph tracks and instance colors.
use super::{
    bad,
    wire::{Decoder, Encoder, Wire, choices, fields},
};
use std::io::Result;
use xrack_runtime::scene3d::*;

choices!(MeshCameraProjection {
  0=>Perspective{yfov,aspect,near,far},
  1=>Orthographic{xmag,ymag,near,far},
});
choices!(SceneLightSource {
  0=>Directional{toward_light},
  1=>Point{position,inverse_range_squared},
  2=>Spot{position,inverse_range_squared,toward_light,cone_scale,cone_offset,outer_cos},
});
choices!(MeshInterpolation {0=>Step,1=>Linear,2=>CubicSpline});
choices!(MeshAnimationProperty {0=>Translation,1=>Rotation,2=>Scale});
fields!(MeshCamera {
    node,
    source_node,
    name,
    lens
});
fields!(MeshSkinJoint { node, inverse_bind });
fields!(MeshSkin { joints });
fields!(MeshAnimationNode {
    source_node,
    parent,
    mesh,
    skin,
    morph_weights,
    transform,
    instances
});
fields!(MeshAnimationClip {
    index,
    name,
    tracks,
    morph_tracks
});

impl Wire for MeshNodeTransform {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        match self {
            Self::Matrix(matrix) => {
                w.field(&0u8)?;
                w.field(matrix)
            }
            Self::Trs {
                translation,
                rotation,
                scale,
            } => {
                w.field(&1u8)?;
                w.field(translation)?;
                w.field(rotation)?;
                w.field(scale)
            }
        }
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        match r.field::<u8>()? {
            0 => Ok(Self::Matrix(r.field()?)),
            1 => Ok(Self::Trs {
                translation: r.field()?,
                rotation: r.field()?,
                scale: r.field()?,
            }),
            _ => Err(bad("invalid transform kind")),
        }
    }
}

impl Wire for MeshLight {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&self.node)?;
        let light = &self.light;
        w.field(&light.source)?;
        w.field(&light.radiance)?;
        w.field(&light.ambient)?;
        w.field(&light.falloff.coefficients())?;
        w.field(&light.casts_shadow)?;
        w.field(&light.layers)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(Self {
            node: r.field()?,
            light: SceneLight {
                source: r.field()?,
                radiance: r.field()?,
                ambient: r.field()?,
                falloff: LightFalloff::default()
                    .with_coefficients(r.field::<[f32; 3]>()?.map(|v| Some(f64::from(v)))),
                casts_shadow: r.field()?,
                layers: r.field()?,
                shadow: Default::default(),
                shadow_projection: Default::default(),
                bake_mode: Default::default(),
                scope: Default::default(),
                node_rank: 0,
            },
        })
    }
}

impl Wire for MeshInstances {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.block(|b| b.extend(self.packed_words().flat_map(f32::to_le_bytes)))?;
        w.block(|b| {
            b.extend(
                self.colors()
                    .iter()
                    .flatten()
                    .copied()
                    .flat_map(f32::to_le_bytes),
            )
        })?;
        w.block(|b| {
            b.extend(
                self.data()
                    .iter()
                    .flatten()
                    .copied()
                    .flat_map(f32::to_le_bytes),
            )
        })
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Self::from_packed(r.bytes()?, r.bytes()?, r.bytes()?)
            .ok_or_else(|| bad("invalid instance transforms"))
    }
}

macro_rules! track {
    ($t:ident,$kind:ident,$samples:expr) => {
        impl Wire for $t {
            fn write(&self, w: &mut Encoder) -> Result<()> {
                w.field(&self.node)?;
                w.field(&self.$kind)?;
                w.field(&self.interpolation)?;
                w.block(|out| out.extend(self.times.iter().copied().flat_map(f32::to_le_bytes)))?;
                w.block(|out| {
                    out.extend(
                        ($samples)(&self.values)
                            .iter()
                            .copied()
                            .flat_map(f32::to_le_bytes),
                    )
                })
            }
            fn read(r: &mut Decoder<'_>) -> Result<Self> {
                Self::from_packed(r.field()?, r.field()?, r.field()?, r.bytes()?, r.bytes()?)
                    .ok_or_else(|| bad("invalid animation samples"))
            }
        }
    };
}
fn transform_samples(data: &[[f32; 4]]) -> &[f32] {
    data.as_flattened()
}
fn morph_samples(data: &[f32]) -> &[f32] {
    data
}
track!(MeshAnimationTrack, property, transform_samples);
track!(MorphAnimationTrack, width, morph_samples);

impl Wire for AnimatedMesh {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.list(self.meshes())?;
        w.list(self.nodes())?;
        w.list(self.clips())?;
        w.list(self.skins())?;
        w.list(self.lights())?;
        w.list(self.cameras())?;
        super::mesh::write_catalog(w, self.node_catalog())
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        let rig = Self::new(
            r.field()?,
            r.field()?,
            r.field()?,
            r.field()?,
            r.field()?,
            r.field()?,
        )
        .map_err(|_| bad("invalid animated asset"))?;
        Ok(match super::mesh::read_catalog(r)? {
            Some(catalog) => rig.with_node_catalog(catalog),
            None => rig,
        })
    }
}

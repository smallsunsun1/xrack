//! Write already resolved assets. No importer or original file decoder is
//! required by the installed game.
use super::{
    archive::{Kind, Writer},
    bad,
};
use std::{collections::BTreeMap, io::Result};
use xrack_runtime::{ImageFormat, scene3d::*};

impl Writer {
    pub fn values(&mut self, values: &super::AotValues) -> Result<()> {
        self.write(Kind::Values, "", |w| w.field(values))
    }
    pub fn image(
        &mut self,
        key: &str,
        size: [u32; 2],
        format: ImageFormat,
        data: &[u8],
    ) -> Result<()> {
        self.write(Kind::Image, key, |w| {
            w.field(&size)?;
            w.field(&format)?;
            w.field(&0u32)?;
            w.field(&1usize)?;
            w.field(&0u32)?;
            w.bytes(data)
        })
    }
    pub fn animation(
        &mut self,
        key: &str,
        size: [u32; 2],
        plays: u32,
        frames: &[(u32, Vec<u8>)],
    ) -> Result<()> {
        self.write(Kind::Image, key, |w| {
            w.field(&size)?;
            w.field(&ImageFormat::Png)?;
            w.field(&plays)?;
            w.field(&frames.len())?;
            for (end, frame) in frames {
                w.field(end)?;
                w.bytes(frame)?;
            }
            Ok(())
        })
    }
    pub fn translations(
        &mut self,
        default: &str,
        entries: &BTreeMap<String, String>,
    ) -> Result<()> {
        self.write(Kind::Translations, "", |w| {
            w.text(default)?;
            w.field(&entries.len())?;
            for (name, source) in entries {
                w.text(name)?;
                w.text(source)?;
            }
            Ok(())
        })
    }
    pub fn fonts(&mut self, fonts: &[Vec<u8>]) -> Result<()> {
        self.write(Kind::Fonts, "", |w| {
            w.field(&fonts.len())?;
            for data in fonts {
                w.bytes(data)?;
            }
            Ok(())
        })
    }
    pub fn mesh(&mut self, key: &str, mesh: &MeshAsset) -> Result<()> {
        self.write(Kind::Mesh, key, |w| w.field(mesh))
    }
    pub fn texture(&mut self, key: &str, value: &std::sync::Arc<MeshImage>) -> Result<()> {
        self.write(Kind::Texture, key, |w| {
            w.field(&false)?;
            w.field(value)
        })
    }
    pub fn scene(
        &mut self,
        scene: &SceneAssets,
        cube: fn(&CubeTexture3D) -> std::result::Result<Vec<u8>, String>,
        probe: fn(&EnvironmentProbe) -> std::result::Result<Vec<u8>, String>,
    ) -> Result<()> {
        for (key, mesh) in &scene.meshes {
            self.mesh(key, mesh)?;
        }
        for (key, texture) in &scene.textures {
            self.write(Kind::Texture, key, |w| match texture {
                TextureAsset3D::Cubemap(value) => {
                    w.field(&true)?;
                    w.field(&value.side())?;
                    w.field(&value.levels())?;
                    w.bytes(&cube(value).map_err(bad)?)
                }
                TextureAsset3D::Image(value) => {
                    w.field(&false)?;
                    w.field(value)
                }
            })?;
        }
        for (key, env) in &scene.environments {
            self.write(Kind::Environment, key, |w| {
                w.field(env.diffuse())?;
                w.field(env.upper_diffuse())?;
                w.bytes(&probe(env).map_err(bad)?)
            })?;
        }
        for (key, value) in &scene.sky_shaders {
            self.write(Kind::Sky, key, |w| {
                w.text(&value.source)?;
                w.list(&value.fields)
            })?;
        }
        for (kind, table) in [
            (Kind::Shader, &scene.material_shaders),
            (Kind::Effect, &scene.effects),
        ] {
            for (key, source) in table {
                self.write(kind, key, |w| w.text(source))?;
            }
        }
        for (key, value) in &scene.point_clouds {
            self.write(Kind::Points, key, |w| {
                w.block(|out| {
                    out.extend(
                        value
                            .points()
                            .iter()
                            .flatten()
                            .copied()
                            .flat_map(f32::to_le_bytes),
                    )
                })
            })?;
        }
        for (key, value) in &scene.instance_tables {
            self.write(Kind::Instances, key, |w| {
                w.block(|out| out.extend(value.packed_words().flat_map(f32::to_le_bytes)))
            })?;
        }
        Ok(())
    }
}

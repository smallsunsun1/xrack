use super::{
    EnvironmentProbe, InstanceTable3D, MeshAsset, ParticlePointCloud, SkyShader, TextureAsset3D,
};
use std::{collections::BTreeMap, sync::Arc};

/// Prepared resources indexed by the same keys as the scene's mesh, texture
/// and environment inputs. Shared by native views and the XR asset resolver.
#[derive(Default)]
pub struct SceneAssets {
    pub meshes: BTreeMap<String, MeshAsset>,
    pub point_clouds: BTreeMap<String, ParticlePointCloud>,
    pub instance_tables: BTreeMap<String, InstanceTable3D>,
    pub environments: BTreeMap<String, Arc<EnvironmentProbe>>,
    pub textures: BTreeMap<String, TextureAsset3D>,
    pub material_shaders: BTreeMap<String, Arc<str>>,
    pub sky_shaders: BTreeMap<String, Arc<SkyShader>>,
    pub effects: BTreeMap<String, Arc<str>>,
}

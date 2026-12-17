//! Convert the rigid, uniform-opacity subset of native Scene3D into a render asset.
//! Materials outside the explicit world palette stay on the native path.
use super::*;
#[cfg(not(target_family = "wasm"))]
pub use crate::renderer::gpu_world::TileDirectory;
pub use crate::renderer::gpu_world::{
    Frame as SceneLighting, GeometryLod, Particle, ParticleSystem, PointLight, Tile,
    Vertex as LodVertex, VirtualTexture, Volume,
};
use crate::{
    game::transform::decompose,
    renderer::gpu_world::{
        Batch, GpuScene, GpuWorld, Instance, Joint, MaterialRange, MetallicRoughness, Skin, Vertex,
        WorldMaterial,
    },
    runtime::scene3d::{
        Mesh3D, MeshAlphaMode, MeshBlendMode, MeshTopology, MeshWorkflow, SceneObject, Transform3D,
    },
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

/// Translate native placement, tint, layer membership and interaction flags.
/// The caller can attach the pair to an existing entity or move the transform
/// into LocalTransform for hierarchy and physics participation.
pub fn native_model(key: u32, object: &SceneObject) -> Result<(Model, RenderStyle), String> {
    if object.tint_alpha() < 1.
        || object.skin_palette().is_some()
        || object.morph_weights().is_some()
    {
        return Err("expected an opaque rigid placement".into());
    }
    let [a, b, c] = object.transform_rows();
    let transform = Transform3D::from_coefficients(
        [
            a[0], b[0], c[0], a[1], b[1], c[1], a[2], b[2], c[2], a[3], b[3], c[3],
        ]
        .map(f64::from),
    );
    let (_, scale) = decompose(transform).ok_or("invalid native placement")?;
    if scale.x <= 0.
        || (scale.x - scale.y).abs() > scale.x * 1e-6
        || (scale.z - scale.y).abs() > scale.y * 1e-6
    {
        return Err("native placement requires a positive uniform scale".into());
    }
    let (low, high) = object.render_bounds();
    let radius = (0..3)
        .map(|i| low[i].abs().max(high[i].abs()).powi(2))
        .sum::<f32>()
        .sqrt();
    let [r, g, b, _] = object.color.0.to_be_bytes();
    Ok((
        Model {
            prefab: key,
            transform,
        },
        RenderStyle {
            radius,
            tint: [r, g, b].map(|v| f32::from(v) / 255.),
            layers: object.layers,
            pickable: object.is_pickable(),
            binding: Instance {
                voxelize: object.casts_shadow,
                ..Default::default()
            },
            ..Default::default()
        },
    ))
}

type Loader = Rc<RefCell<dyn FnMut(Tile) -> Result<Option<Vec<u8>>, String>>>;

/// Device-independent inputs to a resident ECS asset. Shards, bindings,
/// GPU allocation and renderer registration belong to RenderWorld.
pub struct RenderAsset {
    batch: Batch,
    scene: GpuScene,
    load: Loader,
    palette: Vec<WorldMaterial>,
    spans: Vec<MaterialRange>,
    opacity: f32,
    radius: f32,
}
fn defaults() -> (Volume, VirtualTexture) {
    (
        Volume {
            origin: [-8.; 3],
            spacing: 1.,
            size: [17; 3],
            bounces: 1,
            reflectance: 0.8,
        },
        VirtualTexture {
            edge: 1,
            side: 1,
            slots: 2,
            uploads_per_frame: 1,
            root: vec![255; 4],
        },
    )
}
impl RenderAsset {
    /// Convert supported opaque or constant-opacity triangle meshes.
    pub fn mesh(mesh: Mesh3D) -> Result<Self, String> {
        if mesh.model_blend().is_some()
            || mesh.morph_geometry().is_some()
            || mesh.influences().is_some()
            || mesh
                .parts()
                .iter()
                .any(|p| p.topology != MeshTopology::Triangles)
        {
            return Err("expected a rigid triangle mesh".into());
        }
        let capacity = 1024;
        let (volume, texture) = defaults();
        let mut palette = Vec::new();
        let mut spans = Vec::new();
        let mut opacity = None;
        for (range, material) in mesh.triangle_sections() {
            let alpha = material.as_ref().map_or(1., |m| match m.alpha_mode {
                MeshAlphaMode::Opaque => m.opacity,
                _ => m.opacity * m.base_color[3],
            });
            if !(0. < alpha && alpha <= 1.) || opacity.replace(alpha).is_some_and(|a| a != alpha) {
                return Err(
                    "split surfaces with different opacity into separate GPU batches".into(),
                );
            }
            let Some(m) = material else { continue };
            if m.blend_mode != MeshBlendMode::SourceOver
                || !matches!(
                    m.alpha_mode,
                    MeshAlphaMode::Opaque | MeshAlphaMode::Default | MeshAlphaMode::Blend
                )
                || m.shader.is_some()
                || m.base_texture.is_some()
                || m.base_item.is_some()
                || m.opacity_texture.is_some()
                || m.vertex_colors
                || m.pbr.as_ref().is_some_and(|p| {
                    p.workflow != MeshWorkflow::MetallicRoughness
                        || p.fresnel != Default::default()
                        || p.anisotropy.is_some()
                        || p.surface_texture.is_some()
                        || p.height_map.is_some()
                        || p.iridescence.is_some()
                        || p.sheen.is_some()
                        || p.diffuse_transmission.is_some()
                        || p.specular_reflection.is_some()
                        || p.light_probe.is_some()
                        || p.separate_surface_maps.is_some()
                        || p.emissive_texture.is_some()
                        || p.occlusion_texture.is_some()
                        || p.normal_map.is_some()
                        || p.clearcoat.is_some()
                        || p.dielectric.is_some()
                        || p.transmission.is_some()
                })
            {
                return Err(
                    "native surface requires a custom world asset or the native material pipeline"
                        .into(),
                );
            }
            let [r, g, b, _] = m.base_color;
            let surface = WorldMaterial {
                albedo: [r, g, b],
                pbr: m.pbr.as_ref().map(|p| MetallicRoughness {
                    metallic: p.metallic,
                    roughness: p.roughness,
                }),
                emission: m.pbr.as_ref().map_or([0.; 3], |p| p.emissive),
                ..Default::default()
            };
            if range.start % 3 != 0 || range.end % 3 != 0 {
                return Err("unaligned triangle section".into());
            }
            spans.push(MaterialRange {
                mesh: 0,
                lod: 0,
                triangles: (range.start / 3) as u32..(range.end / 3) as u32,
                material: palette.len(),
            });
            palette.push(surface);
        }
        let batch = Batch {
            vertices: mesh
                .vertices()
                .iter()
                .map(|v| Vertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                    bones: [0; 8],
                    weights: [1., 0., 0., 0., 0., 0., 0., 0.],
                })
                .collect(),
            capacity,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            volume,
            texture,
        };

        let mut asset = Self::build(batch)?;
        asset.palette = palette;
        asset.spans = spans;
        asset.opacity = opacity.unwrap_or(1.);
        Ok(asset)
    }
    fn build(batch: Batch) -> Result<Self, String> {
        batch.validate()?;
        let scene = GpuScene {
            meshlets: batch.vertices.len() > 64 * 3,
            ..Default::default()
        };
        Ok(Self {
            batch,
            scene,
            load: Rc::new(RefCell::new(|_| Ok(None))),
            palette: vec![],
            spans: vec![],
            opacity: 1.,
            radius: 0.001,
        })
    }
    /// Animated bounds must cover all sampled poses, including excursions
    /// outside the bind-pose mesh. The source tracks remain on the GPU.
    pub fn animated(
        mesh: &crate::runtime::scene3d::AnimatedMesh,
        node: usize,
        clip: usize,
        radius: f32,
    ) -> Result<Self, String> {
        if !radius.is_finite() || radius <= 0. {
            return Err("expected positive animation radius".into());
        }
        let (volume, texture) = defaults();
        let mut asset = Self::build(Batch::from_gltf(mesh, node, clip, 1024, texture, volume)?)?;
        asset.radius = asset.radius.max(radius);
        Ok(asset)
    }
    pub fn capacity(mut self, n: u32) -> Self {
        self.batch.capacity = n;
        self
    }
    pub fn lighting(mut self, volume: Volume, levels: u8, follow_camera: bool) -> Self {
        self.batch.volume = volume;
        self.scene.light_levels = levels;
        self.scene.follow_camera = follow_camera;
        self
    }
    pub fn texture(
        mut self,
        texture: VirtualTexture,
        load: impl FnMut(Tile) -> Result<Option<Vec<u8>>, String> + 'static,
    ) -> Self {
        self.batch.texture = texture;
        self.load = Rc::new(RefCell::new(load));
        self
    }
    pub fn lods(mut self, lods: Vec<GeometryLod>) -> Self {
        self.scene.lods = lods;
        self
    }
    /// Opt an opaque structural mesh into the current-frame occluder pass.
    pub fn occluder(mut self, enabled: bool) -> Self {
        self.scene.occluders = if enabled { vec![0] } else { vec![] };
        self.scene.meshlets |= enabled;
        self
    }
    /// One particle emitter per asset, independent of the number of shards.
    pub fn particles(mut self, particles: ParticleSystem) -> Self {
        self.scene.particles = Some(particles);
        self
    }
    fn mount(&self, name: &str, index: usize) -> Result<GpuWorld, String> {
        let load = self.load.clone();
        let mut scene = self.scene.clone();
        if index != 0 {
            scene.particles = None;
        }
        let gpu = GpuWorld::register_scene(
            &format!("{name}/{index}"),
            self.batch.clone(),
            scene,
            move |key| {
                let mut read = load
                    .try_borrow_mut()
                    .map_err(|_| "recursive texture request")?;
                read(key)
            },
        )?;
        gpu.set_opacity(self.opacity)?;
        if !self.palette.is_empty() {
            gpu.set_materials(self.palette.clone(), &self.spans)?;
        }
        Ok(gpu)
    }
}
impl RenderWorld {
    pub fn add_mesh(&mut self, key: u32, mesh: Mesh3D) -> Result<(), String> {
        self.add_asset(key, RenderAsset::mesh(mesh)?)
    }
    /// Add content once. The first visible entity mounts its resources.
    pub fn add_asset(&mut self, key: u32, asset: RenderAsset) -> Result<(), String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        asset.batch.validate()?;
        if asset.opacity < 1.
            && (!asset.scene.occluders.is_empty() || asset.scene.particles.is_some())
        {
            return Err("particles and occluders require an opaque asset".into());
        }
        asset.batch.validate_scene(&asset.scene)?;
        let name = format!(
            "xrack/render-world/{}",
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        // A coarse mesh may protrude beyond the source mesh. Bound every
        // level as well as any additional excursion supplied by animation.
        let radius = asset
            .batch
            .vertices
            .iter()
            .chain(
                asset
                    .scene
                    .lods
                    .iter()
                    .flat_map(|level| level.vertices.iter()),
            )
            .map(|v| {
                v.position
                    .map(f64::from)
                    .into_iter()
                    .map(|x| x * x)
                    .sum::<f64>()
            })
            .fold(f64::from(asset.radius).powi(2), f64::max)
            .sqrt() as f32;
        if !radius.is_finite() {
            return Err("asset exceeds the supported radius".into());
        }
        self.register(key, move |index| asset.mount(&name, index))?;
        self.minimum_radius(key, radius);
        Ok(())
    }
    /// Legacy API for applications binding named batches themselves.
    pub fn register_rigid(
        &mut self,
        key: u32,
        name: impl Into<String>,
        mesh: Mesh3D,
        capacity: u32,
        volume: Volume,
    ) -> Result<(), String> {
        let name = name.into();
        if name.trim().is_empty() || !(1..=65_535).contains(&capacity) {
            return Err("expected a name and valid capacity".into());
        }
        let mut asset = RenderAsset::mesh(mesh)?.capacity(capacity);
        asset.batch.volume = volume;
        asset.scene = GpuScene::default();
        self.register(key, move |index| asset.mount(&name, index))
    }
}

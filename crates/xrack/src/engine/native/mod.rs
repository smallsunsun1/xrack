//! Convert the rigid, uniform-opacity subset of native Scene3D into a render asset.
//! Materials outside the explicit world palette stay on the native path.
use super::*;
mod automatic;
#[cfg(not(target_family = "wasm"))]
pub use crate::renderer::gpu_world::TileDirectory;
pub use crate::renderer::gpu_world::{
    Force, Frame as SceneLighting, GeometryBudget, GeometryDetail, GeometryLod, GeometryStream,
    Particle, ParticleProgram, ParticleSystem, PointLight, Tile, Vertex as LodVertex,
    VirtualTexture, Volume,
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
pub use automatic::{GeometryChoice, GeometryMotion, GeometryPlan, GeometryPolicy, PreparedMesh};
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
    stream: Option<GeometryStream>,
    palette: Vec<WorldMaterial>,
    spans: Vec<MaterialRange>,
    opacity: f32,
    program: ParticleProgram,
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
        Self::convert(&mesh, false)
    }
    /// Pack rigid meshes sharing a rendering policy into one GPU batch.
    /// Each instance selects its input mesh by zero-based RenderStyle.binding.mesh.
    /// Triangle ranges stay local to their mesh, including unpainted faces.
    pub fn rigid_set(meshes: impl IntoIterator<Item = Mesh3D>) -> Result<Self, String> {
        let mut iter = meshes.into_iter();
        let mut asset = Self::mesh(iter.next().ok_or("Expected at least one rigid mesh")?)?;
        for mesh in iter {
            let next = Self::mesh(mesh)?;
            if asset.opacity != next.opacity {
                return Err("Group rigid meshes by opacity".into());
            }
            let index =
                u32::try_from(asset.scene.meshes.len() + 1).map_err(|_| "Too many rigid meshes")?;
            let mut indices = Vec::with_capacity(next.palette.len());
            for surface in next.palette {
                let slot = if let Some(i) = asset.palette.iter().position(|s| *s == surface) {
                    i
                } else {
                    if asset.palette.len() >= 4096 {
                        return Err("Rigid material table exceeds capacity".into());
                    }
                    asset.palette.push(surface);
                    asset.palette.len() - 1
                };
                indices.push(slot);
            }
            for mut span in next.spans {
                span.mesh = index;
                span.material = *indices.get(span.material).ok_or("Invalid rigid surface")?;
                asset.spans.push(span);
            }
            asset.scene.meshlets |= next.scene.meshlets;
            asset
                .scene
                .meshes
                .push(crate::renderer::gpu_world::Geometry {
                    vertices: next.batch.vertices,
                    lods: vec![],
                });
        }
        asset.batch.validate_scene(&asset.scene)?;
        Ok(asset)
    }

    fn convert(mesh: &Mesh3D, split_textures: bool) -> Result<Self, String> {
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
                || (!split_textures && m.base_texture.is_some())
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
            stream: None,
            load: Rc::new(RefCell::new(|_| Ok(None))),
            palette: vec![],
            spans: vec![],
            opacity: 1.,
            program: Default::default(),
            radius: 0.001,
        })
    }
    /// Pin a boundary-preserving forest. A refinement uploads exactly one
    /// sibling pair; the GPU resolves a separate cut for every instance.
    pub fn clustered_geometry(
        cache: &crate::game::content::Cache,
        mesh: &crate::game::content::geometry::Geometry,
        budget: GeometryBudget,
        max_error_pixels: f64,
    ) -> Result<Self, String> {
        use crate::renderer::gpu_world::Cluster;
        let tree = mesh
            .clusters()
            .ok_or("geometry has no baked cluster forest")?;
        let convert = |v: crate::game::content::geometry::Vertex| Vertex {
            position: v.position,
            normal: v.normal,
            uv: v.uv,
            bones: [0; 8],
            weights: [1., 0., 0., 0., 0., 0., 0., 0.],
        };
        let vertices = tree
            .roots(cache)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(convert)
            .collect();
        let nodes = tree
            .nodes()
            .iter()
            .map(|c| Cluster {
                center: c.center,
                radius: c.radius,
                error: c.error,
                vertices: c.vertices,
                children: c.children,
            })
            .collect();
        let tree = tree.clone();
        let cache = cache.clone();
        let dag = tree.shared_groups() > 0;
        let pairs = tree.refinement_pairs().to_vec();
        let load = move |parent| {
            Ok(tree
                .children(&cache, parent)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(convert)
                .collect())
        };
        let stream = if dag {
            GeometryStream::cluster_dag(budget, nodes, max_error_pixels as f32, load)?
        } else {
            GeometryStream::clustered(budget, nodes, max_error_pixels as f32, load)?
        }
        .with_refinement_pairs(&pairs)?;
        let (volume, texture) = defaults();
        let mut asset = Self::build(Batch {
            vertices,
            capacity: 1,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            volume,
            texture,
        })?;
        asset.radius = mesh.radius() as f32;
        asset.scene.meshlets = true;
        asset.stream = Some(stream);
        Ok(asset)
    }
    /// Pin just the coarsest complete level of each rigid mesh. Store the
    /// requested mesh index in RenderStyle.binding.mesh. All levels in the
    /// batch share a texture atlas and one geometry pool per resident shard.
    pub fn paged_geometry(
        cache: &crate::game::content::Cache,
        meshes: &[crate::game::content::geometry::Geometry],
        budget: GeometryBudget,
        max_error_pixels: f64,
    ) -> Result<Self, String> {
        if meshes.is_empty()
            || meshes.len() > 32
            || meshes.iter().any(|mesh| mesh.levels() == 0)
            || meshes.iter().map(|m| m.levels()).sum::<usize>() > 32
            || !max_error_pixels.is_finite()
            || max_error_pixels <= 0.
        {
            return Err("invalid projected error or geometry range count".into());
        }
        let convert = |v: crate::game::content::geometry::Vertex| Vertex {
            position: v.position,
            normal: v.normal,
            uv: v.uv,
            bones: [0; 8],
            weights: [1., 0., 0., 0., 0., 0., 0., 0.],
        };
        let mut details = Vec::new();
        let mut roots = Vec::new();
        let mut radius = 0.001f32;
        for mesh in meshes {
            let last = mesh.levels() - 1;
            let root = mesh
                .load(cache, last, u64::MAX)
                .map_err(|e| e.to_string())?;
            roots.push(root.vertices.into_iter().map(convert).collect::<Vec<_>>());
            radius = radius.max(mesh.radius() as f32);
            let mut chain = vec![];
            for i in 0..last {
                let vertices = mesh.vertex_count(i).ok_or("missing level size")?;
                let below_pixels = mesh
                    .switch_radius(i + 1, max_error_pixels)
                    .ok_or("invalid LOD threshold")?;
                chain.push(GeometryDetail {
                    vertices: vertices as u32,
                    below_pixels,
                });
            }
            details.push(chain);
        }
        let cache = cache.clone();
        let meshes = meshes.to_vec();
        let source = GeometryStream::new(budget, details, move |r| {
            let mesh = meshes.get(r.mesh).ok_or("unknown mesh")?;
            let data = mesh
                .read_page(&cache, r.level, r.page)
                .map_err(|e| e.to_string())?;
            Ok(data.into_iter().map(convert).collect())
        })?;
        let mut roots = roots.into_iter();
        let (volume, texture) = defaults();
        let mut asset = Self::build(Batch {
            vertices: roots.next().ok_or("missing root")?,
            capacity: 1,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            volume,
            texture,
        })?;
        asset.radius = radius;
        asset.scene.meshlets = true;
        asset.scene.meshes = roots
            .map(|vertices| crate::renderer::gpu_world::Geometry {
                vertices,
                lods: vec![],
            })
            .collect();
        asset.stream = Some(source);
        Ok(asset)
    }
    /// Read complete cooked levels in a packed-source byte budget. The
    /// device admission check separately accounts for expanded GPU vertices.
    pub fn geometry(
        cache: &crate::game::content::Cache,
        mesh: &crate::game::content::geometry::Geometry,
        source_budget: u64,
        max_error: f64,
    ) -> Result<Self, String> {
        use crate::game::content::geometry::Resident;
        if !max_error.is_finite() || max_error <= 0. {
            return Err("expected positive pixel error".into());
        }
        let vertices = |lod: Resident| {
            lod.vertices
                .into_iter()
                .map(|v| Vertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                    bones: [0; 8],
                    weights: [1., 0., 0., 0., 0., 0., 0., 0.],
                })
                .collect::<Vec<_>>()
        };
        let base = mesh
            .load(cache, 0, source_budget)
            .map_err(|e| e.to_string())?;
        let mut remaining = source_budget - base.bytes;
        let mut index = base.index + 1;
        let (volume, texture) = defaults();
        let mut asset = Self::build(Batch {
            vertices: vertices(base),
            capacity: 1024,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            volume,
            texture,
        })?;
        asset.radius = mesh.radius() as f32;
        let mut previous = f32::INFINITY;
        while index < mesh.levels() {
            let Some(n) = mesh.bytes(mesh.levels() - 1) else {
                break;
            };
            if n > remaining {
                break;
            }
            let level = mesh
                .load(cache, index, remaining)
                .map_err(|e| e.to_string())?;
            let threshold = mesh
                .switch_radius(level.index, max_error)
                .ok_or("invalid LOD threshold")?;
            index = level.index + 1;
            if threshold >= previous {
                continue;
            }
            previous = threshold;
            remaining -= level.bytes;
            asset.scene.lods.push(GeometryLod {
                vertices: vertices(level),
                below_pixels: threshold,
            });
        }
        asset.batch.validate_scene(&asset.scene)?;
        Ok(asset)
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
    /// Virtualize a square, power-of-two mip chain cooked from linear RGBA.
    /// This adapter retains the encoded stream and extracts only requested
    /// tiles. TileDirectory remains available for disk-backed page sources.
    pub fn cooked_texture(
        self,
        data: std::sync::Arc<[u8]>,
        edge: u32,
        slots: u32,
        uploads_per_frame: u32,
    ) -> Result<Self, String> {
        use crate::game::content::Texture;
        let tex = Texture::decode(&data).map_err(|e| e.to_string())?;
        let [w, h] = tex.levels[0].0;
        if w != h
            || !w.is_power_of_two()
            || !edge.is_power_of_two()
            || edge > w
            || edge > 1024
            || w / edge > 128
        {
            return Err("unsupported virtual texture dimensions".into());
        }
        let side = w / edge;
        let root = read_tile(
            &tex,
            edge,
            Tile {
                mip: side.ilog2(),
                x: 0,
                y: 0,
            },
        )?;
        let atlas = VirtualTexture {
            edge,
            side,
            slots,
            uploads_per_frame,
            root,
        };
        Ok(self.texture(atlas, move |tile| {
            let texture = Texture::decode(&data).map_err(|e| e.to_string())?;
            read_tile(&texture, edge, tile).map(Some)
        }))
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
    pub fn particle_program(mut self, program: ParticleProgram) -> Self {
        self.program = program;
        self
    }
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
        if let Some(source) = &self.stream {
            gpu.set_geometry_stream(source.clone())?;
        }
        gpu.set_opacity(self.opacity)?;
        if index == 0 && !self.program.is_empty() {
            gpu.set_particle_program(self.program.clone())?;
        }
        if self.stream.is_some() && self.palette.len() == 1 && self.spans.is_empty() {
            gpu.set_stream_material(self.palette[0])?;
        } else if !self.palette.is_empty() {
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
        if !asset.program.is_empty() && asset.scene.particles.is_none() {
            return Err("particle program needs an emitter".into());
        }
        if asset.opacity < 1.
            && (!asset.scene.occluders.is_empty() || asset.scene.particles.is_some())
        {
            return Err("particles and occluders require an opaque asset".into());
        }
        asset.batch.validate_scene(&asset.scene)?;
        if asset.stream.is_some() && !asset.scene.lods.is_empty() {
            return Err("cannot mix resident and paged LOD chains".into());
        }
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
            .chain(asset.scene.meshes.iter().flat_map(|mesh| {
                mesh.vertices
                    .iter()
                    .chain(mesh.lods.iter().flat_map(|level| level.vertices.iter()))
            }))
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

fn read_tile(
    texture: &crate::game::content::Texture<'_>,
    edge: u32,
    tile: Tile,
) -> Result<Vec<u8>, String> {
    use crate::game::content::PixelFormat;
    let &([width, height], bytes) = texture
        .levels
        .get(tile.mip as usize)
        .ok_or("invalid virtual mip")?;
    if tile.x >= width / edge || tile.y >= height / edge {
        return Err("virtual tile out of range".into());
    }
    let srgb = |v: u8| {
        let x = f32::from(v) / 255.;
        let y = if x <= 0.0031308 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        };
        (y * 255.).round() as u8
    };
    let mut out = Vec::with_capacity((edge * edge * 4) as usize);
    for y in 0..edge {
        let offset = ((tile.y * edge + y) * width + tile.x * edge) as usize * 4;
        for p in bytes[offset..offset + edge as usize * 4].as_chunks::<4>().0 {
            let [mut r, g, mut b, a] = *p;
            if texture.format == PixelFormat::Bgra8 {
                std::mem::swap(&mut r, &mut b)
            }
            out.extend([srgb(r), srgb(g), srgb(b), a]);
        }
    }
    Ok(out)
}
#[cfg(test)]
mod page_tests {
    use super::*;
    #[test]
    fn tile_orientation_and_alpha() {
        let bytes = [0u8, 0, 255, 30, 255, 0, 0, 31, 0, 255, 0, 32, 0, 0, 0, 33];
        let image = crate::game::content::Texture {
            format: crate::game::content::PixelFormat::Bgra8,
            levels: vec![([2, 2], bytes.as_slice())],
        };
        assert_eq!(
            read_tile(&image, 1, Tile { mip: 0, x: 0, y: 0 }).unwrap(),
            [255, 0, 0, 30]
        );
        assert_eq!(
            read_tile(&image, 1, Tile { mip: 0, x: 0, y: 1 }).unwrap(),
            [0, 255, 0, 32]
        );
        assert!(read_tile(&image, 1, Tile { mip: 0, x: 1, y: 2 }).is_err());
    }
}

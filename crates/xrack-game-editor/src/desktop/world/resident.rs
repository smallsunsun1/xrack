//! Main perspective viewport bridge. Keep the ordinary model in the scene
//! until the corresponding GPU world is ready, including after a reimport.
use super::{Studio, WorldMap, invalid};
use crate::studio_ui::Marker;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Mutex,
};
use xrack::{
    engine::{GeometryPolicy, Model, PreparedMesh, RenderStyle, RenderWorld},
    renderer::gpu_world::{Frame, PointLight, Volume},
};
use xrack_assets::AssetPool;
use xrack_ecs::{Entity, World};
use xrack_game::{FixedTime, authoring::GeometryBudget, transform::GlobalTransform};
use xrack_runtime::{
    MeshAsset3D, Quaternion3D, SceneScope,
    scene3d::{MeshAsset, Point3D, Transform3D, Vector3D},
};

type Product = (tempfile::TempDir, Vec<PreparedMesh>);
struct Pending {
    _scope: SceneScope,
    pool: AssetPool<u8, Mutex<Option<Product>>>,
}
impl Pending {
    fn new(source: &MeshAsset3D, budget: GeometryBudget) -> io::Result<Self> {
        let Some(MeshAsset::Static(mesh)) = source.asset() else {
            return Err(invalid("Paging requires a static triangle mesh"));
        };
        let mesh = mesh.clone();
        let scope = SceneScope::new();
        let mut pool = AssetPool::new(1, 1);
        pool.preload(0, 1, scope.token(), move |token| {
            if !token.is_alive() {
                return Err("Canceled".into());
            }
            let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
            let policy = GeometryPolicy {
                vertex_bytes: u64::from(budget.kib) * 1024,
                ..Default::default()
            };
            let prepared = PreparedMesh::import_surfaces(
                &crate::desktop::derived::worker_cache(dir.path()),
                "studio-geometry",
                mesh,
                policy,
            )?;
            Ok(Mutex::new(Some((dir, prepared))))
        })
        .map_err(io::Error::other)?;
        Ok(Self {
            _scope: scope,
            pool,
        })
    }
    fn poll(&mut self) -> io::Result<Option<Product>> {
        if let Some((_, e)) = self.pool.poll().into_iter().next() {
            return Err(io::Error::other(e));
        }
        let Some(result) = self.pool.get(&0) else {
            return Ok(None);
        };
        let product = result
            .lock()
            .map_err(|_| invalid("Paging complete"))?
            .take();
        Ok(product)
    }
}
struct Live {
    voxel: bool,
    lights: Vec<PointLight>,
    render: RenderWorld,
    world: World,
    entities: BTreeMap<(u32, u32), Entity>,
    parts: u32,
    textured: u32,
    _storage: tempfile::TempDir,
    streamed: bool,
}
impl Live {
    fn new((dir, meshes): Product, budget: GeometryBudget, levels: u8) -> io::Result<Self> {
        let mut render = RenderWorld::default();
        let parts = meshes.len() as u32;
        let streamed = meshes.iter().any(|p| p.plan().detail_pages > 0);
        let textured = meshes.iter().filter(|p| p.has_virtual_albedo()).count() as u32;
        for (i, mesh) in meshes.into_iter().enumerate() {
            let key = i as u32 + 1;
            let mut asset = mesh.into_asset().map_err(io::Error::other)?;
            if budget.voxel {
                asset = asset.lighting(
                    Volume {
                        origin: [-10., -5., -8.],
                        spacing: 0.5,
                        size: [40, 20, 32],
                        bounces: 3,
                        reflectance: 0.76,
                    },
                    levels,
                    true,
                );
            }
            render.add_asset(key, asset).map_err(io::Error::other)?;
            if budget.voxel {
                render
                    .set_light_group(key, Some("xrack.studio.world"))
                    .map_err(io::Error::other)?;
            }
        }
        Ok(Self {
            voxel: budget.voxel,
            parts,
            textured,
            streamed,
            lights: vec![],
            render,
            world: World::new(),
            entities: Default::default(),
            _storage: dir,
        })
    }
    fn update(
        &mut self,
        points: &[Marker],
        slots: &[usize],
        time: FixedTime,
        lights: &[PointLight],
        focus: [f32; 3],
    ) -> io::Result<Vec<String>> {
        if self.lights != lights {
            for key in 1..=self.parts {
                self.render
                    .set_lighting(
                        key,
                        Frame {
                            ambient: [0.40, 0.46, 0.54],
                            indirect_gain: if self.voxel { 1.0 } else { 0.0 },
                            lights: lights.to_vec(),
                            ..Default::default()
                        },
                    )
                    .map_err(io::Error::other)?;
            }
            self.lights = lights.to_vec();
        }
        let mut keep = BTreeSet::new();
        for &i in slots {
            let p = &points[i];
            let id = p.actor_key as u32;
            let pose = Transform3D::from_trs(
                Point3D::new(p.x + p.ox, p.oy, p.z + p.oz),
                Quaternion3D::from_euler(Vector3D::new(p.pitch, p.yaw, p.roll)),
                Vector3D::new(p.scale, p.scale, p.scale),
            );
            let mut style = RenderStyle::default();
            style.binding.voxelize = true;
            if p.custom_tint {
                let [r, g, b, _] = p.tint.0.to_be_bytes();
                style.tint = [r, g, b].map(|channel| f32::from(channel) / 255.);
            }
            for key in 1..=self.parts {
                let id = (id, key);
                keep.insert(id);
                if let Some(&e) = self.entities.get(&id) {
                    if self
                        .world
                        .get::<GlobalTransform>(e)
                        .is_none_or(|t| t.current != pose)
                    {
                        self.world
                            .insert(e, GlobalTransform::stationary(pose))
                            .map_err(|_| invalid("Stale mesh instance"))?;
                    }
                    if self
                        .world
                        .get::<RenderStyle>(e)
                        .is_none_or(|s| s.tint != style.tint)
                    {
                        self.world
                            .insert(e, style)
                            .map_err(|_| invalid("Stale instance color"))?;
                    }
                } else {
                    let e = self.world.spawn((
                        GlobalTransform::stationary(pose),
                        Model {
                            prefab: key,
                            transform: Transform3D::IDENTITY,
                        },
                        style,
                    ));
                    self.entities.insert(id, e);
                }
            }
        }
        self.entities.retain(|id, e| {
            if keep.contains(id) {
                true
            } else {
                self.world.despawn(*e);
                false
            }
        });
        self.render
            .extract(&self.world, time, 1., Default::default())
            .map_err(io::Error::other)?;
        if self.voxel {
            // Center on the orbit target instead of the eye above the level.
            for (_, _, gpu) in self.render.batches() {
                gpu.focus_lighting(Some(focus)).map_err(io::Error::other)?;
            }
        }
        for (_, _, stats) in self.render.statistics() {
            if let Some(err) = stats.geometry_error.or(stats.last_error) {
                return Err(io::Error::other(err));
            }
        }
        Ok(self.render.extensions())
    }
}
enum State {
    Preparing(Pending),
    Active(Box<Live>),
    Unavailable(String),
}
struct Asset {
    mesh: MeshAsset3D,
    budget: GeometryBudget,
    state: State,
    levels: u8,
}
impl Asset {
    fn new(mesh: &MeshAsset3D, budget: GeometryBudget, levels: u8) -> Self {
        let state = match Pending::new(mesh, budget) {
            Ok(p) => State::Preparing(p),
            Err(e) => State::Unavailable(e.to_string()),
        };
        Self {
            mesh: mesh.clone(),
            budget,
            state,
            levels,
        }
    }
    fn poll(&mut self) -> io::Result<()> {
        if let State::Preparing(job) = &mut self.state
            && let Some(asset) = job.poll()?
        {
            self.state = State::Active(Box::new(Live::new(asset, self.budget, self.levels)?));
        }
        Ok(())
    }
}
#[derive(Default)]
pub(crate) struct Viewport {
    assets: BTreeMap<String, Asset>,
}
impl Viewport {
    pub(crate) fn sync(
        &mut self,
        ui: &mut Studio,
        map: &WorldMap,
        points: &mut [Marker],
        time: FixedTime,
        lamps: &[crate::studio_ui::SceneLamp],
        focus: [f64; 3],
    ) {
        use xrack_game::authoring::StreamQuality;
        let levels = match map.scene.stream_quality {
            StreamQuality::Economy => 2,
            StreamQuality::Balanced => 3,
            StreamQuality::High => 4,
        };
        let (mut parts, mut textures, mut pages, mut cascades) = (0, 0, 0u64, 0);
        let mut selected = BTreeMap::<String, Vec<usize>>::new();
        for (i, p) in points
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.gpu_asset.is_empty())
        {
            selected.entry(p.gpu_asset.clone()).or_default().push(i);
        }
        self.assets.retain(|name, _| selected.contains_key(name));
        let mut lights = vec![];
        if !selected.is_empty() {
            // The native batch approximates the viewport key light. Authored
            // lamps share ECS transforms and physical falloff radii with it.
            lights.push(PointLight {
                position: [-3., 9., 3.],
                radius: 32.,
                power: [74., 68., 57.],
            });
            for l in lamps {
                let [r, g, b, _] = l.rgb.0.to_be_bytes();
                lights.push(PointLight {
                    position: [l.x as f32, l.y as f32, l.z as f32],
                    radius: l.radius as f32,
                    power: [r, g, b].map(|v| f32::from(v) / 255. * l.power as f32),
                });
            }
        }
        let mut extensions = vec![];
        let mut busy = false;
        let mut count = 0;
        let mut streaming = 0;
        let (mut draws, mut uploads, mut voxels) = (0u64, 0u64, 0u64);
        let mut error = String::new();
        for (name, slots) in selected {
            let Some(&budget) = map.scene.gpu_models.get(&name) else {
                continue;
            };
            let mesh = &points[slots[0]].model;
            let asset = self
                .assets
                .entry(name.clone())
                .or_insert_with(|| Asset::new(mesh, budget, levels));
            if asset.budget != budget
                || asset.mesh != *mesh
                || (budget.voxel && asset.levels != levels)
            {
                *asset = Asset::new(mesh, budget, levels);
            }
            if let Err(e) = asset.poll() {
                asset.state = State::Unavailable(e.to_string());
            }
            match &mut asset.state {
                State::Preparing(_) => {
                    busy = true;
                }
                State::Unavailable(reason) => {
                    error = format!("{name} · Rolled back · {reason}");
                }
                State::Active(live) => {
                    match live.update(points, &slots, time, &lights, focus.map(|v| v as f32)) {
                        Ok(names) if !names.is_empty() => {
                            parts += live.parts;
                            textures += live.textured;
                            if budget.voxel {
                                cascades = levels;
                            }
                            for (_, _, s) in live.render.statistics() {
                                pages = pages.saturating_add(s.uploads);
                                draws = draws.saturating_add(s.draws);
                                uploads = uploads.saturating_add(s.geometry_page_uploads);
                                voxels = voxels.saturating_add(s.voxel_updates);
                                busy |= s.geometry_loading;
                            }
                            extensions.extend(names);
                            count += slots.len() as i64;
                            if live.streamed {
                                streaming += slots.len() as i64;
                            }
                            for i in slots {
                                points[i].gpu_active = true;
                            }
                        }
                        Err(e) => {
                            error = format!("{name} · Rolled back · {e}");
                            asset.state = State::Unavailable(e.to_string());
                        }
                        _ => {}
                    }
                }
            }
        }
        if ui.get_world_extensions() != extensions {
            ui.set_world_extensions(extensions);
        }
        ui.set_gpu_surfaces(parts.into());
        ui.set_gpu_textures(textures.into());
        ui.set_texture_uploads(pages as i64);
        ui.set_light_cascades(cascades.into());
        ui.set_mesh_draws(draws as i64);
        ui.set_mesh_uploads(uploads as i64);
        ui.set_voxel_updates(voxels as i64);
        ui.set_mesh_pending(busy);
        ui.set_mesh_instances(count);
        ui.set_paged_instances(streaming);
        ui.set_mesh_status(error);
    }
}

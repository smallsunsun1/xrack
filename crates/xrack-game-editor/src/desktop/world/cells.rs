//! The immutable cell cache is owned by a single play session. Nothing in
//! the cache owns ECS handles; a scene restart must mint new handles.
use super::super::{Studio, WorldMap, invalid, play};
use crate::scenery::terrain_pixels;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::Arc,
};
use xrack_assets::{TerrainCell, TerrainStream};
use xrack_ecs::{Entity, Registry, World};
use xrack_game::{
    map::Placement,
    partition::{
        Cell, CellPlan, PersistentId,
        scenery::{Actor, Index, TEXELS, cache_for},
    },
    terrain::Terrain,
    transform::LocalTransform,
};
use xrack_runtime::MeshAsset3D;

pub(crate) fn eligible(map: &WorldMap, p: &Placement) -> bool {
    !map.scene
        .cinematic
        .as_ref()
        .is_some_and(|film| film.actors.contains_key(&p.id))
        && !matches!(p.kind.as_str(), "spawn" | "goal")
        && map.scene.components(p.id).is_none_or(|fields| {
            fields
                .keys()
                .all(|key| matches!(key.as_str(), "Visual" | "Appearance"))
        })
        && play::appearance(map, p.id).spin == 0
}

struct Chunk {
    actors: Vec<Actor>,
    detail: Option<MeshAsset3D>,
}
struct Group {
    entities: Vec<Entity>,
    rows: WorldMap,
    detail: Option<MeshAsset3D>,
}
impl Group {
    fn attach(
        source: &WorldMap,
        world: &mut World,
        registry: &Registry,
        cell: Cell,
        chunk: &Chunk,
    ) -> io::Result<Self> {
        let mut rows = WorldMap::new(source.tiles, source.tile_size)?;
        for item in &chunk.actors {
            rows.objects.push(item.point.clone());
            rows.set_components(item.point.id, item.components.clone())?;
            if !eligible(&rows, &item.point) {
                return Err(invalid("Cell contains persistent objects"));
            }
        }
        let mut entities = Vec::with_capacity(rows.objects.len());
        for p in &rows.objects {
            let [x, y, z] = play::position(source, p);
            let handle = world.spawn((
                p.clone(),
                LocalTransform::at(x, y, z),
                xrack::engine::Authored {
                    key: PersistentId::authored(1, p.id),
                    cell,
                },
            ));
            entities.push(handle);
        }
        if let Err(e) = registry.apply_batch(
            world,
            entities
                .iter()
                .copied()
                .zip(chunk.actors.iter().map(|a| &a.components)),
        ) {
            for id in entities {
                world.despawn(id);
            }
            return Err(io::Error::other(e));
        }
        Ok(Self {
            rows,
            entities,
            detail: chunk.detail.clone(),
        })
    }
}
struct Stream {
    directory: Arc<Index>,
    terrain: Option<Arc<Terrain>>,
    cache: TerrainStream<Result<Chunk, String>>,
    distant: BTreeMap<Cell, MeshAsset3D>,
    hulls: BTreeMap<Cell, Vec<crate::studio_ui::DistantBatch>>,
    middle: BTreeMap<Cell, MeshAsset3D>,
    groups: BTreeMap<Cell, Group>,
    center: Option<Cell>,
    pending: usize,
}
#[derive(Default)]
pub(crate) struct Resident(Option<Stream>);

fn distance(a: Cell, b: Cell) -> u64 {
    a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1]))
}

// Group by the complete source mesh, never by just its first material.
// Large assets need an authored LOD to qualify for the distant pass.
fn distant_model(asset: &MeshAsset3D) -> Option<MeshAsset3D> {
    use xrack_runtime::scene3d::MeshAsset;
    let mesh = match asset.asset()? {
        MeshAsset::Static(mesh) => mesh,
        MeshAsset::Lods(lods) => match lods.levels().first()?.meshes.as_ref() {
            [mesh] => mesh,
            _ => return None,
        },
        _ => return None,
    };
    if mesh.vertices().len() > 2048 * 3 {
        return None;
    }
    Some(MeshAsset3D::new(MeshAsset::Static(mesh.clone())))
}
fn proxies(
    scene: &WorldMap,
    stream: &Stream,
    assets: &BTreeMap<String, MeshAsset3D>,
) -> io::Result<Vec<crate::studio_ui::DistantBatch>> {
    use xrack_game::{foliage::Ground, partition::scenery::Hint};
    use xrack_runtime::{InstanceTable3D, scene3d::MAX_MESH_INSTANCES};
    let ground = Ground {
        extent: scene
            .extent()
            .ok_or_else(|| invalid("Invalid dimensions"))?,
        terrain: scene.scene.terrain.as_ref(),
    };
    let (w, h, unit) = super::dimensions(scene);
    let mut batches = BTreeMap::<u8, Vec<[[f32; 4]; 5]>>::new();
    let mut result = Vec::new();
    let mut models = BTreeMap::<String, (MeshAsset3D, Vec<[[f32; 4]; 5]>)>::new();
    let radius = u64::from(scene.scene.stream_quality.radius());
    for page in stream.directory.pages() {
        if stream.groups.contains_key(&page.cell) {
            continue;
        }
        // Limit aggregation to a small spatial bucket within one page.
        // Crossing a page boundary replaces the entire proxy set atomically.
        let merge = stream
            .center
            .is_some_and(|c| distance(c, page.cell) > radius + 1);
        let mut represented = BTreeSet::new();
        for &Hint(id, at, _, scale) in &page.actors {
            let Some(binding) = page.models.get(&id) else {
                continue;
            };
            let Some(source) = assets.get(&binding.key) else {
                continue;
            };
            let bounds = source.bounds();
            if !bounds.valid() {
                continue;
            }
            use std::collections::btree_map::Entry;
            let (_, rows) = match models.entry(binding.key.clone()) {
                Entry::Occupied(slot) => slot.into_mut(),
                Entry::Vacant(slot) => {
                    let Some(mesh) = distant_model(source) else {
                        continue;
                    };
                    slot.insert((mesh, Vec::new()))
                }
            };
            use xrack_runtime::{Quaternion3D, Vector3D};
            let size = bounds.size();
            let k = 1.5 * f64::from(scale) * 0.01 / size.x.max(size.y).max(size.z).max(0.001);
            let [pitch, yaw, roll] = binding.euler.map(f64::from);
            let rotation = Quaternion3D::from_euler(Vector3D::new(pitch, yaw, roll));
            let offset = rotation.rotate(Vector3D::new(
                -bounds.center().x * k,
                0.,
                -bounds.center().z * k,
            ));
            let px = (f64::from(at[0]) - w * 0.5) / unit + offset.x;
            let pz = (f64::from(at[1]) - h * 0.5) / unit + offset.z;
            let py = ground.height(at) + offset.y - bounds.min().y * k;
            let x = rotation.rotate(Vector3D::new(k, 0., 0.));
            let y = rotation.rotate(Vector3D::new(0., k, 0.));
            let z = rotation.rotate(Vector3D::new(0., 0., k));
            let [r, g, b] = binding.tint.map(|v| f32::from(v) / 255.);
            rows.push([
                [x.x, y.x, z.x, px].map(|v| v as f32),
                [x.y, y.y, z.y, py].map(|v| v as f32),
                [x.z, y.z, z.z, pz].map(|v| v as f32),
                [r, g, b, 1.],
                [0.; 4],
            ]);
            represented.insert(id);
        }
        if merge && let Some(batches) = stream.hulls.get(&page.cell) {
            for (hull, batch) in page.hulls.iter().zip(batches) {
                if !hull.members().iter().any(|id| represented.contains(id)) {
                    result.push(batch.clone());
                    represented.extend(hull.members().iter().copied());
                }
            }
        }
        let bucket = if radius == 1 { 64 } else { 32 };
        let mut clusters = BTreeMap::<(u8, u32, u32), ([f32; 3], [f32; 3])>::new();
        for &Hint(id, at, kind, scale) in &page.actors {
            if represented.contains(&id) {
                continue;
            }
            let k = f32::from(scale) * 0.01;
            let x = ((f64::from(at[0]) - w * 0.5) / unit) as f32;
            let z = ((f64::from(at[1]) - h * 0.5) / unit) as f32;
            let y = ground.height(at) as f32;
            let (sx, sy, sz, cy) = match kind {
                1 => (1.4, 1.9, 1.4, 1.45),
                2 => (2.65, 1.62, 2., 0.82),
                _ => (0.54, 1.22, 0.54, 0.61),
            };
            if merge && page.hulls.is_empty() {
                let (lo, hi) = clusters
                    .entry((kind, at[0] / bucket, at[1] / bucket))
                    .or_insert(([f32::MAX; 3], [f32::MIN; 3]));
                let center = [x, y + cy * k, z];
                for (axis, length) in [sx, sy, sz].into_iter().enumerate() {
                    let half = 0.5 * length * k;
                    lo[axis] = lo[axis].min(center[axis] - half);
                    hi[axis] = hi[axis].max(center[axis] + half);
                }
                continue;
            }
            batches.entry(kind).or_default().push([
                [sx * k, 0., 0., x],
                [0., sy * k, 0., y + cy * k],
                [0., 0., sz * k, z],
                [1.; 4],
                [0.; 4],
            ]);
        }
        for ((kind, _, _), (lo, hi)) in clusters {
            let mut rows = [[0.; 4]; 5];
            for i in 0..3 {
                rows[i][i] = hi[i] - lo[i];
                rows[i][3] = (hi[i] + lo[i]) * 0.5;
            }
            rows[3] = [1.; 4];
            batches.entry(kind).or_default().push(rows);
        }
    }
    for (_, (model, rows)) in models {
        for group in rows.chunks(MAX_MESH_INSTANCES) {
            let table = InstanceTable3D::from_rows(group.iter().copied())
                .ok_or_else(|| invalid("Invalid distant model transform"))?;
            result.push(crate::studio_ui::DistantBatch {
                kind: 3,
                table,
                model: model.clone(),
                cooked: true,
            });
        }
    }
    for (kind, rows) in batches {
        for group in rows.chunks(MAX_MESH_INSTANCES) {
            let table = InstanceTable3D::from_rows(group.iter().copied())
                .ok_or_else(|| invalid("Invalid proxy position"))?;
            result.push(crate::studio_ui::DistantBatch {
                kind: kind.into(),
                model: Default::default(),
                cooked: false,
                table,
            });
        }
    }
    Ok(result)
}
pub(crate) struct ScenerySource<'a> {
    pub scene: &'a WorldMap,
    pub registry: &'a Registry,
    pub assets: &'a BTreeMap<String, MeshAsset3D>,
    pub path: &'a Path,
}

impl Resident {
    pub fn items(&self) -> impl Iterator<Item = (&WorldMap, &Placement, Entity)> {
        self.0.iter().flat_map(|s| s.groups.values()).flat_map(|g| {
            g.rows
                .objects
                .iter()
                .zip(&g.entities)
                .map(|(p, &id)| (&g.rows, p, id))
        })
    }
    pub fn update(
        &mut self,
        ui: &mut Studio,
        level: ScenerySource<'_>,
        runtime: &mut xrack::engine::GameRuntime<xrack_game::physics::PhysicsBridge>,
        source: Cell,
    ) -> io::Result<()> {
        let ScenerySource {
            scene,
            registry,
            assets,
            path,
        } = level;
        let Some(dir) = &scene.scene.scenery else {
            return Ok(());
        };
        if self.0.is_none() {
            let terrain = scene.scene.terrain.clone().map(Arc::new);
            let mut distant = BTreeMap::new();
            if let Some(t) = &terrain {
                for page in dir.pages() {
                    if let Some(patch) = page.patch {
                        let [x, z, u, v] = patch;
                        let mesh = t.lod_patch(
                            patch,
                            scene.scene.stream_quality.far_stride(),
                            terrain_pixels(t, patch, [(u - x) * 2, (v - z) * 2]),
                        )?;
                        distant.insert(page.cell, mesh);
                    }
                }
            }
            let identity = xrack_runtime::InstanceTable3D::from_rows(std::iter::once([
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [1.; 4],
                [0.; 4],
            ]))
            .ok_or_else(|| invalid("Invalid proxy matrix"))?;
            let mut hulls = BTreeMap::new();
            for page in dir.pages().iter().filter(|p| !p.hulls.is_empty()) {
                let mut meshes = vec![];
                for h in &page.hulls {
                    meshes.push(crate::studio_ui::DistantBatch {
                        kind: h.kind.into(),
                        model: h.mesh()?,
                        table: identity.clone(),
                        cooked: true,
                    });
                }
                hulls.insert(page.cell, meshes);
            }
            self.0 = Some(Stream {
                hulls,
                directory: Arc::new(dir.clone()),
                terrain,
                distant,
                middle: Default::default(),
                cache: TerrainStream::with_workers(scene.scene.detail_budget.kib() * 1024, 3),
                groups: Default::default(),
                center: None,
                pending: 0,
            });
        }
        let Some(stream) = &mut self.0 else {
            return Ok(());
        };
        if stream.center == Some(source) && stream.pending == 0 {
            return Ok(());
        }
        let plan = CellPlan::build(
            &[super::source_for(scene, source)],
            stream.groups.keys().copied(),
        )?;
        let mut candidates = plan
            .cells()
            .iter()
            .filter_map(|cell| stream.directory.page(*cell))
            .collect::<Vec<_>>();
        candidates.sort_by_key(|p| {
            (
                distance(p.cell, source),
                !stream.groups.contains_key(&p.cell),
                p.cell,
            )
        });
        let mut available = scene.scene.detail_budget.kib() * 1024;
        let mut wanted = vec![];
        let mut deferred = 0;
        for page in candidates {
            let estimate = page.detail_bytes();
            if estimate > available {
                deferred += 1;
                continue;
            }
            available -= estimate;
            wanted.push(TerrainCell {
                x: page.cell[0],
                z: page.cell[1],
                lod: 0,
            });
        }
        ui.set_deferred_cells(deferred);
        let index = stream.directory.clone();
        let heights = stream.terrain.clone();
        let cache = cache_for(path);
        let extent = scene.extent().ok_or_else(|| invalid("Invalid map"))?;
        let changed = stream
            .cache
            .update_async(
                &wanted,
                3,
                |key| {
                    stream
                        .directory
                        .page([key.x, key.z])
                        .map_or(0, |p| p.detail_bytes())
                },
                move |key, token| {
                    let read = || -> io::Result<Chunk> {
                        let page = index
                            .page([key.x, key.z])
                            .ok_or_else(|| invalid("Cell not found"))?;
                        let data = page.load(&cache, extent)?;
                        if !token.is_alive() {
                            return Err(io::ErrorKind::Interrupted.into());
                        }
                        let detail = match (heights.as_ref(), page.patch) {
                            (Some(t), Some(rect @ [x, z, u, v])) => Some(t.textured_patch(
                                rect,
                                [((u - x) * TEXELS) as u32, ((v - z) * TEXELS) as u32],
                                data.rgba,
                            )?),
                            _ => None,
                        };
                        Ok(Chunk {
                            actors: data.actors,
                            detail,
                        })
                    };
                    Ok(read().map_err(|e| e.to_string()))
                },
            )
            .map_err(io::Error::other)?;
        stream.pending = wanted.len().saturating_sub(stream.cache.cells().count());
        let usage = stream.cache.usage();
        ui.set_resident_kib((usage.resident_bytes + usage.loading_bytes).div_ceil(1024) as i64);
        ui.set_scenery_pending(stream.pending as i64);
        if !changed && stream.center == Some(source) {
            return Ok(());
        }
        stream.center = Some(source);
        let live = stream
            .cache
            .cells()
            .map(|(key, _)| [key.x, key.z])
            .collect::<BTreeSet<_>>();
        let world = &mut runtime.app.world;
        stream.groups.retain(|key, group| {
            if live.contains(key) {
                return true;
            }
            for &id in &group.entities {
                world.despawn(id);
            }
            false
        });
        ui.set_scenery_error(String::new());
        for (key, chunk) in stream.cache.cells() {
            let cell = [key.x, key.z];
            if stream.groups.contains_key(&cell) {
                continue;
            }
            let result = match chunk {
                Ok(c) => Group::attach(scene, world, registry, cell, c).map_err(|e| e.to_string()),
                Err(e) => Err(e.clone()),
            };
            match result {
                Ok(group) => {
                    stream.groups.insert(cell, group);
                }
                Err(e) => {
                    ui.set_scenery_error(format!("Cells {},{} Cannot load · {e}", key.x, key.z))
                }
            }
        }
        runtime.app.propagate();
        let radius = u64::from(scene.scene.stream_quality.radius()) + 1;
        stream.middle.retain(|&cell, _| {
            distance(source, cell) <= radius
                && !stream.groups.get(&cell).is_some_and(|g| g.detail.is_some())
        });
        if let Some(t) = stream.terrain.as_ref() {
            for page in stream.directory.pages() {
                let Some(patch @ [x, z, u, v]) = page.patch else {
                    continue;
                };
                if distance(page.cell, source) > radius
                    || stream
                        .groups
                        .get(&page.cell)
                        .is_some_and(|g| g.detail.is_some())
                {
                    continue;
                }
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    stream.middle.entry(page.cell)
                {
                    slot.insert(t.lod_patch(
                        patch,
                        2,
                        terrain_pixels(t, patch, [(u - x) * 2, (v - z) * 2]),
                    )?);
                }
            }
        }
        ui.set_middle_tiles(stream.middle.len() as i64);
        let mut count = 0;
        ui.set_terrain_tiles(
            stream
                .distant
                .iter()
                .map(|(key, low)| {
                    let detail = stream.groups.get(key).and_then(|g| g.detail.as_ref());
                    if detail.is_some() {
                        count += 1;
                    }
                    crate::studio_ui::GroundTile {
                        model: detail
                            .or_else(|| stream.middle.get(key))
                            .unwrap_or(low)
                            .clone(),
                    }
                })
                .collect(),
        );
        ui.set_high_tiles(count);
        let far = proxies(scene, stream, assets)?;
        ui.set_material_proxies(
            far.iter()
                .filter(|p| p.kind == 3)
                .map(|p| p.table.count())
                .sum(),
        );
        let originals = stream
            .directory
            .pages()
            .iter()
            .filter(|p| !stream.groups.contains_key(&p.cell))
            .map(|p| p.actors.len() as i64)
            .sum::<i64>();
        ui.set_hlod_saved(originals - far.iter().map(|b| b.table.count()).sum::<i64>());
        ui.set_distant_count(far.iter().map(|b| b.table.count()).sum());
        ui.set_cooked_proxies(far.iter().filter(|b| b.cooked).count() as i64);
        ui.set_distant_batches(far);
        ui.set_static_ids(self.items().map(|(_, p, _)| p.id.into()).collect());
        Ok(())
    }
}

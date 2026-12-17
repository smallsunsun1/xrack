//! The immutable cell cache is owned by a single play session. Nothing in
//! the cache owns ECS handles; a scene restart must mint new handles.
use super::super::{Studio, WorldMap, invalid, play, terrain_pixels};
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
        Cell, CellPlan, PersistentId, StreamingSource,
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
                return Err(invalid("分区包含需要常驻的对象"));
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
    groups: BTreeMap<Cell, Group>,
    center: Option<Cell>,
    pending: usize,
}
#[derive(Default)]
pub(crate) struct Resident(Option<Stream>);

fn proxies(scene: &WorldMap, stream: &Stream) -> io::Result<Vec<studio_ui::DistantBatch>> {
    use xrack_game::{foliage::Ground, partition::scenery::Hint};
    use xrack_runtime::{InstanceTable3D, scene3d::MAX_MESH_INSTANCES};
    let ground = Ground {
        extent: scene.extent().ok_or_else(|| invalid("地图尺寸无效"))?,
        terrain: scene.scene.terrain.as_ref(),
    };
    let (w, h, unit) = super::dimensions(scene);
    let mut batches = BTreeMap::<u8, Vec<[[f32; 4]; 5]>>::new();
    for page in stream.directory.pages() {
        if stream.groups.contains_key(&page.cell) {
            continue;
        }
        for &Hint(_, at, kind, scale) in &page.actors {
            let k = f32::from(scale) * 0.01;
            let x = ((f64::from(at[0]) - w * 0.5) / unit) as f32;
            let z = ((f64::from(at[1]) - h * 0.5) / unit) as f32;
            let y = ground.height(at) as f32;
            let (sx, sy, sz, cy) = match kind {
                1 => (1.4, 1.9, 1.4, 1.45),
                2 => (2.65, 1.62, 2., 0.82),
                _ => (0.54, 1.22, 0.54, 0.61),
            };
            batches.entry(kind).or_default().push([
                [sx * k, 0., 0., x],
                [0., sy * k, 0., y + cy * k],
                [0., 0., sz * k, z],
                [1.; 4],
                [0.; 4],
            ]);
        }
    }
    let mut result = Vec::new();
    for (kind, rows) in batches {
        for group in rows.chunks(MAX_MESH_INSTANCES) {
            let table = InstanceTable3D::from_rows(group.iter().copied())
                .ok_or_else(|| invalid("无效的远景位置"))?;
            result.push(studio_ui::DistantBatch {
                kind: kind.into(),
                table,
            });
        }
    }
    Ok(result)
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
        scene: &WorldMap,
        runtime: &mut xrack::engine::GameRuntime<xrack_game::physics::PhysicsBridge>,
        registry: &Registry,
        source: Cell,
        path: &Path,
    ) -> io::Result<()> {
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
                        let mesh = t.distant_patch(
                            patch,
                            terrain_pixels(t, patch, [(u - x) * 2, (v - z) * 2]),
                        )?;
                        distant.insert(page.cell, mesh);
                    }
                }
            }
            self.0 = Some(Stream {
                directory: Arc::new(dir.clone()),
                terrain,
                distant,
                cache: TerrainStream::with_workers(48 << 20, 3),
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
            &[StreamingSource {
                center: source,
                full: 1,
                reduced: 2,
                background: 2,
                retain: 3,
            }],
            stream.groups.keys().copied(),
        )?;
        let wanted = plan
            .cells()
            .iter()
            .filter(|&&cell| stream.directory.page(cell).is_some())
            .map(|&[x, z]| TerrainCell { x, z, lod: 0 })
            .collect::<Vec<_>>();
        let index = stream.directory.clone();
        let heights = stream.terrain.clone();
        let cache = cache_for(path);
        let extent = scene.extent().ok_or_else(|| invalid("无效地图"))?;
        let changed = stream
            .cache
            .update_async(
                &wanted,
                3,
                |key| {
                    stream
                        .directory
                        .page([key.x, key.z])
                        .map_or(0, |p| p.bytes())
                },
                move |key, token| {
                    let read = || -> io::Result<Chunk> {
                        let page = index
                            .page([key.x, key.z])
                            .ok_or_else(|| invalid("分区不存在"))?;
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
                Err(e) => ui.set_scenery_error(format!("分区 {},{} 无法载入 · {e}", key.x, key.z)),
            }
        }
        runtime.app.propagate();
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
                    studio_ui::GroundTile {
                        model: detail.unwrap_or(low).clone(),
                    }
                })
                .collect(),
        );
        ui.set_high_tiles(count);
        let far = proxies(scene, stream)?;
        ui.set_distant_count(far.iter().map(|b| b.table.count()).sum());
        ui.set_distant_batches(far);
        ui.set_static_ids(self.items().map(|(_, p, _)| p.id.into()).collect());
        Ok(())
    }
}

//! One native game-world identity from a persisted placement to a live
//! entity and its GPU slot. Cell jobs never create owner-thread resources.
use super::*;
use crate::{
    ecs::{Component, Entity, Registry},
    game::{
        content::{Object, Snapshot},
        partition::{Cell, PersistentId, WorldPartition},
        physics::{Body, BodyMode, Shape},
    },
    runtime::{
        Quaternion3D, SceneToken,
        scene3d::{Point3D, Transform3D, Vector3D},
    },
};
use std::{io, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authored {
    pub key: PersistentId,
    pub cell: Cell,
}
impl Component for Authored {}

#[derive(Clone)]
pub struct CompiledWorld {
    snapshot: Arc<Snapshot>,
    lookup: Arc<BTreeMap<PersistentId, (Cell, usize)>>,
}
impl CompiledWorld {
    pub fn new(snapshot: Snapshot) -> Self {
        let lookup = snapshot
            .cells()
            .iter()
            .flat_map(|e| {
                e.objects
                    .iter()
                    .enumerate()
                    .map(move |(i, &id)| (id, (e.cell, i)))
            })
            .collect();
        Self {
            snapshot: Arc::new(snapshot),
            lookup: Arc::new(lookup),
        }
    }
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    pub fn regions(&self, registry: Registry, bytes: usize, workers: usize) -> Regions<Self> {
        let partition = WorldPartition::new(self.snapshot.revision().unwrap_or("empty"));
        let mut regions = Regions::new(partition, registry, self.clone(), bytes, workers);
        regions.set_load_group_size(32);
        regions
    }
    /// Install tagged rigid geometry and ignore document, audio and texture
    /// blobs sharing the package. All new keys roll back on a failed load.
    pub fn register_geometry(
        &self,
        render: &mut RenderWorld,
        budget_per_mesh: u64,
        max_error: f64,
    ) -> Result<(), String> {
        self.register_filtered(
            render,
            |key| self.snapshot.is_geometry(key),
            |_, bytes| {
                let geometry = crate::game::content::geometry::Geometry::decode(bytes)
                    .map_err(|e| e.to_string())?;
                RenderAsset::geometry(self.snapshot.cache(), &geometry, budget_per_mesh, max_error)
            },
        )
    }
    /// Select a residency path per tagged asset. Preserve all previously
    /// registered keys if any source, budget or registration is invalid.
    pub fn register_adaptive_geometry(
        &self,
        render: &mut RenderWorld,
        policy: GeometryPolicy,
    ) -> Result<BTreeMap<u32, GeometryPlan>, String> {
        let mut choices = BTreeMap::new();
        self.register_filtered(
            render,
            |key| self.snapshot.is_geometry(key),
            |key, bytes| {
                let mesh = crate::game::content::geometry::Geometry::decode(bytes)
                    .map_err(|e| e.to_string())?;
                let prepared = PreparedMesh::load(self.snapshot.cache(), &mesh, policy)?;
                choices.insert(key, prepared.plan());
                prepared.into_asset()
            },
        )?;
        Ok(choices)
    }
    /// Opt-in GPU demand paging. The original eager registration remains
    /// available for small or fully resident meshes.
    pub fn register_paged_geometry(
        &self,
        render: &mut RenderWorld,
        budget: GeometryBudget,
        max_error: f64,
        capacity: u32,
    ) -> Result<(), String> {
        self.register_filtered(
            render,
            |key| self.snapshot.is_geometry(key),
            |_, bytes| {
                let mesh = crate::game::content::geometry::Geometry::decode(bytes)
                    .map_err(|e| e.to_string())?;
                Ok(
                    RenderAsset::paged_geometry(self.snapshot.cache(), &[mesh], budget, max_error)?
                        .capacity(capacity),
                )
            },
        )
    }
    /// Each generated mesh carries its own baked albedo atlas. Register
    /// all keys atomically, leaving GPU allocation lazy until first use.
    pub fn register_hlod(
        &self,
        render: &mut RenderWorld,
        hlod: &crate::game::content::hlod::Hlod,
        pages: Option<GeometryBudget>,
        error_pixels: f64,
    ) -> Result<(), String> {
        self.install_proxies(render, hlod, |_, mesh| {
            if let Some(budget) = pages {
                RenderAsset::paged_geometry(self.snapshot.cache(), &[mesh], budget, error_pixels)
            } else {
                RenderAsset::geometry(self.snapshot.cache(), &mesh, u64::MAX, error_pixels)
            }
        })
    }
    pub fn register_clustered_hlod(
        &self,
        render: &mut RenderWorld,
        hlod: &crate::game::content::hlod::Hlod,
        budget: GeometryBudget,
        error_pixels: f64,
    ) -> Result<(), String> {
        self.install_proxies(render, hlod, |_, mesh| {
            RenderAsset::clustered_geometry(self.snapshot.cache(), &mesh, budget, error_pixels)
        })
    }
    pub fn register_adaptive_hlod(
        &self,
        render: &mut RenderWorld,
        hlod: &crate::game::content::hlod::Hlod,
        policy: GeometryPolicy,
    ) -> Result<BTreeMap<u32, GeometryPlan>, String> {
        let mut choices = BTreeMap::new();
        self.install_proxies(render, hlod, |key, mesh| {
            // Merged HLOD proxies are always mounted one per batch.
            let prepared = PreparedMesh::load(
                self.snapshot.cache(),
                &mesh,
                GeometryPolicy {
                    capacity: 1,
                    ..policy
                },
            )?;
            choices.insert(key, prepared.plan());
            prepared.into_asset()
        })?;
        Ok(choices)
    }
    /// Allocate one aggregate vertex budget for a working set of HLOD keys.
    /// Pass hlod.merged().keys().copied() to include every tier. Coalesce
    /// repeated observations before reserving any fallback or installing rows.
    pub fn register_budgeted_hlod(
        &self,
        render: &mut RenderWorld,
        hlod: &crate::game::content::hlod::Hlod,
        keys: impl IntoIterator<Item = u32>,
        policy: GeometryPolicy,
    ) -> Result<BTreeMap<u32, GeometryPlan>, String> {
        if !hlod.matches(&self.snapshot) {
            return Err("foreign HLOD catalog".into());
        }
        let cache = self.snapshot.cache();
        let keys = keys.into_iter().collect::<std::collections::BTreeSet<_>>();
        let metadata = keys
            .iter()
            .map(|&key| {
                let proxy = hlod.merged().get(&key).ok_or("missing HLOD proxy")?;
                let raw = cache.read(&proxy.geometry).map_err(|e| e.to_string())?;
                let mesh = crate::game::content::geometry::Geometry::decode(&raw)
                    .map_err(|e| e.to_string())?;
                Ok((key, mesh))
            })
            .collect::<Result<BTreeMap<_, _>, String>>()?;
        let shares = policy.distribute(metadata.values())?;
        let mut budgets = metadata
            .into_iter()
            .zip(shares)
            .map(|((key, mesh), share)| (key, (mesh, share)))
            .collect::<BTreeMap<_, _>>();
        let mut plans = BTreeMap::new();
        self.install_proxy_assets(render, hlod, keys, |key, _| {
            let (mesh, policy) = budgets.remove(&key).ok_or("unknown HLOD proxy")?;
            let prepared = PreparedMesh::load(
                cache,
                &mesh,
                GeometryPolicy {
                    capacity: 1,
                    ..policy
                },
            )?;
            plans.insert(key, prepared.plan());
            prepared.into_asset()
        })?;
        Ok(plans)
    }

    fn install_proxies(
        &self,
        render: &mut RenderWorld,
        hlod: &crate::game::content::hlod::Hlod,
        mut decode: impl FnMut(
            u32,
            crate::game::content::geometry::Geometry,
        ) -> Result<RenderAsset, String>,
    ) -> Result<(), String> {
        if !hlod.matches(&self.snapshot) {
            return Err("foreign HLOD catalog".into());
        }
        let cache = self.snapshot.cache();
        self.install_proxy_assets(render, hlod, hlod.merged().keys().copied(), |key, blob| {
            let raw = cache.read(blob).map_err(|e| e.to_string())?;
            let geometry = crate::game::content::geometry::Geometry::decode(&raw)
                .map_err(|e| e.to_string())?;
            decode(key, geometry)
        })
    }
    fn install_proxy_assets(
        &self,
        render: &mut RenderWorld,
        hlod: &crate::game::content::hlod::Hlod,
        keys: impl IntoIterator<Item = u32>,
        mut decode: impl FnMut(u32, &crate::game::content::Blob) -> Result<RenderAsset, String>,
    ) -> Result<(), String> {
        let mut installed = vec![];
        let cache = self.snapshot.cache();
        for key in keys {
            let result = (|| -> Result<(), String> {
                let proxy = hlod.merged().get(&key).ok_or("missing HLOD proxy")?;
                let mesh = decode(key, &proxy.geometry)?;
                let data = cache.read(&proxy.atlas).map_err(|e| e.to_string())?;
                let texture =
                    crate::game::content::Texture::decode(&data).map_err(|e| e.to_string())?;
                let edge = texture.levels[0].0[0];
                let mesh = mesh.capacity(1).cooked_texture(data.into(), edge, 2, 1)?;
                render.add_asset(key, mesh)
            })();
            if let Err(e) = result {
                for k in installed {
                    render.unregister(k)?;
                }
                return Err(e);
            }
            installed.push(key);
        }
        Ok(())
    }
    /// Load region-independent render assets once, before joining the world.
    /// Roll back this call's registrations if any binding is rejected.
    pub fn register(
        &self,
        render: &mut RenderWorld,
        decode: impl FnMut(u32, &[u8]) -> Result<RenderAsset, String>,
    ) -> Result<(), String> {
        self.register_filtered(render, |_| true, decode)
    }
    fn register_filtered(
        &self,
        render: &mut RenderWorld,
        filter: impl Fn(u32) -> bool,
        mut decode: impl FnMut(u32, &[u8]) -> Result<RenderAsset, String>,
    ) -> Result<(), String> {
        let mut keys = vec![];
        for (key, blob) in self.snapshot.assets().filter(|(k, _)| filter(*k)) {
            let result = self
                .snapshot
                .cache()
                .read(blob)
                .map_err(|e| e.to_string())
                .and_then(|b| decode(key, &b))
                .and_then(|asset| render.add_asset(key, asset));
            if let Err(error) = result {
                for id in keys {
                    render.unregister(id)?;
                }
                return Err(error);
            }
            keys.push(key);
        }
        Ok(())
    }
}
impl RegionSource for CompiledWorld {
    type Payload = Vec<Object>;
    fn bytes(&self, cell: Cell) -> usize {
        self.snapshot.entry(cell).map_or(1, |entry| {
            let mounted = std::mem::size_of::<CellObject>()
                + std::mem::size_of::<Object>()
                + std::mem::size_of::<Entity>();
            entry
                .objects
                .len()
                .saturating_mul(mounted)
                .saturating_add(entry.payload.bytes as usize)
        })
    }
    fn object_key(&self, cell: Cell, index: usize) -> Option<PersistentId> {
        self.snapshot.entry(cell)?.objects.get(index).copied()
    }
    fn load(&self, cell: Cell, token: SceneToken) -> Result<Vec<Object>, String> {
        if !token.is_alive() {
            return Err("retired world".into());
        }
        let data = self.snapshot.read(cell).map_err(|e| e.to_string())?;
        if !token.is_alive() {
            return Err("retired world".into());
        }
        Ok(data)
    }
    fn mount(
        &self,
        cell: Cell,
        rows: &Vec<Object>,
        token: SceneToken,
    ) -> Result<CellContent, String> {
        if !token.is_alive()
            || self.snapshot.entry(cell).map_or(0, |e| e.objects.len()) != rows.len()
        {
            return Err("retired or incomplete cell".into());
        }
        let mut content = CellContent::default();
        let unit = Vector3D::new(1., 1., 1.);
        for (i, row) in rows.iter().enumerate() {
            if self.object_key(cell, i) != Some(row.id) {
                return Err("foreign cell payload".into());
            }
            let [x, y, z] = row.position;
            let s = row.scale;
            let pose = Transform3D::from_trs(
                Point3D::new(x, y, z),
                Quaternion3D::from_axis_angle(Vector3D::new(0., 1., 0.), row.yaw),
                unit,
            );
            let model = Model {
                prefab: row.asset,
                transform: Transform3D::from_trs(
                    Point3D::new(0., 0., 0.),
                    Quaternion3D::IDENTITY,
                    Vector3D::new(s, s, s),
                ),
            };
            let style = RenderStyle {
                layers: row.layers,
                tint: row.tint.map(|u| u as f32 / 255.),
                ..Default::default()
            };
            let body = row.collision.map(|[a, b, c]| {
                Body::new(
                    BodyMode::Fixed,
                    // Cooked boxes use half extents. The physics bridge
                    // accepts a full size and halves it for Rapier.
                    Shape::Box(Vector3D::new(2. * a * s, 2. * b * s, 2. * c * s)),
                )
            });
            content.objects.push(CellObject {
                local: pose,
                model: Some((model, style)),
                body,
                ..Default::default()
            });
        }
        Ok(content)
    }
}
impl<H: GameHost> GameRuntime<H, Regions<CompiledWorld>> {
    /// Resolves the current generation. A slot may be absent for a hidden object.
    pub fn resolve_placement(&self, key: PersistentId) -> Option<(Entity, Option<RenderSlot>)> {
        let &(cell, i) = self.stage.content_source().lookup.get(&key)?;
        let id = *self.stage.static_entities(cell).get(i)?;
        let marker = self.app.world.get::<Authored>(id)?;
        (marker.key == key && marker.cell == cell).then(|| (id, self.render.slot(id)))
    }
    /// Join currently resident visual slots to source IDs, without reading
    /// instance buffers back from the device.
    pub fn write_residency(&self, mut out: impl io::Write) -> io::Result<()> {
        writeln!(out, "frame,cell_x,cell_z,stable_id,asset,batch,row")?;
        for (&cell, entities) in self.stage.resident_roots() {
            for &id in entities {
                if let Some(slot) = self.render.slot(id)
                    && let Some(marker) = self.app.world.get::<Authored>(id)
                {
                    writeln!(
                        out,
                        "{},{},{},{},{},{},{}",
                        self.frames,
                        cell[0],
                        cell[1],
                        marker.key.0,
                        slot.asset,
                        slot.batch,
                        slot.row
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::partition::StreamingSource;
    #[test]
    fn cooked_cells_mount_extract_rebase_and_retire() -> Result<(), Box<dyn std::error::Error>> {
        let dir =
            std::env::temp_dir().join(format!("xrack-catalog-runtime-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let mut edit = Snapshot::open(&dir)?.edit();
        let key = PersistentId(11);
        let mut cube = Object::new(key, 7, [1., 0., 2.]);
        cube.scale = 2.;
        cube.collision = Some([0.5, 0.25, 0.75]);
        edit.set([0, 0], vec![cube])?;
        let cache = Snapshot::open(&dir)?;
        let geo: Vec<_> = crate::scene3d::Mesh3D::Box
            .vertices()
            .iter()
            .map(|v| crate::game::content::geometry::Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
            })
            .collect();
        let (_, mesh) =
            crate::game::content::geometry::Geometry::compile(cache.cache(), "test", &geo)?;
        edit.bind_geometry(7, mesh.blob)?;
        let snap = CompiledWorld::new(edit.commit()?);
        let mut stage = snap.regions(Registry::default(), 128 << 10, 2);
        let source = |x| StreamingSource {
            center: [x, 0],
            full: 0,
            reduced: 0,
            background: 0,
            retain: 0,
        };
        stage.sources = vec![source(0)];
        let mut rt = GameRuntime::with_stage(GameApp::new(Duration::from_millis(20))?, stage);
        rt.set_profiling(true);
        snap.register(&mut rt.render, |_, data| {
            let g = crate::game::content::geometry::Geometry::decode(data)
                .map_err(|e| e.to_string())?;
            RenderAsset::geometry(snap.snapshot().cache(), &g, 4096, 1.)
        })?;
        for _ in 0..100 {
            rt.step()?;
            if rt.resolve_placement(key).is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let (id, slot) = rt.resolve_placement(key).ok_or("not mounted")?;
        assert_eq!(slot.unwrap().asset, 7);
        assert_eq!(
            rt.app.world.get::<Body>(id).unwrap().shape,
            Shape::Box(Vector3D::new(2., 1., 3.))
        );
        let mut trace = vec![];
        rt.write_residency(&mut trace)?;
        assert!(String::from_utf8(trace)?.contains(",11,7,0,0"));
        rt.stage.rebase(&mut rt.app.world, [1, 0])?;
        assert_eq!(rt.resolve_placement(key), Some((id, slot)));
        rt.stage.sources = vec![source(3)];
        for _ in 0..50 {
            rt.step()?;
            if rt.resolve_placement(key).is_none() {
                break;
            }
        }
        assert!(!rt.app.world.contains(id));
        assert_eq!(rt.render.references(7), 0);
        let report = rt.history.audit();
        assert!(report.frames > 0 && report.cpu_p95.is_some());
        assert!(report.gpu_p95.is_none());
        let mut writer = vec![];
        rt.history.export_asset_frames(&mut writer)?;
        assert_eq!(String::from_utf8(writer)?.lines().count(), 1);
        rt.shutdown()?;
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}

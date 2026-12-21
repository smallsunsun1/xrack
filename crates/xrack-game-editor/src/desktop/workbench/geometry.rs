//! Use the native render import and paging decisions on a worker. Retain the
//! report only while the selected source asset has the same identity.
use super::{Editor, Studio, invalid};
use std::io;
use xrack::engine::{GeometryChoice, GeometryPolicy, PreparedMesh};
use xrack_assets::AssetPool;
use xrack_game::authoring::GeometryBudget;
use xrack_runtime::{MeshAsset3D, SceneScope, scene3d::MeshAsset};

pub(super) struct Study {
    mesh: MeshAsset3D,
    _scope: SceneScope,
    pool: AssetPool<u8, Vec<(bool, String)>>,
    pub rows: Vec<(bool, String)>,
    pub pending: bool,
}
impl Study {
    pub fn matches(&self, asset: &MeshAsset3D) -> bool {
        self.mesh == *asset
    }
    fn launch(asset: &MeshAsset3D) -> io::Result<Self> {
        let Some(MeshAsset::Static(mesh)) = asset.asset() else {
            return Err(invalid(
                "Select a static mesh. Rigged models, variants and authored LODs use their original pipeline.",
            ));
        };
        let mesh = mesh.clone();
        let scope = SceneScope::new();
        let mut pool = AssetPool::new(1, 1);
        pool.preload(0, 1, scope.token(), move |token| {
            let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
            let cache = crate::desktop::derived::worker_cache(tmp.path());
            let mut rows = vec![];
            for kib in GeometryBudget::PRESETS {
                if !token.is_alive() {
                    return Err("Canceled".to_owned());
                }
                let policy = GeometryPolicy {
                    vertex_bytes: u64::from(kib) * 1024,
                    ..Default::default()
                };
                let prepared =
                    PreparedMesh::import_surfaces(&cache, "studio-geometry", mesh.clone(), policy);
                let info = prepared.and_then(|native| {
                    let (mut pinned,mut pages,mut bytes,mut textures)=(0,0,0,0);
                    let mut choice=GeometryChoice::Resident{level:0};
                    let sections=native.len();
                    for chunk in native{
                        let plan=chunk.plan();
                        pinned+=plan.pinned_vertices;
                        pages+=plan.detail_pages;
                        bytes+=plan.vertex_bytes();
                        textures+=usize::from(chunk.has_virtual_albedo());
                        if !matches!(choice,GeometryChoice::Clusters) && !matches!(plan.choice,GeometryChoice::Resident{level:0}){choice=plan.choice;}
                        chunk.into_asset()?;
                    }
                    let label=match choice{
                        GeometryChoice::Resident {level:0}=>"Full resident",
                        GeometryChoice::Resident {..}=>"Reduced resident",
                        GeometryChoice::Levels=>"LOD streaming",
                        GeometryChoice::Clusters=>"Cluster streaming",
                    };
                    Ok(format!("{label}  ·  {pinned} Vertices  {pages} pages  {sections} batches  {textures} Textures  {} KiB",bytes.div_ceil(1024)))
                });
                let allowed = info.is_ok();
                let info = info.unwrap_or_else(|e| {
                    if e.contains("uniform surface") {
                        "Bake an atlas or increase the material budget".into()
                    } else {
                        format!("Failed    {e}")
                    }
                });
                rows.push((allowed, format!("{kib} KiB     {info}")));
            }
            Ok(rows)
        })
        .map_err(io::Error::other)?;
        Ok(Self {
            mesh: asset.clone(),
            _scope: scope,
            pool,
            rows: vec![],
            pending: true,
        })
    }
}
impl Editor {
    pub(super) fn geometry_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        index: i64,
    ) -> io::Result<&'static str> {
        let asset = self
            .bench
            .model
            .as_ref()
            .and_then(|k| self.assets.get(k))
            .ok_or_else(|| invalid("Select a model"))?;
        let key = self
            .bench
            .model
            .clone()
            .ok_or_else(|| invalid("Select a model first"))?;
        match verb {
            "wb-geometry-apply" | "wb-geometry-light" | "wb-geometry-remove" => {
                if self.peer.is_some() {
                    return Err(invalid("Configure streaming in a local project"));
                }
                let study = self
                    .bench
                    .study
                    .as_ref()
                    .filter(|s| s.matches(asset))
                    .ok_or_else(|| invalid("Source model changed, Analyze again"))?;
                let mut policy = self.doc.current().scene.gpu_models.get(&key).copied();
                if verb == "wb-geometry-remove" {
                    policy = None;
                } else if verb == "wb-geometry-light" {
                    let b = policy
                        .as_mut()
                        .ok_or_else(|| invalid("Select an available budget first"))?;
                    b.voxel = !b.voxel;
                } else {
                    let i = usize::try_from(index).map_err(|_| invalid("Invalid budget"))?;
                    let &(ok, ref label) = study
                        .rows
                        .get(i)
                        .ok_or_else(|| invalid("Wait for analysis"))?;
                    if !ok {
                        return Err(invalid(label));
                    }
                    policy = Some(GeometryBudget {
                        kib: GeometryBudget::PRESETS[i],
                        voxel: policy.is_some_and(|b| b.voxel),
                    });
                }
                self.doc.transaction("GPU Scene mesh", |map| {
                    if let Some(b) = policy {
                        map.scene.gpu_models.insert(key, b);
                    } else {
                        map.scene.gpu_models.remove(&key);
                    }
                    self.inspector.validate(map)
                })?;
                self.publish_work(ui)?;
                return Ok(
                    "Matching static meshes updated in this scene · Custom materials keep their original pipeline",
                );
            }
            "wb-geometry" => self.bench.study = Some(Study::launch(asset)?),
            "wb-geometry-close" => self.bench.study = None,
            "wb-geometry-poll" => {
                let Some(study) = self.bench.study.as_mut() else {
                    return Ok("Analysis complete");
                };
                if !study.matches(asset) {
                    self.bench.study = None;
                } else if let Some((_, message)) = study.pool.poll().into_iter().next() {
                    self.bench.study = None;
                    self.publish_work(ui)?;
                    return Err(io::Error::other(message));
                } else if let Some(rows) = study.pool.get(&0) {
                    study.rows = rows.as_ref().clone();
                    study.pending = false;
                } else {
                    return Ok("Building mesh clusters and resident pages");
                }
            }
            _ => return Err(invalid("Unknown mesh analysis action")),
        }
        self.publish_work(ui)?;
        Ok("Analysis only uses a temporary mesh copy, Project models unchanged")
    }
}

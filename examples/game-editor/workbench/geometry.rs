//! Use the native render import and paging decisions on a worker. Retain the
//! report only while the selected source asset has the same identity.
use super::{Editor, Studio, invalid};
use std::io;
use xrack::engine::{GeometryChoice, GeometryPolicy, PreparedMesh};
use xrack_assets::AssetPool;
use xrack_runtime::{MeshAsset3D, SceneScope, scene3d::MeshAsset};

pub(super) struct Study {
    mesh: MeshAsset3D,
    _scope: SceneScope,
    pool: AssetPool<u8, Vec<String>>,
    pub rows: Vec<String>,
    pub pending: bool,
}
impl Study {
    pub fn matches(&self, asset: &MeshAsset3D) -> bool {
        self.mesh == *asset
    }
    fn launch(asset: &MeshAsset3D) -> io::Result<Self> {
        let Some(MeshAsset::Static(mesh)) = asset.asset() else {
            return Err(invalid(
                "请先选择静态网格，骨骼、材质变体和已有 LOD 资产保留原始导入路径",
            ));
        };
        let mesh = mesh.clone();
        let scope = SceneScope::new();
        let mut pool = AssetPool::new(1, 1);
        pool.preload(0, 1, scope.token(), move |token| {
            let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
            let cache = xrack_game::content::Cache::new(tmp.path());
            let mut rows = vec![];
            for kib in [16u64, 128, 1024, 8192] {
                if !token.is_alive() {
                    return Err("已取消".to_owned());
                }
                let policy = GeometryPolicy {
                    vertex_bytes: kib * 1024,
                    ..Default::default()
                };
                let prepared =
                    PreparedMesh::import(&cache, "studio-geometry", mesh.clone(), policy);
                let info = prepared
                    .and_then(|native| {
                        let plan = native.plan();
                        // Include native asset validation before showing a fit.
                        native.into_asset()?;
                        let label = match plan.choice {
                            GeometryChoice::Resident { level: 0 } => "原始常驻",
                            GeometryChoice::Resident { .. } => "简化常驻",
                            GeometryChoice::Levels => "整级流送",
                            GeometryChoice::Clusters => "分簇流送",
                        };
                        Ok(format!(
                            "{label}   ·   {} 顶点   ·   {} 细节页   ·   {} KiB",
                            plan.pinned_vertices,
                            plan.detail_pages,
                            plan.vertex_bytes().div_ceil(1024)
                        ))
                    })
                    .unwrap_or_else(|e| format!("未通过    {e}"));
                rows.push(format!("{kib} KiB     {info}"));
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
    ) -> io::Result<&'static str> {
        let asset = self
            .bench
            .model
            .as_ref()
            .and_then(|k| self.assets.get(k))
            .ok_or_else(|| invalid("请选择模型"))?;
        match verb {
            "wb-geometry" => self.bench.study = Some(Study::launch(asset)?),
            "wb-geometry-close" => self.bench.study = None,
            "wb-geometry-poll" => {
                let Some(study) = self.bench.study.as_mut() else {
                    return Ok("分析已结束");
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
                    return Ok("正在后台构建网格分簇与常驻页");
                }
            }
            _ => return Err(invalid("未知的网格分析操作")),
        }
        self.publish_work(ui)?;
        Ok("网格预算分析仅作用于临时副本，不更改项目模型")
    }
}

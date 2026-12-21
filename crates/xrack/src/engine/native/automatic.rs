//! Choose an exact resident mesh, a cluster hierarchy, or a complete-LOD
//! stream before mounting anything on the UI thread.
use super::*;
use crate::game::content::{
    Cache,
    geometry::{Geometry, Vertex as Source},
};
use crate::renderer::gpu_world::{PAGE_VERTICES, VERTEX_BYTES};

/// Limit the vertex buffer of each independent GPU shard, including its
/// pinned fallback. Textures and scratch are charged by the device lease.
#[derive(Clone, Copy, Debug)]
pub struct GeometryPolicy {
    pub vertex_bytes: u64,
    pub uploads_per_frame: u32,
    pub max_error_pixels: f64,
    pub capacity: u32,
}
impl Default for GeometryPolicy {
    fn default() -> Self {
        Self {
            vertex_bytes: 8 << 20,
            uploads_per_frame: 8,
            max_error_pixels: 2.,
            capacity: 64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryChoice {
    Resident { level: usize },
    Levels,
    Clusters,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeometryPlan {
    pub choice: GeometryChoice,
    pub pinned_vertices: usize,
    pub detail_pages: u32,
    pub capacity: u32,
}
impl GeometryPlan {
    pub fn vertex_bytes(self) -> u64 {
        (self.pinned_vertices as u64 + u64::from(self.detail_pages) * PAGE_VERTICES as u64)
            * VERTEX_BYTES
    }
}
impl GeometryPolicy {
    fn limit(self) -> Result<usize, String> {
        if !(1..=64).contains(&self.uploads_per_frame)
            || !(1..=65535).contains(&self.capacity)
            || !self.max_error_pixels.is_finite()
            || !(self.max_error_pixels as f32).is_finite()
            || self.max_error_pixels as f32 <= 0.
            || self.vertex_bytes < 3 * VERTEX_BYTES
        {
            return Err("invalid geometry budget, projected tolerance or batch capacity".into());
        }
        Ok((self.vertex_bytes / VERTEX_BYTES).min(1_500_000) as usize)
    }
    fn plan(
        self,
        choice: GeometryChoice,
        root: usize,
        pages: usize,
        stride: usize,
    ) -> GeometryPlan {
        GeometryPlan {
            choice,
            pinned_vertices: root,
            detail_pages: pages as u32,
            capacity: self.capacity.min((1_048_576 / stride.max(1)) as u32),
        }
    }
    /// Divide a single vertex budget between a fixed set of meshes. Reserve
    /// a complete fallback per mesh first. Return unused space from small
    /// meshes to larger ones before rounding to physical detail pages.
    pub fn distribute<'a>(
        self,
        meshes: impl IntoIterator<Item = &'a Geometry>,
    ) -> Result<Vec<Self>, String> {
        let limit = self.vertex_bytes / VERTEX_BYTES;
        let mut bounds = Vec::new();
        self.limit()?;
        for mesh in meshes {
            let last = mesh.levels().checked_sub(1).ok_or("missing fallback")?;
            let min = mesh.vertex_count(last).ok_or("missing fallback")? as u64;
            let max = mesh
                .vertex_count(0)
                .ok_or("missing full mesh")?
                .min(1_500_000) as u64;
            if min > max {
                return Err("fallback exceeds the device vertex range".into());
            }
            bounds.push((min, max));
        }
        let charge = |level: u64| {
            bounds
                .iter()
                .map(|&(lo, hi)| level.clamp(lo, hi))
                .sum::<u64>()
        };
        if charge(0) > limit {
            return Err("combined pinned roots exceed the world vertex budget".into());
        }
        let (mut low, mut high) = (0u64, 1_500_000u64);
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            if charge(mid) <= limit {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        let mut extra = limit - charge(low);
        Ok(bounds
            .into_iter()
            .map(|(lo, hi)| {
                let mut share = low.clamp(lo, hi);
                if extra > 0 && share < hi && share == low {
                    share += 1;
                    extra -= 1;
                }
                Self {
                    vertex_bytes: share * VERTEX_BYTES,
                    ..self
                }
            })
            .collect())
    }

    /// Metadata-only. A selected cluster root must leave at least one usable
    /// transition. Single-page budgets cannot split a coupled pair.
    pub fn select(self, mesh: &Geometry) -> Result<GeometryPlan, String> {
        let limit = self.limit()?;
        let full = mesh.vertex_count(0).ok_or("missing full mesh")?;
        let stride = full.div_ceil(PAGE_VERTICES);
        if full <= limit {
            return Ok(self.plan(GeometryChoice::Resident { level: 0 }, full, 0, stride));
        }
        if let Some(tree) = mesh.clusters() {
            let root = tree.root_vertices();
            let pages = (limit.saturating_sub(root) / PAGE_VERTICES).min(tree.refinement_pages());
            let mut roots = vec![true; tree.nodes().len()];
            for n in tree.nodes() {
                if let Some(first) = n.children {
                    roots[first as usize..first as usize + 2].fill(false);
                }
            }
            if pages > 0
                && tree.nodes().iter().enumerate().any(|(i, n)| {
                    roots[i]
                        && n.children.is_some()
                        && (pages >= 2
                            || [i as u32, (i as u32).wrapping_sub(1)]
                                .iter()
                                .all(|k| tree.refinement_pairs().binary_search(k).is_err()))
                })
            {
                return Ok(self.plan(GeometryChoice::Clusters, root, pages, tree.nodes().len()));
            }
        }
        let last = mesh
            .levels()
            .checked_sub(1)
            .ok_or("missing coarse geometry")?;
        let root = mesh.vertex_count(last).ok_or("missing root")?;
        if root > limit {
            return Err("no complete fallback fits the vertex budget".into());
        }
        let pages = (limit - root) / PAGE_VERTICES;
        let finest = (0..=last)
            .find(|&i| mesh.vertex_count(i).is_some_and(|n| n <= limit))
            .unwrap_or(last);
        if finest < last
            && (0..last).any(|i| {
                mesh.vertex_count(i)
                    .is_some_and(|n| n.div_ceil(PAGE_VERTICES) <= pages)
            })
        {
            return Ok(self.plan(GeometryChoice::Levels, root, pages, stride));
        }
        // A permanently unfulfillable request would consume feedback every
        // frame. Choose the best complete level that actually fits instead.
        let n = mesh.vertex_count(finest).ok_or("missing fallback")?;
        Ok(self.plan(
            GeometryChoice::Resident { level: finest },
            n,
            0,
            n.div_ceil(PAGE_VERTICES),
        ))
    }
}

/// Translation-only camera prediction in a stable world coordinate system.
/// Never extrapolate across teleports, duplicate samples or long stalls.
#[derive(Default)]
pub struct GeometryMotion {
    last: Option<(std::time::Duration, [f64; 3])>,
    velocity: [f64; 3],
}
impl GeometryMotion {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sample(
        &mut self,
        at: std::time::Duration,
        eye: [f64; 3],
        horizon: std::time::Duration,
        max_distance: f64,
    ) -> [f32; 3] {
        if !eye.into_iter().all(f64::is_finite)
            || !(0.0..=f64::from(f32::MAX)).contains(&max_distance)
            || horizon.is_zero()
        {
            self.reset();
            return [0.; 3];
        }
        let Some((previous, from)) = self.last.replace((at, eye)) else {
            return [0.; 3];
        };
        let dt = at.saturating_sub(previous).as_secs_f64();
        let delta: [f64; 3] = std::array::from_fn(|k| eye[k] - from[k]);
        let norm = |v: [f64; 3]| v[0].hypot(v[1]).hypot(v[2]);
        if dt <= 0. || dt > 0.25 || norm(delta) > max_distance || delta == [0.; 3] {
            self.velocity = [0.; 3];
            return [0.; 3];
        }
        let blend = 1. - (-dt / 0.04).exp();
        for (v, d) in self.velocity.iter_mut().zip(delta) {
            let target = d / dt;
            if *v * target < 0. {
                *v = 0.;
            }
            *v += (target - *v) * blend;
        }
        let seconds = horizon
            .as_secs_f64()
            .min(0.5)
            .min(max_distance / norm(self.velocity).max(f64::EPSILON));
        self.velocity.map(|v| (v * seconds) as f32)
    }
}

/// Sendable result of import or pre-cooked asset loading. The renderer
/// registration and any owner-thread resource callbacks are created later.
pub struct PreparedMesh {
    base_image: Option<(std::sync::Arc<[u8]>, u32)>,
    plan: GeometryPlan,
    vertices: Vec<Vertex>,
    stream: Option<GeometryStream>,
    palette: Vec<WorldMaterial>,
    spans: Vec<MaterialRange>,
    opacity: f32,
    radius: f32,
}
impl PreparedMesh {
    fn unpack(plan: GeometryPlan, asset: RenderAsset) -> Self {
        Self {
            plan,
            base_image: None,
            vertices: asset.batch.vertices,
            stream: asset.stream,
            palette: asset.palette,
            spans: asset.spans,
            opacity: asset.opacity,
            radius: asset.radius,
        }
    }
    pub fn plan(&self) -> GeometryPlan {
        self.plan
    }
    /// Offline or worker-thread entry point. Small native meshes skip disk
    /// entirely. Never discard per-face material semantics to fit a budget.
    pub fn import(
        cache: &Cache,
        target: &str,
        mesh: Mesh3D,
        policy: GeometryPolicy,
    ) -> Result<Self, String> {
        let limit = policy.limit()?;
        let mut input = RenderAsset::mesh(mesh)?;
        let count = input.batch.vertices.len();
        if count <= limit {
            return Ok(Self::unpack(
                policy.plan(
                    GeometryChoice::Resident { level: 0 },
                    count,
                    0,
                    count.div_ceil(PAGE_VERTICES),
                ),
                input,
            ));
        }
        if !input.palette.is_empty() {
            let single = matches!(input.spans.as_slice(),[span] if span.triangles==(0..(count/3) as u32) && span.material==0);
            if !single || input.palette.len() != 1 {
                return Err("paging requires one uniform surface or a baked atlas".into());
            }
        }
        let source: Vec<_> = std::mem::take(&mut input.batch.vertices)
            .into_iter()
            .map(|v| Source {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
            })
            .collect();
        let (mesh, _) =
            Geometry::compile_streamable(cache, target, &source).map_err(|e| e.to_string())?;
        let mut prepared = Self::load(cache, &mesh, policy)?;
        prepared.opacity = input.opacity;
        prepared.palette = input.palette;
        if prepared.stream.is_none() && !prepared.palette.is_empty() {
            prepared.spans = vec![MaterialRange {
                mesh: 0,
                lod: 0,
                triangles: 0..(prepared.vertices.len() / 3) as u32,
                material: 0,
            }];
        }
        Ok(prepared)
    }
    /// Preserve section boundaries when streaming geometry or albedo. Every
    /// section has its own root and tile table. Share the vertex limit across
    /// sections, and return nothing if any one of them cannot be represented.
    pub fn import_surfaces(
        cache: &Cache,
        target: &str,
        mesh: Mesh3D,
        policy: GeometryPolicy,
    ) -> Result<Vec<Self>, String> {
        Self::prepare_surfaces(cache, target, mesh, policy, false)
    }

    /// Build the paging recipes even if the current viewport can keep the
    /// complete mesh resident. Smaller clients can then reuse these pages.
    pub fn warm_surfaces(cache: &Cache, target: &str, mesh: Mesh3D) -> Result<(), String> {
        Self::prepare_surfaces(cache, target, mesh, GeometryPolicy::default(), true).map(drop)
    }

    fn prepare_surfaces(
        cache: &Cache,
        target: &str,
        mesh: Mesh3D,
        policy: GeometryPolicy,
        warm: bool,
    ) -> Result<Vec<Self>, String> {
        use crate::game::content::PixelFormat;
        use crate::runtime::scene3d::{MeshTexture, TextureWrap};
        let limit = policy.limit()?;
        let has_texture = mesh
            .triangle_sections()
            .any(|(_, m)| m.is_some_and(|m| m.base_texture.is_some()));
        if !warm
            && !has_texture
            && (mesh.vertices().len() <= limit || mesh.triangle_sections().take(2).count() < 2)
        {
            return Self::import(cache, target, mesh, policy).map(|p| vec![p]);
        }
        let input = RenderAsset::convert(&mesh, true)?;
        if warm && !has_texture && mesh.triangle_sections().take(2).count() < 2 {
            let vertices = mesh
                .vertices()
                .iter()
                .map(|v| Source {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                })
                .collect::<Vec<_>>();
            Geometry::compile_streamable(cache, target, &vertices).map_err(|e| e.to_string())?;
            return Ok(Vec::new());
        }
        let mut groups: Vec<(WorldMaterial, Option<&MeshTexture>, Vec<Source>)> = vec![];
        let mut consumed = 0;
        for (i, (range, mat)) in mesh.triangle_sections().enumerate() {
            if range.start != consumed || range.end > mesh.vertices().len() || range.is_empty() {
                return Err("expected a complete triangle partition".into());
            }
            consumed = range.end;
            let color = *input.palette.get(i).ok_or("missing surface material")?;
            let tex = mat.and_then(|m| m.base_texture.as_ref());
            let group =
                if let Some(slot) = groups.iter().position(|(c, t, _)| *c == color && *t == tex) {
                    slot
                } else {
                    if groups.len() >= 32 {
                        return Err("over 32 independent GPU surfaces".into());
                    }
                    groups.push((color, tex, Vec::new()));
                    groups.len() - 1
                };
            let output = &mut groups[group].2;
            for v in &mesh.vertices()[range] {
                let mut uv = v.uv;
                if let Some(t) = tex {
                    uv = t.transform.map(uv);
                    if t.uv_slot != 0
                        || uv.iter().enumerate().any(|(axis, x)| {
                            !x.is_finite()
                                || (t.sampling.wrap[axis] != TextureWrap::Clamp
                                    && !(0.0..=1.0).contains(x))
                        })
                    {
                        return Err("virtual albedo needs UV0 without tiling".into());
                    }
                }
                output.push(Source {
                    position: v.position,
                    normal: v.normal,
                    uv,
                });
            }
        }
        if consumed != mesh.vertices().len() || groups.is_empty() {
            return Err("incomplete GPU surface list".into());
        }
        let mut geometry = vec![];
        for (_, _, vertices) in &groups {
            geometry.push(
                Geometry::compile_streamable(cache, target, vertices)
                    .map_err(|e| e.to_string())?
                    .0,
            );
        }
        let shares = policy.distribute(&geometry)?;
        let mut output = vec![];
        let mut bytes = 0usize;
        for ((surface, tex, _), (geo, share)) in groups.into_iter().zip(geometry.iter().zip(shares))
        {
            let mut part = Self::load(cache, geo, share)?;
            part.opacity = input.opacity;
            part.palette.push(surface);
            if part.stream.is_none() {
                part.spans.push(MaterialRange {
                    mesh: 0,
                    lod: 0,
                    triangles: 0..(part.vertices.len() / 3) as u32,
                    material: 0,
                });
            }
            if let Some(t) = tex {
                let [w, h] = t.image.size();
                if w != h || !w.is_power_of_two() || w > 2048 {
                    return Err("virtual albedo needs square power-of-two RGBA up to 2048".into());
                }
                let count = w as usize * h as usize * 4;
                bytes += count;
                if bytes > 64 << 20 {
                    return Err("surface image budget exceeded".into());
                }
                let rgba = t.image.rgba().get(..count).ok_or("invalid base image")?;
                if rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
                    return Err("transparent texels require native materials".into());
                }
                let cooked = cache
                    .texture(target, PixelFormat::Rgba8, [w, h], rgba)
                    .map_err(|e| e.to_string())?;
                let data = cache.read(&cooked.blob).map_err(|e| e.to_string())?;
                part.base_image = Some((data.into(), w));
            }
            output.push(part);
        }
        Ok(output)
    }
    pub fn has_virtual_albedo(&self) -> bool {
        self.base_image.is_some()
    }
    pub fn load(cache: &Cache, mesh: &Geometry, policy: GeometryPolicy) -> Result<Self, String> {
        let plan = policy.select(mesh)?;
        let budget = GeometryBudget {
            pages: plan.detail_pages,
            uploads_per_frame: policy.uploads_per_frame,
        };
        let asset = match plan.choice {
            GeometryChoice::Resident { level } => {
                let bytes = mesh.bytes(level).ok_or("unknown resident level")?;
                let mut a = RenderAsset::geometry(cache, mesh, bytes, policy.max_error_pixels)?;
                if a.batch.vertices.len() != plan.pinned_vertices {
                    return Err("selected resident geometry is incomplete".into());
                }
                a.scene.lods.clear();
                a
            }
            GeometryChoice::Clusters => {
                RenderAsset::clustered_geometry(cache, mesh, budget, policy.max_error_pixels)?
            }
            GeometryChoice::Levels => RenderAsset::paged_geometry(
                cache,
                std::slice::from_ref(mesh),
                budget,
                policy.max_error_pixels,
            )?,
        };
        Ok(Self::unpack(plan, asset))
    }
    pub fn into_asset(self) -> Result<RenderAsset, String> {
        let (volume, texture) = defaults();
        let mut asset = RenderAsset::build(Batch {
            vertices: self.vertices,
            capacity: self.plan.capacity,
            skin: Skin::Baked {
                joints: 1,
                palette: vec![Joint::default()],
            },
            texture,
            volume,
        })?;
        asset.scene.meshlets |= self.stream.is_some();
        asset.stream = self.stream;
        asset.palette = self.palette;
        asset.spans = self.spans;
        asset.opacity = self.opacity;
        asset.radius = self.radius;
        if let Some((data, width)) = self.base_image {
            let edge = (width / 16).clamp(1, 64);
            let side = width / edge;
            let slots = (side * side + 1).min(64);
            return asset.cooked_texture(data, edge, slots, (slots - 1).min(4));
        }
        Ok(asset)
    }
}
impl RenderWorld {
    /// Pool the clustered subset after first extraction and before drawing.
    /// One plan describes one shard. Do not silently multiply its allowance
    /// when the caller instantiates the same asset in multiple shards.
    pub fn pool_geometry(
        &self,
        plans: &std::collections::BTreeMap<u32, GeometryPlan>,
        uploads_per_frame: u32,
    ) -> Result<usize, String> {
        if uploads_per_frame == 0 {
            return Err("empty shared upload budget".into());
        }
        let mut batch = Vec::new();
        for (key, index, gpu) in self.batches() {
            let Some(plan) = plans.get(&key) else {
                continue;
            };
            if index != 0 {
                return Err("expected one shard per geometry plan".into());
            }
            if plan.choice == GeometryChoice::Clusters {
                batch.push(gpu);
            }
        }
        if batch.len() > 1 {
            GpuWorld::share_cluster_pool(&batch, uploads_per_frame)?;
        }
        Ok(batch.len())
    }

    pub fn add_prepared_mesh(
        &mut self,
        key: u32,
        prepared: PreparedMesh,
    ) -> Result<GeometryPlan, String> {
        let plan = prepared.plan();
        self.add_asset(key, prepared.into_asset()?)?;
        Ok(plan)
    }
}

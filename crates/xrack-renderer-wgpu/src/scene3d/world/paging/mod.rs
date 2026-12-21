//! Optional page provider for rigid triangle meshes. One pinned root per
//! mesh. More detailed levels share a bounded, device-private vertex pool.
use super::*;
use std::sync::Arc;
pub(super) mod arena;

pub const PAGE_VERTICES: usize = 64 * 3;

#[derive(Clone, Copy, Debug)]
pub struct GeometryBudget {
    /// Additional 64-triangle pages. Pinned roots are charged separately.
    pub pages: u32,
    pub uploads_per_frame: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct GeometryDetail {
    pub vertices: u32,
    /// Switch from this level to the next coarser one below this radius.
    pub below_pixels: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeometryRequest {
    pub mesh: usize,
    pub level: usize,
    pub page: usize,
}
type Provider = dyn Fn(GeometryRequest) -> Result<Vec<Vertex>, String> + Send + Sync;

/// One independently visible piece. Two children share a single immutable
/// page. Roots are packed into Batch.vertices in ascending node order.
#[derive(Clone, Copy, Debug)]
pub struct Cluster {
    pub center: Float3,
    pub radius: f32,
    pub error: f32,
    pub vertices: u32,
    pub children: Option<u32>,
}
#[derive(Clone)]
pub(super) struct Hierarchy {
    pub nodes: Vec<Cluster>,
    pub parents: Vec<u32>,
    pub owners: Vec<u32>,
    pub partners: Vec<u32>,
    pub tolerance: f32,
    pub pinned: usize,
}
#[derive(Clone)]
pub struct GeometryStream {
    pub(super) tree: Option<Arc<Hierarchy>>,
    pub(super) budget: GeometryBudget,
    pub(super) skinned: bool,
    pub(super) triangle_path: TrianglePath,
    pub(super) details: Vec<Vec<GeometryDetail>>,
    pub(super) read: Arc<Provider>,
}
impl GeometryStream {
    /// Detail lists run finest to coarsest, excluding the pinned mesh in
    /// Batch / GpuScene. The callback runs on a background loading worker.
    pub fn new(
        budget: GeometryBudget,
        details: Vec<Vec<GeometryDetail>>,
        read: impl Fn(GeometryRequest) -> Result<Vec<Vertex>, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let groups = details
            .iter()
            .try_fold(0usize, |n, v| n.checked_add(v.len() + 1));
        if details.is_empty()
            || !matches!(groups, Some(1..=32))
            || !(1..=7812).contains(&budget.pages)
            || !(1..=64).contains(&budget.uploads_per_frame)
        {
            return Err("invalid geometry pool or range count".into());
        }
        for chain in &details {
            let mut last = (1_500_001, f32::INFINITY);
            for d in chain {
                if d.vertices == 0
                    || d.vertices % 3 != 0
                    || d.vertices >= last.0
                    || !(d.below_pixels > 0. && d.below_pixels < last.1)
                {
                    return Err("expected decreasing geometry detail".into());
                }
                last = (d.vertices, d.below_pixels);
            }
        }
        Ok(Self {
            budget,
            details,
            tree: None,
            skinned: false,
            triangle_path: TrianglePath::Auto,
            read: Arc::new(read),
        })
    }
    /// GPU-selected binary forest for a single rigid mesh. The provider
    /// receives the parent index and returns both children, left then right.
    pub fn clustered(
        budget: GeometryBudget,
        nodes: Vec<Cluster>,
        tolerance: f32,
        load: impl Fn(usize) -> Result<Vec<Vertex>, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::build_clusters(budget, nodes, tolerance, false, load)
    }
    /// Adjacent co-parents with the same source page, bounds and error may
    /// replace their combined coverage with one child pair. Only the first
    /// parent owns the page request. Unrelated overlaps remain invalid.
    pub fn cluster_dag(
        budget: GeometryBudget,
        nodes: Vec<Cluster>,
        tolerance: f32,
        load: impl Fn(usize) -> Result<Vec<Vertex>, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::build_clusters(budget, nodes, tolerance, true, load)
    }
    fn build_clusters(
        budget: GeometryBudget,
        nodes: Vec<Cluster>,
        tolerance: f32,
        paired: bool,
        load: impl Fn(usize) -> Result<Vec<Vertex>, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if nodes.is_empty() || nodes.len() > 65535 || !tolerance.is_finite() || tolerance <= 0. {
            return Err("invalid cluster count or pixel error".into());
        }
        let mut parents = vec![u32::MAX; nodes.len()];
        let mut depth = vec![0; nodes.len()];
        let mut owners: Vec<_> = (0..nodes.len() as u32).collect();
        let mut pinned = 0usize;
        for (i, n) in nodes.iter().enumerate() {
            if !finite(n.center)
                || !n.radius.is_finite()
                || n.radius <= 0.
                || !n.error.is_finite()
                || n.error < 0.
                || !(n.error / tolerance).is_finite()
                || n.vertices == 0
                || n.vertices > 96
                || n.vertices % 3 != 0
            {
                return Err("invalid cluster bounds or vertex count".into());
            }
            if parents[i] == u32::MAX {
                pinned += n.vertices as usize;
            }
            if let Some(a) = n.children {
                let a = a as usize;
                if paired && i > 0 && nodes[i - 1].children == n.children {
                    let leader = &nodes[i - 1];
                    if a <= i
                        || a >= nodes.len() - 1
                        || parents[a] != (i - 1) as u32
                        || parents[i - 1] != parents[i]
                        || n.error != leader.error
                        || n.center != leader.center
                        || n.radius != leader.radius
                        || u64::from(nodes[a].vertices) + u64::from(nodes[a + 1].vertices)
                            <= u64::from(n.vertices) + u64::from(leader.vertices)
                    {
                        return Err("invalid shared refinement group".into());
                    }
                    owners[i] = (i - 1) as u32;
                    continue;
                }
                if a <= i
                    || a >= nodes.len() - 1
                    || parents[a] != u32::MAX
                    || parents[a + 1] != u32::MAX
                    || depth[i] >= 32
                    || u64::from(nodes[a].vertices) + u64::from(nodes[a + 1].vertices)
                        <= u64::from(n.vertices)
                    || n.error < nodes[a].error.max(nodes[a + 1].error)
                {
                    return Err("invalid cluster ancestry or error bounds".into());
                }
                parents[a..=a + 1].fill(i as u32);
                let level = depth[i] + 1;
                depth[a..=a + 1].fill(level);
            }
        }
        let mut source = Self::new(budget, vec![vec![]], move |request| load(request.page))?;
        source.tree = Some(Arc::new(Hierarchy {
            partners: vec![u32::MAX; nodes.len()],
            nodes,
            parents,
            owners,
            tolerance,
            pinned,
        }));
        Ok(source)
    }
    /// Couple two sibling splits (or adjacent pinned roots). Both child
    /// pages are fetched independently, but share a single cut decision.
    /// Each index is the first of two adjacent coarse pieces.
    pub fn with_refinement_pairs(mut self, first: &[u32]) -> Result<Self, String> {
        let tree = Arc::make_mut(self.tree.as_mut().ok_or("expected clustered geometry")?);
        for &k in first {
            let i = k as usize;
            if i >= tree.nodes.len() - 1
                || tree.parents[i] != tree.parents[i + 1]
                || (i..=i + 1).any(|j| {
                    tree.owners[j] != j as u32
                        || tree.partners[j] != u32::MAX
                        || tree.nodes[j].children.is_none()
                        || tree.owners.get(j + 1) == Some(&(j as u32))
                })
            {
                return Err("expected disjoint sibling refinements with two distinct pages".into());
            }
            tree.partners[i] = k + 1;
            tree.partners[i + 1] = k;
        }
        Ok(self)
    }
    /// Use the batch's pose palette for both roots and streamed vertices.
    /// The actor radius must cover the entire animation. Without per-bone
    /// envelopes the selector conservatively uses this sphere for every node.
    pub fn with_skinning(mut self) -> Result<Self, String> {
        if self.tree.is_none() {
            return Err("skinning requires clustered geometry".into());
        }
        self.skinned = true;
        Ok(self)
    }
    /// Select a shared color raster policy. The hardware path remains
    /// available for MSAA, transparency and texture derivatives.
    pub fn with_triangle_path(mut self, path: TrianglePath) -> Self {
        self.triangle_path = path;
        self
    }
    pub(super) fn color_blocks(&self, capacity: u32) -> Option<u32> {
        let blocks = capacity.checked_mul(self.tree.as_ref()?.nodes.len() as u32)?;
        (self.triangle_path.wants(blocks) && blocks <= 32768).then_some(blocks)
    }
    pub(super) fn cpu_bytes(&self) -> usize {
        self.budget.uploads_per_frame.clamp(4, 32) as usize * 2 * PAGE_VERTICES * 112
    }
    pub(super) fn vertex_capacity(&self) -> usize {
        self.budget.pages as usize * PAGE_VERTICES
    }
    pub(super) fn install(&self, c: &mut Catalog) -> Result<(), String> {
        if c.stream.is_some()
            || (!c.rigid && !self.skinned)
            || c.roots.len() != self.details.len()
            || c.ranges.len() != c.roots.len()
            || !c.palette.triangles.is_empty()
            || c.vertices + self.vertex_capacity() > 1_500_000
        {
            return Err("streaming requires rigid root meshes with baked textures and no resident detail chains".into());
        }
        let mut roots = vec![];
        let mut ranges = vec![];
        let mut largest = c.max_triangles;
        let mut pinned_lod = 0;
        for (i, chain) in self.details.iter().enumerate() {
            let first = ranges.len() as u32;
            let end = first + chain.len() as u32 + 1;
            roots.push(first);
            let mut threshold = f32::INFINITY;
            for d in chain {
                largest = largest.max(d.vertices / 3);
                ranges.push([0, d.vertices, threshold.to_bits(), end]);
                threshold = d.below_pixels;
            }
            let [start, n, _, _] = c.ranges[i];
            if chain.last().is_some_and(|d| d.vertices <= n) {
                return Err("pinned mesh must be coarsest".into());
            }
            ranges.push([start, n, threshold.to_bits(), end]);
            pinned_lod = pinned_lod.max(chain.len() as u8);
        }
        if let Some(tree) = &self.tree {
            if c.vertices != tree.pinned || !c.scene.meshlets || !c.scene.occluders.is_empty() {
                return Err("cluster root mismatch or incompatible occluder".into());
            }
            // One draw descriptor per node, shared by draw and picking.
            largest = tree.nodes.len() as u32 * 64;
        }
        if self.skinned {
            c.rigid = false;
        }
        c.roots = roots;
        c.ranges = ranges;
        c.indexed = false;
        c.max_triangles = largest;
        // Light-space passes cannot depend on which camera last requested
        // the object. Use the permanently resident silhouette.
        c.shadow_lod = pinned_lod;
        c.voxel_lod = pinned_lod;
        c.stream = Some(self.clone());
        Ok(())
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum ClusterOcclusion {
    #[default]
    Disabled,
    /// Rebuild on every visibility change. Useful as a diagnostic control.
    Always,
    /// Periodically sample the GPU rejection rate and skip low-yield passes.
    Adaptive,
    /// Rebuild a single pyramid from all participating opaque cluster batches
    /// in this viewport. Depth and draw statistics are finalized together.
    Viewport,
}

impl GpuWorld {
    /// Give the cluster scheduler a predicted world-space camera displacement.
    /// A zero displacement disables prediction. This hint never changes the
    /// current camera, draw mask, occlusion tests, or LOD thresholds.
    pub fn set_geometry_lookahead(&self, displacement: Float3) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive cluster prediction")?;
        if !finite(displacement)
            || !state
                .catalog
                .stream
                .as_ref()
                .is_some_and(|s| s.tree.is_some())
        {
            return Err("expected a finite camera displacement and clustered geometry".into());
        }
        if state.catalog.prediction == displacement {
            return Ok(());
        }
        state.catalog.prediction = displacement;
        drop(state);
        self.registration.invalidate();
        Ok(())
    }

    /// Use the current resident cut as a conservative depth prepass for this
    /// batch. Opt in before allocation. Multisampled targets bypass Hi-Z.
    pub fn set_cluster_occlusion(&self, mode: ClusterOcclusion) -> Result<(), String> {
        let enabled = mode != ClusterOcclusion::Disabled;
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive occluder setup")?;
        if s.gpu.is_some() || !s.catalog.stream.as_ref().is_some_and(|p| p.tree.is_some()) {
            return Err(
                "configure cluster Hi-Z after stream setup and before GPU allocation".into(),
            );
        }
        if enabled && (s.catalog.single_sided || s.catalog.opacity != 1.) {
            return Err("cluster Hi-Z requires opaque double-sided geometry".into());
        }
        s.catalog.cluster_occlusion = mode;
        s.catalog.scene.occluders = if enabled { vec![0] } else { vec![] };
        Ok(())
    }
    pub fn set_geometry_stream(&self, source: GeometryStream) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive stream setup")?;
        if s.gpu.is_some() || !s.frame.actors.is_empty() {
            return Err("configure geometry streaming before submitting actors".into());
        }
        if s.catalog.cloth.is_some() {
            return Err("Cloth owns its mutable geometry stream".into());
        }
        source.install(&mut s.catalog)
    }
}

//! Immutable mesh ranges and per-instance bindings shared by all world passes.
//! Mesh 0 is the original Batch. Extra meshes share its atlas and skeleton.
use super::*;

#[derive(Clone)]
pub struct GeometryLod {
    /// Switch to this level below the given projected radius in physical pixels.
    pub below_pixels: f32,
    pub vertices: Vec<Vertex>,
}
#[derive(Clone)]
pub struct Geometry {
    pub vertices: Vec<Vertex>,
    pub lods: Vec<GeometryLod>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub mesh: u32,
    pub emission: Float3,
    /// Omit particles, decals or decorative actors from the shared occupancy grid.
    pub voxelize: bool,
}
impl Default for Instance {
    fn default() -> Self {
        Self {
            mesh: 0,
            emission: [0.; 3],
            voxelize: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub position: Float3,
    pub velocity: Float3,
    pub radius: f32,
    pub lifetime: f32,
    pub color: Float3,
}
#[derive(Clone)]
pub struct ParticleSystem {
    pub particles: Vec<Particle>,
    pub gravity: Float3,
    /// Linear drag coefficient in inverse seconds.
    pub drag: f32,
    pub restitution: f32,
}
impl ParticleSystem {
    fn validate(&self) -> Result<(), String> {
        if self.particles.len() > 65535
            || !finite(self.gravity)
            || !(0.0..=1.).contains(&self.restitution)
            || !(0.0..=120.).contains(&self.drag)
            || self.particles.iter().any(|p| {
                !finite(p.position)
                    || !finite(p.velocity)
                    || !energy(p.color)
                    || !(p.radius > 0.
                        && p.radius.is_finite()
                        && p.lifetime > 0.
                        && p.lifetime.is_finite())
            })
        {
            return Err("invalid GPU particle inputs".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct GpuScene {
    /// Test 64-triangle clusters after the actor culling pass.
    pub meshlets: bool,
    /// Number of persistent light grids, each twice as wide as the previous one.
    pub light_levels: u8,
    /// Snap each grid independently to cells around the camera position.
    pub follow_camera: bool,
    /// Mesh identities used for a current-frame Hi-Z prepass.
    pub occluders: Vec<u32>,
    pub lods: Vec<GeometryLod>,
    pub meshes: Vec<Geometry>,
    /// Fractional half-width of the LOD hysteresis band.
    pub hysteresis: f32,
    pub voxelize: bool,
    /// Include opaque static Model3D mesh surfaces in the same grid.
    pub include_view: bool,
    pub particles: Option<ParticleSystem>,
}
impl Default for GpuScene {
    fn default() -> Self {
        Self {
            meshlets: false,
            light_levels: 1,
            follow_camera: false,
            occluders: vec![],
            lods: vec![],
            meshes: vec![],
            hysteresis: 0.1,
            voxelize: true,
            include_view: true,
            particles: None,
        }
    }
}
pub(super) struct Catalog {
    pub motion: Vec<super::ResidentMotion>,
    pub segments: Vec<super::RootSegment>,
    pub cloth: Option<ClothGrid>,
    pub stream: Option<GeometryStream>,
    pub arena: Option<paging::arena::Member>,
    pub program: ParticleProgram,
    pub scene: GpuScene,
    pub palette: materials::Palette,
    pub uniform_stream_material: bool,
    pub native_shadows: bool,
    pub virtual_shadows: bool,
    pub cluster_occlusion: ClusterOcclusion,
    pub prediction: Float3,
    pub indexed: bool,
    pub depth_indexed: bool,
    pub light_grid: bool,
    pub cache_shadows: bool,
    pub shadow_bins: u8,
    pub response: SurfaceResponse,
    pub rigid: bool,
    pub reuse_lighting: bool,
    pub single_sided: bool,
    pub lod_scale: f32,
    pub opacity: f32,
    pub light_group: Option<String>,
    pub coarse_hz: u32,
    pub roots: Vec<u32>,
    pub ranges: Vec<[u32; 4]>,
    pub vertices: usize,
    pub max_triangles: u32,
    pub voxel_triangles: u32,
    pub voxel_lod: u8,
    pub shadow_lod: u8,
}
impl Catalog {
    pub fn shadow_storage(&self, probe_bytes: u64) -> u64 {
        if self.shadow_bins > 0 {
            // One vec4u per face bin, for every supported local light.
            return 16 * 6 * 128 * u64::from(self.shadow_bins).pow(2);
        }
        if !self.cache_shadows {
            0
        } else if self.response.light_radius > 0. {
            4 * probe_bytes
        } else {
            probe_bytes
        }
    }
    pub fn shadow_acceleration(&self) -> bool {
        self.cache_shadows || self.shadow_bins > 0
    }
    pub fn use_light_grid(&self, lights: &[PointLight]) -> bool {
        self.light_grid
            && lights.len() > 8
            && lights
                .iter()
                .all(|l| l.position.iter().all(|v| v.abs() < 1.0e20))
    }
    pub fn build(batch: &Batch, scene: GpuScene) -> Result<Self, String> {
        if !(1..=4).contains(&scene.light_levels) {
            return Err("expected one to four light grids".into());
        }
        if !(0.0..=0.45).contains(&scene.hysteresis) {
            return Err("invalid geometry hysteresis".into());
        }
        if let Some(p) = &scene.particles {
            p.validate()?
        }
        let mut rigid = matches!(
            &batch.skin, Skin::Baked { joints: 1, palette }
            if palette.len() == 1
                && palette[0].rotation == Joint::default().rotation
                && palette[0].translation == [0.;3]
        );
        let mut roots = vec![];
        let mut ranges = vec![];
        let mut vertices = 0usize;
        let mut max_triangles = 0;
        for (base, levels) in std::iter::once((&batch.vertices, &scene.lods))
            .chain(scene.meshes.iter().map(|m| (&m.vertices, &m.lods)))
        {
            let first = ranges.len() as u32;
            roots.push(first);
            max_triangles = max_triangles.max(base.len() / 3);
            let mut previous = f32::INFINITY;
            let mut size = usize::MAX;
            for (pixels, v) in std::iter::once((f32::INFINITY, base))
                .chain(levels.iter().map(|l| (l.below_pixels, &l.vertices)))
            {
                if size != usize::MAX && (!(0. < pixels && pixels < previous) || v.len() >= size) {
                    return Err("LOD radius and vertex count must strictly decrease".into());
                }
                if ranges.len() >= 32
                    || v.is_empty()
                    || !v.len().is_multiple_of(3)
                    || v.len() > 1_500_000 - vertices
                {
                    return Err("invalid GPU geometry ranges".into());
                }
                batch.validate_vertices(v)?;
                rigid = rigid
                    && v.iter()
                        .all(|v| v.weights == [1., 0., 0., 0., 0., 0., 0., 0.]);
                // first vertex, count, radius to enter, exclusive chain end
                ranges.push([
                    vertices as u32,
                    v.len() as u32,
                    pixels.to_bits(),
                    first + 1 + levels.len() as u32,
                ]);
                vertices += v.len();
                size = v.len();
                previous = pixels;
            }
        }
        if scene.occluders.iter().any(|&k| k as usize >= roots.len())
            || !scene.meshlets && !scene.occluders.is_empty()
        {
            return Err("invalid Hi-Z occluder list".into());
        }
        Ok(Self {
            scene,
            palette: Default::default(),
            uniform_stream_material: false,
            cloth: None,
            stream: None,
            arena: None,
            program: Default::default(),
            motion: Vec::new(),
            segments: Vec::new(),
            native_shadows: false,
            virtual_shadows: false,
            cluster_occlusion: ClusterOcclusion::Disabled,
            prediction: [0.; 3],
            indexed: true,
            depth_indexed: true,
            light_grid: true,
            rigid,
            cache_shadows: false,
            shadow_bins: 0,
            response: Default::default(),
            reuse_lighting: true,
            single_sided: false,
            lod_scale: 1.,
            opacity: 1.,
            light_group: None,
            coarse_hz: 0,
            roots,
            ranges,
            vertices,
            max_triangles: max_triangles as u32,
            voxel_triangles: max_triangles as u32,
            voxel_lod: 0,
            shadow_lod: 0,
        })
    }
    pub fn geometry<'a>(&'a self, b: &'a Batch) -> impl Iterator<Item = &'a Vec<Vertex>> {
        std::iter::once(&b.vertices)
            .chain(self.scene.lods.iter().map(|l| &l.vertices))
            .chain(self.scene.meshes.iter().flat_map(|m| {
                std::iter::once(&m.vertices).chain(m.lods.iter().map(|l| &l.vertices))
            }))
    }
    pub fn use_depth_indices(&self) -> bool {
        self.indexed
            && self.depth_indexed
            && self.native_shadows
            && !self.scene.meshlets
            && self.stream.is_none()
            && self.cloth.is_none()
    }
    pub fn depth_index_bytes(&self) -> u64 {
        if !self.use_depth_indices() {
            return 0;
        }
        let stride = if self.vertices <= 65536 { 2 } else { 4 };
        (self.vertices as u64 * stride).next_multiple_of(4)
    }
    pub fn count(&self) -> u32 {
        self.scene
            .particles
            .as_ref()
            .map_or(0, |p| p.particles.len() as u32)
    }
}
#[derive(Default)]
pub(super) struct Changes {
    pub segments: std::collections::BTreeSet<usize>,
    pub cloth: Option<ClothStep>,
    // Persistent translation, not a dirty bit. committed() leaves this intact.
    pub actor_offset: Float3,
    pub actors: Vec<std::ops::Range<usize>>,
    /// One bit per row after the range list fragments. Remains exact even
    /// when a page is patched repeatedly before the next submission.
    pub fragmented: Vec<u64>,
    pub animated: usize,
    pub animated_voxels: usize,
    pub emitters: usize,
    pub damage: damage::Damage,
    pub integrate: bool,
    pub footprint: Option<Footprint>,
    pub lights: bool,
    pub light_bounds: bool,
    pub disk_radius: bool,
    pub geometry: bool,
    pub material_span: Option<std::ops::Range<usize>>,
    pub material_layout: bool,
    pub layers: bool,
}
impl Changes {
    pub fn mark(&mut self, range: std::ops::Range<usize>) {
        if range.is_empty() {
            return;
        }
        self.geometry = true;
        if !self.fragmented.is_empty() {
            self.mark_bits(range);
            return;
        }
        let i = self.actors.partition_point(|r| r.end < range.start);
        let j = self.actors.partition_point(|r| r.start <= range.end);
        if i == j {
            self.actors.insert(i, range);
        } else {
            self.actors[i].start = self.actors[i].start.min(range.start);
            self.actors[i].end = self.actors[j - 1].end.max(range.end);
            self.actors.drain(i + 1..j);
        }
        if self.actors.len() > 64 {
            let mut spans = std::mem::take(&mut self.actors);
            for span in spans.drain(..) {
                self.mark_bits(span);
            }
            self.actors = spans;
        }
    }
    fn mark_bits(&mut self, range: std::ops::Range<usize>) {
        if self.fragmented.len() < range.end.div_ceil(64) {
            self.fragmented.resize(range.end.div_ceil(64), 0);
        }
        for n in range {
            self.fragmented[n / 64] |= 1u64 << (n % 64);
        }
    }
    pub fn committed(&mut self) {
        self.segments.clear();
        self.cloth = None;
        self.fragmented.clear();
        self.actors.clear();
        self.lights = false;
        self.light_bounds = false;
        self.disk_radius = false;
        self.integrate = false;
        self.footprint = None;
        self.damage = Default::default();
        self.geometry = false;
        self.material_span = None;
        self.material_layout = false;
        self.layers = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disjoint_spans_do_not_reupload_the_world() {
        let mut dirty = Changes::default();
        for i in [8, 5, 9, 1, 7, 5] {
            dirty.mark(i..i + 1);
        }
        assert_eq!(dirty.actors, [1..2, 5..6, 7..10]);
        dirty.mark(2..7);
        assert_eq!(dirty.actors.len(), 1);
        assert_eq!(dirty.actors[0], 1..10);
        dirty.committed();
        for i in 0..65 {
            dirty.mark(2 * i..2 * i + 1)
        }
        // A single range used to rewrite every untouched odd slot. The
        // scatter path must contain each even destination exactly once.
        assert!(dirty.actors.is_empty());
        dirty.mark(20..21);
        for i in 0..129 {
            assert_eq!(dirty.fragmented[i / 64] & (1 << (i % 64)) != 0, i % 2 == 0);
        }
        dirty.committed();
        assert!(dirty.fragmented.is_empty());
        dirty.mark(2..4);
        assert_eq!(dirty.actors.len(), 1);
        assert_eq!(dirty.actors[0], 2..4);
    }
}

/// World-space grid bounds are quantized in local meters. A movement smaller
/// than a coarse voxel does not invalidate that level's radiance history.
pub(super) fn grids(v: Volume, focus: Option<Float3>) -> [[f32; 4]; 4] {
    std::array::from_fn(|level| {
        let step = v.spacing * (1 << level) as f32;
        let xyz: [f32; 3] = std::array::from_fn(|axis| {
            let half = (v.size[axis] - 1) as f32 * 0.5;
            let origin = v.origin[axis] - half * (step - v.spacing);
            if let Some(anchor) = focus {
                let delta = anchor[axis] - (v.origin[axis] + half * v.spacing);
                origin + (delta / step).round() * step
            } else {
                origin
            }
        });
        [xyz[0], xyz[1], xyz[2], step]
    })
}

/// World-space union of both old and new light footprints, including
/// intermediate edits that were submitted before the next draw.
#[derive(Clone, Copy)]
pub(super) struct Footprint {
    low: [f64; 3],
    high: [f64; 3],
}
impl Footprint {
    pub fn include(previous: Option<Self>, light: &PointLight) -> Self {
        let mut union = previous.unwrap_or(Self {
            low: [f64::INFINITY; 3],
            high: [f64::NEG_INFINITY; 3],
        });
        for (i, &p) in light.position.iter().enumerate() {
            union.low[i] = union.low[i].min(f64::from(p) - f64::from(light.radius));
            union.high[i] = union.high[i].max(f64::from(p) + f64::from(light.radius));
        }
        union
    }
    pub fn region(self, volume: Volume, grid: [f32; 4]) -> ProbeRegion {
        let mut region = ProbeRegion::default();
        for axis in 0..3 {
            let step = f64::from(grid[3]);
            let local = |v: f64| (v - f64::from(grid[axis])) / step;
            let n = volume.size[axis];
            // Include a one-cell rounding margin, then one neighbor for
            // each diffusion step. Recompute a second halo for scratch reads.
            let pad = volume.bounces + 1;
            region.low[axis] = (local(self.low[axis]).floor() as u32)
                .saturating_sub(pad)
                .min(n);
            region.high[axis] =
                ((local(self.high[axis]).ceil() + f64::from(pad + 1)) as u32).min(n);
        }
        region
    }
}
#[derive(Default, Clone, Copy)]
pub(super) struct ProbeRegion {
    pub low: [u32; 3],
    pub high: [u32; 3],
}
impl ProbeRegion {
    pub fn cells(self) -> u32 {
        (0..3)
            .map(|i| self.high[i].saturating_sub(self.low[i]))
            .product()
    }
    fn expanded(self, v: Volume) -> ([u32; 3], [u32; 3]) {
        let first = self.low.map(|n| n.saturating_sub(v.bounces));
        let end = std::array::from_fn(|i| (self.high[i] + v.bounces).min(v.size[i]));
        (first, end)
    }
    pub fn groups(self, v: Volume) -> [u32; 3] {
        let (a, b) = self.expanded(v);
        std::array::from_fn(|i| b[i].saturating_sub(a[i]).div_ceil(4))
    }
    pub fn words(self, v: Volume) -> [u32; 8] {
        let (start, _) = self.expanded(v);
        // Dimensions are at most 128. Pack each offset in one byte.
        let offset = start[0] | (start[1] << 8) | (start[2] << 16);
        [
            self.low[0],
            self.low[1],
            self.low[2],
            offset,
            self.high[0],
            self.high[1],
            self.high[2],
            0,
        ]
    }
}

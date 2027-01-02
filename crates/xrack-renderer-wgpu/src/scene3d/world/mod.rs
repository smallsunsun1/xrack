//! Hardware-only opaque world batches for SceneView3D. The host submits
//! transforms, packed animation samples, light bounds and requested file
//! bytes. Visibility, skinning, page selection and radiance stay on the GPU.
use super::extensions::WorldColor;
pub use super::render_world::triangles::TrianglePath;
use crate::{
    SceneExtensionPrepare, SceneExtensionRegistration, SceneExtensionStage, SceneRenderExtension,
};
use std::{cell::RefCell, rc::Rc};
mod animation;
pub(crate) mod budget;
pub use animation::{Skin, Tracks};
pub use budget::{DeviceUsage, TextureLimits, TextureUsage};
mod damage;
mod paging;
pub use paging::{
    Cluster, ClusterOcclusion, GeometryBudget, GeometryDetail, GeometryRequest, GeometryStream,
    PAGE_VERTICES,
};
pub(super) mod gpu;
pub use gpu::cloth::{ClothCapsule, ClothGrid, ClothStep};
pub(crate) use gpu::lighting::{Participant, finish_lighting};
pub(crate) use gpu::meshlet::{DepthBatch, ScenePyramid, ViewDepth, finish_depth};
pub use gpu::pick::{WorldHit, WorldPick};
pub use gpu::resolve;
pub(crate) use gpu::shadow::ShadowBatch;
mod graph;
mod materials;
pub use materials::{
    MaterialLayers, MaterialRange, MetallicRoughness, SurfaceResponse, WorldMaterial,
};
mod forces;
mod motion;
pub use motion::{MotionWave, ResidentMotion, RootSegment};
mod scene;
pub use forces::{Force, ParticleProgram};
pub use graph::WorldPass;
use scene::{Catalog, Changes};
pub use scene::{Geometry, GeometryLod, GpuScene, Instance, Particle, ParticleSystem};
#[cfg(not(target_family = "wasm"))]
mod tiles;
use gpu::Resources;
#[cfg(not(target_family = "wasm"))]
pub use tiles::TileDirectory;
/// Fixed storage stride of a world Vertex in GPU buffers.
pub const VERTEX_BYTES: u64 = 112;
pub type Float3 = [f32; 3];
pub type Quaternion = [f32; 4];
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: Float3,
    pub normal: Float3,
    pub uv: [f32; 2],
    pub bones: [u32; 8],
    pub weights: [f32; 8],
}
/// Rigid mesh-space skin transform including the inverse bind transform.
/// Samples are frame-major, and every frame has the same joint count.
#[derive(Clone, Copy, Debug)]
pub struct Joint {
    pub rotation: Quaternion,
    pub translation: Float3,
}
impl Default for Joint {
    fn default() -> Self {
        Self {
            rotation: [0., 0., 0., 1.],
            translation: [0.; 3],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Actor {
    pub position: Float3,
    pub orientation: Quaternion,
    pub scale: f32,
    pub first: u32,
    pub samples: u32,
    pub fps: f32,
    pub phase: f32,
    pub tint: Float3,
    /// Local-space sphere around the root covering every pose.
    pub radius: f32,
}
impl PointLight {
    fn valid(&self) -> bool {
        finite(self.position) && energy(self.power) && (0.001..=1e6).contains(&self.radius)
    }
}
impl Default for Actor {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            orientation: [0., 0., 0., 1.],
            scale: 1.,
            first: 0,
            samples: 1,
            fps: 0.,
            phase: 0.,
            tint: [1.; 3],
            radius: 1.,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    pub position: Float3,
    pub radius: f32,
    pub power: Float3,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub min: Float3,
    pub max: Float3,
    pub albedo: Float3,
    pub emission: Float3,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tile {
    pub mip: u32,
    pub x: u32,
    pub y: u32,
}
impl Tile {
    fn decode(id: u32, side: u32) -> Self {
        let mut size = side;
        while id < (size * size - 1) / 3 {
            size /= 2;
        }
        let offset = id - (size * size - 1) / 3;
        Self {
            mip: side.ilog2() - size.ilog2(),
            x: offset % size,
            y: offset / size,
        }
    }
}
#[derive(Clone)]
pub struct VirtualTexture {
    /// Number of texels per tile. The full virtual edge is edge * side.
    pub edge: u32,
    /// Number of tiles per row of the sharpest mip, a power of two.
    pub side: u32,
    /// Includes the permanent root tile.
    pub slots: u32,
    pub uploads_per_frame: u32,
    /// RGBA8 sRGB pixels of the permanent coarsest mip.
    pub root: Vec<u8>,
}
impl VirtualTexture {
    // Keep the whole feedback histogram under 512 KiB even at 128² tiles.
    // A power of two lets fragments choose their stripe without division.
    fn feedback_lanes(&self) -> u32 {
        (65_536 / (self.side * self.side)).min(256)
    }
}
#[derive(Clone, Copy)]
pub struct Volume {
    pub origin: Float3,
    pub spacing: f32,
    pub size: [u32; 3],
    pub bounces: u32,
    pub reflectance: f32,
}
#[derive(Clone)]
pub struct Batch {
    /// Non-indexed triangles with eight influences per vertex.
    pub vertices: Vec<Vertex>,
    pub skin: Skin,
    pub capacity: u32,
    pub texture: VirtualTexture,
    pub volume: Volume,
}
#[derive(Clone, Default)]
pub struct Frame {
    pub seconds: f32,
    pub actors: Vec<Actor>,
    pub lights: Vec<PointLight>,
    pub solids: Vec<Solid>,
    pub ambient: Float3,
    pub indirect_gain: f32,
    /// Weight of the previous volume. Set to zero for a camera cut or teleport.
    pub history: f32,
}
impl Frame {
    pub fn translate(&mut self, delta: Float3) {
        for point in self
            .actors
            .iter_mut()
            .map(|a| &mut a.position)
            .chain(self.lights.iter_mut().map(|l| &mut l.position))
            .chain(
                self.solids
                    .iter_mut()
                    .flat_map(|s| [&mut s.min, &mut s.max]),
            )
        {
            for i in 0..3 {
                point[i] += delta[i];
            }
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Statistics {
    pub geometry_feedback: u64,
    pub geometry_requested: u64,
    pub geometry_page_uploads: u64,
    pub geometry_upload_bytes: u64,
    pub geometry_evictions: u64,
    pub geometry_failures: u64,
    pub geometry_fallback_instances: u32,
    pub geometry_visible_instances: u32,
    pub cluster_nodes: u32,
    pub cluster_selected: u32,
    pub cluster_mixed_instances: u32,
    pub cluster_missing_splits: u32,
    /// Speculative pages uploaded into otherwise idle slots.
    pub predicted_uploads: u64,
    /// Speculative pages still resident when first requested by the real view.
    pub predicted_hits: u64,
    pub predicted_reads: u64,
    pub predicted_read_hits: u64,
    pub geometry_resident_pages: u32,
    pub geometry_resident_levels: u32,
    pub geometry_pool_bytes: u64,
    pub geometry_loading: bool,
    pub geometry_error: Option<String>,
    pub device: String,
    pub draws: u64,
    pub uploads: u64,
    pub visible: u32,
    pub missing_pages: u32,
    /// GPU-selected requests still waiting on a provider or upload budget.
    pub pending_tiles: u32,
    pub tile_replans: u64,
    /// Total fragment taps that requested the tiles actually published.
    pub uploaded_taps: u64,
    pub feedback_batches: u64,
    pub failed_tiles: u64,
    pub atlas_bytes: u64,
    pub atlas_slots: u32,
    pub upload_deferrals: u64,
    pub last_error: Option<String>,
    pub cloth_steps: u64,
    pub probe_updates: u64,
    /// Number of final irradiance cells written, excluding scratch halos.
    pub updated_probe_cells: u64,
    pub level_updates: [u64; 4],
    pub grid_origins: [[f32; 4]; 4],
    /// Dispatches of the optional resident root-motion kernel.
    pub motion_dispatches: u64,
    /// Bytes of immutable per-slot wave data uploaded to the device.
    pub motion_bytes: u64,
    pub actor_uploads: u64,
    pub indexed_vertices: u32,
    pub index_bytes: u64,
    /// Additional position and skin matches across material and normal seams.
    pub shadow_vertices: u32,
    pub shadow_index_bytes: u64,
    pub sampled_poses: u32,
    pub shared_poses: u32,
    pub actor_bytes: u64,
    /// Additional row indices for sparse GPU writes, excluded from actor_bytes.
    pub actor_index_bytes: u64,
    pub material_uploads: u64,
    pub material_bytes: u64,
    pub layer_bytes: u64,
    pub material_index_uploads: u64,
    pub coarse_instances: u32,
    /// Asynchronous draw-bin feedback before fine meshlet rejection.
    pub visible_per_range: [u32; 32],
    /// Submitted color triangles, excluding shadow passes and padding.
    pub color_triangles: u64,
    pub lod_scale: f32,
    pub tested_meshlets: u32,
    /// Meshlets requiring exact, skinned bounds after the sphere test.
    pub refined_meshlets: u32,
    pub rejected_frustum: u32,
    pub rejected_hiz: u32,
    pub submitted_triangles: u32,
    /// Triangles routed through the ordered GPU index path. Micro samples
    /// are a subset and are shaded by the ordinary opaque pass.
    pub ordered_triangles: u32,
    pub micro_samples: u32,
    pub visible_meshlets: u32,
    pub meshlet_vertex_slots: u32,
    pub meshlet_unbinned_slots: u32,
    /// Physical reductions. A shared pyramid is charged to the first batch.
    pub depth_builds: u64,
    /// Physical compute dispatches for all depth intervals.
    pub depth_dispatches: u64,
    /// Recent GPU medians in ns, [tiled, single level], and completed comparisons.
    pub depth_profile_ns: [u64; 2],
    pub depth_profile_decisions: u64,
    pub viewport_depth_tests: u64,
    pub occupied_voxels: u32,
    pub view_triangles: u64,
    pub view_geometry_uploads: u64,
    pub live_particles: u32,
    pub voxel_updates: u64,
    /// Full-grid repairs with eight small proxy instances per workgroup.
    pub packed_voxel_updates: u64,
    /// Other batches contributing to this viewport's resolved light field.
    pub light_peers: usize,
    pub voxel_lod: u8,
    pub light_merges: u64,
    /// Actual occupancy passes, counted once on the group's first batch.
    pub light_merge_dispatches: u64,
    pub light_grid_updates: u64,
    pub rigid: bool,
    pub shadow_grid_updates: u64,
    /// Conservative angular shadow ranges generated for this batch.
    pub shadow_bound_updates: u64,
    /// Updates computed alongside a peer's shadow bounds in the same dispatch.
    pub shared_shadow_bounds: u64,
    pub shared_light_frames: u64,
    pub native_shadow_casters: u32,
    /// Host caster rows inspected when rebuilding dirty bounds.
    pub caster_rows_scanned: u64,
    /// Rebuilds of the GPU candidate list after caster membership changes.
    pub caster_list_uploads: u64,
    /// Completed recording of fine shadow views, sampled at the next prepare.
    pub virtual_shadow_draws: u64,
    /// Fine page selections informed by actual GPU receiver coverage.
    pub receiver_shadow_pages: u64,
    pub partial_voxel_updates: u64,
    pub cleared_voxel_cells: u64,
    pub cleared_voxel_tiles: u64,
    pub particle_steps: u64,
    /// Path used for the most recent particle update.
    pub parallel_particle_pack: bool,
    pub linear_particle_program: bool,
    pub passes: Vec<WorldPass>,
}
fn finite<const N: usize>(v: [f32; N]) -> bool {
    v.into_iter().all(f32::is_finite)
}
fn energy(v: Float3) -> bool {
    v.into_iter().all(|n| (0.0..=1e6).contains(&n))
}
fn quaternion(q: Quaternion) -> bool {
    (q.iter().map(|v| v * v).sum::<f32>() - 1.).abs() < 0.001
}
impl Batch {
    /// Validate a combined asset before registering any shard or GPU work.
    pub fn validate_scene(&self, scene: &GpuScene) -> Result<(), String> {
        self.validate()?;
        Catalog::build(self, scene.clone()).map(|_| ())
    }
    pub fn validate(&self) -> Result<(), String> {
        let vt = &self.texture;
        if !vt.side.is_power_of_two()
            || vt.side > 128
            || !(1..=1024).contains(&vt.edge)
            || !(2..=256).contains(&vt.slots)
            || !(1..=8).contains(&vt.uploads_per_frame)
            || vt.uploads_per_frame >= vt.slots
            || vt.root.len() != vt.edge as usize * vt.edge as usize * 4
            || u64::from(vt.edge).pow(2) * u64::from(vt.slots) * 4 > 256 * 1024 * 1024
        {
            return Err("invalid virtual texture or physical page budget".into());
        }
        let v = self.volume;
        if v.size.iter().any(|d| !(2..=128).contains(d))
            || !finite(v.origin)
            || !(0.001..=1e6).contains(&v.spacing)
            || !(0.0..=1.).contains(&v.reflectance)
            || !(1..=12).contains(&v.bounces)
        {
            return Err("invalid irradiance volume".into());
        }
        if !self.skin.valid()
            || !(1..=65535).contains(&self.capacity)
            || self.vertices.is_empty()
            || !self.vertices.len().is_multiple_of(3)
            || self.vertices.len() > 1_500_000
        {
            return Err("invalid skin palette or mesh dimensions".into());
        }
        self.validate_vertices(&self.vertices)
    }
    fn validate_vertices(&self, vertices: &[Vertex]) -> Result<(), String> {
        Self::validate_joints(vertices, self.skin.joints())
    }
    fn validate_joints(vertices: &[Vertex], joints: u32) -> Result<(), String> {
        if vertices.iter().any(|v| {
            !finite(v.position)
                || !finite(v.normal)
                || !finite(v.uv)
                || !finite(v.weights)
                || v.normal.iter().map(|x| x * x).sum::<f32>() < 1e-9
                || v.weights.iter().any(|&x| x < 0.)
                || (v.weights.iter().sum::<f32>() - 1.).abs() > 0.0001
                || v.bones.iter().any(|&i| i >= joints)
        }) {
            return Err("invalid skinned vertex".into());
        }
        Ok(())
    }
    fn moving(&self, a: &Actor) -> bool {
        a.fps != 0. && (a.samples > 1 || matches!(&self.skin, Skin::Gltf(_)))
    }
    fn validate_actor(&self, a: &Actor, seconds: f32) -> Result<(), String> {
        if !finite(a.position)
            || !quaternion(a.orientation)
            || !energy(a.tint)
            || !a.radius.is_finite()
            || a.radius <= 0.
            || !a.scale.is_finite()
            || a.scale <= 0.
            || !a.phase.is_finite()
            || !(seconds * a.fps + a.phase).is_finite()
            || a.samples == 0
            || u64::from(a.first) + u64::from(a.samples) > self.skin.samples() as u64
        {
            return Err("invalid instance pose or clip".into());
        }

        Ok(())
    }
    fn validate_frame(&self, f: &Frame) -> Result<(), String> {
        if !f.seconds.is_finite()
            || !energy(f.ambient)
            || !(0.0..=128.).contains(&f.indirect_gain)
            || !(0.0..1.).contains(&f.history)
            || f.lights.len() > 128
            || f.solids.len() > 128
            || f.actors.len() > self.capacity as usize
        {
            return Err("invalid world frame or capacity exceeded".into());
        }
        for a in &f.actors {
            self.validate_actor(a, f.seconds)?;
        }
        if f.lights.iter().any(|l| !l.valid())
            || f.solids.iter().any(|b| {
                !finite(b.min)
                    || !finite(b.max)
                    || !energy(b.emission)
                    || !b.albedo.iter().all(|c| (0.0..=1.).contains(c))
                    || (0..3).any(|i| b.min[i] >= b.max[i])
            })
        {
            return Err("invalid dynamic light or solid".into());
        }
        Ok(())
    }
}
type ReadTile = Box<dyn FnMut(Tile) -> Result<Option<Vec<u8>>, String>>;
struct State {
    batch: Batch,
    frame: Frame,
    load: ReadTile,
    catalog: Catalog,
    focus: Option<Float3>,
    bindings: Vec<Instance>,
    changes: Changes,
    picks: Vec<gpu::pick::Query>,
    gpu: Option<Resources>,
    stats: Statistics,
}
impl State {
    fn record_lights(&mut self, lights: &[PointLight]) {
        if self.frame.lights != lights {
            self.changes.lights = true;
            let mut area = self.changes.footprint;
            for i in 0..self.frame.lights.len().max(lights.len()) {
                let a = self.frame.lights.get(i);
                let b = lights.get(i);
                if a != b {
                    self.changes.light_bounds |=
                        a.map(|l| (l.position, l.radius)) != b.map(|l| (l.position, l.radius));
                    for light in a.into_iter().chain(b) {
                        area = Some(scene::Footprint::include(area, light));
                    }
                }
            }
            self.changes.footprint = area;
        }
    }
}
pub(super) struct Extension(Rc<RefCell<State>>, String);
/// Logical reservation at the declared capacity. Excludes driver padding,
/// render targets shared with the host, and temporary per-view attachments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldReservation {
    pub source_bytes: u64,
    pub buffer_bytes: u64,
    pub atlas_bytes: u64,
}
impl Catalog {
    fn visibility_scratch(&self, capacity: u32) -> u64 {
        graph::visibility_scratch(
            capacity,
            self.ranges.len(),
            if self.scene.meshlets {
                self.max_triangles.div_ceil(64)
            } else {
                0
            },
        )
    }
}

const PALETTE_STRIDE: u64 = 48;
fn pose_storage(batch: &Batch, cat: &Catalog) -> [u64; 2] {
    let joints = u64::from(batch.capacity) * u64::from(batch.skin.joints());
    let palette = if cat.rigid {
        PALETTE_STRIDE
    } else {
        joints * PALETTE_STRIDE
    };
    let local = if matches!(batch.skin, Skin::Gltf(_)) {
        joints * 64
    } else {
        0
    };
    [palette, local]
}

fn queue_poses(b: &Batch, cat: &Catalog) -> bool {
    !cat.rigid && b.capacity >= 2048 && (!matches!(b.skin, Skin::Gltf(_)) || b.skin.joints() >= 16)
}

const PARALLEL_ROWS: u32 = 16_384;
const PARALLEL_CLUSTERS: u32 = 16_384;
impl WorldReservation {
    fn calculate(b: &Batch, cat: &Catalog) -> Self {
        let cap = u64::from(b.capacity);
        let vt = &b.texture;
        let pages = u64::from((vt.side * vt.side * 4 - 1) / 3);
        let grids = b.volume.size.map(u64::from).iter().product::<u64>();
        let geometry = cat.vertices as u64 * VERTEX_BYTES
            + b.skin.payload_bytes()
            + (cat.palette.layers.len() + 1) as u64 * 64
            + cat.palette.surfaces.len() as u64 * 48
            + cat.palette.triangles.len() as u64 * 4;
        let [palette, local] = pose_storage(b, cat);
        let poses = palette + local;
        let clusters = if cat.scene.meshlets {
            cap * (20 * u64::from(cat.max_triangles.div_ceil(64)) + 16)
                + cat.ranges.len() as u64 * 20
        } else {
            0
        };
        let particles =
            u64::from(cat.count()) * 128 + if cat.count() > 0 { forces::BYTES } else { 0 };
        let layers = u64::from(cat.scene.light_levels);
        let pool = cat.stream.as_ref().map_or(0, |s| {
            let tables = s
                .tree
                .as_ref()
                .map_or(2 * (cat.ranges.len() as u64 + 1) * 4, |tree| {
                    // Node metadata, physical offsets, feedback and its readback.
                    let n = tree.nodes.len() as u64;
                    48 * n + 4 * n + 8 * (n + 5) + 16
                });
            let ordered = s
                .color_blocks(b.capacity)
                .filter(|_| vt.side == 1)
                .map_or(0, |n| super::render_world::triangles::bytes(n.into(), true));
            s.vertex_capacity() as u64 * VERTEX_BYTES + tables + ordered
        });
        let buffers = geometry
            + if cat.native_shadows { 4 * (cap + 1) } else { 0 }
            + cat.cloth.map_or(0, ClothGrid::bytes)
            + pool
            + if cat.indexed && !cat.scene.meshlets {
                cat.vertices as u64 * 4
            } else {
                0
            }
            + cat.depth_index_bytes()
            + cat.ranges.len() as u64 * 32
            + poses
            + if queue_poses(b, cat) { 4 * cap + 12 } else { 0 }
            + clusters
            + particles
            + cat.visibility_scratch(b.capacity)
            + cap * (128 + 4 * cat.ranges.len() as u64)
            + grids * (48 + layers * if cat.scene.voxelize { 20 } else { 16 })
            + if cat.light_group.is_some() {
                grids * layers * 4
            } else {
                0
            }
            + pages * 4 * (1 + u64::from(vt.feedback_lanes()))
            + u64::from(vt.slots) * 4
            + if cat.native_shadows {
                if cat.virtual_shadows {
                    cap * u64::from(cat.max_triangles.div_ceil(64)) * 12 + 32
                } else {
                    cat.ranges.len() as u64 * (cap * 4 + 32)
                }
            } else {
                0
            }
            + cat.shadow_storage(grids * 16)
            + gpu::LIGHT_GRID_BYTES
            + 24 * 1024
            + if cat.scene.voxelize { 70 * 1024 } else { 0 };
        let tracks = (cat.motion.len() + cat.segments.len()) as u64 * 64;
        WorldReservation {
            source_bytes: geometry
                + tracks
                + vt.root.len() as u64
                + cap * 128
                + particles
                + cat.stream.as_ref().map_or(0, |s| s.cpu_bytes() as u64),
            buffer_bytes: buffers + if tracks == 0 { 0 } else { cap * (80 + 64) },
            atlas_bytes: vt.root.len() as u64 * u64::from(vt.slots),
        }
    }
}

/// Device bounds that affect actor capacity, independent of frame content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchLimits {
    storage: u64,
    groups: u32,
}
impl BatchLimits {
    pub fn from_device(device: &wgpu::Device) -> Self {
        let limits = device.limits();
        Self {
            storage: limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size),
            groups: limits.max_compute_workgroups_per_dimension,
        }
    }
    fn fit(self, batch: &Batch, catalog: &Catalog) -> Result<u32, String> {
        let joints = u64::from(batch.skin.joints());
        let bindings = self.storage;
        let joint_stride = if matches!(batch.skin, Skin::Gltf(_)) {
            64
        } else {
            PALETTE_STRIDE
        };
        let mut limit = u64::from(self.groups.min(batch.capacity))
            .min(bindings / 80)
            .min(bindings / (joint_stride * joints))
            .min((bindings / (4 * catalog.ranges.len() as u64)).saturating_sub(1));
        if matches!(batch.skin, Skin::Gltf(_)) {
            limit = limit.min(u64::from(self.groups) * 64 / joints);
        }
        if catalog.scene.meshlets {
            let stride = u64::from(catalog.max_triangles.div_ceil(64));
            limit = limit.min(1_048_576 / stride).min(bindings / (16 * stride));
        }
        if limit == 0 {
            return Err("device cannot fit a single actor".into());
        }
        Ok(limit as u32)
    }
}
pub struct GpuWorld {
    state: Rc<RefCell<State>>,
    registration: SceneExtensionRegistration,
}
impl GpuWorld {
    /// Use one registration per independently moving viewport. The loader
    /// may enqueue async I/O and return None until the exact page is ready.
    pub fn register(
        name: &str,
        batch: Batch,
        load: impl FnMut(Tile) -> Option<Vec<u8>> + 'static,
    ) -> Result<Self, String> {
        let mut load = load;
        Self::register_stream(name, batch, move |tile| Ok(load(tile)))
    }
    /// A pending page uses its nearest resident ancestor. A failed page
    /// keeps the previous mapping and is suppressed until reset_stream.
    pub fn register_stream(
        name: &str,
        batch: Batch,
        load: impl FnMut(Tile) -> Result<Option<Vec<u8>>, String> + 'static,
    ) -> Result<Self, String> {
        Self::register_scene(
            name,
            batch,
            GpuScene {
                voxelize: false,
                ..Default::default()
            },
            load,
        )
    }
    /// The scene shares one atlas, palette, occupancy grid and lighting history.
    pub fn register_scene(
        name: &str,
        batch: Batch,
        scene: GpuScene,
        load: impl FnMut(Tile) -> Result<Option<Vec<u8>>, String> + 'static,
    ) -> Result<Self, String> {
        batch.validate()?;
        let catalog = Catalog::build(&batch, scene)?;
        let state = Rc::new(RefCell::new(State {
            batch,
            load: Box::new(load),
            frame: Frame::default(),
            catalog,
            focus: None,
            bindings: vec![],
            changes: Changes::default(),
            picks: vec![],
            gpu: None,
            stats: Default::default(),
        }));
        let registration =
            super::extensions::register_world(name, Extension(state.clone(), name.to_owned()))?;
        Ok(Self {
            state,
            registration,
        })
    }
    /// Register actors that contribute to occupancy as casters for the
    /// viewport's native shadow maps. Offscreen poses remain valid.
    pub fn set_native_shadows(&self, enabled: bool) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive world shadow configuration")?;
        if state.catalog.native_shadows != enabled {
            state.catalog.native_shadows = enabled;
            state.changes.geometry = true;
            drop(state);
            self.registration.invalidate();
        }
        Ok(())
    }
    /// Add sparse higher-resolution directional shadow pages near the
    /// lighting focus. The base map remains valid without resident details.
    /// Call before allocation, on a cluster stream with native casters.
    pub fn set_virtual_shadows(&self, enabled: bool) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive shadow configuration")?;
        if state.gpu.is_some()
            || enabled
                && (!state.catalog.native_shadows
                    || !state
                        .catalog
                        .stream
                        .as_ref()
                        .is_some_and(|s| s.tree.is_some()))
        {
            return Err(
                "configure virtual shadows on native clustered casters before allocation".into(),
            );
        }
        state.catalog.virtual_shadows = enabled;
        Ok(())
    }
    /// Select an authored shadow proxy without changing picking, shading or
    /// voxelization. Mesh chains shorter than the requested level clamp.
    pub fn set_shadow_lod(&self, level: u8) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive shadow edit")?;
        if !s
            .catalog
            .roots
            .iter()
            .any(|&i| i + u32::from(level) < s.catalog.ranges[i as usize][3])
        {
            return Err("unknown shadow level".into());
        }
        if s.catalog.stream.is_some() && s.catalog.shadow_lod != level {
            return Err("streaming uses pinned shadow meshes".into());
        }
        if s.catalog.shadow_lod != level {
            s.catalog.shadow_lod = level;
            s.changes.geometry = true;
            drop(s);
            self.registration.invalidate();
        }
        Ok(())
    }
    /// Select a fixed authored proxy for voxel occupancy before the first
    /// draw. Color, picking and native shadow meshes keep their own detail.
    /// Meshes with fewer levels clamp to their coarsest available geometry.
    pub fn set_voxel_lod(&self, level: u8) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive voxel LOD edit")?;
        if s.catalog.voxel_lod == level {
            return Ok(());
        }
        if s.catalog.stream.is_some() || s.gpu.is_some() || !s.catalog.scene.voxelize {
            return Err("configure voxel geometry before allocation on a voxel world".into());
        }
        let cat = &mut s.catalog;
        let mut available = false;
        let mut triangles = 0;
        for &root in &cat.roots {
            let end = cat.ranges[root as usize][3];
            let index = root + u32::from(level);
            available |= index < end;
            let range = cat.ranges[index.min(end - 1) as usize];
            triangles = triangles.max(range[1] / 3);
        }
        if !available {
            return Err("unknown voxel LOD".into());
        }
        cat.voxel_lod = level;
        cat.voxel_triangles = triangles;
        s.changes.damage.invalidate();
        drop(s);
        self.registration.invalidate();
        Ok(())
    }

    /// A translucent batch joins the native weighted pass. Use separate
    /// batches for solid and translucent geometry. Empty batches may be hidden
    /// by submitting no actors. Particles and Hi-Z occluders stay opaque.
    pub fn set_opacity(&self, opacity: f32) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive opacity edit")?;
        if !(0. < opacity && opacity <= 1.)
            || (opacity < 1.
                && (s.catalog.scene.particles.is_some() || !s.catalog.scene.occluders.is_empty()))
        {
            return Err(
                "expected opacity in (0,1] and separate opaque particles and occluders".into(),
            );
        }
        if s.catalog.opacity == opacity {
            return Ok(());
        }
        if (s.catalog.opacity < 1.) != (opacity < 1.) {
            let len = s.frame.actors.len();
            s.changes.mark(0..len);
            s.changes.damage.invalidate();
        }
        s.catalog.opacity = opacity;
        drop(s);
        self.registration.invalidate();
        Ok(())
    }

    /// Join a viewport-local set of voxel contributors. A matching grid and
    /// group name are required. Set before the first draw or after release.
    pub fn set_light_group(&self, name: Option<&str>) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive lighting edit")?;
        if name.is_none() && s.catalog.shadow_acceleration() {
            return Err("disable shadow acceleration before unlinking".into());
        }
        if s.catalog.light_group.as_deref() == name {
            return Ok(());
        }
        if s.gpu.is_some() || name.is_some_and(|n| n.trim().is_empty() || !s.catalog.scene.voxelize)
        {
            return Err(
                "light groups require an unallocated voxel world and a nonempty name".into(),
            );
        }
        s.catalog.light_group = name.map(str::to_owned);
        Ok(())
    }

    /// Scale only the projected radius used for LOD choice. Culling and
    /// voxel bounds continue to use the original conservative radius.
    pub fn set_lod_scale(&self, scale: f32) -> Result<(), String> {
        if !(0.125..=8.).contains(&scale) {
            return Err("invalid projected LOD scale".into());
        }
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive LOD change")?;
        if s.catalog.lod_scale != scale {
            s.catalog.lod_scale = scale;
            s.changes.geometry = true;
            drop(s);
            self.registration.invalidate();
        }
        Ok(())
    }
    /// Accumulate indirect illumination across frames. Reset to zero for a cut.
    pub fn set_indirect_history(&self, previous_weight: f32) -> Result<(), String> {
        if !(0.0..1.).contains(&previous_weight) {
            return Err("Invalid irradiance history weight".into());
        }
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive light history edit")?;
        if state.frame.history != previous_weight {
            state.frame.history = previous_weight;
            state.changes.integrate = true;
            drop(state);
            self.registration.invalidate();
        }
        Ok(())
    }
    /// Change shading and bend without rebuilding meshes or actor buffers.
    /// A linked cached shadow grid reserves one or four mask planes on mount.
    /// Choose the sample count before allocating its device buffers.
    pub fn set_surface_response(&self, value: SurfaceResponse) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive surface edit")?;
        let prior = state.catalog.response;
        if !value.valid() {
            return Err("Invalid surface response".into());
        }
        if state.gpu.is_some()
            && state.catalog.cache_shadows
            && (value.light_radius > 0.) != (prior.light_radius > 0.)
        {
            return Err("Configure the shadow sample count before allocation".into());
        }
        if value == prior {
            return Ok(());
        }
        state.changes.disk_radius |= prior.light_radius != value.light_radius;
        state.catalog.response = value;
        state.changes.geometry |= prior.wind_xz != value.wind_xz
            || prior.bend_height != value.bend_height
            || prior.wind_hz != value.wind_hz;
        state.changes.integrate |= prior.indirect_response != value.indirect_response
            || (state.catalog.shadow_acceleration() && prior.light_radius != value.light_radius);
        drop(state);
        self.registration.invalidate();
        Ok(())
    }
    /// Approximate local point-light visibility at probe centers within
    /// the innermost linked volume. The native shadow atlas is unaffected.
    pub fn set_probe_shadows(&self, enabled: bool) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive shadow grid edit")?;
        if s.gpu.is_some()
            || (enabled && (s.catalog.light_group.is_none() || s.catalog.shadow_bins > 0))
        {
            return Err(
                "configure probe shadows on a linked world without shadow bins before allocation"
                    .into(),
            );
        }
        s.catalog.cache_shadows = enabled;
        Ok(())
    }
    /// Precompute conservative visibility bounds per cube face of each
    /// point light. Ambiguous receivers still test every emitter sample.
    /// Select 4..=16 bins per axis, or zero to disable, before allocation.
    /// Requires a linked voxel world. Incompatible with probe approximations.
    pub fn set_shadow_bins(&self, side: u8) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive shadow bounds edit")?;
        if state.gpu.is_some()
            || (side != 0
                && (!(4..=16).contains(&side)
                    || state.catalog.light_group.is_none()
                    || state.catalog.scene.light_levels > 2
                    || state.catalog.cache_shadows))
        {
            return Err(
                "select 4 to 16 shadow bins on a linked one- or two-level volume before allocation"
                    .into(),
            );
        }
        state.catalog.shadow_bins = side;
        Ok(())
    }
    /// Select the conservative GPU light grid or the all-lights reference.
    pub fn set_light_grid(&self, enabled: bool) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive lighting change")?;
        if s.catalog.light_grid != enabled {
            s.catalog.light_grid = enabled;
            s.changes.integrate = true;
            s.changes.lights = true;
            s.changes.light_bounds = true;
            drop(s);
            self.registration.invalidate();
        }
        Ok(())
    }
    /// Permit compatible peers to share irradiance and shadow-bound work.
    pub fn set_light_reuse(&self, enabled: bool) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive lighting edit")?;
        s.catalog.reuse_lighting = enabled;
        Ok(())
    }
    /// Skip back faces for surfaces with outward, counter-clockwise winding.
    /// The same policy is used by GPU ray queries. Hi-Z occluders require
    /// the original two-sided depth contract.
    pub fn set_single_sided(&self, enabled: bool) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive culling edit")?;
        if enabled && !state.catalog.scene.occluders.is_empty() {
            return Err("Hi-Z occluders must be double sided".into());
        }
        if state.catalog.single_sided != enabled {
            state.catalog.single_sided = enabled;
            drop(state);
            self.registration.invalidate();
        }
        Ok(())
    }
    /// Permit a depth-only index for opaque native shadow passes. Configure
    /// before the first draw. The color index remains material-sensitive.
    pub fn set_shadow_vertex_reuse(&self, enabled: bool) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive shadow indexing edit")?;
        if state.gpu.is_some() {
            return Err("configure shadow indices before GPU allocation".into());
        }
        state.catalog.depth_indexed = enabled;
        Ok(())
    }

    /// The default indexed path reuses exact vertex and surface matches.
    /// Disable before the first draw for direct triangle comparisons.
    pub fn set_indexed(&self, enabled: bool) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive indexing edit")?;
        if state.gpu.is_some() {
            return Err("configure indices before GPU allocation".into());
        }
        if enabled && state.catalog.stream.is_some() {
            return Err("streamed geometry is triangle addressed".into());
        }
        state.catalog.indexed = enabled;
        Ok(())
    }
    pub fn reservation(&self) -> WorldReservation {
        let s = self.state.borrow();
        let b = &s.batch;
        let cat = &s.catalog;
        WorldReservation::calculate(b, cat)
    }
    pub fn validate_submission(&self, frame: &Frame, bindings: &[Instance]) -> Result<(), String> {
        let state = self
            .state
            .try_borrow()
            .map_err(|_| "recursive world validation")?;
        state.batch.validate_frame(frame)?;
        if frame.actors.len() != bindings.len()
            || bindings
                .iter()
                .any(|b| b.mesh as usize >= state.catalog.roots.len() || !energy(b.emission))
        {
            return Err("invalid GPU scene instance list".into());
        }
        Ok(())
    }
    /// Clamp a fresh shard to the actual adapter before admitting actor rows.
    pub fn fit_capacity(&self, limits: BatchLimits) -> Result<u32, String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive capacity edit")?;
        let fit = limits.fit(&state.batch, &state.catalog)?;
        if fit != state.batch.capacity {
            if state.gpu.is_some() || !state.frame.actors.is_empty() {
                return Err("cannot resize live batch".into());
            }
            state.batch.capacity = fit;
        }
        Ok(fit)
    }
    pub fn capacity(&self) -> u32 {
        self.state.borrow().batch.capacity
    }
    pub fn name(&self) -> &str {
        self.registration.name()
    }
    /// Check an extracted row before publishing a group of sparse changes.
    pub fn validate_instance(
        &self,
        actor: &Actor,
        binding: &Instance,
        seconds: f32,
    ) -> Result<(), String> {
        self.check_instance(actor, binding, seconds, false)
    }

    /// Sparse publication changes resident rows before advancing the clock.
    /// Preflight both sample times before publishing a multi-batch update.
    #[doc(hidden)]
    pub fn validate_resident_edit(
        &self,
        actor: &Actor,
        binding: &Instance,
        seconds: f32,
    ) -> Result<(), String> {
        self.check_instance(actor, binding, seconds, true)
    }

    fn check_instance(
        &self,
        actor: &Actor,
        binding: &Instance,
        seconds: f32,
        resident: bool,
    ) -> Result<(), String> {
        let state = self
            .state
            .try_borrow()
            .map_err(|_| "recursive world validation")?;
        if binding.mesh as usize >= state.catalog.roots.len() || !energy(binding.emission) {
            return Err("invalid GPU scene instance".into());
        }
        if resident && !(state.frame.seconds * actor.fps + actor.phase).is_finite() {
            return Err("invalid resident clip time".into());
        }
        state.batch.validate_actor(actor, seconds)
    }
    pub fn submit(&self, frame: Frame) -> Result<(), String> {
        let bindings = vec![Instance::default(); frame.actors.len()];
        self.submit_scene(frame, bindings)
    }
    /// Bind each transform to one mesh chain. Validate everything before publication.
    pub fn submit_scene(&self, frame: Frame, bindings: Vec<Instance>) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive GPU submit")?;
        state.batch.validate_frame(&frame)?;
        if bindings.len() != frame.actors.len()
            || bindings
                .iter()
                .any(|a| a.mesh as usize >= state.catalog.roots.len() || !energy(a.emission))
        {
            return Err("invalid GPU scene instance list".into());
        }
        let n = bindings.len();
        if state.bindings.len() != n {
            state.changes.geometry = true;
            state.changes.integrate = true;
            for i in n..state.bindings.len() {
                let (a, b) = (state.frame.actors[i], state.bindings[i]);
                state.changes.damage.actor(a, b);
            }
        }
        let mut animated = 0;
        let mut animated_voxels = 0;
        let mut emitters = 0;
        let mut dirty = None;
        for (i, (actor, binding)) in frame.actors.iter().zip(&bindings).enumerate() {
            let moving = state.batch.moving(actor);
            animated += usize::from(moving);
            animated_voxels += usize::from(moving && binding.voxelize);
            emitters += usize::from(binding.voxelize && binding.emission != [0.; 3]);
            if state.frame.actors.get(i) != Some(actor) || state.bindings.get(i) != Some(binding) {
                if let Some(&old) = state.bindings.get(i) {
                    let previous = state.frame.actors[i];
                    state.changes.damage.actor(previous, old);
                }
                state.changes.damage.actor(*actor, *binding);
                dirty.get_or_insert(i);
            } else if let Some(start) = dirty.take() {
                state.changes.mark(start..i);
            }
        }
        if let Some(start) = dirty {
            state.changes.mark(start..n);
        }
        state.changes.animated = animated;
        state.changes.animated_voxels = animated_voxels;
        state.changes.emitters = emitters;
        if state.frame.solids != frame.solids {
            state.changes.integrate = true;
            state.changes.lights = true;
        }
        state.record_lights(&frame.lights);
        // Explicit submissions advance temporal history, even if the light
        // buffers are unchanged. A reset must integrate once at weight zero.
        state.changes.integrate |= frame.history != 0. || frame.history != state.frame.history;
        state.frame = frame;
        state.bindings = bindings;
        drop(state);
        self.registration.invalidate();
        Ok(())
    }
    /// Replace point lights without cloning, revalidating or traversing any
    /// actor rows. A failed edit preserves the last valid lighting state.
    pub fn set_lights(&self, lights: &[PointLight]) -> Result<(), String> {
        if lights.len() > 128 || lights.iter().any(|l| !l.valid()) {
            return Err("invalid dynamic lights".into());
        }
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive lighting change")?;
        if state.frame.lights == lights {
            return Ok(());
        }
        state.record_lights(lights);
        state.frame.lights.clear();
        state.frame.lights.extend_from_slice(lights);
        state.changes.integrate |= state.frame.history != 0.;
        drop(state);
        self.registration.invalidate();
        Ok(())
    }
    /// Resize only the tail of a dense instance table. Retained rows keep
    /// their device addresses. Validation precedes all damage bookkeeping.
    pub fn replace_tail(&self, retain: usize, tail: &[(Actor, Instance)]) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive GPU tail update")?;
        let old = s.frame.actors.len();
        if retain > old || retain.saturating_add(tail.len()) > s.batch.capacity as usize {
            return Err("invalid actor tail length".into());
        }
        for (a, b) in tail {
            if b.mesh as usize >= s.catalog.roots.len() || !energy(b.emission) {
                return Err("invalid actor binding".into());
            }
            s.batch.validate_actor(a, s.frame.seconds)?;
        }
        if retain == old && tail.is_empty() {
            return Ok(());
        }
        for i in retain..old {
            let a = s.frame.actors[i];
            let b = s.bindings[i];
            let moving = s.batch.moving(&a);
            s.changes.animated -= usize::from(moving);
            s.changes.animated_voxels -= usize::from(moving && b.voxelize);
            s.changes.emitters -= usize::from(b.voxelize && b.emission != [0.; 3]);
            s.changes.damage.actor(a, b);
        }
        s.frame.actors.truncate(retain);
        s.bindings.truncate(retain);
        for &(a, b) in tail {
            let moving = s.batch.moving(&a);
            s.changes.animated += usize::from(moving);
            s.changes.animated_voxels += usize::from(moving && b.voxelize);
            s.changes.emitters += usize::from(b.voxelize && b.emission != [0.; 3]);
            s.changes.damage.actor(a, b);
            s.frame.actors.push(a);
            s.bindings.push(b);
        }
        s.changes.mark(retain..retain + tail.len());
        s.changes.geometry = true;
        s.changes.integrate = true;
        drop(s);
        self.registration.invalidate();
        Ok(())
    }
    /// CPU-side mirror count for incremental residency preflight.
    pub fn actor_count(&self) -> usize {
        self.state.borrow().frame.actors.len()
    }

    /// Moving a particle simulation requires its own integration policy.
    pub fn supports_origin_shift(&self) -> bool {
        self.state.borrow().catalog.scene.particles.is_none()
    }
    /// Shift actor coordinates without uploading the resident table again.
    /// Refresh the storage anchor periodically to bound float cancellation.
    pub fn shift_origin(&self, delta: Float3) -> Result<(), String> {
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive origin shift")?;
        if s.catalog.scene.particles.is_some()
            || !finite(delta)
            || delta.iter().any(|v| v.abs() > 1_048_576.)
        {
            return Err("unsupported GPU origin shift".into());
        }
        if delta == [0.; 3] {
            return Ok(());
        }
        s.frame.translate(delta);
        if let Some(f) = &mut s.focus {
            for i in 0..3 {
                f[i] += delta[i];
            }
        }
        for i in 0..3 {
            s.changes.actor_offset[i] += delta[i];
        }
        if s.changes.actor_offset.iter().any(|v| v.abs() >= 8192.) {
            s.changes.actor_offset = [0.; 3];
            let n = s.frame.actors.len();
            s.changes.mark(0..n);
        }
        s.changes.lights = true;
        s.changes.light_bounds = true;
        s.changes.geometry = true;
        s.changes.integrate = true;
        s.changes.damage.invalidate();
        drop(s);
        self.registration.invalidate();
        Ok(())
    }
    /// Change a single resident slot, coalescing adjacent writes at the next draw.
    pub fn update_actor(
        &self,
        index: usize,
        actor: Actor,
        binding: Instance,
    ) -> Result<(), String> {
        self.update_actors(&[(index, actor, binding)]).map(|_| ())
    }

    /// Atomically apply a sorted, sparse set of resident actor updates. All
    /// indices, mesh references and transforms are checked before mutation.
    /// Each changed slot contributes both its old and new lighting bounds,
    /// but the renderer is invalidated just once for the whole batch.
    pub fn update_actors(&self, edits: &[(usize, Actor, Instance)]) -> Result<usize, String> {
        if edits.is_empty() {
            return Ok(0);
        }
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive GPU update")?;
        let mut previous = None;
        for &(index, ref actor, ref binding) in edits {
            if previous.is_some_and(|last| last >= index) {
                return Err("Actor updates require increasing, unique slots".into());
            }
            if index >= s.bindings.len()
                || binding.mesh as usize >= s.catalog.roots.len()
                || !energy(binding.emission)
            {
                return Err("invalid actor slot".into());
            }
            s.batch.validate_actor(actor, s.frame.seconds)?;
            previous = Some(index);
        }
        let mut count = 0;
        let mut span = 0..0;
        for &(index, actor, binding) in edits {
            if s.frame.actors[index] == actor && s.bindings[index] == binding {
                continue;
            }
            let was_moving = s.batch.moving(&s.frame.actors[index]);
            let moving = s.batch.moving(&actor);
            let previous = s.bindings[index];
            s.changes.emitters -= usize::from(previous.voxelize && previous.emission != [0.; 3]);
            s.changes.emitters += usize::from(binding.voxelize && binding.emission != [0.; 3]);
            s.changes.animated -= usize::from(was_moving);
            s.changes.animated += usize::from(moving);
            s.changes.animated_voxels -= usize::from(was_moving && previous.voxelize);
            s.changes.animated_voxels += usize::from(moving && binding.voxelize);
            let old = s.frame.actors[index];
            s.changes.damage.actor(old, previous);
            s.changes.damage.actor(actor, binding);
            s.frame.actors[index] = actor;
            s.bindings[index] = binding;
            if span.end != index {
                if !span.is_empty() {
                    s.changes.mark(span);
                }
                span = index..index;
            }
            span.end = index + 1;
            count += 1;
        }
        if !span.is_empty() {
            s.changes.mark(span);
        }
        drop(s);
        if count != 0 {
            self.registration.invalidate();
        }
        Ok(count)
    }
    /// Quantize playback for distant LODs that do not contribute to occupancy.
    /// Zero keeps continuous playback. The camera's nearest LOD always runs at
    /// full rate. Equal poses can share matrices even with this option disabled.
    pub fn set_coarse_animation_hz(&self, hz: u32) -> Result<(), String> {
        if hz > 240 {
            return Err("expected an animation rate between 0 and 240".into());
        }
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive animation update")?;
        if state.catalog.coarse_hz == hz {
            return Ok(());
        }
        state.catalog.coarse_hz = hz;
        state.changes.geometry = true;
        drop(state);
        self.registration.invalidate();
        Ok(())
    }
    /// Force a full occupancy rebuild on the next draw. Useful for validating
    /// a stream or refreshing externally replaced geometry.
    pub fn invalidate_voxels(&self) -> Result<(), String> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive occupancy invalidation")?;
        state.changes.damage.invalidate();
        drop(state);
        self.registration.invalidate();
        Ok(())
    }

    /// Change just the GPU clock. Static actor and clip buffers remain resident.
    pub fn set_time(&self, seconds: f32) -> Result<(), String> {
        if !seconds.is_finite() {
            return Err("invalid clock".into());
        }
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive GPU clock update")?;
        if state.frame.seconds == seconds {
            return Ok(());
        }
        let refresh = !state.catalog.motion.is_empty()
            || !state.catalog.segments.is_empty()
            || state.changes.animated > 0
            || state.catalog.response.windy()
            || state.catalog.scene.particles.is_some();
        state.frame.seconds = seconds;
        if !refresh {
            return Ok(());
        }
        drop(state);
        self.registration.invalidate();
        Ok(())
    }
    /// Override automatic camera tracking, for example to follow a player
    /// rather than a detached spectator. None restores the configured policy.
    pub fn focus_lighting(&self, focus: Option<Float3>) -> Result<(), String> {
        if focus.is_some_and(|p| !finite(p)) {
            return Err("nonfinite lighting focus".into());
        }
        let mut s = self
            .state
            .try_borrow_mut()
            .map_err(|_| "recursive lighting focus")?;
        if s.focus != focus {
            s.focus = focus;
            drop(s);
            self.registration.invalidate();
        }
        Ok(())
    }
    /// Release device allocations, including the shared renderer budget lease.
    /// A subsequent draw re-creates resources from the current scene.
    pub fn release_gpu(&self) {
        let mut state = self.state.borrow_mut();
        state.gpu = None;
        state.stats.atlas_slots = 0;
        state.stats.atlas_bytes = 0;
        state.stats.index_bytes = 0;
        state.stats.shadow_index_bytes = 0;
        state.stats.shadow_vertices = 0;
        state.stats.indexed_vertices = 0;
        state.stats.geometry_loading = false;
        state.stats.geometry_resident_pages = 0;
        state.stats.geometry_resident_levels = 0;
        state.stats.geometry_pool_bytes = 0;
        state.stats.geometry_fallback_instances = 0;
        state.stats.geometry_visible_instances = 0;
        state.stats.geometry_error = None;
        state.stats.virtual_shadow_draws = 0;
        state.stats.receiver_shadow_pages = 0;
        state.stats.cluster_nodes = 0;
        state.stats.cluster_selected = 0;
        state.stats.cluster_mixed_instances = 0;
        state.stats.cluster_missing_splits = 0;
        drop(state);
        self.registration.invalidate();
    }

    /// Clear failed page suppression and old tile mappings without dropping
    /// animation state, particle simulation or lighting history.
    pub fn reset_stream(&self) {
        let mut state = self.state.borrow_mut();
        if let Some(gpu) = &mut state.gpu {
            gpu.reset_pages = true;
        }
        state.stats.last_error = None;
        state.stats.geometry_error = None;
        drop(state);
        self.registration.invalidate();
    }
    pub fn statistics(&self) -> Statistics {
        self.state.borrow().stats.clone()
    }
}
impl SceneRenderExtension for Extension {
    fn stage(&self) -> SceneExtensionStage {
        SceneExtensionStage::PreColor
    }
    fn prepare(&self, ctx: SceneExtensionPrepare<'_>) -> Result<(), String> {
        let mut state = self
            .0
            .try_borrow_mut()
            .map_err(|_| "recursive world prepare")?;
        let State {
            batch,
            frame,
            load,
            catalog,
            focus,
            bindings,
            changes,
            picks,
            gpu,
            stats,
        } = &mut *state;
        let result = (|| {
            if catalog.opacity < 1. && !ctx.allow_world_alpha {
                return Err("translucent GPU batches need a depth-tested viewport with weighted transparency".into());
            }
            if gpu
                .as_ref()
                .is_none_or(|g| &g.device != ctx.device || !g.lease.matches(ctx.world_textures))
            {
                *gpu = None;
                stats.atlas_bytes = 0;
                stats.atlas_slots = 0;
                let Some(lease) = ctx
                    .world_textures
                    .reserve(Rc::as_ptr(&self.0) as usize as u64, &batch.texture)?
                else {
                    stats.upload_deferrals += 1;
                    ctx.frame.request_redraw();
                    return Ok(());
                };
                let resources = Resources::new(ctx.device, ctx.queue, batch, catalog, lease)?;
                stats.atlas_bytes = resources.lease.size();
                stats.atlas_slots = resources.lease.slots;
                *gpu = Some(resources);
                stats.last_error = None;
                stats.device = ctx.device.adapter_info().name;
            }
            *ctx.world_alpha = catalog.opacity < 1.;
            if catalog.cluster_occlusion == ClusterOcclusion::Viewport
                && ctx.single_sample
                && ctx.frame.size != [1, 1]
                && !ctx.world_depth.iter().any(|m| Rc::ptr_eq(&m.0, &self.0))
            {
                ctx.world_depth.push(DepthBatch(self.0.clone()));
            }
            if catalog.light_group.is_some() {
                ctx.world_lighting
                    .push(Participant(self.1.clone(), self.0.clone()));
            }
            gpu.as_mut()
                .ok_or("world GPU initialization failed")?
                .prepare(
                    ctx,
                    gpu::Inputs {
                        batch,
                        frame,
                        catalog,
                        focus: *focus,
                        bindings,
                        picks,
                        changes,
                    },
                    load,
                    stats,
                )
        })();
        if result.is_ok() && gpu.is_some() {
            changes.committed();
        }
        if let Err(e) = &result {
            picks.clear();
            stats.last_error = Some(e.clone())
        }
        result
    }
}

impl Extension {
    pub(super) fn record_color(&self, ctx: WorldColor<'_, '_>) -> Result<(), String> {
        let mut state = self
            .0
            .try_borrow_mut()
            .map_err(|_| "recursive world render")?;
        let State {
            gpu,
            stats,
            catalog,
            ..
        } = &mut *state;
        let Some(resources) = gpu.as_mut() else {
            return Ok(());
        };
        resources.draw(ctx, catalog.opacity < 1., catalog.single_sided)?;
        stats.draws += 1;
        Ok(())
    }
}

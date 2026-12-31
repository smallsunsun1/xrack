//! World-space top-level BVH and cached mesh-space leaves. All traversal
//! runs in the shader. Native and portable paths share instance and face IDs.
mod path_maps;
mod path_mips;
mod path_tangents;
mod reuse;
mod sah;
use super::{native, skin};
use std::{collections::HashMap, rc::Rc};
use wgpu::{self as w, util::DeviceExt};
use xrack_runtime::scene3d::{SceneCamera, SceneObject};

type V = [f32; 3];
type Rows = [[f32; 4]; 3];
#[cfg(test)]
type Face = ([V; 3], [f32; 4]);
const FACE_BYTES: u64 = 64;
const COMPUTE_FACES: u64 = 800_000;
const QUERY_FACE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OBJECTS: usize = 32768;

// Hardware queries use the packed face buffer directly. The compute path
// also builds its own traversal tree, so keep its lower residency limit.
// Allocate only the admitted triangles, never the entire budget up front.
fn face_capacity(limits: &w::Limits, query: bool) -> usize {
    let budget = if query {
        QUERY_FACE_BYTES
    } else {
        COMPUTE_FACES * FACE_BYTES
    };
    let bytes = budget
        .min(limits.max_storage_buffer_binding_size)
        .min(limits.max_buffer_size);
    (bytes / FACE_BYTES) as usize
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn inverse(m: Rows) -> Option<Rows> {
    let [a, b, c] = m.map(|[x, y, z, _]| [x, y, z]);
    let det = dot(a, cross(b, c));
    if !det.is_finite() || det.abs() < 1e-16 {
        return None;
    }
    let cols = [cross(b, c), cross(c, a), cross(a, b)];
    let t = m.map(|r| r[3]);
    let rows: Rows = std::array::from_fn(|i| {
        let q = cols.map(|v| v[i] / det);
        [q[0], q[1], q[2], -dot(q, t)]
    });
    rows.iter().flatten().all(|x| x.is_finite()).then_some(rows)
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    lo: V,
    hi: V,
}
impl Bounds {
    fn empty() -> Self {
        Self {
            lo: [f32::INFINITY; 3],
            hi: [f32::NEG_INFINITY; 3],
        }
    }
    fn add(&mut self, p: V) {
        for (i, x) in p.into_iter().enumerate() {
            self.lo[i] = self.lo[i].min(x);
            self.hi[i] = self.hi[i].max(x);
        }
    }
    fn center(self, axis: usize) -> f32 {
        (self.lo[axis] + self.hi[axis]) * 0.5
    }
}
trait Bounded {
    fn bounds(&self) -> Bounds;
}
impl<T> Bounded for ([V; 3], T) {
    fn bounds(&self) -> Bounds {
        let mut b = Bounds::empty();
        for p in self.0 {
            b.add(p);
        }
        b
    }
}
#[derive(Clone, Copy)]
struct Node {
    bounds: Bounds,
    start: u32,
    count: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    Median,
    SurfaceArea,
}

fn median<T: Bounded>(items: &mut [T], all: Bounds) -> usize {
    let span = |i: usize| all.hi[i] - all.lo[i];
    let mut axis = 0;
    for i in 1..3 {
        if span(i) > span(axis) {
            axis = i;
        }
    }
    let mid = items.len() / 2;
    items.select_nth_unstable_by(mid, |a, b| {
        a.bounds().center(axis).total_cmp(&b.bounds().center(axis))
    });
    mid
}

// Preorder with escape links. A miss skips the entire subtree without a GPU stack.
fn build<T: Bounded>(items: &mut [T], base: u32, nodes: &mut Vec<Node>, split: Split) {
    let mut all = Bounds::empty();
    for item in items.iter() {
        let b = item.bounds();
        all.add(b.lo);
        all.add(b.hi);
    }
    let index = nodes.len();
    nodes.push(Node {
        bounds: all,
        start: base,
        count: items.len() as u32,
    });
    let mid = match split {
        Split::Median if items.len() > 4 => median(items, all),
        Split::SurfaceArea if items.len() > 3 => {
            sah::split(items, all).unwrap_or_else(|| median(items, all))
        }
        _ => return,
    };
    let (left, right) = items.split_at_mut(mid);
    build(left, base, nodes, split);
    build(right, base + mid as u32, nodes, split);
    nodes[index].start = nodes.len() as u32;
    nodes[index].count = 0;
}
impl Bounded for (usize, Bounds) {
    fn bounds(&self) -> Bounds {
        self.1
    }
}
#[derive(Default, Clone)]
struct Hierarchy {
    order: Vec<usize>,
    nodes: Vec<Node>,
    age: u8,
    dirty: Vec<bool>,
}
impl Hierarchy {
    // Keep leaf membership while the triangle or instance count is stable.
    // A periodic rebuild limits degradation after large pose changes.
    fn arrange<T: Bounded + Clone>(
        &mut self,
        items: &mut [T],
        allow: bool,
        previous: Option<&[T]>,
        split: Split,
    ) -> bool {
        if items.is_empty() {
            *self = Self::default();
            return false;
        }
        let reuse = allow && self.order.len() == items.len() && self.age < 32;
        if !reuse {
            let mut keyed: Vec<_> = items
                .iter()
                .enumerate()
                .map(|(i, v)| (i, v.bounds()))
                .collect();
            self.nodes.clear();
            build(&mut keyed, 0, &mut self.nodes, split);
            self.order = keyed.into_iter().map(|(i, _)| i).collect();
            self.age = 0;
        }
        let source = items.to_vec();
        for (v, &idx) in items.iter_mut().zip(&self.order) {
            v.clone_from(&source[idx]);
        }
        self.dirty.clear();
        if reuse {
            self.dirty.resize(self.nodes.len(), false);
            self.age += 1;
            let old = previous.filter(|old| old.len() == items.len());
            // Both children have already been refitted in reverse preorder.
            for i in (0..self.nodes.len()).rev() {
                let node = self.nodes[i];
                let mut b = Bounds::empty();
                if node.count != 0 {
                    let span = node.start as usize..(node.start + node.count) as usize;
                    if old.is_some_and(|old| {
                        span.clone().all(|slot| {
                            let source_row = self.order[slot];
                            old[source_row].bounds() == items[slot].bounds()
                        })
                    }) {
                        continue;
                    }
                    for v in &items[span] {
                        let a = v.bounds();
                        b.add(a.lo);
                        b.add(a.hi);
                    }
                } else {
                    let left = self.nodes[i + 1];
                    let right = if left.count == 0 {
                        left.start as usize
                    } else {
                        i + 2
                    };
                    if !self.dirty[i + 1] && !self.dirty[right] {
                        continue;
                    }
                    let right = self.nodes[right];
                    b = left.bounds;
                    b.add(right.bounds.lo);
                    b.add(right.bounds.hi);
                }
                if node.bounds != b {
                    self.dirty[i] = true;
                    self.nodes[i].bounds = b;
                }
            }
        }
        reuse
    }
}
// Bound driver calls on scattered edits. Never overwrite the shared BLAS tail.
fn dirty_ranges(mask: &[bool]) -> Vec<std::ops::Range<usize>> {
    let mut spans: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, _) in mask.iter().enumerate().filter(|(_, v)| **v) {
        let full = spans.len() == 16;
        if let Some(last) = spans.last_mut()
            && (full || i <= last.end + 2)
        {
            last.end = i + 1;
        } else {
            spans.push(i..i + 1);
        }
    }
    spans
}

fn words(out: &mut Vec<u8>, v: impl IntoIterator<Item = u32>) {
    out.extend(v.into_iter().flat_map(u32::to_le_bytes));
}
pub(super) fn floats(out: &mut Vec<u8>, v: impl IntoIterator<Item = f32>) {
    words(out, v.into_iter().map(f32::to_bits));
}
fn append_nodes(out: &mut Vec<u8>, nodes: &[Node], base: u32, leaves: u32) {
    for n in nodes {
        floats(out, n.bounds.lo);
        words(out, [n.start + if n.count == 0 { base } else { leaves }]);
        floats(out, n.bounds.hi);
        words(out, [n.count]);
    }
}
pub(super) fn storage(d: &w::Device, label: &'static str, data: &[u8]) -> w::Buffer {
    d.create_buffer_init(&w::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage: w::BufferUsages::STORAGE,
    })
}
struct Mesh {
    source: SceneObject,
    // Cache a ready-to-upload surface table so one changed pose does not
    // re-encode the geometry of every static mesh in the world.
    packed: Option<w::Buffer>,
    pose: Option<skin::Pose>,
    count: usize,
    hierarchy: Hierarchy,
    blas: Option<w::Blas>,
}

impl Mesh {
    fn matches(&self, o: &SceneObject) -> bool {
        self.source.mesh == o.mesh
            && self.source.skin_palette() == o.skin_palette()
            && self.source.morph_weights() == o.morph_weights()
    }
    fn new(
        d: &w::Device,
        e: &mut w::CommandEncoder,
        o: &SceneObject,
        query: bool,
        previous: Option<&Mesh>,
    ) -> Self {
        let path = super::path::enabled();
        let rigid = o.skin_palette().is_none()
            && o.morph_weights().is_none()
            && o.mesh.model_blend().is_none();
        let smooth = path && rigid;
        let mut indices = o.ray_sections(path).flat_map(|(range, _)| range.step_by(3));
        let mut faces: Vec<_> = o
            .ray_section_triangles(path)
            .map(|(p, m)| {
                let (c, mut emission) = super::path::material(m);
                if path {
                    let first = if smooth { indices.next() } else { None };
                    for (i, channel) in emission.iter_mut().enumerate() {
                        let normal = first
                            .and_then(|v| o.mesh.vertices().get(v + i))
                            .map(|v| v.normal);
                        *channel = super::path::vertex_data(*channel, normal);
                    }
                }
                (p, (c, emission))
            })
            .filter(|(p, (c, e))| p.iter().flatten().chain(c).chain(e).all(|v| v.is_finite()))
            .collect();
        let mut hierarchy = previous.map(|m| m.hierarchy.clone()).unwrap_or_default();
        let blas = if faces.is_empty() {
            None
        } else if query {
            let mut bytes = Vec::with_capacity(faces.len() * 36);
            for (points, _) in &faces {
                floats(&mut bytes, points.iter().flatten().copied());
            }
            Some(native::triangles(d, e, &bytes))
        } else {
            // The static tree is built once and shared by all rigid instances.
            // Keep cheap median builds for poses and small meshes.
            let config = super::settings();
            let split = if rigid && faces.len() >= 128 && config.static_sah {
                Split::SurfaceArea
            } else {
                Split::Median
            };
            hierarchy.arrange(&mut faces, config.refit, None, split);
            None
        };
        let count = faces.len();
        let mut packed = Vec::with_capacity(count * FACE_BYTES as usize);
        for (tri, (c, emission)) in faces {
            for ([x, y, z], radiance) in tri.into_iter().zip(emission) {
                floats(&mut packed, [x, y, z, radiance]);
            }
            floats(&mut packed, c);
        }
        Self {
            source: o.clone(),
            packed: (!packed.is_empty()).then(|| {
                d.create_buffer_init(&w::util::BufferInitDescriptor {
                    label: Some("Ray rigid faces"),
                    contents: &packed,
                    usage: w::BufferUsages::COPY_SRC,
                })
            }),
            pose: None,
            count,
            hierarchy,
            blas,
        }
    }
}
#[derive(Clone, PartialEq)]
struct Instance {
    mesh: usize,
    world: Rows,
    local: Rows,
    lo: V,
    hi: V,
    color: V,
    mask: u8,
    lighting_index: u16,
}
fn world_bounds(object: &SceneObject) -> Bounds {
    let mut b = Bounds::empty();
    for corner in object.bounds_corners() {
        b.add(corner);
    }
    b
}
impl Bounded for Instance {
    fn bounds(&self) -> Bounds {
        Bounds {
            lo: self.lo,
            hi: self.hi,
        }
    }
}

#[derive(Default)]
pub(super) struct Scene {
    meshes: Vec<Rc<Mesh>>,
    // A masked slot must retain its original BLAS. Keeping the pose here
    // also lets a new character with the same rig reclaim it safely.
    idle: Vec<(Rc<Mesh>, u8)>,
    pub top_slots: usize,
    instances: Vec<Instance>,
    pub gpu: Option<Buffers>,
    pub rebuilt: usize,
    pub changed: bool,
    pub layer_edit: bool,
    pub triangles: usize,
    pub dropped: usize,
    pub skinned: usize,
    pub reused_poses: usize,
    pub morph_poses: usize,
    pub refits: usize,
    pub top_refit: bool,
    pub tree_upload_bytes: u64,
    pub updated_nodes: u64,
    hierarchy: Hierarchy,
    skin: skin::Pipeline,
    #[cfg(target_vendor = "apple")]
    metal: super::metal::Refits,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    vulkan: super::vulkan::Refits,
}
pub(super) struct Buffers {
    pub top: Option<w::Tlas>,
    top_deps: Vec<w::Blas>,
    pub faces: w::Buffer,
    pub path_maps: Option<w::Buffer>,
    pub shading: super::path::Shading,
    pub tissue: bool,
    pub fibers: bool,
    pub rows: w::Buffer,
    pub tree: w::Buffer,
    pub roots: u32,
}
fn instance_slots<T: Eq + std::hash::Hash>(old: &[T], new: &[T]) -> Option<Vec<usize>> {
    if old.len() < new.len() {
        return None;
    }
    if old == new {
        return Some((0..new.len()).collect());
    }
    let mut indices = HashMap::<&T, Vec<usize>>::new();
    for (slot, item) in old.iter().enumerate().rev() {
        indices.entry(item).or_default().push(slot);
    }
    new.iter().map(|key| indices.get_mut(key)?.pop()).collect()
}
// Preserve high-water marks per BLAS, including duplicates. A refit is
// legal only when the whole physical table retains its original handles.
fn plan_slots<T: Clone + Eq + std::hash::Hash>(
    old: &[T],
    current: &[T],
    dormant: &[T],
    capacity: usize,
) -> (Vec<T>, Vec<usize>, bool) {
    let limit = capacity.min(current.len() + current.len().div_ceil(2).min(256));
    let mut counts = HashMap::new();
    for key in current {
        *counts.entry(key).or_insert(0usize) += 1;
    }
    let mut deps = current.to_vec();
    for key in dormant {
        if deps.len() == limit {
            break;
        }
        if !counts.contains_key(key) {
            deps.push(key.clone());
            counts.insert(key, 1);
        }
    }
    if old.len() <= limit
        && old.iter().all(|key| counts.contains_key(key))
        && let Some(map) = instance_slots(old, current)
    {
        return (old.to_vec(), map, true);
    }
    // Keep enough room for bursts without reserving a second copy of
    // every single-use BLAS. Never evict a live slot to make space.
    for key in old {
        if deps.len() == limit {
            break;
        }
        if let Some(count) = counts.get_mut(key) {
            if *count == 0 {
                deps.push(key.clone());
            } else {
                *count -= 1;
            }
        }
    }
    (deps, (0..current.len()).collect(), false)
}
pub(super) fn masked(blas: &w::Blas) -> w::TlasInstance {
    w::TlasInstance::new(blas, [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.], 0, 0)
}

// The normal path records builds and copies before their consumers on
// the view encoder. A separate encoder is needed for raw backend updates
// and for the diagnostic readback that runs before the view is submitted.
// Dropping a view also drops its unsubmitted geometry (see views::Slots).
struct GeometryCommands<'a> {
    device: &'a w::Device,
    frame: &'a mut w::CommandEncoder,
    separate: bool,
    pending: Option<w::CommandEncoder>,
}

impl GeometryCommands<'_> {
    fn encoder(&mut self) -> &mut w::CommandEncoder {
        if !self.separate {
            return self.frame;
        }
        self.pending.get_or_insert_with(|| {
            self.device
                .create_command_encoder(&w::CommandEncoderDescriptor {
                    label: Some("Ray geometry preparation"),
                })
        })
    }

    fn submit_pending(&mut self, queue: &w::Queue) {
        if let Some(cmd) = self.pending.take() {
            queue.submit([cmd.finish()]);
        }
    }
}

impl Scene {
    pub fn visible_instances(&self) -> impl Iterator<Item = (&SceneObject, Rows, V)> {
        self.instances
            .iter()
            .map(|i| (&self.meshes[i.mesh].source, i.world, i.color))
    }
    pub fn count(&self) -> usize {
        self.instances.len()
    }
    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }
    pub fn sync(
        &mut self,
        d: &w::Device,
        queue: &w::Queue,
        frame: &mut w::CommandEncoder,
        objects: &[SceneObject],
        camera: SceneCamera,
        range: f32,
    ) -> bool {
        let query = d.features().contains(w::Features::EXPERIMENTAL_RAY_QUERY);
        let limits = d.limits();
        let max_instances = if query {
            MAX_OBJECTS.min(limits.max_tlas_instance_count as usize)
        } else {
            MAX_OBJECTS
        };
        let max_faces = face_capacity(&limits, query);
        self.rebuilt = 0;
        self.skinned = 0;
        self.reused_poses = 0;
        self.morph_poses = 0;
        self.refits = 0;
        self.top_refit = false;
        self.tree_upload_bytes = 0;
        self.updated_nodes = 0;
        let mut jobs = Vec::<skin::Job>::new();
        self.changed = true;
        self.layer_edit = false;
        self.triangles = 0;
        self.dropped = 0;
        let mut meshes: Vec<Rc<Mesh>> = Vec::new();
        let mut instances = Vec::new();
        let mut cache: HashMap<usize, Vec<Rc<Mesh>>> = HashMap::new();
        let key = |o: &SceneObject| o.mesh.vertices().as_ptr() as usize;
        for m in self.meshes.iter().chain(self.idle.iter().map(|(m, _)| m)) {
            cache.entry(key(&m.source)).or_default().push(m.clone());
        }
        let mut slots = HashMap::new();
        let eye = camera.eye_position();
        let mut candidates = Vec::new();
        for o in objects {
            if o.layers & camera.layer_mask() == 0
                || o.opacity() < 0.999
                || (!o.mesh.has_opaque_parts()
                    && !(super::path::enabled() && o.mesh.transmission_blur().is_some()))
            {
                continue;
            }
            let Bounds { lo, hi } = world_bounds(o);
            if !lo.iter().chain(&hi).all(|v| v.is_finite()) || (0..3).any(|i| lo[i] > hi[i]) {
                continue;
            }
            let delta: V = std::array::from_fn(|i| eye[i] - eye[i].clamp(lo[i], hi[i]));
            let distance = dot(delta, delta);
            if distance > range * range {
                self.dropped += 1;
                continue;
            }
            candidates.push((o, lo, hi, distance));
        }
        if candidates.len() > max_instances
            || candidates
                .iter()
                .map(|(o, ..)| o.mesh.vertices().len() / 3)
                .sum::<usize>()
                > max_faces
        {
            candidates.sort_by(|a, b| a.3.total_cmp(&b.3));
        }
        // Never update a slot still needed by an unchanged instance later in the frame.
        let mut reserved = std::collections::HashSet::new();
        for (o, ..) in &candidates {
            if let Some(m) = cache
                .get(&key(o))
                .and_then(|v| v.iter().find(|m| m.matches(o)))
            {
                reserved.insert(Rc::as_ptr(m));
            }
        }
        let mut spares: HashMap<usize, Vec<_>> = HashMap::new();
        for old in self.meshes.iter().chain(self.idle.iter().map(|(m, _)| m)) {
            if old.pose.is_some() && !reserved.contains(&Rc::as_ptr(old)) {
                spares
                    .entry(key(&old.source))
                    .or_default()
                    .push(old.clone());
            }
        }
        let separate = cfg!(target_vendor = "apple") || super::settings().verify_skin;
        // A Vulkan in-place update can only use a spare pose from an
        // earlier submission. Initial skinning and rigid meshes stay inline.
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let separate = separate || (!spares.is_empty() && self.vulkan.enabled(d));
        let mut commands = GeometryCommands {
            device: d,
            frame,
            separate,
            pending: None,
        };
        for (o, lo, hi, _) in candidates {
            if instances.len() >= max_instances {
                self.dropped += 1;
                continue;
            }
            let world = o.transform_rows();
            let Some(local) = inverse(world) else {
                continue;
            };
            let list = cache.entry(key(o)).or_default();
            let mesh = if let Some(m) = list.iter().find(|m| m.matches(o)) {
                m.clone()
            } else if query
                && o.skin_palette().is_none()
                && o.morph_weights().is_none()
                && o.mesh.model_blend().is_none()
                && let Some(next) = list.iter().find_map(|m| m.rebind_rigid(o))
            {
                let next = Rc::new(next);
                list.push(next.clone());
                next
            } else {
                let len = o.mesh.vertices().len() / 3;
                if self.triangles + len > max_faces
                    || query && len > limits.max_blas_primitive_count as usize
                {
                    self.dropped += 1;
                    continue;
                }
                let job = if query
                    && o.skin_palette().is_some()
                    && o.mesh.model_blend().is_none()
                    && super::settings().gpu_skin
                {
                    let input = list
                        .iter()
                        .find(|m| m.pose.is_some() && reuse::same_inputs(&m.source, o))
                        .and_then(|m| m.pose.as_ref())
                        .map(|p| p.input.clone())
                        .or_else(|| skin::BindPose::new(d, o));
                    input.and_then(|input| {
                        let prior = spares.get_mut(&key(o)).and_then(|pool| {
                            let idx = pool.iter().position(|m| reuse::same_inputs(&m.source, o))?;
                            pool.swap_remove(idx).pose.clone()
                        });
                        skin::Job::new(d, queue, input, o, prior.as_ref())
                    })
                } else {
                    None
                };
                let m = if let Some(job) = job {
                    let pose = job.pose.clone();
                    self.skinned += 1;
                    self.reused_poses += usize::from(job.update);
                    self.morph_poses += usize::from(o.morph_weights().is_some());
                    jobs.push(job);
                    Rc::new(Mesh {
                        source: o.clone(),
                        count: pose.input.count,
                        packed: Some(pose.surface.clone()),
                        blas: Some(pose.blas.clone()),
                        hierarchy: Default::default(),
                        pose: Some(pose),
                    })
                } else {
                    let old = if query {
                        None
                    } else {
                        list.iter()
                            .find(|m| m.source.mesh == o.mesh)
                            .map(Rc::as_ref)
                    };
                    let next = Mesh::new(d, commands.encoder(), o, query, old);
                    if next.hierarchy.age != 0 {
                        self.refits += 1;
                    } else {
                        self.rebuilt += 1;
                    }
                    Rc::new(next)
                };
                list.push(m.clone());
                m
            };
            if mesh.count == 0 {
                continue;
            }
            let ptr = Rc::as_ptr(&mesh);
            let slot = if let Some(&slot) = slots.get(&ptr) {
                slot
            } else {
                if self.triangles + mesh.count > max_faces {
                    self.dropped += 1;
                    continue;
                }
                self.triangles += mesh.count;
                slots.insert(ptr, meshes.len());
                meshes.push(mesh);
                meshes.len() - 1
            };
            let mask = u8::from(o.casts_shadow) | (u8::from(o.casts_reflections) << 1) | 4;
            instances.push(Instance {
                mesh: slot,
                world,
                local,
                lo,
                hi,
                mask,
                lighting_index: o.lighting_index(),
                color: std::array::from_fn(|i| {
                    (o.color.0.to_be_bytes()[i] as f32 / 255.).powf(2.2)
                }),
            });
        }
        let same = meshes.len() == self.meshes.len()
            && self
                .meshes
                .iter()
                .zip(&meshes)
                .all(|(a, b)| Rc::ptr_eq(a, b));
        if instances.is_empty() {
            self.instances.clear();
            self.meshes.clear();
            self.idle.clear();
            self.top_slots = 0;
            self.gpu = None;
            return false;
        }
        let unchanged = same && self.instances == instances;
        if unchanged && self.idle.iter().all(|(_, age)| *age < 32) {
            // On Metal a previously submitted TLAS can return only misses
            // on later frames of a static view. Refresh its existing slots
            // without reuploading meshes or resetting the radiance history.
            #[cfg(target_vendor = "apple")]
            if let Some(top) = self.gpu.as_ref().and_then(|gpu| gpu.top.as_ref()) {
                let mut cmd = d.create_command_encoder(&w::CommandEncoderDescriptor {
                    label: Some("Refresh retained Metal TLAS"),
                });
                cmd.build_acceleration_structures([], [top]);
                queue.submit([cmd.finish()]);
            }
            for (_, age) in &mut self.idle {
                *age += 1;
            }
            self.changed = false;
            return true;
        }
        self.changed = !unchanged;
        let remapped_layers = same
            && self.gpu.as_ref().is_some_and(|g| {
                let f = g.shading.features();
                f.clearcoat || f.anisotropy || f.sheen || f.iridescence
            });
        if self.changed
            && (!same || remapped_layers)
            && super::path::enabled()
            && self.instances.len() == instances.len()
        {
            // Match source rows before BVH ordering. Mesh slots can merge
            // or split when a material override is added or removed.
            self.layer_edit = self.instances.iter().zip(&instances).any(|(a, b)| {
                let before = &self.meshes[a.mesh];
                let after = &meshes[b.mesh];
                a.lighting_index == b.lighting_index
                    && !Rc::ptr_eq(before, after)
                    && path_maps::layer_edit(&before.source, &after.source)
            });
        }
        let mut ordered = instances.clone();
        if !query {
            self.top_refit = self.hierarchy.arrange(
                &mut ordered,
                super::settings().refit,
                Some(&self.instances),
                Split::Median,
            );
        }
        let roots = self.hierarchy.nodes.len() as u32;
        // The renderer resets this scene on a second view in the same
        // submission. Only a previous, submitted tree may be updated.
        let reuse_tree = (!query && same && self.top_refit)
            .then(|| self.gpu.as_ref())
            .flatten()
            .filter(|b| b.roots == roots && b.top.is_none())
            .map(|b| b.tree.clone());
        let mut tree = Vec::new();
        if reuse_tree.is_none() && !query {
            append_nodes(&mut tree, &self.hierarchy.nodes, 0, 0);
        }
        let mut offsets = Vec::with_capacity(meshes.len());
        let mut base = 0;
        let mut next = roots;
        for m in &meshes {
            let start = next;
            if !query && reuse_tree.is_none() {
                append_nodes(&mut tree, &m.hierarchy.nodes, start, base);
            }
            next += m.hierarchy.nodes.len() as u32;
            offsets.push([base, start, next]);
            base += m.count as u32;
        }
        // Reordering the host list must not change the referenced BLAS of
        // any live TLAS slot. The custom index still addresses the new row.
        let current: Vec<_> = ordered
            .iter()
            .filter_map(|o| meshes[o.mesh].blas.clone())
            .collect();
        let pool = query
            && cfg!(target_vendor = "apple")
            && super::settings().refit
            && super::settings().stable_slots;
        let mut idle = Vec::new();
        let mut dormant = Vec::new();
        if pool {
            let mut occupied: std::collections::HashSet<_> = current.iter().cloned().collect();
            let mut budget = max_faces.saturating_sub(self.triangles).min(96_000);
            let previous = self
                .meshes
                .iter()
                .map(|m| (m, 0u8))
                .chain(self.idle.iter().map(|(m, n)| (m, *n)));
            for (mesh, age) in previous {
                let Some(blas) = mesh.blas.as_ref() else {
                    continue;
                };
                if age >= 32 || mesh.count > budget || !occupied.insert(blas.clone()) {
                    continue;
                }
                budget -= mesh.count;
                dormant.push(blas.clone());
                idle.push((mesh.clone(), age + 1));
                if idle.len() >= 48.min(current.len().div_ceil(2)) {
                    break;
                }
            }
        }
        let old = self.gpu.as_ref().map_or(&[][..], |b| b.top_deps.as_slice());
        let (top_deps, slots, reuse) = if pool {
            plan_slots(old, &current, &dormant, max_instances)
        } else if query
            && super::settings().refit
            && old.len() == current.len()
            && let Some(order) = instance_slots(old, &current)
        {
            (old.to_vec(), order, true)
        } else {
            let map = (0..current.len()).collect();
            (current, map, false)
        };
        self.top_slots = top_deps.len();
        let mut top = if reuse {
            self.gpu.as_mut().and_then(|b| b.top.take())
        } else {
            None
        };
        let reuse = top.is_some();
        if query && !reuse {
            top = Some(native::instances(d, top_deps.len() as u32));
        }
        if pool && let Some(t) = &mut top {
            // Refit keeps each vacant slot at its last transform. Moving it
            // to the origin would expand parent bounds even with a zero mask.
            for (i, blas) in top_deps.iter().enumerate() {
                if let Some(instance) = &mut t[i] {
                    instance.mask = 0;
                    instance.custom_data = 0;
                } else {
                    t[i] = Some(masked(blas));
                }
            }
        }
        self.idle = idle;
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let mut vulkan_update = None;
        if !jobs.is_empty() {
            let cmd = commands.encoder();
            self.skin.record(d, cmd, &jobs);
            #[cfg(not(target_vendor = "apple"))]
            {
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                if separate
                    && let Some(batch) = self.vulkan.prepare(d, cmd, &jobs)
                    && let Some(prefix) = commands.pending.take()
                {
                    self.refits = batch.count();
                    vulkan_update = Some((batch, prefix.finish()));
                }
                if self.refits < jobs.len() {
                    let remaining = jobs.iter();
                    #[cfg(all(
                        target_arch = "x86_64",
                        any(target_os = "windows", target_os = "linux")
                    ))]
                    let remaining = remaining.filter(|j| self.refits == 0 || !j.refittable());
                    native::build_batch(
                        commands.encoder(),
                        remaining.map(|j| {
                            (
                                &j.pose.blas,
                                &j.pose.vertices,
                                j.pose.input.count as u32 * 3,
                            )
                        }),
                    );
                }
            }
            #[cfg(target_vendor = "apple")]
            {
                for job in jobs.iter().filter(|j| !j.update) {
                    native::build_dynamic(
                        cmd,
                        &job.pose.blas,
                        &job.pose.vertices,
                        job.pose.input.count as u32 * 3,
                    );
                }
            }
        }
        // Metal's raw refit encoders must run after the skinning submission.
        // Other backends keep skin, BLAS, TLAS and face copies together.
        #[cfg(target_vendor = "apple")]
        {
            commands.submit_pending(queue);
            if jobs.iter().any(|j| j.update) {
                if super::settings().refit && self.metal.update(d, queue, &jobs) {
                    self.refits = jobs.iter().filter(|j| j.update).count();
                } else {
                    let cmd = commands.encoder();
                    native::build_batch(
                        cmd,
                        jobs.iter().filter(|j| j.update).map(|j| {
                            (
                                &j.pose.blas,
                                &j.pose.vertices,
                                j.pose.input.count as u32 * 3,
                            )
                        }),
                    );
                }
            }
        }
        if query {
            self.rebuilt += self.skinned - self.refits;
        }
        let mut rows = Vec::new();
        for (i, o) in ordered.iter().enumerate() {
            floats(&mut rows, o.local.into_iter().flatten());
            floats(&mut rows, o.color);
            floats(&mut rows, [f32::from(o.lighting_index)]);
            words(&mut rows, offsets[o.mesh]);
            words(&mut rows, [o.mask as u32]);
            if let (Some(t), Some(b)) = (&mut top, &meshes[o.mesh].blas) {
                let slot = slots[i];
                t[slot] = Some(w::TlasInstance::new(
                    b,
                    std::array::from_fn(|j| o.world[j / 4][j % 4]),
                    i as u32,
                    o.mask,
                ));
            }
        }
        if let Some(t) = &mut top {
            #[cfg(target_vendor = "apple")]
            if reuse && commands.pending.is_none() && super::settings().refit {
                self.top_refit = self.metal.top(d, queue, t, &top_deps);
            }
            if !self.top_refit {
                commands.encoder().build_acceleration_structures([], [&*t]);
            }
        }
        let reuse_faces = self
            .gpu
            .as_ref()
            .is_some_and(|b| b.faces.size() == base as u64 * FACE_BYTES);
        let faces = self.gpu.as_ref().filter(|_| reuse_faces).map_or_else(
            || {
                d.create_buffer(&w::BufferDescriptor {
                    label: Some("Ray triangles"),
                    size: base as u64 * FACE_BYTES,
                    usage: w::BufferUsages::COPY_DST | w::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            },
            |b| b.faces.clone(),
        );
        let mut old_offset = 0;
        for (slot, m) in meshes.iter().enumerate() {
            let offset = offsets[slot][0];
            let old = self.meshes.get(slot);
            // A mutable pose writes its existing buffer on every update.
            let unchanged = old.is_some_and(|o| {
                Rc::ptr_eq(o, m) || o.pose.is_none() && m.pose.is_none() && o.packed == m.packed
            });
            if !(reuse_faces && old_offset == offset && unchanged)
                && let Some(data) = &m.packed
            {
                commands.encoder().copy_buffer_to_buffer(
                    data,
                    0,
                    &faces,
                    offset as u64 * FACE_BYTES,
                    m.count as u64 * FACE_BYTES,
                );
            }
            old_offset += old.map_or(0, |mesh| mesh.count as u32);
        }
        // A raw update is ordered between the tracked pose writes and
        // the normal TLAS build. Its resources stay alive through completion.
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        if let Some((batch, prefix)) = vulkan_update {
            let tail = commands.pending.take().map(w::CommandEncoder::finish);
            batch.submit(queue, prefix, tail);
        }
        commands.submit_pending(queue);
        let tree = if query {
            faces.clone()
        } else if let Some(old) = reuse_tree {
            let nodes = &self.hierarchy.nodes;
            let dirty = &self.hierarchy.dirty;
            self.updated_nodes = dirty.iter().filter(|x| **x).count() as u64;
            for span in dirty_ranges(dirty) {
                tree.clear();
                let offset = span.start as u64 * 32;
                append_nodes(&mut tree, &nodes[span], 0, 0);
                queue.write_buffer(&old, offset, &tree);
                self.tree_upload_bytes += tree.len() as u64;
            }
            old
        } else {
            self.tree_upload_bytes = tree.len() as u64;
            self.updated_nodes = u64::from(roots);
            d.create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("Ray BVH"),
                contents: &tree,
                usage: w::BufferUsages::STORAGE | w::BufferUsages::COPY_DST,
            })
        };
        let path_maps = if !super::path::enabled() {
            None
        } else if reuse_faces
            && meshes.len() == self.meshes.len()
            && meshes.iter().zip(&self.meshes).all(|(a, b)| {
                Rc::ptr_eq(a, b)
                    || (a.count == b.count
                        && path_maps::compatible(&a.source, &b.source)
                        && a.hierarchy.order == b.hierarchy.order)
            })
        {
            // A new skeleton pose changes positions, not the UV stream.
            self.gpu
                .as_ref()
                .and_then(|g| Some((g.path_maps.clone()?, g.shading.features())))
        } else {
            path_maps::upload(d, &meshes, base as usize)
        };
        let shading = if super::path::enabled() {
            let materials = meshes
                .iter()
                .flat_map(|m| m.source.mesh.materials())
                .filter_map(|m| m.pbr.as_ref())
                .map(|p| (p.transmission.as_ref().map_or(0., |t| t.factor), p.emissive));
            super::path::Shading::classify(
                materials,
                path_maps.as_ref().map(|(_, features)| *features),
            )
        } else {
            super::path::Shading::Surface {
                opaque: false,
                features: Default::default(),
            }
        };
        let (tissue, fibers) = if super::path::enabled() {
            meshes
                .iter()
                .flat_map(|m| m.source.mesh.materials())
                .map(|m| {
                    let (skin, hair) = m.shader.as_ref().map_or((false, false), |shader| {
                        xrack_runtime::material_shader::MaterialHooks::optical_profiles(
                            &shader.source,
                        )
                    });
                    let word = path_maps::scattering(m).map_or(0., |p| p[3]);
                    (skin || word < 0., hair || word > 0.)
                })
                .fold((false, false), |(a, b), (skin, hair)| {
                    (a || skin, b || hair)
                })
        } else {
            (false, false)
        };
        let path_maps = path_maps.map(|(buffer, _)| buffer);
        self.gpu = Some(Buffers {
            shading,
            tissue,
            fibers,
            path_maps,
            top,
            top_deps,
            faces,
            tree,
            roots,
            rows: storage(d, "Ray instances", &rows),
        });
        if super::settings().verify_skin && self.skinned > 0 {
            if let Err(err) = verify_poses(d, queue, &meshes) {
                eprintln!("Ray pose verification failed: {err}");
            }
        }
        self.meshes = meshes;
        self.instances = instances;
        true
    }
}

// Diagnostics only. This intentionally waits for the queue and must be
// excluded from any benchmark. Compare positions before ray traversal.
fn verify_poses(
    d: &w::Device,
    q: &w::Queue,
    meshes: &[Rc<Mesh>],
) -> Result<(), Box<dyn std::error::Error>> {
    let size: u64 = meshes
        .iter()
        .filter_map(|m| m.pose.as_ref())
        .map(|p| p.vertices.size())
        .sum();
    if size == 0 {
        return Ok(());
    }
    let dst = d.create_buffer(&w::BufferDescriptor {
        label: Some("Ray pose verification"),
        size,
        usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut cmd = d.create_command_encoder(&Default::default());
    let mut offset = 0;
    for pose in meshes.iter().filter_map(|m| m.pose.as_ref()) {
        let bytes = pose.vertices.size();
        cmd.copy_buffer_to_buffer(&pose.vertices, 0, &dst, offset, bytes);
        offset += bytes;
    }
    q.submit([cmd.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    dst.slice(..).map_async(w::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    d.poll(w::PollType::wait_indefinitely())?;
    rx.recv()??;
    let data = dst.slice(..).get_mapped_range()?;
    let mut vertices = data.as_chunks::<16>().0.iter();
    let mut worst = 0f32;
    let mut outside = 0;
    for m in meshes.iter().filter(|m| m.pose.is_some()) {
        for (points, _) in m.source.ray_section_triangles(super::path::enabled()) {
            for point in points {
                let vertex = vertices.next().ok_or("Missing skinned vertex")?;
                for (bytes, x) in vertex.as_chunks::<4>().0.iter().zip(point) {
                    let error = (f32::from_le_bytes(*bytes) - x).abs();
                    if !error.is_finite() {
                        return Err("Non-finite vertex".into());
                    }
                    worst = worst.max(error);
                    outside += usize::from(error > 1e-4 * (1. + x.abs()));
                }
            }
        }
    }
    if vertices.next().is_some() {
        return Err("Unexpected skinned vertex".into());
    }
    eprintln!(
        "XRack ray pose audit vertices={} max_error={worst} outside_tolerance={outside}",
        size / 16
    );
    if outside != 0 {
        return Err("GPU pose differs from CPU".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_faces_fit_the_backend_and_both_buffer_limits() {
        let mut limits = w::Limits {
            max_storage_buffer_binding_size: 128 << 20,
            max_buffer_size: 256 << 20,
            ..Default::default()
        };
        assert_eq!(face_capacity(&limits, false), 800_000);
        assert_eq!(face_capacity(&limits, true), 1_048_576);
        limits.max_storage_buffer_binding_size = 900_000 * FACE_BYTES + 63;
        assert_eq!(face_capacity(&limits, true), 900_000);
        assert_eq!(face_capacity(&limits, false), 800_000);
        limits.max_buffer_size = 400_000 * FACE_BYTES + 17;
        assert_eq!(face_capacity(&limits, true), 400_000);
        assert_eq!(face_capacity(&limits, false), 400_000);
        limits.max_storage_buffer_binding_size = FACE_BYTES - 1;
        assert_eq!(face_capacity(&limits, true), 0);
    }

    #[test]
    fn tlas_preserves_blas_references_across_reordering() {
        assert_eq!(instance_slots(&[1, 2, 1], &[2, 1, 1]), Some(vec![1, 0, 2]));
        assert_eq!(instance_slots(&[1, 2, 1], &[2, 2, 1]), None);
        assert_eq!(instance_slots(&[1, 1], &[1]), Some(vec![0]));
    }

    #[test]
    fn slots_survive_deletion_reinsertion_and_expiry() {
        let old = [1, 2, 3, 3];
        let (deps, order, reuse) = plan_slots(&old, &[3, 1, 3], &[2], 8);
        assert!(reuse);
        assert_eq!(deps, old);
        assert_eq!(order, vec![2, 0, 3]);
        assert!(plan_slots(&deps, &[2, 3, 1, 3], &[], 8).2);
        assert!(!plan_slots(&deps, &[1, 3, 3], &[], 8).2);
        let (deps, slots, reused) = plan_slots(&old, &[4, 1, 3], &[2], 3);
        assert!(!reused);
        assert_eq!(deps, [4, 1, 3]);
        assert_eq!(slots, [0, 1, 2]);
    }

    #[test]
    fn tlas_bounds_follow_translated_geometry() {
        let object = SceneObject::cuboid(
            "translated",
            [41., -7., 13.],
            [1., 2., 4.],
            [0., 45., 0.],
            xrack_runtime::Color(0xffffffff),
        )
        .unwrap();
        let b = world_bounds(&object);
        assert!(b.lo[0] > 35. && b.hi[1] < 0.);
        for (tri, _) in object.ray_triangles() {
            for v in tri {
                for (i, [a, b1, c, t]) in object.transform_rows().into_iter().enumerate() {
                    let x = dot([a, b1, c], v) + t;
                    assert!(x >= b.lo[i] - 1e-4 && x <= b.hi[i] + 1e-4);
                }
            }
        }
    }

    #[test]
    fn nonuniform_mirrored_inverse() {
        let w = [[0., 0., 2., 7.], [0., 3., 0., -5.], [4., 0., 0., 9.]];
        let local = inverse(w).unwrap();
        let p = [1., 2., -3.];
        let transform = |m: Rows, p: V| m.map(|[a, b, c, t]| dot([a, b, c], p) + t);
        assert_eq!(transform(local, transform(w, p)), p);
        assert!(inverse([[0.; 4]; 3]).is_none());
    }
    #[test]
    fn sparse_refit_updates_only_changed_leaves_and_ancestors() {
        let data: Vec<Face> = (0..1024).map(|i| ([[i as f32; 3]; 3], [0.; 4])).collect();
        let mut h = Hierarchy::default();
        h.arrange(&mut data.clone(), true, None, Split::Median);
        let mut moved = data.clone();
        moved[0].0[1][0] = -20.;
        let mut full = h.clone();
        full.arrange(&mut moved.clone(), true, None, Split::Median);
        h.arrange(&mut moved.clone(), true, Some(&data), Split::Median);
        assert!(h.dirty[0] && h.dirty.iter().filter(|x| **x).count() < 20);
        assert!(
            h.nodes
                .iter()
                .zip(&full.nodes)
                .all(|(a, b)| a.bounds == b.bounds)
        );
        h.arrange(&mut moved.clone(), true, Some(&moved), Split::Median);
        assert!(dirty_ranges(&h.dirty).is_empty());
        let scattered: Vec<_> = (0..500).map(|n| n % 5 == 0).collect();
        let ranges = dirty_ranges(&scattered);
        assert!(
            ranges.len() <= 16
                && (0..500)
                    .step_by(5)
                    .all(|i| ranges.iter().any(|r| r.contains(&i)))
        );
    }

    #[test]
    fn refit_preserves_escape_links_and_follows_moving_leaves() {
        let mut h = Hierarchy::default();
        let mut objects: Vec<Face> = (0..47)
            .rev()
            .map(|i| ([[i as f32; 3]; 3], [0.; 4]))
            .collect();
        let mut moved = objects.clone();
        assert!(!h.arrange(&mut objects, true, None, Split::Median));
        let links: Vec<_> = h.nodes.iter().map(|n| (n.count, n.start)).collect();
        moved[5].0[1] = [-86., 37., 101.];
        assert!(h.arrange(&mut moved, true, None, Split::Median));
        assert_eq!(h.nodes[0].bounds.lo[0], -86.);
        assert_eq!(h.nodes[0].bounds.hi[2], 101.);
        assert_eq!(
            links,
            h.nodes
                .iter()
                .map(|n| (n.count, n.start))
                .collect::<Vec<_>>()
        );
        moved.pop();
        assert!(!h.arrange(&mut moved, true, None, Split::Median));
    }
    #[test]
    fn escapes_and_leaf_coverage() {
        let mut items: Vec<Face> = (0..51)
            .rev()
            .map(|i| ([[i as f32; 3]; 3], [0.; 4]))
            .collect();
        let mut nodes = vec![];
        build(&mut items, 0, &mut nodes, Split::Median);
        let mut n = 0;
        for (i, node) in nodes.iter().enumerate() {
            if node.count == 0 {
                assert!(node.start as usize > i && node.start as usize <= nodes.len());
            } else {
                assert_eq!(node.start, n);
                n += node.count;
            }
        }
        assert_eq!(n, 51);
        assert_eq!(nodes[0].start as usize, nodes.len());
    }
}

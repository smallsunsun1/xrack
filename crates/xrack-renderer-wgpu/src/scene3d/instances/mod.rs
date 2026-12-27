use std::{
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
    sync::{Arc, OnceLock, Weak},
};

use xrack_runtime::{
    Color, ImageIdentity,
    scene_effect::CaptureRenderables,
    scene3d::{
        MAX_MESH_INSTANCES, MAX_PARTICLES, Mesh3D, MeshBlendMode, MeshData, MeshDepthDraw,
        MeshTopology, MeshVertexStreams, SceneCamera, SceneGeometry, SceneObject, SceneVisibility,
        VisibilityIndex,
    },
};

use super::{INSTANCE_STRIDE, SceneUploads, append_floats, buffer, orthographic_indices::Bounds};

type InstanceGpu<'a> = (
    &'a wgpu::Device,
    &'a wgpu::Queue,
    &'a mut wgpu::CommandEncoder,
    &'a mut SceneUploads,
);

mod indirect;
mod interpolation;
pub(super) mod materials;
mod opaque;
pub(super) use opaque::BatchView;
mod parent;
pub(super) use parent::TableDraw;
pub(crate) mod pick;
mod sparse;
pub(super) fn batch_materials() -> bool {
    indirect::policy() != indirect::Policy::Off
}

const MAX_RETAINED_SETS: usize = 4;
const MAX_PATCH_RANGES: usize = 8;
pub(super) const INSTANCE_DATA_STRIDE: u64 = size_of::<[f32; 4]>() as u64;

trait InstanceStreamRow: Copy + PartialEq {
    const STRIDE: u64;
    fn pack(self, bytes: &mut Vec<u8>);
}

impl InstanceStreamRow for [f32; 4] {
    const STRIDE: u64 = INSTANCE_DATA_STRIDE;
    fn pack(self, bytes: &mut Vec<u8>) {
        append_floats(bytes, self);
    }
}

pub(super) struct InstanceData {
    pub buffer: wgpu::Buffer,
    rows: Vec<[f32; 4]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Upload {
    Unchanged,
    New,
    Patched,
    Rewritten,
}

impl Upload {
    fn overwrites_cached_rows(self) -> bool {
        matches!(self, Self::Patched | Self::Rewritten)
    }
}

#[derive(Default)]
struct VertexTransfers {
    interpolation: interpolation::Interpolator,
    tracked: bool,
    parents: parent::Parents,
    translate: Option<wgpu::ComputePipeline>,
    compute: bool,
    protected: HashSet<wgpu::Buffer>,
    bytes: u64,
    patches: u64,
    allocations: u64,
}

// Keep static colors, lighting flags and linear transforms resident. Use
// absolute f32 words so repeated movement never accumulates rounding error.
fn translation_patch(old: &[InstanceVertex], new: &[InstanceVertex]) -> Option<Vec<u8>> {
    if old.len() != new.len() {
        return None;
    }
    let mut axes = 0u32;
    let mut changed = 0;
    for (a, b) in old.iter().zip(new) {
        if a == b {
            continue;
        }
        changed += 1;
        let mut copy = *a;
        for i in 0..3 {
            if a.transform[i][3] != b.transform[i][3] {
                axes |= 1 << i;
                copy.transform[i][3] = b.transform[i][3];
            }
        }
        if copy != *b {
            return None;
        }
    }
    if changed <= old.len() / 2 || axes == 0 {
        return None;
    }
    // Repeated tables and grids often share a column sequence. Test a
    // bounded candidate and verify every dirty word, including the tail.
    // A missed period costs bandwidth but never changes the pose.
    let same = |a: &InstanceVertex, b: &InstanceVertex| {
        (0..3).all(|i| {
            axes & (1 << i) == 0 || a.transform[i][3].to_bits() == b.transform[i][3].to_bits()
        })
    };
    let period = (1..=new.len().saturating_div(2).min(4096))
        .find(|&i| same(&new[0], &new[i]))
        .filter(|&i| new[i..].iter().zip(new).all(|(a, b)| same(a, b)))
        .unwrap_or(new.len());
    let mut bytes = Vec::with_capacity(8 + 4 * period * axes.count_ones() as usize);
    bytes.extend((new.len() as u32).to_ne_bytes());
    // Bits 0..2 identify the axes. Zero in the high bits means dense.
    let repeat = if period == new.len() {
        0
    } else {
        period as u32
    };
    bytes.extend((axes | (repeat << 3)).to_ne_bytes());
    for i in 0..3 {
        if axes & (1 << i) != 0 {
            for v in &new[..period] {
                bytes.extend(v.transform[i][3].to_ne_bytes());
            }
        }
    }
    Some(bytes)
}

impl VertexTransfers {
    fn move_rows(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        old: &InstanceSet,
        rows: &[InstanceVertex],
    ) -> Option<(wgpu::Buffer, Upload)> {
        use xrack_painter::renderer::programs::DevicePrograms as _;
        if !old.buffer.usage().contains(wgpu::BufferUsages::STORAGE)
            || !super::instance_compact::eligible(device, rows.len() as u64 * INSTANCE_STRIDE)
            || old.buffer.size() > device.limits().max_storage_buffer_binding_size
        {
            return None;
        }
        let bytes = translation_patch(&old.vertices, rows)?;
        let pipeline = self.translate.get_or_insert_with(|| {
            let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Instance translations"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../instance_compact.wgsl").into()),
            });
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Instance translations"),
                layout: None,
                module: &module,
                entry_point: Some("translate_rows"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let patch = buffer(
            device,
            "Absolute instance translations",
            &bytes,
            wgpu::BufferUsages::STORAGE,
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Resident instance translations"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: patch.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: old.buffer.as_entire_binding(),
                },
            ],
        });
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("Update instance translations"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(rows.len().div_ceil(32) as u32, 1, 1);
        self.bytes += bytes.len() as u64;
        self.patches += 1;
        Some((old.buffer.clone(), Upload::Patched))
    }

    fn use_buffer(&mut self, buffer: &wgpu::Buffer) {
        self.protected.insert(buffer.clone());
    }

    fn upload<T, I, J>(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        label: &'static str,
        rows: I,
        previous: Option<(&wgpu::Buffer, J)>,
    ) -> (wgpu::Buffer, Upload)
    where
        T: InstanceStreamRow,
        I: ExactSizeIterator<Item = T> + Clone,
        J: ExactSizeIterator<Item = T>,
    {
        let stage_uploads = SceneUploads::supported(device);
        let previous_buffer = previous.as_ref().map(|(buffer, _)| *buffer);
        if let Some((previous, old_rows)) = previous
            && previous.size() >= rows.len() as u64 * T::STRIDE
            && let Some(ranges) = changed_rows(old_rows, rows.clone())
        {
            if ranges.is_empty() {
                return (previous.clone(), Upload::Unchanged);
            }
            if !self.protected.contains(previous) {
                let mut bytes = Vec::new();
                let pack_range = |bytes: &mut Vec<u8>, range: &Range<usize>| {
                    bytes.clear();
                    for vertex in rows.clone().skip(range.start).take(range.len()) {
                        vertex.pack(bytes);
                    }
                };
                // Map once for disjoint dirty ranges and leave the intervening rows intact.
                if stage_uploads && let [first, .., last] = ranges.as_slice() {
                    let start = first.start as u64 * T::STRIDE;
                    let end = last.end as u64 * T::STRIDE;
                    if uploads.write_shared(device, previous, start..end, |destination| {
                        for range in &ranges {
                            pack_range(&mut bytes, range);
                            let offset = (range.start - first.start) * T::STRIDE as usize;
                            destination
                                .slice(offset..offset + bytes.len())
                                .copy_from_slice(&bytes);
                            self.bytes = self.bytes.saturating_add(bytes.len() as u64);
                        }
                    }) {
                        self.patches = self.patches.saturating_add(1);
                        return (previous.clone(), Upload::Patched);
                    }
                }
                for range in ranges {
                    pack_range(&mut bytes, &range);
                    let offset = range.start as u64 * T::STRIDE;
                    if stage_uploads && let Some(size) = wgpu::BufferSize::new(bytes.len() as u64) {
                        uploads.copy(device, encoder, previous, offset, &bytes, size);
                    } else {
                        queue.write_buffer(previous, offset, &bytes);
                    }
                    self.bytes = self.bytes.saturating_add(bytes.len() as u64);
                }
                self.patches = self.patches.saturating_add(1);
                return (previous.clone(), Upload::Patched);
            }
        }
        let mut bytes = Vec::with_capacity(rows.len() * T::STRIDE as usize);
        for row in rows {
            row.pack(&mut bytes);
        }
        self.bytes = self.bytes.saturating_add(bytes.len() as u64);
        // The encoder orders a staged overwrite with the draws that use it.
        // Earlier passes in the same frame may still refer to the previous rows.
        if stage_uploads
            && let Some(previous) = previous_buffer
            && let Some(size) = wgpu::BufferSize::new(bytes.len() as u64)
            && previous.size() >= size.get()
            && !self.protected.contains(previous)
        {
            uploads.copy(device, encoder, previous, 0, &bytes, size);
            return (previous.clone(), Upload::Rewritten);
        }
        self.allocations = self.allocations.saturating_add(1);
        let mut usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        if self.compute && T::STRIDE == INSTANCE_STRIDE && {
            let supported = super::instance_compact::eligible(device, bytes.len() as u64);
            let supported = supported
                || indirect::supported(device, bytes.len() as u64)
                || (self.tracked
                    && device.limits().max_storage_buffers_per_shader_stage >= 3
                    && bytes.len() as u64 <= device.limits().max_storage_buffer_binding_size);
            supported
        } {
            usage |= wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        }
        let output = if stage_uploads && let Some(size) = wgpu::BufferSize::new(bytes.len() as u64)
        {
            // Keep a small tail for changing populations. Draw and compute
            // counts still describe only initialized rows.
            let allocation = stream_capacity(
                size.get(),
                T::STRIDE,
                device
                    .limits()
                    .max_buffer_size
                    .min(device.limits().max_storage_buffer_binding_size),
            );
            let target = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: allocation,
                usage: usage | wgpu::BufferUsages::MAP_WRITE,
                mapped_at_creation: false,
            });
            uploads.copy(device, encoder, &target, 0, &bytes, size);
            target
        } else {
            buffer(device, label, &bytes, usage)
        };
        (output, Upload::New)
    }

    fn upload_data<'a>(
        &mut self,
        gpu: InstanceGpu<'_>,
        label: &'static str,
        rows: Vec<[f32; 4]>,
        candidates: impl Iterator<Item = &'a InstanceData>,
    ) -> (InstanceData, Upload) {
        let previous = candidates
            .filter(|data| data.buffer.size() >= rows.len() as u64 * INSTANCE_DATA_STRIDE)
            .filter(|data| data.rows == rows || !self.protected.contains(&data.buffer))
            .min_by_key(|data| (data.rows.len() != rows.len(), data.buffer.size()))
            .map(|data| (&data.buffer, data.rows.iter().copied()));
        let (buffer, update) = self.upload(gpu, label, rows.iter().copied(), previous);
        (InstanceData { buffer, rows }, update)
    }
}

fn stream_capacity(required: u64, stride: u64, limit: u64) -> u64 {
    // Round only medium/large tables, at most 63 additional rows.
    if required < 128 * stride {
        return required;
    }
    let padded = required.div_ceil(stride * 64) * (stride * 64);
    if padded <= limit { padded } else { required }
}

#[test]
fn population_slack_keeps_logical_rows_within_the_device_limit() {
    assert_eq!(stream_capacity(127 * 72, 72, 100000), 127 * 72);
    assert_eq!(stream_capacity(141 * 72, 72, 100000), 192 * 72);
    assert_eq!(stream_capacity(141 * 72, 72, 150 * 72), 141 * 72);
    assert_eq!(stream_capacity(192 * 16, 16, 192 * 16), 192 * 16);
}

fn changed_rows<T: PartialEq>(
    old: impl ExactSizeIterator<Item = T>,
    new: impl ExactSizeIterator<Item = T>,
) -> Option<Vec<Range<usize>>> {
    // Draw counts limit consumers to the live prefix. Shrinking that prefix
    // needs no writes. On regrowth the tail must be written unconditionally.
    let budget = new.len() / 2;
    let mut old = old;
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut changed = 0;
    for (index, new) in new.enumerate() {
        if old.next().is_some_and(|previous| previous == new) {
            continue;
        }
        changed += 1;
        if changed > budget {
            return None;
        }
        if let Some(last) = ranges.last_mut()
            && last.end == index
        {
            last.end += 1;
        } else {
            if ranges.len() == MAX_PATCH_RANGES {
                return None;
            }
            ranges.push(index..index + 1);
        }
    }
    Some(ranges)
}

#[test]
fn shrinking_and_regrowing_instance_streams_only_patch_live_rows() {
    let old = [1, 2, 3, 4, 5, 6];
    assert_eq!(changed_rows(old.iter(), old[..4].iter()), Some(vec![]));
    let tail = changed_rows(old[..4].iter(), old.iter()).unwrap();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0], 4..6);
    assert_eq!(
        changed_rows(old[..5].iter(), [1, 7, 3, 4, 5, 6].iter()),
        Some(vec![1..2, 5..6])
    );
    assert_eq!(changed_rows(old[..2].iter(), old.iter()), None);
}

// Static command templates depend on the seed and projection. Live
// instance counts and visibility are recomputed by the GPU every view.
struct LodCommands {
    source: Weak<InstanceSet>,
    projection: [f32; 3],
    batches: super::instance_compact::Batches,
    draws: Vec<ColorDraw>,
    bins: Vec<Mesh3D>,
}

pub(super) struct InstanceBuffers {
    lod_commands: Option<LodCommands>,
    pub(super) reference: bool,
    sets: VecDeque<Arc<InstanceSet>>,
    picks: pick::Picker,
    sparse: sparse::Sparse,
    materials: materials::Cache,
    tables: VecDeque<parent::Tables>,
    visibility: VecDeque<VisibilityQuery>,
    color_plans: VecDeque<opaque::Cached>,
    transfers: VertexTransfers,
    compactor: super::instance_compact::Compactor,
    frustum: super::instance_compact::Frustum,
    resident_batches: Option<(Weak<InstanceSet>, super::instance_compact::Batches)>,
    mixed: indirect::Compiler,
    keep_casters: bool,
    recorded: Option<([[u32; 4]; 4], Arc<ColorPlan>)>,
    pub(super) hit: bool,
    pub color_uploads: u64,
    pub empty: wgpu::Buffer,
    pub zero_data: wgpu::Buffer,
    pub uploads: u64,
}

fn zero_attributes(device: &wgpu::Device, rows: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("XRack shared zero instance data"),
        size: rows.next_power_of_two() as u64 * INSTANCE_DATA_STRIDE,
        usage: wgpu::BufferUsages::VERTEX,
        mapped_at_creation: false,
    })
}

impl InstanceBuffers {
    pub fn new(device: &wgpu::Device, compute: bool) -> Self {
        Self {
            reference: false,
            sets: VecDeque::new(),
            picks: pick::Picker::default(),
            sparse: sparse::Sparse::default(),
            materials: materials::Cache::default(),
            tables: VecDeque::new(),
            lod_commands: None,
            visibility: VecDeque::new(),
            color_plans: VecDeque::new(),
            transfers: VertexTransfers {
                compute,
                ..Default::default()
            },
            compactor: Default::default(),
            frustum: Default::default(),
            resident_batches: None,
            mixed: Default::default(),
            keep_casters: false,
            recorded: None,
            hit: false,
            color_uploads: 0,
            empty: buffer(
                device,
                "XRack empty 3D instances",
                &[0; INSTANCE_STRIDE as usize],
                wgpu::BufferUsages::VERTEX,
            ),
            zero_data: zero_attributes(device, MAX_MESH_INSTANCES.max(MAX_PARTICLES as usize)),
            uploads: 0,
        }
    }

    pub fn uploaded_bytes(&self) -> u64 {
        self.transfers.bytes
    }

    pub fn begin_frame(&mut self) {
        self.transfers.parents.used = 0;
        self.sparse.used = false;
        self.materials.last = None;
        self.frustum.used = 0;
        self.mixed.begin_frame();
        self.transfers.protected.clear();
    }

    // A camera-only compacted stream leaves the tail undefined. Changing
    // the consumer set must invalidate both cached compute paths.
    pub fn retain_shadow_rows(&mut self, keep: bool) {
        if self.keep_casters != keep {
            self.keep_casters = keep;
            self.cancel_visibility();
        }
    }

    pub fn cancel_visibility(&mut self) {
        self.recorded = None;
        self.mixed.invalidate();
    }

    pub fn discard_staged_uploads(&mut self) {
        self.frustum.discard_camera();
        self.mixed.discard_camera();
        self.resident_batches = None;
        self.cancel_visibility();
        self.sparse.invalidate();
        self.materials.last = None;
        // A cancelled encoder may contain unpublished local-matrix edits.
        self.transfers.parents.invalidate_local();
        self.transfers.interpolation.release();
        self.tables.clear();
        self.lod_commands = None;
        self.sets.clear();
        self.visibility.clear();
        self.color_plans.clear();
        self.transfers.protected.clear();
    }

    pub fn record_transfer_stats(&self, stats: &mut super::SceneDrawStats) {
        self.sparse.publish(stats);
        self.publish_table_memory(stats);
        stats.gpu_instance_compactions = self.compactor.dispatches;
        stats.gpu_compacted_instances = self.compactor.rows;
        stats.gpu_compaction_mask_bytes = self.compactor.bytes;
        stats.instance_upload_bytes = self.transfers.bytes;
        stats.resident_pose_reuses = self.transfers.parents.binding_hits;
        stats.gpu_parent_dispatches = self.transfers.parents.dispatches;
        stats.gpu_parent_instances = self.transfers.parents.instances;
        stats.gpu_parent_bytes = self.transfers.parents.bytes;
        stats.gpu_local_transform_bytes = self.transfers.parents.local_bytes;
        stats.interpolated_position_words = self.transfers.interpolation.words;
        stats.motion_dispatches = self.transfers.interpolation.dispatches;
        stats.motion_packet_bytes = self.transfers.interpolation.packet_bytes;
        stats.motion_keyframe_bytes = self.transfers.interpolation.keyframe_bytes;
        stats.motion_phase_only = self.transfers.interpolation.phase_only;
        stats.motion_allocations = self.transfers.interpolation.allocations;
        stats.motion_binding_reuses = self.transfers.interpolation.binding_reuses;
        stats.motion_track_reuses = self.transfers.interpolation.reuses;
        stats.partial_instance_uploads = self.transfers.patches;
        stats.instance_buffer_allocations = self.transfers.allocations;
    }

    pub fn visibility(
        &mut self,
        model: &Arc<SceneGeometry>,
        set: &Arc<InstanceSet>,
        camera: &SceneCamera,
        layer_filter: Option<&Arc<SceneVisibility>>,
    ) -> Arc<SceneVisibility> {
        if model.stream_revision().is_some() {
            let mask = self.sparse.visibility(model, camera);
            return match layer_filter {
                Some(layers) => SceneVisibility::intersect(&mask, layers),
                None => mask,
            };
        }
        let index = self.visibility.iter().position(|query| {
            let same_source = if set.plan.rigid {
                query
                    .rigid_source
                    .as_ref()
                    .is_some_and(|source| source.as_ptr() == Arc::as_ptr(set))
            } else {
                std::ptr::addr_eq(query.source.as_ptr(), Arc::as_ptr(model.objects()))
            };
            same_source
                && query.camera.same_frustum(camera)
                && query.layer_filter.as_ref() == layer_filter
        });
        let query = index
            .and_then(|index| self.visibility.remove(index))
            .unwrap_or_else(|| {
                let sampled = if set.plan.rigid {
                    if model.len() <= 512 && set.frustum_queried.set(()).is_ok() {
                        VisibilityIndex::visibility_for_instances(model, camera)
                    } else {
                        set.rigid_visibility
                            .get_or_init(|| VisibilityIndex::new(model))
                            .as_ref()
                            .map_or_else(
                                || SceneVisibility::all(model.len()),
                                |index| index.visibility(camera),
                            )
                    }
                } else {
                    model.visibility(camera)
                };
                let sampled = Arc::new(sampled);
                let sampled = layer_filter.map_or_else(
                    || sampled.clone(),
                    |layers| SceneVisibility::intersect(&sampled, layers),
                );
                let result = self
                    .visibility
                    .iter()
                    .find(|query| query.result == sampled)
                    .map_or(sampled, |query| query.result.clone());
                VisibilityQuery {
                    source: Arc::downgrade(model.objects()),
                    rigid_source: set.plan.rigid.then(|| Arc::downgrade(set)),
                    camera: *camera,
                    layer_filter: layer_filter.cloned(),
                    result,
                }
            });
        let result = query.result.clone();
        self.visibility.truncate(MAX_RETAINED_SETS - 1);
        self.visibility.push_front(query);
        result
    }

    pub fn lod_plan(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        set: &Arc<InstanceSet>,
        objects: &[SceneObject],
        meshes: &mut super::MeshCache,
        camera: &SceneCamera,
        stats: &mut super::SceneDrawStats,
    ) -> Option<Arc<ColorPlan>> {
        let projection = camera.instance_lod_projection()?;
        if self.keep_casters || !set.supports_gpu_frustum() || projection[0] <= 0. {
            return None;
        }
        let count = objects.len();
        let cached = self.lod_commands.as_ref().is_some_and(|c| {
            c.source.as_ptr() == Arc::as_ptr(set)
                && std::ptr::eq(set.source.as_ptr(), objects as *const [SceneObject])
                && c.projection == projection
        });
        if cached {
            stats.resident_lod_plan_hits += 1;
        } else {
            self.lod_commands = Some(Self::build_lod_commands(
                device, queue, set, objects, meshes, projection,
            )?);
        }
        let commands = self.lod_commands.as_ref()?;
        let (compact, mut indirect) = self.frustum.encode(
            (device, encoder, uploads),
            &set.buffer,
            count as u32,
            (camera.clip_rows(), false, None),
            &commands.batches,
            stats,
        )?;
        self.recorded = None;
        self.hit = false;
        indirect.lod_meshes = commands.bins.clone();
        indirect.palette = !self.reference;
        self.materials.last = Some(indirect.args.clone());
        stats.gpu_lod_batches += commands.draws.len() as u64;
        Some(Arc::new(ColorPlan {
            source: Arc::downgrade(set),
            visibility: Arc::new(SceneVisibility::all(count)),
            include_blended: false,
            allow_compaction: true,
            probes: None,
            lightmaps: false,
            indirect: Some(indirect),
            compact_lightmaps: None,
            compact: Some(compact),
            compact_data: None,
            compact_rows: Vec::new(),
            draws: commands.draws.clone(),
        }))
    }

    fn build_lod_commands(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        set: &Arc<InstanceSet>,
        objects: &[SceneObject],
        meshes: &mut super::MeshCache,
        projection: [f32; 3],
    ) -> Option<LodCommands> {
        // Ordinary opaque siblings use one unsplit bin. Do not allocate
        // extended descriptors if no mesh actually has automatic levels.
        if !set
            .draw_ranges()
            .iter()
            .any(|r| !objects[r.start as usize].instance_lods().is_empty())
        {
            return None;
        }
        let mut batches = super::instance_compact::Batches::default();
        batches.lod_bins = true;
        let mut draws = Vec::new();
        let mut bins = Vec::new();
        let mut offset = 0u32;
        for range in set.draw_ranges() {
            let rows = &objects[range.start as usize..range.end as usize];
            let first = &rows[0];
            let levels = first.instance_lods();
            if rows
                .iter()
                .any(|o| !std::ptr::eq(o.instance_lods(), levels) && o.instance_lods() != levels)
            {
                return None;
            }
            let mut min = -1.;
            for (max, kind) in levels
                .iter()
                .map(|(size, mesh)| (*size as f32, mesh))
                .chain(std::iter::once((0., &first.mesh)))
            {
                if !max.is_finite()
                    || (max <= min && max != 0.)
                    || (max == 0. && !std::ptr::eq(kind, &first.mesh))
                {
                    return None;
                }
                let mesh = meshes.get(device, queue, kind);
                batches.push(range, first, mesh, offset)?;
                if !levels.is_empty() {
                    batches.lod([min, max], projection);
                }
                let end = offset.checked_add(range.len() as u32)?;
                draws.push(ColorDraw {
                    shared_skin: false,
                    source: range.start,
                    instances: offset..end,
                    compacted: true,
                });
                bins.push(kind.clone());
                offset = end;
                min = max;
            }
        }
        let count = objects.len();
        batches.finish(count as u32);
        Some(LodCommands {
            source: Arc::downgrade(set),
            projection,
            batches,
            draws,
            bins,
        })
    }

    pub fn frustum_plan(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        set: &Arc<InstanceSet>,
        objects: &[SceneObject],
        meshes: &mut super::MeshCache,
        camera: &SceneCamera,
        stats: &mut super::SceneDrawStats,
    ) -> Option<Arc<ColorPlan>> {
        // A light-only edit can redraw the same opaque view. Reuse its
        // exact GPU argument buffer only with the original live instance
        // stream, bit-identical clip planes and no competing view.
        let stamp = camera.clip_rows().map(|row| row.map(f32::to_bits));
        {
            self.hit = false;
            if self.frustum.used == 0
                && let Some((old, plan)) = &self.recorded
                && *old == stamp
                && plan.source.as_ptr() == Arc::as_ptr(set)
            {
                self.frustum.used = 1;
                self.hit = true;
                return Some(plan.clone());
            }
            self.recorded = None;
        }
        let count = set.vertices.len();
        // Camera-only changes keep the exact same immutable source. A weak
        // key prevents retention of a level's vertex stream after unloading.
        let batches = if let Some((_, batch)) = self
            .resident_batches
            .as_ref()
            .filter(|(key, _)| key.as_ptr() == Arc::as_ptr(set))
        {
            stats.resident_batch_hits += 1;
            batch
        } else {
            let mut batch = super::instance_compact::Batches::default();
            for range in set.draw_ranges() {
                let object = &objects[range.start as usize];
                let mesh = meshes.get(device, queue, &object.mesh);
                batch.push(range, object, mesh, range.start)?;
            }
            batch.finish(count as u32);
            &self.resident_batches.insert((Arc::downgrade(set), batch)).1
        };
        let (compact, mut indirect) = self.frustum.encode(
            (device, encoder, uploads),
            &set.buffer,
            count as u32,
            (camera.clip_rows(), self.keep_casters, None),
            batches,
            stats,
        )?;
        indirect.palette = !self.reference;
        let plan = Arc::new(ColorPlan {
            source: Arc::downgrade(set),
            visibility: Arc::new(SceneVisibility::all(count)),
            include_blended: false,
            allow_compaction: true,
            probes: None,
            lightmaps: false,
            indirect: Some(indirect),
            compact_lightmaps: None,
            compact: Some(compact),
            compact_data: None,
            compact_rows: Vec::new(),
            draws: set
                .draw_ranges()
                .iter()
                .map(|range| ColorDraw {
                    shared_skin: false,
                    source: range.start,
                    instances: range.clone(),
                    compacted: true,
                })
                .collect(),
        });
        if batch_materials() {
            self.recorded = Some((stamp, plan.clone()));
        }
        Some(plan)
    }

    pub fn color_plan(
        &mut self,
        gpu: InstanceGpu<'_>,
        set: &Arc<InstanceSet>,
        visibility: &Arc<SceneVisibility>,
        objects: &Arc<[SceneObject]>,
        (include_blended, allow_compaction, view): (bool, bool, Option<BatchView>),
        (probes, lightmaps): (Option<Arc<[u8]>>, bool),
    ) -> Option<Arc<ColorPlan>> {
        let view = view.filter(|_| {
            !self.reference
                && allow_compaction
                && !include_blended
                && probes.is_none()
                && set.can_group_opaque()
        });
        let lightmaps = lightmaps && set.lightmap_parameters.is_some();
        if visibility.visible_count() == 0
            || view.is_none()
                && !lightmaps
                && probes.is_none()
                && visibility.visible_count() == objects.len()
        {
            return None;
        }
        let index = self.color_plans.iter().position(|plan| {
            plan.matches(view, objects)
                && plan.source.as_ptr() == Arc::as_ptr(set)
                && plan.visibility == *visibility
                && plan.include_blended == include_blended
                && plan.allow_compaction == allow_compaction
                && plan.probes == probes
                && plan.lightmaps == lightmaps
        });
        let plan = index
            .and_then(|index| self.color_plans.remove(index))
            .map(|entry| entry.plan)
            .unwrap_or_else(|| {
                let plan = ColorPlan::new(
                    gpu.0,
                    set,
                    visibility,
                    objects,
                    (include_blended, allow_compaction, view),
                    (probes, lightmaps),
                    |indices, rows, data_rows| {
                        if set.view.is_none()
                            && set.data.is_none()
                            && !lightmaps
                            && let Some(buffer) =
                                self.compactor
                                    .encode(gpu.0, &mut *gpu.2, &set.buffer, indices)
                        {
                            self.transfers.allocations =
                                self.transfers.allocations.saturating_add(1);
                            return (buffer, None);
                        }
                        rows.extend(indices.iter().map(|&i| set.vertices[i as usize]));
                        // The draw uses only the compacted rows in the prefix. The
                        // untouched capacity can serve a larger visible set later.
                        let reuse_capacity = SceneUploads::supported(gpu.0);
                        let required = rows.len() as u64 * INSTANCE_STRIDE;
                        let previous = self
                            .color_plans
                            .iter()
                            .filter_map(|plan| plan.compact.as_ref().map(|buffer| (plan, buffer)))
                            .filter(|(plan, buffer)| {
                                !plan.compact_rows.is_empty()
                                    && (plan.compact_rows.len() == rows.len()
                                        || reuse_capacity && buffer.size() >= required)
                                    && !self.transfers.protected.contains(*buffer)
                            })
                            .min_by_key(|(plan, buffer)| {
                                (plan.compact_rows.len() != rows.len(), buffer.size())
                            })
                            .map(|(plan, buffer)| (buffer, plan.compact_rows.iter().copied()));
                        let (buffer, update) = self.transfers.upload(
                            (gpu.0, gpu.1, &mut *gpu.2, &mut *gpu.3),
                            "XRack visible 3D instances",
                            rows.iter().copied(),
                            previous,
                        );
                        if update.overwrites_cached_rows() {
                            self.color_plans
                                .retain(|plan| plan.compact.as_ref() != Some(&buffer));
                        }
                        let custom = data_rows.iter().any(|row| *row != [0.0; 4]).then(|| {
                            let (data, update) = self.transfers.upload_data(
                                (gpu.0, gpu.1, &mut *gpu.2, &mut *gpu.3),
                                "XRack visible 3D instance data",
                                data_rows,
                                self.color_plans
                                    .iter()
                                    .filter_map(|plan| plan.compact_data.as_ref()),
                            );
                            if update.overwrites_cached_rows() {
                                self.color_plans.retain(|plan| {
                                    plan.compact_data
                                        .as_ref()
                                        .is_none_or(|old| old.buffer != data.buffer)
                                });
                            }
                            (data, update)
                        });
                        self.color_uploads = self.color_uploads.saturating_add(u64::from(
                            update != Upload::Unchanged
                                || custom
                                    .as_ref()
                                    .is_some_and(|(_, update)| *update != Upload::Unchanged),
                        ));
                        (buffer, custom.map(|(data, _)| data))
                    },
                );
                Arc::new(plan)
            });
        if let Some(buffer) = &plan.compact {
            self.transfers.use_buffer(buffer);
        }
        if let Some(data) = &plan.compact_data {
            self.transfers.use_buffer(&data.buffer);
        }
        self.color_plans.truncate(MAX_RETAINED_SETS - 1);
        self.color_plans
            .push_front(opaque::Cached::new(plan.clone(), view, objects));
        Some(plan)
    }

    fn sampled(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        objects: &Arc<[SceneObject]>,
        selected: &InstanceSelection,
        sample: Option<&xrack_runtime::TranslationSample>,
    ) -> Arc<InstanceSet> {
        self.transfers.tracked = sample.is_some();
        let index = self
            .sets
            .iter()
            .position(|set| set.matches(objects, selected));
        let set = index
            .and_then(|index| self.sets.remove(index))
            .or_else(|| {
                self.sets
                    .iter()
                    .filter_map(|set| set.view.as_ref())
                    .find(|view| view.resident.matches(objects, selected))
                    .map(|view| view.resident.clone())
            })
            .unwrap_or_else(|| {
                if let Some(set) =
                    self.refresh_parents(device, (encoder, uploads), objects, selected)
                {
                    return set;
                }
                if let Some(view) = self.retained_rows(objects, selected) {
                    let vertex_buffer = view.resident.buffer.clone();
                    let data = view.resident.data.as_ref().map(|resident| InstanceData {
                        buffer: resident.buffer.clone(),
                        rows: objects.iter().map(SceneObject::instance_data).collect(),
                    });
                    return Arc::new(InstanceSet::new(
                        device,
                        objects,
                        selected,
                        (None, None),
                        data,
                        Some(view),
                        |_| vertex_buffer,
                    ));
                }
                let geometry_only = self
                    .sets
                    .iter()
                    .find(|set| set.view.is_none() && set.matches_vertex_data(objects, selected))
                    .cloned();
                let draw_plan = self
                    .sets
                    .iter()
                    .find(|set| set.view.is_none() && set.plan.matches(objects))
                    .map(|set| set.plan.clone());
                let mut patched_data = None;
                let data = objects
                    .iter()
                    .any(|object| object.instance_data() != [0.0; 4])
                    .then(|| {
                        let (data, update) = self.transfers.upload_data(
                            (device, queue, &mut *encoder, &mut *uploads),
                            "XRack 3D instance data",
                            objects.iter().map(SceneObject::instance_data).collect(),
                            self.sets
                                .iter()
                                .filter(|set| set.view.is_none())
                                .filter_map(|set| set.data.as_ref()),
                        );
                        if update.overwrites_cached_rows() {
                            patched_data = Some(data.buffer.clone());
                        }
                        data
                    });
                let mut patched_vertices = None;
                let set = InstanceSet::new(
                    device,
                    objects,
                    selected,
                    (geometry_only.as_deref(), draw_plan),
                    data,
                    None,
                    |vertices| {
                        let previous = self
                            .sets
                            .iter()
                            .filter(|set| {
                                set.view.is_none()
                                    && set.buffer.size() >= vertices.len() as u64 * INSTANCE_STRIDE
                                    && !self.transfers.protected.contains(&set.buffer)
                            })
                            .min_by_key(|set| {
                                (set.vertices.len() != vertices.len(), set.buffer.size())
                            });
                        let (buffer, update) = previous
                            .and_then(|set| {
                                sample
                                    .and_then(|sample| {
                                        self.transfers.interpolate(
                                            device, encoder, uploads, set, vertices, sample,
                                        )
                                    })
                                    .or_else(|| {
                                        self.transfers.move_rows(device, encoder, set, vertices)
                                    })
                            })
                            .unwrap_or_else(|| {
                                self.transfers.upload(
                                    (device, queue, &mut *encoder, &mut *uploads),
                                    "XRack 3D instances",
                                    vertices.iter().copied(),
                                    previous.map(|set| (&set.buffer, set.vertices.iter().copied())),
                                )
                            });
                        if update.overwrites_cached_rows() {
                            patched_vertices = Some(buffer.clone());
                        }
                        self.uploads = self
                            .uploads
                            .saturating_add(u64::from(update != Upload::Unchanged));
                        buffer
                    },
                );
                // Both streams need the previous rows. Evict aliases after
                // both updates so patching one stream keeps the other's candidate.
                if patched_data.is_some() || patched_vertices.is_some() {
                    self.sets.retain(|old| {
                        patched_vertices.as_ref() != Some(&old.buffer)
                            && old
                                .data
                                .as_ref()
                                .is_none_or(|data| patched_data.as_ref() != Some(&data.buffer))
                    });
                }
                Arc::new(set)
            });
        // Instance indices are scene-wide after batching. Even a compacted
        // subset of a set with custom data can bind the zero stream in slot 4.
        // Cover the whole index range and retain capacity across frames.
        if objects.len() as u64 * INSTANCE_DATA_STRIDE > self.zero_data.size() {
            self.zero_data = zero_attributes(device, objects.len());
        }
        self.transfers.use_buffer(&set.buffer);
        if let Some(data) = &set.data {
            self.transfers.use_buffer(&data.buffer);
        }
        self.sets.truncate(MAX_RETAINED_SETS - 1);
        self.sets.push_front(set.clone());
        set
    }

    fn retained_rows(
        &self,
        objects: &[SceneObject],
        selected: &InstanceSelection,
    ) -> Option<InstanceView> {
        if objects.is_empty() {
            return None;
        }
        let mut residents = self
            .sets
            .iter()
            .map(|set| set.view.as_ref().map_or(set, |view| &view.resident))
            .filter(|resident| {
                resident.plan.has_instance_rows && resident.vertices.len() >= objects.len()
            });
        // A zero-count override can leave only ordinary glTF nodes in a scene
        // that previously contained an instance table.
        residents.find_map(|resident| {
            // Equal-sized views can only use the identity subsequence.
            // A differing first row rules out the complete stream.
            if objects.len() == resident.vertices.len()
                && resident.vertices.first()
                    != Some(&InstanceVertex::from_object(&objects[0], selected))
            {
                return None;
            }
            let mut available = resident.vertices.iter().enumerate();
            let mut offsets = Vec::with_capacity(objects.len());
            for (index, object) in objects.iter().enumerate() {
                let vertex = InstanceVertex::from_object(object, selected);
                let data = object.instance_data();
                let (slot, _) = available.find(|&(slot, candidate)| {
                    *candidate == vertex
                        && resident
                            .data
                            .as_ref()
                            .map_or([0.0; 4], |data| data.rows[slot])
                            == data
                })?;
                offsets.push((slot - index) as u32);
            }
            Some(InstanceView {
                resident: resident.clone(),
                offsets,
            })
        })
    }
}

struct VisibilityQuery {
    source: Weak<[SceneObject]>,
    rigid_source: Option<Weak<InstanceSet>>,
    camera: SceneCamera,
    layer_filter: Option<Arc<SceneVisibility>>,
    result: Arc<SceneVisibility>,
}

pub(super) struct ColorPlan {
    source: Weak<InstanceSet>,
    visibility: Arc<SceneVisibility>,
    include_blended: bool,
    allow_compaction: bool,
    probes: Option<Arc<[u8]>>,
    lightmaps: bool,
    pub indirect: Option<super::instance_compact::Indirect>,
    pub compact_lightmaps: Option<wgpu::Buffer>,
    pub compact: Option<wgpu::Buffer>,
    pub compact_data: Option<InstanceData>,
    compact_rows: Vec<InstanceVertex>,
    pub draws: Vec<ColorDraw>,
}

#[derive(Clone)]
pub(super) struct ColorDraw {
    /// Only set by the live pose coalescer after comparing palettes.
    pub shared_skin: bool,
    pub source: u32,
    pub instances: Range<u32>,
    pub compacted: bool,
}

impl ColorPlan {
    // A light's rows are not the camera's visible set. Only a complete
    // source run can use the two partitions together. A clipped run must
    // continue using the original (unpermuted) stream.
    pub(super) fn caster_stream(&self, range: &Range<u32>) -> Option<&wgpu::Buffer> {
        self.indirect.as_ref()?;
        let i = self
            .draws
            .binary_search_by_key(&range.start, |draw| draw.source)
            .ok()?;
        let draw = &self.draws[i];
        if draw.compacted && draw.instances == *range {
            self.compact.as_ref()
        } else {
            None
        }
    }

    fn new(
        device: &wgpu::Device,
        set: &Arc<InstanceSet>,
        visibility: &Arc<SceneVisibility>,
        objects: &[SceneObject],
        (include_blended, allow_compaction, view): (bool, bool, Option<BatchView>),
        (probes, lightmaps): (Option<Arc<[u8]>>, bool),
        upload: impl FnOnce(
            &[u32],
            &mut Vec<InstanceVertex>,
            Vec<[f32; 4]>,
        ) -> (wgpu::Buffer, Option<InstanceData>),
    ) -> Self {
        let mut compact_rows = Vec::new();
        let mut indices = Vec::new();
        let mut data_rows = Vec::new();
        let mut packed_lightmaps = Vec::new();
        let lightmap_keys = set.lightmaps.as_deref().filter(|_| lightmaps);
        let mut draws = Vec::new();
        for original in set
            .plan
            .draws
            .iter()
            .flat_map(|range| probe_runs(range.clone(), probes.as_deref()))
            .flat_map(|range| lightmap_runs(range, lightmap_keys))
        {
            let mesh = &objects[original.start as usize].mesh;
            if !include_blended
                && !mesh.parts().is_empty()
                && mesh.parts().len() == mesh.blended_parts().len()
            {
                continue;
            }
            let mut ranges = visibility.runs(original.clone());
            let Some(first) = ranges.next() else {
                continue;
            };
            let Some(second) = ranges.next() else {
                draws.push(ColorDraw {
                    shared_skin: false,
                    source: first.start,
                    instances: first,
                    compacted: false,
                });
                continue;
            };
            if !allow_compaction {
                draws.extend([first, second].into_iter().chain(ranges).map(|instances| {
                    ColorDraw {
                        shared_skin: false,
                        source: instances.start,
                        instances,
                        compacted: false,
                    }
                }));
                continue;
            }
            // A fragmented run still needs one draw. Copy just its visible
            // instance rows into a separate buffer used by the color pass.
            let start = indices.len() as u32;
            for index in [first, second].into_iter().chain(ranges).flatten() {
                indices.push(index);
                if let Some(lightmaps) = lightmap_keys {
                    append_floats(
                        &mut packed_lightmaps,
                        lightmap_words(lightmaps[index as usize]),
                    );
                }
            }
            let end = indices.len() as u32;
            draws.push(ColorDraw {
                shared_skin: false,
                source: original.start,
                instances: start..end,
                compacted: true,
            });
        }
        if let Some(view) = view {
            debug_assert!(set.can_group_opaque());
            view.coalesce(&mut draws, &mut indices, objects);
        }
        let (compact, compact_data) = if indices.is_empty() {
            (None, None)
        } else {
            // Visibility runs and pose batches share this one remap. The
            // optional data stream must have exactly the same row order.
            if let Some(data) = &set.data {
                data_rows.extend(indices.iter().map(|&i| data.rows[i as usize]));
            }
            let (buffer, data) = upload(&indices, &mut compact_rows, data_rows);
            (Some(buffer), data)
        };
        Self {
            source: Arc::downgrade(set),
            visibility: visibility.clone(),
            include_blended,
            allow_compaction,
            probes,
            lightmaps,
            indirect: None,
            compact_lightmaps: (!packed_lightmaps.is_empty()).then(|| {
                buffer(
                    device,
                    "XRack compacted lightmap parameters",
                    &packed_lightmaps,
                    wgpu::BufferUsages::STORAGE,
                )
            }),
            compact,
            compact_data,
            compact_rows,
            draws,
        }
    }
}

fn probe_runs(mut range: Range<u32>, slots: Option<&[u8]>) -> impl Iterator<Item = Range<u32>> {
    std::iter::from_fn(move || {
        let start = range.start;
        if start == range.end {
            return None;
        }
        let end = slots.map_or(range.end, |slots| {
            let slot = slots[start as usize];
            let run = &slots[start as usize..range.end as usize];
            run.iter()
                .position(|&other| other != slot)
                .map_or(range.end, |len| start + len as u32)
        });
        range.start = end;
        Some(start..end)
    })
}

fn lightmap_runs(
    mut range: Range<u32>,
    keys: Option<&[Option<InstanceLightmap>]>,
) -> impl Iterator<Item = Range<u32>> + '_ {
    std::iter::from_fn(move || {
        if range.is_empty() {
            return None;
        }
        let start = range.start;
        let end = keys.map_or(range.end, |keys| {
            let texture = keys[start as usize].map(|map| map.texture);
            keys[(start + 1) as usize..range.end as usize]
                .iter()
                .position(|key| key.map(|map| map.texture) != texture)
                .map_or(range.end, |len| start + len as u32 + 1)
        });
        range.start = end;
        Some(start..end)
    })
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct InstanceSelection {
    pub id: String,
    pub rows: Vec<u32>,
}

impl InstanceSelection {
    pub fn is_empty(&self) -> bool {
        self.id.is_empty() && self.rows.is_empty()
    }

    fn contains(&self, object: &SceneObject) -> bool {
        (!self.id.is_empty() && self.id == object.id)
            || object
                .scene_row()
                .is_some_and(|row| self.rows.binary_search(&row).is_ok())
    }
}

pub(super) struct InstanceSet {
    source: Weak<[SceneObject]>,
    selected: InstanceSelection,
    vertices: Vec<InstanceVertex>,
    view: Option<InstanceView>,
    plan: Arc<InstanceDrawPlan>,
    rigid_visibility: OnceLock<Option<VisibilityIndex>>,
    frustum_queried: OnceLock<()>,
    pub buffer: wgpu::Buffer,
    pub data: Option<InstanceData>,
    lightmaps: Option<Box<[Option<InstanceLightmap>]>>,
    pub lightmap_parameters: Option<wgpu::Buffer>,
}

/// Mesh order, material pass participation and transparency groups survive
/// position and color updates. Only the vertex streams follow those edits.
struct InstanceDrawPlan {
    keys: Vec<InstanceKey>,
    has_instance_rows: bool,
    rigid: bool,
    draws: Vec<Range<u32>>,
    transparent: Vec<TransparentPart>,
    transparent_tables: Vec<TransparentTable>,
    sorted_blends: Vec<u32>,
    prepasses: [Vec<u32>; 2],
    blended_depth: Vec<u32>,
    transmissive: Vec<(u32, f32, bool, bool)>,
}

struct InstanceView {
    resident: Arc<InstanceSet>,
    // Adding this offset to a logical instance index locates its resident GPU row.
    offsets: Vec<u32>,
}

#[derive(Default)]
struct TransparentTable {
    ordered: Vec<TransparentPart>,
    by_material: Vec<TransparentPart>,
    rigid_bounds: Option<Bounds>,
}

#[derive(Clone, Copy)]
pub(super) struct TransparentPart {
    pub instance: u32,
    pub part: usize,
    blend_slot: usize,
    local_center: [f32; 3],
}

// Key immutable GPU instances without extending the lifetime of imported
// meshes. A changed model can reuse the buffer when it projects identically.
enum MeshKey {
    Box,
    Sphere,
    Imported(Weak<MeshData>, Weak<MeshVertexStreams>),
}

impl MeshKey {
    fn from_mesh(mesh: &Mesh3D) -> Self {
        match mesh {
            Mesh3D::Box => Self::Box,
            Mesh3D::Sphere => Self::Sphere,
            Mesh3D::Imported(mesh) => {
                Self::Imported(Arc::downgrade(mesh), Arc::downgrade(mesh.vertex_streams()))
            }
        }
    }

    fn matches(&self, mesh: &Mesh3D) -> bool {
        match (self, mesh) {
            (Self::Box, Mesh3D::Box) | (Self::Sphere, Mesh3D::Sphere) => true,
            (Self::Imported(a, _), Mesh3D::Imported(b)) => a.as_ptr() == Arc::as_ptr(b),
            _ => false,
        }
    }
    fn matches_geometry(&self, mesh: &Mesh3D) -> bool {
        match (self, mesh) {
            (Self::Box, Mesh3D::Box) | (Self::Sphere, Mesh3D::Sphere) => true,
            (Self::Imported(_, geometry), Mesh3D::Imported(mesh)) => {
                geometry.as_ptr() == Arc::as_ptr(mesh.vertex_streams())
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct InstanceLightmap {
    texture: ImageIdentity,
    words: [f32; 8],
}

impl InstanceLightmap {
    fn for_object(object: &SceneObject) -> Option<Self> {
        let lightmap = object.lightmap.as_ref()?;
        Some(Self {
            texture: lightmap.identity(),
            words: lightmap.instance_words(),
        })
    }
}

struct InstanceKey {
    mesh: MeshKey,
    order: Option<([u32; 2], u32)>,
    reflected: bool,
    draws_transparent: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct InstanceVertex {
    transform: [[f32; 4]; 3],
    color: Color,
    tint_alpha: f32,
    metadata: u32,
    lighting_index: u32,
}

fn lightmap_words(lightmap: Option<InstanceLightmap>) -> [f32; 8] {
    lightmap.map_or([0.0; 8], |lightmap| lightmap.words)
}

// Bit 31 is reserved for inactive GPU slots. Nested instance ordinals
// occupy at most 24 bits and start at bit 3. LOD coverage ends at bit 23.
const _: () = assert!(MAX_MESH_INSTANCES <= 4096);
const _: () = assert!(xrack_runtime::scene3d::MAX_SCENE_NODES < 1 << 28);

impl InstanceVertex {
    fn from_object(object: &SceneObject, selected: &InstanceSelection) -> Self {
        Self {
            transform: object.transform_rows(),
            color: object.color,
            tint_alpha: object.tint_alpha(),
            metadata: (u32::from(object.lod_coverage()) << 16)
                | (object.shader_instance_index() << 3)
                | flags(object, selected),
            lighting_index: u32::from(object.lighting_index())
                | (u32::from(object.section_rank()) << 16),
        }
    }
}

impl InstanceStreamRow for InstanceVertex {
    const STRIDE: u64 = INSTANCE_STRIDE;

    fn pack(self, bytes: &mut Vec<u8>) {
        let [r, g, b, _] = self.color.0.to_be_bytes().map(|c| f32::from(c) / 255.0);
        append_floats(bytes, self.transform.into_iter().flatten());
        append_floats(bytes, [r, g, b, self.tint_alpha]);
        bytes.extend_from_slice(&self.metadata.to_ne_bytes());
        bytes.extend_from_slice(&self.lighting_index.to_ne_bytes());
    }
}

fn flags(object: &SceneObject, selected: &InstanceSelection) -> u32 {
    u32::from(selected.contains(object))
        | (u32::from(object.receives_shadow) << 1)
        | (u32::from(object.is_reflected()) << 2)
}

pub(super) fn mesh_material_prepass(
    mesh: &Mesh3D,
    renderables: CaptureRenderables,
    stage: usize,
) -> bool {
    if renderables == CaptureRenderables::All {
        return mesh.depth_participation().0[stage];
    }
    mesh.parts().iter().any(|part| {
        let material = &mesh.materials()[part.material];
        renderables.includes(material.is_blended())
            && material.depth_coverage().is_some()
            && material.depth_draw_mode == MeshDepthDraw::OpaquePrepass
            && usize::from(material.transmission_blur().is_some()) == stage
    })
}

pub(super) fn mesh_transmission(
    mesh: &Mesh3D,
    renderables: CaptureRenderables,
    fading: bool,
) -> Option<(f32, bool, bool)> {
    if renderables == CaptureRenderables::All {
        return Some((
            mesh.transmission_blur()?,
            !fading && mesh.has_depth_writing_transmission(),
            mesh.has_volume(),
        ));
    }
    mesh.parts()
        .iter()
        .filter_map(|part| {
            let material = &mesh.materials()[part.material];
            let blended = fading || material.is_blended();
            if !renderables.includes(blended) {
                return None;
            }
            let blur = material.transmission_blur()?;
            let volume = material
                .pbr
                .as_ref()
                .is_some_and(|pbr| pbr.volume().is_some());
            Some((blur, !blended, volume))
        })
        .reduce(|(a, aw, av), (b, bw, bv)| (a.max(b), aw || bw, av || bv))
}

impl InstanceSet {
    pub fn supports_gpu_frustum(&self) -> bool {
        self.vertices.len() >= 3072 && self.rigid_stream()
    }

    // Restrict view-dependent reordering to unpartitioned opaque streams.
    // Pose compatibility is checked on live objects, never on the reusable
    // mesh-order plan, which deliberately survives animation updates.
    pub(super) fn can_group_opaque(&self) -> bool {
        (128..=4096).contains(&self.plan.draws.len())
            && self.view.is_none()
            && self.lightmaps.is_none()
            && self.plan.transparent.is_empty()
            && self.plan.transparent_tables.is_empty()
            && self.plan.transmissive.is_empty()
            && self.plan.sorted_blends.is_empty()
    }
    pub(super) fn rigid_stream(&self) -> bool {
        self.plan.rigid
            && !self.plan.draws.is_empty()
            && self.view.is_none()
            && self.data.is_none()
            && self.lightmap_parameters.is_none()
            && self.plan.transparent.is_empty()
            && self.plan.transparent_tables.is_empty()
            && self.plan.transmissive.is_empty()
            && self.plan.sorted_blends.is_empty()
            && self.buffer.usage().contains(wgpu::BufferUsages::STORAGE)
    }

    pub fn draw_ranges(&self) -> &[Range<u32>] {
        &self.plan.draws
    }

    pub fn buffer_offsets(&self) -> &[u32] {
        self.view
            .as_ref()
            .map_or(&[], |view| view.offsets.as_slice())
    }

    pub fn has_visible_transparency(&self, visibility: &SceneVisibility) -> bool {
        self.plan
            .transparent
            .iter()
            .chain(
                self.plan
                    .transparent_tables
                    .iter()
                    .flat_map(|table| &table.ordered),
            )
            .any(|part| visibility.contains(part.instance))
    }

    pub fn requires_sorted_transparency(&self, visibility: &SceneVisibility) -> bool {
        self.plan
            .sorted_blends
            .iter()
            .any(|&index| visibility.contains(index))
    }

    pub fn has_visible_scene_depth(
        &self,
        visibility: &SceneVisibility,
        objects: &[SceneObject],
    ) -> bool {
        self.plan.draws.iter().any(|range| {
            visibility.runs(range.clone()).next().is_some()
                && objects[range.start as usize]
                    .mesh
                    .has_opaque_depth_prepass()
        })
    }

    pub fn visible_prepasses(
        &self,
        visibility: &SceneVisibility,
        objects: &[SceneObject],
        renderables: CaptureRenderables,
    ) -> [bool; 2] {
        std::array::from_fn(|stage| {
            self.plan.prepasses[stage].iter().any(|&index| {
                visibility.contains(index)
                    && (renderables == CaptureRenderables::All
                        || mesh_material_prepass(&objects[index as usize].mesh, renderables, stage))
            })
        })
    }

    pub fn has_visible_blended_depth(&self, visibility: &SceneVisibility) -> bool {
        self.plan
            .blended_depth
            .iter()
            .any(|&index| visibility.contains(index))
    }

    pub fn visible_transmission(
        &self,
        visibility: &SceneVisibility,
        objects: &[SceneObject],
        renderables: CaptureRenderables,
    ) -> Option<(f32, bool, bool)> {
        self.plan
            .transmissive
            .iter()
            .filter(|&&(instance, ..)| visibility.contains(instance))
            .filter_map(|&(instance, blur, writes_depth, volume)| {
                if renderables == CaptureRenderables::All {
                    Some((blur, writes_depth, volume))
                } else {
                    mesh_transmission(&objects[instance as usize].mesh, renderables, false)
                }
            })
            .reduce(|(a, aw, av), (b, bw, bv)| (a.max(b), aw || bw, av || bv))
    }

    pub fn color_draws<'a>(
        &'a self,
        plan: Option<&'a ColorPlan>,
        visibility: &SceneVisibility,
    ) -> impl Iterator<Item = ColorDraw> + 'a {
        let direct = plan.is_none() && visibility.visible_count() != 0;
        self.plan
            .draws
            .iter()
            .filter(move |_| direct)
            .map(|range| ColorDraw {
                shared_skin: false,
                source: range.start,
                instances: range.clone(),
                compacted: false,
            })
            .chain(plan.into_iter().flat_map(|plan| plan.draws.iter().cloned()))
    }

    fn matches_vertex_data(&self, objects: &[SceneObject], selected: &InstanceSelection) -> bool {
        self.vertices.len() == objects.len()
            && self
                .plan
                .keys
                .iter()
                .zip(&self.vertices)
                .zip(objects)
                .enumerate()
                .all(|(index, ((key, vertex), object))| {
                    key.mesh.matches_geometry(&object.mesh)
                        && *vertex == InstanceVertex::from_object(object, selected)
                        && self.lightmaps.as_ref().and_then(|maps| maps[index])
                            == InstanceLightmap::for_object(object)
                })
    }

    fn matches(&self, objects: &Arc<[SceneObject]>, selected: &InstanceSelection) -> bool {
        &self.selected == selected
            && (std::ptr::addr_eq(self.source.as_ptr(), Arc::as_ptr(objects))
                || self.matches_vertex_data(objects, selected)
                    && self.plan.matches(objects)
                    && objects.iter().enumerate().all(|(index, object)| {
                        self.data.as_ref().map_or([0.0; 4], |data| data.rows[index])
                            == object.instance_data()
                    }))
    }

    fn new(
        device: &wgpu::Device,
        objects: &Arc<[SceneObject]>,
        selected: &InstanceSelection,
        (retained, plan): (Option<&Self>, Option<Arc<InstanceDrawPlan>>),
        data: Option<InstanceData>,
        view: Option<InstanceView>,
        upload: impl FnOnce(&[InstanceVertex]) -> wgpu::Buffer,
    ) -> Self {
        let mut vertices = Vec::with_capacity(objects.len());
        let mut lightmaps: Option<Vec<Option<InstanceLightmap>>> = None;
        for (index, object) in objects.iter().enumerate() {
            vertices.push(InstanceVertex::from_object(object, selected));
            let lightmap = InstanceLightmap::for_object(object);
            if lightmap.is_some() || lightmaps.is_some() {
                lightmaps
                    .get_or_insert_with(|| {
                        let mut maps = Vec::with_capacity(objects.len());
                        maps.resize(index, None);
                        maps
                    })
                    .push(lightmap);
            }
        }
        let plan = plan.unwrap_or_else(|| Arc::new(InstanceDrawPlan::new(objects, view.as_ref())));
        let vertex_buffer = retained.map_or_else(|| upload(&vertices), |set| set.buffer.clone());
        let lightmap_parameters = if let Some(set) = retained {
            set.lightmap_parameters.clone()
        } else {
            lightmaps.as_ref().map(|maps| {
                let bytes: Vec<_> = maps
                    .iter()
                    .copied()
                    .flat_map(lightmap_words)
                    .flat_map(f32::to_ne_bytes)
                    .collect();
                buffer(
                    device,
                    "XRack lightmap instance parameters",
                    &bytes,
                    wgpu::BufferUsages::STORAGE,
                )
            })
        };
        Self {
            source: Arc::downgrade(objects),
            selected: selected.clone(),
            vertices,
            view,
            plan,
            rigid_visibility: OnceLock::new(),
            frustum_queried: OnceLock::new(),
            buffer: vertex_buffer,
            data,
            lightmaps: lightmaps.map(Vec::into_boxed_slice),
            lightmap_parameters,
        }
    }

    pub fn transparent_draws<'a>(
        &'a self,
        camera: &'a SceneCamera,
        objects: &'a [SceneObject],
        visibility: &'a SceneVisibility,
        allow_part_batching: bool,
    ) -> impl Iterator<Item = &'a TransparentPart> + 'a {
        let mut groups: Vec<_> = self
            .plan
            .transparent
            .iter()
            .filter(|part| visibility.contains(part.instance))
            .filter_map(|part| {
                let object = &objects[part.instance as usize];
                let [x, y, z] =
                    if object.skin_palette().is_some() || object.morph_weights().is_some() {
                        object.blended_parts()[part.blend_slot].1
                    } else {
                        part.local_center
                    };
                let center = object
                    .transform_rows()
                    .map(|[a, b, c, offset]| a * x + b * y + c * z + offset);
                let depth = f64::from(camera.view_depth(center));
                let bias = object.depth_bias();
                // Read the live row setting rather than keying instance uploads on it.
                let depth = if bias == 0.0 { depth } else { depth + bias };
                depth.is_finite().then_some((
                    depth,
                    part.instance,
                    part.part,
                    std::slice::from_ref(part),
                    None,
                ))
            })
            .collect();
        for table in &self.plan.transparent_tables {
            let Some(first) = table
                .ordered
                .iter()
                .find(|part| visibility.contains(part.instance))
            else {
                continue;
            };
            let object = &objects[first.instance as usize];
            let Some(order) = object.instance_order() else {
                continue;
            };
            let depth = f64::from(camera.view_depth(order.group_origin)) + object.depth_bias();
            if depth.is_finite() {
                groups.push((
                    depth,
                    first.instance,
                    first.part,
                    table.ordered.as_slice(),
                    Some(table),
                ));
            }
        }
        groups.sort_unstable_by(
            |(a_depth, a_instance, a_part, _, _), (b_depth, b_instance, b_part, _, _)| {
                b_depth
                    .total_cmp(a_depth)
                    .then_with(|| a_instance.cmp(b_instance))
                    .then_with(|| a_part.cmp(b_part))
            },
        );
        groups
            .into_iter()
            .flat_map(move |(_, first, _, parts, table)| {
                let depth_sorted = objects[first as usize]
                    .instance_order()
                    .is_some_and(|order| order.depth_sorting);
                let batch = allow_part_batching && parts.len() >= 4 && camera.is_orthographic();
                let mut ordered = Vec::new();
                let mut uncollected = parts;
                if depth_sorted || batch {
                    ordered.extend(
                        parts
                            .iter()
                            .enumerate()
                            .filter(|(_, part)| visibility.contains(part.instance))
                            .filter_map(|(index, part)| {
                                let depth = if depth_sorted {
                                    let order = objects[part.instance as usize].instance_order()?;
                                    camera.view_depth(order.origin)
                                } else {
                                    0.0
                                };
                                depth.is_finite().then_some((depth, index, part))
                            }),
                    );
                    uncollected = &[];
                }
                if depth_sorted {
                    ordered.sort_unstable_by(|(a_depth, a_index, _), (b_depth, b_index, _)| {
                        b_depth
                            .total_cmp(a_depth)
                            .then_with(|| a_index.cmp(b_index))
                    });
                }
                if batch
                    && let Some(table) = table
                    && batch_transparent_parts(camera, objects, table.rigid_bounds, &mut ordered)
                {
                    ordered.clear();
                    uncollected = &table.by_material;
                }
                uncollected
                    .iter()
                    .filter(move |part| {
                        visibility.contains(part.instance)
                            && (!depth_sorted
                                || objects[part.instance as usize]
                                    .instance_order()
                                    .is_some_and(|order| {
                                        camera.view_depth(order.origin).is_finite()
                                    }))
                    })
                    .chain(ordered.into_iter().map(|(_, _, part)| part))
            })
    }
}

impl InstanceKey {
    fn matches(&self, object: &SceneObject) -> bool {
        self.mesh.matches(&object.mesh)
            && self.order
                == object
                    .instance_order()
                    .map(|order| (order.group, order.ordinal))
            && self.reflected == object.is_reflected()
            && self.draws_transparent
                == (object.tint_alpha() > 0.0 && !object.mesh.blended_parts().is_empty())
    }
}

impl InstanceDrawPlan {
    fn matches(&self, objects: &[SceneObject]) -> bool {
        self.keys.len() == objects.len()
            && self
                .keys
                .iter()
                .zip(objects)
                .all(|(key, obj)| key.matches(obj))
    }
    fn new(objects: &[SceneObject], view: Option<&InstanceView>) -> Self {
        let mut draws: Vec<Range<u32>> = Vec::new();
        let mut keys = Vec::with_capacity(objects.len());
        let mut transparent = Vec::new();
        let mut table_indices = HashMap::new();
        let mut transparent_tables: Vec<TransparentTable> = Vec::new();
        let mut sorted_blends = Vec::new();
        let mut prepasses: [Vec<u32>; 2] = Default::default();
        let mut blended_depth = Vec::new();
        let mut transmissive = Vec::new();
        let mut rigid = true;
        let mut has_instance_rows = false;
        for (index, object) in objects.iter().enumerate() {
            let key = InstanceKey {
                mesh: MeshKey::from_mesh(&object.mesh),
                order: object
                    .instance_order()
                    .map(|order| (order.group, order.ordinal)),
                reflected: object.is_reflected(),
                draws_transparent: object.tint_alpha() > 0.0
                    && !object.mesh.blended_parts().is_empty(),
            };
            has_instance_rows |= key.order.is_some();
            let instance = index as u32;
            let (depth_prepasses, depth_transparency) = object.mesh.depth_participation();
            for (rows, enabled) in prepasses.iter_mut().zip(depth_prepasses) {
                if enabled {
                    rows.push(instance);
                }
            }
            if depth_transparency {
                blended_depth.push(instance);
            }
            if let Some(blur) = object.mesh.transmission_blur() {
                transmissive.push((
                    instance,
                    blur,
                    object.mesh.has_depth_writing_transmission(),
                    object.mesh.has_volume(),
                ));
            }
            if key.draws_transparent {
                let draws = if let Some(order) = object.instance_order() {
                    let table = *table_indices.entry(order.group).or_insert_with(|| {
                        transparent_tables.push(TransparentTable::default());
                        transparent_tables.len() - 1
                    });
                    &mut transparent_tables[table].ordered
                } else {
                    &mut transparent
                };
                for (blend_slot, &(part, [x, y, z])) in
                    object.mesh.blended_parts().iter().enumerate()
                {
                    let material = object.mesh.parts()[part].material;
                    let material = &object.mesh.materials()[material];
                    let ordered = material.blend_mode != MeshBlendMode::SourceOver
                        || material.depth_draw_mode == MeshDepthDraw::Always;
                    if ordered && sorted_blends.last() != Some(&instance) {
                        sorted_blends.push(instance);
                    }
                    draws.push(TransparentPart {
                        instance,
                        part,
                        blend_slot,
                        local_center: [x, y, z],
                    });
                }
            }
            keys.push(key);
            let instance_rigid =
                object.mesh.influences().is_none() && object.mesh.morph_geometry().is_none();
            rigid &= instance_rigid;
            // Preserve equal-depth scene order. Front-face winding is fixed per draw.
            match draws.last_mut() {
                Some(range)
                    if instance_rigid
                        && objects[range.start as usize].mesh == object.mesh
                        && (std::ptr::eq(
                            objects[range.start as usize].instance_lods(),
                            object.instance_lods(),
                        ) || objects[range.start as usize].instance_lods()
                            == object.instance_lods())
                        && objects[range.start as usize].is_reflected()
                            == object.is_reflected()
                        && view.is_none_or(|view| {
                            view.offsets[range.start as usize] == view.offsets[index]
                        }) =>
                {
                    range.end += 1;
                }
                _ => draws.push(instance..instance + 1),
            }
        }
        for table in &mut transparent_tables {
            table.ordered.sort_unstable_by_key(|part| {
                let ordinal = keys[part.instance as usize]
                    .order
                    .map_or(0, |(_, ordinal)| ordinal);
                (ordinal, part.instance, part.part)
            });
            if table.ordered.len() >= 4 {
                table.by_material = table.ordered.clone();
                table
                    .by_material
                    .sort_unstable_by_key(|part| (part.part, part.instance));
                let mesh = &objects[table.ordered[0].instance as usize].mesh;
                if matches!(mesh, Mesh3D::Imported(_))
                    && mesh.shader_displacement() == 0.0
                    && mesh.influences().is_none()
                    && mesh.morph_geometry().is_none()
                    && mesh.model_blend().is_none()
                    && table
                        .ordered
                        .iter()
                        .all(|part| objects[part.instance as usize].mesh == *mesh)
                {
                    table.rigid_bounds = Some(Bounds::new(mesh));
                }
            }
        }
        Self {
            keys,
            has_instance_rows,
            rigid,
            draws,
            transparent,
            transparent_tables,
            sorted_blends,
            prepasses,
            blended_depth,
            transmissive,
        }
    }
}

type ProjectedBounds = [[f64; 2]; 2];

// The table is contiguous in the scene transparency order. Only transpose
// part order across consecutive rows whose screen bounds are all disjoint.
fn batch_transparent_parts(
    camera: &SceneCamera,
    objects: &[SceneObject],
    rigid_bounds: Option<Bounds>,
    parts: &mut [(f32, usize, &TransparentPart)],
) -> bool {
    if parts.len() < 4 || camera.has_custom_projection() {
        return false;
    }
    let rows = camera.clip_rows();
    if rows[3][..3] != [0.0; 3] || rows[3][3] <= 0.0 {
        return false;
    }
    let mesh = &objects[parts[0].2.instance as usize].mesh;
    if !matches!(mesh, Mesh3D::Imported(_))
        || mesh
            .parts()
            .iter()
            .any(|part| part.topology != MeshTopology::Triangles)
        || mesh
            .materials()
            .iter()
            .any(|material| material.shader.is_some() || material.transmission_blur().is_some())
    {
        return false;
    }

    let projection = [rows[0], rows[1]].map(|row| row.map(f64::from));
    let mut rectangles = Vec::new();
    let mut previous = None;
    let mut projected_basis = None;
    for (start, (_, _, part)) in parts.iter().enumerate() {
        if previous == Some(part.instance) {
            continue;
        }
        previous = Some(part.instance);
        let object = &objects[part.instance as usize];
        if object.mesh != *mesh {
            return false;
        }
        let rect = if let Some(bounds) = rigid_bounds {
            let rows = object.transform_rows();
            let basis = rows.map(|[a, b, c, _]| [a, b, c]);
            if projected_basis
                .as_ref()
                .is_some_and(|(cached, _)| *cached != basis)
            {
                projected_basis = None;
            }
            let (_, prepared) = projected_basis
                .get_or_insert_with(|| (basis, bounds.project_basis(basis, projection)));
            let rect = prepared.translated(rows.map(|row| row[3]));
            if !rect.iter().flatten().all(|value| value.is_finite()) {
                return false;
            }
            rect
        } else {
            let mut rect = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
            for corner in object.bounds_corners() {
                let [x, y, z] = corner.map(f64::from);
                for (extent, [a, b, c, d]) in rect.iter_mut().zip(projection) {
                    let terms = [a * x, b * y, c * z, d];
                    let coordinate: f64 = terms.iter().sum();
                    if !coordinate.is_finite() {
                        return false;
                    }
                    // Pad proportionally to the terms so cancellation at large
                    // world coordinates cannot certify touching silhouettes.
                    let rounding = terms.into_iter().map(f64::abs).sum::<f64>()
                        * (16.0 * f64::from(f32::EPSILON));
                    extent[0] = extent[0].min(coordinate - rounding);
                    extent[1] = extent[1].max(coordinate + rounding);
                }
            }
            rect
        };
        rectangles.push((start, rect));
    }
    if rectangles.len() < 2 {
        return false;
    }

    let margin = 0.0001 * f64::from(rows[3][3]);
    let overlapping = |a: ProjectedBounds, b: ProjectedBounds| {
        a.into_iter()
            .zip(b)
            .all(|([a_min, a_max], [b_min, b_max])| {
                a_min <= b_max + margin && b_min <= a_max + margin
            })
    };
    let mut spatial: Vec<_> = rectangles.iter().map(|(_, bounds)| *bounds).collect();
    spatial.sort_unstable_by(|a, b| a[0][0].total_cmp(&b[0][0]));
    let mut sweep_budget = spatial.len().saturating_mul(32);
    let whole_table_disjoint = spatial.iter().enumerate().all(|(index, &a)| {
        spatial[index + 1..]
            .iter()
            .take_while(|b| a[0][1] + margin >= b[0][0])
            .all(|&b| {
                let available = sweep_budget != 0;
                sweep_budget = sweep_budget.saturating_sub(1);
                available && !overlapping(a, b)
            })
    });
    let by_part = |entry: &(f32, usize, &TransparentPart)| (entry.2.part, entry.2.instance);
    if whole_table_disjoint {
        return true;
    }

    // Bound the work in partially overlapping tables. A row that touches
    // the current batch begins the next batch in the original depth order.
    const MAX_PARTIAL_BATCH_ROWS: usize = 32;
    let mut first = 0;
    for (index, &(start, bounds)) in rectangles.iter().enumerate().skip(1) {
        if index - first == MAX_PARTIAL_BATCH_ROWS
            || rectangles[first..index]
                .iter()
                .any(|&(_, a)| overlapping(a, bounds))
        {
            parts[rectangles[first].0..start].sort_unstable_by_key(by_part);
            first = index;
        }
    }
    parts[rectangles[first].0..].sort_unstable_by_key(by_part);
    false
}

#[test]
fn resident_translation_patch_preserves_exact_words_and_rejects_other_edits() {
    let row = InstanceVertex {
        transform: [[0.; 4]; 3],
        color: Color(0xffffffff),
        tint_alpha: 1.,
        metadata: 3,
        lighting_index: 7,
    };
    let old = [row; 4];
    let mut moved = old;
    for (i, v) in moved.iter_mut().enumerate() {
        v.transform[0][3] = 1.25 + i as f32;
        v.transform[2][3] = -(i as f32);
    }
    let bytes = translation_patch(&old, &moved).unwrap();
    let words: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|w| u32::from_ne_bytes(w.try_into().unwrap()))
        .collect();
    assert_eq!(&words[..2], &[4, 5]);
    for i in 0..4 {
        assert_eq!(words[i + 2], moved[i].transform[0][3].to_bits());
        assert_eq!(words[i + 6], moved[i].transform[2][3].to_bits());
    }
    assert!(translation_patch(&old, &moved[1..]).is_none());
    assert!(translation_patch(&old, &old).is_none());
    let mut tiled = moved.repeat(4);
    tiled.push(moved[0]);
    let old_grid = vec![row; tiled.len()];
    let packed = translation_patch(&old_grid, &tiled).unwrap();
    assert_eq!(packed.len(), bytes.len());
    assert_eq!(
        u32::from_ne_bytes(packed[4..8].try_into().unwrap()),
        (4 << 3) | 5
    );
    assert_eq!(packed[8..], bytes[8..]);
    tiled[16].transform[2][3] = 0.125;
    assert_eq!(
        translation_patch(&old_grid, &tiled).unwrap().len(),
        8 + 8 * tiled.len()
    );
    moved[2].lighting_index = 9;
    assert!(translation_patch(&old, &moved).is_none());
}

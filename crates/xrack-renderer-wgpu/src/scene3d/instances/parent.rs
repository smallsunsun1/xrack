//! Compose a rigid table from absolute parent poses. Keep the CPU pose for
//! interaction, bounds, sorting and unsupported passes. No incremental matrix
//! multiplication: a long animation must never accumulate floating-point drift.
use super::{
    INSTANCE_STRIDE, InstanceBuffers, InstanceSelection, InstanceSet, InstanceVertex, SceneObject,
    Upload, VertexTransfers, buffer,
};
use std::sync::{Arc, OnceLock};
use xrack_painter::renderer::programs::DevicePrograms as _;

#[derive(Default)]
pub(super) struct Parents {
    pipeline: Option<wgpu::ComputePipeline>,
    // In-flight views may share immutable local rows, never a writable pose packet.
    pub(super) used: usize,
    bindings: [Option<PoseBinding>; 2],
    keys: Vec<Table>,
    descriptors: Vec<u8>,
    scratch: Vec<Group>,
    pub binding_hits: u64,
    spare: Vec<InstanceVertex>,
    // One bounded working set. Replacing it cannot alias a submitted frame.
    resident: Option<(Vec<Table>, wgpu::Buffer)>,
    candidate: Vec<Table>,
    pub dispatches: u64,
    pub instances: u64,
    pub bytes: u64,
    pub local_bytes: u64,
    pub patch_ranges: u64,
    pub patch_rows: u64,
    pub patch_scratch: Vec<u8>,
}

impl Parents {
    pub(super) fn invalidate_local(&mut self) {
        self.resident = None;
        self.bindings = Default::default();
        self.candidate.clear();
    }
}

struct PoseBinding {
    poses: wgpu::Buffer,
    target: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct Table {
    id: Option<u64>,
    first: u32,
    count: u32,
}

#[derive(PartialEq)]
struct Group {
    // Low bit is added at upload time, see compose_parents in WGSL.
    mask: u32,
    table: Table,
    start: usize,
    world: [[f32; 4]; 3],
}

impl InstanceBuffers {
    /// Consume the existing draw plan and populate the CPU mirror in the same
    /// pass as validation. No material regroup, visibility scan or secondary
    /// data upload is needed for a pure table move.
    pub(super) fn refresh_parents(
        &mut self,
        device: &wgpu::Device,
        (encoder, uploads): (&mut wgpu::CommandEncoder, &mut super::SceneUploads),
        objects: &Arc<[SceneObject]>,
        selected: &InstanceSelection,
    ) -> Option<Arc<InstanceSet>> {
        // A CPU pass following a resident draw needs a fresh mirror. Its
        // previous GPU transforms no longer equal the original CPU vertices.
        let promoted = self.sets.is_empty() && self.tables.front().is_some_and(|t| t.promoted);
        let old = if promoted {
            let front = self.tables.front()?;
            // The generic CPU mirror path may consume an old static seed.
            // A promoted pool owns a versioned local stream and must survive
            // the first frame of a different pool, even for identical meshes.
            if front.local.resident.is_some() {
                return None;
            }
            &front.set
        } else {
            self.sets.front()?
        };
        if old.vertices.len() != objects.len()
            || !old.rigid_stream()
            || old.selected != *selected
            || self.transfers.protected.contains(&old.buffer)
            || !super::super::instance_compact::eligible(
                device,
                objects.len() as u64 * INSTANCE_STRIDE,
            )
            || old.buffer.size() > device.limits().max_storage_buffer_binding_size
        {
            return None;
        }
        if self.reference
            || !objects
                .iter()
                .take(64)
                .any(|row| row.table_parent().is_some())
        {
            return None;
        }
        let mut vertices = std::mem::take(&mut self.transfers.parents.spare);
        vertices.clear();
        vertices.reserve(objects.len());
        let groups = groups(objects, old, selected, &mut vertices, promoted)?;
        let (buffer, _) = self.transfers.move_tables(
            device,
            (encoder, uploads),
            old,
            &groups,
            (objects, None),
        )?;
        let next = Arc::new(InstanceSet {
            source: Arc::downgrade(objects),
            selected: selected.clone(),
            vertices,
            plan: old.plan.clone(),
            view: None,
            data: None,
            lightmaps: None,
            lightmap_parameters: None,
            rigid_visibility: OnceLock::new(),
            frustum_queried: OnceLock::new(),
            buffer,
        });
        if promoted {
            self.tables.pop_front();
        }
        if let Some(old) = self.sets.pop_front().and_then(Arc::into_inner) {
            self.transfers.parents.spare = old.vertices;
        }
        self.sets.retain(|s| s.buffer != next.buffer);
        self.uploads += 1;
        Some(next)
    }
}

// The existing fourth word packs translation, selection, first active
// slot and exclusive end. A table has at most 4096 rows, so 14 bits suffice.
fn run_mask(first: u32, count: u32, selected: bool) -> u32 {
    (u32::from(selected) << 1) | (first << 2) | ((first + count) << 16)
}

fn groups(
    objects: &[SceneObject],
    old: &InstanceSet,
    selected: &InstanceSelection,
    vertices: &mut Vec<InstanceVertex>,
    force_pose: bool,
) -> Option<Vec<Group>> {
    let mut groups = Vec::new();
    let mut start = 0;
    while start < objects.len() {
        if groups.len() >= 64 {
            return None;
        }
        let head = &objects[start];
        let Some((id, first, world)) = head.table_parent() else {
            // Ordinary rigid siblings use one shared identity placement. A
            // moving barrier no longer invalidates every vehicle stream.
            let a = &old.vertices[start];
            let b = InstanceVertex::from_object(head, selected);
            if head.lightmap.is_some()
                || head.instance_data() != [0.; 4]
                || !old.plan.keys[start].matches(head)
                || a.color != b.color
                || a.tint_alpha != b.tint_alpha
                || a.metadata != b.metadata
                || a.lighting_index != b.lighting_index
            {
                return None;
            }
            vertices.push(b);
            if force_pose || a.transform != b.transform {
                groups.push(Group {
                    mask: run_mask(0, 1, selected.contains(head)),
                    table: Table {
                        id: None,
                        first: 0,
                        count: 1,
                    },
                    start,
                    world: b.transform,
                });
            }
            start += 1;
            continue;
        };
        let mut end = start;
        let mut edits = 0;
        while end < objects.len() && head.shares_table_parent(&objects[end]) {
            if objects[end].instance_order()?.ordinal != first + (end - start) as u32 {
                return None;
            }
            let object = &objects[end];
            if object.instance_data() != [0.; 4]
                || object.lightmap.is_some()
                || !old.plan.keys[end].matches(object)
            {
                return None;
            }
            let a = &old.vertices[end];
            let b = InstanceVertex::from_object(object, selected);
            vertices.push(b);
            if a.color != b.color
                || a.tint_alpha != b.tint_alpha
                || a.metadata != b.metadata
                || a.lighting_index != b.lighting_index
            {
                return None;
            }
            edits += usize::from(force_pose || a.transform != b.transform);
            end += 1;
        }
        if edits > 0 {
            // Leave sparse and fragmented changes to the existing range patches.
            if edits < (end - start).div_ceil(2) || end - start < 128 {
                return None;
            }
            groups.push(Group {
                mask: run_mask(0, (end - start) as u32, selected.contains(head)),
                table: Table {
                    id: Some(id),
                    first,
                    count: (end - start) as u32,
                },
                start,
                world,
            });
        }
        start = end;
    }
    groups
        .iter()
        .any(|g| g.table.id.is_some())
        .then_some(groups)
}

impl VertexTransfers {
    fn move_tables(
        &mut self,
        device: &wgpu::Device,
        (encoder, uploads): (&mut wgpu::CommandEncoder, &mut super::SceneUploads),
        old: &InstanceSet,
        groups: &[Group],
        (objects, layout): (&[SceneObject], Option<&TableProjection>),
    ) -> Option<(wgpu::Buffer, Upload)> {
        if groups.len() > device.limits().max_compute_workgroups_per_dimension as usize {
            return None;
        }
        let state = &mut self.parents;
        let tables = &mut state.keys;
        tables.clear();
        let mut offsets = [0u32; 64];
        let descriptors = &mut state.descriptors;
        descriptors.clear();
        let mut total = 0u32;
        let mut max_count = 0;
        let translations = groups.iter().all(|g| {
            g.world.iter().enumerate().all(|(i, row)| {
                row[..3]
                    .iter()
                    .enumerate()
                    .all(|(j, &v)| v == if i == j { 1. } else { 0. })
            })
        });
        for group in groups {
            let source = match tables.iter().position(|t| *t == group.table) {
                Some(i) => offsets[i],
                None => {
                    let offset = total;
                    offsets[tables.len()] = offset;
                    tables.push(group.table);
                    total += group.table.count;
                    offset
                }
            };
            for word in [
                group.start as u32,
                source,
                group.table.count,
                group.mask | u32::from(translations),
            ] {
                descriptors.extend(word.to_ne_bytes());
            }
            if translations {
                for row in group.world {
                    descriptors.extend(row[3].to_ne_bytes());
                }
                descriptors.extend(0u32.to_ne_bytes());
            } else {
                for v in group.world.into_iter().flatten() {
                    descriptors.extend(v.to_ne_bytes());
                }
            }
            max_count = max_count.max(group.table.count);
        }
        // The same pool can be mounted on several meshes. Patch a local
        // matrix once, before composing any of the destination ranges.
        // Copies are recorded in encoder order, including sibling viewports.
        let live = |table: &Table| {
            let index = groups.iter().position(|g| g.table == *table)?;
            let (_, _, head) = layout?.runs().nth(index)?;
            head.instance_edits()
                .map(|(_, prev, dirty)| (head, prev, dirty))
        };
        if let Some((prior, local)) = &mut state.resident
            && prior.len() == tables.len()
            && prior
                .iter()
                .zip(tables.iter())
                .any(|(a, b)| a.count < b.count)
            && prior.iter().zip(tables.iter()).all(|(a, b)| {
                a == b
                    || (a.first == b.first
                        && a.count <= b.count
                        && live(b).is_some_and(|(_, prev, _)| a.id == Some(prev) || a.id == b.id))
            })
        {
            let grown = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Grown local transforms"),
                size: u64::from(total) * 48,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut from = 0;
            for (index, (old, new)) in prior.iter_mut().zip(tables.iter()).enumerate() {
                let to = u64::from(offsets[index]) * 48;
                let len = u64::from(old.count) * 48;
                encoder.copy_buffer_to_buffer(local, from, &grown, to, len);
                from += len;
                if old.count < new.count {
                    let (head, _, _) = live(new)?;
                    let mut tail = Vec::new();
                    for j in old.count..new.count {
                        let Some(pose) = head.local_rows_at((new.first + j) as usize) else {
                            break;
                        };
                        tail.extend(pose.into_iter().flatten().flat_map(f32::to_ne_bytes));
                    }
                    if let Some(size) = wgpu::BufferSize::new(tail.len() as u64) {
                        uploads.copy(device, encoder, &grown, to + len, &tail, size);
                        self.bytes += size.get();
                        state.local_bytes += size.get();
                    }
                    old.count = new.count;
                }
            }
            *local = grown;
            state.bindings = Default::default();
        }
        if let Some((prior, local)) = &mut state.resident
            && prior != tables
            && prior.len() == tables.len()
            && prior.iter().zip(tables.iter()).all(|(old, new)| {
                old == new
                    || (old.first == new.first
                        && old.count == new.count
                        && live(new).is_some_and(|(_, prev, _)| Some(prev) == old.id))
            })
        {
            for (index, (old, new)) in prior.iter().zip(tables.iter()).enumerate() {
                if old == new {
                    continue;
                }
                let (head, _, dirty) = live(new)?;
                for range in dirty {
                    let start = range.start.max(new.first as usize);
                    let end = range.end.min((new.first + new.count) as usize);
                    if start >= end {
                        continue;
                    }
                    let bytes = &mut state.patch_scratch;
                    bytes.clear();
                    for row in start..end {
                        for v in head.local_rows_at(row)?.into_iter().flatten() {
                            bytes.extend(v.to_ne_bytes());
                        }
                    }
                    let offset = u64::from(offsets[index] + (start as u32 - new.first)) * 48;
                    let size = wgpu::BufferSize::new(bytes.len() as u64)?;
                    uploads.copy(device, encoder, local, offset, bytes, size);
                    state.patch_ranges += 1;
                    state.patch_rows += (end - start) as u64;
                    state.local_bytes += size.get();
                    self.bytes += size.get();
                }
            }
            prior.clone_from(tables);
        }
        if !state
            .resident
            .as_ref()
            .is_some_and(|(keys, _)| keys == tables)
        {
            // A stream that regenerates its local table every tick must
            // not upload a second full matrix stream on every frame.
            if (state.resident.is_some() || !state.candidate.is_empty())
                && state.candidate != *tables
                && !tables.iter().any(|t| live(t).is_some())
            {
                state.candidate.clone_from(tables);
                return None;
            }
            state.candidate.clear();
            let mut bytes = Vec::with_capacity(total as usize * 48);
            for table in tables.iter() {
                if table.id.is_none() {
                    for v in [1.0f32, 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.] {
                        bytes.extend(v.to_ne_bytes());
                    }
                    continue;
                }
                if let Some((head, _, _)) = live(table) {
                    // Skipped snapshots or a new table. Never apply a delta
                    // against an unrelated version. Vacant tail slots stay
                    // masked and any subsequent insertion marks them dirty.
                    for row in table.first..table.first + table.count {
                        let pose = head.local_rows_at(row as usize).unwrap_or_default();
                        for v in pose.into_iter().flatten() {
                            bytes.extend(v.to_ne_bytes());
                        }
                    }
                    continue;
                }
                let start = groups.iter().find(|g| g.table == *table)?.start;
                for object in &objects[start..start + table.count as usize] {
                    for v in object.local_instance_rows()?.into_iter().flatten() {
                        bytes.extend(v.to_ne_bytes());
                    }
                }
            }
            let local = buffer(
                device,
                "Local instance matrices",
                &bytes,
                wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
            );
            self.bytes += bytes.len() as u64;
            state.local_bytes += bytes.len() as u64;
            state.bindings = Default::default();
            state.resident = Some((tables.clone(), local));
        }
        let (_, local) = state.resident.as_ref()?;
        let pipeline = state.pipeline.get_or_insert_with(|| {
            let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Rigid instance parent transforms"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../instance_compact.wgsl").into()),
            });
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Compose instance transforms"),
                layout: None,
                module: &module,
                entry_point: Some("compose_parents"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let mut transient = None;
        let entry = state.bindings.get_mut(state.used).unwrap_or(&mut transient);
        state.used += 1;
        let packet = if let Some(cached) = entry.as_ref()
            && cached.target == old.buffer
            && cached.poses.size() == descriptors.len() as u64
            && super::SceneUploads::supported(device)
            && let Some(size) = wgpu::BufferSize::new(descriptors.len() as u64)
        {
            uploads.copy(device, encoder, &cached.poses, 0, descriptors, size);
            state.binding_hits += 1;
            cached
        } else {
            let poses = buffer(
                device,
                "Instance parent poses",
                descriptors,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            );
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Resident table parents"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: poses.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: old.buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: local.as_entire_binding(),
                    },
                ],
            });
            entry.insert(PoseBinding {
                poses,
                target: old.buffer.clone(),
                bind,
            })
        };
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("Compose rigid table parents"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &packet.bind, &[]);
        pass.dispatch_workgroups(max_count.div_ceil(32), groups.len() as u32, 1);
        self.bytes += descriptors.len() as u64;
        state.dispatches += 1;
        state.instances += groups.iter().map(|g| u64::from(g.table.count)).sum::<u64>();
        state.bytes += descriptors.len() as u64;
        self.patches += 1;
        Some((old.buffer.clone(), Upload::Patched))
    }
}

use super::{ColorPlan, InstanceGpu, InstanceStreamRow};
use xrack_runtime::scene3d::{SceneGeometry, TableProjection};

/// A previous successful opaque GPU pass proves the immutable vertex layout.
/// On promotion its buffer leaves the ordinary CPU-mirror cache. Never use
/// the seed's poses for picking, bounds, visibility or incremental uploads.
#[derive(Default)]
struct LocalRows {
    resident: Option<(Vec<Table>, wgpu::Buffer)>,
    bindings: [Option<PoseBinding>; 2],
}
impl LocalRows {
    fn exchange(&mut self, state: &mut Parents) {
        std::mem::swap(&mut self.resident, &mut state.resident);
        std::mem::swap(&mut self.bindings, &mut state.bindings);
    }
    fn bytes(&self) -> u64 {
        self.resident.as_ref().map_or(0, |(_, b)| b.size())
            + self
                .bindings
                .iter()
                .flatten()
                .map(|b| b.poses.size())
                .sum::<u64>()
    }
}

pub(super) struct Tables {
    local: LocalRows,
    layout: Arc<TableProjection>,
    templates: Arc<SceneGeometry>,
    set: Arc<InstanceSet>,
    promoted: bool,
    last: Vec<Group>,
}

pub(in crate::scene3d) struct TableDraw {
    pub seed: Arc<TableProjection>,
    pub after_shadows: Vec<super::super::instance_compact::VisibilityPass>,
    pub templates: Arc<SceneGeometry>,
    pub set: Arc<InstanceSet>,
    pub plan: Arc<ColorPlan>,
    pub selected: bool,
}

impl InstanceBuffers {
    // The live CPU snapshot never includes spare rows. Only the GPU's
    // immutable draw metadata is rebuilt when the high water mark grows.
    fn grow_table(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (layout, selection, limit): (&TableProjection, &InstanceSelection, u64),
        camera: &super::super::SceneCamera,
        stats: &mut super::super::SceneDrawStats,
    ) -> Option<usize> {
        let max = limit
            .min(device.limits().max_storage_buffer_binding_size)
            .min(device.limits().max_buffer_size);
        for (index, entry) in self.tables.iter_mut().enumerate() {
            if !entry
                .set
                .buffer
                .usage()
                .contains(wgpu::BufferUsages::COPY_SRC)
                || entry
                    .templates
                    .layer_visibility(camera.layer_mask())
                    .is_some()
                || (!entry.promoted && !self.sets.iter().any(|s| Arc::ptr_eq(s, &entry.set)))
            {
                continue;
            }
            let Some((seed, templates)) = layout.grown_seed(
                &entry.layout,
                &entry.templates,
                (max / INSTANCE_STRIDE) as usize,
            ) else {
                continue;
            };
            let size = seed.row_count() as u64 * INSTANCE_STRIDE;
            if !super::super::instance_compact::eligible(device, size) {
                continue;
            }
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Grown resident rows"),
                size,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            // Initialize the unused tail via the same host vertex format.
            // The pose dispatch rewrites its selection and inactive bits.
            let mut tail = Vec::new();
            let set = InstanceSet::new(
                device,
                templates.objects(),
                selection,
                (None, None),
                None,
                None,
                |vertices| {
                    for ((old_start, len, _), (start, count, _)) in
                        entry.layout.runs().zip(seed.runs())
                    {
                        let copied = len as u64 * INSTANCE_STRIDE;
                        encoder.copy_buffer_to_buffer(
                            &entry.set.buffer,
                            old_start as u64 * INSTANCE_STRIDE,
                            &buffer,
                            start as u64 * INSTANCE_STRIDE,
                            copied,
                        );
                        stats.resident_migrated_bytes += copied;
                        tail.clear();
                        for row in &vertices[start + len..start + count] {
                            row.pack(&mut tail);
                        }
                        if !tail.is_empty() {
                            let init = super::buffer(
                                device,
                                "New slot metadata",
                                &tail,
                                wgpu::BufferUsages::COPY_SRC,
                            );
                            encoder.copy_buffer_to_buffer(
                                &init,
                                0,
                                &buffer,
                                (start + len) as u64 * INSTANCE_STRIDE,
                                tail.len() as u64,
                            );
                            self.transfers.bytes += tail.len() as u64;
                        }
                    }
                    buffer
                },
            );
            self.transfers.allocations += 1;
            self.sets.retain(|s| s.buffer != entry.set.buffer);
            // Preserve the local buffer for device-side migration but
            // release the old destination captured by the bind groups.
            let local = LocalRows {
                resident: entry.local.resident.take(),
                ..Default::default()
            };
            *entry = Tables {
                local,
                layout: seed,
                templates,
                set: Arc::new(set),
                promoted: true,
                last: Vec::new(),
            };
            stats.resident_growths += 1;
            return Some(index);
        }
        None
    }

    pub(super) fn publish_table_memory(&self, stats: &mut super::super::SceneDrawStats) {
        let parents = &self.transfers.parents;
        stats.resident_table_slots = self.tables.len() as u64;
        // Two views with different selection can share the same geometry
        // and draw plan while owning separate vertex storage. Count the
        // shared backing arrays once, without allocating a pointer set.
        let mut bytes = 0usize;
        for (index, entry) in self.tables.iter().enumerate() {
            let mut prior = self.tables.iter().take(index);
            if !prior
                .clone()
                .any(|t| Arc::ptr_eq(t.templates.objects(), entry.templates.objects()))
            {
                bytes += entry.templates.len() * size_of::<SceneObject>();
            }
            if !prior.any(|t| Arc::ptr_eq(&t.set.plan, &entry.set.plan)) {
                bytes += entry.set.plan.keys.capacity() * size_of::<super::InstanceKey>();
            }
            bytes += entry.set.vertices.capacity() * size_of::<InstanceVertex>()
                + entry.last.capacity() * size_of::<Group>();
        }
        stats.resident_table_cpu_bytes = (bytes + parents.patch_scratch.capacity()) as u64;
        stats.resident_patch_ranges = parents.patch_ranges;
        stats.resident_patch_rows = parents.patch_rows;
        stats.resident_table_gpu_bytes = self
            .tables
            .iter()
            .map(|entry| entry.set.buffer.size() + entry.local.bytes())
            .sum::<u64>()
            + parents
                .resident
                .as_ref()
                .map_or(0, |(_, buffer)| buffer.size())
            + parents
                .bindings
                .iter()
                .flatten()
                .map(|binding| binding.poses.size())
                .sum::<u64>();
    }

    pub(in crate::scene3d) fn enforce_budget(
        &mut self,
        limit: u64,
        stats: &mut super::super::SceneDrawStats,
    ) {
        self.publish_table_memory(stats);
        while stats.resident_table_gpu_bytes > limit {
            if self.tables.len() <= 1 {
                self.trim_tables(stats);
                break;
            }
            let Some(entry) = self.tables.pop_back() else {
                break;
            };
            stats.resident_table_evictions += 1;
            self.sets.retain(|set| set.buffer != entry.set.buffer);
            let parents = &mut self.transfers.parents;
            for binding in &mut parents.bindings {
                if binding
                    .as_ref()
                    .is_some_and(|b| b.target == entry.set.buffer)
                {
                    *binding = None;
                }
            }
            self.transfers.protected.clear();
            self.resident_batches = None;
            self.lod_commands = None;
            self.frustum.trim();
            self.cancel_visibility();
            self.materials = Default::default();
            self.publish_table_memory(stats);
        }
    }

    pub(in crate::scene3d) fn trim_tables(&mut self, stats: &mut super::super::SceneDrawStats) {
        stats.resident_table_evictions += self.tables.len() as u64;
        self.discard_staged_uploads();
        self.materials = Default::default();
        self.frustum.trim();
        let parents = &mut self.transfers.parents;
        parents.spare = Vec::new();
        parents.resident = None;
        parents.candidate = Vec::new();
        parents.bindings = Default::default();
        parents.scratch = Vec::new();
        parents.keys = Vec::new();
        parents.descriptors = Vec::new();
        parents.patch_scratch = Vec::new();
        self.publish_table_memory(stats);
    }

    pub(in crate::scene3d) fn remember_tables(
        &mut self,
        layout: &Arc<TableProjection>,
        geometry: &Arc<SceneGeometry>,
        set: &Arc<InstanceSet>,
        stats: &mut super::super::SceneDrawStats,
    ) {
        if self.reference
            || !set.supports_gpu_frustum()
            || layout.row_count() != geometry.len()
            || !std::ptr::eq(set.source.as_ptr(), Arc::as_ptr(geometry.objects()))
            || !geometry.allows_table_reuse()
            || layout
                .runs()
                .any(|(start, _, head)| &geometry.objects()[start] != head)
        {
            return;
        }
        self.tables.retain(|entry| {
            entry.set.buffer != set.buffer
                && (entry.promoted || self.sets.iter().any(|s| Arc::ptr_eq(s, &entry.set)))
        });
        if self.tables.len() == super::MAX_RETAINED_SETS {
            self.tables.pop_back();
            stats.resident_table_evictions += 1;
        }
        stats.resident_table_seeds += 1;
        self.tables.push_front(Tables {
            local: LocalRows::default(),
            last: Vec::new(),
            layout: layout.clone(),
            templates: geometry.clone(),
            set: set.clone(),
            promoted: false,
        });
    }

    pub(in crate::scene3d) fn resident_draw(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        (layout, selection, budget): (&TableProjection, &InstanceSelection, u64),
        meshes: &mut super::super::MeshCache,
        (camera, size): (&super::SceneCamera, [u32; 2]),
        (casters, depth_consumer): (bool, bool),
        stats: &mut super::super::SceneDrawStats,
    ) -> Option<TableDraw> {
        let adaptive = layout
            .runs()
            .any(|(_, _, head)| !head.instance_lods().is_empty());
        if self.reference {
            return None;
        }
        if !self
            .tables
            .iter()
            .any(|entry| layout.fits_within(&entry.layout))
        {
            self.grow_table(device, encoder, (layout, selection, budget), camera, stats)?;
        }
        let mut groups = std::mem::take(&mut self.transfers.parents.scratch);
        let mut match_index = None;
        for (index, candidate) in self.tables.iter().enumerate() {
            if !layout.fits_within(&candidate.layout)
                || candidate
                    .templates
                    .layer_visibility(camera.layer_mask())
                    .is_some()
                || candidate.set.buffer.size() > device.limits().max_storage_buffer_binding_size
                || (!candidate.promoted
                    && !self.sets.iter().any(|s| Arc::ptr_eq(s, &candidate.set)))
            {
                continue;
            }
            groups.clear();
            for ((start, capacity, base), (_, count, head)) in
                candidate.layout.runs().zip(layout.runs())
            {
                let (id, first, world, skip) = match (base.table_parent(), head.table_parent()) {
                    (Some((_, offset, _)), Some((id, first, world))) => {
                        (Some(id), offset, world, first - offset)
                    }
                    (None, None) => (None, 0, head.transform_rows(), 0),
                    _ => return None,
                };
                groups.push(Group {
                    mask: run_mask(skip, count as u32, selection.contains(head)),
                    table: Table {
                        id,
                        first,
                        count: capacity as u32,
                    },
                    start,
                    world,
                });
            }
            // Another viewport may read an in-flight buffer, but it cannot
            // change the pose or highlighted rows until the next frame.
            if self.transfers.protected.contains(&candidate.set.buffer) && candidate.last != groups
            {
                continue;
            }
            match_index = Some(index);
            break;
        }
        let Some(index) = match_index else {
            self.transfers.parents.scratch = groups;
            return None;
        };
        if index != 0 {
            self.tables.make_contiguous()[..=index].rotate_right(1);
        }
        let resident = self.tables.front_mut()?;
        let set = resident.set.clone();
        let seed = resident.layout.clone();
        let templates = resident.templates.clone();
        if !resident.promoted {
            self.sets.retain(|s| s.buffer != set.buffer);
            resident.promoted = true;
        }
        let shared = resident.last == groups;
        if !shared {
            // Keep mutable pool revisions with the resident layout. Swapping
            // worlds must not replace the previous chunk's dirty-row base.
            let pooled = layout.runs().any(|(_, _, o)| o.instance_edits().is_some());
            if pooled {
                resident.local.exchange(&mut self.transfers.parents);
            }
            let moved = self.transfers.move_tables(
                device,
                (encoder, uploads),
                &set,
                &groups,
                (templates.objects(), Some(layout)),
            );
            if pooled {
                resident.local.exchange(&mut self.transfers.parents);
            }
            moved?;
            std::mem::swap(&mut resident.last, &mut groups);
            self.uploads += 1;
        }
        self.transfers.parents.scratch = groups;
        self.transfers.use_buffer(&set.buffer);
        // Buffer identity is stable, but every pose was replaced. Reuse the
        // immutable batch descriptors, never the preceding visibility result.
        self.recorded = None;
        // Shadow depth reads the unpermuted source. Only the camera can
        // use material occlusion. Early depth and AO must see visibility first.
        let late = casters && !depth_consumer && set.plan.prepasses.iter().all(Vec::is_empty);
        self.retain_shadow_rows(casters && !late);
        self.frustum.deferred = late.then(|| Vec::with_capacity(3));
        // Match the ordinary camera path: full caster geometry is the
        // primary mesh. A depth-only camera without shadows can use the
        // same per-level bins as its color pass.
        let visible = if adaptive && !casters {
            Some(self.lod_plan(
                (device, queue, encoder, uploads),
                &set,
                templates.objects(),
                meshes,
                camera,
                stats,
            )?)
        } else if !depth_consumer && (!casters || late) {
            self.material_plan(
                (device, queue, encoder, uploads),
                &set,
                (templates.objects(), Some((layout, &seed))),
                meshes,
                (camera, size),
                stats,
            )
        } else {
            None
        };
        let after_shadows = self.frustum.deferred.take().unwrap_or_default();
        let plan = visible.or_else(|| {
            // Without a material occluder the ordinary frustum stream
            // retains both partitions for the shadow draw.
            self.retain_shadow_rows(casters);
            let plan = self.frustum_plan(
                (device, queue, encoder, uploads),
                &set,
                templates.objects(),
                meshes,
                camera,
                stats,
            )?;
            stats.gpu_frustum_candidates += layout.row_count() as u64;
            stats.gpu_frustum_batches += set.draw_ranges().len() as u64;
            Some(plan)
        });
        let plan = plan?;
        stats.deferred_visibility_views += u64::from(!after_shadows.is_empty());
        self.recorded = None;
        stats.resident_shared_views += u64::from(shared);
        stats.resident_selected_views += u64::from(!selection.is_empty());
        stats.resident_inactive_rows += (seed.row_count() - layout.row_count()) as u64;
        stats.resident_table_views += 1;
        stats.resident_table_rows += layout.row_count() as u64;
        stats.resident_table_runs += layout.runs().len() as u64;
        Some(TableDraw {
            seed,
            after_shadows,
            selected: !selection.is_empty(),
            templates,
            set,
            plan,
        })
    }
}

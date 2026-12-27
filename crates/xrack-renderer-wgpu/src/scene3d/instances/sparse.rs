//! Incremental updates of opaque, independently placed mesh rows. Revision
//! numbers certify the predecessor. A pointer or row count alone cannot.
use super::*;
use crate::scene3d::{
    MeshCache, SceneDrawStats, instance_compact::Indirect, render_world::draws::DrawTable,
};

const MAX_SPANS: usize = 128;

#[derive(Default)]
pub(super) struct Sparse {
    resident: Option<(u64, Weak<InstanceSet>)>,
    commands: Option<Commands>,
    pub(super) used: bool,
    frames: u64,
    rows: u64,
    nodes: u64,
    tests: u64,
    queries: u64,
    reused: u64,
    writes: u64,
}

struct Commands {
    revision: u64,
    plan: Weak<InstanceDrawPlan>,
    camera: SceneCamera,
    spans: Vec<Range<u32>>,
    counts: Vec<u32>,
    args: wgpu::Buffer,
}

impl Sparse {
    pub(super) fn invalidate(&mut self) {
        self.resident = None;
        self.commands = None;
    }

    pub(super) fn publish(&self, stats: &mut SceneDrawStats) {
        stats.sparse_instance_frames = self.frames;
        stats.sparse_instance_rows = self.rows;
        stats.sparse_bvh_nodes = self.nodes;
        stats.sparse_frustum_rows = self.tests;
        stats.sparse_frustum_queries = self.queries;
        stats.sparse_indirect_reuses = self.reused;
        stats.sparse_indirect_writes = self.writes;
    }

    pub(super) fn visibility(
        &mut self,
        geometry: &SceneGeometry,
        camera: &SceneCamera,
    ) -> Arc<SceneVisibility> {
        let (mask, work) = geometry.retained_visibility(camera);
        if let Some(count) = work {
            self.queries += 1;
            self.tests += count as u64;
        }
        mask
    }
}

// Keep sorted, disjoint visible spans without scanning the bitset again.
// Joining and splitting are bounded by the draw budget, not the model size.
fn update(spans: &mut Vec<Range<u32>>, row: u32, visible: bool) {
    let at = spans.partition_point(|r| r.end <= row);
    let inside = spans.get(at).is_some_and(|r| r.contains(&row));
    if visible == inside {
        return;
    }
    if inside {
        let range = spans.remove(at);
        if row + 1 < range.end {
            spans.insert(at, row + 1..range.end);
        }
        if range.start < row {
            spans.insert(at, range.start..row);
        }
    } else {
        let left = at > 0 && spans[at - 1].end == row;
        let right = spans.get(at).is_some_and(|r| r.start == row + 1);
        match (left, right) {
            (true, true) => {
                let end = spans.remove(at).end;
                spans[at - 1].end = end;
            }
            (true, false) => spans[at - 1].end += 1,
            (false, true) => spans[at].start = row,
            (false, false) => spans.insert(at, row..row + 1),
        }
    }
}

fn write(
    (device, queue, encoder, uploads): InstanceGpu<'_>,
    target: &wgpu::Buffer,
    offset: u64,
    bytes: &[u8],
) {
    if SceneUploads::supported(device)
        && let Some(size) = wgpu::BufferSize::new(bytes.len() as u64)
    {
        uploads.copy(device, encoder, target, offset, bytes, size);
    } else {
        queue.write_buffer(target, offset, bytes);
    }
}

impl InstanceBuffers {
    pub(in crate::scene3d) fn get_projected(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        objects: &Arc<[SceneObject]>,
        geometry: Option<&Arc<SceneGeometry>>,
        selected: &InstanceSelection,
        sample: Option<&xrack_runtime::TranslationSample>,
    ) -> Arc<InstanceSet> {
        let Some(geometry) = geometry.filter(|g| Arc::ptr_eq(g.objects(), objects)) else {
            return self.sampled((device, queue, encoder, uploads), objects, selected, sample);
        };
        let Some(revision) = geometry.stream_revision() else {
            return self.sampled((device, queue, encoder, uploads), objects, selected, sample);
        };
        let set = if let Some(set) =
            self.patch_projected((device, queue, encoder, uploads), geometry, selected)
        {
            self.transfers.use_buffer(&set.buffer);
            self.sets.push_front(set.clone());
            set
        } else {
            self.sampled((device, queue, encoder, uploads), objects, selected, sample)
        };
        self.sparse.resident = Some((revision, Arc::downgrade(&set)));
        set
    }

    fn patch_projected(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        geometry: &SceneGeometry,
        selected: &InstanceSelection,
    ) -> Option<Arc<InstanceSet>> {
        let (previous, key) = self.sparse.resident.as_ref()?;
        let dirty = geometry.changed_objects_since(*previous)?;
        let objects = geometry.objects();
        let index = self
            .sets
            .iter()
            .position(|s| Arc::as_ptr(s) == key.as_ptr())?;
        let old = &self.sets[index];
        if !old.rigid_stream()
            || old.selected != *selected
            || old.vertices.len() != objects.len()
            || dirty.len() > objects.len() / 4
            || self.transfers.protected.contains(&old.buffer)
            || Arc::strong_count(old) != 1
        {
            return None;
        }
        // Validate all material and layout dependencies before the first write.
        for &row in dirty {
            let obj = objects.get(row as usize)?;
            if !old.plan.keys[row as usize].matches(obj)
                || obj.lightmap.is_some()
                || obj.instance_data() != [0.; 4]
            {
                return None;
            }
        }
        let mut set = Arc::try_unwrap(self.sets.remove(index)?).ok()?;
        let mut bytes = Vec::new();
        let mut first = None;
        let mut uploaded = false;
        for &row in dirty {
            let i = row as usize;
            let vertex = InstanceVertex::from_object(&objects[i], selected);
            if set.vertices[i] == vertex {
                continue;
            }
            if let Some(start) = first
                && start + bytes.len() as u64 != u64::from(row) * INSTANCE_STRIDE
            {
                write(
                    (device, queue, encoder, uploads),
                    &set.buffer,
                    start,
                    &bytes,
                );
                self.transfers.bytes += bytes.len() as u64;
                bytes.clear();
                first = None;
            }
            first.get_or_insert(u64::from(row) * INSTANCE_STRIDE);
            vertex.pack(&mut bytes);
            set.vertices[i] = vertex;
            uploaded = true;
        }
        if let Some(start) = first {
            write(
                (device, queue, encoder, uploads),
                &set.buffer,
                start,
                &bytes,
            );
            self.transfers.bytes += bytes.len() as u64;
        }
        self.transfers.patches += u64::from(uploaded);
        self.uploads += u64::from(uploaded);
        self.sparse.frames += 1;
        self.sparse.rows += dirty.len() as u64;
        self.sparse.nodes += geometry.refitted_bvh_nodes() as u64;
        set.source = Arc::downgrade(objects);
        set.rigid_visibility.take();
        set.frustum_queried.take();
        self.sets.retain(|s| s.buffer != set.buffer);
        Some(Arc::new(set))
    }

    /// Bind the original vertex stream at each run's first row. Only the
    /// instance count goes into the indirect buffer, so moving an instance
    /// within the same visible region writes no command data at all.
    pub(in crate::scene3d) fn sparse_plan(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        geometry: &SceneGeometry,
        set: &Arc<InstanceSet>,
        meshes: &mut MeshCache,
        camera: &SceneCamera,
    ) -> Option<Arc<ColorPlan>> {
        let revision = geometry.stream_revision()?;
        let [range] = set.draw_ranges() else {
            return None;
        };
        if self.sparse.used
            || !set.supports_gpu_frustum()
            || range.start != 0
            || range.end as usize != geometry.len()
            || !geometry[0].instance_lods().is_empty()
        {
            return None;
        }
        let mesh = meshes.get(device, queue, &geometry[0].mesh);
        let [part] = mesh.parts.as_slice() else {
            return None;
        };
        if part.surface.blend
            || part.surface.transmission
            || part.surface.topology != MeshTopology::Triangles
        {
            return None;
        }
        let mask = self.sparse.visibility(geometry, camera);
        let mut commands = if let Some(mut cached) = self.sparse.commands.take()
            && cached.plan.as_ptr() == Arc::as_ptr(&set.plan)
            && cached.camera.same_frustum(camera)
            && (cached.revision == revision
                || geometry.changed_objects_since(cached.revision).is_some())
        {
            for &row in geometry
                .changed_objects_since(cached.revision)
                .unwrap_or_default()
            {
                update(&mut cached.spans, row, mask.contains(row));
                if cached.spans.len() > MAX_SPANS {
                    return None;
                }
            }
            cached.revision = revision;
            cached
        } else {
            let spans: Vec<_> = mask.runs(range.clone()).take(MAX_SPANS + 1).collect();
            if spans.len() > MAX_SPANS {
                return None;
            }
            Commands {
                revision,
                plan: Arc::downgrade(&set.plan),
                camera: *camera,
                spans,
                counts: Vec::new(),
                args: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("XRack retained draw arguments"),
                    size: DrawTable::PARTS.offset(MAX_SPANS as u64),
                    usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            }
        };
        let mut starts = Vec::with_capacity(commands.spans.len());
        let mut draws = Vec::with_capacity(commands.spans.len());
        for (slot, span) in commands.spans.iter().enumerate() {
            let offset = DrawTable::PARTS.offset(slot as u64);
            let count = span.len() as u32;
            if commands.counts.get(slot).copied() != Some(count) {
                let mut bytes = Vec::with_capacity(20);
                DrawTable::append_parts(&mut bytes, &mesh.parts);
                bytes[4..8].copy_from_slice(&count.to_ne_bytes());
                write(
                    (device, queue, encoder, uploads),
                    &commands.args,
                    offset,
                    &bytes,
                );
                if slot == commands.counts.len() {
                    commands.counts.push(count);
                } else {
                    commands.counts[slot] = count;
                }
                self.sparse.writes += 1;
            } else {
                self.sparse.reused += 1;
            }
            starts.push(offset);
            draws.push(ColorDraw {
                shared_skin: false,
                source: span.start,
                instances: span.clone(),
                compacted: true,
            });
        }
        let args = commands.args.clone();
        self.sparse.commands = Some(commands);
        self.sparse.used = true;
        Some(Arc::new(ColorPlan {
            source: Arc::downgrade(set),
            visibility: mask,
            include_blended: false,
            allow_compaction: true,
            probes: None,
            lightmaps: false,
            indirect: Some(Indirect {
                args,
                starts,
                lod_meshes: Vec::new(),
                part_rows: Vec::new(),
                palette: false,
            }),
            compact_lightmaps: None,
            compact: Some(set.buffer.clone()),
            compact_data: None,
            compact_rows: Vec::new(),
            draws,
        }))
    }
}

#[test]
fn spans_split_join_and_handle_first_and_last_instances() {
    let mut spans = Vec::new();
    let mut expected = [false; 67];
    for round in 0..6 {
        for i in 0..67 {
            let row = (i * 31 + round) % 67;
            expected[row] = !expected[row];
            update(&mut spans, row as u32, expected[row]);
            assert_eq!(
                spans.iter().flat_map(|s| s.clone()).collect::<Vec<_>>(),
                (0..67u32)
                    .filter(|&x| expected[x as usize])
                    .collect::<Vec<_>>()
            );
        }
    }
}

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
    pub(super) used: bool,
    binding: Option<PoseBinding>,
    pub binding_hits: u64,
    spare: Vec<InstanceVertex>,
    // One bounded working set. Replacing it cannot alias a submitted frame.
    resident: Option<(Vec<Table>, wgpu::Buffer)>,
    candidate: Vec<Table>,
    pub dispatches: u64,
    pub instances: u64,
    pub bytes: u64,
    pub local_bytes: u64,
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

struct Group {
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
        let promoted = self.sets.is_empty() && self.tables.as_ref().is_some_and(|t| t.promoted);
        let old = if promoted {
            &self.tables.as_ref()?.set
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
        let (buffer, _) =
            self.transfers
                .move_tables(device, (encoder, uploads), old, groups, objects)?;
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
            self.tables = None;
        }
        if let Some(old) = self.sets.pop_front().and_then(Arc::into_inner) {
            self.transfers.parents.spare = old.vertices;
        }
        self.sets.retain(|s| s.buffer != next.buffer);
        self.uploads += 1;
        Some(next)
    }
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
        groups: Vec<Group>,
        objects: &[SceneObject],
    ) -> Option<(wgpu::Buffer, Upload)> {
        if groups.len() > device.limits().max_compute_workgroups_per_dimension as usize {
            return None;
        }
        let state = &mut self.parents;
        let mut tables = Vec::<Table>::new();
        let mut offsets = Vec::<u32>::new();
        let mut descriptors = Vec::with_capacity(groups.len() * 64);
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
        for group in &groups {
            let source = match tables.iter().position(|t| *t == group.table) {
                Some(i) => offsets[i],
                None => {
                    let offset = total;
                    offsets.push(offset);
                    tables.push(group.table);
                    total += group.table.count;
                    offset
                }
            };
            for word in [
                group.start as u32,
                source,
                group.table.count,
                u32::from(translations),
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
        if !state
            .resident
            .as_ref()
            .is_some_and(|(keys, _)| keys == &tables)
        {
            // A stream that regenerates its local table every tick must
            // not upload a second full matrix stream on every frame.
            if (state.resident.is_some() || !state.candidate.is_empty())
                && state.candidate != tables
            {
                state.candidate = tables;
                return None;
            }
            state.candidate.clear();
            let mut bytes = Vec::with_capacity(total as usize * 48);
            for table in &tables {
                if table.id.is_none() {
                    for v in [1.0f32, 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.] {
                        bytes.extend(v.to_ne_bytes());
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
                wgpu::BufferUsages::STORAGE,
            );
            self.bytes += bytes.len() as u64;
            state.local_bytes += bytes.len() as u64;
            state.binding = None;
            state.resident = Some((tables, local));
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
        let extra = std::mem::replace(&mut state.used, true);
        let mut transient = None;
        let entry = if extra {
            &mut transient
        } else {
            &mut state.binding
        };
        let packet = if let Some(cached) = entry.as_ref()
            && cached.target == old.buffer
            && cached.poses.size() == descriptors.len() as u64
            && super::SceneUploads::supported(device)
            && let Some(size) = wgpu::BufferSize::new(descriptors.len() as u64)
        {
            uploads.copy(device, encoder, &cached.poses, 0, &descriptors, size);
            state.binding_hits += 1;
            cached
        } else {
            let poses = buffer(
                device,
                "Instance parent poses",
                &descriptors,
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

use super::{ColorPlan, InstanceGpu};
use xrack_runtime::scene3d::{SceneGeometry, TableProjection};

/// A previous successful opaque GPU pass proves the immutable vertex layout.
/// On promotion its buffer leaves the ordinary CPU-mirror cache. Never use
/// the seed's poses for picking, bounds, visibility or incremental uploads.
pub(super) struct Tables {
    layout: Arc<TableProjection>,
    templates: Arc<SceneGeometry>,
    set: Arc<InstanceSet>,
    promoted: bool,
}

pub(in crate::scene3d) struct TableDraw {
    pub templates: Arc<SceneGeometry>,
    pub set: Arc<InstanceSet>,
    pub plan: Arc<ColorPlan>,
}

impl InstanceBuffers {
    pub(in crate::scene3d) fn remember_tables(
        &mut self,
        layout: &Arc<TableProjection>,
        geometry: &Arc<SceneGeometry>,
        set: &Arc<InstanceSet>,
    ) {
        if self.reference
            || !set.selected.is_empty()
            || !set.supports_gpu_frustum()
            || layout.row_count() != geometry.len()
            || !std::ptr::eq(set.source.as_ptr(), Arc::as_ptr(geometry.objects()))
            || !geometry.allows_table_reuse()
            || set.draw_ranges().iter().any(|range| {
                !geometry.objects()[range.start as usize]
                    .instance_lods()
                    .is_empty()
            })
            || layout
                .runs()
                .any(|(start, _, head)| &geometry.objects()[start] != head)
        {
            return;
        }
        self.tables = Some(Tables {
            layout: layout.clone(),
            templates: geometry.clone(),
            set: set.clone(),
            promoted: false,
        });
    }

    pub(in crate::scene3d) fn resident_draw(
        &mut self,
        (device, queue, encoder, uploads): InstanceGpu<'_>,
        layout: &TableProjection,
        meshes: &mut super::super::MeshCache,
        (camera, size): (&super::SceneCamera, [u32; 2]),
        (casters, depth_consumer): (bool, bool),
        stats: &mut super::super::SceneDrawStats,
    ) -> Option<TableDraw> {
        let resident = self.tables.as_mut()?;
        if self.reference
            || self.transfers.protected.contains(&resident.set.buffer)
            || !layout.matches_layout(&resident.layout)
            || resident
                .templates
                .layer_visibility(camera.layer_mask())
                .is_some()
            || resident.set.buffer.size() > device.limits().max_storage_buffer_binding_size
        {
            return None;
        }
        let set = resident.set.clone();
        let templates = resident.templates.clone();
        if !resident.promoted {
            if !self.sets.front().is_some_and(|s| Arc::ptr_eq(s, &set)) {
                self.tables = None;
                return None;
            }
            self.sets.retain(|s| s.buffer != set.buffer);
            resident.promoted = true;
        }
        let mut groups = Vec::with_capacity(layout.runs().len());
        for (start, count, head) in layout.runs() {
            let (table, world) = if let Some((id, first, world)) = head.table_parent() {
                (
                    Table {
                        id: Some(id),
                        first,
                        count: count as u32,
                    },
                    world,
                )
            } else {
                (
                    Table {
                        id: None,
                        first: 0,
                        count: 1,
                    },
                    head.transform_rows(),
                )
            };
            groups.push(Group {
                table,
                start,
                world,
            });
        }
        self.transfers.move_tables(
            device,
            (encoder, uploads),
            &set,
            groups,
            templates.objects(),
        )?;
        self.transfers.use_buffer(&set.buffer);
        self.uploads += 1;
        // Buffer identity is stable, but every pose was replaced. Reuse the
        // immutable batch descriptors, never the preceding visibility result.
        self.recorded = None;
        // A camera-only occlusion list is insufficient for depth, AO or
        // off-camera shadow casters. Use the common rigid frustum stream
        // and preserve its full caster tail when a light needs it.
        self.retain_shadow_rows(casters);
        let plan = if casters || depth_consumer {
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
            plan
        } else {
            self.material_plan(
                (device, queue, encoder, uploads),
                &set,
                (templates.objects(), Some(layout)),
                meshes,
                (camera, size),
                stats,
            )?
        };
        self.recorded = None;
        stats.resident_table_views += 1;
        stats.resident_table_rows += layout.row_count() as u64;
        stats.resident_table_runs += layout.runs().len() as u64;
        Some(TableDraw {
            templates,
            set,
            plan,
        })
    }
}

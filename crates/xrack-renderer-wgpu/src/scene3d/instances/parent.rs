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
    // One bounded working set. Replacing it cannot alias a submitted frame.
    resident: Option<(Vec<Table>, wgpu::Buffer)>,
    candidate: Vec<Table>,
    pub dispatches: u64,
    pub instances: u64,
    pub bytes: u64,
    pub local_bytes: u64,
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct Table {
    id: u64,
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
        encoder: &mut wgpu::CommandEncoder,
        objects: &Arc<[SceneObject]>,
        selected: &InstanceSelection,
    ) -> Option<Arc<InstanceSet>> {
        let old = self.sets.front()?;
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
        objects.first()?.table_parent()?;
        let mut vertices = Vec::with_capacity(objects.len());
        let groups = groups(objects, old, selected, &mut vertices)?;
        let (buffer, _) = self
            .transfers
            .move_tables(device, encoder, old, groups, objects)?;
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
) -> Option<Vec<Group>> {
    let mut groups = Vec::new();
    let mut start = 0;
    while start < objects.len() {
        if groups.len() >= 64 {
            return None;
        }
        let head = &objects[start];
        let (id, first, world) = head.table_parent()?;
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
            edits += usize::from(a.transform != b.transform);
            end += 1;
        }
        if edits > 0 {
            // Leave sparse and fragmented changes to the existing range patches.
            if edits < (end - start).div_ceil(2) || end - start < 128 {
                return None;
            }
            groups.push(Group {
                table: Table {
                    id,
                    first,
                    count: (end - start) as u32,
                },
                start,
                world,
            });
        }
        start = end;
    }
    (!groups.is_empty()).then_some(groups)
}

impl VertexTransfers {
    fn move_tables(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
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
        let poses = buffer(
            device,
            "Instance parent poses",
            &descriptors,
            wgpu::BufferUsages::STORAGE,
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
        let mut pass = crate::viewport_gpu_timing::compute_pass(
            encoder,
            &wgpu::ComputePassDescriptor {
                label: Some("Compose rigid table parents"),
                timestamp_writes: None,
            },
        );
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(max_count.div_ceil(32), groups.len() as u32, 1);
        self.bytes += descriptors.len() as u64;
        state.dispatches += 1;
        state.instances += groups.iter().map(|g| u64::from(g.table.count)).sum::<u64>();
        state.bytes += descriptors.len() as u64;
        self.patches += 1;
        Some((old.buffer.clone(), Upload::Patched))
    }
}

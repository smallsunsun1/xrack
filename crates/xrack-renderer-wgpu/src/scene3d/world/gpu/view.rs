//! Bridge ordinary SceneView3D rigid triangle meshes into the world grid.
//! Topology and placement have separate lifetimes. Retain the source Arc
//! for as long as vertex slice addresses are used as identities.
use super::*;
use std::sync::Arc;
use xrack_runtime::scene3d::{MeshAlphaMode, SceneObject};

#[derive(Default)]
pub(super) struct ViewGeometryCache {
    objects: Option<Arc<[SceneObject]>>,
    layers: u64,
    sections: Vec<(usize, usize, usize)>,
    transforms: Vec<u8>,
    bounds: Vec<damage::Bounds>,
    pipeline: Option<wgpu::ComputePipeline>,
    binding: Option<(wgpu::BindGroup, Buffer, u32)>,
}
impl ViewGeometryCache {
    pub fn prepare(
        &mut self,
        ctx: &SceneExtensionPrepare<'_>,
        uniforms: &Buffer,
        occupancy: &Buffer,
        (summary, mask): (&Buffer, &Buffer),
        damage: &mut damage::Damage,
        stats: &mut Statistics,
        lease: &mut budget::Lease,
    ) -> Result<bool> {
        let objects = ctx.frame.model.map(|m| m.objects());
        let layers = ctx.frame.camera.layer_mask();
        if self.layers == layers
            && match (&self.objects, objects) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        {
            return Ok(false);
        }

        let mut sections = Vec::new();
        let mut transforms = Vec::new();
        let mut bounds = Vec::new();
        let mut geometry = Vec::new();
        let mut triangles = 0_u64;
        for obj in objects.into_iter().flat_map(|v| v.iter()) {
            if obj.layers & layers == 0
                || !obj.casts_shadow
                || obj.tint_alpha() < 1.
                || obj.skin_palette().is_some()
                || obj.morph_weights().is_some()
                || obj.mesh.model_blend().is_some()
                || !obj.mesh.has_opaque_parts()
                || obj.mesh.shader_displacement() != 0.
            {
                continue;
            }
            let verts = obj.mesh.vertices();
            for (r, m) in obj.mesh.triangle_sections() {
                if r.is_empty()
                    || m.is_some_and(|m| {
                        m.shader.is_some()
                            || m.opacity < 1.
                            || !matches!(
                                m.alpha_mode,
                                MeshAlphaMode::Opaque | MeshAlphaMode::Default
                            )
                    })
                {
                    continue;
                }
                triangles += r.len() as u64 / 3;
                if sections.len()
                    >= ctx.device.limits().max_compute_workgroups_per_dimension as usize
                {
                    return Err("too many rigid voxel sections".into());
                }
                sections.push((verts.as_ptr() as usize, r.start, r.end));
                geometry.push(&verts[r]);
                bounds.push(damage::Bounds::corners(obj.bounds_corners()));
                for row in obj.transform_rows() {
                    floats(&mut transforms, row);
                }
            }
        }
        let changed = sections != self.sections || transforms != self.transforms;
        if changed {
            for i in 0..sections.len().max(self.sections.len()) {
                if self.sections.get(i) != sections.get(i)
                    || self.transforms.get(i * 48..i * 48 + 48)
                        != transforms.get(i * 48..i * 48 + 48)
                {
                    if let Some(&old) = self.bounds.get(i) {
                        damage.add(old);
                    }
                    if let Some(&new) = bounds.get(i) {
                        damage.add(new);
                    }
                }
            }
        }
        if sections != self.sections {
            let d = ctx.device;
            let mut positions = Vec::new();
            let mut tiles = Vec::new();
            let mut spans = BTreeMap::new();
            let max = d
                .limits()
                .max_storage_buffer_binding_size
                .min(d.limits().max_buffer_size);
            for (i, (key, vertices)) in sections.iter().zip(geometry).enumerate() {
                if !spans.contains_key(key) {
                    if positions.len() as u64 + vertices.len() as u64 * 16 > max {
                        return Err("static voxel mesh budget exceeded".into());
                    }
                    spans.insert(key, (positions.len() / 16) as u32);
                    for v in vertices {
                        xyz(&mut positions, v.position, 1.);
                    }
                }
                let start = spans[key];
                let count = vertices.len() as u32 / 3;
                for offset in (0..count).step_by(64) {
                    if tiles.len() / 16 >= d.limits().max_compute_workgroups_per_dimension as usize
                    {
                        return Err("static voxel dispatch budget exceeded".into());
                    }
                    words(
                        &mut tiles,
                        [i as u32, start + offset * 3, (count - offset).min(64), 0],
                    );
                }
            }
            lease.charge(
                budget::Storage::View,
                (positions.len() + tiles.len() + transforms.len()) as u64,
            )?;
            self.binding = if !tiles.is_empty() {
                let pipeline = self.pipeline.get_or_insert_with(|| {
                    let module = shader(
                        d,
                        "Static scene voxelization",
                        concat!(
                            include_str!("../voxel_common.wgsl"),
                            "\n",
                            include_str!("../voxel_view.wgsl")
                        ),
                    );
                    d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some("View geometry voxels"),
                        layout: None,
                        module: &module,
                        entry_point: Some("voxelize_view"),
                        compilation_options: Default::default(),
                        cache: None,
                    })
                });
                let pos = buffer(d, "Local voxel vertices", &positions, Use::STORAGE);
                let models = buffer(
                    d,
                    "Voxel instances",
                    &transforms,
                    Use::STORAGE | Use::COPY_DST,
                );
                let batches = buffer(d, "Voxel tile spans", &tiles, Use::STORAGE);
                let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("View geometry inputs"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        (0, uniforms),
                        (1, &pos),
                        (2, &models),
                        (3, &batches),
                        (6, occupancy),
                        (7, summary),
                        (8, mask),
                    ]
                    .map(|(binding, b)| wgpu::BindGroupEntry {
                        binding,
                        resource: b.as_entire_binding(),
                    }),
                });
                stats.view_geometry_uploads += 1;
                Some((group, models, (tiles.len() / 16) as u32))
            } else {
                None
            };
        } else if changed && let Some((_, models, _)) = &self.binding {
            ctx.queue.write_buffer(models, 0, &transforms);
        }
        self.layers = layers;
        self.objects = objects.cloned();
        self.sections = sections;
        self.transforms = transforms;
        self.bounds = bounds;
        stats.view_triangles = triangles;
        Ok(changed)
    }
    pub fn present(&self) -> bool {
        self.binding.is_some()
    }
    pub fn dispatch(&self, encoder: &mut wgpu::CommandEncoder) {
        if let (Some(pipeline), Some((binding, _, count))) = (&self.pipeline, &self.binding) {
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                encoder,
                &wgpu::ComputePassDescriptor {
                    label: Some("voxelize_view"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, binding, &[]);
            pass.dispatch_workgroups(*count, 1, 1);
        }
    }
}

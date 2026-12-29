//! The immutable parameter blocks survive the entire compute sequence.
//! CPU packing scratch is shared by the uniform, actor and lighting uploads.
use super::frame::FramePlan;
use super::*;

pub(super) struct Uploads {
    pub parameters: Buffer,
    pub tiles_changed: bool,
}

impl Uploads {
    pub(super) fn select_grid(&self, enc: &mut wgpu::CommandEncoder, uniforms: &Buffer, i: u8) {
        enc.copy_buffer_to_buffer(
            &self.parameters,
            u64::from(i) * lighting::PARAMS as u64,
            uniforms,
            0,
            lighting::PARAMS as u64,
        );
    }
}

impl Resources {
    pub(super) fn upload_frame(
        &mut self,
        ctx: &mut SceneExtensionPrepare<'_>,
        inputs: &Inputs<'_>,
        plan: &FramePlan,
        load: &mut ReadTile,
        stats: &mut Statistics,
    ) -> Result<Uploads> {
        let tiles_changed = self.ingest(ctx.queue, &inputs.batch.texture, load, stats)?;
        let mut data =
            Vec::with_capacity(lighting::PARAMS * usize::from(inputs.catalog.scene.light_levels));
        self.pack_parameters(ctx, inputs, plan, &mut data);
        let uploads = Uploads {
            parameters: buffer(&self.device, "World frame upload", &data, Use::COPY_SRC),
            tiles_changed,
        };
        uploads.select_grid(ctx.encoder, &self.uniforms, 0);
        self.upload_actors(ctx, inputs, &mut data, stats)?;
        self.upload_lights(ctx.queue, inputs, &mut data);
        Ok(uploads)
    }

    fn pack_parameters(
        &self,
        ctx: &SceneExtensionPrepare<'_>,
        inputs: &Inputs<'_>,
        plan: &FramePlan,
        data: &mut Vec<u8>,
    ) {
        let (b, catalog, changes, f) = (inputs.batch, inputs.catalog, inputs.changes, inputs.frame);
        let vt = &b.texture;
        let v = b.volume;
        let levels = catalog.scene.light_levels;
        let grid_origins = plan.grid_origins;
        let regions = &plan.regions;
        let shifted = plan.shifted;
        let repair = &plan.repair;
        let voxel_levels = repair.layers;
        for row in plan.camera {
            floats(data, row);
        }
        words(
            data,
            [
                f.actors.len() as u32,
                b.skin.joints(),
                f.lights.len() as u32,
                f.solids.len() as u32,
            ],
        );
        words(
            data,
            [
                vt.edge,
                vt.side,
                self.lease.slots,
                vt.uploads_per_frame.min(self.lease.slots - 1),
            ],
        );
        floats(data, grid_origins[0]);
        words(data, v.size);
        words(data, [(vt.side * vt.side * 4 - 1) / 3]);
        floats(
            data,
            [
                f.seconds,
                if shifted & 1 != 0 || self.probes_suspended {
                    0.
                } else {
                    f.history
                },
                v.reflectance,
                if ctx.voxel_gi { f.indirect_gain } else { 0. },
            ],
        );
        xyz(data, f.ambient, catalog.opacity);
        words(
            data,
            [
                b.capacity,
                self.groups,
                u32::from(catalog.scene.voxelize),
                catalog.count(),
            ],
        );
        floats(
            data,
            [
                ctx.frame.size[1] as f32 * 0.5 * catalog.lod_scale,
                catalog.scene.hysteresis,
                forces::STEP_SECONDS,
                plan.particles.steps as f32,
            ],
        );
        words(
            data,
            [
                ctx.frame.size[0],
                ctx.frame.size[1],
                u32::from(plan.reverse),
                u32::from(plan.hiz),
            ],
        );
        words(
            data,
            [
                self.meshlets.as_ref().map_or(0, |p| p.stride),
                vt.feedback_lanes(),
                catalog.coarse_hz,
                u32::from(!catalog.palette.triangles.is_empty())
                    | (u32::from(plan.residency.casting) << 1)
                    | (u32::from(catalog.single_sided) << 2)
                    | (u32::from(plan.grid_enabled) << 3)
                    | (u32::from(catalog.rigid) << 4)
                    | (u32::from(catalog.cache_shadows && plan.grid_enabled) << 5)
                    | (u32::from(self.paging.as_ref().is_some_and(|p| p.clustered())) << 6)
                    | (u32::from(catalog.uniform_stream_material) << 7)
                    | (u32::from(catalog.voxel_lod) << 8),
            ],
        );
        let max_radius = f.lights.iter().map(|l| l.radius).fold(0., f32::max);
        if let Some(p) = &catalog.scene.particles {
            xyz(data, p.gravity, p.drag);
            floats(
                data,
                [
                    p.restitution,
                    if plan.particles.expired { 1. } else { 0. },
                    f32::from(catalog.shadow_lod),
                    max_radius,
                ],
            );
        } else {
            floats(data, [0.; 6]);
            floats(data, [f32::from(catalog.shadow_lod), max_radius]);
        }
        const PARAMS: usize = lighting::PARAMS;
        let cell_count = v.size.iter().product::<u32>();
        let [x, y, z] = damage::edges(v.size).map(u32::ilog2);
        let brick_shift = (x << 12) | (y << 14) | (z << 16);
        words(
            data,
            [
                levels.into(),
                0,
                cell_count,
                u32::from(voxel_levels) | (u32::from(repair.partial) << 8) | brick_shift,
            ],
        );
        for origin in grid_origins {
            floats(data, origin);
        }
        let lens = ctx.frame.camera;
        let viewer = lens.custom_world_viewer().unwrap_or_else(|| {
            if lens.is_orthographic() {
                let [x, y, z, _] = lens.depth_row();
                [x, y, z, 0.]
            } else {
                let [x, y, z] = lens.eye_position();
                [x, y, z, 1.]
            }
        });
        let scale = crate::scene3d::transparency_weight_scale(&lens);
        let depth = lens.depth_row().map(|x| x * scale);
        let response = catalog.response;
        let [x, z] = response.wind_xz;
        xyz(data, changes.actor_offset, x.hypot(z));
        floats(data, [x, z, response.bend_height, response.wind_hz]);
        floats(
            data,
            [
                response.transmission,
                response.sheen,
                response.light_radius,
                response.indirect_response,
            ],
        );
        words(data, regions[0].words(v));
        floats(data, viewer);
        floats(data, depth);
        debug_assert_eq!(data.len(), PARAMS);
        // One upload, with immutable per-level blocks. Command-ordered copies
        // let all levels share the compute bindings and scratch buffers.
        for (level, origin) in grid_origins
            .iter()
            .take(levels as usize)
            .enumerate()
            .skip(1)
        {
            let base = data.len();
            data.extend_from_within(0..PARAMS - 64);
            words(data, regions[level].words(v));
            floats(data, viewer);
            floats(data, depth);
            for (i, n) in origin.iter().enumerate() {
                data[base + 96 + i * 4..base + 100 + i * 4].copy_from_slice(&n.to_le_bytes());
            }
            let mix = if self.probes_suspended || shifted & (1 << level) != 0 {
                0.
            } else {
                f.history
            };
            data[base + 132..base + 136].copy_from_slice(&mix.to_le_bytes());
            data[base + 260..base + 264].copy_from_slice(&(level as u32).to_le_bytes());
        }
    }

    fn upload_actors(
        &self,
        ctx: &mut SceneExtensionPrepare<'_>,
        inputs: &Inputs<'_>,
        data: &mut Vec<u8>,
        stats: &mut Statistics,
    ) -> Result<()> {
        let first = !self.initialized;
        let f = inputs.frame;
        let catalog = inputs.catalog;
        let bindings = inputs.bindings;
        let changes = inputs.changes;
        let enc = &mut *ctx.encoder;
        let q = ctx.queue;
        let actors = self
            .motion
            .as_ref()
            .map_or(&self.actors, |motion| &motion.rest);
        let len = f.actors.len();
        let entire = 0..len;
        let dirty = if first {
            std::slice::from_ref(&entire)
        } else {
            changes.actors.as_slice()
        };
        let pack = |data: &mut Vec<u8>, idx: usize| {
            let a = &f.actors[idx];
            let binding = bindings[idx];
            let storage = std::array::from_fn(|i| a.position[i] - changes.actor_offset[i]);
            xyz(data, storage, a.scale);
            floats(data, a.orientation);
            floats(data, [a.first as f32, a.samples as f32, a.fps, a.phase]);
            let group = (catalog.roots[binding.mesh as usize] + 1) as f32;
            xyz(
                data,
                binding.emission,
                if binding.voxelize && catalog.opacity == 1. {
                    group
                } else {
                    -group
                },
            );
            xyz(data, a.tint, a.radius);
        };
        if !first && !changes.fragmented.is_empty() {
            let pipeline = self
                .scatter
                .as_ref()
                .ok_or("missing sparse instance pipeline")?;
            // Each dispatch uploads a bounded immutable buffer. Reusing one
            // queue-written staging area would overwrite earlier dispatches.
            let scatter = |bytes: &[u8], enc: &mut wgpu::CommandEncoder, stats: &mut Statistics| {
                let rows = (bytes.len() / 84) as u32;
                let updates = buffer(&self.device, "Sparse instance updates", bytes, Use::STORAGE);
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("World scatter"),
                    layout: &pipeline.pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: updates.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: actors.as_entire_binding(),
                        },
                    ],
                });
                let mut pass = crate::viewport_gpu_timing::compute_pass(
                    enc,
                    &wgpu::ComputePassDescriptor {
                        label: Some(pipeline.label),
                        timestamp_writes: None,
                    },
                );
                pass.set_pipeline(&pipeline.pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(rows.div_ceil(64), 1, 1);
                stats.actor_uploads += 1;
                stats.actor_bytes += u64::from(rows) * 80;
                stats.actor_index_bytes += u64::from(rows) * 4;
            };
            data.clear();
            let chunk = ((self.device.limits().max_storage_buffer_binding_size / 84) as usize)
                .clamp(1, 4096);
            for (word, &bits) in changes.fragmented.iter().enumerate() {
                let mut bits = bits;
                while bits != 0 {
                    let idx = word * 64 + bits.trailing_zeros() as usize;
                    if idx >= len {
                        break;
                    }
                    bits &= bits - 1;
                    words(data, [idx as u32]);
                    pack(data, idx);
                    if data.len() == chunk * 84 {
                        scatter(data, enc, stats);
                        data.clear();
                    }
                }
            }
            if !data.is_empty() {
                scatter(data, enc, stats);
            }
        } else {
            for span in dirty {
                let end = span.end.min(len);
                if span.start >= end {
                    continue;
                }
                data.clear();
                for idx in span.start..end {
                    pack(data, idx);
                }
                q.write_buffer(actors, span.start as u64 * 80, data);
                stats.actor_uploads += 1;
                stats.actor_bytes += data.len() as u64;
            }
        }

        Ok(())
    }

    fn upload_lights(&self, q: &Queue, inputs: &Inputs<'_>, data: &mut Vec<u8>) {
        let f = inputs.frame;
        if inputs.changes.lights || !self.initialized {
            data.clear();
            for l in &f.lights {
                xyz(data, l.position, l.radius);
                xyz(data, l.power, 0.);
            }
            if !data.is_empty() {
                q.write_buffer(&self.lights, 0, data);
            }
            data.clear();
            for s in &f.solids {
                xyz(data, s.min, 0.);
                xyz(data, s.max, 0.);
                xyz(data, s.albedo, 0.);
                xyz(data, s.emission, 0.);
            }
            if !data.is_empty() {
                q.write_buffer(&self.solids, 0, data);
            }
        }
    }
}

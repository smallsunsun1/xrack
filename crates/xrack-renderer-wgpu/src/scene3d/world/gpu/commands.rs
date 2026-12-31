//! Execute the cached WorldPass list against this frame's uploads. Compute
//! and raster work are separated by the graph compiler in world::graph.
use super::*;
use super::{frame::FramePlan, upload::Uploads};

impl Resources {
    pub(super) fn record_compute(
        &mut self,
        ctx: &mut SceneExtensionPrepare<'_>,
        inputs: &Inputs<'_>,
        frame: &FramePlan,
        uploads: &Uploads,
        stats: &mut Statistics,
    ) -> Result<()> {
        let enc = &mut *ctx.encoder;
        let q = ctx.queue;
        let (b, catalog, f) = (inputs.batch, inputs.catalog, inputs.frame);
        let v = b.volume;
        let levels = catalog.scene.light_levels;
        let repair = &frame.repair;
        let regions = &frame.regions;
        let select_grid =
            |enc: &mut wgpu::CommandEncoder, i: u8| uploads.select_grid(enc, &self.uniforms, i);
        let viewport_depth = frame.viewport_depth;
        let retest = frame.retest;
        // Ingest can schedule feedback. Finalize this bit only after the upload.
        let work = Work {
            feedback: (self.transfer.needed || frame.measure_depth())
                && self.transfer.result.is_none()
                && self.transfer.waiting.is_empty(),
            ..frame.work
        };
        #[cfg(xrg_bindings)]
        let plan_start = std::time::Instant::now();
        let missed = !self.plans.contains_key(&work);
        if missed {
            let plan = self.bind_plan(work, work.compile()?)?;
            self.plans.insert(work, plan);
        }
        let plan = self.plans.get(&work).ok_or("missing resident schedule")?;
        #[cfg(xrg_bindings)]
        let plan_ns = plan_start.elapsed().as_nanos();
        self.plan = Some(work);
        crate::rdg::observe("world resources", &plan.region);
        let base = ctx.world_regions.iter().map(|r| r.prepared).sum::<usize>();
        ctx.world_regions.push(crate::rdg::RecordedRegion {
            plan: plan.region.clone(),
            prepared: plan.commands.len(),
        });
        stats.passes.clear();
        stats.passes.extend_from_slice(&plan.commands);
        stats.passes.extend_from_slice(&plan.raster);
        let count = f.actors.len() as u32;
        let pose_grid = if self.assemble.is_some() {
            [(count * b.skin.joints()).div_ceil(64), 1, 1]
        } else {
            [count, 1, 1]
        };
        let mut grid = v.size.map(|n| n.div_ceil(4));
        let t = &mut self.transfer;
        let mut level = 0u8;
        #[cfg(xrg_bindings)]
        let encode_start = {
            let start = std::time::Instant::now();
            // Multi-level shadows may depend on occupancy from another layer.
            let invalid = if !self.initialized
                || self.probes_suspended
                || inputs.changes.lights
                || repair.layers != 0
            {
                (1u8 << levels) - 1
            } else {
                frame.shifted
            };
            self.xrg_kernels
                .begin(f.solids.len(), work.levels, invalid, regions, v);
            start
        };
        let mut probe_marker = None;
        let mut joined_until = 0;
        for (index, &command) in plan.commands.iter().enumerate() {
            let _stage = crate::viewport_gpu_timing::deferred::resident(base + index, 1);
            if matches!(command, ProbeGrid(_)) && probe_marker.is_none() {
                probe_marker = crate::feature_profile::begin("voxel-gi");
            }
            if !matches!(command, ProbeGrid(_) | Inject | Bounce(_) | Accumulate)
                && let Some(marker) = probe_marker.take()
            {
                marker.finish("radiance", None, 0);
            }
            #[cfg(xrg_bindings)]
            if let Some(schedule) = &plan.xrg
                && matches!(command, ProbeGrid(_) | Inject | Bounce(_) | Accumulate)
            {
                if matches!(command, ProbeGrid(i) if u32::from(i) == work.levels.trailing_zeros()) {
                    xrg::encode(
                        schedule,
                        enc,
                        (base, &plan.commands),
                        &select_grid,
                        (
                            [&self.inject, &self.bounce, &self.accumulate],
                            &mut self.xrg_kernels,
                        ),
                        regions,
                        v,
                        stats,
                    )?;
                }
                continue;
            }
            match command {
                BuildLightGrid => {
                    enc.clear_buffer(&self.lights, 128 * 32, Some(LIGHT_GRID_BYTES));
                    let grid = self.light_grid.get_or_insert_with(|| {
                        Compute::new(
                            &self.device,
                            &shader(
                                &self.device,
                                "Point light coverage",
                                concat!(
                                    include_str!("../visibility.wgsl"),
                                    "\n",
                                    include_str!("../light_grid.wgsl")
                                ),
                            ),
                            "build_light_grid",
                            &[&[(0, &self.uniforms), (1, &self.lights)]],
                        )
                    });
                    grid.dispatch(enc, 0, [f.lights.len() as u32, 1, 1]);
                    stats.light_grid_updates += 1;
                }
                Classify => {
                    enc.clear_buffer(&self.pose_map, 0, None);
                    if let Some(stream) = self.paging.as_ref().filter(|p| !p.clustered()) {
                        enc.clear_buffer(&stream.demand, 0, None);
                    }
                    self.classify.dispatch(enc, 0, [count.div_ceil(64), 1, 1]);
                    if let Some(stream) = self.paging.as_mut().filter(|p| !p.clustered()) {
                        stream.readback(enc);
                    }
                }
                Animate => {
                    if let Some((elect, jobs)) = &self.pose_jobs {
                        if work.classify {
                            elect.dispatch(enc, 0, [count.div_ceil(64), 1, 1]);
                            enc.copy_buffer_to_buffer(&self.pose_map, 0, jobs, 0, 4);
                        }
                        // With only a clock change the owner list remains valid.
                        self.pose.indirect(enc, jobs);
                    } else {
                        if !work.classify {
                            enc.clear_buffer(&self.pose_map, 0, Some(8));
                        }
                        self.pose.dispatch(enc, 0, pose_grid);
                    }
                }
                Compact => {
                    enc.clear_buffer(&self.indirect, 4, Some(8));
                    if count >= PARALLEL_ROWS
                        && let Some(chain) = &self.parallel_bins
                    {
                        chain.record(enc, count);
                    } else {
                        self.compact.dispatch(enc, 0, [self.groups, 1, 1]);
                    }
                }
                Assemble => {
                    let hierarchy = self.assemble.as_ref().ok_or("missing hierarchy pass")?;
                    if let Some((_, jobs)) = &self.pose_jobs {
                        hierarchy.indirect(enc, jobs);
                    } else {
                        hierarchy.dispatch(enc, 0, pose_grid);
                    }
                }
                Occluders => {
                    if let Some(stream) = self.paging.as_mut().filter(|p| p.clustered()) {
                        let m = self
                            .meshlets
                            .as_ref()
                            .ok_or("missing cluster depth resources")?;
                        stream.select_clusters(enc, m, count, retest)?;
                    }
                    self.meshlets
                        .as_mut()
                        .ok_or("missing depth producer")?
                        .depth(&self.device, enc, ctx.targets, &self.indirect, &[])?;
                    stats.depth_builds += 1;
                }
                DepthPyramid => self.meshlets.as_mut().ok_or("missing Hi-Z")?.reduce(
                    &self.device,
                    enc,
                    stats,
                )?,
                MeshletCull => {
                    let m = self.meshlets.as_ref().ok_or("missing meshlet culling")?;
                    if let Some(stream) = self.paging.as_mut().filter(|p| p.clustered()) {
                        if frame.hiz && !viewport_depth {
                            m.occlude_cut(enc, count)?;
                        } else {
                            stream.select_clusters(enc, m, count, retest)?;
                        }
                    } else {
                        m.cull(enc, count)?;
                    }
                    if !viewport_depth
                        && self.use_ordered
                        && let Some((pipelines, packet)) = &self.ordered
                    {
                        pipelines.record(
                            &self.device,
                            enc,
                            packet,
                            count * m.stride,
                            &[
                                (0, &self.uniforms),
                                (1, &self.actors),
                                (2, &self.mesh),
                                (3, &self.poses),
                                (14, &self.pose_map),
                                (4, &m.clusters),
                            ],
                        );
                        enc.copy_buffer_to_buffer(&packet.args, 20, &m.args, 40, 8);
                    }
                }
                ProbeGrid(next) => {
                    level = next;
                    grid = regions[level as usize].groups(v);
                    if level != 0 {
                        select_grid(enc, level);
                    }
                }

                ClearVoxels => clear_voxels(
                    enc,
                    VoxelClear {
                        voxels: &self.voxels,
                        indirect: &self.indirect,
                        mask: &self.damage_mask,
                        jobs: &self.damage_jobs,
                        kernel: self.clear_bricks.as_ref(),
                        device: &self.device,
                    },
                    v,
                    levels,
                    repair,
                    stats,
                )?,
                Voxelize => voxelize(
                    enc,
                    self.voxelizer.as_ref(),
                    count,
                    catalog.voxel_triangles,
                    repair.partial != 0,
                    stats,
                )?,
                ViewGeometry => self.view_geometry.dispatch(enc),
                Inject => {
                    // Only compact an uninterrupted propagation chain. Grid
                    // parameter copies and every other host command are cuts.
                    let n = work.bounces as usize + 2;
                    let group = plan.commands.get(index..index + n).filter(|ops| {
                        ops[n - 1] == Accumulate
                            && ops[1..n - 1]
                                .iter()
                                .enumerate()
                                .all(|(i, &op)| op == Bounce(i as u32))
                    });
                    if let Some(ops) =
                        group.filter(|_| crate::rdg::adaptive() && !grid.contains(&0))
                    {
                        let choice = crate::specialization::Family::new(
                            "Voxel propagation",
                            1,
                            ("one pass", true),
                            ("split passes", false),
                        )
                        .measure(
                            [grid[0], grid[1]],
                            (grid[2], work.bounces),
                            [1, n, 0],
                        );
                        if choice.as_ref().is_none_or(|v| v.value) {
                            let _region =
                                crate::viewport_gpu_timing::deferred::resident(base + index, n);
                            crate::rdg::dispatches(
                                enc,
                                "World radiance",
                                ops.iter().map(|op| {
                                    let (kernel, set) = match op {
                                        Inject => (&self.inject, 0),
                                        Bounce(i) => (&self.bounce, (*i % 2) as usize),
                                        _ => (&self.accumulate, 0),
                                    };
                                    crate::rdg::Dispatch {
                                        pipeline: &kernel.pipeline,
                                        groups: std::slice::from_ref(&kernel.groups[set]),
                                        grid,
                                    }
                                }),
                            );
                        } else {
                            self.inject.dispatch(enc, 0, grid);
                            for i in 0..work.bounces {
                                let _step = crate::viewport_gpu_timing::deferred::resident(
                                    base + index + 1 + i as usize,
                                    1,
                                );
                                self.bounce.dispatch(enc, (i % 2) as usize, grid);
                            }
                            let _end = crate::viewport_gpu_timing::deferred::resident(
                                base + index + n - 1,
                                1,
                            );
                            self.accumulate.dispatch(enc, 0, grid);
                        }
                        if let Some(probe) = choice.and_then(|c| c.probe) {
                            probe.finish(enc);
                        }
                        joined_until = index + n;
                    } else {
                        self.inject.dispatch(enc, 0, grid);
                    }
                }
                Bounce(i) => {
                    if index >= joined_until {
                        self.bounce.dispatch(enc, (i % 2) as usize, grid);
                    }
                }
                Accumulate => {
                    if index >= joined_until {
                        self.accumulate.dispatch(enc, 0, grid);
                    }
                    stats.probe_updates += 1;
                    stats.updated_probe_cells += u64::from(regions[level as usize].cells());
                    stats.level_updates[level as usize] += 1;
                    if level != 0 {
                        select_grid(enc, 0);
                    }
                }

                Particles => {
                    let buffers = self.particles.as_mut().ok_or("missing simulation pass")?;
                    let step = frame.particles;
                    if buffers.program != catalog.program {
                        if buffers.program.kernel() != catalog.program.kernel() {
                            buffers.step = Compute::new(
                                &self.device,
                                &buffers.module,
                                catalog.program.kernel(),
                                &[&[
                                    (0, &self.uniforms),
                                    (1, &buffers.state),
                                    (2, &self.voxels),
                                    (3, &self.solids),
                                    (9, &buffers.force_table),
                                ]],
                            );
                        }
                        q.write_buffer(&buffers.force_table, 0, &catalog.program.pack());
                        buffers.program = catalog.program.clone();
                    }
                    if step.rewind {
                        enc.copy_buffer_to_buffer(
                            &buffers.seed,
                            0,
                            &buffers.state,
                            0,
                            buffers.seed.size(),
                        );
                    }
                    if step.expired || step.steps != 0 {
                        buffers
                            .step
                            .dispatch(enc, 0, [catalog.count().div_ceil(64), 1, 1]);
                    }
                    stats.parallel_particle_pack = buffers.pack.dispatch(enc, catalog.count());
                    stats.linear_particle_program = buffers.program.is_linear();

                    buffers.tick = step.end();
                    stats.particle_steps += step.steps;
                    if buffers.tick < step.target {
                        ctx.frame.request_redraw();
                    }
                }
                Feedback => {
                    self.resolve.dispatch(enc, 0, [1; 3]);
                    enc.copy_buffer_to_buffer(
                        &self.pose_map,
                        0,
                        &t.staging,
                        t.staging.size() - 8,
                        8,
                    );
                    enc.copy_buffer_to_buffer(&t.list, 0, &t.staging, 0, t.list.size());
                    enc.copy_buffer_to_buffer(&self.indirect, 0, &t.staging, t.list.size(), 16);
                    let bins = u64::from(self.groups) * 16;
                    enc.copy_buffer_to_buffer(
                        &self.indirect,
                        16,
                        &t.staging,
                        t.staging.size() - 8 - bins,
                        bins,
                    );
                    if !viewport_depth && let Some(pass) = &self.meshlets {
                        enc.copy_buffer_to_buffer(
                            &pass.args,
                            0,
                            &t.staging,
                            t.list.size() + 16,
                            48,
                        );
                    }
                    let (tx, rx) = mpsc::sync_channel(1);
                    enc.map_buffer_on_submit(&t.staging, wgpu::MapMode::Read, .., move |r| {
                        let _ = tx.send(r);
                    });
                    t.measured_depth = frame.measure_depth();
                    t.result = Some(rx);
                    t.needed = false;
                }
                ClearDemand => crate::viewport_gpu_timing::deferred::clear(enc, &self.demand),
                Opaque | ParticleDraw | MergeVoxels | ShareProbes => {
                    return Err("unexpected raster pass in compute graph".into());
                }
            }
        }
        if let Some(marker) = probe_marker {
            marker.finish("radiance", None, 0);
        }
        #[cfg(xrg_bindings)]
        xrg::report(encode_start, &self.xrg_kernels, plan_ns, missed);
        #[cfg(xrg_bindings)]
        if stats.draws == 16 {
            xrg::capture(&self.device, enc, &self.history);
        }

        Ok(())
    }
}
struct VoxelClear<'a> {
    device: &'a Device,
    voxels: &'a Buffer,
    indirect: &'a Buffer,
    mask: &'a Buffer,
    jobs: &'a Buffer,
    kernel: Option<&'a Compute>,
}
fn clear_voxels(
    enc: &mut wgpu::CommandEncoder,
    targets: VoxelClear<'_>,
    v: Volume,
    levels: u8,
    repair: &damage::Repair,
    stats: &mut Statistics,
) -> Result<()> {
    let cell_count = v.size.iter().product::<u32>();
    let bytes = u64::from(cell_count) * 4;
    let full = repair.layers & !repair.partial;
    for layer in 0..levels {
        if full & (1 << layer) != 0 {
            enc.clear_buffer(targets.voxels, u64::from(layer) * bytes, Some(bytes));
        }
    }
    if full & 1 != 0 {
        enc.clear_buffer(targets.indirect, 0, Some(4));
    }
    if !repair.jobs.is_empty() {
        let mut upload = Vec::new();
        words(&mut upload, repair.bits);
        let offset = upload.len() as u64;
        words(&mut upload, repair.jobs.iter().copied());
        let staging = buffer(
            targets.device,
            "Voxel repair upload",
            &upload,
            Use::COPY_SRC,
        );
        enc.copy_buffer_to_buffer(&staging, 0, targets.mask, 0, offset);
        enc.copy_buffer_to_buffer(
            &staging,
            offset,
            targets.jobs,
            0,
            (upload.len() as u64) - offset,
        );
        targets
            .kernel
            .as_ref()
            .ok_or("missing brick kernel")?
            .dispatch(enc, 0, [repair.jobs.len() as u32, 1, 1]);
        stats.partial_voxel_updates += 1;
        stats.cleared_voxel_tiles += repair.jobs.len() as u64;
    }
    stats.cleared_voxel_cells += u64::from(repair.cells);

    Ok(())
}
fn voxelize(
    enc: &mut wgpu::CommandEncoder,
    voxel: Option<&VoxelPipelines>,
    count: u32,
    triangles: u32,
    partial: bool,
    stats: &mut Statistics,
) -> Result<()> {
    if count > 0 {
        let voxel = voxel.ok_or("missing voxel pass")?;
        if partial {
            enc.clear_buffer(&voxel.grid, 4, Some(4));
            voxel.select.dispatch(enc, 0, [count.div_ceil(64), 1, 1]);
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                enc,
                &wgpu::ComputePassDescriptor {
                    label: Some("voxelize"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(&voxel.raster.pipeline);
            pass.set_bind_group(0, &voxel.raster.groups[1], &[]);
            pass.dispatch_workgroups_indirect(&voxel.grid, 0);
        } else if let Some(packed) = &voxel.packed {
            packed.dispatch(enc, 0, [1, count.div_ceil(8), 1]);
            stats.packed_voxel_updates += 1;
        } else {
            voxel
                .raster
                .dispatch(enc, 0, [triangles.div_ceil(64), count, 1]);
        }
    }
    stats.voxel_updates += 1;

    Ok(())
}

//! Per-frame decisions shared by uploads, compute commands and publication.
//! Only Work is a cache key. Camera matrices, dirty regions and simulation
//! clocks belong to this frame even if the command ordering is reused.
use super::*;

pub(super) struct Residency {
    pub casting: bool,
    pub changed: bool,
}

pub(super) struct FramePlan {
    pub work: Work,
    pub residency: Residency,
    pub camera: [[f32; 4]; 4],
    pub moved: bool,
    pub reverse: bool,
    pub hiz: bool,
    pub adaptive_hiz: bool,
    pub viewport_depth: bool,
    pub retest: bool,
    pub grid_origins: [[f32; 4]; 4],
    pub shifted: u8,
    pub regions: [scene::ProbeRegion; 4],
    pub repair: damage::Repair,
    pub refresh_cache: bool,
    pub grid_enabled: bool,
    pub particles: ParticleStep,
}

#[derive(Clone, Copy)]
pub(super) struct ParticleStep {
    pub target: u64,
    pub expired: bool,
    pub rewind: bool,
    pub start: u64,
    pub steps: u64,
    pub simulate: bool,
}

impl ParticleStep {
    fn new(seconds: f32, first: bool, clock: Option<(u64, u64)>) -> Self {
        let Some((current, last_tick)) = clock else {
            return Self {
                target: 0,
                expired: false,
                rewind: false,
                start: 0,
                steps: 0,
                simulate: false,
            };
        };
        let target = ((f64::from(seconds).max(0.) * 120.).round() as u64).min(last_tick);
        let expired = target == last_tick;
        let rewind = first || target < current;
        let start = if rewind { 0 } else { current };
        let steps = if expired { 0 } else { (target - start).min(16) };
        Self {
            target,
            expired,
            rewind,
            start,
            steps,
            simulate: rewind || current != target,
        }
    }

    pub(super) fn end(self) -> u64 {
        if self.expired {
            self.target
        } else {
            self.start + self.steps
        }
    }
}

impl Resources {
    pub(super) fn sync_assets(
        &mut self,
        ctx: &SceneExtensionPrepare<'_>,
        inputs: &Inputs<'_>,
        stats: &mut Statistics,
    ) -> Result<Residency> {
        let b = inputs.batch;
        let catalog = inputs.catalog;
        let changes = inputs.changes;
        let q = ctx.queue;
        let first = !self.initialized;
        if !first
            && (changes.layers
                || changes.material_layout
                || changes.material_span.is_some()
                || (catalog.native_shadows && !self.casting))
        {
            let reserved = WorldReservation::calculate(b, catalog).buffer_bytes;
            #[cfg(not(xrg_bindings))]
            let reserved =
                reserved - b.volume.size.into_iter().map(u64::from).product::<u64>() * 48;
            // Palette storage grows in place. Retain the maximum charge
            // while the backing buffers outlive a shortened material list.
            let shared = if catalog.arena.is_some() {
                (catalog.vertices
                    + catalog
                        .stream
                        .as_ref()
                        .map_or(0, GeometryStream::vertex_capacity)) as u64
                    * 112
            } else {
                0
            };
            self.lease.grow_batch(reserved - shared)?;
        }
        if first || changes.layers {
            self.draw = None;
            self.layers = (!catalog.palette.layers.is_empty()).then(|| {
                let bytes = catalog.palette.layer_bytes();
                stats.layer_bytes += bytes.len() as u64;
                buffer(&self.device, "PBR layer palette", &bytes, Use::STORAGE)
            });
        }
        if first || changes.material_layout {
            self.indices = index::Indices::build(&self.device, b, catalog);
            stats.indexed_vertices = self.indices.as_ref().map_or(0, |i| i.unique);
            stats.index_bytes = self.indices.as_ref().map_or(0, |i| i.buffer.size());
        }
        if first {
            if !catalog.palette.surfaces.is_empty() {
                stats.material_uploads += 1;
                stats.material_bytes += (1 + catalog.palette.surfaces.len() as u64) * 48;
            }
            stats.material_index_uploads += u64::from(!catalog.palette.triangles.is_empty());
        } else {
            let mut patch = |buf: &mut Buffer, offset: u64, data: Vec<u8>| {
                if offset + data.len() as u64 > buf.size() {
                    // Only replacing the entire table can increase capacity.
                    debug_assert_eq!(offset, 0);
                    *buf = buffer(
                        ctx.device,
                        "Expanded world material data",
                        &data,
                        Use::STORAGE | Use::COPY_DST,
                    );
                    self.draw = None;
                } else {
                    q.write_buffer(buf, offset, &data);
                }
            };
            if let Some(span) = changes.material_span.clone() {
                stats.material_uploads += 1;
                stats.material_bytes += span.len() as u64 * 48;
                patch(
                    &mut self.surfaces,
                    span.start as u64 * 48,
                    catalog.palette.encode(span),
                );
            }
            if changes.material_layout {
                stats.material_index_uploads += 1;
                patch(&mut self.material_ids, 0, catalog.palette.indices());
            }
        }
        let casting = ctx.native_shadows && catalog.native_shadows && catalog.opacity == 1.;
        if casting && (!self.casting || first || changes.material_layout) {
            self.shadow_indices =
                index::Indices::shadows(&self.device, b, catalog, self.indices.as_ref());
            stats.shadow_vertices = self.shadow_indices.as_ref().map_or(0, |i| i.unique);
            stats.shadow_index_bytes = self.shadow_indices.as_ref().map_or(0, |i| i.buffer.size());
        } else if !catalog.native_shadows {
            self.shadow_indices = None;
            stats.shadow_vertices = 0;
            stats.shadow_index_bytes = 0;
        }
        let residency_changed = if let Some(stream) = self.paging.as_mut() {
            if self.reset_pages {
                stream.retry();
            }
            stream.update(q, catalog, b, &self.mesh, &self.ranges, stats)?
        } else {
            false
        };

        Ok(Residency {
            casting,
            changed: residency_changed,
        })
    }

    pub(super) fn plan_frame(
        &mut self,
        ctx: &mut SceneExtensionPrepare<'_>,
        inputs: &Inputs<'_>,
        residency: Residency,
        stats: &mut Statistics,
    ) -> Result<FramePlan> {
        let camera = ctx.frame.camera.clip_rows();
        let first = !self.initialized;
        let (b, catalog, changes, f) = (inputs.batch, inputs.catalog, inputs.changes, inputs.frame);
        let casting = residency.casting;
        let residency_changed = residency.changed;
        let focus = inputs.focus;
        let changed = first
            || changes.geometry
            || casting != self.casting
            || !changes.segments.is_empty()
            || ((!catalog.motion.is_empty() || !catalog.segments.is_empty())
                && self.time != Some(f.seconds));
        let moved = changed
            || ((changes.animated > 0 || catalog.response.windy()) && self.time != Some(f.seconds));
        let levels = catalog.scene.light_levels;
        let grid_origins = scene::grids(
            b.volume,
            focus.or_else(|| {
                catalog
                    .scene
                    .follow_camera
                    .then(|| ctx.frame.camera.eye_position())
            }),
        );
        let mut shifted = 0u8;
        for (i, &grid) in grid_origins.iter().take(levels as usize).enumerate() {
            if !finite(grid) {
                return Err("invalid grid origin".into());
            }
            if first || grid != stats.grid_origins[i] {
                shifted |= 1 << i;
            }
        }
        let classify = changed
            || residency_changed
            || shifted != 0
            || self.camera != Some(camera)
            || self.viewport != Some(ctx.frame.size);
        let mut damage = changes.damage.clone();
        if catalog.scene.voxelize && catalog.scene.include_view {
            self.view_geometry.prepare(
                ctx,
                &self.uniforms,
                &self.voxels,
                (&self.indirect, &self.damage_mask),
                &mut damage,
                stats,
                &mut self.lease,
            )?;
        }
        let eligible = !catalog.scene.occluders.is_empty() && ctx.single_sample;
        let adaptive_hiz = catalog.cluster_occlusion == ClusterOcclusion::Adaptive;
        let viewport_depth = eligible
            && catalog.cluster_occlusion == ClusterOcclusion::Viewport
            && ctx.frame.size != [1, 1];
        let hiz = eligible
            && (!adaptive_hiz
                || if moved || classify {
                    self.depth_history.schedule(stats.draws, &self.lease)
                } else {
                    self.last_hiz
                });
        let reverse = ctx.frame.camera.depth_clear() != 1.;
        if let Some(pass) = &mut self.meshlets {
            // Keep shared scratch hot between probes. Its contents are
            // overwritten before the next batch consumes them.
            let prior = pass.depth_layout();
            pass.resize(
                &self.device,
                ctx.frame.size,
                reverse,
                eligible,
                &mut self.lease,
            )?;
            if prior != pass.depth_layout() {
                self.plans.retain(|work, _| !work.hiz);
            }
        }
        let ordered = self.ordered.is_some()
            && ctx.single_sample
            && !catalog.single_sided
            && catalog.opacity == 1.
            && self.layers.is_none()
            && ctx.frame.size.iter().all(|&v| v <= 65535);
        let retest = self.meshlets.is_some()
            && (moved || classify || self.last_hiz != hiz || ordered != self.use_ordered);
        self.use_ordered = ordered;
        self.depth_dirty = retest;
        if let (Some(panel), Some(step)) = (&self.cloth, &changes.cloth) {
            panel.step(ctx.encoder, ctx.queue, step);
            stats.cloth_steps += 1;
        }
        let all = (1u8 << levels) - 1;
        let repair = if catalog.scene.voxelize {
            if self.time != Some(f.seconds) {
                damage.animate(b, f, inputs.bindings, changes.animated_voxels);
            }
            damage.plan(b.volume, &grid_origins, levels, shifted)
        } else {
            damage::Repair::default()
        };
        let voxel_levels = repair.layers;
        let voxels = voxel_levels != 0;
        // A changed list may enter the grid path even when every edited
        // light is outside the probe volume (e.g. crossing 8 -> 9 lights).
        let refresh_cache = catalog.shadow_acceleration()
            && (first || changes.light_bounds || changes.disk_radius || shifted != 0);
        let mut dirty_levels =
            if first || self.probes_suspended || changes.integrate || refresh_cache {
                all
            } else {
                shifted | voxel_levels
            };
        let mut regions = [scene::ProbeRegion {
            low: [0; 3],
            high: b.volume.size,
        }; 4];
        if let Some(area) = changes.footprint {
            for i in 0..usize::from(levels) {
                if dirty_levels & (1 << i) == 0 {
                    regions[i] = area.region(b.volume, grid_origins[i]);
                    if regions[i].cells() != 0 {
                        dirty_levels |= 1 << i;
                    }
                }
            }
        }
        // A shared volume can still illuminate other participants. Only an
        // independent batch may suspend propagation and discard history.
        if !ctx.voxel_gi && self.linked.is_none() {
            dirty_levels = 0;
        }
        let light = dirty_levels != 0;
        if self.linked.is_some() {
            // Other occupants may invalidate any probe, even on a static local frame.
            regions.fill(scene::ProbeRegion {
                low: [0; 3],
                high: b.volume.size,
            });
        }

        let particles = ParticleStep::new(
            f.seconds,
            first,
            self.particles.as_ref().map(|p| (p.tick, p.last_tick)),
        );
        let grid_enabled = catalog.use_light_grid(&f.lights);
        let work = Work {
            light_grid: grid_enabled && (changes.light_bounds || first),
            // Reconstruct the unoccluded cut even for a static member. A
            // moving or removed peer may have hidden it on the last frame.
            meshlets: retest || viewport_depth,
            hiz: hiz && retest && !viewport_depth,
            classify,
            pose: !catalog.rigid && (moved || classify),
            rig: self.assemble.is_some(),
            view: self.view_geometry.present(),
            voxels,
            bounces: if light && self.linked.is_none() {
                b.volume.bounces
            } else {
                0
            },
            levels: dirty_levels,
            particles: self.particles.is_some(),
            simulate: particles.simulate,
            feedback: false,
        };

        Ok(FramePlan {
            work,
            residency,
            camera,
            moved,
            reverse,
            hiz,
            adaptive_hiz,
            viewport_depth,
            retest,
            grid_origins,
            shifted,
            regions,
            repair,
            refresh_cache,
            grid_enabled,
            particles,
        })
    }
}

impl FramePlan {
    pub(super) fn measure_depth(&self) -> bool {
        self.adaptive_hiz && self.hiz && self.retest
    }

    pub(super) fn feedback_needed(&self, changes: &Changes, uploaded: bool) -> bool {
        self.retest
            || self.moved
            || self.work.classify
            || self.particles.simulate
            || uploaded
            || self.work.voxels
            || changes.material_span.is_some()
            || changes.material_layout
    }
}

#[cfg(test)]
mod tests {
    use super::ParticleStep;
    #[test]
    fn simulation_catches_up_rewinds_and_stops_at_expiry() {
        let step = ParticleStep::new(1., false, Some((20, 180)));
        assert_eq!((step.target, step.steps, step.end()), (120, 16, 36));
        let rewound = ParticleStep::new(0.1, false, Some((100, 180)));
        assert!(rewound.rewind);
        assert_eq!(rewound.end(), 12);
        let expired = ParticleStep::new(2., false, Some((100, 180)));
        assert!(expired.expired);
        assert_eq!((expired.steps, expired.end()), (0, 180));
        assert!(!ParticleStep::new(2., false, Some((180, 180))).simulate);
        assert!(!ParticleStep::new(0., true, None).simulate);
    }
}

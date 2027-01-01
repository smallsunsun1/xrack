use std::time::Duration;
use web_time::Instant;

use xrack_runtime::{
    FrameCadence, GeometryTarget, Node, PresentationCadenceFeedback, PresentationTiming,
    RenderStats3D, SceneResourceStats, ViewportGpuFrame, ViewportParticleEmitterStats,
    ViewportParticleStats, ViewportRenderStats, ViewportRenderWork, ViewportStatistics,
    WindowFrameTiming,
};

use super::{SceneDrawStats, SceneRenderer, effect_history::Owner};
use crate::frame::viewport_commands::ViewportCommands;

const MAX_VIEWPORT_REPORTS: usize = 64;
const RESOURCE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct ViewportCollector {
    enabled: bool,
    inspector_first_frame: u64,
    statistics: ViewportStatistics,
    pending: Vec<(GeometryTarget, RenderStats3D)>,
    last_resource_sample: Option<Instant>,
    submission_epoch: Option<Instant>,
    submitted_frames: FrameCadence,
    presentation: Option<PresentationTiming>,
    pub(super) particles: Option<ViewportParticleStats>,
}

#[derive(Clone)]
pub(crate) struct RenderSampleTarget {
    pub target: GeometryTarget,
    pub revision: i64,
}

pub(crate) struct RecordedViewport {
    started: Instant,
    counters: SceneDrawStats,
    shadows: u64,
    mesh_bytes: u64,
    inspector: bool,
    pub commands: ViewportCommands,
    pub samples: Vec<RenderSampleTarget>,
}

impl ViewportCollector {
    pub fn enable(&mut self, enabled: bool, gpu_supported: bool) {
        self.statistics.gpu_timing_supported = gpu_supported;
        if self.enabled != enabled {
            self.enabled = enabled;
            self.inspector_first_frame = self.statistics.frame.saturating_add(1);
            self.statistics.gpu = None;
            self.statistics.resources = None;
            self.statistics.frame_timing = None;
            self.last_resource_sample = None;
            self.clear();
        }
    }

    pub fn set_gpu(&mut self, frame: Option<ViewportGpuFrame>) {
        self.statistics.gpu = frame;
    }

    pub fn report_gpu(&mut self, frame: ViewportGpuFrame) -> bool {
        if self.enabled
            && frame.frame >= self.inspector_first_frame
            && self
                .statistics
                .gpu
                .as_ref()
                .is_none_or(|previous| previous.frame < frame.frame)
        {
            self.set_gpu(Some(frame));
            true
        } else {
            false
        }
    }

    pub fn begin_frame(&mut self, gpu_supported: bool) {
        self.statistics.frame = self.statistics.frame.wrapping_add(1);
        self.statistics.gpu_timing_supported = gpu_supported;
        if self.enabled {
            self.clear();
        }
    }

    pub fn gpu_frame(&self) -> Option<u64> {
        self.statistics
            .gpu_timing_supported
            .then_some(self.statistics.frame)
    }

    pub fn frame(&self) -> u64 {
        self.statistics.frame
    }

    pub fn reset_frame_timing(&mut self) {
        self.submission_epoch = None;
        self.submitted_frames = FrameCadence::default();
        self.presentation = None;
        self.statistics.frame_timing = None;
    }

    pub fn tracks_frame_timing(&self) -> bool {
        self.enabled || self.submission_epoch.is_some()
    }

    pub(super) fn display_interval(&self) -> Option<(u64, u64)> {
        let sample = self.presentation.as_ref()?.sample(Instant::now())?;
        Some((sample.frame, sample.interval_micros?))
    }
    pub fn presentation_cadence_feedback(&mut self) -> PresentationCadenceFeedback {
        self.presentation
            .get_or_insert_with(PresentationTiming::default)
            .feedback(self.statistics.frame)
    }

    pub fn resource_sample_due(&self) -> Option<Instant> {
        let requested = self.pending.iter().any(|(_, sample)| sample.valid);
        if !requested && (!self.enabled || self.statistics.views.is_empty()) {
            return None;
        }
        let now = Instant::now();
        (requested
            || self
                .last_resource_sample
                .is_none_or(|last| now.duration_since(last) >= RESOURCE_INTERVAL))
        .then_some(now)
    }

    pub fn finish_samples(
        &mut self,
        submitted: bool,
        submitted_at: Option<Instant>,
        resources: Option<(Instant, SceneResourceStats)>,
    ) -> bool {
        if let Some((time, resources)) = resources {
            self.last_resource_sample = Some(time);
            self.statistics.resources = Some(resources);
        }
        let timing = submitted_at.and_then(|now| {
            let epoch = *self.submission_epoch.get_or_insert(now);
            let micros =
                u64::try_from(now.saturating_duration_since(epoch).as_micros()).unwrap_or(u64::MAX);
            self.submitted_frames.record(self.statistics.frame, micros);
            if !self.enabled && !self.pending.iter().any(|(_, sample)| sample.valid) {
                return None;
            }
            Some(WindowFrameTiming {
                submitted: self.submitted_frames.sample(micros)?,
                presented: self
                    .presentation
                    .as_ref()
                    .and_then(|timing| timing.sample(now)),
            })
        });
        self.statistics.frame_timing = timing;
        let mut changed = false;
        for (target, sample) in self.pending.drain(..) {
            if submitted && let Some(handle) = target.resolve() {
                let sample = if let Some((_, resources)) = resources {
                    sample.with_resources(resources)
                } else {
                    sample
                };
                let sample = if let Some(timing) = timing {
                    sample.with_frame_timing(timing)
                } else {
                    sample
                };
                changed |= handle.publish_render_stats(sample);
            }
        }
        changed
    }

    pub fn clear(&mut self) {
        self.statistics.views.clear();
        self.statistics.truncated = false;
    }

    pub fn statistics(&self) -> Option<&ViewportStatistics> {
        self.enabled.then_some(&self.statistics)
    }
}

impl SceneRenderer {
    pub(crate) fn begin_viewport_recording(&mut self, node: &Node) -> Option<RecordedViewport> {
        let collector = &mut self.viewport_collector;
        let revision = node.int("render-stats-revision").unwrap_or(0);
        let mut samples = Vec::new();
        for target in node.geometry_targets() {
            if target
                .resolve()
                .is_some_and(|handle| handle.needs_render_stats(revision))
                && !collector.pending.iter().any(|(old, _)| old == target)
                && !samples
                    .iter()
                    .any(|sample: &RenderSampleTarget| &sample.target == target)
            {
                if revision > 0 {
                    samples.push(RenderSampleTarget {
                        target: target.clone(),
                        revision,
                    });
                } else {
                    collector
                        .pending
                        .push((target.clone(), RenderStats3D::default()));
                }
            }
        }
        let room = collector.statistics.views.len() < MAX_VIEWPORT_REPORTS;
        let inspector = collector.enabled && room;
        collector.statistics.truncated |= collector.enabled && !room;
        collector.particles = None;
        if !inspector && samples.is_empty() {
            return None;
        }
        if let Some(xrack_runtime::PropertyRef::SceneParticleEmitters(emitters)) =
            node.properties.get("particle-emitters")
            && !emitters.is_empty()
        {
            collector.particles = Some(ViewportParticleStats {
                budget: super::particles::particle_budget(node),
                emitters: if inspector {
                    emitters
                        .iter()
                        .map(|emitter| ViewportParticleEmitterStats {
                            id: emitter.emitter_id.clone(),
                            limit: emitter.max_particles,
                            candidates: 0,
                        })
                        .collect()
                } else {
                    Vec::new()
                },
                ..Default::default()
            });
        }
        Some(RecordedViewport {
            started: Instant::now(),
            counters: self.stats,
            shadows: self.shadow_passes(),
            mesh_bytes: self.mesh_bytes_uploaded(),
            inspector,
            commands: ViewportCommands::new(inspector),
            samples,
        })
    }

    pub(crate) fn finish_viewport_recording(
        &mut self,
        recording: Option<RecordedViewport>,
        owner: Owner<'_>,
        work: ViewportRenderWork,
        output_size: [u32; 2],
    ) {
        let Some(before) = recording else { return };
        let after = &self.stats;
        let linked = after
            .linked_transparency_composites
            .saturating_sub(before.counters.linked_transparency_composites);
        let blended = after
            .transparency_composites
            .saturating_sub(before.counters.transparency_composites)
            .saturating_sub(linked);
        let raster_size = (matches!(
            work,
            ViewportRenderWork::Inline | ViewportRenderWork::Offscreen
        ) && after.last_raster_size != [0, 0])
        .then_some(after.last_raster_size);
        let (command_passes, command_passes_truncated, assets) = before.commands.take_details();
        let item = ViewportRenderStats {
            path: if before.inspector {
                owner.path.to_vec()
            } else {
                Vec::new()
            },
            id: owner.id.filter(|_| before.inspector).map(str::to_owned),
            work,
            output_size,
            raster_size,
            samples: raster_size.map(|_| after.last_sample_count),
            cpu_record_micros: u64::try_from(before.started.elapsed().as_micros())
                .unwrap_or(u64::MAX),
            commands: before.commands.totals(),
            command_passes,
            command_passes_truncated,
            assets,
            mesh_draws: after
                .color_draws
                .saturating_sub(before.counters.color_draws),
            mesh_vertices: after
                .color_vertices
                .saturating_sub(before.counters.color_vertices),
            sprite_draws: after
                .particle_draws
                .saturating_sub(before.counters.particle_draws),
            sprites: after
                .particle_instances
                .saturating_sub(before.counters.particle_instances),
            particles: self.viewport_collector.particles.take(),
            shadow_passes: self.shadow_passes().saturating_sub(before.shadows),
            reflection_faces: after
                .reflection_capture_faces
                .saturating_sub(before.counters.reflection_capture_faces),
            capture_passes: after
                .scene_capture_passes
                .saturating_sub(before.counters.scene_capture_passes),
            depth_prepass_draws: after
                .material_depth_prepass_draws
                .saturating_sub(before.counters.material_depth_prepass_draws),
            mesh_upload_bytes: self.mesh_bytes_uploaded().saturating_sub(before.mesh_bytes),
            blended_resolves: blended,
            linked_resolves: linked,
            linked_working_bytes: (linked != 0).then_some(after.linked_transparency_bytes),
        };
        let collector = &mut self.viewport_collector;
        for sample in before.samples {
            let stats = RenderStats3D::recorded(
                sample.revision,
                collector.statistics.frame,
                &item,
                collector.statistics.gpu_timing_supported,
            );
            collector.pending.push((sample.target, stats));
        }
        if before.inspector {
            collector.statistics.views.push(item);
        }
    }

    fn mesh_bytes_uploaded(&self) -> u64 {
        self.scene.as_ref().map_or(0, |scene| {
            let transfers = &scene.meshes.transfers;
            transfers.vertex_bytes + transfers.index_bytes + transfers.deformation_bytes
        })
    }
}

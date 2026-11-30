use std::{
    ops::Deref,
    sync::{Arc, LazyLock},
};

use crate::{SceneResourceStats, ViewportGpuStats, ViewportRenderStats, WindowFrameTiming};

/// A snapshot of the work recorded for one viewport.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderStats3D(Option<Arc<RenderStats3DData>>);

#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderStats3DData {
    pub valid: bool,
    pub revision: i64,
    pub frame: i64,
    pub work: String,
    pub output_width: i64,
    pub output_height: i64,
    pub raster_width: i64,
    pub raster_height: i64,
    pub samples: i64,
    pub cpu_micros: i64,
    pub commands_complete: bool,
    pub render_passes: i64,
    pub compute_passes: i64,
    pub compute_dispatches: i64,
    pub draw_calls: i64,
    pub draw_vertex_references: i64,
    pub mesh_draws: i64,
    pub mesh_vertices: i64,
    pub sprite_draws: i64,
    pub sprites: i64,
    pub particle_budget: i64,
    pub particle_candidates: i64,
    pub particle_submitted: i64,
    pub particle_prepare_micros: i64,
    pub shadow_passes: i64,
    pub reflection_faces: i64,
    pub capture_passes: i64,
    pub depth_prepass_draws: i64,
    pub mesh_upload_bytes: i64,
    pub frame_timing_valid: bool,
    pub frame_interval_micros: i64,
    pub max_frame_interval_micros: i64,
    pub frames_per_second: i64,
    pub frame_timing_truncated: bool,
    pub presentation_frame: i64,
    pub presentation_timing_valid: bool,
    pub presentation_interval_micros: i64,
    pub max_presentation_interval_micros: i64,
    pub presentations_per_second: i64,
    pub presentation_timing_truncated: bool,
    pub resource_frame: i64,
    pub graphics_backend: String,
    pub cached_mesh_buffers: i64,
    pub cached_mesh_bytes: i64,
    pub cached_textures: i64,
    pub cached_texture_bytes: i64,
    pub packed_texture_bytes: i64,
    pub viewport_cache_bytes: i64,
    pub scene_draw_pipelines: i64,
    pub effect_pipelines: i64,
    pub sky_compute_pipelines: i64,
    pub allocator_available: bool,
    pub device_allocations: i64,
    pub device_allocated_bytes: i64,
    pub device_reserved_bytes: i64,
    pub gpu_supported: bool,
    pub gpu_valid: bool,
    pub gpu_nanos: i64,
    pub gpu_passes: i64,
    pub gpu_truncated: bool,
}

impl Deref for RenderStats3D {
    type Target = RenderStats3DData;

    fn deref(&self) -> &Self::Target {
        static EMPTY: LazyLock<RenderStats3DData> = LazyLock::new(RenderStats3DData::default);
        self.0.as_deref().unwrap_or(&EMPTY)
    }
}

fn count(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

impl RenderStats3D {
    #[doc(hidden)]
    pub fn from_data(data: RenderStats3DData) -> Self {
        if data.valid {
            Self(Some(Arc::new(data)))
        } else {
            Self::default()
        }
    }

    #[doc(hidden)]
    pub fn recorded(revision: i64, frame: u64, stats: &ViewportRenderStats, gpu: bool) -> Self {
        let [output_width, output_height] = stats.output_size.map(i64::from);
        let [raster_width, raster_height] = stats.raster_size.unwrap_or_default().map(i64::from);
        let no_particles = Default::default();
        let particles = stats.particles.as_ref().unwrap_or(&no_particles);
        Self::from_data(RenderStats3DData {
            valid: true,
            revision,
            frame: count(frame),
            work: stats.work.name().into(),
            output_width,
            output_height,
            raster_width,
            raster_height,
            samples: stats.samples.map_or(0, i64::from),
            cpu_micros: count(stats.cpu_record_micros),
            commands_complete: stats.commands.complete,
            render_passes: count(stats.commands.render_passes),
            compute_passes: count(stats.commands.compute_passes),
            compute_dispatches: count(stats.commands.compute_dispatches),
            draw_calls: count(stats.commands.draw_calls),
            draw_vertex_references: count(stats.commands.draw_vertex_references),
            mesh_draws: count(stats.mesh_draws),
            mesh_vertices: count(stats.mesh_vertices),
            sprite_draws: count(stats.sprite_draws),
            sprites: count(stats.sprites),
            particle_budget: i64::from(particles.budget),
            particle_candidates: i64::from(particles.candidates),
            particle_submitted: i64::from(particles.submitted),
            particle_prepare_micros: count(particles.cpu_prepare_micros),
            shadow_passes: count(stats.shadow_passes),
            reflection_faces: count(stats.reflection_faces),
            capture_passes: count(stats.capture_passes),
            depth_prepass_draws: count(stats.depth_prepass_draws),
            mesh_upload_bytes: count(stats.mesh_upload_bytes),
            gpu_supported: gpu,
            ..Default::default()
        })
    }

    #[doc(hidden)]
    pub fn with_resources(mut self, resources: SceneResourceStats) -> Self {
        if let Some(data) = &mut self.0 {
            let data = Arc::make_mut(data);
            let allocator = resources.allocator.unwrap_or_default();
            data.resource_frame = count(resources.frame);
            data.graphics_backend = resources.graphics_backend.into();
            data.cached_mesh_buffers = count(resources.mesh_buffers);
            data.cached_mesh_bytes = count(resources.mesh_bytes);
            data.cached_textures = count(resources.textures);
            data.cached_texture_bytes = count(resources.texture_bytes);
            data.packed_texture_bytes = count(resources.packed_texture_bytes);
            data.viewport_cache_bytes = count(resources.viewport_cache_bytes);
            data.scene_draw_pipelines = count(resources.scene_draw_pipelines);
            data.effect_pipelines = count(resources.effect_pipelines);
            data.sky_compute_pipelines = count(resources.sky_compute_pipelines);
            data.allocator_available = resources.allocator.is_some();
            data.device_allocations = count(allocator.allocations);
            data.device_allocated_bytes = count(allocator.allocated_bytes);
            data.device_reserved_bytes = count(allocator.reserved_bytes);
        }
        self
    }

    #[doc(hidden)]
    pub fn with_frame_timing(mut self, timing: WindowFrameTiming) -> Self {
        if let Some(data) = &mut self.0 {
            let data = Arc::make_mut(data);
            let submitted = timing.submitted;
            let presented = timing.presented.unwrap_or_default();
            data.frame_timing_valid = submitted.interval_micros.is_some();
            data.frame_interval_micros = count(submitted.interval_micros.unwrap_or_default());
            data.max_frame_interval_micros =
                count(submitted.max_interval_micros.unwrap_or_default());
            data.frames_per_second = count(submitted.frames_per_second);
            data.frame_timing_truncated = submitted.truncated;
            data.presentation_frame = count(presented.frame);
            data.presentation_timing_valid = presented.interval_micros.is_some();
            data.presentation_interval_micros =
                count(presented.interval_micros.unwrap_or_default());
            data.max_presentation_interval_micros =
                count(presented.max_interval_micros.unwrap_or_default());
            data.presentations_per_second = count(presented.frames_per_second);
            data.presentation_timing_truncated = presented.truncated;
        }
        self
    }

    pub(crate) fn completed(mut self, gpu: &ViewportGpuStats, truncated: bool) -> Self {
        if let Some(data) = &mut self.0 {
            let data = Arc::make_mut(data);
            data.gpu_valid = true;
            data.gpu_truncated = truncated;
            data.gpu_nanos = count(gpu.gpu_nanos);
            data.gpu_passes = gpu.passes.iter().map(|pass| i64::from(pass.count)).sum();
        }
        self
    }

    pub(crate) fn matches(&self, revision: i64, frame: u64) -> bool {
        self.valid && self.revision == revision && self.frame == count(frame)
    }
}

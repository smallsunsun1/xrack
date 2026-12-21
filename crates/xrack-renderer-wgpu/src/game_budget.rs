//! Explicit game limits. Cache pressure cannot change raster dimensions,
//! shadow resolution, sampled material inputs or the simulation frequency.
use crate::{Renderer, gpu_world::TextureLimits};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameGpuBudget {
    pub world_bytes: u64,
    pub atlas_bytes: u64,
    pub upload_bytes_per_frame: u64,
    pub transient_cache_bytes: u64,
    /// Soft limits only discard idle content. Live views may temporarily exceed them.
    pub viewport_cache_bytes: u64,
    pub ui_layer_bytes: u64,
    pub target: Duration,
}
impl GameGpuBudget {
    /// Conservative starting values. The world pool is shared per device.
    /// These are engine allocations, not the process's entire GPU footprint.
    pub fn mobile() -> Self {
        Self {
            world_bytes: 256 << 20,
            atlas_bytes: 96 << 20,
            upload_bytes_per_frame: 4 << 20,
            transient_cache_bytes: 24 << 20,
            viewport_cache_bytes: 64 << 20,
            ui_layer_bytes: 32 << 20,
            target: Duration::from_nanos(16_666_667),
        }
    }
    pub fn validate(self) -> Result<(), String> {
        if self.atlas_bytes < 8
            || self.world_bytes < self.atlas_bytes
            || self.upload_bytes_per_frame < 4
            || self.upload_bytes_per_frame > self.atlas_bytes
            || self.transient_cache_bytes > self.world_bytes
            || self.transient_cache_bytes > (24 << 20)
            || !(1_000_000..=1_000_000_000).contains(&self.target.as_nanos())
        {
            return Err("Invalid GPU world, upload, transient or frame budget".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
pub struct GameGpuUsage {
    pub world: crate::gpu_world::DeviceUsage,
    pub textures: crate::gpu_world::TextureUsage,
    pub transient: crate::TransientUsage,
    pub raster: [u32; 2],
    pub shadow_atlas_bytes: u64,
    pub scene_mesh_bytes: u64,
    pub scene_texture_bytes: u64,
    pub viewport_cache_bytes: u64,
}

impl Renderer {
    /// Validate against live leases before changing the device-wide limits.
    pub fn set_game_gpu_budget(&mut self, budget: GameGpuBudget) -> Result<(), String> {
        budget.validate()?;
        let usage = self.game_gpu_usage();
        if budget.world_bytes < usage.world.reserved_bytes {
            return Err("GPU budget cannot evict active world resources".into());
        }
        // configure() checks the current atlas leases before making changes.
        self.set_world_texture_limits(TextureLimits {
            atlas_bytes: budget.atlas_bytes,
            upload_bytes_per_frame: budget.upload_bytes_per_frame,
        })?;
        self.set_world_memory_limit(budget.world_bytes)?;
        #[cfg(any(target_os = "ios", all(test, not(target_arch = "wasm32"))))]
        if std::env::var_os("XRACK_ASYNC_PROGRAMS").is_none_or(|v| v != "0")
            && self.programs.active()
        {
            self.scene3d.first_draw = Some(Default::default());
        }
        self.set_layer_budget(budget.ui_layer_bytes);
        self.set_transient_cache_limit(budget.transient_cache_bytes);
        self.viewport_textures
            .trim_idle(budget.viewport_cache_bytes);
        self.set_gpu_budget(budget.target)
    }
    /// Release unused render targets only. Live, progressive and borrowed
    /// textures keep their allocations even when the target cannot be met.
    pub fn maintain_game_gpu_budget(&mut self, budget: GameGpuBudget) -> u64 {
        self.viewport_textures
            .trim_idle(budget.viewport_cache_bytes)
    }
    pub fn game_gpu_usage(&self) -> GameGpuUsage {
        let resources = self.scene3d.resource_snapshot(
            self.adapter.get_info().backend.to_str(),
            &self.device,
            &self.viewport_textures,
        );
        let stats = self.scene_draw_stats();
        GameGpuUsage {
            world: self.world_memory_usage(),
            textures: self.world_texture_usage(),
            transient: self.transient_usage(),
            raster: stats.last_texture_size,
            scene_mesh_bytes: resources.mesh_bytes,
            scene_texture_bytes: resources.texture_bytes,
            viewport_cache_bytes: resources.viewport_cache_bytes,
            shadow_atlas_bytes: stats.shadow_atlas_bytes,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inconsistent_game_limits_are_rejected() {
        let valid = GameGpuBudget::mobile();
        assert!(valid.validate().is_ok());
        for bad in [
            GameGpuBudget {
                world_bytes: 7,
                ..valid
            },
            GameGpuBudget {
                target: Duration::ZERO,
                ..valid
            },
            GameGpuBudget {
                upload_bytes_per_frame: valid.atlas_bytes + 1,
                ..valid
            },
            GameGpuBudget {
                transient_cache_bytes: u64::MAX,
                ..valid
            },
        ] {
            assert!(bad.validate().is_err());
        }
    }
}

// Report categories separately. World, texture, atlas and transient budgets
// can refer to overlapping allocations. Driver totals are optional.
impl Renderer {
    pub fn gpu_report(&self) -> serde_json::Value {
        use serde_json::json;
        let usage = self.game_gpu_usage();
        let stats = self.scene_draw_stats();
        let (queues, history) = self.scene3d.ray_working_bytes();
        let native = self
            .device
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        let active = if stats.ray_frames == 0 {
            "off"
        } else if native {
            "query"
        } else {
            "compute"
        };
        let profile = self.gpu_capabilities();
        let scene = self.scene_capabilities();
        json!({
            "adapter":profile.json(),
            "scene":{"max_side":scene.max_side,"gpu_light_grid":scene.gpu_light_grid,"shader_textures":scene.shader_textures,
                "raster":stats.last_raster_size,"samples":stats.last_sample_count,"color_draws":stats.color_draws},
            "rays":{"active":active,"frames":stats.ray_frames,"skipped":stats.ray_budget_skips,"instances":stats.ray_instances,
                "triangles":stats.ray_triangles,"gpu_poses":stats.ray_gpu_poses,"mesh_builds":stats.ray_mesh_builds,
                "blas_refits":stats.ray_blas_refits,"tlas_refits":stats.ray_tlas_refits,"wave":queues>0},
            "memory":{"world_reserved":usage.world.reserved_bytes,"world_resident_textures":usage.textures.resident_bytes,
                "scene_meshes":usage.scene_mesh_bytes,"scene_textures":usage.scene_texture_bytes,
                "viewport_cache":usage.viewport_cache_bytes,"shadow_atlas":usage.shadow_atlas_bytes,
                "transient_peak":usage.transient.peak_bytes,"ray_queues":queues,"ray_history":history,
                "allocator_allocated":self.device.generate_allocator_report().map(|a|a.total_allocated_bytes)}
        })
    }
}

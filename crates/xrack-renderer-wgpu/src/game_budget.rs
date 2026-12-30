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
            || self.transient_cache_bytes > crate::transient_textures::MAX_BYTES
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

/// Three disjoint pools of frame attachments. Excludes mesh buffers, the asset
/// atlas and allocator totals, which can overlap other resource reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameCacheUsage {
    pub viewport_bytes: u64,
    /// Retained UI layers plus currently sampled 2D sources and their mip chains.
    pub ui_bytes: u64,
    pub transient_bytes: u64,
    pub limit: Option<u64>,
}

impl FrameCacheUsage {
    pub fn total(self) -> u64 {
        self.ui_bytes
            .saturating_add(self.viewport_bytes)
            .saturating_add(self.transient_bytes)
    }
    pub fn over_budget(self) -> u64 {
        self.total().saturating_sub(self.limit.unwrap_or(u64::MAX))
    }
}

/// Engine-managed storage. World reservations already include the streaming
/// atlas. Driver allocations, render pipelines, and untracked device objects
/// are intentionally outside this soft limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManagedGpuUsage {
    pub world_bytes: u64,
    pub mesh_bytes: u64,
    pub texture_bytes: u64,
    pub packed_map_bytes: u64,
    pub frames: FrameCacheUsage,
    pub limit: Option<u64>,
}
impl ManagedGpuUsage {
    fn assets(self) -> u64 {
        self.world_bytes
            .saturating_add(self.mesh_bytes)
            .saturating_add(self.texture_bytes)
            .saturating_add(self.packed_map_bytes)
    }
    pub fn total(self) -> u64 {
        self.assets().saturating_add(self.frames.total())
    }
    pub fn over_budget(self) -> u64 {
        self.total().saturating_sub(self.limit.unwrap_or(u64::MAX))
    }
}

#[derive(Default)]
pub(crate) struct Residency {
    limit: Option<u64>,
    next_sweep: u8,
    headroom: Option<u64>,
}

impl Renderer {
    /// Cap retained frame and asset storage together. Keep the device-wide
    /// world reservation limit and per-pool limits independent.
    pub fn set_managed_gpu_budget(&mut self, limit: Option<u64>) {
        self.residency = Residency {
            limit,
            next_sweep: 0,
            headroom: None,
        };
        if let Some(bytes) = limit {
            self.sweep_residency(bytes);
        } else {
            self.update_admission();
        }
    }
    pub fn managed_gpu_usage(&self) -> ManagedGpuUsage {
        let assets = self.scene3d.asset_footprint();
        ManagedGpuUsage {
            world_bytes: self.world_memory_usage().reserved_bytes,
            mesh_bytes: assets.mesh_bytes,
            texture_bytes: assets.texture_bytes,
            packed_map_bytes: assets.packed_texture_bytes,
            frames: self.frame_cache_usage(),
            limit: self.residency.limit,
        }
    }
    // Hashing a large collection of shared resources on every active frame
    // costs more than maintaining the frame caches. Bound the scan cadence.
    pub(crate) fn maintain_residency(&mut self) {
        if let Some(limit) = self.residency.limit {
            if self.residency.next_sweep == 0 {
                self.sweep_residency(limit);
                self.residency.next_sweep = 29;
                return;
            }
            self.residency.next_sweep -= 1;
        }
        if let Some(limit) = self.frame_cache_budget {
            self.trim_frame_caches(limit);
        }
    }

    fn sweep_residency(&mut self, limit: u64) {
        let assets = self.scene3d.asset_footprint();
        let pinned = self
            .world_memory_usage()
            .reserved_bytes
            .saturating_add(assets.mesh_bytes)
            .saturating_add(assets.texture_bytes)
            .saturating_add(assets.packed_texture_bytes);
        let remaining = limit.saturating_sub(pinned);
        self.residency.headroom = Some(remaining);
        self.update_admission();
        let frames =
            self.trim_frame_caches(remaining.min(self.frame_cache_budget.unwrap_or(u64::MAX)));
        if pinned.saturating_add(frames.total()) > limit {
            self.scene3d.release_idle_assets();
        }
    }

    /// Share one soft attachment limit between 2D and 3D. None disables
    /// aggregate trimming without changing any individual pool's limits.
    pub fn set_frame_cache_budget(&mut self, limit: Option<u64>) {
        self.frame_cache_budget = limit;
        self.update_admission();
        if let Some(bytes) = limit {
            self.trim_frame_caches(bytes);
        }
    }

    fn update_admission(&mut self) {
        self.viewport_textures.automatic_limit = self
            .residency
            .headroom
            .into_iter()
            .chain(self.frame_cache_budget)
            .min();
    }
    pub fn frame_cache_usage(&self) -> FrameCacheUsage {
        let transient = self.transient_usage();
        FrameCacheUsage {
            viewport_bytes: self
                .viewport_textures
                .cached_texture_bytes()
                .saturating_add(self.scene3d.reconstruction.history_bytes()),
            ui_bytes: self
                .retained_layers
                .resident_bytes()
                .saturating_add(self.scene_item_textures.published_2d_bytes()),
            transient_bytes: transient
                .cached_bytes
                .saturating_add(transient.uncached_bytes)
                .saturating_add(self.scene3d.transient_textures.feature_buffers.bytes())
                .saturating_add(self.scene3d.feature_scratch_bytes()),
            limit: self.frame_cache_budget,
        }
    }

    // Discard cheap scratch targets first, then idle viewport images and
    // reconstructible historical layers. The current frame always wins.
    pub(crate) fn trim_frame_caches(&mut self, limit: u64) -> FrameCacheUsage {
        let mut usage = self.frame_cache_usage();
        usage.limit = Some(limit);
        if usage.over_budget() == 0 {
            return usage;
        }
        let scratch = self.scene3d.feature_scratch_bytes();
        let fixed = self.scene3d.transient_textures.feature_buffers.bytes();
        let retained = self
            .scene3d
            .trim_feature_scratch(scratch.saturating_sub(usage.over_budget()));
        usage.transient_bytes -= scratch - retained;
        usage.transient_bytes = self
            .scene3d
            .transient_textures
            .trim_idle(
                usage
                    .transient_bytes
                    .saturating_sub(retained)
                    .saturating_sub(fixed)
                    .saturating_sub(usage.over_budget()),
            )
            .saturating_add(retained)
            .saturating_add(fixed);
        if usage.over_budget() > 0 {
            let history = self.scene3d.reconstruction.history_bytes();
            usage.viewport_bytes = self
                .viewport_textures
                .trim_idle(
                    usage
                        .viewport_bytes
                        .saturating_sub(history)
                        .saturating_sub(usage.over_budget()),
                )
                .saturating_add(history);
            self.viewport_textures.finish_canvas_frame(&mut self.canvas);
        }
        if usage.over_budget() > 0 {
            // Published material inputs remain live until their consumers
            // disappear. Charge their bytes before trimming optional layers.
            let pinned = self.scene_item_textures.published_2d_bytes();
            let allowance = usage
                .ui_bytes
                .saturating_sub(pinned)
                .saturating_sub(usage.over_budget());
            usage.ui_bytes =
                pinned.saturating_add(self.retained_layers.trim_idle(&mut self.canvas, allowance));
        }
        if usage.over_budget() > 0 {
            let history = self.scene3d.reconstruction.history_bytes();
            let retained = self
                .scene3d
                .reconstruction
                .trim_history(history.saturating_sub(usage.over_budget()));
            usage.viewport_bytes = usage.viewport_bytes.saturating_sub(history - retained);
        }
        usage
    }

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
        self.maintain_game_gpu_budget(budget);
        // Allow callers to tighten the shared ceiling independently after
        // installing the profile. World and atlas accounting stay separate.
        self.set_frame_cache_budget(Some(
            budget.world_bytes.min(
                budget
                    .viewport_cache_bytes
                    .saturating_add(budget.ui_layer_bytes)
                    .saturating_add(budget.transient_cache_bytes),
            ),
        ));
        self.set_managed_gpu_budget(Some(
            budget
                .world_bytes
                .saturating_add(self.frame_cache_budget.unwrap_or_default()),
        ));
        self.set_gpu_budget(budget.target)
    }
    /// Release unused render targets only. Live, progressive and borrowed
    /// textures keep their allocations even when the target cannot be met.
    pub fn maintain_game_gpu_budget(&mut self, budget: GameGpuBudget) -> u64 {
        let history = self.scene3d.reconstruction.history_bytes();
        self.viewport_textures
            .trim_idle(budget.viewport_cache_bytes.saturating_sub(history))
            .saturating_add(history)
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
    fn frame_budget_never_recycles_active_images() -> Result<(), Box<dyn std::error::Error>> {
        let gpu = pollster::block_on(crate::RenderDevice::request(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        ))?;
        let mut renderer = Renderer::with_device(gpu)?;
        renderer.set_game_gpu_budget(GameGpuBudget::mobile())?;
        let limit = renderer.transient_usage().cache_limit;
        assert!(renderer.frame_cache_usage().limit.is_some());
        let pool = &mut renderer.scene3d.transient_textures;
        pool.begin_frame();
        let a = pool.acquire(&renderer.device, [16, 16]);
        let b = pool.acquire(&renderer.device, [16, 16]);
        assert_ne!(a.0, b.0);
        renderer.set_frame_cache_budget(Some(1024));
        assert_eq!(renderer.frame_cache_usage().over_budget(), 1024);
        renderer.queue.submit([]);
        renderer
            .scene3d
            .transient_textures
            .finish_frame(&renderer.queue);
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        assert_eq!(renderer.trim_frame_caches(1024).total(), 1024);
        assert_eq!(renderer.transient_usage().cache_limit, limit);
        renderer.set_frame_cache_budget(None);
        assert_eq!(renderer.frame_cache_usage().limit, None);
        Ok(())
    }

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
        let managed = self.managed_gpu_usage();
        let caches = managed.frames;
        let profile = self.gpu_capabilities();
        let scene = self.scene_capabilities();
        json!({
            "adapter":profile.json(),
            "feedback":self.specialization_feedback().iter().map(|v| v.json()).collect::<Vec<_>>(),
            "managed":{"limit":managed.limit,"total":managed.total(),"over_budget":managed.over_budget(),
                "packed_maps":managed.packed_map_bytes},
            "frame_cache":{"total":caches.total(),"limit":caches.limit,"over_budget":caches.over_budget(),
                "ui":caches.ui_bytes,"viewport":caches.viewport_bytes,"transient":caches.transient_bytes},
            "scene":{"max_side":scene.max_side,"gpu_light_grid":scene.gpu_light_grid,"shader_textures":scene.shader_textures,
                "raster":stats.last_raster_size,"samples":stats.last_sample_count,"color_draws":stats.color_draws,
                "reconstructed_frames":stats.reconstructed_frames,"reconstruction_history_frames":stats.history_frames},
            "rays":{"active":active,"frames":stats.ray_frames,"skipped":stats.ray_budget_skips,"instances":stats.ray_instances,
                "dlss_frames":stats.dlss_frames,"dlss_rr_frames":stats.dlss_rr_frames,
                "dlss_rr_highlight_frames":stats.dlss_rr_highlight_frames,"path_frames":stats.path_frames,"path_bounces":stats.path_bounces,"area_triangles":stats.path_emitters,
                "denoised_frames":stats.path_denoised_frames,"motion_frames":stats.ray_motion_frames,"history_frames":stats.ray_history_frames,
                "triangles":stats.ray_triangles,"gpu_poses":stats.ray_gpu_poses,"mesh_builds":stats.ray_mesh_builds,
                "tree_upload_bytes":stats.ray_tree_upload_bytes,"updated_nodes":stats.ray_updated_nodes,
                "blas_refits":stats.ray_blas_refits,"tlas_refits":stats.ray_tlas_refits,
                "wave":stats.ray_wave_frames!=0,"wave_frames":stats.ray_wave_frames},
            "memory":{"world_reserved":usage.world.reserved_bytes,"world_resident_textures":usage.textures.resident_bytes,
                "scene_meshes":usage.scene_mesh_bytes,"scene_textures":usage.scene_texture_bytes,
                "viewport_cache":usage.viewport_cache_bytes,"shadow_atlas":usage.shadow_atlas_bytes,
                "transient_peak":usage.transient.peak_bytes,"ray_queues":queues,"ray_history":history,
                "allocator_allocated":self.device.generate_allocator_report().map(|a|a.total_allocated_bytes)}
        })
    }
}

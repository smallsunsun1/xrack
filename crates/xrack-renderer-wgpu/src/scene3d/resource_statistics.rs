//! Resource-cache footprint sampled after a submitted frame.

use std::collections::HashSet;

use xrack_runtime::{DeviceAllocatorStats, SceneResourceStats};

use super::{MeshBuffers, MeshCache, SceneRenderer, retained_view::ViewportTextures};

/// Described texel storage, including mip levels, layers, and compression blocks.
pub(super) fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let format = texture.format();
    let (block_width, block_height) = format.block_dimensions();
    let block_bytes = u64::from(format.block_copy_size(None).unwrap_or_default());
    let samples = u64::from(texture.sample_count());
    (0..texture.mip_level_count())
        .map(|level| {
            let extent = texture.size().mip_level_size(level, texture.dimension());
            u64::from(extent.width.div_ceil(block_width))
                * u64::from(extent.height.div_ceil(block_height))
                * u64::from(extent.depth_or_array_layers)
                * block_bytes
                * samples
        })
        .sum()
}

impl MeshBuffers {
    fn gpu_buffers(&self) -> impl Iterator<Item = &wgpu::Buffer> {
        [
            Some(&self.vertices),
            self.packed_vertices.as_ref(),
            self.index.as_ref().map(|(buffer, _)| buffer),
            self.tangents.as_ref(),
            self.binormals.as_ref(),
            self.skin_weights.as_ref(),
            self.lightmap_uv.get(),
            self.line_vertices.as_ref().map(|lines| &lines.endpoints),
        ]
        .into_iter()
        .flatten()
        .chain(self.morph.iter().flat_map(|morph| {
            [Some(&morph.entries), morph.remap.as_ref()]
                .into_iter()
                .flatten()
        }))
    }
}

impl MeshCache {
    fn cached_gpu_buffers(&self) -> impl Iterator<Item = &wgpu::Buffer> {
        std::iter::once(&self.box_mesh)
            .chain(self.sphere_mesh.as_ref())
            .chain(self.wire_sphere.as_ref())
            .chain(
                self.imported
                    .values()
                    .chain(self.captured.values())
                    .map(|entry| &entry.buffer),
            )
            .map(|mesh| mesh.geometry.as_ref())
            .chain(self.geometry.values().map(|(_, entry)| entry.as_ref()))
            .chain(self.model_blends.cached_meshes())
            .flat_map(MeshBuffers::gpu_buffers)
    }
}

impl SceneRenderer {
    // Deduplicate handles shared by captured and ordinary meshes. Do not
    // request a driver allocator report during ordinary budget maintenance.
    #[expect(clippy::mutable_key_type, reason = "wgpu uses stable handle identity")]
    pub(crate) fn asset_footprint(&self) -> SceneResourceStats {
        let mut result = SceneResourceStats::default();
        if let Some(scene) = &self.scene {
            let buffers: HashSet<_> = scene.meshes.cached_gpu_buffers().collect();
            result.mesh_buffers = buffers.len() as u64;
            result.mesh_bytes = buffers.into_iter().map(wgpu::Buffer::size).sum();
        }
        let images = self.postprocess.effects.images.borrow();
        let textures: HashSet<_> = images.cached_textures().collect();
        result.textures = textures.len() as u64;
        result.texture_bytes = textures.into_iter().map(texture_bytes).sum();
        result.packed_texture_bytes = images.packed_texture_bytes();
        result
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn release_idle_assets(&mut self) {
        self.postprocess.effects.images.borrow_mut().prune();
        let Some(scene) = &mut self.scene else {
            return;
        };
        let meshes = &mut scene.meshes;
        let current = meshes.frame;
        // Bind groups, recorded bundles and submitted command buffers can
        // still reference these objects. Only drop reconstructible cache refs.
        meshes.captured.retain(|_, m| m.frame == current);
        meshes.imported.retain(|_, m| m.frame == current);
        meshes
            .geometry
            .retain(|_, (_, mesh)| std::sync::Arc::strong_count(mesh) > 1);
    }

    pub(crate) fn resource_snapshot(
        &self,
        graphics_backend: &'static str,
        device: &wgpu::Device,
        views: &ViewportTextures,
    ) -> SceneResourceStats {
        let (scene_draw_pipelines, sky_compute_pipelines) =
            self.scene.as_ref().map_or((0, 0), |scene| {
                (
                    scene.pipelines.cached_draw_pipelines() as u64,
                    scene.environment.sky_programs.cached_pipelines() as u64,
                )
            });
        SceneResourceStats {
            frame: self.viewport_collector.frame(),
            graphics_backend,
            viewport_cache_bytes: views
                .cached_texture_bytes()
                .saturating_add(self.reconstruction.history_bytes()),
            scene_draw_pipelines,
            effect_pipelines: self.postprocess.effects.cached_pipelines() as u64,
            sky_compute_pipelines,
            allocator: device
                .generate_allocator_report()
                .map(|report| DeviceAllocatorStats {
                    allocations: report.allocations.len() as u64,
                    allocated_bytes: report.total_allocated_bytes,
                    reserved_bytes: report.total_reserved_bytes,
                }),
            ..self.asset_footprint()
        }
    }
}

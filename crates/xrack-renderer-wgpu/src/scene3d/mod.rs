//! Offscreen forward rendering for the SceneView3D element.
mod bloom;

#[cfg(xrg_live)]
pub(crate) fn builtin_expressions() -> Result<Vec<crate::rdg::Frozen>, String> {
    let mut rows = bloom::bake_expressions()?;
    rows.push(screen_lighting::pair_description()?.bake()?);
    Ok(rows)
}
mod target;
use target::{Destination, DrawTarget};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn precompile(device: &wgpu::Device, group: crate::compilation::GameProgram) {
    use crate::compilation::GameProgram::*;
    match group {
        Mesh => {
            let _ = pipeline::standard_mesh_shader(device);
        }
        SunShadowPcf16 => {
            let _ = pipeline::receiver_shader(
                device,
                render_world::Receiver {
                    taps: 16,
                    global: true,
                    single: true,
                },
            );
        }
        AmbientOcclusion => {
            for entry in ["compute", "mark_depth", "update_occlusion"] {
                let _ = occlusion::Evaluator::new(device, screen_depth::Mode::Flat, entry);
            }
            let _ = occlusion::Evaluator::new(device, screen_depth::Mode::Flat, "soften");
        }
        Display => {
            let _ = postprocess::IdentityResolve::new(device);
        }
        DepthOfField => {
            let _ = depth_of_field::DepthOfField::new(device);
        }
        Grid => {
            let _ = grid::GridPass::new(device);
        }
        InstanceCompaction => {
            let module = crate::rdg::ComputeModule::new(
                device,
                wgpu::ShaderModuleDescriptor {
                    label: Some("XRack instance compaction"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("instance_compact.wgsl").into()),
                },
            );
            for entry in [
                "compact_instances",
                "classify_rows",
                "prefix_rows",
                "gather_rows",
            ] {
                let _ = module.pipeline(device, entry);
            }
        }
        Bloom => bloom::precompile(device),
        Crowd | Particles => world::gpu::precompile(device, group == Particles),
    }
}
mod capture_region;
mod capture_stencil;
mod cascade;
pub(super) mod color_capture;
mod composite_input;
mod custom_effect;
mod deform;
mod depth;
mod depth_of_field;
mod display_graph;
mod draw;
pub(super) mod effect_history;
mod exposure;
pub(super) mod extensions;
mod fxaa;
mod skeleton;
pub mod world;
pub(super) use custom_effect::{has_history as has_effect_history, uses_clock as has_effect_clock};
pub(crate) mod capabilities;
mod environment;
#[cfg(any(
    target_os = "ios",
    target_os = "windows",
    all(test, not(target_arch = "wasm32"))
))]
mod first_draw;
mod fog;
mod grid;
mod instance_compact;
mod instances;
pub use instances::pick::InstancePick;
pub(crate) mod item_textures;
mod lens_flare;
mod lighting;
mod lightmap;
mod linked_transparency;
mod lut;
mod material;
mod material_debug;
mod model_blend;
mod render_world;
pub(crate) use material::material_texture_limit;
mod mesh_pass;
mod motion;
mod multisampling;
mod occlusion;
mod orthographic_indices;
mod particle_affectors;
mod particle_follow;
mod particle_instances;
mod particle_meshes;
mod particle_sort;
mod particle_textures;
mod particle_tracks;
mod particle_trails;
mod particles;
mod physics_debug;
mod pipeline;
mod postprocess;
#[cfg(not(target_family = "wasm"))]
pub(crate) use bloom::BloomDraw;
pub(crate) use postprocess::DisplayDraw;
mod preload;
mod primitive_raster;
mod probe_debug;
mod progressive;
pub(crate) mod ray;
mod reconstruct;
pub(super) mod reflection_capture;
mod resource_statistics;
pub(super) mod retained_view;
mod screen_depth;
mod screen_lighting;
mod screen_sky;
mod shadow;
mod shadow_compact;
mod shadow_debug;
mod shadow_tiles;
mod sky_cube;
mod sky_shader;
pub(crate) mod spatial_capture;
pub mod specialization;
mod supersampling;
mod temporal;
#[cfg(test)]
mod texture_budget_tests;
mod transmission;
mod transparency;
mod upscaler;
mod vertex_program;
pub(crate) mod viewport_assets;
mod viewport_statistics;
#[cfg(all(test, windows))]
mod windows_test;
#[cfg(xrg_live)]
pub(crate) mod xrg_frame;
#[cfg(xrg_bindings)]
mod xrg_view;
#[cfg(xrg_bindings)]
mod xrs_compile;
pub(crate) mod xrs_profile;
pub(crate) use viewport_statistics::RenderSampleTarget;
mod volumetric_fog;
mod wireframe;

use crate::{GpuPaintContext, Node, viewport_gpu_timing::RecordedRenderPass};
use capture_region::CaptureRegion;
use capture_stencil::{StencilBuffers, StencilCopy, StencilPass};
use color_capture::{
    CaptureInput, CaptureLoads, CaptureMask, CapturePlan, CaptureStage, CaptureViews,
    ColorCaptures, MaterialSourceModels, SharedProjectionBuffers, capture_scene, capture_view,
    geometry_scene, material_sources,
};
use composite_input::{CompositeInput, CompositeInputs};
use custom_effect::EffectSurface;
use deform::{Deformation, DeformationBinding, DeformationBuffers, GeometryBindings};
use depth::{DepthPass, DepthPipelines};
use depth_of_field::FocusDepth;
use environment::{
    ColorEnvironments, EnvironmentGpu, EnvironmentInput, LocalReflections, MaterialReflections,
    SkyboxInput,
};
use fog::Fog;
use instances::{ColorPlan, InstanceSelection, InstanceSet};
use item_textures::{
    FrozenItemTextures, ItemTextureVersions, ItemTextureViews, ViewportTextureNames,
};
use lighting::{LightBuffers, LightSet};
use lightmap::{LightmapBindings, LightmapTextures};
use material::{MaterialBindings, Materials};
use material_debug::MaterialDebug;
use motion::{MotionInputs, MotionPass};
use occlusion::{AmbientOcclusion, OcclusionSettings, OcclusionSource};
use particles::{
    ModelParticleBatch, ParticleBatches, ParticleDepth, ParticleDraw, ParticlePipelines,
};
use pipeline::{
    BinormalSource, ColorOutput, ColorPass, CompactProjection, GeometryOutput,
    NAMED_GEOMETRY_ATTACHMENTS, Pipelines, Surface, VolumeMode,
};
use postprocess::{PostProcess, PostSettings, PostStats};
use reflection_capture::{ProbeBudget, ProbeCube, Reflections, capture_node, cube_revisions};
use retained_view::{AaSample, DisplayFrame};
use screen_lighting::{
    IndirectSettings, ReflectionSettings, ScreenLighting, ScreenSettings, ScreenTarget,
};
use shadow::{ShadowRequest, Shadows};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    ops::Range,
    rc::Rc,
    sync::{Arc, Weak},
};
use transmission::{OpaqueDepth, Transmission};
use transparency::Transparency;
use wgpu::util::DeviceExt;
use wireframe::RasterMode;
use xrack_runtime::{
    Color, Value,
    scene_effect::{
        CaptureAttachment, CaptureAugment, CaptureDepthCompare, CaptureModels,
        CapturePipelineState, CaptureRead, CaptureRenderables, CaptureShaderConstants,
        MATERIAL_DATA_ATTACHMENTS, encode_capture_depth_clear, viewport_models,
    },
    scene3d::{
        CaptureMaterial, Mesh3D, MeshCullMode, MeshData, MeshDepthCoverage, MeshDepthDraw,
        MeshLighting, MeshMaterial, MeshTopology, MeshVertex, MeshVertexStreams, ReflectionSource,
        SceneCamera, SceneGeometry, SceneObject, SceneVisibility, viewport_reflections,
    },
};

pub(super) const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub(super) use supersampling::texture_extent;

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const INSTANCE_STRIDE: u64 = 72;
// Limited by the 64 entries in the compact material uniform. Keep images
// and samplers in parallel descriptor arrays so Metal can inherit both.
pub(super) fn texture_slots(limits: &wgpu::Limits) -> u32 {
    // Samplers count against both the combined and sampler-only budgets.
    (limits.max_binding_array_elements_per_shader_stage / 2)
        .min(limits.max_binding_array_sampler_elements_per_shader_stage)
        .min(64)
}

/// Cumulative counters for SceneView3D color passes on this renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneDrawStats {
    pub skeleton_dispatches: u64,
    pub skeleton_palettes: u64,
    pub skeleton_hits: u64,
    pub skeleton_bytes: u64,
    pub interpolated_position_words: u64,
    pub motion_dispatches: u64,
    pub motion_track_reuses: u64,
    pub motion_packet_bytes: u64,
    pub motion_keyframe_bytes: u64,
    pub motion_phase_only: u64,
    pub motion_allocations: u64,
    pub motion_binding_reuses: u64,
    /// Optional scene-query work. These counters never require a GPU readback.
    pub ray_frames: u64,
    /// Ray passes that encoded a hardware query against a live TLAS.
    pub ray_query_frames: u64,
    /// Hybrid passes encoded with wavefront traversal. Compact path
    /// continuations also allocate queue memory but do not use this kernel.
    pub ray_wave_frames: u64,
    pub path_frames: u64,
    pub path_bounces: u32,
    pub path_emitters: u64,
    pub path_denoised_frames: u64,
    pub ray_motion_frames: u64,
    pub dlss_frames: u64,
    /// Successful NVIDIA Ray Reconstruction evaluations (included in dlss_frames).
    pub dlss_rr_frames: u64,
    /// RR frames with a moving directional light and valid motion history.
    pub dlss_rr_highlight_frames: u64,
    pub ray_history_frames: u64,
    pub ray_instances: u64,
    pub ray_triangles: u64,
    pub ray_mesh_builds: u64,
    pub ray_gpu_poses: u64,
    pub ray_blas_refits: u64,
    pub ray_tlas_refits: u64,
    pub ray_tree_upload_bytes: u64,
    pub ray_updated_nodes: u64,
    pub ray_budget_skips: u64,
    /// Updated scene-captured reflection cubemaps.
    pub reflection_cubemap_updates: u64,
    /// Captured cubemap faces before roughness filtering.
    pub reflection_capture_faces: u64,
    /// Base-face texels recorded during scene reflection captures.
    pub reflection_capture_texels: u64,
    /// Side length of the most recently recorded reflection face.
    pub reflection_last_face_size: u32,
    /// Logical texel bytes retained in cubemaps and temporary reflection mip textures.
    pub reflection_cubemap_bytes: u64,
    /// Captures whose size was reduced to fit the device or cubemap cache.
    pub reflection_size_reductions: u64,
    /// Full-screen mip face passes used to prefilter scene cubemaps.
    pub reflection_prefilter_passes: u64,
    /// Texels evaluated by reflection prefiltering, including partial mip faces.
    pub reflection_prefilter_texels: u64,
    /// Viewport passes that draw reflection probe guides.
    pub reflection_debug_draws: u64,
    /// Full-screen draws rasterizing the optional world-space ground grid.
    pub ground_grid_draws: u64,
    /// Viewport passes submitting physical collider line geometry.
    pub physics_debug_draws: u64,
    /// Line segments submitted by the physics debug overlay.
    pub physics_debug_lines: u64,
    /// Vertex buffers created for changed physics debug snapshots.
    pub physics_debug_uploads: u64,
    /// Viewport passes outlining the static scene collision geometry.
    pub collision_debug_draws: u64,
    /// Line segments submitted by the scene collision overlay.
    pub collision_debug_lines: u64,
    /// Vertex buffers created for changed scene collision overlays.
    pub collision_debug_uploads: u64,
    /// Viewport passes submitting shadow guides.
    pub shadow_debug_draws: u64,
    /// Line segments submitted by the shadow guides.
    pub shadow_debug_lines: u64,
    /// Vertex buffer uploads for changed guide snapshots.
    pub shadow_debug_uploads: u64,
    /// Viewports that recorded their 3D render pass or background clear.
    pub viewport_renders: u64,
    /// Viewports rendered directly into the window color target.
    pub viewport_inline_renders: u64,
    /// 3D viewport textures sampled for 2D composition.
    pub viewport_texture_composites: u64,
    /// Complete opaque viewports transferred without recording a canvas quad.
    pub viewport_blits: u64,
    /// Fullscreen transfers encoded as a texture copy.
    pub viewport_copies: u64,
    /// Retained viewport textures returned as complete offscreen frames.
    pub viewport_frame_aliases: u64,
    /// Opaque passes restored from an already validated render bundle.
    pub viewport_bundle_hits: u64,
    /// Opaque draw pages reused even though other pages in the view changed.
    pub opaque_page_hits: u64,
    pub opaque_page_draws: u64,
    pub opaque_page_candidates: u64,
    /// Opaque bundle replays with a shadow atlas and an active AO texture.
    pub shaded_bundle_hits: u64,
    /// Subset of shaded replays using a skin or morph binding.
    pub animated_bundle_hits: u64,
    /// Draws issued by replaying a shaded bundle.
    pub bundled_shaded_draws: u64,
    pub shaded_bundle_candidates: u64,
    /// Sorted transparency passes that replayed a resident command bundle.
    pub viewport_transparent_bundle_hits: u64,
    /// Floating-point views converted to premultiplied sRGB for 2D.
    pub viewport_display_resolves: u64,
    /// Opaque one-to-one viewports that resolved into the final queue attachment.
    pub direct_underlays: u64,
    /// Active lights in the last recorded forward view (including directional).
    pub last_forward_lights: u32,
    /// Viewports composited from a completed offscreen color texture.
    pub viewport_cache_hits: u64,
    /// Color textures allocated for retained viewports.
    pub viewport_cache_allocations: u64,
    /// Dimensions of the most recently painted viewport's composited texture.
    pub last_texture_size: [u32; 2],
    /// Dimensions of the viewport's internal color raster, or zero for a custom pipeline.
    pub last_raster_size: [u32; 2],
    /// Samples per pixel in the most recently recorded viewport raster.
    pub last_sample_count: u32,
    /// Cumulative scene color raster area, counted before MSAA sample expansion.
    pub raster_pixels: u64,
    /// Prepared light buffers uploaded for changed lights or shadow assignments.
    pub light_buffer_uploads: u64,
    /// Light updates that only copied the 16-byte ambient header.
    pub light_header_updates: u64,
    pub cluster_build_dispatches: u64,
    /// Instances rejected by the camera frustum, excluding shadow queries.
    pub culled_instances: u64,
    /// Instances excluded by the viewport or named camera's content mask.
    pub layer_filtered_instances: u64,
    /// Instances rejected by the camera distance range after layer filtering.
    pub distance_filtered_instances: u64,
    /// Color draw calls for mesh parts. Skybox and tone mapping are excluded.
    pub color_draws: u64,
    /// Submitted instance count summed over the color draws.
    pub color_instances: u64,
    /// Submitted vertex references summed over all instances and color draws.
    pub color_vertices: u64,
    /// Bytes uploaded for mesh position, normal, UV, color and tangent buffers.
    pub mesh_vertex_bytes_uploaded: u64,
    /// Bytes uploaded for mesh index buffers.
    pub mesh_index_bytes_uploaded: u64,
    /// Expanded vertex streams created for the portable wireframe path.
    pub mesh_wireframe_uploads: u64,
    /// Bytes uploaded for per-vertex skin weights and morph displacement tables.
    pub mesh_deformation_bytes_uploaded: u64,
    /// Mesh uploads that used compact index buffers.
    pub indexed_mesh_uploads: u64,
    /// Preload steps that transferred mesh buffers or static material images.
    pub preloaded_meshes: u64,
    /// Texture uploads performed by explicit preload requests.
    pub preloaded_textures: u64,
    /// Instanced sprite draws, independent of the number of particles.
    pub particle_draws: u64,
    /// Live sprites submitted to the GPU before hardware clipping.
    pub particle_instances: u64,
    /// Tile and merge dispatches for sorted transparent particle batches.
    pub particle_sort_dispatches: u64,
    /// Opaque depth snapshots sampled by particle intersection fading.
    pub particle_depth_captures: u64,
    /// Decoded sprite sheets uploaded to GPU textures.
    pub particle_texture_uploads: u64,
    /// Model surface sampling tables uploaded for mesh emitters.
    pub particle_mesh_uploads: u64,
    pub model_blend_dispatches: u64,
    pub model_blend_allocations: u64,
    pub model_blend_source_uploads: u64,
    /// Immutable world-space emission tracks transferred to GPU storage.
    pub particle_track_uploads: u64,
    /// Fields uploaded when the visible affector list changes.
    pub particle_affector_uploads: u64,
    /// Submitted intervals in instanced ribbon trails.
    pub particle_trail_segments: u64,
    /// Compute dispatches to sample or trim ribbon paths.
    pub particle_trail_dispatches: u64,
    /// GPU storage allocations for prepared ribbon paths.
    pub particle_trail_allocations: u64,
    /// Instanced geometry draws for model particles, including material passes.
    pub particle_model_draws: u64,
    /// Model particle transforms generated by the GPU.
    pub particle_model_instances: u64,
    /// Opaque or alpha-cutout model particle draws into shadow maps.
    pub particle_shadow_draws: u64,
    /// Scene bounds consumed by new shadow fits, with each authored envelope counted once.
    pub shadow_fit_bounds: u64,
    /// Logical depth texture storage for the last rendered viewport, including retained tiles.
    pub shadow_atlas_bytes: u64,
    /// Updated 16-bit shadow maps converted into the mixed-precision sampling buffer.
    pub shadow_packed_passes: u64,
    /// GPU transforms generated for a capture step, shared by its cubemap faces.
    pub particle_reflection_instances: u64,
    /// Sprite and ribbon batches uploaded for probe capture steps.
    pub particle_reflection_sprite_batches: u64,
    /// Sprite and ribbon batches drawn into the faces of reflection probes.
    pub particle_reflection_sprite_draws: u64,
    /// Particle camera uniforms uploaded after checking the view cache.
    pub particle_view_uploads: u64,
    /// Lighting sets uploaded for sprite and ribbon draws.
    pub particle_lighting_uploads: u64,
    /// Objects for which a replacement mesh was selected, before camera culling.
    pub lod_objects: u64,
    /// Color-only instance buffer uploads needed to keep fragmented draws batched.
    pub color_compaction_uploads: u64,
    /// Native viewport frustum queries whose count stays on the GPU.
    pub gpu_frustum_dispatches: u64,
    /// Visibility dispatches reusing immutable shader bindings.
    pub gpu_visibility_binding_hits: u64,
    pub visibility_camera_allocations: u64,
    pub visibility_camera_updates: u64,
    /// Resident run tables allocated for mixed direct and indirect views.
    pub visibility_run_allocations: u64,
    /// Ordered partial writes to an existing run table.
    pub visibility_run_updates: u64,
    pub resident_batch_hits: u64,
    /// Neutral opaque views rendered directly into the sRGB target.
    pub tile_resolves: u64,
    /// Reduced views reconstructed directly into the display target.
    pub reconstructed_frames: u64,
    /// Reconstructed frames with usable jittered history.
    pub history_frames: u64,
    /// Contiguous mesh/material runs processed in the native GPU query.
    pub gpu_frustum_batches: u64,
    /// Number of GPU-classified indirect geometry bins, including empty bins.
    pub gpu_lod_batches: u64,
    pub resident_lod_plan_hits: u64,
    /// Candidate rows before GPU frustum tests. No visibility readback.
    pub gpu_frustum_candidates: u64,
    /// Candidate instance/part pairs classified by GPU material compaction.
    pub gpu_material_candidates: u64,
    pub gpu_material_commands: u64,
    pub material_palette_binds: u64,
    pub texture_palette_binds: u64,
    pub texture_palette_uploads: u64,
    pub material_palette_uploads: u64,
    pub multi_draw_calls: u64,
    pub multi_draw_commands: u64,
    pub resident_pose_reuses: u64,
    /// Draws that validated the compact layout instead of scanning world rows.
    pub resident_table_views: u64,
    /// Coalesced local-matrix transfers and rows, counted once per source.
    pub resident_patch_ranges: u64,
    pub resident_growths: u64,
    pub resident_migrated_bytes: u64,
    pub resident_shadow_fits: u64,
    /// Camera-only culling recorded after independent shadow depth.
    pub deferred_visibility_views: u64,
    pub resident_patch_rows: u64,
    pub resident_table_rows: u64,
    pub resident_table_runs: u64,
    /// Number of resident views with non-empty authored selection.
    pub resident_selected_views: u64,
    /// Number of reserved GPU rows skipped by the active table windows.
    pub resident_inactive_rows: u64,
    /// Views sharing an identical already-composed GPU pose.
    pub resident_shared_views: u64,
    /// Successful cold admissions and capacity evictions of draw layouts.
    pub resident_table_seeds: u64,
    pub resident_table_evictions: u64,
    /// Gauges, not cumulative counters. Excludes shared mesh resources and
    /// temporary visibility outputs.
    pub resident_table_slots: u64,
    pub resident_table_cpu_bytes: u64,
    pub resident_table_gpu_bytes: u64,
    pub gpu_occlusion_views: u64,
    pub gpu_occluders: u64,
    /// Short opaque runs classified, compacted and counted in one compute pass.
    pub gpu_fused_frustum_dispatches: u64,
    /// Native indirect part draws. Their unknown row counts are excluded from color_instances.
    pub gpu_indirect_draws: u64,
    /// Opaque native batches submitted through the shared triangle pipeline.
    pub gpu_triangle_batches: u64,
    pub gpu_triangle_tests: u64,
    pub gpu_triangle_reuses: u64,
    pub gpu_triangle_depth_tests: u64,
    /// Logical position/remap upload bytes avoided at visibility-cache creation.
    pub gpu_triangle_source_bytes_saved: u64,
    /// Complete GPU timing probes, excluding warm-up frames.
    pub triangle_profile_samples: u64,
    pub triangle_profile_decisions: u64,
    /// Last calibrated GPU medians for hardware, standard and dense selection.
    /// A zero cell means that candidate was identical to another path.
    pub triangle_profile_ns: [u64; 3],
    /// Most recent tested threshold. u32::MAX selects the direct path.
    pub triangle_profile_min_blocks: u32,
    /// Counts short and long groups emitted by the experimental mixed scene compiler.
    pub xrg_run_lengths: [u64; 2],
    /// Incremental descriptor or indirect argument reuse.
    pub xrg_reused_tables: u64,
    /// Draw layouts reused without scanning materials or rebuilding descriptors.
    pub xrg_layout_hits: u64,
    /// Full visibility outputs replayed on a redraw without culling again.
    pub xrg_visibility_hits: u64,
    /// Uploaded table bytes, excluding camera and instance updates.
    pub xrg_table_bytes: u64,
    /// Redundant bind group changes skipped within compatible color commands.
    pub xrg_material_reuses: u64,
    /// Stable GPU gathers of large fragmented instance batches.
    pub gpu_instance_compactions: u64,
    /// Visible rows written by compute passes without host readback.
    pub gpu_compacted_instances: u64,
    /// Host visibility masks and offsets sent to the GPU.
    pub gpu_compaction_mask_bytes: u64,
    /// Host bytes sent to direct or compacted vertex instance buffers.
    pub instance_upload_bytes: u64,
    /// Compute submissions that reapplied parent matrices to resident local poses.
    pub gpu_parent_dispatches: u64,
    /// Published object rows validated by the incremental upload path.
    pub sparse_instance_rows: u64,
    pub sparse_instance_frames: u64,
    pub sparse_bvh_nodes: u64,
    pub sparse_frustum_rows: u64,
    pub sparse_frustum_queries: u64,
    pub sparse_indirect_reuses: u64,
    pub sparse_indirect_writes: u64,
    pub gpu_parent_instances: u64,
    /// Dynamic group descriptors and immutable local matrices, respectively.
    pub gpu_parent_bytes: u64,
    pub gpu_local_transform_bytes: u64,
    /// Existing instance buffers updated with a bounded subset of rows.
    pub partial_instance_uploads: u64,
    /// New vertex instance buffers initialized with all their rows.
    pub instance_buffer_allocations: u64,
    /// Writes directly into CPU-visible geometry or camera buffers.
    pub shared_scene_writes: u64,
    /// Uploaded static irradiance atlas textures.
    pub lightmap_uploads: u64,
    /// Opaque draw calls using a baked irradiance atlas.
    pub lightmapped_draws: u64,
    /// Viewports resolved from a four-sample color attachment.
    pub multisample_resolves: u64,
    /// Area resolves from a larger scene raster to the nominal viewport.
    pub supersample_resolves: u64,
    /// Source pixels consumed by the supersample resolves.
    pub supersample_pixels: u64,
    /// Subpixel frames accumulated for stationary viewports.
    pub progressive_aa_samples: u64,
    /// Subpixel samples rendered using two-frame temporal filtering.
    pub temporal_aa_samples: u64,
    /// Temporal samples blended with the previous raw frame.
    pub temporal_aa_blends: u64,
    /// Geometry submissions that produce visible-surface motion vectors.
    pub motion_vector_draws: u64,
    /// Reconstructed frames using the ID and log-depth history test.
    pub motion_reconstruction_frames: u64,
    /// Valid frame-level GPU feedback consumed by automatic resolution.
    pub scale_samples: u64,
    pub scale_feedback_ns: u64,
    pub scale_presentations: u64,
    pub scale_switches: u64,
    /// Frames that ran the motion reprojection resolve with scene history.
    pub temporal_reprojections: u64,
    /// Viewports that evaluated screen-space reflections.
    pub screen_reflection_resolves: u64,
    /// Pixels submitted to the reduced-resolution reflection ray search.
    pub screen_reflection_pixels: u64,
    /// Viewports that evaluated screen-space indirect lighting.
    pub screen_indirect_resolves: u64,
    /// Pixels submitted to diffuse hemisphere tracing.
    pub screen_indirect_pixels: u64,
    /// Additional screen-space bounce passes and their reduced-resolution pixels.
    pub screen_indirect_bounce_passes: u64,
    pub screen_indirect_bounce_pixels: u64,
    /// Lower-resolution levels uploaded for material textures.
    pub material_mip_levels_uploaded: u64,
    /// Authored material texture bytes uploaded in the device's block format.
    pub material_block_bytes_uploaded: u64,
    /// Native anisotropic sampler variants created for material maps.
    pub material_anisotropic_samplers: u64,
    /// GPU variants compiled for authored material shaders.
    pub custom_material_pipeline_builds: u64,
    /// File image GPU allocations shared by materials and postprocessing.
    pub scene_image_uploads: u64,
    /// Procedural environment cubes generated on the GPU, including their roughness mips.
    pub procedural_sky_generations: u64,
    pub procedural_sky_filter_slices: u64,
    pub screen_sky_dispatches: u64,
    pub screen_sky_texels: u64,
    pub sky_shader_pipeline_builds: u64,
    pub sky_uniform_uploads: u64,
    /// File probe cubemaps prefiltered after attenuation of their lower hemisphere.
    pub environment_horizon_prefilters: u64,
    /// Viewports that retained opaque color for transmission.
    pub transmission_captures: u64,
    /// Downsampling passes used by frosted transmission.
    pub transmission_mip_passes: u64,
    /// Opaque depth captures for visible volume refraction.
    pub volume_depth_captures: u64,
    /// Nearest opaque-depth resolves shared by screen reflections and refraction.
    pub opaque_depth_captures: u64,
    /// Weighted transparency composites recorded for viewports with visible blended geometry.
    pub transparency_composites: u64,
    /// Viewports that gathered and resolved per-pixel fragment lists.
    pub linked_transparency_composites: u64,
    /// Bytes reserved for the most recent linked transparency target.
    pub linked_transparency_bytes: u64,
    /// Working set allocations for the per-pixel fragment lists.
    pub linked_transparency_allocations: u64,
    /// Depth-only mesh draws recorded for ambient occlusion.
    pub occlusion_depth_draws: u64,
    /// Depth-only mesh draws requested by materials or the viewport prepass.
    pub material_depth_prepass_draws: u64,
    pub scene_depth_pyramids: u64,
    pub instance_hiz_views: u64,
    pub shared_depth_draws: u64,
    /// Adjacent equivalent material ranges consumed by a preceding draw.
    pub gpu_material_ranges_saved: u64,
    pub shared_shadow_ranges: u64,
    /// Half-resolution ambient occlusion evaluation passes.
    pub occlusion_evaluations: u64,
    /// Completed GPU comparisons and latest [incremental, full] AO medians in ns.
    pub occlusion_profile_decisions: u64,
    pub occlusion_profile_ns: [u64; 2],
    /// Pixels of the occlusion maps evaluated this far.
    pub occlusion_pixels: u64,
    /// AO spiral sample slots scheduled at the chosen sampling rate.
    pub occlusion_sample_slots: u64,
    /// Additional half-resolution depth-aware AO filtering passes.
    pub occlusion_softening_passes: u64,
    /// Scene-linear HDR viewports resolved into the 2D compositor.
    pub hdr_resolves: u64,
    /// Viewports with color adjustments in the final display conversion.
    pub color_adjustment_resolves: u64,
    /// Full-screen resolves shared by tone mapping, grading and final display effects.
    pub display_resolves: u64,
    pub fused_display_resolves: u64,
    /// Format and attachment variants compiled for the display resolve.
    pub display_pipeline_builds: u64,
    /// Display resolves that reused the scene and upstream postprocessing inputs.
    pub display_input_cache_hits: u64,
    /// Screen-space FXAA work. The temporary color input is only used after color conversion.
    pub fxaa_passes: u64,
    pub fxaa_pixels: u64,
    pub fxaa_input_allocations: u64,
    /// Full-screen passes using an authored scene effect.
    pub custom_effect_passes: u64,
    /// Draws of named scene color feeds into offscreen textures.
    pub scene_capture_passes: u64,
    pub scene_capture_msaa_passes: u64,
    pub last_capture_sample_count: u32,
    /// Nearest-depth resolves for multisampled named captures.
    pub scene_capture_depth_resolves: u64,
    /// Actual sample count of the most recently rendered named depth attachment.
    pub last_capture_depth_sample_count: u32,
    pub scene_capture_subpasses: u64,
    /// Named captures that wrote lit color and geometry in one render pass.
    pub scene_capture_mrt_passes: u64,
    /// Derived mip levels written after named color capture renders.
    pub scene_capture_mip_passes: u64,
    /// Named color and depth imported by a fullscreen draw in the opaque pass.
    pub scene_capture_composite_draws: u64,
    /// Fullscreen WGSL passes executed for named captures.
    pub scene_capture_effect_passes: u64,
    /// Resolves needed when a terminal effect used a different size or format.
    pub scene_capture_effect_resolves: u64,
    /// Format conversions for consumers that need a filterable or displayable attachment.
    pub scene_capture_sample_resolves: u64,
    /// Stencil aspects copied between named captures.
    pub scene_capture_stencil_copies: u64,
    /// Sampled stencil transfers where a raster pass replaces the samples.
    pub scene_capture_stencil_gpu_copies: u64,
    /// Named capture passes that tested the producer's stencil attachment in place.
    pub scene_capture_stencil_reuses: u64,
    /// Capture passes that discarded a transient hardware depth attachment.
    pub scene_capture_depth_discards: u64,
    /// Capture passes that discarded a writable hardware stencil attachment.
    pub scene_capture_stencil_discards: u64,
    /// The actual hardware format of the most recent drawn capture depth target.
    pub last_capture_depth_format: Option<wgpu::TextureFormat>,
    /// Geometry draws for retained depth and normal-roughness attachments.
    pub scene_capture_geometry_draws: u64,
    /// Named feeds served by a completed or shared capture.
    pub scene_capture_reuses: u64,
    /// Bytes allocated for named scene color textures.
    pub scene_capture_bytes_allocated: u64,
    /// Mesh binding variants created for capture-backed shader textures.
    pub scene_capture_material_bindings: u64,
    /// Immutable camera projection tables uploaded for named depth inputs.
    pub scene_capture_projection_uploads: u64,
    /// Capture reads omitted to break a render feedback loop.
    pub scene_capture_feedback_edges: u64,
    /// Opaque scene captures built for post-effect surface sampling.
    pub custom_effect_surface_passes: u64,
    /// Geometry draws submitted to the post-effect surface capture.
    pub custom_effect_surface_draws: u64,
    /// Scene-effect pipeline variants prepared for a shader and depth mode.
    pub custom_effect_pipelines: u64,
    /// Pixels shaded by authored passes at their chosen render scales.
    pub custom_effect_pixels: u64,
    /// Scratch textures allocated by authored passes.
    pub custom_effect_target_allocations: u64,
    /// Viewport-local history textures allocated by authored effect passes.
    pub custom_effect_history_allocations: u64,
    /// Cumulative payload bytes of effect output and history textures.
    pub custom_effect_bytes_allocated: u64,
    /// Viewports with a LUT applied in the final display conversion.
    pub lut_resolves: u64,
    /// Number of decoded LUTs uploaded to the GPU.
    pub lut_uploads: u64,
    /// Bloom extraction, reduction and expansion passes.
    pub bloom_passes: u64,
    /// Reductions omitted by fused workgroup kernels on the Bloom prefix.
    pub bloom_tile_savings: u64,
    /// Total pixels filtered below full resolution by the bloom pyramid.
    pub bloom_pixels: u64,
    /// Bloom texture allocations, including new viewport sizes and levels.
    pub bloom_target_allocations: u64,
    /// Quarter-resolution lens flare passes and their pixel work.
    pub lens_flare_passes: u64,
    pub lens_flare_pixels: u64,
    /// Highlight passes exclusive to the flare and viewports that shared bloom's highlights.
    pub lens_flare_highlight_passes: u64,
    /// Reductions omitted by fused workgroup kernels exclusive to lens flare.
    pub lens_flare_tile_savings: u64,
    pub lens_flare_shared_highlights: u64,
    pub lens_flare_image_uploads: u64,
    pub lens_flare_target_allocations: u64,
    /// Depth of field reduction, filtering and composition passes.
    pub depth_of_field_passes: u64,
    /// Pixels filtered by the half-resolution depth of field passes.
    pub depth_of_field_pixels: u64,
    /// Viewport resolves that prepared premultiplied display color for 2D.
    pub alpha_composite_resolves: u64,
    /// Captured 2D material sources repainted into GPU textures.
    pub item_texture_captures: u64,
    /// Base-level texels repainted for 2D lighting inputs, excluding cache hits.
    pub lit_layer_texels: u64,
    /// GPU textures allocated for visible 2D material sources.
    pub item_texture_allocations: u64,
    /// Material sources reused without a 2D repaint.
    pub item_texture_reuses: u64,
    /// Stored GPU mip chains for 2D material sources.
    pub item_texture_mip_allocations: u64,
    /// GPU passes that decode or downsample a source's mip chain.
    pub item_texture_mip_passes: u64,
}

impl SceneDrawStats {
    /// Bloom stages before combining workgroup reductions.
    pub fn bloom_stages(&self) -> u64 {
        self.bloom_passes.saturating_add(self.bloom_tile_savings)
    }

    /// Flare-only highlight stages before combining workgroup reductions.
    pub fn flare_highlight_stages(&self) -> u64 {
        self.lens_flare_highlight_passes
            .saturating_add(self.lens_flare_tile_savings)
    }

    fn submit(&mut self, range: &Range<u32>, vertices: &Range<u32>) {
        let instances = u64::from(range.end - range.start);
        let vertices = u64::from(vertices.end - vertices.start);
        self.color_draws = self.color_draws.saturating_add(1);
        self.color_instances = self.color_instances.saturating_add(instances);
        self.color_vertices = self
            .color_vertices
            .saturating_add(instances.saturating_mul(vertices));
    }
}

#[derive(Default)]
pub(super) struct SceneRenderer {
    pub(crate) bundle_builds: Option<crate::viewport_gpu_timing::BundleBuilds>,
    reference_batches: bool,
    cpu_palettes: bool,
    instance_budget: Option<u64>,
    gpu_shadow_fitting: bool,
    pub(super) reconstruction: reconstruct::Reconstruction,
    #[cfg(xrg_live)]
    pub(crate) frame_controller: Option<Box<xrg_frame::Controller>>,
    pub(crate) triangle_path: world::TrianglePath,
    pub(crate) triangle_calibration: Option<render_world::calibration::Calibration>,
    pub(crate) world_textures: world::budget::Pool,
    #[cfg(any(
        target_os = "ios",
        target_os = "windows",
        all(test, not(target_arch = "wasm32"))
    ))]
    pub(crate) first_draw: Option<first_draw::Batch>,
    pub(crate) transient_textures: crate::transient_textures::TransientTextures,
    reflections: Reflections,
    probe_debug: probe_debug::ProbeDebug,
    grid: Option<grid::GridPass>,
    debug_lines: physics_debug::DebugLineRenderer,
    shadow_cameras: shadow_debug::FrozenCameras,
    color_captures: ColorCaptures,
    animated_effects: bool,
    pub(super) extension_redraws: extensions::ExtensionRedraws,
    capture_effect_input: Option<Attachment>,
    spatial_capture: spatial_capture::PanelDraws,
    composite_inputs: CompositeInputs,
    stencil_buffers: StencilBuffers,
    item_textures: Arc<ItemTextureViews>,
    viewport_texture_names: ViewportTextureNames,
    preloads: preload::Preloads,
    // Keep the pipeline tables out of the initial renderer construction
    // stack. A window without a 3D view never needs this allocation.
    scene: Option<Box<SceneGpu>>,
    #[cfg(target_os = "macos")]
    pub(super) initial_indices_prepared: bool,
    native_anisotropy: bool,
    compute_instances: bool,
    indirect_instances: bool,
    storage_geometry: bool,
    linked_transparency_supported: bool,
    per_sample_shading: bool,
    sample_support: multisampling::SampleSupport,
    depth: [Option<Attachment>; 2],
    inline_depth: [Option<Attachment>; 2],
    sampled_depth: [Option<Attachment>; 2],
    capture_stage_depth: Option<Attachment>,
    capture_msaa_color: Option<Attachment>,
    capture_msaa_geometry: [Option<Attachment>; CaptureAttachment::ALL.len()],
    capture_geometry_resolve: multisampling::GeometryResolve,
    capture_color_reload: multisampling::ColorReload,
    multisampled_color: [Option<Attachment>; 2],
    continued_color: [Option<Attachment>; 2],
    transmission: Transmission,
    opaque_depth: OpaqueDepth,
    transparency: Transparency,
    particles: ParticlePipelines,
    postprocess: PostProcess,
    motion: MotionPass,
    screen_lighting: ScreenLighting,
    ray: Option<Box<ray::View>>,
    pub stats: SceneDrawStats,
    pub(crate) viewport_collector: viewport_statistics::ViewportCollector,
}

#[derive(Clone, Copy)]
struct InlineViewport<'a> {
    origin: [u32; 2],
    geometry: &'a Arc<SceneGeometry>,
}

#[derive(Clone, Copy)]
struct ReflectionParticles<'a> {
    draw: &'a ParticleDraw<'a>,
    batches: &'a ParticleBatches,
    view: Option<&'a wgpu::Buffer>,
}

#[derive(Clone, Copy)]
struct SharedCaptureStage<'a> {
    depth: &'a wgpu::TextureView,
    load: bool,
}

#[derive(Clone, Copy)]
struct CaptureMultisample<'a> {
    color: &'a wgpu::TextureView,
    samples: multisampling::SampleCount,
    reload: &'a std::cell::Cell<bool>,
    keep_samples: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureDepthPass {
    Opaque,
    SoftParticles,
    Panels,
    BlendingAfterPanels,
    Transmission,
    Transparency,
}

fn capture_store(discard: bool) -> wgpu::StoreOp {
    if discard {
        wgpu::StoreOp::Discard
    } else {
        wgpu::StoreOp::Store
    }
}

fn record_capture_depth_discard(stats: &mut SceneDrawStats, stencil: Option<&StencilPass>) {
    stats.scene_capture_depth_discards += 1;
    stats.scene_capture_stencil_discards += u64::from(stencil.is_some_and(|pass| !pass.read_only));
}

#[derive(Clone, Copy)]
struct CaptureExtension<'a> {
    extensions: &'a extensions::ViewExtensions,
    owner: effect_history::Owner<'a>,
    revision: i64,
    redraw: &'a std::cell::Cell<bool>,
}

#[derive(Clone, Copy)]
struct NamedGeometry<'a> {
    views: [Option<&'a wgpu::TextureView>; NAMED_GEOMETRY_ATTACHMENTS.len()],
    data: [Option<&'a wgpu::TextureView>; MATERIAL_DATA_ATTACHMENTS.len()],
    mask: CaptureMask,
    combined: bool,
    sampled: bool,
}

impl NamedGeometry<'_> {
    fn output(self) -> GeometryOutput {
        let data = self
            .data
            .map(|view| view.map(|view| view.texture().format()));
        if self.combined {
            GeometryOutput::Combined(self.mask, data)
        } else if self.sampled {
            GeometryOutput::Sampled(self.mask, data)
        } else if data.iter().any(Option::is_some) {
            GeometryOutput::Data(data)
        } else {
            GeometryOutput::Named(self.mask)
        }
    }

    fn begin<'a>(
        self,
        encoder: &'a mut wgpu::CommandEncoder,
        depth: Option<&wgpu::TextureView>,
        (depth_clear, shared, history, sample_depth, discard): (
            f32,
            Option<SharedCaptureStage<'_>>,
            CaptureLoads,
            bool,
            bool,
        ),
        stencil: Option<&StencilPass>,
        color: Option<(
            &wgpu::TextureView,
            wgpu::Color,
            Option<CaptureMultisample<'_>>,
        )>,
    ) -> RecordedRenderPass<'a> {
        let continuing = shared.is_some_and(|stage| stage.load);
        let load_color = continuing || history.color;
        let load_depth = continuing || history.depth_stencil;
        let load_geometry = load_color || self.sampled && history.depth_stencil;
        fn color_attachment(
            view: &wgpu::TextureView,
            color: wgpu::Color,
            load: bool,
        ) -> wgpu::RenderPassColorAttachment<'_> {
            wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if load {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(color)
                    },
                    store: wgpu::StoreOp::Store,
                },
            }
        }
        let [normal, base, emissive, captured_depth] = std::array::from_fn(|index| {
            let is_depth = NAMED_GEOMETRY_ATTACHMENTS[index] == CaptureAttachment::Depth;
            let color = if is_depth {
                wgpu::Color {
                    r: encode_capture_depth_clear(depth_clear),
                    ..wgpu::Color::TRANSPARENT
                }
            } else {
                wgpu::Color::TRANSPARENT
            };
            self.views[index].map(|view| {
                color_attachment(
                    view,
                    color,
                    if is_depth { load_depth } else { load_geometry },
                )
            })
        });
        let [data0, data1, data2] = self.data.map(|view| {
            view.map(|view| color_attachment(view, wgpu::Color::TRANSPARENT, load_geometry))
        });
        let targets = [
            normal,
            base,
            emissive,
            captured_depth,
            color.map(|(view, value, msaa)| {
                let mut attachment = color_attachment(
                    msaa.map_or(view, |capture| capture.color),
                    value,
                    load_color,
                );
                attachment.resolve_target = msaa.map(|_| view);
                attachment
            }),
            data0,
            data1,
            data2,
        ];
        crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some(if self.combined {
                    "XRack named scene color and geometry"
                } else {
                    "XRack named scene geometry"
                }),
                color_attachments: {
                    let data_start = NAMED_GEOMETRY_ATTACHMENTS.len() + 1;
                    let data_len = self
                        .data
                        .iter()
                        .rposition(Option::is_some)
                        .map_or(0, |index| index + 1);
                    if self.combined || self.sampled && data_len != 0 {
                        &targets[..data_start + data_len]
                    } else if data_len != 0 {
                        &targets[data_start..data_start + data_len]
                    } else {
                        &targets[..NAMED_GEOMETRY_ATTACHMENTS.len()]
                    }
                },
                depth_stencil_attachment: depth.map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: if load_depth {
                                wgpu::LoadOp::Load
                            } else {
                                wgpu::LoadOp::Clear(depth_clear)
                            },
                            store: capture_store(discard || shared.is_none() && !sample_depth),
                        }),
                        stencil_ops: stencil.and_then(|pass| {
                            pass.operations_with_store(!continuing, capture_store(discard))
                        }),
                    }
                }),
                ..Default::default()
            },
        )
    }
}

#[derive(Default)]
pub(super) struct PreparedCaptures {
    plan: Option<CapturePlan>,
    ready: CaptureViews,
    animated_effects: bool,
    early_extensions: Vec<(Arc<str>, Arc<[String]>)>,
}

impl PreparedCaptures {
    fn record_extensions(&mut self, stages: &[CaptureStage]) {
        self.early_extensions.extend(
            stages
                .iter()
                .filter(|stage| stage.feeds_viewport && !stage.extensions.is_empty())
                .filter_map(|stage| {
                    Some((
                        stage.outputs.first()?.name.clone(),
                        stage.extensions.clone(),
                    ))
                }),
        );
    }

    pub(super) fn extension_inputs(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.early_extensions
            .iter()
            .map(|(capture, names)| (capture.as_ref(), names.as_ref()))
            .chain(self.plan.iter().flat_map(|plan| {
                plan.stages
                    .iter()
                    .filter(|stage| stage.feeds_viewport && !stage.extensions.is_empty())
                    .filter_map(|stage| {
                        Some((
                            stage.outputs.first()?.name.as_ref(),
                            stage.extensions.as_ref(),
                        ))
                    })
            }))
    }
}

#[derive(Default)]
pub(super) struct ReflectionFrame {
    pub cubes: Vec<ProbeCube>,
    pub needs_redraw: bool,
    pub captures: PreparedCaptures,
}

struct CaptureContext<'a> {
    synchronize_clock: bool,
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    encoder: &'a mut wgpu::CommandEncoder,
    owner: effect_history::Owner<'a>,
    paint: crate::PaintContext<'a>,
    panels: &'a [spatial_capture::Panel],
}

pub(super) fn has_capture_feedback(node: &Node) -> bool {
    matches!(node.properties.get("scene-captures"), Some(Value::SceneCaptures(captures))
        if captures.values().filter_map(|capture| capture.effects.as_ref())
            .any(|effects| !effects.history_writers().is_empty() || effects.uses_effect_clock()))
}

pub(super) fn contains_animated_effects(node: &Node) -> bool {
    node.contains_scene_feature(xrack_runtime::SceneFeature::SceneViewport)
        && (node.boolean("scene-effect-animate", false)
            && (has_effect_history(node) || has_effect_clock(node) || has_capture_feedback(node))
            || node.int("path-accumulation-frames").is_some_and(|n| n > 1)
            || node.children.iter().any(contains_animated_effects))
}

pub(super) fn has_scene_reflections(node: &Node) -> bool {
    matches!(node.properties.get("reflection-probes"), Some(Value::SceneReflections(probes))
        if probes.iter().any(|probe| matches!(probe.source, ReflectionSource::Scene(_))))
        || matches!(node.properties.get("model"), Some(Value::SceneObjects(model))
            if model.has_spatial_live_reflections())
}

#[derive(Clone)]
struct GpuPart {
    material_slot: usize,
    joined: bool,
    direct_end: Option<u32>,
    vertices: Range<u32>,
    material: MaterialBindings,
    surface: Surface,
    visible: bool,
    flat_lighting: bool,
    depth_coverage: Option<MeshDepthCoverage>,
}

// Merge only adjacent, state-identical opaque ranges in the same mesh.
// Slot identities include the per-part volume transform. Keep the original
// part array so hit testing, explicit depth and transparency retain indices.
fn mark_material_batches(parts: &mut [GpuPart]) {
    for i in 1..parts.len() {
        let a = &parts[i - 1];
        let b = &parts[i];
        parts[i].joined = a.material_slot == b.material_slot
            && a.visible
            && b.visible
            && a.surface == b.surface
            && a.depth_coverage == b.depth_coverage
            && a.flat_lighting == b.flat_lighting
            && !a.surface.blend
            && !a.surface.transmission
            && a.surface.topology == MeshTopology::Triangles
            && a.material.program(false).is_none()
            && a.material.vertex.is_none()
            && a.vertices.end == b.vertices.start
            && !a.vertices.is_empty()
            && !b.vertices.is_empty()
            && a.vertices.len().is_multiple_of(3)
            && b.vertices.len().is_multiple_of(3);
    }
    // Bake the immutable direct draw into the first part of each run.
    // No forward scan is needed when many actors share a material.
    let mut end = None;
    for part in parts.iter_mut().rev() {
        if part.joined {
            end.get_or_insert(part.vertices.end);
        } else {
            part.direct_end = end.take();
        }
    }
}

// A direct draw can reuse the same certified material runs as indirect
// commands. Keep original part indices for picking, depth and filtered lists.
fn direct_material_run(parts: &[GpuPart], index: usize) -> Option<Range<u32>> {
    let part = &parts[index];
    if part.joined {
        return None;
    }
    Some(part.vertices.start..part.direct_end.unwrap_or(part.vertices.end))
}

struct GpuReplayMaterial {
    binding: MaterialBindings,
    surface: Surface,
    depth_coverage: Option<MeshDepthCoverage>,
}

struct CachedReplayMaterial {
    source: Weak<CaptureMaterial>,
    versions: Vec<(u64, u64)>,
    gpu: Arc<GpuReplayMaterial>,
}

fn flat_triangle_attributes(vertices: &[MeshVertex]) -> bool {
    !vertices.is_empty()
        && vertices.len().is_multiple_of(3)
        && vertices.chunks_exact(3).all(|triangle| {
            let first = &triangle[0];
            first.normal != [0.0; 3]
                && triangle[1..]
                    .iter()
                    .all(|vertex| vertex.normal == first.normal && vertex.color == first.color)
        })
}

fn material_surface(material: &MeshMaterial, binding: &MaterialBindings) -> Surface {
    let pbr = material.pbr.as_ref();
    let transmission = material.transmission_blur().is_some();
    Surface {
        unlit_primitive: false,
        wide_points: false,
        wide_lines: false,
        replace_instance_rgb: false,
        topology: MeshTopology::Triangles,
        blend: material.is_blended(),
        alpha_mask: material.alpha_mode.cutoff().is_some(),
        texture_maps: binding.texture_maps,
        imported_material: binding.imported_material,
        pbr_material: binding.pbr_material,
        blend_mode: material.blend_mode,
        depth_draw: material.depth_draw_mode,
        channel_remapping: material.channels.has_remapping(),
        reflection_map: binding.reflection_map.is_some(),
        height_mapped: binding.height_mapped,
        tinted_dielectric: binding.tinted_dielectric,
        iridescent: binding.iridescent,
        sheen: binding.sheen,
        scattering: binding.scattering,
        diffuse_transmission: binding.diffuse_transmission,
        separate_surface_maps: pbr.is_some_and(|pbr| pbr.separate_surface_maps.is_some()),
        vertex_colors: material.vertex_colors,
        all_white_colors: false,
        packed_vertices: false,
        vertex_masks: pbr.is_some() && material.vertex_masks.uses_vertex_masks(),
        custom_base_fresnel: pbr.is_some_and(|pbr| pbr.fresnel.is_custom()),
        custom_coat_fresnel: binding.coated
            && pbr
                .and_then(|pbr| pbr.clearcoat.as_ref())
                .is_some_and(|coat| coat.fresnel.is_custom()),
        transmission,
        volume: pbr.filter(|_| transmission).map_or(VolumeMode::Off, |pbr| {
            if pbr.volume().is_none() {
                VolumeMode::Off
            } else if pbr.refraction_channels().dispersive() {
                VolumeMode::Dispersion
            } else {
                VolumeMode::Volume
            }
        }),
        cull: material.cull_mode,
        vertex_tangents: false,
        binormals: BinormalSource::Derived,
        anisotropy: pbr
            .and_then(|pbr| pbr.anisotropy.as_deref())
            .is_some_and(|term| term.strength > 0.0),
        clearcoat: binding.coated,
    }
}

struct MeshBuffer {
    geometry: Arc<MeshBuffers>,
    parts: Vec<GpuPart>,
    orthographic_indices: orthographic_indices::Cache,
    palette: std::sync::OnceLock<Option<mesh_pass::Palette>>,
}

impl std::ops::Deref for MeshBuffer {
    type Target = MeshBuffers;

    fn deref(&self) -> &Self::Target {
        &self.geometry
    }
}

struct MeshBuffers {
    label: &'static str,
    vertices: wgpu::Buffer,
    all_white_colors: bool,
    packed_vertices: Option<wgpu::Buffer>,
    index: Option<(wgpu::Buffer, wgpu::IndexFormat)>,
    tangents: Option<wgpu::Buffer>,
    binormals: Option<wgpu::Buffer>,
    skin_weights: Option<wgpu::Buffer>,
    morph: Option<MorphBuffer>,
    lightmap_uv: std::sync::OnceLock<wgpu::Buffer>,
    point_rows: Option<Vec<u32>>,
    point_ranges: Vec<(usize, Range<u32>)>,
    line_ranges: Vec<(usize, Range<u32>)>,
    line_vertices: Option<primitive_raster::LineVertices>,
}

struct MorphBuffer {
    entries: wgpu::Buffer,
    table_layout: [u32; 3],
    remap: Option<wgpu::Buffer>,
    binormals: bool,
}

#[derive(Default)]
struct MeshTransfers {
    vertex_bytes: u64,
    index_bytes: u64,
    deformation_bytes: u64,
    indexed: u64,
    wireframe_meshes: u64,
}

impl MeshTransfers {
    fn upload(&mut self, mesh: &MeshBuffers) {
        self.vertex_bytes += mesh.vertices.size();
        self.vertex_bytes += mesh.packed_vertices.as_ref().map_or(0, wgpu::Buffer::size);
        if let Some(lines) = &mesh.line_vertices {
            self.vertex_bytes += lines.endpoints.size();
        }
        if let Some(tangents) = &mesh.tangents {
            self.vertex_bytes += tangents.size();
        }
        if let Some(binormals) = &mesh.binormals {
            self.vertex_bytes += binormals.size();
        }
        if let Some(weights) = &mesh.skin_weights {
            self.deformation_bytes += weights.size();
        }
        if let Some(morph) = &mesh.morph {
            self.deformation_bytes += morph.entries.size();
            if let Some(remap) = &morph.remap {
                self.deformation_bytes += remap.size();
            }
        }
        if let Some((index, _)) = &mesh.index {
            self.index_bytes += index.size();
            self.indexed += 1;
        }
    }
}

impl MeshBuffer {
    fn bind_geometry(&self, pass: &mut RecordedRenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        if let Some((buffer, format)) = &self.index {
            pass.set_index_buffer(buffer.slice(..), *format);
        }
    }

    fn draw_range(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        elements: Range<u32>,
        instances: Range<u32>,
    ) {
        self.draw_elements(
            pass,
            self.index.as_ref().map(|(index, _)| index),
            elements,
            instances,
        );
    }

    fn draw_elements(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        index: Option<&wgpu::Buffer>,
        elements: Range<u32>,
        instances: Range<u32>,
    ) {
        if !elements.is_empty() && !instances.is_empty() {
            pass.observe_mesh(self.label, &self.vertices, index);
        }
        if index.is_some() {
            pass.draw_indexed(elements, 0, instances);
        } else {
            pass.draw(elements, instances);
        }
    }

    fn bind(&self, pass: &mut RecordedRenderPass<'_>) {
        self.bind_geometry(pass);
        if let Some(tangents) = &self.tangents {
            pass.set_vertex_buffer(2, tangents.slice(..));
        }
        if let Some(binormals) = &self.binormals {
            pass.set_vertex_buffer(5, binormals.slice(..));
        }
        self.bind_skin(pass);
    }

    fn bind_lightmap_uv(
        &self,
        device: &wgpu::Device,
        pass: &mut RecordedRenderPass<'_>,
        mesh: &Mesh3D,
    ) {
        let uv = self.lightmap_uv.get_or_init(|| {
            let compact = self.index.as_ref().and_then(|_| mesh.draw_indices());
            let rows = self
                .point_rows
                .as_deref()
                .or_else(|| compact.map(|data| data.rows.as_ref()));
            let bytes: Vec<_> = mesh_rows(mesh.lightmap_uvs(), rows)
                .flatten()
                .copied()
                .flat_map(f32::to_ne_bytes)
                .collect();
            buffer(
                device,
                "XRack lightmap UV chart",
                &bytes,
                wgpu::BufferUsages::VERTEX,
            )
        });
        pass.set_vertex_buffer(3, uv.slice(..));
    }

    fn bind_deformation(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        binding: Option<&DeformationBinding>,
        wide_lines: bool,
    ) {
        let group = match (binding, wide_lines) {
            (Some(binding), true) => binding.wide.as_ref(),
            (Some(binding), false) => Some(&binding.group),
            (None, true) => self.line_vertices.as_ref().map(|line| &line.rigid),
            (None, false) => None,
        };
        if let Some(group) = group {
            pass.set_bind_group(3, group, &[]);
        }
    }

    fn bind_skin(&self, pass: &mut RecordedRenderPass<'_>) {
        if let Some(weights) = &self.skin_weights {
            pass.set_vertex_buffer(3, weights.slice(..));
        }
    }
}

struct MeshCache {
    storage_geometry: bool,
    model_blends: model_blend::ModelBlendBuffers,
    line_layout: wgpu::BindGroupLayout,
    box_mesh: MeshBuffer,
    sphere_mesh: Option<MeshBuffer>,
    builtin_material: MaterialBindings,
    wire_sphere: Option<MeshBuffer>,
    materials: Materials,
    imported: HashMap<(usize, bool), ImportedMesh>,
    captured: HashMap<((usize, bool), Vec<(u64, u64)>), ImportedMesh>,
    frame: u64,
    capture_binding_builds: u64,
    replay_materials: VecDeque<CachedReplayMaterial>,
    geometry: HashMap<
        (
            usize,
            bool,
            primitive_raster::PrimitiveRanges,
            primitive_raster::PrimitiveRanges,
        ),
        (Weak<MeshVertexStreams>, Arc<MeshBuffers>),
    >,
    transfers: MeshTransfers,
    uploads: u64,
}

struct ImportedMesh {
    source: Weak<MeshData>,
    buffer: MeshBuffer,
    frame: u64,
}

/// Copies recorded by the scene pass share staging memory until submission.
#[derive(Default)]
pub(super) struct SceneUploads {
    // Replay needs stable binding identities and ordered updates. Only
    // instance streams that are mapped on the host require MAP_WRITE.
    replay: bool,
    staging: Option<wgpu::util::StagingBelt>,
    direct_writes: u64,
    // Only probe primary memory once after a busy map. Subsequent writes
    // in this submission go to the ordered staging belt.
    mapping_busy: bool,
}

impl SceneUploads {
    fn supports_replay(device: &wgpu::Device) -> bool {
        if Self::supported(device) {
            return true;
        }
        if cfg!(any(
            target_family = "wasm",
            target_os = "ios",
            target_os = "android"
        )) {
            return false;
        }
        let info = device.adapter_info();
        matches!(info.backend, wgpu::Backend::Vulkan | wgpu::Backend::Dx12)
            && matches!(
                info.device_type,
                wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
            )
            && std::env::var_os("XRACK_STAGED_BUNDLES").is_none_or(|v| v != "0")
    }

    fn supported(device: &wgpu::Device) -> bool {
        device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
    }

    fn copy(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Buffer,
        offset: u64,
        bytes: &[u8],
        size: wgpu::BufferSize,
    ) {
        if self.write_shared(device, target, offset..offset + size.get(), |destination| {
            destination.copy_from_slice(bytes);
        }) {
            return;
        }
        let belt = self
            .staging
            .get_or_insert_with(|| wgpu::util::StagingBelt::new(device.clone(), 8192));
        belt.write_buffer(encoder, target, offset, size)
            .copy_from_slice(bytes);
    }

    fn write_shared(
        &mut self,
        device: &wgpu::Device,
        target: &wgpu::Buffer,
        range: Range<u64>,
        write: impl FnOnce(&mut wgpu::BufferViewMut),
    ) -> bool {
        use std::sync::atomic::{AtomicBool, Ordering};
        if self.mapping_busy
            || !target.usage().contains(wgpu::BufferUsages::MAP_WRITE)
            || !range.start.is_multiple_of(wgpu::MAP_ALIGNMENT)
        {
            return false;
        }
        let slice = target.slice(range);
        let mapped = Arc::new(AtomicBool::new(false));
        let notification = mapped.clone();
        slice.map_async(wgpu::MapMode::Write, move |result| {
            notification.store(result.is_ok(), Ordering::Release);
        });
        if !mapped.load(Ordering::Acquire) {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        let completed = if mapped.load(Ordering::Acquire) {
            slice.get_mapped_range_mut().is_ok_and(|mut destination| {
                write(&mut destination);
                self.direct_writes += 1;
                true
            })
        } else {
            false
        };
        self.mapping_busy = !completed;
        // Cancel a pending map before recording an ordered GPU copy.
        target.unmap();
        completed
    }

    fn finish(&mut self, encoder: &wgpu::CommandEncoder) {
        self.mapping_busy = false;
        if let Some(belt) = &mut self.staging {
            belt.finish_and_recall_on_submit(encoder);
        }
    }
}

#[derive(Default)]
struct UniformUploads<const LIMIT: usize = 8> {
    buffers: Vec<UniformUpload>,
    next: usize,
}

struct UniformUpload {
    buffer: wgpu::Buffer,
    contents: Vec<u8>,
}

impl<const LIMIT: usize> UniformUploads<LIMIT> {
    fn upload(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut SceneUploads,
        label: &str,
        bytes: &[u8],
    ) -> (wgpu::Buffer, bool) {
        let size = wgpu::BufferSize::new(bytes.len() as u64);
        let Some(size) = size.filter(|_| self.next < LIMIT && uploads.replay) else {
            return (
                buffer(
                    device,
                    label,
                    bytes,
                    wgpu::BufferUsages::UNIFORM
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::COPY_SRC,
                ),
                true,
            );
        };

        let create = || UniformUpload {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.get(),
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            contents: Vec::with_capacity(bytes.len()),
        };
        if self.next == self.buffers.len() {
            self.buffers.push(create());
        }
        let slot = &mut self.buffers[self.next];
        if slot.buffer.size() != size.get() {
            *slot = create();
        }
        self.next += 1;

        // Keep unchanged constants resident. Copy changes before the passes that use them.
        let changed = slot.contents != bytes;
        if changed {
            uploads.copy(device, encoder, &slot.buffer, 0, bytes, size);
            slot.contents.clear();
            slot.contents.extend_from_slice(bytes);
        }
        (slot.buffer.clone(), changed)
    }
}

// A window normally paints one or two live viewports. Bound the retained state
// when an application switches between many cameras or visibility sets.
const RETAINED_MESH_VIEWS: usize = 4;

#[derive(Clone, PartialEq)]
struct MeshBundleBindings {
    direct_lighting: bool,
    receiver: render_world::Receiver,
    hdr: bool,
    fog: volumetric_fog::FogMode,
    compact_stream: Option<wgpu::Buffer>,
    // Slot 4 uses either the direct attributes, the compacted attributes
    // or zero_data. Reuse commands across uploads only for the same buffers.
    instance_data: Option<wgpu::Buffer>,
    compact_data: Option<wgpu::Buffer>,
    compact_view: bool,
    light_ambient: bool,
    no_sections: bool,
    depth_format: wgpu::TextureFormat,
    // GPU changes the argument contents, not the bindings or offsets.
    indirect: Option<(wgpu::Buffer, wgpu::Buffer)>,
    zero_data: wgpu::Buffer,
    globals: wgpu::BindGroup,
    environment: wgpu::BindGroup,
    instances: wgpu::Buffer,
    format: wgpu::TextureFormat,
    samples: u32,
    reverse_depth: bool,
    reverse_winding: bool,
    encode_srgb: bool,
    directional_lights: Option<u8>,
    projection: CompactProjection,
    selection_highlight: bool,
}

#[derive(PartialEq)]
struct OpaqueBundleKey {
    region: CaptureRegion,
    bindings: MeshBundleBindings,
    draws: Vec<OpaqueBundleDraw>,
    transparent: Option<Vec<SortedMeshBatch>>,
}

#[derive(PartialEq)]
struct TransparentBundleKey {
    bindings: MeshBundleBindings,
    draws: Vec<(SortedMeshBatch, Option<(Deformation, wgpu::BindGroup)>)>,
}

#[derive(PartialEq)]
struct OpaqueBundleDraw {
    ordinal: usize,
    compacted: bool,
    deformation: Option<(Deformation, wgpu::BindGroup)>,
    packet: Option<(wgpu::Buffer, wgpu::Buffer)>,
    indirect_offset: Option<u64>,
    source: u32,
    mesh: Mesh3D,
    instances: Range<u32>,
    reflected: bool,
    indices: Option<Rc<orthographic_indices::Indices>>,
    compact_projection: CompactProjection,
    allow_flat_lighting: bool,
}

#[derive(Clone, PartialEq)]
struct SortedMeshBatch {
    instances: Range<u32>,
    mesh: Mesh3D,
    part: usize,
    reflected: bool,
}

fn shaded_bundles() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("XRACK_SHADED_BUNDLES").is_none_or(|v| v != "0"))
}

fn bundle_mesh_compatible(mesh: &Mesh3D) -> bool {
    mesh.model_blend().is_none()
        && !matches!(mesh, Mesh3D::Imported(data)
            if !data.item_sources().is_empty() || !data.capture_sources().is_empty())
        // A fragment-only program without extra bindings is immutable in
        // the mesh key. Instance data is uploaded for every replay. Texture
        // inputs and custom vertex programs still require live preparation.
        && mesh.materials().iter().all(|material| {
            material.shader.as_ref().is_none_or(|shader| {
                shader.textures.is_empty() && shader.vertex_program().is_none()
            })
        })
}

struct MeshBundle<K> {
    key: K,
    frame: u64,
    recorded: Option<RecordedMeshBundle>,
}

struct RecordedMeshBundle {
    commands: crate::viewport_gpu_timing::BundleHandle,
    merged: u64,
    triangle_batches: u64,
    indirect: u64,
    draws: u64,
    instances: u64,
    vertices: u64,
}

struct MeshBundlePass<'a> {
    builds: Option<&'a crate::viewport_gpu_timing::BundleBuilds>,
    device: &'a wgpu::Device,
    bindings: (&'a wgpu::BindGroup, &'a wgpu::BindGroup),
    output: ColorOutput<'a>,
    frame: u64,
}

impl MeshBundlePass<'_> {
    fn draw<K: PartialEq>(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        cache: &mut VecDeque<MeshBundle<K>>,
        limit: usize,
        key: Option<K>,
        stats: &mut SceneDrawStats,
        paint: impl FnOnce(&mut RecordedRenderPass<'_>, &mut SceneDrawStats, Option<&K>),
    ) -> bool {
        if pass.records_commands() {
            paint(pass, stats, key.as_ref());
            return false;
        }
        let Some(key) = key else {
            paint(pass, stats, None);
            return false;
        };
        let matched = cache
            .iter()
            .position(|bundle| bundle.key == key)
            .and_then(|index| cache.remove(index));
        let already_seen = matched.is_some();
        if let Some(mut bundle) = matched
            && let Some(recorded) = &bundle.recorded
        {
            bundle.frame = self.frame;
            let Some(commands) = recorded.commands.get() else {
                // The previous job may still be warming this signature.
                // Draw immediately using current bindings, without blocking.
                paint(pass, stats, Some(&key));
                bundle.frame = self.frame;
                cache.push_front(bundle);
                return false;
            };
            pass.execute_bundle(commands);
            pass.set_bind_group(0, self.bindings.0, &[]);
            pass.set_bind_group(2, self.bindings.1, &[]);
            stats.color_draws += recorded.draws;
            stats.gpu_indirect_draws += recorded.indirect;
            stats.gpu_material_ranges_saved += recorded.merged;
            stats.gpu_triangle_batches += recorded.triangle_batches;
            stats.color_instances += recorded.instances;
            stats.color_vertices += recorded.vertices;
            cache.push_front(bundle);
            return true;
        }
        let before = *stats;
        // Record a reusable bundle once the draw signature has repeated.
        if already_seen {
            pass.begin_bundle(self.bindings.0, self.bindings.1);
        }
        paint(pass, stats, Some(&key));
        let recorded = pass
            .finish_bundle(
                self.device,
                self.output.format(),
                self.output.depth_format(),
                self.output.samples(),
                self.builds,
            )
            .map(|commands| RecordedMeshBundle {
                commands,
                draws: stats.color_draws - before.color_draws,
                indirect: stats.gpu_indirect_draws - before.gpu_indirect_draws,
                merged: stats.gpu_material_ranges_saved - before.gpu_material_ranges_saved,
                triangle_batches: stats.gpu_triangle_batches - before.gpu_triangle_batches,
                instances: stats.color_instances - before.color_instances,
                vertices: stats.color_vertices - before.color_vertices,
            });
        cache.truncate(limit - 1);
        cache.push_front(MeshBundle {
            key,
            frame: self.frame,
            recorded,
        });
        false
    }
}

struct DefaultSceneBindings {
    buffers: [wgpu::Buffer; 5],
    shadow_depth: wgpu::TextureView,
    group: wgpu::BindGroup,
}

struct SceneGpu {
    depth_pyramid: Option<world::ScenePyramid>,
    depth_visibility: instances::materials::DepthVisibility,
    opaque_bundles: VecDeque<MeshBundle<OpaqueBundleKey>>,
    transparent_bundles: VecDeque<MeshBundle<TransparentBundleKey>>,
    default_bindings: VecDeque<DefaultSceneBindings>,
    uploads: SceneUploads,
    camera_uploads: UniformUploads,
    shadow_uploads: UniformUploads,
    pipelines: Pipelines,
    meshes: MeshCache,
    lightmaps: LightmapTextures,
    lights: LightBuffers,
    shadows: Shadows,
    environment: EnvironmentGpu,
    background: wgpu::TextureView,
    background_sampler: wgpu::Sampler,
    screen_sky: screen_sky::ScreenSky,
    background_depth: wgpu::Buffer,
    instances: instances::InstanceBuffers,
    triangles: render_world::triangles::Native,
    planner: Option<render_world::Planner>,
    deformations: DeformationBuffers,
    occlusion: AmbientOcclusion,
    material_depth: HashMap<wgpu::TextureFormat, DepthPipelines>,
}

fn builtin_mesh(device: &wgpu::Device, mesh: &Mesh3D, material: MaterialBindings) -> MeshBuffer {
    MeshBuffer {
        geometry: Arc::new(mesh_buffer(device, mesh, false, None, false)),
        orthographic_indices: Default::default(),
        palette: Default::default(),
        parts: vec![GpuPart {
            material_slot: 0,
            joined: false,
            direct_end: None,
            vertices: 0..mesh.vertices().len() as u32,
            material,
            visible: true,
            flat_lighting: false,
            depth_coverage: Some(MeshDepthCoverage::Opaque),
            surface: Surface {
                unlit_primitive: false,
                wide_points: false,
                wide_lines: false,
                replace_instance_rgb: false,
                topology: MeshTopology::Triangles,
                blend: false,
                alpha_mask: false,
                texture_maps: false,
                imported_material: false,
                pbr_material: false,
                blend_mode: Default::default(),
                depth_draw: Default::default(),
                channel_remapping: false,
                separate_surface_maps: false,
                reflection_map: false,
                height_mapped: false,
                tinted_dielectric: false,
                iridescent: false,
                sheen: false,
                scattering: false,
                diffuse_transmission: false,
                vertex_colors: true,
                all_white_colors: false,
                packed_vertices: false,
                vertex_masks: false,
                custom_base_fresnel: false,
                custom_coat_fresnel: false,
                transmission: false,
                volume: VolumeMode::Off,
                cull: MeshCullMode::None,
                vertex_tangents: false,
                binormals: BinormalSource::Derived,
                anisotropy: false,
                clearcoat: false,
            },
        }],
    }
}

fn builtin_sphere<'a>(
    slot: &'a mut Option<MeshBuffer>,
    transfers: &mut MeshTransfers,
    device: &wgpu::Device,
    material: &MaterialBindings,
) -> &'a MeshBuffer {
    slot.get_or_insert_with(|| {
        let mesh = builtin_mesh(device, &Mesh3D::Sphere, material.clone());
        transfers.upload(&mesh);
        mesh
    })
}

impl SceneGpu {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        item_textures: &Arc<ItemTextureViews>,
        textures: (material::SharedImages, SharedProjectionBuffers, bool),
        (compute_instances, storage_geometry): (bool, bool),
    ) -> Box<Self> {
        let pipelines = Pipelines::new(device);
        let environment = EnvironmentGpu::new(
            device,
            pipelines.environment.clone(),
            textures.0.clone(),
            textures.2,
        );
        let mut materials = Materials::new(
            device,
            queue,
            pipelines.materials.clone(),
            pipelines.shader_materials.clone(),
            textures,
        );
        materials.items.clone_from(item_textures);
        let default = materials.bind(device, queue, None, None);
        let box_mesh = builtin_mesh(device, &Mesh3D::Box, default.clone());
        let mut transfers = MeshTransfers::default();
        transfers.upload(&box_mesh);
        let line_layout = pipelines.deformations.wide(Deformation::Rigid).clone();
        Box::new(Self {
            depth_pyramid: None,
            depth_visibility: Default::default(),
            opaque_bundles: VecDeque::new(),
            transparent_bundles: VecDeque::new(),
            default_bindings: VecDeque::new(),
            uploads: SceneUploads {
                replay: SceneUploads::supports_replay(device),
                ..Default::default()
            },
            camera_uploads: Default::default(),
            shadow_uploads: Default::default(),
            shadows: Shadows::new(
                device,
                pipelines.materials[0].clone(),
                pipelines.deformations.clone(),
            ),
            background: attachment_view(
                device,
                [1, 1],
                COLOR_FORMAT,
                1,
                wgpu::TextureUsages::TEXTURE_BINDING,
                "XRack 3D fallback transmission background",
            ),
            background_depth: buffer(
                device,
                "XRack 3D no opaque depth snapshot",
                &1.0f32.to_ne_bytes(),
                wgpu::BufferUsages::STORAGE,
            ),
            background_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("XRack 3D transmission sampler"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            environment,
            screen_sky: screen_sky::ScreenSky::default(),
            instances: instances::InstanceBuffers::new(device, compute_instances),
            triangles: Default::default(),
            planner: render_world::Planner::new(device),
            deformations: DeformationBuffers::new(pipelines.deformations.clone()),
            occlusion: AmbientOcclusion::new(device, queue),
            material_depth: HashMap::new(),
            pipelines,
            lights: LightBuffers::default(),
            lightmaps: LightmapTextures::default(),
            meshes: MeshCache {
                storage_geometry,
                line_layout,
                model_blends: Default::default(),
                box_mesh,
                sphere_mesh: None,
                builtin_material: default,
                wire_sphere: None,
                transfers,
                materials,
                imported: HashMap::new(),
                captured: HashMap::new(),
                frame: 0,
                capture_binding_builds: 0,
                replay_materials: VecDeque::new(),
                geometry: HashMap::new(),
                uploads: 0,
            },
        })
    }
}

#[cfg(target_os = "macos")]
fn prepare_draw_indices<'a>(meshes: impl Iterator<Item = &'a Mesh3D>) -> bool {
    let candidate = meshes
        .map(|mesh| (mesh, mesh.pending_index_vertices()))
        .filter(|(_, vertices)| *vertices >= 4096)
        .max_by_key(|(_, vertices)| *vertices);
    let Some((mesh, _)) = candidate else {
        return false;
    };
    let mesh = mesh.clone();
    // Drawing can still prepare the same OnceLock on demand.
    std::thread::Builder::new()
        .name("xrack-mesh-draw-indices".into())
        .spawn(move || {
            mesh.draw_indices();
        })
        .is_ok()
}

#[cfg(target_os = "macos")]
pub(super) fn prepare_initial_scene_indices(node: &Node) -> bool {
    fn visible_model(node: &Node) -> Option<&Arc<xrack_runtime::scene3d::SceneModel>> {
        if !node.is_visible() {
            return None;
        }
        if node.kind == xrack_runtime::ItemKind::SceneView3D
            && !node.scene_texture_only()
            && let Some(Value::SceneObjects(model)) = node.properties.get("model")
        {
            return Some(model);
        }
        node.children.iter().find_map(visible_model)
    }

    visible_model(node).is_some_and(|model| {
        prepare_draw_indices(model.objects().iter().map(|object| &object.mesh))
    })
}

impl MeshCache {
    fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.model_blends.begin_frame(self.frame);
        self.imported
            .retain(|_, entry| entry.source.strong_count() != 0);
        self.captured.retain(|_, entry| {
            self.frame.wrapping_sub(entry.frame) <= 4 && entry.source.strong_count() != 0
        });
        self.geometry
            .retain(|_, (data, _)| data.strong_count() != 0);
        self.replay_materials
            .retain(|entry| entry.source.strong_count() != 0);
    }

    fn get(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, kind: &Mesh3D) -> &MeshBuffer {
        self.get_for_raster(device, queue, kind, RasterMode::Fill)
    }

    fn replay_material(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: &Arc<CaptureMaterial>,
    ) -> Arc<GpuReplayMaterial> {
        let material = source.material();
        let mut captures = material
            .shader
            .iter()
            .flat_map(|shader| shader.capture_sources(xrack_runtime::material_shader::MAX_TEXTURES))
            .peekable();
        let capture_bound = captures.peek().is_some();
        let reflected_item = material
            .pbr
            .as_ref()
            .and_then(|pbr| pbr.specular_reflection.as_deref())
            .and_then(|reflection| reflection.item.as_deref())
            .map(|item| item.source());
        let items = item_textures::material_item_sources(material).chain(reflected_item);
        let versions: Vec<_> = captures
            .map(|read| {
                capture_view(&self.materials.captures, read).map_or((0, 0), |(capture, _)| {
                    (
                        capture.allocation,
                        capture
                            .projection
                            .as_ref()
                            .map_or(0, |projection| projection.revision),
                    )
                })
            })
            .chain(items.map(|name| {
                (
                    self.materials
                        .items
                        .get(name)
                        .map_or(0, |item| item.allocation),
                    0,
                )
            }))
            .collect();
        let index = self.replay_materials.iter().position(|entry| {
            entry.source.as_ptr() == Arc::as_ptr(source) && entry.versions == versions
        });
        let entry = index
            .and_then(|index| self.replay_materials.remove(index))
            .unwrap_or_else(|| {
                self.capture_binding_builds += u64::from(capture_bound);
                let binding = self.materials.bind(device, queue, Some(material), None);
                let surface = Surface {
                    replace_instance_rgb: true,
                    ..material_surface(material, &binding)
                };
                CachedReplayMaterial {
                    source: Arc::downgrade(source),
                    versions,
                    gpu: Arc::new(GpuReplayMaterial {
                        binding,
                        surface,
                        depth_coverage: material.depth_coverage(),
                    }),
                }
            });
        let gpu = entry.gpu.clone();
        self.replay_materials.truncate(15);
        self.replay_materials.push_front(entry);
        gpu
    }

    fn get_for_raster(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        kind: &Mesh3D,
        raster: RasterMode,
    ) -> &MeshBuffer {
        let expand_triangles = raster == RasterMode::ShaderLine;
        match kind {
            Mesh3D::Box => &self.box_mesh,
            Mesh3D::Sphere => {
                let sphere = builtin_sphere(
                    &mut self.sphere_mesh,
                    &mut self.transfers,
                    device,
                    &self.builtin_material,
                );
                if expand_triangles && sphere.index.is_some() {
                    self.wire_sphere.get_or_insert_with(|| {
                        let mesh = mesh_buffer(device, kind, true, None, false);
                        self.transfers.upload(&mesh);
                        self.transfers.wireframe_meshes += 1;
                        MeshBuffer {
                            geometry: Arc::new(mesh),
                            parts: sphere.parts.clone(),
                            orthographic_indices: Default::default(),
                            palette: Default::default(),
                        }
                    })
                } else {
                    sphere
                }
            }
            Mesh3D::Imported(data) => {
                let expanded = kind.model_blend().is_some()
                    || expand_triangles && kind.draw_indices().is_some();
                let posed_geometry = self.model_blends.get(kind).cloned();
                let box_mesh = &self.box_mesh;
                let sphere_mesh = &mut self.sphere_mesh;
                let builtin_material = &self.builtin_material;
                let materials = &mut self.materials;
                let capture_bound = !data.capture_sources().is_empty();
                let texture_bound = capture_bound || data.uses_item_textures();
                let identity = (Arc::as_ptr(data) as usize, expanded);
                let frame = self.frame;
                let builds = &mut self.capture_binding_builds;
                let uploads = &mut self.uploads;
                let transfers = &mut self.transfers;
                let geometry_cache = &mut self.geometry;
                let key = texture_bound.then(|| {
                    let positions = data.uses_capture_positions();
                    let bindings = data
                        .capture_sources()
                        .iter()
                        .map(|read| {
                            capture_view(&materials.captures, read).map_or(
                                (0, 0),
                                |(capture, _)| {
                                    let revision = if positions {
                                        capture
                                            .projection
                                            .as_ref()
                                            .map_or(0, |projection| projection.revision)
                                    } else {
                                        0
                                    };
                                    (capture.allocation, revision)
                                },
                            )
                        })
                        .chain(data.item_sources().iter().map(|name| {
                            let allocation = materials
                                .items
                                .get(name)
                                .map_or(0, |image| image.allocation);
                            (allocation, 0)
                        }))
                        .collect();
                    (identity, bindings)
                });
                let create = || {
                    *builds += u64::from(capture_bound);
                    let source = data.vertex_streams();
                    let point_ranges = data.wide_points();
                    let line_ranges = data.wide_lines();
                    let key = (
                        Arc::as_ptr(source) as usize,
                        expanded,
                        point_ranges.cloned(),
                        line_ranges.cloned(),
                    );
                    let posed_primitive = data.model_blend_primitive();
                    let instance_primitive = (!expanded)
                        .then(|| data.instance_blend_primitive())
                        .flatten();
                    let sphere = (matches!(posed_primitive, Some(Mesh3D::Sphere))
                        || matches!(instance_primitive, Some(Mesh3D::Sphere)))
                    .then(|| builtin_sphere(sphere_mesh, transfers, device, builtin_material));
                    let builtin = match instance_primitive {
                        Some(Mesh3D::Box) => Some(box_mesh.geometry.clone()),
                        Some(Mesh3D::Sphere) => sphere.as_ref().map(|mesh| mesh.geometry.clone()),
                        _ => None,
                    };
                    let geometry = posed_geometry.clone().or(builtin).unwrap_or_else(|| {
                        geometry_cache
                            .entry(key)
                            .or_insert_with(|| {
                                *uploads = uploads.saturating_add(1);
                                let quads = (point_ranges.is_some() || line_ranges.is_some())
                                    .then_some(primitive_raster::QuadRanges {
                                        points: point_ranges.map_or(&[], |ranges| ranges.as_ref()),
                                        lines: line_ranges.map_or(&[], |ranges| ranges.as_ref()),
                                        line_layout: &self.line_layout,
                                    });
                                let mesh = mesh_buffer(
                                    device,
                                    kind,
                                    expanded,
                                    quads,
                                    self.storage_geometry,
                                );
                                transfers.upload(&mesh);
                                transfers.wireframe_meshes += u64::from(expanded);
                                (Arc::downgrade(source), Arc::new(mesh))
                            })
                            .1
                            .clone()
                    });
                    let posed_builtin = match posed_primitive {
                        Some(Mesh3D::Box) => Some(&box_mesh.parts),
                        Some(Mesh3D::Sphere) => sphere.as_ref().map(|mesh| &mesh.parts),
                        _ => None,
                    };
                    if let Some(parts) = posed_builtin {
                        return ImportedMesh {
                            source: Arc::downgrade(data),
                            buffer: MeshBuffer {
                                geometry,
                                parts: parts.clone(),
                                orthographic_indices: Default::default(),
                                palette: Default::default(),
                            },
                            frame,
                        };
                    }
                    let mut bindings = HashMap::new();
                    let mut parts: Vec<_> = kind
                        .parts()
                        .iter()
                        .map(|part| {
                            let material = &kind.materials()[part.material];
                            let volume_inverse = material.volume_inverse(part.volume_inverse);
                            let key = (
                                part.material,
                                volume_inverse.map(|rows| rows.map(|row| row.map(f32::to_bits))),
                            );
                            let next = bindings.len();
                            let (material, surface, slot) =
                                bindings.entry(key).or_insert_with(|| {
                                    let binding = materials.bind(
                                        device,
                                        queue,
                                        Some(material),
                                        volume_inverse,
                                    );
                                    let pbr = material.pbr.as_ref();
                                    let mut surface = material_surface(material, &binding);
                                    surface.vertex_tangents = kind
                                        .uses_vertex_tangents(part.material)
                                        && (surface.anisotropy
                                            || !kind.binormals().is_empty()
                                            || kind
                                                .morph_geometry()
                                                .is_some_and(|geometry| geometry.has_binormals())
                                            || pbr
                                                .and_then(|pbr| pbr.tangent_normal_map())
                                                .is_some());
                                    (binding, surface, next)
                                });
                            let unlit_primitive = part.lighting == MeshLighting::BaseAndEmission;
                            let points = geometry
                                .point_ranges
                                .binary_search_by_key(&part.vertices.start, |(start, _)| *start)
                                .ok()
                                .map(|index| geometry.point_ranges[index].1.clone());
                            let lines = geometry
                                .line_ranges
                                .binary_search_by_key(&part.vertices.start, |(start, _)| *start)
                                .ok()
                                .map(|index| geometry.line_ranges[index].1.clone());
                            let wide_points = points.is_some();
                            let wide_lines = lines.is_some();
                            GpuPart {
                                material_slot: *slot,
                                joined: false,
                                direct_end: None,
                                vertices: points.or(lines).unwrap_or(
                                    part.vertices.start as u32..part.vertices.end as u32,
                                ),
                                material: material.clone(),
                                surface: Surface {
                                    topology: part.topology,
                                    wide_points,
                                    wide_lines,
                                    unlit_primitive,
                                    vertex_tangents: surface.vertex_tangents
                                        && part.lighting == MeshLighting::Material,
                                    transmission: surface.transmission && !unlit_primitive,
                                    volume: if unlit_primitive {
                                        VolumeMode::Off
                                    } else {
                                        surface.volume
                                    },
                                    ..*surface
                                },
                                visible: kind.materials()[part.material].is_visible(),
                                flat_lighting: part.topology == MeshTopology::Triangles
                                    && part.vertices.len() <= 384
                                    && kind.influences().is_none()
                                    && kind.morph_geometry().is_none()
                                    && kind.model_blend().is_none()
                                    && kind
                                        .vertices()
                                        .get(part.vertices.clone())
                                        .is_some_and(flat_triangle_attributes),
                                depth_coverage: kind.materials()[part.material].depth_coverage(),
                            }
                        })
                        .collect();
                    mark_material_batches(&mut parts);
                    ImportedMesh {
                        source: Arc::downgrade(data),
                        buffer: MeshBuffer {
                            geometry,
                            parts,
                            orthographic_indices: Default::default(),
                            palette: Default::default(),
                        },
                        frame,
                    }
                };
                let entry = if let Some(key) = key {
                    self.captured.entry(key).or_insert_with(create)
                } else {
                    self.imported.entry(identity).or_insert_with(create)
                };
                entry.frame = frame;
                if let Some(geometry) = posed_geometry {
                    entry.buffer.geometry = geometry;
                }
                &entry.buffer
            }
        }
    }
}

impl crate::Renderer {
    /// Drop cached instance rows between frames. Submitted commands retain
    /// their buffers until completion. Mesh and texture caches stay warm.
    pub fn trim_scene_instances(&mut self) {
        let renderer = &mut self.scene3d;
        if let Some(scene) = &mut renderer.scene {
            scene.instances.trim_tables(&mut renderer.stats);
            // Cached shadow layers retain the seed geometry and atlas even
            // when no subsequent view draws shadows (e.g. after level exit).
            scene.shadows.trim();
            renderer.stats.shadow_atlas_bytes = 0;
            scene.depth_visibility = Default::default();
        }
    }

    /// Opt into same-frame GPU fitting of simple directional shadow maps.
    /// Call between frames. Unsupported scenes keep CPU fitting. The default
    /// avoids a compute-to-depth dependency on GPU-limited renderers.
    pub fn set_gpu_shadow_fitting(&mut self, enabled: bool) {
        if self.scene3d.gpu_shadow_fitting != enabled {
            self.scene3d.gpu_shadow_fitting = enabled;
            if let Some(scene) = &mut self.scene3d.scene {
                scene.shadows.discard_recorded_layers();
                self.scene3d.stats.shadow_atlas_bytes = 0;
            }
        }
    }

    /// Limit retained instance, local transform and pose buffers in bytes.
    /// This does not limit transient draws, driver heaps or in-flight frames.
    /// Call between frames. Zero disables cross-frame table retention.
    pub fn set_scene_instance_budget(&mut self, bytes: u64) {
        let renderer = &mut self.scene3d;
        renderer.instance_budget = Some(bytes);
        if let Some(scene) = &mut renderer.scene {
            scene.instances.enforce_budget(bytes, &mut renderer.stats);
        }
    }

    /// Keep the same drawing path with reference CPU joint palettes.
    #[doc(hidden)]
    pub fn use_cpu_joint_palettes(&mut self) -> Result<(), String> {
        if self.scene3d.scene.is_some() {
            return Err("select palette synthesis before drawing".into());
        }
        self.scene3d.cpu_palettes = true;
        Ok(())
    }

    /// Compare with the nonresident submission path on a fresh renderer.
    /// The adapter, scene, clipping rules and shading remain identical.
    #[doc(hidden)]
    pub fn use_reference_batches(&mut self) -> Result<(), String> {
        if self.scene3d.scene.is_some() {
            return Err("select reference batches before drawing".into());
        }
        self.scene3d.reference_batches = true;
        Ok(())
    }
}

impl SceneRenderer {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn ray_working_bytes(&self) -> (u64, u64) {
        self.ray.as_deref().map_or((0, 0), ray::View::working_bytes)
    }
    pub(super) fn new(adapter: &wgpu::Adapter, features: wgpu::Features) -> Box<Self> {
        let capabilities = adapter.get_downlevel_capabilities().flags;
        // Canvas readback constructs a second Renderer synchronously. Keep
        // the large 3D caches out of both renderers' stack frames.
        let mut scene = Box::<Self>::default();
        scene.sample_support = multisampling::SampleSupport::new(adapter, features);
        scene.compute_instances = capabilities.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS);
        scene.storage_geometry = capabilities.contains(
            wgpu::DownlevelFlags::COMPUTE_SHADERS
                | wgpu::DownlevelFlags::INDIRECT_EXECUTION
                | wgpu::DownlevelFlags::UNRESTRICTED_INDEX_BUFFER,
        );
        scene.indirect_instances = scene.compute_instances
            && capabilities.contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION);
        scene.native_anisotropy =
            capabilities.contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING);
        scene.linked_transparency_supported = capabilities.contains(
            wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE
                | wgpu::DownlevelFlags::READ_ONLY_DEPTH_STENCIL,
        );
        scene.per_sample_shading =
            capabilities.contains(wgpu::DownlevelFlags::MULTISAMPLED_SHADING);
        scene.postprocess.effects.formats = custom_effect::OutputFormats::new(adapter, features);
        scene
    }

    fn set_item_textures(&mut self, items: ItemTextureViews) {
        self.item_textures = Arc::new(items);
    }

    pub(super) fn arm_window_display(&mut self, target: &wgpu::TextureView, defer: bool) {
        self.postprocess.window_target = Some((target.clone(), defer));
    }

    pub(super) fn take_window_display(&mut self) -> Option<DisplayDraw> {
        self.postprocess.window_target = None;
        self.postprocess.window_display.take()
    }

    pub(super) fn resolve_viewport_display(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        views: (&wgpu::TextureView, &wgpu::TextureView),
    ) {
        self.postprocess
            .area_filter(device)
            .display_viewport(device, encoder, views);
        self.stats.viewport_display_resolves += 1;
    }

    pub(super) fn item_color_texture(&self, name: &str) -> Option<wgpu::Texture> {
        Some(
            item_textures::sampled_item(&self.item_textures, name)?
                .color_texture
                .clone(),
        )
    }

    pub(super) fn item_color_stamp(&self, name: &str) -> Option<(u64, u64)> {
        let source = item_textures::sampled_item(&self.item_textures, name)?;
        Some((source.allocation, source.revision))
    }

    pub(super) fn viewport_item_versions(
        &mut self,
        node: &Node,
        device: &wgpu::Device,
    ) -> ItemTextureVersions {
        self.viewport_texture_names
            .versions(node, device, &self.item_textures)
    }

    pub(super) fn begin_frame(
        &mut self,
        root: &Node,
        gpu_supported: bool,
        now: std::time::Duration,
    ) {
        if let Some(ray) = self.ray.as_mut() {
            ray.begin_frame();
        }
        self.world_textures.begin_frame();
        self.viewport_collector.begin_frame(gpu_supported);
        let budget = if matches!(
            root.kind,
            xrack_runtime::ItemKind::Window | xrack_runtime::ItemKind::ApplicationWindow
        ) {
            ProbeBudget::from_node(root)
        } else {
            ProbeBudget::default()
        };
        self.reflections.begin_frame(budget);
        self.shadow_cameras.begin_frame();
        self.color_captures.begin_frame();
        self.animated_effects = false;
        self.postprocess.effects.history.begin_frame();
        self.postprocess.effects.clocks.begin_frame(now);
        self.postprocess.meter.begin_frame(now);
        self.postprocess.effects.images.borrow_mut().prune();
        if let Some(scene) = &mut self.scene {
            scene.environment.begin_frame();
            scene.camera_uploads.next = 0;
            scene.shadow_uploads.next = 0;
            scene.lights.reset_live(false);
            scene.uploads.mapping_busy = false;
            scene.deformations.begin_frame();
            scene.instances.begin_frame();
            scene.depth_visibility.begin_frame();
            scene.meshes.begin_frame();
            let frame = scene.meshes.frame;
            // Two physical shadow atlases can alternate across submissions.
            // Let both signatures reach the recording and replay thresholds.
            scene
                .opaque_bundles
                .retain(|bundle| frame.wrapping_sub(bundle.frame) <= RETAINED_MESH_VIEWS as u64);
            scene
                .transparent_bundles
                .retain(|bundle| frame.wrapping_sub(bundle.frame) <= 1);
        }
    }

    pub(super) fn finish_frame(&mut self, submitted: bool) {
        if !submitted {
            self.viewport_collector.clear();
        }
        if let Some(ray) = self.ray.as_mut() {
            ray.finish_frame(submitted);
        }
        self.reconstruction.finish(submitted);
        self.reflections.finish_frame(submitted);
        self.stats.reflection_cubemap_bytes = self.reflections.resident_bytes();
        self.stats.reflection_size_reductions = self.reflections.size_reductions;
        self.shadow_cameras.finish_frame(submitted);
        self.color_captures.finish_frame(submitted);
        self.extension_redraws.finish_frame(submitted);
        self.postprocess.effects.history.finish_frame(submitted);
        self.postprocess.effects.clocks.finish_frame(submitted);
        self.postprocess.meter.finish_frame(submitted);
        let images = self.postprocess.effects.images.borrow();
        self.stats.material_mip_levels_uploaded = images.mip_levels_uploaded;
        self.stats.material_block_bytes_uploaded = images.block_bytes_uploaded;
        self.stats.scene_image_uploads = images.uploads;
        self.stats.scene_capture_projection_uploads =
            self.postprocess.effects.projections.borrow().uploads;
        if let Some(scene) = &mut self.scene {
            self.stats.material_anisotropic_samplers = scene.meshes.materials.anisotropic_samplers;
            scene.instances.enforce_budget(
                self.instance_budget.unwrap_or(32 * 1024 * 1024),
                &mut self.stats,
            );
            scene.environment.finish_frame(submitted);
            scene.screen_sky.finish_frame(submitted);
            self.stats.procedural_sky_generations = scene.environment.sky_generations;
            self.stats.procedural_sky_filter_slices = scene.environment.sky_filter_slices;
            self.stats.screen_sky_dispatches = scene.screen_sky.dispatches;
            self.stats.screen_sky_texels = scene.screen_sky.texels;
            self.stats.sky_shader_pipeline_builds = scene.environment.sky_programs.pipeline_builds;
            self.stats.sky_uniform_uploads = scene.environment.sky_programs.uniform_uploads;
            self.stats.environment_horizon_prefilters = scene.environment.masked_generations;
            self.stats.custom_material_pipeline_builds = scene.pipelines.material_shader_builds();
            self.stats.scene_capture_material_bindings = scene.meshes.capture_binding_builds;
            self.stats.mesh_vertex_bytes_uploaded = scene.meshes.transfers.vertex_bytes;
            self.stats.mesh_index_bytes_uploaded = scene.meshes.transfers.index_bytes;
            self.stats.mesh_wireframe_uploads = scene.meshes.transfers.wireframe_meshes;
            self.stats.mesh_deformation_bytes_uploaded = scene.meshes.transfers.deformation_bytes;
            self.stats.indexed_mesh_uploads = scene.meshes.transfers.indexed;
            scene
                .environment
                .retain_captured_bindings(|view| self.reflections.contains_view(view));
        }
    }

    pub(super) fn animated_effects(&self) -> bool {
        self.animated_effects || self.ray.as_deref().is_some_and(ray::View::refining)
    }

    pub(crate) fn requests_path_sample(&self, owner: effect_history::Owner<'_>) -> bool {
        self.ray
            .as_ref()
            .is_some_and(|view| view.requests_sample(owner))
    }

    pub(super) fn finish_uploads(&mut self, encoder: &wgpu::CommandEncoder) {
        if let Some(scene) = &mut self.scene {
            scene.uploads.finish(encoder);
            self.stats.shared_scene_writes = scene.uploads.direct_writes;
        }
    }

    pub(super) fn discard_recorded_passes(&mut self) {
        self.take_window_display();
        if let Some(scene) = &mut self.scene {
            scene.camera_uploads = Default::default();
            scene.shadow_uploads = Default::default();
            scene.lights.reset_live(true);
            scene.triangles = Default::default();
            scene.deformations.discard_staged_morphs();
            scene.opaque_bundles.clear();
            scene.transparent_bundles.clear();
            scene.default_bindings.clear();
            if scene.uploads.staging.take().is_some() {
                scene.instances.discard_staged_uploads();
                scene.depth_visibility = Default::default();
            }
            scene.instances.cancel_visibility();
            scene.shadows.discard_recorded_layers();
            scene.occlusion.discard_recorded_maps();
            scene.environment.finish_frame(false);
            scene.screen_sky.finish_frame(false);
        }
    }

    pub(super) fn shadow_passes(&self) -> u64 {
        self.scene.as_ref().map_or(0, |scene| scene.shadows.passes)
    }

    pub(super) fn environment_uploads(&self) -> u64 {
        self.scene
            .as_ref()
            .map_or(0, |scene| scene.environment.uploads)
    }

    pub(super) fn mesh_uploads(&self) -> u64 {
        self.scene.as_ref().map_or(0, |scene| scene.meshes.uploads)
    }

    pub(super) fn skin_uploads(&self) -> u64 {
        self.scene
            .as_ref()
            .map_or(0, |scene| scene.deformations.skin_uploads)
    }

    pub(super) fn morph_uploads(&self) -> u64 {
        self.scene
            .as_ref()
            .map_or(0, |scene| scene.deformations.morph_uploads)
    }

    pub(super) fn instance_uploads(&self) -> u64 {
        self.scene
            .as_ref()
            .map_or(0, |scene| scene.instances.uploads)
    }

    pub(super) fn visit_viewport(
        &mut self,
        owner: effect_history::Owner<'_>,
        node: &Node,
        history: bool,
        animate: bool,
    ) {
        self.postprocess.effects.history.visit(owner, history);
        self.postprocess.effects.clocks.visit(owner);
        self.animated_effects |= animate;
        self.shadow_cameras
            .visit(owner, node.boolean("shadow-freeze-camera", false));
    }

    pub(super) fn prepare_program_sky(
        &mut self,
        node: &Node,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
        owner: effect_history::Owner<'_>,
    ) -> (Option<Node>, bool) {
        let scene = self.scene.get_or_insert_with(|| {
            SceneGpu::new(
                device,
                queue,
                &self.item_textures,
                (
                    self.postprocess.effects.images.clone(),
                    self.postprocess.effects.projections.clone(),
                    self.native_anisotropy,
                ),
                (self.compute_instances, self.storage_geometry),
            )
        });
        scene
            .environment
            .prepare_program((device, queue, encoder), node, owner)
    }

    pub(super) fn keep_view_capture_history(
        &mut self,
        owner: effect_history::Owner<'_>,
        node: &Node,
    ) {
        if let Some(Value::SceneCaptures(captures)) = node.properties.get("scene-captures") {
            self.color_captures.keep_effect_history(
                owner,
                captures,
                &mut self.postprocess.effects.history,
            );
        }
    }

    fn viewport_capture_plan<'a>(
        &self,
        node: &Node,
        device: &wgpu::Device,
        (size, logical, camera): ([u32; 2], [f32; 2], Option<SceneCamera>),
        captures: &'a mut PreparedCaptures,
    ) -> &'a CapturePlan {
        captures.plan.get_or_insert_with(|| {
            CapturePlan::for_view(
                node,
                (
                    device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (size, logical),
                camera,
                &BTreeSet::new(),
                (&self.sample_support, self.per_sample_shading),
            )
        })
    }

    pub(super) fn animate_view_captures(
        &self,
        node: &Node,
        device: &wgpu::Device,
        view: ([u32; 2], [f32; 2], Option<SceneCamera>),
        captures: &mut PreparedCaptures,
    ) -> bool {
        captures.animated_effects
            || self
                .viewport_capture_plan(node, device, view, captures)
                .stages
                .iter()
                .any(CaptureStage::has_effect_feedback)
    }

    pub(super) fn prepare_view_capture_extensions(
        &self,
        node: &Node,
        device: &wgpu::Device,
        view: ([u32; 2], [f32; 2], Option<SceneCamera>),
        captures: &mut PreparedCaptures,
    ) {
        if matches!(node.properties.get("scene-captures"), Some(Value::SceneCaptures(definitions))
            if definitions.values().any(|capture| !capture.render_extensions.is_empty()))
        {
            self.viewport_capture_plan(node, device, view, captures);
        }
    }

    pub(super) fn draw(
        &mut self,
        node: &Node,
        mut ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        owner: effect_history::Owner<'_>,
        camera: Option<SceneCamera>,
        (cubes, sample, mut captures): (&[ProbeCube], Option<&AaSample>, PreparedCaptures),
        (retain_display, scissor, panels): (bool, Option<[f64; 4]>, &[spatial_capture::Panel]),
    ) -> (Option<Rc<DisplayFrame>>, bool) {
        let extension_redraw = std::cell::Cell::new(false);
        self.stats.viewport_renders = self.stats.viewport_renders.saturating_add(1);
        let plan = captures.plan.take().unwrap_or_else(|| {
            CapturePlan::for_view(
                node,
                (
                    ctx.device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (ctx.size, [ctx.paint.bounds.width, ctx.paint.bounds.height]),
                camera,
                &BTreeSet::new(),
                (&self.sample_support, self.per_sample_shading),
            )
        });
        self.stats.scene_capture_feedback_edges += plan.feedback_edges;
        let internal_passes = !node.scene_internal_passes_disabled();
        self.draw_color_captures(
            node,
            CaptureContext {
                synchronize_clock: true,
                device: ctx.device,
                queue,
                encoder: &mut *ctx.encoder,
                owner,
                paint: ctx.paint,
                panels,
            },
            (internal_passes || !cubes.is_empty()).then_some(cubes),
            plan.stages,
            &mut captures.ready,
        );
        captures
            .ready
            .extend(
                item_textures::viewport_capture_requests(node).filter_map(|request| {
                    let (read, view) =
                        item_textures::published_capture_request(&self.item_textures, request)?;
                    Some((read, view.clone()))
                }),
            );
        if !internal_passes {
            self.draw_custom_pipeline(node, &mut ctx, queue, owner, camera, &captures.ready);
            return (None, false);
        }
        extensions::visit_capture_inputs(node.strings("render-extensions"), |_, read| {
            if let Some(input) = item_textures::published_capture(&self.item_textures, read) {
                captures.ready.insert(read.clone(), input.clone());
            }
        });
        let viewport_panels: Vec<_> = if spatial_capture::uses_scene_composition(node) {
            let filter = match (node.properties.get("model"), camera) {
                (Some(Value::SceneObjects(model)), Some(camera)) => {
                    Some(model.spatial_item_filter(&camera, viewport_models(node)))
                }
                _ => None,
            };
            panels
                .iter()
                .filter(|panel| {
                    camera.is_some_and(|camera| {
                        panel.layers & camera.layer_mask() != 0
                            && filter
                                .as_ref()
                                .is_none_or(|filter| filter(&panel.name, &panel.source_name))
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let prepared = self.draw_target(
            node,
            GpuPaintContext {
                encoder: &mut *ctx.encoder,
                ..ctx
            },
            queue,
            owner.path,
            camera,
            DrawTarget {
                cubes,
                captures: &captures.ready,
                panels: &viewport_panels,
                output: Destination::Viewport(&target::Viewport {
                    sample,
                    owner,
                    inline: None,
                    retain_display: retain_display
                        && !node.boolean("collision-debug", false)
                        && !node.properties.contains_key("__xr-physics-debug-lines"),
                    scissor,
                    extension_redraw: Some(&extension_redraw),
                }),
            },
        );
        let region = CaptureRegion::scissor(scissor, ctx.size);
        if node.boolean("collision-debug", false)
            && let (Some(camera), Some(Value::SceneObjects(model))) =
                (camera, node.properties.get("model"))
            && let Some(lines) = model.collision_debug_lines(camera.layer_mask())
            && let Some((lines, uploaded)) =
                self.debug_lines
                    .draw(&mut ctx, camera, lines.vertices(), region, true)
        {
            self.stats.collision_debug_draws += 1;
            self.stats.collision_debug_lines += u64::from(lines);
            self.stats.collision_debug_uploads += u64::from(uploaded);
        }
        if let (Some(camera), Some(Value::PhysicsDebugLines(lines))) =
            (camera, node.properties.get("__xr-physics-debug-lines"))
            && let Some((lines, uploaded)) =
                self.debug_lines
                    .draw(&mut ctx, camera, lines.vertices(), region, false)
        {
            self.stats.physics_debug_draws += 1;
            self.stats.physics_debug_lines += u64::from(lines);
            self.stats.physics_debug_uploads += u64::from(uploaded);
        }
        (prepared, extension_redraw.get())
    }

    fn draw_custom_pipeline(
        &mut self,
        node: &Node,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        owner: effect_history::Owner<'_>,
        camera: Option<SceneCamera>,
        captures: &CaptureViews,
    ) {
        self.stats.last_texture_size = ctx.size;
        self.stats.last_raster_size = [0; 2];
        self.stats.last_sample_count = 0;
        let settings = PostSettings::custom(node);
        let source = composite_input::capture_reads(node)
            .color
            .and_then(|read| composite_input::capture_input(&read, captures, &self.item_textures));
        let source = match source {
            Some(capture) => capture.view.clone(),
            None if settings.has_effects() => {
                self.postprocess.transparent_source(ctx.device).clone()
            }
            None => {
                drop(viewport_pass(
                    ctx.encoder,
                    ctx.target,
                    None,
                    None,
                    false,
                    (
                        Some(wgpu::Color::TRANSPARENT),
                        wgpu::LoadOp::Clear(1.0),
                        None,
                    ),
                    false,
                ));
                return;
            }
        };
        self.resolve_postprocessing(
            ctx,
            queue,
            (&source, None),
            (None, None, Some(captures), camera),
            (settings, None, None, Some(owner), false),
        );
    }

    pub(super) fn draw_inline(
        &mut self,
        node: &Node,
        ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        owner: effect_history::Owner<'_>,
        camera: SceneCamera,
        (origin, geometry, scissor): ([u32; 2], &Arc<SceneGeometry>, Option<[f64; 4]>),
    ) {
        self.stats.viewport_renders = self.stats.viewport_renders.saturating_add(1);
        self.stats.viewport_inline_renders = self.stats.viewport_inline_renders.saturating_add(1);
        self.draw_target(
            node,
            ctx,
            queue,
            owner.path,
            Some(camera),
            DrawTarget {
                cubes: &[],
                captures: &CaptureViews::default(),
                panels: &[],
                output: Destination::Viewport(&target::Viewport {
                    sample: None,
                    owner,
                    inline: Some(InlineViewport { origin, geometry }),
                    retain_display: false,
                    scissor,
                    extension_redraw: None,
                }),
            },
        );
    }

    fn draw_color_captures(
        &mut self,
        node: &Node,
        context: CaptureContext<'_>,
        cubes: Option<&[ProbeCube]>,
        stages: Vec<CaptureStage>,
        views: &mut CaptureViews,
    ) -> bool {
        if stages.is_empty() {
            return false;
        }
        let animate_effects = node.boolean("scene-effect-animate", false);
        let mut animated = false;
        let CaptureContext {
            synchronize_clock,
            device,
            queue,
            encoder,
            owner,
            paint,
            panels,
        } = context;
        let model_items = if self.item_textures.is_empty() {
            BTreeSet::new()
        } else {
            item_textures::model_item_sources(node).collect()
        };
        let particle_instances = item_textures::has_particle_instances(node);
        let static_probes = cubes.is_none();
        let cubes = cubes.unwrap_or_default();
        let cubes_stamp = cube_revisions(cubes);
        let definitions = match node.properties.get("scene-captures") {
            Some(Value::SceneCaptures(definitions)) => Some(definitions),
            _ => None,
        };
        // A feed can export colors, stencil and sampled depth through
        // separate stages. Keep their hardware depth precision consistent.
        let stencil_captures: BTreeSet<_> = stages
            .iter()
            .flat_map(|stage| stage.outputs.iter())
            .filter(|read| read.attachment == CaptureAttachment::Stencil)
            .map(|read| read.name.clone())
            .collect();
        for stage in stages {
            let target = stage.target;
            let items = &self.item_textures;
            let extensions = extensions::ViewExtensions::for_names(&stage.extensions);
            let inputs = stage.inputs(views, items, extensions.capture_reads());
            let direct_effect_input = extensions.is_empty()
                && !target.retention.enabled()
                && !target.skybox
                && stage.effects.is_some()
                && target.renderables == CaptureRenderables::None
                && stage.subpasses.is_empty()
                && target.background == Color(0)
                && !stage.has_geometry()
                && stage.composition.stencil.is_none()
                && target.pipeline_state.stencil.is_none()
                && stage.attachments() & (1 << CaptureAttachment::Stencil.index()) == 0;
            let scene = if direct_effect_input {
                Node::new("SceneView3D", None)
            } else if target.geometry {
                if !stage.draws_materials() {
                    Node::new("SceneView3D", None)
                } else {
                    geometry_scene(node)
                }
            } else {
                capture_scene(node, target, static_probes)
            };
            let Some(primary) = stage.outputs.first() else {
                continue;
            };
            let attachments = stage.attachments();
            let has_color = attachments & (1 << CaptureAttachment::Color.index()) != 0;
            let panel_filters: Vec<_> = stage
                .renderable_stages()
                .filter(|_| !panels.is_empty())
                .map(|draw| {
                    let mask = draw.camera.layer_mask();
                    let enabled = has_color
                        && draw.renderables.includes_item_2d()
                        && draw.pipeline_state.color_write_mask != 0;
                    let filter = match node.properties.get("model") {
                        Some(Value::SceneObjects(model)) if enabled => {
                            Some(model.spatial_item_filter(&draw.camera, Some(draw.models)))
                        }
                        _ => None,
                    };
                    move |panel: &spatial_capture::Panel| {
                        enabled
                            && panel.layers & mask != 0
                            && filter
                                .as_ref()
                                .is_none_or(|filter| filter(&panel.name, &panel.source_name))
                    }
                })
                .collect();
            let panel_stamps = panels
                .iter()
                .filter(|panel| panel_filters.iter().any(|filter| filter(panel)))
                .map(|panel| panel.stamp.clone())
                .collect();
            let color_format = if !has_color {
                HDR_FORMAT
            } else {
                target.color_format
            };
            let capture_owner = effect_history::Owner {
                capture: Some(primary.name.as_ref()),
                ..owner
            };
            let history = stage.has_effect_history();
            let clocked = stage.has_effect_clock();
            let advance_effect = (history || clocked) && animate_effects;
            let advance_extension = self.extension_redraws.requested(capture_owner);
            let stencil_input = stage
                .composition
                .stencil
                .as_ref()
                .and_then(|read| inputs.get(read));
            let published_stencil = stage
                .outputs
                .iter()
                .any(|read| stencil_captures.contains(&read.name));
            let uses_stencil = published_stencil
                || stencil_input.is_some()
                || target.pipeline_state.stencil.is_some()
                || stage
                    .subpasses
                    .iter()
                    .any(|stage| stage.pipeline_state.stencil.is_some());
            let depth_format = target.hardware_depth_format(uses_stencil);
            let uses_stencil = depth_format.has_stencil_aspect();
            let samples = if !extensions.is_empty()
                || published_stencil && target.retention.depth_stencil
                || (published_stencil || stencil_input.is_some() || target.sampled_depth)
                    && !self.per_sample_shading
            {
                multisampling::SampleCount::Single
            } else if target.sampled_depth {
                color_capture::geometry_samples(
                    &device.limits(),
                    &self.sample_support,
                    depth_format,
                    target,
                    attachments,
                )
            } else if !stage.has_geometry() {
                self.sample_support.select_capture(
                    target.requested_samples,
                    color_format,
                    depth_format,
                    node.boolean("order-independent-transparency", false)
                        && stage
                            .renderable_stages()
                            .any(|draw| draw.renderables.includes(true)),
                )
            } else {
                multisampling::SampleCount::Single
            };
            let work = self.color_captures.prepare(
                (device, encoder),
                owner,
                primary.name.as_ref(),
                CaptureInput {
                    camera: target.raster_camera(),
                    scene: scene.clone(),
                    size: target.size,
                    color_format,
                    mipmaps: target.mipmaps,
                    material_data_formats: std::array::from_fn(|index| {
                        if attachments & (1 << MATERIAL_DATA_ATTACHMENTS[index].index()) != 0 {
                            target.material_data_formats[index]
                        } else {
                            HDR_FORMAT
                        }
                    }),
                    cubes: if target.geometry || direct_effect_input {
                        Vec::new()
                    } else {
                        cubes_stamp.clone()
                    },
                    dependencies: inputs
                        .iter()
                        .map(|(read, capture)| {
                            (read.clone(), capture.revision, capture.output_name.clone())
                        })
                        .collect(),
                    attachments,
                    sampled_depth: target.sampled_depth,
                    composition: stage.composition.clone(),
                    subpasses: stage.subpasses.clone(),
                    shader_constants: stage.shader_constants.clone(),
                    models: stage.models.clone(),
                    attachment_blends: stage.attachment_blends.clone(),
                    renderables: target.renderables,
                    override_material: stage.override_material.clone(),
                    items: stage.item_versions(items, &model_items, particle_instances),
                    augments: stage.augments.clone(),
                    effects: stage.effects.clone(),
                    effect_revision: (history || clocked).then_some(owner.revision),
                    panels: panel_stamps,
                    extension_versions: extensions.versions(),
                    extension_revision: stage.extension_revision,
                    pipeline_state: target.pipeline_state,
                    region: target.region,
                    depth_clear: target.depth_clear,
                    stencil_clear: target.stencil_clear,
                    retention: target.retention,
                    depth_format,
                    samples,
                },
                advance_effect || advance_extension || synchronize_clock && clocked,
            );
            if attachments & (1 << CaptureAttachment::Color.index()) != 0
                && (history || work.render)
            {
                self.postprocess
                    .effects
                    .history
                    .visit(capture_owner, history);
            }
            if has_color && clocked {
                self.postprocess.effects.clocks.visit(capture_owner);
            }
            animated |= advance_effect;
            self.stats.scene_capture_bytes_allocated += work.allocated_bytes;
            if work.render {
                let output_view = if target.geometry {
                    let Some(primary) = &work.views[primary.attachment.index()] else {
                        continue;
                    };
                    primary.render_view().clone()
                } else {
                    work.views[CaptureAttachment::Color.index()]
                        .as_ref()
                        .map_or_else(
                            || self.stencil_buffers.color(device, target.size),
                            |target| target.render_view().clone(),
                        )
                };
                let stencil_output = work.views[CaptureAttachment::Stencil.index()].as_ref();
                let stencil = uses_stencil.then(|| {
                    let (pass, copied) = self.stencil_buffers.prepare(
                        (device, encoder),
                        (target.size, samples.get()),
                        stencil_output
                            .map(|output| &output.view)
                            .or(work.retained_depth.as_ref()),
                        stencil_input.map(|input| &input.view),
                        (
                            target.stencil_clear,
                            target.pipeline_state,
                            work.loads.depth_stencil,
                        ),
                        !stage.subpasses.is_empty()
                            || stencil_input.is_some_and(|source| source.retains_hardware_depth),
                    );
                    self.stats.scene_capture_stencil_copies +=
                        u64::from(copied != StencilCopy::None);
                    self.stats.scene_capture_stencil_gpu_copies +=
                        u64::from(copied == StencilCopy::Gpu);
                    self.stats.scene_capture_stencil_reuses += u64::from(pass.read_only);
                    pass
                });
                let mut path = owner.path.to_vec();
                path.extend([usize::MAX, work.slot]);
                let depth_output = work.views[CaptureAttachment::Depth.index()].as_ref();
                let sampled = target.sampled_depth && samples.multisampled();
                let sampled_mask = if sampled {
                    color_capture::sampled_geometry_mask(attachments)
                } else {
                    0
                };
                let geometry_samples = std::array::from_fn(|index| {
                    (sampled_mask & (1 << index) != 0).then(|| {
                        let attachment = CaptureAttachment::ALL[index];
                        work.retained_geometry_samples[index]
                            .clone()
                            .unwrap_or_else(|| {
                                Attachment::get(
                                    &mut self.capture_msaa_geometry[index],
                                    device,
                                    target.size,
                                    color_capture::geometry_format(
                                        attachment,
                                        target.material_data_formats,
                                    ),
                                    samples.get(),
                                    true,
                                )
                                .clone()
                            })
                    })
                });
                let geometry_view = |attachment: CaptureAttachment| {
                    let index = attachment.index();
                    geometry_samples[index]
                        .as_ref()
                        .or_else(|| work.views[index].as_ref().map(|capture| &capture.view))
                };
                let geometry = stage.has_geometry().then(|| NamedGeometry {
                    views: NAMED_GEOMETRY_ATTACHMENTS.map(geometry_view),
                    data: MATERIAL_DATA_ATTACHMENTS.map(geometry_view),
                    mask: attachments | sampled_mask,
                    combined: !target.geometry,
                    sampled,
                });
                let need_input_draw = !direct_effect_input;
                let target_view = if let Some(retained) = work.retained_effect_input {
                    retained
                } else if need_input_draw && stage.effects.is_some() {
                    Attachment::get(
                        &mut self.capture_effect_input,
                        device,
                        target.size,
                        output_view.texture().format(),
                        1,
                        true,
                    )
                    .clone()
                } else {
                    output_view.clone()
                };
                if need_input_draw {
                    if has_color {
                        self.stats.last_capture_sample_count = samples.get();
                        self.stats.scene_capture_msaa_passes += u64::from(samples.multisampled());
                    }
                    let msaa_color = ((has_color || geometry.is_none()) && samples.multisampled())
                        .then(|| {
                            Attachment::get(
                                &mut self.capture_msaa_color,
                                device,
                                target.size,
                                color_format,
                                samples.get(),
                                true,
                            )
                            .clone()
                        });
                    let reload_samples = std::cell::Cell::new(work.loads.color);
                    let redraw = std::cell::Cell::new(false);
                    let discard_after = if target.discard_depth_stencil
                        && !target.retention.depth_stencil
                        && stencil_output.is_none()
                        && stencil.as_ref().is_none_or(|pass| !pass.read_only)
                        && extensions.is_empty()
                    {
                        Some(stage.subpasses.len())
                    } else {
                        None
                    };
                    let shared_depth = (target.retention.depth_stencil
                        || !stage.subpasses.is_empty())
                    .then(|| {
                        stencil
                            .as_ref()
                            .map(|stencil| stencil.view.clone())
                            .or(work.retained_depth)
                            .unwrap_or_else(|| {
                                Attachment::get(
                                    &mut self.capture_stage_depth,
                                    device,
                                    target.size,
                                    depth_format,
                                    samples.get(),
                                    true,
                                )
                                .clone()
                            })
                    });
                    for (index, draw) in stage.renderable_stages().enumerate() {
                        let first = index == 0;
                        // Clear all outputs in the first pass. A later color
                        // stage can test shared depth without writing geometry.
                        let draw_geometry = geometry.filter(|named| {
                            !named.combined
                                || first
                                || (draw.renderables != CaptureRenderables::Skybox
                                    && draw.pipeline_state.depth_write != Some(false))
                        });
                        let stage_panels =
                            panel_filters.get(index).map_or_else(Vec::new, |select| {
                                panels.iter().filter(|panel| select(panel)).collect()
                            });
                        let shared = shared_depth.as_ref().map(|depth| SharedCaptureStage {
                            depth,
                            load: !first,
                        });
                        let stencil = stencil
                            .as_ref()
                            .map(|stencil| stencil.with_reference(draw.pipeline_state));
                        self.draw_target(
                            &scene,
                            GpuPaintContext {
                                paint,
                                device,
                                encoder: &mut *encoder,
                                target: &target_view,
                                size: target.size,
                                format: target_view.texture().format(),
                            },
                            queue,
                            &path,
                            Some(draw.camera),
                            DrawTarget {
                                cubes,
                                captures: &inputs,
                                panels: &stage_panels,
                                output: Destination::ColorCapture(&target::ColorCapture {
                                    geometry: draw_geometry,
                                    renderables: draw.renderables,
                                    models: draw.models,
                                    override_material: draw.material,
                                    augment: draw.augment,
                                    shader_constants: draw.shader_constants,
                                    pipeline_state: draw.pipeline_state,
                                    region: target.region,
                                    depth_clear: target.depth_clear,
                                    depth_format,
                                    stencil: stencil.as_ref(),
                                    composite: first
                                        .then(|| {
                                            CompositeInput::from_reads(
                                                &stage.composition,
                                                target.raster_camera(),
                                                &inputs,
                                            )
                                        })
                                        .flatten(),
                                    extension: (first && !extensions.is_empty()).then_some(
                                        CaptureExtension {
                                            extensions: &extensions,
                                            owner: capture_owner,
                                            revision: stage.extension_revision,
                                            redraw: &redraw,
                                        },
                                    ),
                                    shared,
                                    samples,
                                    multisample: msaa_color.as_ref().map(|color| {
                                        CaptureMultisample {
                                            color,
                                            samples,
                                            reload: &reload_samples,
                                            keep_samples: index < stage.subpasses.len(),
                                        }
                                    }),
                                    loads: work.loads,
                                    discard_depth_stencil: discard_after == Some(index),
                                    attachment_blends: draw_geometry
                                        .is_some()
                                        .then_some(draw.attachment_blends)
                                        .filter(|blends| !blends.is_empty()),
                                }),
                            },
                        );
                        if !first {
                            self.stats.scene_capture_subpasses += 1;
                        }
                    }
                    if redraw.get() {
                        self.extension_redraws.request(capture_owner, node);
                    }
                }
                if depth_output.is_some() {
                    self.stats.last_capture_depth_sample_count = samples.get();
                    self.stats.scene_capture_depth_resolves += u64::from(sampled);
                }
                if sampled {
                    self.capture_geometry_resolve.record(
                        device,
                        encoder,
                        &geometry_samples,
                        &work.views,
                        target.camera.reverse_depth(),
                    );
                }
                if let Some(effects) = &stage.effects {
                    let source = if need_input_draw {
                        &target_view
                    } else if let Some(input) = stage
                        .composition
                        .color
                        .as_ref()
                        .and_then(|read| inputs.get(read))
                    {
                        &input.view
                    } else {
                        self.postprocess.transparent_source(device)
                    }
                    .clone();
                    let (work, resolved) = self.postprocess.capture_effects(
                        &mut GpuPaintContext {
                            paint,
                            device,
                            encoder: &mut *encoder,
                            target: &output_view,
                            size: target.size,
                            format: output_view.texture().format(),
                        },
                        &source,
                        target.raster_camera(),
                        effects,
                        capture_owner,
                        (queue, &self.item_textures, Some(&inputs)),
                    );
                    self.stats.scene_capture_effect_passes += work.passes;
                    self.stats.scene_capture_effect_resolves += u64::from(resolved);
                    self.stats.custom_effect_passes += work.passes;
                    self.stats.custom_effect_pipelines += work.pipelines;
                    self.stats.custom_effect_pixels += work.pixels;
                    self.stats.custom_effect_target_allocations += work.allocations;
                    self.stats.custom_effect_history_allocations += work.history_allocations;
                    self.stats.custom_effect_bytes_allocated += work.allocated_bytes;
                }
                if let Some(levels) = work.views[CaptureAttachment::Color.index()]
                    .as_ref()
                    .and_then(|color| color.mip_views.as_deref())
                {
                    self.postprocess.area_filter(device).resolve_mips(
                        device,
                        encoder,
                        levels,
                        target.size,
                        color_format,
                    );
                    self.stats.scene_capture_mip_passes += (levels.len() - 1) as u64;
                }
                self.stats.scene_capture_passes += 1;
                self.stats.scene_capture_mrt_passes +=
                    u64::from(!target.geometry && geometry.is_some());
            }
            let outputs = work.views.iter().flatten().count();
            self.stats.scene_capture_reuses +=
                (stage.outputs.len() - outputs * usize::from(work.render)) as u64;
            drop(panel_filters);
            for output in stage.outputs {
                if let Some(view) = &work.views[output.attachment.index()] {
                    let mut view = view.clone();
                    view.output_name = definitions
                        .and_then(|definitions| definitions.get(output.name.as_ref()))
                        .and_then(|capture| capture.output_name(output.attachment))
                        .cloned();
                    views.insert(output, view);
                }
            }
        }
        self.animated_effects |= animated;
        animated
    }

    pub(super) fn prepare_capture_exports(
        &mut self,
        node: &Node,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
        (owner, size, camera, paint): (
            effect_history::Owner<'_>,
            [u32; 2],
            Option<SceneCamera>,
            crate::PaintContext<'_>,
        ),
        reflections: &mut ReflectionFrame,
        (additional, panels): (&BTreeSet<CaptureRead>, &[spatial_capture::Panel]),
    ) -> CaptureViews {
        let captures = &mut reflections.captures;
        let mut plan = captures.plan.take().unwrap_or_else(|| {
            CapturePlan::for_view(
                node,
                (
                    device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (size, [paint.bounds.width, paint.bounds.height]),
                camera,
                additional,
                (&self.sample_support, self.per_sample_shading),
            )
        });
        let stages = plan.take_dependencies(additional);
        captures.record_extensions(&stages);
        captures.animated_effects |= self.draw_color_captures(
            node,
            CaptureContext {
                synchronize_clock: false,
                device,
                queue,
                encoder,
                owner,
                paint,
                panels,
            },
            (!node.scene_internal_passes_disabled() || !reflections.cubes.is_empty())
                .then_some(reflections.cubes.as_slice()),
            stages,
            &mut captures.ready,
        );
        captures.plan = Some(plan);
        additional
            .iter()
            .filter_map(|read| Some((read.clone(), captures.ready.get(read)?.clone())))
            .collect()
    }

    pub(super) fn capture_reflections(
        &mut self,
        node: &Node,
        (device, queue, encoder): (&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder),
        (owner, texture_size): (effect_history::Owner<'_>, [u32; 2]),
        camera: Option<SceneCamera>,
        paint: crate::PaintContext<'_>,
        (additional, panels): (&BTreeSet<CaptureRead>, &[spatial_capture::Panel]),
    ) -> ReflectionFrame {
        let path = owner.path;
        let Some(Value::SceneObjects(model)) = node.properties.get("model") else {
            return ReflectionFrame::default();
        };
        if !model.has_spatial_reflections() && !has_scene_reflections(node) {
            return ReflectionFrame::default();
        }
        let plan_for = |requested| {
            CapturePlan::for_view(
                node,
                (
                    device,
                    self.postprocess.effects.formats,
                    &self.item_textures,
                ),
                (texture_size, [paint.bounds.width, paint.bounds.height]),
                camera,
                requested,
                (&self.sample_support, self.per_sample_shading),
            )
        };
        let definitions = match node.properties.get("scene-captures") {
            Some(Value::SceneCaptures(definitions)) if !definitions.is_empty() => Some(definitions),
            _ => None,
        };
        let mut plan = definitions.map(|_| plan_for(additional));
        let scene = self.scene.get_or_insert_with(|| {
            SceneGpu::new(
                device,
                queue,
                &self.item_textures,
                (
                    self.postprocess.effects.images.clone(),
                    self.postprocess.effects.projections.clone(),
                    self.native_anisotropy,
                ),
                (self.compute_instances, self.storage_geometry),
            )
        });
        let fade = xrack_runtime::scene3d::SceneLodFade::from_node(node);
        let mut jobs = BTreeMap::new();
        let mut collect = |camera: SceneCamera, material, renderables, models: &CaptureModels| {
            let layers = camera.layer_mask();
            let geometry = model.render_geometry(&camera, fade);
            let Some(probes) =
                viewport_reflections(node, Some(model), Some(&geometry), layers, true)
            else {
                return;
            };
            if !probes
                .iter()
                .any(|probe| matches!(probe.source, ReflectionSource::Scene(_)))
            {
                return;
            }
            let geometry = geometry.for_capture(model, layers, renderables, material, models);
            let Some(slots) = scene
                .environment
                .assignments(&probes, geometry.objects(), layers)
            else {
                return;
            };
            let visible = geometry.distance_visibility(camera.eye_position());
            let used = slots
                .iter()
                .enumerate()
                .filter(|&(index, _)| {
                    visible
                        .as_ref()
                        .is_none_or(|mask| mask.contains(index as u32))
                })
                .fold(0u16, |mask, (_, &slot)| mask | (1 << slot));
            for (index, probe) in probes.iter().enumerate() {
                if used & (1 << (index + 1)) != 0
                    && let ReflectionSource::Scene(capture) = probe.source
                {
                    jobs.entry((probe.capture_id(), probe.layers & layers))
                        .or_insert_with(|| (probe.clone(), capture));
                }
            }
        };
        if let Some(camera) = camera.filter(|_| !node.scene_internal_passes_disabled()) {
            let all_models = CaptureModels::default();
            collect(
                camera,
                None,
                CaptureRenderables::All,
                viewport_models(node).unwrap_or(&all_models),
            );
        }
        if let Some(plan) = &plan {
            for stage in &plan.stages {
                if !stage.target.geometry
                    && stage.draws_materials()
                    && stage.attachments() & (1 << CaptureAttachment::Color.index()) != 0
                {
                    for draw in stage.renderable_stages() {
                        if draw.renderables.includes_3d() {
                            collect(draw.camera, draw.material, draw.renderables, draw.models);
                        }
                    }
                }
            }
        }
        let mut captures = PreparedCaptures::default();
        if jobs.is_empty() {
            self.reflections.idle_view(owner);
            captures.plan = plan;
            return ReflectionFrame {
                captures,
                ..ReflectionFrame::default()
            };
        }
        let has_items = !self.item_textures.is_empty();
        let mut feed_names = Vec::with_capacity(jobs.len());
        let mut item_inputs = Vec::with_capacity(jobs.len());
        let mut panel_inputs = Vec::with_capacity(jobs.len());
        let mut sources = Vec::with_capacity(jobs.len());
        let jobs: Vec<_> = jobs.into_iter().collect();
        for ((index, layers), (probe, capture)) in &jobs {
            let (layers, capture) = (*layers, *capture);
            let filter = match node.properties.get("model") {
                Some(Value::SceneObjects(model)) if !panels.is_empty() => {
                    SceneCamera::reflection_face(probe.position, 0, layers)
                        .map(|camera| model.spatial_item_filter(&camera, None))
                }
                _ => None,
            };
            let probe_panels: spatial_capture::Panels = panels
                .iter()
                .filter(|panel| {
                    panel.layers & layers != 0
                        && filter
                            .as_ref()
                            .is_none_or(|filter| filter(&panel.name, &panel.source_name))
                })
                .cloned()
                .collect();
            let source = capture_node(node, layers, probe, !probe_panels.is_empty());
            panel_inputs.push(probe_panels);
            let mut feeds = BTreeSet::new();
            let mut item_names = BTreeSet::new();
            if !source.solid
                && (plan.is_some() || has_items)
                && !self
                    .reflections
                    .first_frame_ready((owner, index, layers), probe, capture)
                && let Some(face) = SceneCamera::reflection_face(probe.position, 0, layers)
            {
                // All cubemap faces share the same inputs and unmodified mesh LOD.
                feeds = material_sources(
                    &source.node,
                    Some(model),
                    device,
                    face,
                    (CaptureRenderables::All, false),
                    MaterialSourceModels::Reflection,
                    has_items.then_some(&mut item_names),
                )
                .iter()
                .filter_map(|read| {
                    if item_textures::is_published_request(read) {
                        Some(item_textures::published_capture_request(&self.item_textures, read)?.0)
                    } else {
                        read.builtin_read()
                            .filter(|read| read.attachment != CaptureAttachment::Stencil)
                            .or_else(|| read.resolve_sampled(definitions?))
                    }
                })
                .collect();
            }
            feed_names.push(feeds);
            item_inputs.push(
                item_names
                    .into_iter()
                    .filter_map(|name| {
                        let view = self.item_textures.get(&name)?.clone();
                        Some((name, view))
                    })
                    .collect(),
            );
            sources.push(source);
        }
        let roots: BTreeSet<_> = feed_names.iter().flatten().cloned().collect();
        if !roots.is_empty() {
            let requested: BTreeSet<_> = roots.union(additional).cloned().collect();
            let mut prepared = plan_for(&requested);
            let upstream = prepared.take_dependencies(&roots);
            captures.record_extensions(&upstream);
            // Render dependencies first without scene-derived reflections so
            // they cannot feed back into the cubemaps that consume them.
            captures.animated_effects |= self.draw_color_captures(
                node,
                CaptureContext {
                    synchronize_clock: false,
                    device,
                    queue,
                    encoder: &mut *encoder,
                    owner,
                    paint,
                    panels,
                },
                None,
                upstream,
                &mut captures.ready,
            );
            plan = Some(prepared);
        }
        captures.plan = plan;
        let mut reflections = std::mem::take(&mut self.reflections);
        let mut budget = reflections.frame_budget(owner, ProbeBudget::from_node(node));
        let mut order: Vec<_> = (0..jobs.len()).collect();
        if budget.limited() {
            order.sort_by_key(|&job| {
                let ((index, layers), _) = &jobs[job];
                (reflections.last_work((owner, index, *layers)), job)
            });
        }
        let mut needs_redraw = false;
        let mut pending = Vec::new();
        let mut cubes = Vec::with_capacity(jobs.len());
        for job in order {
            let ((index, layers), (probe, capture)) = &jobs[job];
            let layers = *layers;
            let feeds: CaptureViews = feed_names[job]
                .iter()
                .filter_map(|name| {
                    let view = captures
                        .ready
                        .get(name)
                        .or_else(|| item_textures::published_capture(&self.item_textures, name))?;
                    Some((name.clone(), view.clone()))
                })
                .collect();
            let prepared = reflections.prepare(
                (device, |retired: &wgpu::TextureView| {
                    if let Some(scene) = &mut self.scene {
                        scene
                            .environment
                            .retain_captured_bindings(|view| view != retired);
                    }
                }),
                reflection_capture::ProbeInputs {
                    scene: &sources[job],
                    feeds: &feeds,
                    items: &item_inputs[job],
                    panels: &panel_inputs[job],
                },
                (owner, index, layers),
                probe,
                *capture,
                &mut budget,
            );
            needs_redraw |= prepared.needs_redraw;
            if budget.tracks_window_work() && !prepared.pending.is_empty() {
                budget.note_pending_work(&prepared.pending);
                pending.push(prepared.pending);
            }
            if let Some(step) = prepared.step {
                if !step.faces.is_empty() {
                    self.stats.reflection_last_face_size = step.cube.size();
                }
                let particle_camera = (!step.faces.is_empty())
                    .then(|| step.camera(0, layers))
                    .flatten();
                let lod = particle_camera.as_ref().and_then(|camera| {
                    match step.scene.properties.get("model") {
                        Some(Value::SceneObjects(model)) if model.has_subtree_lods() => {
                            Some(model.render_geometry(
                                camera,
                                xrack_runtime::scene3d::SceneLodFade::from_node(&step.scene),
                            ))
                        }
                        _ => None,
                    }
                });
                let particle_draw = particle_camera
                    .as_ref()
                    .and_then(|camera| ParticleDraw::sample(&step.scene, camera, lod.as_deref()));
                let mut particle_batches =
                    particle_draw
                        .as_ref()
                        .zip(particle_camera)
                        .map(|(draw, camera)| {
                            let weighted = draw.has_model_transparency()
                                || step.scene.boolean("order-independent-transparency", false);
                            let batches = self.particles.prepare(
                                draw,
                                (device, queue, encoder),
                                (camera.layer_mask(), None, lod.as_deref()),
                                (weighted, step.scene.boolean("shadows", false)),
                            );
                            self.stats.particle_reflection_instances += batches
                                .models
                                .iter()
                                .map(|batch| u64::from(batch.count))
                                .sum::<u64>();
                            self.stats.particle_reflection_sprite_batches +=
                                (batches.direct.len() + batches.weighted.len()) as u64;
                            (
                                self.stats.particle_trail_dispatches,
                                self.stats.particle_trail_allocations,
                            ) = self.particles.trail_work();
                            batches
                        });
                let empty = CaptureViews::new();
                let face_inputs = if let Some(frozen) = &step.frozen_inputs {
                    &frozen.feeds.views
                } else if step.use_feeds {
                    &feeds
                } else {
                    &empty
                };
                let panels: Vec<_> = step.panels.iter().collect();
                for face in step.faces.clone() {
                    let face_view = step.cube.face(face);
                    let face_camera = step.camera(face as usize, layers);
                    let view =
                        face_camera
                            .zip(particle_batches.as_mut())
                            .and_then(|(camera, batches)| {
                                let weight = if batches.weighted.is_empty() {
                                    0.0
                                } else {
                                    transparency_weight_scale(&camera)
                                };
                                self.particles.reflection_view(
                                    (device, encoder),
                                    batches,
                                    camera,
                                    weight,
                                )
                            });
                    if view.is_some()
                        && let Some(batches) = &particle_batches
                    {
                        self.stats.particle_reflection_sprite_draws +=
                            (batches.direct.len() + batches.weighted.len()) as u64;
                    }
                    self.stats.particle_sort_dispatches = self.particles.sort_dispatches();
                    self.stats.particle_view_uploads = self.particles.view_uploads();
                    self.stats.particle_lighting_uploads = self.particles.lighting_uploads();
                    let face_particles = particle_draw.as_ref().zip(particle_batches.as_ref()).map(
                        |(draw, batches)| ReflectionParticles {
                            draw,
                            batches,
                            view: view.as_ref(),
                        },
                    );
                    let size = [step.cube.size(); 2];
                    self.draw_target(
                        &step.scene,
                        GpuPaintContext {
                            paint,
                            device,
                            encoder: &mut *encoder,
                            target: face_view,
                            size,
                            format: HDR_FORMAT,
                        },
                        queue,
                        path,
                        face_camera,
                        DrawTarget {
                            cubes: &[],
                            captures: face_inputs,
                            panels: &panels,
                            output: Destination::Reflection {
                                particles: face_particles,
                                items: step.frozen_inputs.as_ref().map(|frozen| &frozen.items),
                            },
                        },
                    );
                }
                let passes = reflections.prefilter(device, encoder, &step);
                self.stats.reflection_cubemap_updates = self
                    .stats
                    .reflection_cubemap_updates
                    .saturating_add(u64::from(step.complete));
                self.stats.reflection_capture_faces = self
                    .stats
                    .reflection_capture_faces
                    .saturating_add(step.faces.len() as u64);
                self.stats.reflection_capture_texels = self
                    .stats
                    .reflection_capture_texels
                    .saturating_add(step.capture_texels);
                self.stats.reflection_prefilter_passes = self
                    .stats
                    .reflection_prefilter_passes
                    .saturating_add(passes);
                self.stats.reflection_prefilter_texels = self
                    .stats
                    .reflection_prefilter_texels
                    .saturating_add(step.filter_texels);
            }
            if let Some(cube) = prepared.output {
                cubes.push(ProbeCube {
                    key: (index.clone(), layers),
                    cube,
                });
            }
        }
        cubes.sort_unstable_by(|left, right| left.key.cmp(&right.key));
        reflections.store_budget(owner, budget, &pending);
        self.reflections = reflections;
        ReflectionFrame {
            cubes,
            needs_redraw,
            captures,
        }
    }

    fn resolve_postprocessing(
        &mut self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        source: (&wgpu::TextureView, Option<[u32; 2]>),
        (depth, surface, captures, camera): (
            Option<&FocusDepth>,
            Option<&EffectSurface>,
            Option<&CaptureViews>,
            Option<SceneCamera>,
        ),
        (settings, sample, motion, owner, retain_display): (
            PostSettings<'_>,
            Option<&AaSample>,
            Option<&MotionInputs>,
            Option<effect_history::Owner<'_>>,
            bool,
        ),
    ) -> Option<Rc<DisplayFrame>> {
        let (work, prepared) = self.postprocess.resolve(
            ctx,
            (queue, &self.item_textures, captures),
            source,
            (depth, surface, camera),
            (&settings, sample, motion, owner, retain_display),
            self.screen_lighting.take_finished(),
        );
        self.stats.progressive_aa_samples = self
            .stats
            .progressive_aa_samples
            .saturating_add(u64::from(matches!(sample, Some(AaSample::Progressive(_)))));
        self.stats.temporal_aa_samples = self
            .stats
            .temporal_aa_samples
            .saturating_add(u64::from(matches!(sample, Some(AaSample::Temporal(_)))));
        if let Some(AaSample::Temporal(sample)) = sample {
            self.stats.temporal_aa_blends = self.stats.temporal_aa_blends.saturating_add(
                u64::from(sample.motion.is_none() && sample.previous.is_some()),
            );
            self.stats.temporal_reprojections = self
                .stats
                .temporal_reprojections
                .saturating_add(u64::from(motion.is_some() && sample.previous.is_some()));
        }
        if let Some(raster_size) = source.1.filter(|&size| size != ctx.size) {
            self.stats.supersample_resolves = self.stats.supersample_resolves.saturating_add(1);
            self.stats.supersample_pixels = self
                .stats
                .supersample_pixels
                .saturating_add(raster_size.into_iter().map(u64::from).product());
        }
        self.record_display_work(&settings, &work);
        self.stats.custom_effect_passes = self
            .stats
            .custom_effect_passes
            .saturating_add(work.custom_effect_passes);
        self.stats.custom_effect_pipelines = self
            .stats
            .custom_effect_pipelines
            .saturating_add(work.custom_effect_pipelines);
        self.stats.custom_effect_pixels = self
            .stats
            .custom_effect_pixels
            .saturating_add(work.custom_effect_pixels);
        self.stats.custom_effect_target_allocations = self
            .stats
            .custom_effect_target_allocations
            .saturating_add(work.custom_effect_target_allocations);
        self.stats.custom_effect_history_allocations = self
            .stats
            .custom_effect_history_allocations
            .saturating_add(work.custom_effect_history_allocations);
        self.stats.custom_effect_bytes_allocated = self
            .stats
            .custom_effect_bytes_allocated
            .saturating_add(work.custom_effect_bytes_allocated);
        self.stats.bloom_passes = self.stats.bloom_passes.saturating_add(work.bloom_passes);
        self.stats.bloom_tile_savings += work.bloom_tile_savings;
        self.stats.bloom_pixels = self.stats.bloom_pixels.saturating_add(work.bloom_pixels);
        self.stats.bloom_target_allocations = self
            .stats
            .bloom_target_allocations
            .saturating_add(work.bloom_target_allocations);
        if work.focus_filtered_pixels != 0 {
            self.stats.depth_of_field_passes = self.stats.depth_of_field_passes.saturating_add(3);
            self.stats.depth_of_field_pixels = self
                .stats
                .depth_of_field_pixels
                .saturating_add(work.focus_filtered_pixels);
        }
        prepared
    }

    pub(super) fn reprocess_display(
        &mut self,
        node: &Node,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        frame: &DisplayFrame,
    ) -> Option<Rc<DisplayFrame>> {
        let settings = PostSettings::for_retained(node, frame);
        let (work, prepared) = self
            .postprocess
            .reprocess_display(ctx, queue, frame, &settings);
        self.record_display_work(&settings, &work);
        self.stats.display_input_cache_hits += 1;
        prepared
    }

    fn record_display_work(&mut self, settings: &PostSettings<'_>, work: &PostStats) {
        self.stats.lens_flare_passes += work.flare.passes;
        self.stats.lens_flare_pixels += work.flare.pixels;
        self.stats.lens_flare_highlight_passes += work.flare.highlight_passes;
        self.stats.lens_flare_tile_savings += work.flare.highlight_tile_savings;
        self.stats.lens_flare_shared_highlights += work.flare.shared_highlights;
        self.stats.lens_flare_image_uploads += work.flare.uploads;
        self.stats.lens_flare_target_allocations += work.flare.allocations;
        self.stats.fxaa_passes += work.fxaa_passes;
        self.stats.fxaa_pixels += work.fxaa_pixels;
        self.stats.fxaa_input_allocations += work.fxaa_input_allocations;
        self.stats.hdr_resolves = self
            .stats
            .hdr_resolves
            .saturating_add(u64::from(settings.hdr));
        self.stats.color_adjustment_resolves = self
            .stats
            .color_adjustment_resolves
            .saturating_add(u64::from(settings.has_adjustments()));
        self.stats.fused_display_resolves += work.fused_display;
        self.stats.display_resolves = self
            .stats
            .display_resolves
            .saturating_add(work.display_resolves);
        self.stats.display_pipeline_builds = self
            .stats
            .display_pipeline_builds
            .saturating_add(work.display_pipeline_builds);
        self.stats.alpha_composite_resolves = self
            .stats
            .alpha_composite_resolves
            .saturating_add(u64::from(settings.composites_alpha()));
        self.stats.lut_resolves = self.stats.lut_resolves.saturating_add(work.lut_resolves);
        self.stats.lut_uploads = self.stats.lut_uploads.saturating_add(work.lut_uploads);
    }
}

struct MeshColorDraws<'a> {
    triangles: Option<&'a render_world::triangles::Draws>,
    set: &'a InstanceSet,
    objects: &'a [SceneObject],
    visibility: &'a SceneVisibility,
    geometry: GeometryBindings<'a>,
    plan: Option<&'a ColorPlan>,
    region: CaptureRegion,
    inline_rect: Option<([u32; 2], [u32; 2])>,
    point_extent: [u32; 2],
    material_override: Option<&'a GpuReplayMaterial>,
}

impl MeshColorDraws<'_> {
    fn replays(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        (output, requests, globals): (
            ColorOutput<'_>,
            &[(&extensions::ExtensionMeshDraw, Option<Arc<ColorPlan>>)],
            &wgpu::BindGroup,
        ),
        shading: (ColorEnvironments<'_>, Option<&LightmapBindings<'_>>),
    ) {
        for (request, plan) in requests {
            let material = request
                .material
                .as_ref()
                .map(|material| meshes.replay_material(device, queue, material));
            let replay = MeshColorDraws {
                triangles: None,
                visibility: &request.visibility,
                plan: plan.as_deref(),
                material_override: material.as_deref(),
                ..*self
            };
            pass.set_blend_constant(
                request
                    .state
                    .blend_constant
                    .map_or(wgpu::Color::TRANSPARENT, gpu_blend_constant),
            );
            pass.set_bind_group(0, globals, &[]);
            replay.batches(
                (meshes, pipelines),
                (device, queue),
                pass,
                stats,
                (
                    ColorOutput {
                        pipeline_state: request.state,
                        renderables: CaptureRenderables::Opaque,
                        ..output
                    },
                    None,
                ),
                shading,
            );
        }
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(2, shading.0.fallback, &[]);
    }

    fn bind_instances(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        active: &mut Option<(bool, u32)>,
        draw: &instances::ColorDraw,
    ) {
        let indirect = self.plan.is_some_and(|plan| plan.indirect.is_some());
        let indirect = indirect && (draw.compacted || !instances::batch_materials());
        let offset = if indirect {
            draw.instances.start
        } else if draw.compacted {
            0
        } else {
            self.geometry.offset(draw.instances.start)
        };
        let state = (draw.compacted, offset);
        if *active == Some(state) {
            return;
        }
        if draw.compacted
            && let Some(plan) = self.plan
            && let Some(instances) = &plan.compact
        {
            let data = plan
                .compact_data
                .as_ref()
                .map_or(self.geometry.zero_data, |data| &data.buffer);
            if plan.indirect.is_some() {
                pass.set_vertex_buffer(1, instances.slice(u64::from(offset) * INSTANCE_STRIDE..));
                pass.set_vertex_buffer(4, data.slice(..));
            } else {
                deform::bind_instance_streams(pass, instances, data);
            }
        } else {
            self.geometry.bind_instances(pass, offset);
        }
        *active = Some(state);
    }

    fn depth_prepass(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut DepthPipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        camera: &wgpu::Buffer,
        (stage, load): (DepthPass, wgpu::LoadOp<f32>),
    ) -> (u64, u64) {
        let globals = pipelines.camera_group(device, camera, self.point_extent);
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack 3D depth prepass"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: target,
                    depth_ops: Some(wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            },
        );
        if let Some((origin, size)) = self.inline_rect {
            set_inline_rect(&mut pass, origin, size);
        }
        if !self.region.clip(&mut pass) {
            return (0, 0);
        }
        pass.set_bind_group(0, &globals, &[]);
        let mut total = 0;
        let mut bound_instances = None;
        let mut active = None;
        // Color compaction may omit wholly translucent batches. Depth-writing
        // translucent materials need the original visible ranges for this pass.
        let raw = match stage {
            DepthPass::Material { explicit, .. } => explicit,
            _ => self.set.has_visible_blended_depth(self.visibility),
        };
        let color_batches = (!raw)
            .then(|| self.set.color_draws(self.plan, self.visibility))
            .into_iter()
            .flatten();
        let raw_batches = raw
            .then_some(self.set.draw_ranges().iter())
            .into_iter()
            .flatten()
            .flat_map(|range| self.visibility.runs(range.clone()))
            .map(|range| instances::ColorDraw {
                shared_skin: false,
                source: range.start,
                instances: range,
                compacted: false,
            });
        let mut shared = 0;
        for (ordinal, batch) in color_batches.chain(raw_batches).enumerate() {
            let object = &self.objects[batch.source as usize];
            let kind = self
                .plan
                .and_then(|p| p.indirect.as_ref())
                .and_then(|i| i.lod_meshes.get(ordinal))
                .unwrap_or(&object.mesh);
            let eligible = match stage {
                DepthPass::Material {
                    transmission,
                    scene_opaque,
                    explicit,
                    renderables,
                    ..
                } => {
                    scene_opaque && kind.has_opaque_depth_prepass()
                        || explicit
                            && instances::mesh_material_prepass(
                                kind,
                                renderables,
                                usize::from(transmission),
                            )
                }
                _ => kind.has_auxiliary_depth(),
            };
            if !eligible {
                continue;
            }
            self.bind_instances(&mut pass, &mut bound_instances, &batch);
            let indirect = self
                .plan
                .and_then(|p| p.indirect.as_ref())
                .filter(|_| batch.compacted)
                .map(|commands| (&commands.args, commands.starts[ordinal]));
            let calls = pipelines.draw(
                device,
                &mut pass,
                &mut active,
                meshes.get(device, queue, kind),
                (
                    batch.instances,
                    self.geometry.deformation(batch.source),
                    object.is_reflected(),
                    stage,
                    indirect,
                ),
                self.geometry.shader_constants,
            );
            total += calls;
            if indirect.is_some() {
                shared += calls;
            }
        }
        (total, shared)
    }

    fn bundle_bindings(
        &self,
        globals: &wgpu::BindGroup,
        environment: &wgpu::BindGroup,
        output: ColorOutput<'_>,
    ) -> Option<MeshBundleBindings> {
        let indirect = match self.plan {
            Some(plan) if plan.indirect.is_some() => Some((
                plan.compact.as_ref()?.clone(),
                plan.indirect.as_ref()?.args.clone(),
            )),
            _ => None,
        };
        if !self.geometry.shader_constants.is_empty()
            || !self.geometry.offsets.is_empty()
            || self.material_override.is_some()
            || output.raster != RasterMode::Fill
        {
            return None;
        }
        Some(MeshBundleBindings {
            hdr: output.hdr,
            direct_lighting: output.direct_lighting,
            fog: output.fog,
            receiver: output.receiver,
            compact_stream: self.plan.and_then(|plan| plan.compact.clone()),
            instance_data: self.geometry.instance_data.cloned(),
            compact_data: self
                .plan
                .and_then(|plan| plan.compact_data.as_ref())
                .map(|data| data.buffer.clone()),
            compact_view: output.compact_view,
            light_ambient: output.light_ambient,
            no_sections: output.no_sections,
            depth_format: output.depth_format(),
            indirect,
            zero_data: self.geometry.zero_data.clone(),
            globals: globals.clone(),
            environment: environment.clone(),
            instances: self.geometry.instances.clone(),
            format: output.format(),
            samples: output.samples(),
            reverse_depth: output.reverse_depth,
            reverse_winding: output.reverse_winding,
            encode_srgb: output.encode_srgb,
            directional_lights: output.global_directional_count,
            projection: output.compact_projection,
            selection_highlight: output.selection_highlight,
        })
    }

    fn transparent_bundle_key(
        &self,
        bindings: MeshBundleBindings,
        output: ColorOutput<'_>,
        camera: &SceneCamera,
        reflections: ColorEnvironments<'_>,
    ) -> Option<TransparentBundleKey> {
        let draws = self
            .transparent_batches(output, camera, reflections)
            .map(|batch| {
                if !bundle_mesh_compatible(&batch.mesh) {
                    return None;
                }
                // A changed morph or skin uses a different bind group and must be recorded again.
                let deformation = self
                    .geometry
                    .deformation_for(batch.instances.start, output.raster)
                    .map(|deformation| (deformation.mode, deformation.group.clone()));
                Some((batch, deformation))
            })
            .collect::<Option<Vec<_>>>()?;
        (!draws.is_empty()).then_some(TransparentBundleKey { bindings, draws })
    }

    #[cfg(target_os = "macos")]
    fn visit_compact_pipeline_keys(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        meshes: &mut MeshCache,
        (opaque, transparent): (&OpaqueBundleKey, Option<&TransparentBundleKey>),
        (opaque_output, transparent_output): (ColorOutput<'_>, ColorOutput<'_>),
        visit: &mut dyn FnMut(pipeline::CompactPipelineKey),
    ) {
        let mut add = |mesh: &MeshBuffer,
                       part: &GpuPart,
                       mode: Deformation,
                       output: ColorOutput<'_>| {
            if !part.visible || part.vertices.is_empty() || part.material.program(false).is_some() {
                return;
            }
            let surface = mesh_color_surface(mesh, part.surface, mode, output);
            if let Some(key) = pipeline::CompactPipelineKey::new(surface, output, mode) {
                visit(key);
            }
        };
        if opaque_output.draws_geometry() {
            for draw in &opaque.draws {
                let mesh = meshes.get_for_raster(device, queue, &draw.mesh, opaque_output.raster);
                let output = ColorOutput {
                    reverse_winding: opaque_output.reverse_winding ^ draw.reflected,
                    compact_projection: draw.compact_projection,
                    ..opaque_output
                };
                for part in &mesh.parts {
                    if !part.surface.blend && !part.surface.transmission {
                        add(mesh, part, Deformation::Rigid, output);
                    }
                }
            }
        }
        if let Some(transparent) = transparent {
            for (draw, _) in &transparent.draws {
                let mesh =
                    meshes.get_for_raster(device, queue, &draw.mesh, transparent_output.raster);
                let mode = self
                    .geometry
                    .deformation_for(draw.instances.start, transparent_output.raster)
                    .map_or(Deformation::Rigid, |binding| binding.mode);
                let output = ColorOutput {
                    reverse_winding: transparent_output.reverse_winding ^ draw.reflected,
                    ..transparent_output
                };
                add(mesh, &mesh.parts[draw.part], mode, output);
            }
        }
    }

    fn opaque_bundle_key(
        &self,
        (meshes, device, queue): (&mut MeshCache, &wgpu::Device, &wgpu::Queue),
        bindings: MeshBundleBindings,
        output: ColorOutput<'_>,
        view: Option<orthographic_indices::View>,
    ) -> Option<OpaqueBundleKey> {
        let mut draws = Vec::new();
        if self
            .plan
            .and_then(|p| p.indirect.as_ref())
            .is_some_and(|i| !i.lod_meshes.is_empty() || !i.part_rows.is_empty())
        {
            return None;
        }
        if output.compact_view
            && instances::batch_materials()
            && self.plan.is_some_and(|p| {
                p.indirect.as_ref().is_some_and(|i| i.palette)
                    && p.draws.iter().any(|d| {
                        d.compacted && self.objects[d.source as usize].mesh.parts().len() > 1
                    })
            })
        {
            return None;
        }
        let view = view.filter(|_| self.plan.is_none());
        for (ordinal, draw) in self.set.color_draws(self.plan, self.visibility).enumerate() {
            let object = &self.objects[draw.source as usize];
            if !object.mesh.has_opaque_parts() {
                continue;
            }
            let deformation = self.geometry.deformation_for(draw.source, output.raster);
            let shared_skin = draw.shared_skin
                && draw.compacted
                && self.plan.is_some_and(|p| p.indirect.is_none())
                && deformation.is_some_and(|binding| binding.mode == Deformation::Skin);
            if !bundle_mesh_compatible(&object.mesh)
                || deformation.is_some_and(|binding| binding.wide.is_some())
                || (deformation.is_some()
                    && (view.is_some() || (draw.instances.len() != 1 && !shared_skin)))
            {
                return None;
            }
            let reflected = object.is_reflected();
            let filtered = view.and_then(|view| {
                let range = draw.instances.start as usize..draw.instances.end as usize;
                if range.len() < orthographic_indices::MIN_INSTANCES
                    || !matches!(object.mesh, Mesh3D::Imported(_))
                {
                    return None;
                }
                let mesh = meshes.get(device, queue, &object.mesh);
                let (indices, uploaded, model_basis) = mesh.orthographic_indices.select(
                    device,
                    view,
                    (&object.mesh, &mesh.parts, &self.objects[range]),
                    output.reverse_winding ^ reflected,
                )?;
                meshes.transfers.index_bytes += uploaded;
                // A fully visible GPU batch can now take the direct path.
                // Keep its original shader math; only its index list changes.
                let projection = if self.set.supports_gpu_frustum() {
                    output.compact_projection
                } else if !reflected && model_basis {
                    CompactProjection::OrthographicModelBasis
                } else {
                    CompactProjection::Orthographic
                };
                Some((indices, projection))
            });
            let (indices, compact_projection) = match filtered {
                Some((indices, projection)) => (Some(indices), projection),
                None => (None, output.compact_projection),
            };
            let indirect_offset =
                if draw.compacted && self.plan.is_some_and(|p| p.indirect.is_some()) {
                    Some(*self.plan?.indirect.as_ref()?.starts.get(ordinal)?)
                } else {
                    None
                };
            draws.push(OpaqueBundleDraw {
                ordinal,
                compacted: draw.compacted,
                deformation: deformation.map(|d| (d.mode, d.group.clone())),
                packet: self
                    .triangles
                    .and_then(|packets| packets.get(&draw.source))
                    .map(|p| (p.args.clone(), p.elements.clone())),
                indirect_offset,
                source: draw.source,
                mesh: object.mesh.clone(),
                instances: draw.instances,
                reflected,
                indices,
                compact_projection,
                allow_flat_lighting: view.is_some(),
            });
        }
        if draws.is_empty() {
            return None;
        }
        Some(OpaqueBundleKey {
            region: self.region,
            bindings,
            draws,
            transparent: None,
        })
    }

    fn batches(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        (output, bundle_draws): (ColorOutput, Option<&[OpaqueBundleDraw]>),
        (reflections, lightmaps): (ColorEnvironments<'_>, Option<&LightmapBindings<'_>>),
    ) {
        if !output.draws_geometry() {
            return;
        }
        let mut bound_instances = None;
        let mut active = MeshDrawState::default();
        let mut active_environment = reflections.fallback.clone();
        let mut active_lightmap = None;
        // A validated opaque key already contains the ordered, filtered
        // commands. Do not walk the entire draw list again or linearly scan
        // the key once per source. Keep the original indirect ordinal.
        let retained = bundle_draws.into_iter().flatten().map(|cmd| {
            (
                cmd.ordinal,
                instances::ColorDraw {
                    shared_skin: false,
                    source: cmd.source,
                    compacted: cmd.compacted,
                    instances: cmd.instances.clone(),
                },
                Some(cmd),
            )
        });
        let direct = self
            .set
            .color_draws(self.plan, self.visibility)
            .take(if bundle_draws.is_none() {
                usize::MAX
            } else {
                0
            })
            .enumerate()
            .map(|(i, d)| (i, d, None));
        for (ordinal, draw, bundle_draw) in retained.chain(direct) {
            let object = &self.objects[draw.source as usize];
            let kind = self
                .plan
                .and_then(|p| p.indirect.as_ref())
                .and_then(|i| i.lod_meshes.get(ordinal))
                .unwrap_or(&object.mesh);
            let has_parts = match output.pass {
                ColorPass::Opaque => kind.has_opaque_parts(),
                ColorPass::Transmission => kind.has_depth_writing_transmission(),
                ColorPass::Transparent | ColorPass::Weighted => !kind.blended_parts().is_empty(),
            };
            if !has_parts {
                continue;
            }
            let packet = self
                .triangles
                .filter(|_| matches!(output.pass, ColorPass::Opaque))
                .and_then(|packets| packets.get(&draw.source));
            if packet.is_some() {
                self.geometry.bind_instances(pass, draw.instances.start);
                bound_instances = None;
            } else {
                self.bind_instances(pass, &mut bound_instances, &draw);
            }
            let mesh = meshes.get_for_raster(device, queue, kind, output.raster);
            mesh.bind(pass);
            let filtered = bundle_draw.and_then(|draw| draw.indices.as_deref());
            let output = ColorOutput {
                compact_projection: bundle_draw
                    .map_or(output.compact_projection, |draw| draw.compact_projection),
                ..output
            };
            if let Some(packet) = packet {
                pass.set_index_buffer(packet.elements.slice(..), wgpu::IndexFormat::Uint32);
                stats.gpu_triangle_batches += 1;
            } else if let Some(indices) = filtered {
                pass.set_index_buffer(indices.buffer.slice(..), wgpu::IndexFormat::Uint16);
            }
            active.packed_vertices = false;
            let mut lightmapped = false;
            if let Some(bindings) = lightmaps {
                let map = object
                    .lightmap
                    .as_ref()
                    .map(|map| (map.identity(), draw.compacted));
                let mapped = map.and_then(|key| bindings.mapped.get(&key));
                lightmapped = mapped.is_some();
                if active_lightmap != map {
                    pass.set_bind_group(0, mapped.unwrap_or(bindings.base), &[]);
                    active_lightmap = map;
                }
                if lightmapped {
                    mesh.bind_lightmap_uv(device, pass, kind);
                }
            }
            if packet.is_none()
                && filtered.is_none()
                && lightmaps.is_none()
                && self.material_override.is_none()
                && draw.compacted
                && matches!(output.pass, ColorPass::Opaque)
                && let Some(commands) = self.plan.and_then(|p| p.indirect.as_ref())
                && mesh.draw_palette(
                    (device, pipelines, pass),
                    kind,
                    (commands, ordinal, draw.instances.start),
                    ColorOutput {
                        reverse_winding: output.reverse_winding ^ object.is_reflected(),
                        ..output
                    },
                    stats,
                )
            {
                active.pipeline = None;
                active.batch = None;
                continue;
            }
            // A single instance preserves primitive order when extending the
            // vertex range. Reordering parts across instances could change
            // equal-depth winners. Indirect commands already encode their runs.
            let merge_direct = mesh.parts.len() > 1
                && draw.instances.len() == 1
                && instances::batch_materials()
                && matches!(output.pass, ColorPass::Opaque)
                && output.raster == RasterMode::Fill
                && !output.stenciled()
                && output.capture_geometry.is_none()
                && self.material_override.is_none()
                && packet.is_none()
                && filtered.is_none()
                && !(draw.compacted && self.plan.is_some_and(|p| p.indirect.is_some()));
            for (part_index, part) in mesh.parts.iter().enumerate().filter(|(_, part)| {
                part.visible
                    && match output.pass {
                        ColorPass::Opaque => !part.surface.blend && !part.surface.transmission,
                        ColorPass::Transmission => !part.surface.blend && part.surface.transmission,
                        ColorPass::Transparent | ColorPass::Weighted => part.surface.blend,
                    }
            }) {
                if part.joined && draw.compacted && self.plan.is_some_and(|p| p.indirect.is_some())
                {
                    stats.gpu_material_ranges_saved += 1;
                    continue;
                }
                let elements = packet.map(|p| (&p.elements, &part.vertices)).or_else(|| {
                    filtered.map(|indices| (&indices.buffer, &indices.parts[part_index]))
                });
                let merged;
                let vertices = if merge_direct {
                    let Some(range) = direct_material_run(&mesh.parts, part_index) else {
                        stats.gpu_material_ranges_saved += 1;
                        continue;
                    };
                    merged = range;
                    &merged
                } else {
                    elements.map_or(&part.vertices, |(_, v)| v)
                };
                if vertices.is_empty() {
                    continue;
                }
                if output.capture_geometry.is_some() {
                    let coverage = self
                        .material_override
                        .map_or(part.depth_coverage, |material| material.depth_coverage);
                    if coverage.is_none() && output.pipeline_state.depth_write != Some(true) {
                        continue;
                    }
                    if output.named_geometry {
                        stats.scene_capture_geometry_draws += 1;
                    } else {
                        stats.custom_effect_surface_draws += 1;
                    }
                }
                let indirect = self.plan.and_then(|p| p.indirect.as_ref());
                let indirect = indirect.filter(|_| draw.compacted);
                if let Some(commands) = indirect.filter(|i| !i.part_rows.is_empty())
                    && let Some(buffer) = self.plan.and_then(|p| p.compact.as_ref())
                {
                    let command = render_world::draws::DrawTable::part_index(
                        commands.starts[ordinal] as usize,
                    ) as usize
                        + part_index;
                    let row = commands.part_rows[command];
                    if bound_instances != Some((true, row)) {
                        pass.set_vertex_buffer(1, buffer.slice(u64::from(row) * INSTANCE_STRIDE..));
                        bound_instances = Some((true, row));
                    }
                }
                let indirect = packet.map(|p| (&p.args, 0)).or_else(|| {
                    indirect.map(|commands| {
                        (
                            &commands.args,
                            commands.starts[ordinal]
                                + render_world::draws::DrawTable::PARTS.offset(part_index as u64),
                        )
                    })
                });
                if indirect.is_some() {
                    stats.color_draws += 1;
                    stats.gpu_indirect_draws += 1;
                    // Unlike instance compaction, triangle compaction always
                    // submits exactly one instance, even for an empty cut.
                    stats.color_instances += u64::from(packet.is_some());
                } else if output.capture_geometry.is_none_or(GeometryOutput::combined) {
                    stats.submit(&draw.instances, vertices);
                }
                if lightmapped {
                    stats.lightmapped_draws += 1;
                }
                reflections.bind(
                    pass,
                    &mut active_environment,
                    Some(draw.source),
                    self.material_override
                        .map_or(&part.material, |material| &material.binding),
                );
                draw_part(
                    device,
                    pipelines,
                    pass,
                    &mut active,
                    (
                        mesh,
                        part,
                        self.material_override,
                        elements.map(|(buffer, _)| buffer),
                        vertices,
                    ),
                    (
                        draw.instances.clone(),
                        self.geometry.deformation_for(draw.source, output.raster),
                        indirect,
                    ),
                    ColorOutput {
                        lightmapped,
                        reverse_winding: output.reverse_winding ^ object.is_reflected(),
                        compact_projection: if bundle_draw
                            .is_some_and(|draw| draw.allow_flat_lighting)
                            && part.flat_lighting
                            && part.surface.cull == MeshCullMode::Back
                            && !part.surface.alpha_mask
                            && part.surface.pbr_material
                        {
                            CompactProjection::FlatOrthographic
                        } else {
                            output.compact_projection
                        },
                        ..output
                    },
                );
            }
        }
        {
            stats.xrg_material_reuses += active.material_reuses;
        }
        reflections.restore(pass, &active_environment);
    }

    fn sorted_transparency(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        output: ColorOutput,
        camera: &SceneCamera,
        reflections: ColorEnvironments<'_>,
    ) {
        self.paint_sorted_batches(
            (meshes, pipelines),
            (device, queue),
            pass,
            stats,
            (output, camera, reflections, None),
            self.transparent_batches(output, camera, reflections),
        );
    }

    fn transparent_batches<'a>(
        &'a self,
        output: ColorOutput<'a>,
        camera: &'a SceneCamera,
        reflections: ColorEnvironments<'a>,
    ) -> impl Iterator<Item = SortedMeshBatch> + 'a {
        let mut draws = self
            .set
            .transparent_draws(
                camera,
                self.objects,
                self.visibility,
                output.raster == RasterMode::Fill
                    && output.capture_geometry.is_none()
                    && !output.stenciled()
                    && self.material_override.is_none()
                    && self.inline_rect.is_none(),
            )
            .peekable();

        std::iter::from_fn(move || {
            let draw = draws.next()?;
            let object = &self.objects[draw.instance as usize];
            let mut range = draw.instance..draw.instance + 1;
            let deformation = self.geometry.deformation_for(draw.instance, output.raster);
            if deformation.is_none()
                && let Some(order) = object.instance_order()
            {
                let offset = self.geometry.offset(draw.instance);
                while draws.peek().is_some_and(|next| {
                    if next.instance != range.end || next.part != draw.part {
                        return false;
                    }
                    let next_object = &self.objects[next.instance as usize];
                    next_object.mesh == object.mesh
                        && next_object.is_reflected() == object.is_reflected()
                        && next_object
                            .instance_order()
                            .is_some_and(|next| next.group == order.group)
                        && self.geometry.deformation(next.instance).is_none()
                        && self.geometry.offset(next.instance) == offset
                        && reflections.local.is_none_or(|local| {
                            local.slot(next.instance) == local.slot(draw.instance)
                        })
                }) {
                    range.end += 1;
                    draws.next();
                }
            }
            Some(SortedMeshBatch {
                instances: range,
                mesh: object.mesh.clone(),
                part: draw.part,
                reflected: object.is_reflected(),
            })
        })
    }

    fn painter_batches(&self, camera: &SceneCamera) -> impl Iterator<Item = SortedMeshBatch> + '_ {
        let mut order = Vec::new();
        for instance in self.visibility.runs(0..self.objects.len() as u32).flatten() {
            let object = &self.objects[instance as usize];
            let transform = object.transform_rows();
            let posed = object.blended_parts();
            for (part, &center) in object.mesh.part_centers().iter().enumerate() {
                let [x, y, z] = posed
                    .binary_search_by_key(&part, |&(index, _)| index)
                    .map_or(center, |index| posed[index].1);
                let world = transform.map(|[a, b, c, d]| a * x + b * y + c * z + d);
                let depth = f64::from(camera.view_depth(world)) + object.depth_bias();
                if depth.is_finite() {
                    order.push((depth, instance, part));
                }
            }
        }
        order.sort_unstable_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        order.into_iter().map(|(_, instance, part)| {
            let object = &self.objects[instance as usize];
            SortedMeshBatch {
                instances: instance..instance + 1,
                mesh: object.mesh.clone(),
                part,
                reflected: object.is_reflected(),
            }
        })
    }

    fn paint_sorted_batches(
        &self,
        (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut RecordedRenderPass<'_>,
        stats: &mut SceneDrawStats,
        (output, camera, reflections, lightmaps): (
            ColorOutput,
            &SceneCamera,
            ColorEnvironments<'_>,
            Option<&LightmapBindings<'_>>,
        ),
        batches: impl IntoIterator<Item = SortedMeshBatch>,
    ) {
        let mut batches = batches.into_iter().peekable();
        if batches.peek().is_none() {
            return;
        }
        let mut bound_instances = None;
        let mut active_mesh = None;
        let mut active = MeshDrawState::default();
        let mut active_environment = reflections.fallback.clone();
        let mut active_lightmap = None;
        while let Some(first) = batches.next() {
            let kind = &self.objects[first.instances.start as usize].mesh;
            let mesh = meshes.get_for_raster(device, queue, kind, output.raster);
            if active_mesh != Some(kind) {
                mesh.bind(pass);
                active.packed_vertices = false;
                active_mesh = Some(kind);
            }
            // Preserve the sorted order and reuse only the same GPU cache entry.
            let adjacent = std::iter::from_fn(|| {
                batches.next_if(|draw| {
                    let next = &self.objects[draw.instances.start as usize].mesh;
                    match (kind, next) {
                        (Mesh3D::Imported(left), Mesh3D::Imported(right)) => {
                            Arc::ptr_eq(left, right)
                        }
                        (Mesh3D::Box, Mesh3D::Box) | (Mesh3D::Sphere, Mesh3D::Sphere) => true,
                        _ => false,
                    }
                })
            });
            for draw in std::iter::once(first).chain(adjacent) {
                let source = draw.instances.start;
                self.geometry
                    .bind_instance_range(pass, &mut bound_instances, source);
                let part = &mesh.parts[draw.part];
                if !part.visible {
                    continue;
                }
                let mut lightmapped = false;
                if let Some(bindings) = lightmaps {
                    let key = self.objects[source as usize]
                        .lightmap
                        .as_ref()
                        .map(|map| (map.identity(), false));
                    let mapped = key.and_then(|key| bindings.mapped.get(&key));
                    lightmapped = mapped.is_some();
                    if active_lightmap != key {
                        pass.set_bind_group(0, mapped.unwrap_or(bindings.base), &[]);
                        active_lightmap = key;
                    }
                    if lightmapped {
                        mesh.bind_lightmap_uv(device, pass, kind);
                        stats.lightmapped_draws += 1;
                    }
                }
                let deformation = self.geometry.deformation_for(source, output.raster);
                stats.submit(&draw.instances, &part.vertices);
                reflections.bind(pass, &mut active_environment, Some(source), &part.material);
                draw_part(
                    device,
                    pipelines,
                    pass,
                    &mut active,
                    (mesh, part, None, None, &part.vertices),
                    (draw.instances, deformation, None),
                    ColorOutput {
                        lightmapped,
                        reverse_winding: output.reverse_winding ^ draw.reflected,
                        compact_projection: if camera.is_orthographic()
                            && !camera.has_custom_projection()
                            && !output.stenciled()
                            && output.raster == RasterMode::Fill
                            && output.pipeline_state == CapturePipelineState::default()
                            && part.flat_lighting
                            && !part.surface.pbr_material
                            && !part.surface.alpha_mask
                            && part.surface.cull == MeshCullMode::Back
                            && part.surface.blend_mode
                                == xrack_runtime::scene3d::MeshBlendMode::SourceOver
                            && deformation.is_none()
                        {
                            CompactProjection::FlatOrthographic
                        } else {
                            output.compact_projection
                        },
                        ..output
                    },
                );
            }
        }
        if let Some(bindings) = lightmaps {
            pass.set_bind_group(0, bindings.base, &[]);
        }
        reflections.restore(pass, &active_environment);
    }
}

fn transparency_weight_scale(camera: &SceneCamera) -> f32 {
    let [near, far] = camera.depth_limits();
    // Weighting remains bounded when the projection reaches infinity.
    let far = if far.is_finite() {
        far
    } else {
        (near + 100.0).max(100.0)
    };
    (near.max(0.001).sqrt() * far.sqrt()).recip()
}

fn linked_texture_budget(
    device: &wgpu::Device,
    objects: Option<&Arc<[SceneObject]>>,
    visibility: &SceneVisibility,
    particles: Option<&ParticleDraw<'_>>,
) -> bool {
    let limits = device.limits();
    if limits.max_storage_buffers_per_shader_stage < 5 + material::SCALAR_MAP_SLOTS {
        return false;
    }
    let slots = limits.max_sampled_textures_per_shader_stage;
    if slots > material::FULL_MATERIAL_TEXTURES {
        return true;
    }
    let fits = |material| material::capture_material_texture_count(device, material) < slots;
    objects.is_none_or(|objects| {
        objects.iter().enumerate().all(|(index, object)| {
            !visibility.contains(index as u32)
                || object
                    .mesh
                    .materials()
                    .iter()
                    .filter(|material| material.is_blended())
                    .all(fits)
        })
    }) && particles.is_none_or(|draw| {
        draw.model_meshes()
            .all(|mesh| mesh.materials().iter().all(fits))
    })
}

fn receives_occlusion(mesh: &Mesh3D) -> bool {
    mesh.parts().is_empty()
        || mesh.sections().any(|(_, material)| {
            material.is_some_and(|material| {
                !material.is_blended()
                    && material.depth_draw_mode != MeshDepthDraw::Never
                    && material.pbr.is_some()
                    && material.transmission_blur().is_none()
            })
        })
}

fn set_inline_rect(pass: &mut RecordedRenderPass<'_>, [x, y]: [u32; 2], [w, h]: [u32; 2]) {
    pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
    pass.set_scissor_rect(x, y, w, h);
}

fn viewport_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    resolve: Option<&wgpu::TextureView>,
    depth: Option<&wgpu::TextureView>,
    keep_depth: bool,
    (clear, depth_load, stencil_ops): (
        Option<wgpu::Color>,
        wgpu::LoadOp<f32>,
        Option<wgpu::Operations<u32>>,
    ),
    keep_multisampled: bool,
) -> RecordedRenderPass<'a> {
    crate::viewport_gpu_timing::render_pass(
        encoder,
        &wgpu::RenderPassDescriptor {
            label: Some("XRack 3D viewport"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    store: if resolve.is_some() && !keep_multisampled {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })],
            depth_stencil_attachment: depth.map(|depth| wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: depth_load,
                    store: if keep_depth {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops,
            }),
            ..Default::default()
        },
    )
}

fn draw_model_particles(
    reflections: ColorEnvironments<'_>,
    (batches, zero_data): (&[ModelParticleBatch], &wgpu::Buffer),
    (meshes, pipelines): (&mut MeshCache, &mut Pipelines),
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    pass: &mut RecordedRenderPass<'_>,
    stats: &mut SceneDrawStats,
    output: ColorOutput,
) {
    if !output.draws_geometry() {
        return;
    }
    let output = ColorOutput {
        model_particles: true,
        lod_fade: false,
        ..output
    };
    let mut active = MeshDrawState::default();
    let mut active_environment = reflections.fallback.clone();
    for batch in batches {
        deform::bind_instance_streams(pass, &batch.instances, zero_data);
        for prototype in batch.meshes.iter() {
            let mesh = meshes.get_for_raster(device, queue, prototype, output.raster);
            mesh.bind(pass);
            active.packed_vertices = false;
            for part in mesh.parts.iter().filter(|part| part.visible) {
                let translucent = batch.fading || part.surface.blend;
                let draw = match output.pass {
                    ColorPass::Opaque => {
                        !translucent && (output.depthless || !part.surface.transmission)
                    }
                    ColorPass::Transmission => !translucent && part.surface.transmission,
                    ColorPass::Transparent | ColorPass::Weighted => translucent,
                };
                if !draw {
                    continue;
                }
                let range = 0..batch.count;
                if output.capture_geometry.is_some() {
                    if part.depth_coverage.is_none()
                        && output.pipeline_state.depth_write != Some(true)
                    {
                        continue;
                    }
                    if output.named_geometry {
                        stats.scene_capture_geometry_draws += 1;
                    } else {
                        stats.custom_effect_surface_draws += 1;
                    }
                }
                if output.capture_geometry.is_none_or(GeometryOutput::combined) {
                    stats.submit(&range, &part.vertices);
                    stats.particle_model_draws += 1;
                }
                reflections.bind(pass, &mut active_environment, None, &part.material);
                draw_part(
                    device,
                    pipelines,
                    pass,
                    &mut active,
                    (mesh, part, None, None, &part.vertices),
                    (range, None, None),
                    output,
                );
            }
        }
    }
    reflections.restore(pass, &active_environment);
}

#[derive(Clone, Copy, PartialEq)]
struct MeshPipelineKey {
    surface: Surface,
    deformation: Deformation,
    lightmapped: bool,
    reverse_winding: bool,
    compact_projection: CompactProjection,
    selection_highlight: bool,
    shader: Option<(
        usize,
        usize,
        xrack_runtime::scene_effect::ShaderTextureKinds,
    )>,
}

#[derive(Default)]
struct MeshDrawState {
    batch: Option<wgpu::BindGroup>,
    material_reuses: u64,
    pipeline: Option<(MeshPipelineKey, bool, bool)>,
    packed_vertices: bool,
}

fn mesh_color_surface(
    mesh: &MeshBuffer,
    surface: Surface,
    mode: Deformation,
    output: ColorOutput,
) -> Surface {
    let binormals = if !surface.vertex_tangents {
        BinormalSource::Derived
    } else if mode.morph() && mesh.morph.as_ref().is_some_and(|morph| morph.binormals) {
        BinormalSource::Morph
    } else if mode == Deformation::Rigid && mesh.binormals.is_some() {
        BinormalSource::Vertex
    } else {
        BinormalSource::Derived
    };
    Surface {
        blend: surface.blend || output.model_particles && output.transparent(),
        all_white_colors: mode == Deformation::Rigid && mesh.all_white_colors,
        packed_vertices: mode == Deformation::Rigid && mesh.packed_vertices.is_some(),
        binormals,
        ..surface
    }
}

fn draw_part(
    device: &wgpu::Device,
    pipelines: &mut Pipelines,
    pass: &mut RecordedRenderPass<'_>,
    active: &mut MeshDrawState,
    (mesh, part, replacement, filtered_index, vertices): (
        &MeshBuffer,
        &GpuPart,
        Option<&GpuReplayMaterial>,
        Option<&wgpu::Buffer>,
        &Range<u32>,
    ),
    (instances, deformation, indirect): (
        Range<u32>,
        Option<&DeformationBinding>,
        Option<(&wgpu::Buffer, u64)>,
    ),
    output: ColorOutput,
) {
    if !part.visible {
        return;
    }
    let mode = deformation.map_or(Deformation::Rigid, |binding| binding.mode);
    let (material, surface) = replacement.map_or((&part.material, part.surface), |replacement| {
        (
            &replacement.binding,
            Surface {
                topology: part.surface.topology,
                wide_points: part.surface.wide_points,
                wide_lines: part.surface.wide_lines,
                ..replacement.surface
            },
        )
    });
    let surface = mesh_color_surface(mesh, surface, mode, output);
    let shader =
        material.program(output.writes_material_data() && pipelines.capture_augment.is_none());
    let selection = MeshPipelineKey {
        surface,
        deformation: mode,
        lightmapped: output.lightmapped,
        reverse_winding: output.reverse_winding,
        compact_projection: output.compact_projection,
        selection_highlight: output.selection_highlight,
        shader: shader.map(|program| {
            (
                Arc::as_ptr(program.source) as *const () as usize,
                program.slots,
                program.kinds,
            )
        }),
    };
    if active
        .pipeline
        .as_ref()
        .is_none_or(|(key, _, _)| *key != selection)
    {
        let (pipeline, compact, packed) =
            pipelines.get(device, surface, output, selection.deformation, shader);
        pass.set_pipeline(pipeline);
        active.pipeline = Some((selection, compact, packed));
        {
            active.batch = None;
        }
    }
    let compact = active.pipeline.is_some_and(|(_, compact, _)| compact);
    let packed = active.pipeline.is_some_and(|(_, _, packed)| packed);
    if active.packed_vertices != packed {
        let vertices = if packed {
            mesh.packed_vertices.as_ref().unwrap_or(&mesh.vertices)
        } else {
            &mesh.vertices
        };
        pass.set_vertex_buffer(0, vertices.slice(..));
        active.packed_vertices = packed;
    }
    mesh.bind_deformation(pass, deformation, surface.wide_lines);
    if compact {
        material.bind_compact(device, &pipelines.compact_material, pass);
    } else {
        let group = material.color(device, shader.map_or(0, |program| program.slots));
        let reused = instances::batch_materials() && group.reuse(&mut active.batch, pass);
        if !reused {
            group.bind(pass);
        }
        if reused {
            active.material_reuses += 1;
        }
    }
    let index = filtered_index.or_else(|| mesh.index.as_ref().map(|(buffer, _)| buffer));
    if let Some((args, offset)) = indirect {
        pass.observe_mesh(mesh.label, &mesh.vertices, index);
        pass.indirect(args, offset, index.is_some());
    } else {
        mesh.draw_elements(pass, index, vertices.clone(), instances);
    }
}

const SECTION_UNIFORM_BYTES: usize = 16 * (xrack_runtime::scene3d::MAX_SECTION_PLANES + 3);

fn append_section_planes(
    bytes: &mut Vec<u8>,
    sections: &xrack_runtime::scene3d::SectionPlanes,
    transform: impl Fn([f32; 4]) -> [f32; 4],
) {
    append_floats(bytes, sections.padded().iter().copied().flat_map(transform));
    let count = sections.active().len() as u32;
    bytes.extend([count, 0, 0, 0].into_iter().flat_map(u32::to_ne_bytes));
    bytes.extend(
        sections
            .packed_ranges()
            .into_iter()
            .chain([0, 0])
            .flat_map(u32::to_ne_bytes),
    );
}

fn append_floats(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    for value in values {
        bytes.extend_from_slice(&value.to_ne_bytes());
    }
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    contents: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}

fn mesh_rows<'a, T>(
    rows: &'a [T],
    source_rows: Option<&'a [u32]>,
) -> impl ExactSizeIterator<Item = &'a T> + Clone {
    let len = source_rows.map_or(rows.len(), <[u32]>::len);
    (0..len).map(move |index| {
        let source = source_rows.map_or(index, |source| source[index] as usize);
        &rows[source]
    })
}

// On shared memory, store each geometry record in the final GPU allocation.
fn mesh_row_buffer<const STRIDE: usize>(
    device: &wgpu::Device,
    label: &str,
    usage: wgpu::BufferUsages,
    rows: impl ExactSizeIterator<Item = [u8; STRIDE]> + Clone,
    shared_memory: bool,
) -> wgpu::Buffer {
    let size = (rows.len() * STRIDE) as u64;
    if shared_memory && size != 0 {
        let target = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
            usage,
            mapped_at_creation: true,
        });
        let mapped = target.get_mapped_range_mut(..).is_ok_and(|mut upload| {
            let (destination, _) = upload.slice(..size as usize).into_chunks::<STRIDE>();
            destination.write_iter(rows.clone());
            true
        });
        target.unmap();
        if mapped {
            return target;
        }
    }
    let bytes: Vec<_> = rows.collect();
    buffer(device, label, bytes.as_flattened(), usage)
}

fn mesh_vertex_bytes(vertex: &MeshVertex) -> [u8; MeshVertex::STRIDE] {
    let [x, y, z] = vertex.position;
    let [nx, ny, nz] = vertex.normal;
    let [u, v] = vertex.uv;
    let [r, g, b, a] = vertex.color;
    let [u1, v1] = vertex.uv1;
    let fields = [x, y, z, nx, ny, nz, u, v, r, g, b, a, u1, v1].map(f32::to_ne_bytes);
    let mut bytes = [0; MeshVertex::STRIDE];
    bytes.copy_from_slice(fields.as_flattened());
    bytes
}

fn compact_mesh_vertex_bytes(vertex: &MeshVertex) -> [u8; size_of::<[f32; 6]>()] {
    let [x, y, z] = vertex.position;
    let [nx, ny, nz] = vertex.normal;
    let fields = [x, y, z, nx, ny, nz].map(f32::to_ne_bytes);
    let mut bytes = [0; size_of::<[f32; 6]>()];
    bytes.copy_from_slice(fields.as_flattened());
    bytes
}

fn mesh_buffer(
    device: &wgpu::Device,
    mesh: &Mesh3D,
    expanded: bool,
    quad_ranges: Option<primitive_raster::QuadRanges<'_>>,
    storage_geometry: bool,
) -> MeshBuffers {
    use xrack_runtime::scene3d::MeshIndexElements;

    let shared_memory = SceneUploads::supported(device);
    let compact = if expanded { None } else { mesh.draw_indices() };
    let vertex_usage = if mesh.model_blend().is_some() {
        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE
    } else {
        wgpu::BufferUsages::VERTEX
    };
    let vertices = mesh.vertices();
    let mut quads = quad_ranges.as_ref().map(|ranges| {
        primitive_raster::PrimitiveQuads::prepare(
            vertices.len(),
            compact,
            ranges.points,
            ranges.lines,
        )
    });
    let elements = quads.as_mut().map(|quads| {
        if quads.rows.len() <= u16::MAX as usize + 1 {
            MeshIndexElements::U16(
                quads
                    .indices
                    .iter()
                    .copied()
                    .map(|index| index as u16)
                    .collect(),
            )
        } else {
            MeshIndexElements::U32(std::mem::take(&mut quads.indices).into_boxed_slice())
        }
    });
    let source_rows = quads
        .as_ref()
        .map(|quads| quads.rows.as_slice())
        .or_else(|| compact.map(|data| data.rows.as_ref()));
    let rows = mesh_rows(vertices, source_rows);
    let all_white_colors = vertex_usage == wgpu::BufferUsages::VERTEX
        && rows.clone().all(|vertex| vertex.color == [1.0; 4]);
    // Reuse the native vertex/index allocations in the visibility pass.
    // Some downlevel backends prohibit combining INDEX and STORAGE.
    let shared = if storage_geometry
        && !expanded
        && quads.is_none()
        && mesh.influences().is_none()
        && mesh.morph_geometry().is_none()
    {
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC
    } else {
        wgpu::BufferUsages::empty()
    };
    let index = elements
        .as_ref()
        .or_else(|| compact.map(|data| &data.elements))
        .map(|elements| match elements {
            MeshIndexElements::U16(elements) => (
                mesh_row_buffer(
                    device,
                    "XRack 3D mesh indices",
                    wgpu::BufferUsages::INDEX | shared,
                    elements.iter().copied().map(u16::to_ne_bytes),
                    shared_memory,
                ),
                wgpu::IndexFormat::Uint16,
            ),
            MeshIndexElements::U32(elements) => (
                mesh_row_buffer(
                    device,
                    "XRack 3D mesh indices",
                    wgpu::BufferUsages::INDEX | shared,
                    elements.iter().copied().map(u32::to_ne_bytes),
                    shared_memory,
                ),
                wgpu::IndexFormat::Uint32,
            ),
        });
    let packed_vertices = (shared_memory
        && all_white_colors
        && !expanded
        && quads.is_none()
        && matches!(mesh, Mesh3D::Imported(_))
        && mesh.morph_geometry().is_none()
        && (1024..=65536).contains(&rows.len()))
    .then(|| {
        mesh_row_buffer(
            device,
            "XRack untextured mesh vertices",
            wgpu::BufferUsages::VERTEX,
            rows.clone().map(compact_mesh_vertex_bytes),
            shared_memory,
        )
    });
    let vertex_buffer = mesh_row_buffer(
        device,
        "XRack 3D unit mesh",
        vertex_usage | shared,
        rows.map(mesh_vertex_bytes),
        shared_memory,
    );
    MeshBuffers {
        packed_vertices,
        all_white_colors,
        label: match mesh {
            Mesh3D::Box => "Box",
            Mesh3D::Sphere => "Sphere",
            Mesh3D::Imported(_) => "Mesh geometry",
        },
        lightmap_uv: std::sync::OnceLock::new(),
        index,
        vertices: vertex_buffer,
        skin_weights: mesh.influences().map(|weights| {
            let packed: Vec<_> = mesh_rows(weights, source_rows)
                .copied()
                .flat_map(|weight| weight.packed())
                .collect();
            buffer(
                device,
                "XRack joint weights",
                &packed,
                wgpu::BufferUsages::VERTEX,
            )
        }),
        morph: mesh.morph_geometry().map(|geometry| {
            // Expanded quads reference the original sparse records. The row map
            // has its own storage binding to keep the size of the morph table stable.
            let remap = quads.as_ref().map(|quads| {
                let bytes: Vec<_> = quads
                    .rows
                    .iter()
                    .copied()
                    .flat_map(u32::to_ne_bytes)
                    .collect();
                buffer(
                    device,
                    "XRack morph vertex addresses",
                    &bytes,
                    wgpu::BufferUsages::STORAGE,
                )
            });
            let (bytes, table_rows) = match compact.filter(|_| remap.is_none()) {
                Some(data) => (
                    geometry
                        .packed_draw_rows(&data.rows)
                        .flat_map(u32::to_ne_bytes)
                        .collect::<Vec<_>>(),
                    data.rows.len(),
                ),
                None => (
                    geometry.packed_words().flat_map(u32::to_ne_bytes).collect(),
                    vertices.len(),
                ),
            };
            MorphBuffer {
                entries: buffer(
                    device,
                    "XRack morph deltas",
                    &bytes,
                    wgpu::BufferUsages::STORAGE,
                ),
                table_layout: [
                    table_rows as u32 + 1,
                    geometry.record_words() as u32,
                    u32::from(remap.is_some()),
                ],
                remap,
                binormals: geometry.has_binormals(),
            }
        }),
        tangents: (!mesh.tangents().is_empty()).then(|| {
            let bytes: Vec<_> = mesh_rows(mesh.tangents(), source_rows)
                .flatten()
                .copied()
                .flat_map(i16::to_ne_bytes)
                .collect();
            buffer(device, "XRack 3D mesh tangents", &bytes, vertex_usage)
        }),
        binormals: (!mesh.binormals().is_empty()).then(|| {
            let bytes: Vec<_> = mesh_rows(mesh.binormals(), source_rows)
                .flatten()
                .copied()
                .flat_map(i16::to_ne_bytes)
                .collect();
            buffer(device, "XRack 3D mesh bitangents", &bytes, vertex_usage)
        }),
        line_vertices: quads
            .as_ref()
            .zip(quad_ranges)
            .and_then(|(quads, ranges)| quads.line_vertices(device, mesh, ranges.line_layout)),
        line_ranges: quads
            .as_mut()
            .map(|quads| std::mem::take(&mut quads.lines))
            .unwrap_or_default(),
        point_ranges: quads
            .as_mut()
            .map(|quads| std::mem::take(&mut quads.points))
            .unwrap_or_default(),
        point_rows: quads.map(|quads| quads.rows),
    }
}

pub(super) fn prepare_inline_geometry(
    node: &Node,
    camera: &SceneCamera,
    format: wgpu::TextureFormat,
) -> Option<Arc<SceneGeometry>> {
    if !matches!(
        format,
        wgpu::TextureFormat::Rgba8Unorm
            | wgpu::TextureFormat::Bgra8Unorm
            | wgpu::TextureFormat::Rgba8UnormSrgb
            | wgpu::TextureFormat::Bgra8UnormSrgb
    ) || background(node).0 as u8 != 255
        || composite_input::viewport_sources(node).next().is_some()
        || !node.strings("render-extensions").is_empty()
        || multisampling::SampleCount::requested(node).multisampled()
        || [
            "cache-rendering",
            "ambient-occlusion",
            "screen-space-reflections",
            "screen-space-global-illumination",
            "order-independent-transparency",
        ]
        .into_iter()
        .any(|name| node.boolean(name, false))
        || matches!(node.text("oit-method"), Some("weighted" | "linked-list"))
        || retained_view::Sampling::from_node(node).is_active()
        || node.float("supersampling").is_some_and(|scale| scale > 1.0)
        || node.properties.contains_key("__xr-physics-debug-lines")
        || node.boolean("collision-debug", false)
        || shadow_debug::Settings::from_node(node).active()
        || matches!(node.properties.get("scene-captures"), Some(Value::SceneCaptures(captures)) if !captures.is_empty())
        || particles::has_active_emitters(node)
        || xrack_runtime::scene3d::has_viewport_fog_volumes(node)
    {
        return None;
    }
    let environment = EnvironmentInput::from_node(node);
    let hdr_environment = environment.is_some()
        || SkyboxInput::from_node(node, environment.as_ref()).is_some()
        || matches!(node.properties.get("reflection-probes"), Some(Value::SceneReflections(probes)) if !probes.is_empty())
        || matches!(node.properties.get("model"), Some(Value::SceneObjects(model)) if model.has_spatial_reflections());
    if PostSettings::from_node(node, hdr_environment, true, false).needs_target() {
        return None;
    }
    let Some(Value::SceneObjects(model)) = node.properties.get("model") else {
        return None;
    };
    let geometry = model
        .render_geometry(
            camera,
            xrack_runtime::scene3d::SceneLodFade::from_node(node),
        )
        .with_section_caps(camera, CaptureRenderables::All);
    (!geometry.lod_fade
        && geometry.material_probe_rows().is_empty()
        && (geometry.known_primitive_stream()
            || geometry.objects().iter().all(|object| {
                let mesh = &object.mesh;
                mesh.transmission_blur().is_none()
                    && mesh.depth_participation().0 == [false; 2]
                    && (format.is_srgb() || mesh.blended_parts().is_empty())
            })))
    .then_some(geometry)
}

pub(super) fn is_opaque_viewport(node: &Node) -> bool {
    background(node).0 as u8 == 255
        && composite_input::viewport_sources(node).next().is_none()
        && extensions::preserves_background(node.strings("render-extensions"))
        && custom_effect::EffectList::from_node(node).is_empty()
}

pub(super) fn background(node: &Node) -> Color {
    if node.scene_internal_passes_disabled() {
        Color(0)
    } else {
        node.color("scene-background").unwrap_or(Color(0x202a38ff))
    }
}

fn linear_rgb(color: Color) -> [f64; 3] {
    let [r, g, b, _] = color.0.to_be_bytes();
    [r, g, b].map(|channel| {
        let encoded = f64::from(channel) / 255.0;
        if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn gpu_blend_constant(color: Color) -> wgpu::Color {
    let [r, g, b] = linear_rgb(color);
    let a = f64::from(color.0 as u8) / 255.0;
    wgpu::Color { r, g, b, a }
}

#[derive(Clone)]
struct Attachment {
    size: [u32; 2],
    view: wgpu::TextureView,
}

fn attachment_usage(readable: bool) -> wgpu::TextureUsages {
    wgpu::TextureUsages::RENDER_ATTACHMENT
        | if readable {
            wgpu::TextureUsages::TEXTURE_BINDING
        } else {
            wgpu::TextureUsages::TRANSIENT_ATTACHMENT
        }
}

impl Attachment {
    fn matches(
        &self,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        samples: u32,
        usage: wgpu::TextureUsages,
    ) -> bool {
        let texture = self.view.texture();
        self.size == size
            && texture.format() == format
            && texture.sample_count() == samples
            && texture.usage() == usage
    }
    fn get<'a>(
        slot: &'a mut Option<Self>,
        device: &wgpu::Device,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        sample_count: u32,
        readable: bool,
    ) -> &'a wgpu::TextureView {
        if slot.as_ref().is_some_and(|attachment| {
            !attachment.matches(size, format, sample_count, attachment_usage(readable))
        }) {
            *slot = None;
        }
        &slot
            .get_or_insert_with(|| Self {
                size,
                view: attachment_view(
                    device,
                    size,
                    format,
                    sample_count,
                    attachment_usage(readable),
                    "XRack 3D viewport attachment",
                ),
            })
            .view
    }
}

fn attachment_view(
    device: &wgpu::Device,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    sample_count: u32,
    usage: wgpu::TextureUsages,
    label: &str,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

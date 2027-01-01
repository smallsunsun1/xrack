//! Offscreen forward rendering for the SceneView3D element.

mod bundle_draws;
mod captures;
mod color_batches;
mod mesh_buffers;
mod mesh_cache;
mod reflections;
mod scene_device;
mod viewport;

use bundle_draws::{bundle_mesh_compatible, shaded_bundles};
use captures::{attachment_usage, attachment_view, capture_store, record_capture_depth_discard};
use color_batches::{
    draw_model_particles, linked_texture_budget, mesh_color_surface, receives_occlusion,
    transparency_weight_scale,
};
pub(super) use mesh_buffers::prepare_inline_geometry;
use mesh_buffers::{append_floats, append_section_planes, buffer, mesh_buffer, mesh_rows};
use mesh_cache::direct_material_run;
#[cfg(test)]
use mesh_cache::mark_material_batches;
#[cfg(target_os = "macos")]
use mesh_cache::prepare_draw_indices;
#[cfg(target_os = "macos")]
pub(super) use mesh_cache::prepare_initial_scene_indices;
use scene_device::builtin_sphere;
pub(super) use viewport::{
    background, contains_animated_effects, has_capture_feedback, has_scene_reflections,
    is_opaque_viewport,
};
use viewport::{gpu_blend_constant, linear_rgb, set_inline_rect, viewport_pass};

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
    Color,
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

#[derive(Default)]
pub(super) struct PreparedCaptures {
    plan: Option<CapturePlan>,
    ready: CaptureViews,
    animated_effects: bool,
    early_extensions: Vec<(Arc<str>, Arc<[String]>)>,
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

// A direct draw can reuse the same certified material runs as indirect
// commands. Keep original part indices for picking, depth and filtered lists.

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

#[derive(Default)]
struct UniformUploads<const LIMIT: usize = 8> {
    buffers: Vec<UniformUpload>,
    next: usize,
}

struct UniformUpload {
    buffer: wgpu::Buffer,
    contents: Vec<u8>,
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

const SECTION_UNIFORM_BYTES: usize = 16 * (xrack_runtime::scene3d::MAX_SECTION_PLANES + 3);

// On shared memory, store each geometry record in the final GPU allocation.

#[derive(Clone)]
struct Attachment {
    size: [u32; 2],
    view: wgpu::TextureView,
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

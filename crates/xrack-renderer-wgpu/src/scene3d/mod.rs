//! Offscreen forward rendering for the SceneView3D element.
mod bloom;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn precompile(device: &wgpu::Device, group: crate::compilation::GameProgram) {
    use crate::compilation::{DevicePrograms as _, GameProgram::*};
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
            let module = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack instance compaction"),
                source: wgpu::ShaderSource::Wgsl(include_str!("instance_compact.wgsl").into()),
            });
            for entry in [
                "compact_instances",
                "classify_rows",
                "prefix_rows",
                "gather_rows",
            ] {
                let _ = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                });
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
pub(super) mod effect_history;
pub(super) mod extensions;
mod fxaa;
pub mod world;
pub(super) use custom_effect::{has_history as has_effect_history, uses_clock as has_effect_clock};
pub(crate) mod capabilities;
mod environment;
#[cfg(any(target_os = "ios", all(test, not(target_arch = "wasm32"))))]
mod first_draw;
mod fog;
mod grid;
mod instance_compact;
mod instances;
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
mod supersampling;
mod temporal;
#[cfg(test)]
mod texture_budget_tests;
mod transmission;
mod transparency;
mod vertex_program;
pub(crate) mod viewport_assets;
mod viewport_statistics;
#[cfg(all(xrg_experiment, xrg_live))]
pub(crate) mod xrg_frame;
#[cfg(xrg_experiment)]
mod xrg_view;
#[cfg(xrg_experiment)]
mod xrs_compile;
#[cfg(xrg_experiment)]
mod xrs_profile;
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

/// Cumulative counters for SceneView3D color passes on this renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneDrawStats {
    /// Optional scene-query work. These counters never require a GPU readback.
    pub ray_frames: u64,
    pub ray_instances: u64,
    pub ray_triangles: u64,
    pub ray_mesh_builds: u64,
    pub ray_gpu_poses: u64,
    pub ray_blas_refits: u64,
    pub ray_tlas_refits: u64,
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
    /// Candidate rows before GPU frustum tests. No visibility readback.
    pub gpu_frustum_candidates: u64,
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
    pub shared_depth_draws: u64,
    /// Adjacent equivalent ranges consumed by the preceding indirect draw.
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
    /// Total pixels filtered below full resolution by the bloom pyramid.
    pub bloom_pixels: u64,
    /// Bloom texture allocations, including new viewport sizes and levels.
    pub bloom_target_allocations: u64,
    /// Quarter-resolution lens flare passes and their pixel work.
    pub lens_flare_passes: u64,
    pub lens_flare_pixels: u64,
    /// Highlight passes exclusive to the flare and viewports that shared bloom's highlights.
    pub lens_flare_highlight_passes: u64,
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
    pub(super) reconstruction: reconstruct::Reconstruction,
    #[cfg(all(xrg_experiment, xrg_live))]
    pub(crate) frame_controller: Option<Box<xrg_frame::Controller>>,
    pub(crate) triangle_path: world::TrianglePath,
    pub(crate) triangle_calibration: Option<render_world::calibration::Calibration>,
    pub(crate) world_textures: world::budget::Pool,
    #[cfg(any(target_os = "ios", all(test, not(target_arch = "wasm32"))))]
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
    scene: Option<SceneGpu>,
    #[cfg(target_os = "macos")]
    pub(super) initial_indices_prepared: bool,
    native_anisotropy: bool,
    compute_instances: bool,
    indirect_instances: bool,
    indirect_depth: bool,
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

enum DrawTarget<'a> {
    Viewport {
        cubes: &'a [ProbeCube],
        sample: Option<&'a AaSample>,
        owner: effect_history::Owner<'a>,
        captures: &'a CaptureViews,
        inline: Option<InlineViewport<'a>>,
        retain_display: bool,
        scissor: Option<[f64; 4]>,
        extension_redraw: Option<&'a std::cell::Cell<bool>>,
        panels: &'a [&'a spatial_capture::Panel],
    },
    ColorCapture {
        cubes: &'a [ProbeCube],
        inputs: &'a CaptureViews,
        geometry: Option<NamedGeometry<'a>>,
        renderables: CaptureRenderables,
        models: &'a CaptureModels,
        pipeline_state: CapturePipelineState,
        region: CaptureRegion,
        depth_clear: f32,
        depth_format: wgpu::TextureFormat,
        stencil: Option<&'a StencilPass>,
        override_material: Option<&'a Arc<CaptureMaterial>>,
        augment: Option<&'a CaptureAugment>,
        shader_constants: &'a CaptureShaderConstants,
        composite: Option<CompositeInput<'a>>,
        extension: Option<CaptureExtension<'a>>,
        shared: Option<SharedCaptureStage<'a>>,
        multisample: Option<CaptureMultisample<'a>>,
        samples: multisampling::SampleCount,
        loads: CaptureLoads,
        discard_depth_stencil: bool,
        attachment_blends: Option<&'a Arc<[xrack_runtime::scene_effect::CaptureAttachmentBlend]>>,
        panels: &'a [&'a spatial_capture::Panel],
    },
    Reflection(
        Option<ReflectionParticles<'a>>,
        &'a CaptureViews,
        Option<&'a FrozenItemTextures>,
        &'a [&'a spatial_capture::Panel],
    ),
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
    staging: Option<wgpu::util::StagingBelt>,
    direct_writes: u64,
    // Only probe primary memory once after a busy map. Subsequent writes
    // in this submission go to the ordered staging belt.
    mapping_busy: bool,
}

impl SceneUploads {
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
        let Some(size) = size.filter(|_| self.next < LIMIT && SceneUploads::supported(device))
        else {
            return (
                buffer(
                    device,
                    label,
                    bytes,
                    wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                ),
                true,
            );
        };

        let create = || UniformUpload {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.get(),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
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
    commands: wgpu::RenderBundle,
    merged: u64,
    triangle_batches: u64,
    indirect: u64,
    draws: u64,
    instances: u64,
    vertices: u64,
}

struct MeshBundlePass<'a> {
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
            pass.execute_bundle(&recorded.commands);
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
        cache.truncate(RETAINED_MESH_VIEWS - 1);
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
        parts: vec![GpuPart {
            material_slot: 0,
            joined: false,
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
    ) -> Self {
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
        Self {
            depth_pyramid: None,
            opaque_bundles: VecDeque::new(),
            transparent_bundles: VecDeque::new(),
            default_bindings: VecDeque::new(),
            uploads: Default::default(),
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
        }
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

impl SceneRenderer {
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
        let info = adapter.get_info();
        scene.indirect_depth =
            info.backend != wgpu::Backend::Dx12 || info.device_type != wgpu::DeviceType::Cpu;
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
        self.postprocess.effects.images.borrow_mut().prune();
        if let Some(scene) = &mut self.scene {
            scene.environment.begin_frame();
            scene.camera_uploads.next = 0;
            scene.shadow_uploads.next = 0;
            scene.lights.reset_live(false);
            scene.uploads.mapping_busy = false;
            scene.deformations.begin_frame();
            scene.instances.begin_frame();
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
        self.reconstruction.finish(submitted);
        self.reflections.finish_frame(submitted);
        self.stats.reflection_cubemap_bytes = self.reflections.resident_bytes();
        self.stats.reflection_size_reductions = self.reflections.size_reductions;
        self.shadow_cameras.finish_frame(submitted);
        self.color_captures.finish_frame(submitted);
        self.extension_redraws.finish_frame(submitted);
        self.postprocess.effects.history.finish_frame(submitted);
        self.postprocess.effects.clocks.finish_frame(submitted);
        let images = self.postprocess.effects.images.borrow();
        self.stats.material_mip_levels_uploaded = images.mip_levels_uploaded;
        self.stats.material_block_bytes_uploaded = images.block_bytes_uploaded;
        self.stats.scene_image_uploads = images.uploads;
        self.stats.scene_capture_projection_uploads =
            self.postprocess.effects.projections.borrow().uploads;
        if let Some(scene) = &mut self.scene {
            self.stats.material_anisotropic_samplers = scene.meshes.materials.anisotropic_samplers;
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
        self.animated_effects
    }

    pub(super) fn finish_uploads(&mut self, encoder: &wgpu::CommandEncoder) {
        if let Some(scene) = &mut self.scene {
            scene.uploads.finish(encoder);
            self.stats.shared_scene_writes = scene.uploads.direct_writes;
        }
    }

    pub(super) fn discard_recorded_passes(&mut self) {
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
            DrawTarget::Viewport {
                cubes,
                sample,
                owner,
                captures: &captures.ready,
                inline: None,
                retain_display: retain_display
                    && !node.boolean("collision-debug", false)
                    && !node.properties.contains_key("__xr-physics-debug-lines"),
                scissor,
                extension_redraw: Some(&extension_redraw),
                panels: &viewport_panels,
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
            DrawTarget::Viewport {
                cubes: &[],
                sample: None,
                owner,
                captures: &CaptureViews::default(),
                inline: Some(InlineViewport { origin, geometry }),
                retain_display: false,
                scissor,
                extension_redraw: None,
                panels: &[],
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
                            DrawTarget::ColorCapture {
                                cubes,
                                inputs: &inputs,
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
                                multisample: msaa_color.as_ref().map(|color| CaptureMultisample {
                                    color,
                                    samples,
                                    reload: &reload_samples,
                                    keep_samples: index < stage.subpasses.len(),
                                }),
                                loads: work.loads,
                                discard_depth_stencil: discard_after == Some(index),
                                panels: &stage_panels,
                                attachment_blends: draw_geometry
                                    .is_some()
                                    .then_some(draw.attachment_blends)
                                    .filter(|blends| !blends.is_empty()),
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
                        DrawTarget::Reflection(
                            face_particles,
                            face_inputs,
                            step.frozen_inputs.as_ref().map(|frozen| &frozen.items),
                            &panels,
                        ),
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

    fn draw_target(
        &mut self,
        node: &Node,
        mut ctx: GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        path: &[usize],
        camera: Option<SceneCamera>,
        kind: DrawTarget<'_>,
    ) -> Option<Rc<DisplayFrame>> {
        let reflection = matches!(kind, DrawTarget::Reflection(..));
        let panels = match kind {
            DrawTarget::ColorCapture { panels, .. }
            | DrawTarget::Viewport { panels, .. }
            | DrawTarget::Reflection(_, _, _, panels) => panels,
        };
        let (inline, scissor) = match &kind {
            DrawTarget::Viewport {
                inline, scissor, ..
            } => (*inline, *scissor),
            _ => (None, None),
        };
        let inline_origin = inline.map(|viewport| viewport.origin);
        let (
            named_geometry,
            source_filter,
            override_material,
            mut pipeline_state,
            region,
            depth_clear,
            stencil,
            shared,
        ) = match kind {
            DrawTarget::ColorCapture {
                geometry,
                renderables,
                override_material,
                pipeline_state,
                region,
                depth_clear,
                stencil,
                shared,
                ..
            } => (
                geometry,
                renderables,
                override_material,
                pipeline_state,
                region,
                depth_clear,
                stencil,
                shared,
            ),
            _ => (
                None,
                CaptureRenderables::All,
                None,
                CapturePipelineState::default(),
                CaptureRegion::Full,
                1.0,
                None,
                None,
            ),
        };
        let attachment_blends = match kind {
            DrawTarget::ColorCapture {
                attachment_blends, ..
            } => attachment_blends,
            _ => None,
        };
        let all_models = CaptureModels::default();
        let models = match kind {
            DrawTarget::ColorCapture { models, .. } => models,
            _ => &all_models,
        };
        let load_shared = shared.is_some_and(|stage| stage.load);
        let history = match kind {
            DrawTarget::ColorCapture { loads, .. } => loads,
            _ => CaptureLoads::default(),
        };
        let load_color = load_shared || history.color;
        let capture_multisample = match kind {
            DrawTarget::ColorCapture { multisample, .. } => multisample,
            _ => None,
        };
        let keep_capture_samples = capture_multisample.is_some_and(|capture| capture.keep_samples);
        if let Some(capture) = capture_multisample
            && capture.reload.replace(false)
        {
            self.capture_color_reload.record(
                ctx.device,
                ctx.encoder,
                ctx.target,
                capture.color,
                capture.samples,
            );
        }
        let discard_depth_stencil = matches!(
            kind,
            DrawTarget::ColorCapture {
                discard_depth_stencil: true,
                ..
            }
        );
        let stencil_ops = |first, discard| {
            stencil.and_then(|pass| pass.operations_with_store(first, capture_store(discard)))
        };

        let custom_clear = depth_clear != 1.0;
        let reverse_depth = camera.is_some_and(|camera| camera.reverse_depth());
        let depth_clear = if reverse_depth {
            1.0 - depth_clear
        } else {
            depth_clear
        };
        let initial_depth = if load_shared || history.depth_stencil {
            wgpu::LoadOp::Load
        } else {
            wgpu::LoadOp::Clear(depth_clear)
        };
        let supplied_depth = shared
            .map(|stage| stage.depth)
            .or(stencil.map(|pass| &pass.view));
        let depth_format = match kind {
            DrawTarget::ColorCapture { depth_format, .. } => depth_format,
            _ => DEPTH_FORMAT,
        };
        let offscreen = !matches!(kind, DrawTarget::Viewport { .. });
        let depthless = !offscreen && !node.boolean("depth-test", true);
        if depthless {
            pipeline_state.depth_compare = Some(CaptureDepthCompare::Always);
            pipeline_state.depth_write = Some(false);
        }
        let viewport_extensions = if !offscreen && inline_origin.is_none() {
            extensions::ViewExtensions::for_names(node.strings("render-extensions"))
        } else {
            extensions::ViewExtensions::default()
        };
        let extensions = match kind {
            DrawTarget::ColorCapture {
                extension: Some(extension),
                ..
            } => extension.extensions,
            _ => &viewport_extensions,
        };
        let requested_raster = if !offscreen && camera.is_some() {
            supersampling::extent(
                ctx.device,
                ctx.size,
                node.float("supersampling").unwrap_or(1.0),
            )
        } else {
            ctx.size
        };
        let region = if offscreen {
            region
        } else {
            CaptureRegion::scissor(scissor, requested_raster)
                .translated(inline_origin.unwrap_or([0, 0]))
        };
        let display_region = CaptureRegion::scissor(scissor, ctx.size);
        if !offscreen {
            pipeline_state.wireframe = node.boolean("debug-wireframe", false);
        }
        let diagnostic = if offscreen {
            MaterialDebug::None
        } else {
            MaterialDebug::from_node(node)
        };
        let debug_material = diagnostic.active();
        let ground_grid = if offscreen || debug_material {
            None
        } else {
            grid::GridSettings::from_node(node)
        };
        let shadow_debug = if offscreen {
            Default::default()
        } else {
            shadow_debug::Settings::from_node(node)
        };
        let blend_constant = pipeline_state
            .blend_constant
            .or_else(|| {
                attachment_blends
                    .is_some_and(|blends| blends.iter().any(|blend| blend.uses_constant()))
                    .then_some(Color(0))
            })
            .map(gpu_blend_constant);
        let (scene_cubes, sample, captured_particles, owner, captures, composite, retain_display) =
            match kind {
                DrawTarget::Viewport {
                    cubes,
                    sample,
                    owner,
                    captures,
                    retain_display,
                    ..
                } => {
                    let composite = camera.filter(|_| !region.is_empty()).and_then(|camera| {
                        CompositeInput::from_node(node, camera, captures, &self.item_textures)
                    });
                    (
                        cubes,
                        sample,
                        None,
                        Some(owner),
                        Some(captures),
                        composite,
                        retain_display,
                    )
                }
                DrawTarget::ColorCapture {
                    cubes,
                    inputs,
                    composite,
                    ..
                } => (cubes, None, None, None, Some(inputs), composite, false),
                DrawTarget::Reflection(particles, captures, _, _) => {
                    (&[][..], None, particles, None, Some(captures), None, false)
                }
            };
        let model = match node.properties.get("model") {
            Some(Value::SceneObjects(model)) => Some(model),
            _ => None,
        };
        let capture_extensions = match kind {
            DrawTarget::ColorCapture {
                extension: Some(extension),
                ..
            } => camera.and_then(|camera| {
                extensions.begin(
                    (
                        extension.owner.id,
                        extension.owner.capture,
                        extension.revision,
                    ),
                    (region.camera(camera), camera, ctx.size, region),
                    &mut ctx,
                    queue,
                    (
                        extension.redraw,
                        captures,
                        model.map(Arc::as_ref),
                        &mut self.transient_textures,
                        &self.world_textures,
                        false,
                        false,
                        false,
                    ),
                )
            }),
            _ => None,
        };
        let capture_mesh_draws = capture_extensions
            .as_ref()
            .is_some_and(|extensions| extensions.has_mesh_draws());
        let renderables = if !source_filter.includes_3d() || override_material.is_none() {
            source_filter
        } else if named_geometry.is_some() {
            CaptureRenderables::Opaque
        } else {
            CaptureRenderables::All
        };
        let geometry = if region.is_empty() {
            None
        } else if let Some(viewport) = inline {
            Some(viewport.geometry.clone())
        } else {
            model
                .filter(|_| source_filter.includes_3d() || capture_mesh_draws)
                .zip(camera.as_ref())
                .map(|(model, camera)| {
                    let geometry = model.render_geometry(
                        camera,
                        xrack_runtime::scene3d::SceneLodFade::from_node(node),
                    );
                    let material = source_filter
                        .includes_3d()
                        .then_some(override_material)
                        .flatten();
                    geometry
                        .for_capture(model, camera.layer_mask(), source_filter, material, models)
                        .with_section_caps(camera, source_filter)
                })
        };
        let lod_geometry = model
            .filter(|model| !region.is_empty() && geometry.is_none() && model.has_subtree_lods())
            .zip(camera.as_ref())
            .map(|(model, camera)| {
                model.render_geometry(
                    camera,
                    xrack_runtime::scene3d::SceneLodFade::from_node(node),
                )
            });
        let selection = geometry.as_deref().or(lod_geometry.as_deref());
        let lod_fade = geometry.as_ref().is_some_and(|geometry| geometry.lod_fade);
        let objects = geometry
            .as_ref()
            .map(|geometry| geometry.objects())
            .filter(|objects| !objects.is_empty());
        let object_count = objects.map_or(0, |objects| objects.len());
        let (layer_count, eligibility) = geometry.as_ref().zip(camera.as_ref()).map_or(
            (object_count, None),
            |(geometry, camera)| {
                let mut layers = geometry.layer_visibility(camera.layer_mask());
                if reflection && let Some(casters) = geometry.reflection_visibility() {
                    layers = Some(layers.as_ref().map_or_else(
                        || casters.clone(),
                        |layers| SceneVisibility::intersect(layers, &casters),
                    ));
                }
                let layer_count = layers
                    .as_ref()
                    .map_or(object_count, |mask| mask.visible_count());
                let distance = geometry.distance_visibility(camera.eye_position());
                let eligible = match (layers, distance) {
                    (Some(layers), Some(distance)) => {
                        Some(SceneVisibility::intersect(&layers, &distance))
                    }
                    (layers, distance) => layers.or(distance),
                };
                (layer_count, eligible)
            },
        );
        let eligible_count = eligibility
            .as_ref()
            .map_or(object_count, |mask| mask.visible_count());
        self.stats.layer_filtered_instances = self
            .stats
            .layer_filtered_instances
            .saturating_add((object_count - layer_count) as u64);
        self.stats.distance_filtered_instances = self
            .stats
            .distance_filtered_instances
            .saturating_add((layer_count - eligible_count) as u64);
        let viewport_visibility = if offscreen {
            None
        } else {
            model
                .zip(geometry.as_ref())
                .zip(viewport_models(node))
                .and_then(|((model, geometry), models)| geometry.model_visibility(model, models))
        };
        let eligibility = match (eligibility, viewport_visibility) {
            (Some(eligible), Some(selection)) => {
                Some(SceneVisibility::intersect(&eligible, &selection))
            }
            (eligible, selection) => eligible.or(selection),
        };
        let has_geometry = eligibility
            .as_ref()
            .map_or(object_count, |mask| mask.visible_count())
            != 0;
        #[cfg(all(xrg_experiment, xrg_live))]
        let mut trace_stages = xrg_frame::Stages::start();
        let particle_sample_start = (!offscreen
            && self
                .viewport_collector
                .particles
                .as_ref()
                .is_some_and(|stats| stats.budget != 0))
        .then(std::time::Instant::now);
        let particle_draw = camera
            .as_ref()
            .filter(|_| !reflection && !region.is_empty() && models.includes_particles())
            .and_then(|camera| {
                if offscreen {
                    ParticleDraw::sample_with_capture_material(
                        node,
                        camera,
                        selection,
                        source_filter,
                        override_material,
                    )
                } else {
                    let work = self
                        .viewport_collector
                        .particles
                        .as_mut()
                        .map(|stats| stats.emitters.as_mut_slice())
                        .unwrap_or_default();
                    ParticleDraw::sample_viewport(node, camera, selection, work)
                }
            });
        let particle_sampling = particle_sample_start
            .zip(particle_draw.as_ref())
            .map(|(start, _)| start.elapsed());
        let particles = captured_particles
            .map(|particles| particles.draw)
            .or(particle_draw.as_ref());
        let has_particles = particles.is_some();
        let has_model_particles =
            particles.is_some_and(|draw| draw.model_meshes().next().is_some());
        let has_drawables = has_geometry
            || has_particles
            || composite.is_some()
            || ground_grid.is_some()
            || !extensions.is_empty();
        self.stats.lod_objects = self.stats.lod_objects.saturating_add(
            geometry
                .as_ref()
                .map_or(0, |geometry| geometry.lod_objects as u64),
        );
        let background = background(node);
        let [r, g, b] = linear_rgb(background);
        let alpha = if reflection {
            1.0
        } else {
            f64::from(background.0.to_be_bytes()[3]) / 255.0
        };
        let clear = wgpu::Color {
            r: r * alpha,
            g: g * alpha,
            b: b * alpha,
            a: alpha,
        };
        let environment = EnvironmentInput::from_node(node);
        let has_material_probes = geometry
            .as_ref()
            .is_some_and(|geometry| !geometry.material_probe_rows().is_empty())
            || particles.is_some_and(|draw| draw.model_meshes().any(Mesh3D::has_material_probe));
        let ordered_skybox = source_filter == CaptureRenderables::Skybox;
        let sky = (!debug_material)
            .then(|| {
                if ordered_skybox {
                    SkyboxInput::for_stage(node, environment.as_ref())
                } else {
                    SkyboxInput::from_node(node, environment.as_ref())
                }
            })
            .flatten();
        let skybox = sky.is_some();
        let fog_volumes = if debug_material || reflection {
            Vec::new()
        } else {
            volumetric_fog::prepare(node, camera.as_ref(), model.map(Arc::as_ref), selection)
        };
        let fog_background = !fog_volumes.is_empty();

        let include_live_probes =
            !matches!(kind, DrawTarget::ColorCapture { cubes, .. } if cubes.is_empty());
        let view_probes = camera.filter(|_| !reflection).and_then(|camera| {
            viewport_reflections(
                node,
                model.map(Arc::as_ref),
                selection,
                camera.layer_mask(),
                include_live_probes,
            )
        });
        let probes = view_probes.as_ref();
        let debug_probes = !offscreen
            && camera.is_some_and(|camera| {
                probes.is_some_and(|probes| {
                    probes
                        .iter()
                        .any(|probe| probe_debug::visible(probe, camera.layer_mask()))
                })
            });
        let retain_display = retain_display && !debug_probes && !shadow_debug.active();
        let composite_alpha = alpha < 1.0 && (camera.is_none() || !skybox);
        let mut post = if debug_material {
            PostSettings::unprocessed(composite_alpha)
        } else {
            PostSettings::from_node(
                node,
                camera.is_some()
                    && (environment.is_some()
                        || skybox
                        || has_material_probes
                        || probes.is_some() && has_geometry),
                has_geometry || has_model_particles,
                composite_alpha,
            )
        };
        if !offscreen && matches!(ctx.format, HDR_FORMAT | wgpu::TextureFormat::Rgba32Float) {
            post.require_linear_intermediate();
        }
        if depthless {
            post.focus = None;
        }
        let trace_rays = !offscreen
            && !debug_material
            && !depthless
            && inline_origin.is_none()
            && !load_color
            && objects.is_some()
            && ray::enabled();
        if trace_rays {
            post.require_linear_intermediate();
        }
        let retain_depth = trace_rays
            || shared.is_some()
            || !panels.is_empty()
            || extensions.needs_depth(offscreen)
            || !offscreen && (debug_probes || post.focus.is_some() || post.needs_effect_depth());
        let raster_size =
            if (has_drawables || skybox || fog_background) && (offscreen || !region.is_empty()) {
                requested_raster
            } else {
                ctx.size
            };
        // Restrict reconstruction to a simple opaque presentation. Captures,
        // caches and authored AA retain their own texture and history contracts.
        let reconstruction = if self.reconstruction.enabled()
            && !offscreen
            && !retain_display
            && !load_color
            && !debug_material
            && !debug_probes
            && !shadow_debug.active()
            && inline_origin.is_none()
            && panels.is_empty()
            && composite.is_none()
            && !has_particles
            && !skybox
            && !fog_background
            && extensions.is_empty()
            && raster_size == ctx.size
            && sample.is_none()
            && ctx.format == COLOR_FORMAT
            && has_drawables
            && !region.is_empty()
            && post.reconstructible(display_region)
            && !node.boolean("cache-rendering", false)
        {
            owner.zip(camera).and_then(|(owner, camera)| {
                self.reconstruction
                    .plan(owner, camera, ctx.size, display_region)
            })
        } else {
            None
        };
        let (raster_size, region) = reconstruction.as_ref().map_or((raster_size, region), |r| {
            (r.size, CaptureRegion::scissor(scissor, r.size))
        });
        let prepare_pass = |pass: &mut RecordedRenderPass<'_>| {
            if let Some(stencil) = stencil {
                stencil.set_reference(pass);
            }
            if let Some(constant) = blend_constant {
                pass.set_blend_constant(constant);
            }
            region.clip(pass);
        };
        if !offscreen {
            self.stats.last_texture_size = ctx.size;
            self.stats.last_raster_size = raster_size;
            if geometry
                .as_ref()
                .is_some_and(|geometry| geometry.raster_size() > 0.0)
                && let Some(handle) = node.geometry_handle()
            {
                handle.publish_scene_raster(raster_size);
            }
            self.stats.last_sample_count = 1;
            self.stats.raster_pixels = self
                .stats
                .raster_pixels
                .saturating_add(u64::from(raster_size[0]) * u64::from(raster_size[1]));
        }
        let supersampled = raster_size != ctx.size;
        let motion_history = match sample {
            Some(AaSample::Temporal(sample)) => sample.motion.as_ref(),
            _ => reconstruction
                .as_ref()
                .and_then(|plan| plan.motion.as_ref()),
        };
        let Some(camera) = camera.filter(|_| {
            (offscreen || !region.is_empty())
                && (debug_probes
                    || has_drawables
                    || !panels.is_empty()
                    || environment.is_some()
                    || skybox
                    || fog_background)
        }) else {
            if inline_origin.is_some() || load_shared {
                return None;
            }
            if discard_depth_stencil && supplied_depth.is_some() {
                record_capture_depth_discard(&mut self.stats, stencil);
            }
            if let Some(named) = named_geometry {
                drop(
                    named.begin(
                        ctx.encoder,
                        supplied_depth,
                        (
                            depth_clear,
                            shared,
                            history,
                            !panels.is_empty(),
                            discard_depth_stencil,
                        ),
                        stencil,
                        named
                            .combined
                            .then_some((ctx.target, clear, capture_multisample)),
                    ),
                );
                return None;
            }
            if let Some(history) = motion_history {
                *history.borrow_mut() = Default::default();
            }
            let post_target = (!offscreen
                && (supersampled || post.needs_target() || sample.is_some()))
            .then(|| {
                self.postprocess.target(
                    ctx.device,
                    raster_size,
                    post.uses_linear_intermediate(),
                    supersampled,
                )
            });
            let target = post_target.as_ref().unwrap_or(ctx.target);
            viewport_pass(
                ctx.encoder,
                capture_multisample.map_or(target, |capture| capture.color),
                capture_multisample.map(|_| target),
                supplied_depth,
                shared.is_some() && !discard_depth_stencil,
                (
                    (!load_color).then_some(clear),
                    initial_depth,
                    stencil_ops(!load_shared, discard_depth_stencil),
                ),
                keep_capture_samples,
            );
            if let Some(source) = &post_target {
                return self.resolve_postprocessing(
                    &mut ctx,
                    queue,
                    (source, Some(raster_size)),
                    (None, None, captures, None),
                    (post, sample, None, owner, retain_display),
                );
            }
            return retain_display.then(|| self.postprocess.pin_direct(ctx.target));
        };
        let clip_offset = if let Some(plan) = &reconstruction {
            [
                2. * plan.offset[0] / raster_size[0] as f32,
                -2. * plan.offset[1] / raster_size[1] as f32,
            ]
        } else {
            sample.map_or([0.; 2], |sample| sample.clip_offset(raster_size))
        };
        let culling_camera = if reconstruction.is_some() || sample.is_some() {
            camera.with_clip_offset(clip_offset)
        } else {
            camera
        };
        let raster_camera = region.camera(culling_camera);
        let mut prepared_extensions = match kind {
            DrawTarget::Viewport {
                extension_redraw: Some(redraw),
                ..
            } => extensions.begin(
                (
                    node.element_id(),
                    None,
                    node.int("render-extension-revision").unwrap_or(0),
                ),
                (raster_camera, camera, raster_size, region),
                &mut ctx,
                queue,
                (
                    redraw,
                    captures,
                    model.map(Arc::as_ref),
                    &mut self.transient_textures,
                    &self.world_textures,
                    !node.boolean("multisampling", false),
                    node.boolean("shadows", false) && camera.sections().is_empty(),
                    !depthless && node.text("oit-method") != Some("sorted"),
                ),
            ),
            DrawTarget::ColorCapture { .. } => capture_extensions,
            _ => None,
        };
        let has_requested_mesh_draws = prepared_extensions
            .as_ref()
            .is_some_and(|extensions| extensions.has_mesh_draws());
        // Both passes share one frustum query of the viewport's eligible
        // rows. A takeover narrows only the built-in pass.
        let replay_eligibility = if has_requested_mesh_draws {
            eligibility.clone()
        } else {
            None
        };
        let eligibility = if let Some(extensions) = &mut prepared_extensions {
            extensions.apply_takeovers(model.map(Arc::as_ref).zip(geometry.as_deref()), eligibility)
        } else {
            eligibility
        };
        let extensions = prepared_extensions;
        let known_inputs = extensions.as_ref().is_none_or(|e| e.managed_world());
        let eligible_count = eligibility
            .as_ref()
            .map_or(object_count, |mask| mask.visible_count());
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("visibility");
        let has_geometry = eligible_count != 0;
        let scene = self.scene.get_or_insert_with(|| {
            SceneGpu::new(
                ctx.device,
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
        let augment = match kind {
            DrawTarget::ColorCapture { augment, .. } => augment,
            _ => None,
        };
        let default_constants = CaptureShaderConstants::default();
        let shader_constants = match kind {
            DrawTarget::ColorCapture {
                shader_constants, ..
            } => shader_constants,
            _ => &default_constants,
        };
        scene.pipelines.capture_shader_constants = shader_constants.clone();
        scene.pipelines.capture_augment = augment.map(|augment| augment.source.clone());
        scene.pipelines.capture_augment_color = augment.is_some_and(|augment| augment.writes_color);
        if let DrawTarget::Reflection(_, _, Some(items), _) = kind {
            scene.meshes.materials.items.clone_from(&items.views);
        } else {
            scene.meshes.materials.items.clone_from(&self.item_textures);
        }
        if let Some(captures) = captures {
            scene.meshes.materials.captures.clone_from(captures);
        } else {
            scene.meshes.materials.captures.clear();
        }
        let augment_slots = augment.map_or(0, |augment| augment.textures.len());
        scene
            .pipelines
            .prepare_augment_layout(ctx.device, augment_slots);
        scene.pipelines.capture_augment_slots = augment_slots;
        let augment_textures = augment.filter(|_| augment_slots != 0).map(|augment| {
            let materials = &scene.meshes.materials;
            let (flags, views, _) = materials.external_textures(
                ctx.device,
                queue,
                &augment.textures,
                augment_slots,
                false,
            );
            let projections =
                materials.external_projections(ctx.device, &augment.textures, augment_slots);
            (flags, views, projections)
        });
        let raster = RasterMode::select(ctx.device, pipeline_state.wireframe);
        let selected = InstanceSelection {
            id: node.text("selected-object").unwrap_or_default().to_owned(),
            rows: model.map_or_else(Vec::new, |model| {
                model.resolve_nodes(node.strings("selected-nodes"))
            }),
        };
        let instances = objects
            .filter(|_| has_geometry || has_requested_mesh_draws)
            .map(|objects| {
                scene.instances.get(
                    (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                    objects,
                    &selected,
                )
            });
        let culling_filter = if has_requested_mesh_draws {
            &replay_eligibility
        } else {
            &eligibility
        };
        // Preserve the original scene for picking, shadows and auxiliary
        // passes. Each material run keeps its own stable output slice.
        let keep_casters = node.boolean("shadows", false);
        scene.instances.retain_shadow_rows(keep_casters);
        // WARP can lose the device when the same indirect commands feed
        // auxiliary depth and color. Use the existing CPU visibility mask
        // for these views, including the mixed-material planning path.
        let requested_depth = node.boolean("depth-prepass", false);
        let ambient_occlusion = node.boolean("ambient-occlusion", false);
        let indirect = self.indirect_instances
            && (self.indirect_depth || !(requested_depth || ambient_occlusion));
        let gpu_plan = if indirect
            && !offscreen
            && !depthless
            && raster == RasterMode::Fill
            && !lod_fade
            && probes.is_none()
            && known_inputs
            && culling_filter.is_none()
            && culling_camera.sections().is_empty()
            && culling_camera.frustum_culling(node)
            && let Some((set, objects)) = instances.as_ref().zip(objects)
            && set.supports_gpu_frustum()
        {
            scene.instances.frustum_plan(
                (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                set,
                objects,
                &mut scene.meshes,
                &culling_camera,
                &mut self.stats,
            )
        } else {
            None
        };
        if let Some(plan) = &gpu_plan {
            let hit = scene.instances.hit;
            if !hit {
                self.stats.gpu_frustum_batches += plan.draws.len() as u64;
                self.stats.gpu_frustum_dispatches += 1;
                self.stats.gpu_frustum_candidates += object_count as u64;
            }
            if hit {
                self.stats.xrg_visibility_hits += 1;
            }
        }
        // A rigid stream with no auxiliary CPU consumers can cull entirely
        // on the device. Mixed streams use their full visibility mask below.
        let gpu_plan = if gpu_plan.is_none()
            && instances::batch_materials()
            && indirect
            && !offscreen
            && !depthless
            && raster == RasterMode::Fill
            && !lod_fade
            && probes.is_none()
            && known_inputs
            && culling_filter.is_none()
            && culling_camera.sections().is_empty()
            && culling_camera.frustum_culling(node)
            && !ambient_occlusion
            && !keep_casters
            && let Some((set, rows)) = instances.as_ref().zip(objects)
            && set.rigid_stream()
        {
            scene.instances.mixed_plan(
                (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                (set, rows.as_ref()),
                (None, None),
                &mut scene.meshes,
                &culling_camera,
                &mut self.stats,
            )
        } else {
            gpu_plan
        };
        let culled = geometry
            .as_ref()
            .zip(instances.as_ref())
            .filter(|_| gpu_plan.is_none() && culling_camera.frustum_culling(node))
            .map(|(model, set)| {
                scene
                    .instances
                    .visibility(model, set, &culling_camera, culling_filter.as_ref())
            })
            .or_else(|| culling_filter.clone());
        let mesh_draws = extensions.as_ref().map_or_else(Vec::new, |extensions| {
            extensions.mesh_draws(
                model.map(Arc::as_ref).zip(geometry.as_deref()),
                culled.as_ref(),
            )
        });
        let culled = if has_requested_mesh_draws {
            match (culled, eligibility.as_ref()) {
                (Some(culled), Some(eligible)) => {
                    Some(SceneVisibility::intersect(&culled, eligible))
                }
                (culled, eligible) => culled.or_else(|| eligible.cloned()),
            }
        } else {
            culled
        };
        let all = SceneVisibility::all(object_count);
        let visibility = culled.as_deref().unwrap_or(&all);
        let prepared = (!mesh_draws.is_empty()).then(|| {
            let mut prepared = culled
                .clone()
                .unwrap_or_else(|| Arc::new(SceneVisibility::all(object_count)));
            for draw in &mesh_draws {
                prepared = SceneVisibility::union(&prepared, &draw.visibility);
            }
            prepared
        });
        let prepared_visibility = prepared.as_deref().unwrap_or(visibility);
        #[cfg(target_os = "macos")]
        if !self.initial_indices_prepared
            && !offscreen
            && SceneUploads::supported(ctx.device)
            && let Some(objects) = objects
            && prepared_visibility.visible_count() != 0
        {
            self.initial_indices_prepared = true;
            prepare_draw_indices(
                prepared_visibility
                    .runs(0..objects.len() as u32)
                    .flatten()
                    .map(|index| &objects[index as usize].mesh),
            );
        }
        let material_meshes = geometry
            .as_ref()
            .into_iter()
            .flat_map(|geometry| {
                geometry.material_probe_rows().iter().filter_map(|&row| {
                    prepared_visibility
                        .contains(row)
                        .then(|| &geometry.objects()[row as usize].mesh)
                })
            })
            .chain(particles.into_iter().flat_map(|draw| draw.model_meshes()));
        let has_custom_blend = particles.is_some_and(ParticleDraw::has_custom_blend);
        let visible_transparency = renderables.includes(true)
            && instances
                .as_ref()
                .is_some_and(|set| set.has_visible_transparency(visibility));
        let ordered_material = renderables.includes(true)
            && instances
                .as_ref()
                .is_some_and(|set| set.requires_sorted_transparency(visibility));
        let oit_method = (!offscreen).then(|| node.text("oit-method")).flatten();
        let force_direct = depthless
            || oit_method == Some("sorted")
            || pipeline_state.blend.is_some()
            || pipeline_state.depth_write == Some(true)
            || pipeline_state.color_write_mask != 15;
        let model_transparency = renderables.includes(true)
            && particles.is_some_and(ParticleDraw::has_model_transparency);
        let wants_weighted = oit_method.map_or_else(
            || node.boolean("order-independent-transparency", false),
            |mode| matches!(mode, "weighted" | "linked-list"),
        );
        let world_alpha = extensions.as_ref().is_some_and(|e| e.has_world_alpha());
        let weighted = !force_direct
            && (world_alpha
                || model_transparency
                || (wants_weighted
                    && (!ordered_material && visible_transparency
                        || (reflection || !ordered_material)
                            && particles.is_some_and(ParticleDraw::has_source_over))));
        let direct_models = force_direct && model_transparency;
        let weighted_meshes = weighted && !ordered_material;
        let sorted_meshes = !depthless && visible_transparency && !weighted_meshes;
        // Reuse an explicitly requested scene prepass. Opting in can
        // also request the prepass for large imported triangle streams.
        static MODE: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
        let depth_policy = MODE.get_or_init(|| std::env::var_os("XRACK_SCENE_HIZ"));
        let scene_hiz = depth_policy.as_deref() != Some(std::ffi::OsStr::new("0"))
            && self.storage_geometry
            && self.triangle_path != world::TrianglePath::Hardware
            && !offscreen
            && !depthless
            && inline_origin.is_none()
            && extensions.is_none()
            && depth_format == DEPTH_FORMAT
            && matches!(initial_depth, wgpu::LoadOp::Clear(_))
            && (requested_depth || depth_policy.as_deref() == Some(std::ffi::OsStr::new("1")))
            && objects.is_some_and(|rows| {
                rows.iter().enumerate().any(|(i, obj)| {
                    visibility.contains(i as u32)
                        && matches!(obj.mesh, Mesh3D::Imported(_))
                        && obj.mesh.influences().is_none()
                        && obj.mesh.morph_geometry().is_none()
                        && self
                            .triangle_path
                            .wants(obj.mesh.vertices().len().div_ceil(96) as u32)
                })
            });
        let (prepasses, scene_depth_prepass) = instances
            .as_ref()
            .filter(|_| stencil.is_none() && pipeline::uses_material_prepass(pipeline_state))
            .zip(objects)
            .map_or(([false; 2], false), |(set, objects)| {
                let explicit = set.visible_prepasses(visibility, objects, renderables);
                (
                    explicit,
                    !offscreen
                        && (requested_depth || (scene_hiz && !explicit[0]))
                        && set.has_visible_scene_depth(visibility, objects),
                )
            });
        let opaque_prepass = prepasses[0] || scene_depth_prepass;
        let mut effects = ScreenSettings::default();
        if !offscreen && !debug_material && !depthless {
            let replacement_surfaces = mesh_draws.iter().any(|draw| {
                draw.material.as_ref().is_some_and(|replacement| {
                    let material = replacement.material();
                    material.pbr.is_some() && material.depth_draw_mode != MeshDepthDraw::Never
                })
            });
            let visible_material = |receives: &dyn Fn(&Mesh3D) -> bool| {
                replacement_surfaces
                    || objects.is_some_and(|objects| {
                        objects.iter().enumerate().any(|(index, object)| {
                            prepared_visibility.contains(index as u32) && receives(&object.mesh)
                        })
                    })
                    || particles.is_some_and(|draw| draw.model_meshes().any(receives))
            };
            effects.reflection = ReflectionSettings::from_node(node)
                .filter(|settings| visible_material(&|mesh| settings.receives(mesh)));
            effects.indirect =
                IndirectSettings::from_node(node).filter(|_| visible_material(&receives_occlusion));
        }
        let visible_transmission = instances
            .as_ref()
            .zip(objects)
            .and_then(|(set, objects)| set.visible_transmission(visibility, objects, renderables))
            .into_iter()
            .chain(particles.and_then(|draw| draw.model_transmission(renderables)))
            .reduce(|a, b| (a.0.max(b.0), a.1 || b.1, a.2 || b.2))
            .filter(|_| !depthless);
        let needs_volume_depth = visible_transmission.is_some_and(|(_, _, volume)| volume);
        let particle_depth = particles.and_then(|draw| {
            let direct = draw.depth_fade(weighted)?;
            if named_geometry.is_some() || depthless {
                return None;
            }
            let opaque_geometry = || {
                objects.is_some_and(|objects| {
                    objects.iter().enumerate().any(|(index, object)| {
                        prepared_visibility.contains(index as u32) && object.mesh.has_opaque_parts()
                    })
                }) || draw
                    .model_meshes_with_fading()
                    .any(|(mesh, fading)| !fading && mesh.has_opaque_parts())
            };
            (composite.is_some_and(CompositeInput::has_depth)
                || extensions
                    .iter()
                    .flat_map(|extensions| extensions.replacements())
                    .any(CompositeInput::has_depth)
                || renderables.includes(false) && opaque_geometry())
            .then(|| ParticleDepth::parameters(raster_camera, raster_size, depth_clear))
            .flatten()
            .map(|parameters| (direct, parameters))
        });
        // Optional: fuse the neutral display transform into the hardware
        // sRGB attachment and use its transient MSAA resolve. Unlike a linear
        // half-float intermediate, the attachment clamps each covered sample.
        static TILE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !offscreen
            && !supersampled
            && inline_origin.is_none()
            && !retain_display
            && sample.is_none()
            && ctx.format == COLOR_FORMAT
            && !load_color
            && !weighted
            && !visible_transparency
            && !has_custom_blend
            && !has_particles
            && !world_alpha
            && visible_transmission.is_none()
            && !effects.active()
            && panels.is_empty()
            && composite.is_none()
            && extensions.is_none()
            && post.neutral()
            && *TILE.get_or_init(|| std::env::var("XRACK_TILE_RESOLVE").as_deref() == Ok("1"))
        {
            post.hdr = false;
            self.stats.tile_resolves += 1;
        }
        let requested_samples = if !offscreen
            && (!supersampled || reconstruction.is_some())
            && (has_drawables || fog_background)
        {
            multisampling::SampleCount::requested(node)
        } else {
            multisampling::SampleCount::Single
        };
        let select_samples = |effects| match kind {
            DrawTarget::ColorCapture { samples, .. } => samples,
            _ => self.sample_support.select(
                requested_samples,
                post.uses_linear_intermediate(),
                weighted,
                effects,
            ),
        };
        let mut sample_count = select_samples(effects);
        let depth_snapshot = (particle_depth.is_some()
            || needs_volume_depth
            || sample_count.multisampled() && effects.active())
        .then(|| self.opaque_depth.prepare(ctx.device, raster_size))
        .flatten();
        let (soft_direct, soft_depth) = match particle_depth.zip(depth_snapshot.as_ref()) {
            Some(((direct, parameters), pixels)) => (
                direct,
                Some(ParticleDepth::new(ctx.device, pixels.clone(), parameters)),
            ),
            None => (false, None),
        };
        if sample_count.multisampled() && effects.active() {
            if depth_snapshot.is_some() {
                // Signed reflection deltas are blended into the original MSAA samples.
                // Keep radiance linear without changing the viewport's tone curve.
                post.require_linear_intermediate();
            } else {
                effects = ScreenSettings::default();
                sample_count = select_samples(effects);
            }
        }
        let multisampling = sample_count.multisampled();
        if !offscreen {
            self.stats.last_sample_count = sample_count.get();
        }
        let surfaces = effects.active().then(|| {
            self.screen_lighting.surfaces(
                ctx.device,
                raster_size,
                sample_count,
                effects.indirect.is_some(),
            )
        });
        let lights =
            LightSet::from_node(node, model.map(Arc::as_ref), selection, camera.layer_mask());
        let directional = lights.lights().iter().all(|light| {
            matches!(
                light.source,
                xrack_runtime::scene3d::SceneLightSource::Directional { .. }
            )
        });
        let global_directional_count = if directional
            && lights.lights().len() <= 2
            && lights
                .lights()
                .iter()
                .all(|light| light.scope.packed() == 0)
        {
            Some(lights.lights().len() as u8)
        } else {
            None
        };
        let fog = Fog::from_node(node, [r, g, b]);
        let specular_aa = f32::from(u8::from(node.boolean("specular-aa", false)));
        let compact_view = !lights.has_ambient() && !raster_camera.has_custom_projection();
        // Compile the built-in shader while this viewport prepares attachments and buffers.
        #[cfg(target_os = "macos")]
        scene.pipelines.prepare_compact_shader(ctx.device, || {
            has_geometry
                && !offscreen
                && compact_view
                && global_directional_count.is_some()
                && !node.boolean("shadows", false)
                && environment.is_none()
                && probes.is_none()
                && !has_material_probes
                && !effects.active()
                && !weighted
                && !lod_fade
                && raster == RasterMode::Fill
                && !debug_material
                && fog.color_density[3] == 0.0
                && specular_aa == 0.0
        });
        let scattering = volumetric_fog::Scattering::for_view(
            node,
            fog_background,
            fog_background
                && lights
                    .lights()
                    .iter()
                    .any(|light| light.radiance.iter().any(|&channel| channel > 0.0)),
        );
        let output = ColorOutput {
            hdr: offscreen || post.uses_linear_intermediate(),
            format_override: (inline_origin.is_some()
                || offscreen
                    && named_geometry.is_none_or(|geometry| geometry.combined)
                    && ctx.format != HDR_FORMAT)
                .then_some(ctx.format),
            encode_srgb: inline_origin.is_some() && !ctx.format.is_srgb(),
            reverse_winding: reflection ^ raster_camera.reverses_winding(),
            reverse_depth,
            lod_fade,
            sample_count,
            pass: ColorPass::Opaque,
            renderables,
            pipeline_state: {
                let mut baked = pipeline_state;
                if let Some(stencil) = &mut baked.stencil {
                    stencil.reference = 0;
                }
                baked
            },
            depth_format,
            attachment_blends,
            raster,
            screen_reflections: false,
            screen_indirect_light: false,
            capture_geometry: None,
            named_geometry: false,
            lightmapped: false,
            model_particles: false,
            linked_transparency: false,
            debug_material,
            depthless,
            light_ambient: lights.has_light_ambient(),
            direct_lighting: false,
            compact_view: false,
            compact_projection: if !camera.is_orthographic() {
                CompactProjection::Perspective
            } else {
                CompactProjection::General
            },
            // Keep a ready highlight variant for perspective views with an authored selection.
            selection_highlight: !selected.is_empty()
                || (!raster_camera.is_orthographic()
                    && (node.properties.contains_key("selected-object")
                        || node.properties.contains_key("selected-nodes"))),
            receiver: Default::default(),
            no_sections: raster_camera.sections().is_empty(),
            global_directional_count: None,
            fog: scattering.mode(&fog_volumes),
        };
        let post_target = (!offscreen && (supersampled || post.needs_target() || sample.is_some()))
            .then(|| {
                if let Some(plan) = &reconstruction {
                    return self.reconstruction.target(ctx.device, plan);
                }
                self.postprocess.target(
                    ctx.device,
                    raster_size,
                    post.uses_linear_intermediate(),
                    supersampled,
                )
            });
        let target = post_target.as_ref().unwrap_or(ctx.target);
        let mut capture = visible_transmission.map(|(blur, _, _)| {
            self.transmission
                .prepare(ctx.device, raster_size, output, blur)
        });
        if load_color && let Some((frame, filter, _)) = capture.as_mut() {
            filter.resolve(
                ctx.device,
                ctx.encoder,
                (target, &frame.levels[0]),
                raster_size,
                output.format(),
            );
        }
        let capturing = capture.is_some();
        let defer_direct_sprites =
            panels.is_empty() && soft_direct && !capturing && surfaces.is_none();
        let continue_opaque = visible_transmission.is_some_and(|(_, writes_depth, _)| {
            !weighted_meshes || writes_depth || has_custom_blend || prepasses[1]
        });
        let captured_depth = depth_snapshot.as_ref().filter(|_| needs_volume_depth);
        let linked = weighted
            && !world_alpha
            && oit_method == Some("linked-list")
            && self.linked_transparency_supported
            && (!multisampling
                || (self.per_sample_shading
                    && ctx.device.limits().max_inter_stage_shader_variables
                        >= 15 + u32::from(raster == RasterMode::ShaderLine)))
            && !ordered_material
            && !has_custom_blend
            && linked_texture_budget(ctx.device, objects, visibility, particles);
        let transparency = weighted.then(|| {
            self.transparency.prepare(
                ctx.device,
                raster_size,
                output,
                (
                    retain_depth || depth_snapshot.is_some() || surfaces.is_some(),
                    if linked {
                        region.pixels(raster_size)
                    } else {
                        None
                    },
                ),
                (
                    supplied_depth,
                    capture_multisample.map(|capture| capture.color),
                ),
            )
        });
        let linked_frame = transparency
            .as_ref()
            .and_then(|frame| frame.linked.as_ref());
        if let Some(frame) = linked_frame {
            scene
                .pipelines
                .prepare_linked_layout(ctx.device, multisampling);
            frame.clear(ctx.encoder);
            self.stats.linked_transparency_bytes = frame.bytes();
            self.stats.linked_transparency_allocations = frame.allocations;
        }
        let (depth, multisampled) = if inline_origin.is_some() {
            let target = ctx.target.texture();
            (
                Attachment::get(
                    &mut self.inline_depth[usize::from(opaque_prepass)],
                    ctx.device,
                    [target.width(), target.height()],
                    DEPTH_FORMAT,
                    1,
                    opaque_prepass,
                ),
                None,
            )
        } else if let Some(frame) = &transparency {
            (frame.depth, frame.multisampled_color)
        } else {
            let preserve_depth = retain_depth
                || capturing
                || surfaces.is_some()
                || opaque_prepass
                || depth_snapshot.is_some();
            let pool = if preserve_depth {
                &mut self.sampled_depth
            } else {
                &mut self.depth
            };
            let depth = supplied_depth.unwrap_or_else(|| {
                Attachment::get(
                    &mut pool[usize::from(output.multisampling())],
                    ctx.device,
                    raster_size,
                    depth_format,
                    output.samples(),
                    preserve_depth,
                )
            });
            let multisampled = capture_multisample
                .map(|capture| capture.color)
                .or_else(|| {
                    (named_geometry.is_none() && output.multisampling()).then(|| {
                        let persistent = capturing || surfaces.is_some() || defer_direct_sprites;
                        let colors = if persistent {
                            &mut self.continued_color
                        } else {
                            &mut self.multisampled_color
                        };
                        Attachment::get(
                            &mut colors[usize::from(output.hdr)],
                            ctx.device,
                            raster_size,
                            output.format(),
                            output.samples(),
                            persistent,
                        )
                    })
                });
            (depth, multisampled)
        };
        if matches!(kind, DrawTarget::ColorCapture { .. }) {
            self.stats.last_capture_depth_format = Some(depth.texture().format());
        }
        let focus_depth = retain_depth.then(|| FocusDepth {
            view: depth.clone(),
            camera,
            multisampled: output.multisampling(),
        });
        self.stats.culled_instances = self
            .stats
            .culled_instances
            .saturating_add((eligible_count - visibility.visible_count()) as u64);
        let probe_slots = probes
            .zip(objects)
            .filter(|_| has_geometry || !mesh_draws.is_empty())
            .and_then(|(probes, objects)| {
                scene
                    .environment
                    .assignments(probes, objects, camera.layer_mask())
            });
        let has_lightmaps = instances
            .as_ref()
            .is_some_and(|set| set.lightmap_parameters.is_some());
        let full_visibility = (culled.is_none() && (probe_slots.is_some() || has_lightmaps))
            .then(|| Arc::new(SceneVisibility::all(object_count)));
        // Retain camera visibility for picking, animation, shadows and
        // auxiliary depth. Only the primary color stream is partitioned.
        let gpu_plan = if gpu_plan.is_none()
            && indirect
            && !offscreen
            && !depthless
            && raster == RasterMode::Fill
            && !lod_fade
            && !has_lightmaps
            && probe_slots.is_none()
            && probes.is_none()
            && known_inputs
            && !capturing
            && !weighted_meshes
            && culling_camera.sections().is_empty()
            && culling_camera.frustum_culling(node)
            && let Some(pair) = instances.as_ref().zip(objects)
            && let Some(mask) = culled.as_ref()
        {
            scene.instances.mixed_plan(
                (ctx.device, queue, ctx.encoder, &mut scene.uploads),
                (pair.0, pair.1.as_ref()),
                (Some(mask), culling_filter.as_deref()),
                &mut scene.meshes,
                &culling_camera,
                &mut self.stats,
            )
        } else {
            gpu_plan
        };
        let mut color_plan_for = |slots, lightmaps| {
            instances
                .as_ref()
                .zip(culled.as_ref().or(full_visibility.as_ref()))
                .zip(objects)
                .and_then(|((set, visibility), objects)| {
                    scene.instances.color_plan(
                        (ctx.device, queue, &mut *ctx.encoder, &mut scene.uploads),
                        set,
                        visibility,
                        objects,
                        (weighted_meshes, true),
                        (slots, lightmaps),
                    )
                })
        };
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("setup");
        let color_plan = gpu_plan.or_else(|| {
            (!depthless)
                .then(|| color_plan_for(probe_slots.clone(), true))
                .flatten()
        });
        let ao = OcclusionSettings::from_node(node).filter(|_| {
            if depthless
                || !renderables.includes(false)
                || effects
                    .indirect
                    .is_some_and(|settings| settings.occlusion > 0.0)
            {
                return false;
            }
            (diagnostic == MaterialDebug::AmbientOcclusion
                || lights.has_ambient()
                || environment
                    .as_ref()
                    .is_some_and(EnvironmentInput::contributes_light)
                || has_material_probes && EnvironmentInput::probe_controls(node).0 > 0.0
                || probe_slots.is_some())
                && instances
                    .as_ref()
                    .zip(objects)
                    .is_some_and(|(set, objects)| {
                        set.color_draws(color_plan.as_deref(), visibility)
                            .any(|draw| receives_occlusion(&objects[draw.source as usize].mesh))
                    })
        });
        let depth_plan = if ao.is_some() && (probe_slots.is_some() || has_lightmaps) {
            color_plan_for(None, false)
        } else {
            color_plan.clone()
        };
        let mesh_replays: Vec<_> = mesh_draws
            .iter()
            .map(|draw| {
                let plan = instances.as_ref().zip(objects).and_then(|(set, objects)| {
                    scene.instances.color_plan(
                        (ctx.device, queue, &mut *ctx.encoder, &mut scene.uploads),
                        set,
                        &draw.visibility,
                        objects,
                        (false, false),
                        (probe_slots.clone(), true),
                    )
                });
                (draw, plan)
            })
            .collect();
        self.stats.color_compaction_uploads = scene.instances.color_uploads;
        scene.instances.record_transfer_stats(&mut self.stats);
        let instance_buffer = instances
            .as_ref()
            .map_or(&scene.instances.empty, |set| &set.buffer);
        let mut uniforms =
            Vec::with_capacity(336 + SECTION_UNIFORM_BYTES + volumetric_fog::VOLUME_UNIFORM_BYTES);
        append_floats(
            &mut uniforms,
            raster_camera.clip_rows().into_iter().flatten(),
        );
        let sections = raster_camera.sections();
        append_section_planes(&mut uniforms, sections, |plane| plane);
        let [x, y, z] = camera.eye_position();
        append_floats(
            &mut uniforms,
            [x, y, z, if camera.is_orthographic() { 1.0 } else { 0.0 }],
        );
        append_floats(&mut uniforms, camera.depth_row());
        append_floats(&mut uniforms, fog.color_density);
        append_floats(&mut uniforms, fog.depth);
        append_floats(&mut uniforms, fog.height);
        let weight_scale = if weighted {
            transparency_weight_scale(&camera)
        } else {
            0.0
        };
        let viewport_particle_view = particle_draw
            .as_ref()
            .filter(|draw| draw.needs_view(weighted))
            .map(|_| self.particles.view(ctx.device, raster_camera, weight_scale));
        self.stats.particle_view_uploads = self.particles.view_uploads();
        let viewport_particles;
        let (particles, particle_view) = if let Some(particles) = captured_particles {
            (particles.batches, particles.view)
        } else {
            viewport_particles = if let Some(draw) = particle_draw.as_ref() {
                let particle_prepare_start = particle_sampling.map(|_| std::time::Instant::now());
                let batches = self.particles.prepare(
                    draw,
                    (ctx.device, queue, ctx.encoder),
                    (
                        raster_camera.layer_mask(),
                        viewport_particle_view.as_ref(),
                        selection,
                    ),
                    (weighted, node.boolean("shadows", false)),
                );
                self.stats.particle_draws += (batches.direct.len() + batches.weighted.len()) as u64;
                let sprites = batches
                    .direct
                    .iter()
                    .chain(&batches.weighted)
                    .map(|batch| batch.instances)
                    .sum::<u32>();
                self.stats.particle_instances += u64::from(sprites);
                self.stats.particle_sort_dispatches = self.particles.sort_dispatches();
                self.stats.particle_texture_uploads = self.particles.texture_uploads();
                self.stats.particle_lighting_uploads = self.particles.lighting_uploads();
                (
                    self.stats.particle_trail_dispatches,
                    self.stats.particle_trail_allocations,
                ) = self.particles.trail_work();
                self.stats.particle_mesh_uploads = self.particles.mesh_uploads();
                self.stats.particle_track_uploads = self.particles.track_uploads();
                self.stats.particle_affector_uploads = self.particles.affector_uploads();
                self.stats.particle_trail_segments += batches
                    .direct
                    .iter()
                    .chain(&batches.weighted)
                    .map(|batch| batch.trail_segments())
                    .sum::<u64>();
                let models = batches.models.iter().map(|batch| batch.count).sum::<u32>();
                self.stats.particle_model_instances += u64::from(models);
                if let Some((sampling, start)) = particle_sampling.zip(particle_prepare_start)
                    && let Some(stats) = self.viewport_collector.particles.as_mut()
                {
                    stats.candidates = draw.candidates;
                    stats.submitted = sprites + models;
                    stats.cpu_prepare_micros =
                        u64::try_from((sampling + start.elapsed()).as_micros()).unwrap_or(u64::MAX);
                }
                batches
            } else {
                Default::default()
            };
            (&viewport_particles, viewport_particle_view.as_ref())
        };
        let mut draw_particles = |pass: &mut RecordedRenderPass<'_>, accumulation, scene_depth| {
            let Some(view) = particle_view else {
                return;
            };
            let batches = if accumulation {
                &particles.weighted
            } else {
                &particles.direct
            };
            self.particles.draw(
                ctx.device,
                pass,
                batches,
                output,
                (
                    accumulation,
                    linked_frame
                        .filter(|_| accumulation)
                        .map(|frame| (frame, depth)),
                ),
                (
                    view,
                    particles.affectors.as_ref(),
                    scene_depth,
                    !sections.is_empty(),
                ),
            );
        };
        append_floats(
            &mut uniforms,
            [
                weight_scale,
                specular_aa,
                alpha as f32,
                if raster_camera.has_custom_projection() {
                    2.0
                } else {
                    f32::from(u8::from(raster_camera.has_oblique_depth()))
                },
            ],
        );
        let [width, height] = raster_size.map(|v| v as f32);
        let [strength, radius] = ao.map_or([0.0, 0.0], |parameters| {
            [parameters.strength, parameters.radius]
        });
        append_floats(&mut uniforms, [strength, radius, width, height]);
        let lens_start = uniforms.len();
        append_floats(&mut uniforms, raster_camera.clip_lens());
        volumetric_fog::write(
            &mut uniforms,
            &fog_volumes,
            &camera,
            [r, g, b],
            skybox,
            &scattering,
            if output.fog.noisy() {
                node.int("fog-volume-density-samples")
                    .unwrap_or(32)
                    .clamp(8, 64) as u32
            } else {
                0
            },
        );
        let [[rx, ry, rz], [ux, uy, uz]] = raster_camera.lateral_axes();
        append_floats(
            &mut uniforms,
            [rx, ry, rz, f32::from(reverse_depth), ux, uy, uz, 0.0],
        );
        append_floats(
            &mut uniforms,
            raster_camera.custom_world_viewer().unwrap_or([0.0; 4]),
        );
        let inverse = if raster_camera.has_custom_projection() {
            raster_camera.inverse_clip_rows()
        } else {
            None
        };
        let inverse_start = uniforms.len();
        append_floats(
            &mut uniforms,
            inverse.unwrap_or([[0.0; 4]; 4]).into_iter().flatten(),
        );
        let [x, y, z] = augment.map_or([0.0; 3], |augment| augment.parameters);
        append_floats(&mut uniforms, [x, y, z]);
        uniforms.extend_from_slice(&(diagnostic as u32).to_ne_bytes());
        let augment_flags = augment_textures
            .as_ref()
            .map_or([0; 4], |(flags, _, _)| *flags);
        uniforms.extend(augment_flags.into_iter().flat_map(u32::to_ne_bytes));
        if let Some(augment) = augment {
            uniforms.extend(
                augment
                    .uniform_words
                    .iter()
                    .flatten()
                    .flat_map(|word| word.to_ne_bytes()),
            );
        }
        let uniform_buffer = scene
            .camera_uploads
            .upload(
                ctx.device,
                ctx.encoder,
                &mut scene.uploads,
                "XRack 3D camera",
                &uniforms,
            )
            .0;
        let sky_uniform = (region.maps_viewport()
            && named_geometry.is_none()
            && (skybox || fog_background))
            .then(|| {
                let write = |bytes: &mut [u8], values: &[f32]| {
                    for (bytes, value) in bytes.chunks_exact_mut(size_of::<f32>()).zip(values) {
                        bytes.copy_from_slice(&value.to_ne_bytes());
                    }
                };
                write(
                    &mut uniforms[..size_of::<[[f32; 4]; 4]>()],
                    culling_camera.clip_rows().as_flattened(),
                );
                write(
                    &mut uniforms[lens_start..lens_start + size_of::<[f32; 4]>()],
                    &culling_camera.clip_lens(),
                );
                if culling_camera.has_custom_projection()
                    && let Some(inverse) = culling_camera.inverse_clip_rows()
                {
                    write(
                        &mut uniforms[inverse_start..inverse_start + size_of::<[[f32; 4]; 4]>()],
                        inverse.as_flattened(),
                    );
                }
                scene
                    .camera_uploads
                    .upload(
                        ctx.device,
                        ctx.encoder,
                        &mut scene.uploads,
                        "XRack 3D background camera",
                        &uniforms,
                    )
                    .0
            });
        let cascade_camera = owner.map_or(camera, |owner| {
            self.shadow_cameras.reference(
                owner,
                node.boolean("shadow-freeze-camera", false),
                camera,
            )
        });
        let request = ShadowRequest::for_view(
            node,
            (objects.filter(|_| has_geometry), &particles.models),
            lights.lights(),
            (camera, cascade_camera),
            (path, shadow_debug),
            eligibility.as_ref(),
            if scattering.strength > 0.0 {
                volumetric_fog::receiver_corners(&fog_volumes)
            } else {
                None
            },
        );
        let has_shadows = request.is_some();
        if let Some(draw_geometry) = geometry.as_ref() {
            let mesh_frame = scene.meshes.frame;
            let blends = &mut scene.meshes.model_blends;
            for &index in draw_geometry.model_blends() {
                let object = &draw_geometry.objects()[index as usize];
                if prepared_visibility.contains(index)
                    || has_shadows
                        && object.casts_shadow
                        && eligibility
                            .as_ref()
                            .is_none_or(|filter| filter.contains(index))
                {
                    blends.prepare(ctx.device, ctx.encoder, mesh_frame, &object.mesh);
                }
            }
            self.stats.model_blend_dispatches = blends.dispatches;
            self.stats.model_blend_allocations = blends.allocations;
            self.stats.model_blend_source_uploads = blends.source_uploads;
        }
        // The color, shadow and AO passes share these ordered pose uploads.
        // Keep the resource identity stable, never the contents of a pose.
        let shaded_replay = shaded_bundles()
            && (has_shadows || ao.is_some())
            && !offscreen
            && !capturing
            && !depthless
            && known_inputs
            && region.pixels(raster_size).is_some()
            && inline_origin.is_none()
            && raster == RasterMode::Fill
            && !lod_fade
            && surfaces.is_none()
            && probes.is_none()
            && !has_material_probes
            && !has_lightmaps
            && mesh_replays.is_empty()
            && SceneUploads::supported(ctx.device);
        let can_retain_morph_bindings = sorted_meshes
            && !offscreen
            && !weighted
            && !raster_camera.is_orthographic()
            && !has_shadows
            && compact_view
            && global_directional_count.is_some()
            && environment.is_none()
            && probes.is_none();
        let deformations = scene.deformations.prepare(
            ctx.device,
            queue,
            (&mut scene.meshes, RasterMode::Fill),
            (can_retain_morph_bindings || shaded_replay).then_some((
                &mut *ctx.encoder,
                &mut scene.uploads,
                shaded_replay,
            )),
            objects.map_or(&[][..], Arc::as_ref),
            |index, object| {
                prepared_visibility.contains(index)
                    || has_shadows
                        && object.casts_shadow
                        && eligibility
                            .as_ref()
                            .is_none_or(|filter| filter.contains(index))
            },
        );
        // Morph indices are in the draw stream's vertex order. Filled auxiliary
        // passes keep compact buffers while the portable line shader uses triangle corners.
        let wire_deformations = objects
            .filter(|objects| {
                raster == RasterMode::ShaderLine
                    && objects.iter().enumerate().any(|(index, object)| {
                        prepared_visibility.contains(index as u32)
                            && object.morph_weights().is_some()
                            && object.mesh.draw_indices().is_some()
                    })
            })
            .map(|objects| {
                scene.deformations.prepare(
                    ctx.device,
                    queue,
                    (&mut scene.meshes, raster),
                    None,
                    objects,
                    |index, _| prepared_visibility.contains(index),
                )
            });
        let geometry = GeometryBindings {
            instances: instance_buffer,
            instance_data: instances
                .as_ref()
                .and_then(|set| set.data.as_ref())
                .map(|data| &data.buffer),
            offsets: instances.as_ref().map_or(&[], |set| set.buffer_offsets()),
            zero_data: &scene.instances.zero_data,
            deformations: &deformations,
            wire_deformations: wire_deformations.as_deref(),
            lod_fade,
            shader_constants,
        };
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("instances");
        let ao_frame =
            ao.zip(instances.as_ref())
                .zip(objects)
                .map(|((settings, instances), objects)| {
                    scene.occlusion.prepare(
                        ctx.device,
                        raster_size,
                        OcclusionSource {
                            scissor: if !offscreen
                                && inline_origin.is_none()
                                && extensions.is_none()
                            {
                                scissor
                            } else {
                                None
                            },
                            instances,
                            visibility: culled.as_ref(),
                            objects,
                            deformation: &deformations,
                            items: &scene.meshes.materials.items,
                            renderables,
                            shader_constants,
                        },
                        raster_camera,
                        settings,
                    )
                });
        let draws = instances
            .as_deref()
            .zip(objects)
            .map(|(set, objects)| MeshColorDraws {
                triangles: None,
                set,
                objects,
                visibility,
                geometry,
                plan: color_plan.as_deref(),
                region,
                inline_rect: inline_origin.map(|origin| (origin, ctx.size)),
                point_extent: raster_size,
                material_override: None,
            });
        let light_class = lights.lights().len().next_power_of_two() as u32;
        let triangle_eligible = self.storage_geometry
            && known_inputs
            && !depthless
            && !offscreen
            && inline_origin.is_none()
            && !capturing
            && surfaces.is_none()
            && !output.lod_fade
            && !output.stenciled()
            && output.raster == RasterMode::Fill
            && output.pipeline_state == CapturePipelineState::default();
        let joint = scene
            .planner
            .as_mut()
            .filter(|_| known_inputs && !capturing)
            .map(|planner| {
                let geometry = planner.schedules_geometry()
                    && triangle_eligible
                    && self.triangle_path != world::TrianglePath::Hardware
                    && draws.as_ref().is_some_and(|batch| {
                        batch.set.lightmap_parameters.is_none()
                            && batch.objects.iter().any(|o| {
                                matches!(&o.mesh, Mesh3D::Imported(_))
                                    && o.mesh.vertices().len().div_ceil(96) >= 1024
                            })
                    });
                planner.plan(
                    lights.lights(),
                    (extensions.is_some(), geometry),
                    request.is_some(),
                    ao_frame.as_ref(),
                    ao.map_or(0, |a| a.samples),
                    output.hdr,
                )
            })
            .unwrap_or_default();
        #[cfg(all(xrg_experiment, xrg_live))]
        let joint = if let Some(state) = self.frame_controller.as_mut() {
            state.view(
                scene.planner.as_mut(),
                joint,
                (
                    raster_size,
                    lights.lights().len(),
                    lights.lights().iter().all(|l| l.scope.packed() == 0),
                    node.element_id(),
                    ao.map(|settings| settings.samples),
                    output.hdr,
                    output.sample_count,
                    output.light_ambient,
                    objects.map_or(0, |v| v.len().next_power_of_two()),
                ),
            )
        } else {
            joint
        };
        // Only independent geometry can move ahead of shadow and AO. A
        // depth producer or a dynamic lightmap keeps the original boundary.
        let early_triangles = if joint.geometry_first
            && !(scene_hiz && scene_depth_prepass)
            && triangle_eligible
            && extensions.is_none()
            && let Some(batch) = draws
                .as_ref()
                .filter(|b| b.set.lightmap_parameters.is_none())
            && let Some(area) = region.pixels(raster_size)
        {
            Some(scene.triangles.prepare(
                (ctx.device, ctx.encoder, queue, &mut scene.meshes),
                batch,
                (raster_camera, raster_size, area, output.samples()),
                (
                    self.triangle_path,
                    self.triangle_calibration.as_mut(),
                    light_class,
                ),
                None,
                &mut self.stats,
            ))
        } else {
            None
        };
        let ao_first = joint.ao_first;
        let record_ao = |occlusion: &mut AmbientOcclusion,
                         meshes: &mut MeshCache,
                         ctx: &mut GpuPaintContext<'_>,
                         stats: &mut SceneDrawStats| {
            if let Some((frame, settings)) = ao_frame.as_ref().zip(ao) {
                if frame.depth_dirty
                    && let Some(draws) = &draws
                {
                    let depth = occlusion.depth_pipeline.get_or_insert_with(|| {
                        DepthPipelines::new(
                            ctx.device,
                            &scene.pipelines.materials[0],
                            &scene.pipelines.deformations,
                            wgpu::DepthBiasState::default(),
                        )
                    });
                    let depth_draws = MeshColorDraws {
                        plan: depth_plan.as_deref(),
                        region: CaptureRegion::Full,
                        ..*draws
                    };
                    let (commands, shared) = depth_draws.depth_prepass(
                        (meshes, depth),
                        (ctx.device, queue),
                        ctx.encoder,
                        &frame.depth,
                        &uniform_buffer,
                        (
                            DepthPass::Auxiliary {
                                section: !sections.is_empty(),
                                renderables,
                                reverse_winding: raster_camera.reverses_winding(),
                                reverse_depth,
                                lod_fade,
                            },
                            wgpu::LoadOp::Clear(raster_camera.depth_clear()),
                        ),
                    );
                    stats.shared_depth_draws += shared;
                    stats.occlusion_depth_draws =
                        stats.occlusion_depth_draws.saturating_add(commands);
                }
                if frame.occlusion_dirty || frame.softening_dirty {
                    occlusion.evaluate(ctx.device, ctx.encoder, frame, raster_camera, settings);
                    stats.occlusion_profile_decisions = occlusion.decisions;
                    stats.occlusion_profile_ns = occlusion.medians;
                }
                if frame.occlusion_dirty {
                    let pixels = u64::from(frame.area[2]) * u64::from(frame.area[3]);
                    stats.occlusion_evaluations = stats.occlusion_evaluations.saturating_add(1);
                    stats.occlusion_pixels = stats.occlusion_pixels.saturating_add(pixels);
                    stats.occlusion_sample_slots = stats
                        .occlusion_sample_slots
                        .saturating_add(pixels * u64::from(settings.samples));
                }
                if frame.softening_dirty {
                    stats.occlusion_softening_passes =
                        stats.occlusion_softening_passes.saturating_add(1);
                }
            }
        };
        if ao_first {
            record_ao(
                &mut scene.occlusion,
                &mut scene.meshes,
                &mut ctx,
                &mut self.stats,
            );
        }
        let sampler = scene.shadows.sampler.clone();
        let shadow = scene.shadows.prepare(
            &mut ctx,
            queue,
            &mut scene.meshes,
            geometry,
            request,
            color_plan.as_deref().filter(|_| keep_casters),
            if scene.planner.as_ref().is_some_and(|p| p.reuse) && !capturing && known_inputs {
                instances
                    .as_deref()
                    .filter(|set| set.buffer_offsets().is_empty())
                    .map(|set| set.draw_ranges())
            } else {
                None
            },
            extensions.as_ref(),
        );
        // Ambient, fog and shadows still use the full shader. The light
        // count and type can be specialized independently in that shader.
        let direct_lighting = directional
            && environment.is_none()
            && probes.is_none()
            && !has_material_probes
            && mesh_replays.is_empty()
            && ao_frame.is_none()
            && fog.color_density[3] == 0.0
            && specular_aa == 0.0
            && shadow.atlas.slots.iter().all(|&slot| slot == 0);
        self.stats.last_forward_lights = lights.lights().len() as u32;
        let output = ColorOutput {
            direct_lighting,
            compact_view,
            receiver: joint.bind(
                lights.lights(),
                shadow.atlas,
                scene.planner.as_ref().is_some_and(|p| p.reuse),
            ),
            global_directional_count,
            ..output
        };
        let ray_lights = trace_rays.then(|| lights.lights().to_vec());
        let lights = if shaded_replay {
            scene.lights.live(
                ctx.device,
                ctx.encoder,
                &mut scene.uploads,
                lights,
                shadow.atlas.slots,
            )
        } else {
            scene.lights.get(ctx.device, lights, shadow.atlas.slots)
        };
        self.stats.light_buffer_uploads = scene.lights.uploads;
        self.stats.cluster_build_dispatches = scene.lights.dispatches;
        self.stats.particle_shadow_draws = shadow.particle_draws;
        self.stats.shadow_fit_bounds = shadow.fit_bounds;
        self.stats.shadow_atlas_bytes = shadow.atlas.bytes;
        self.stats.shadow_packed_passes = shadow.packed_passes;
        let guides = shadow.guides;
        let shadow = shadow.atlas;
        let matrices = if shaded_replay {
            scene
                .shadow_uploads
                .upload(
                    ctx.device,
                    ctx.encoder,
                    &mut scene.uploads,
                    "XRack live shadow projections",
                    &shadow.matrix_bytes,
                )
                .0
        } else {
            shadow.matrices(ctx.device)
        };
        if !ao_first {
            record_ao(
                &mut scene.occlusion,
                &mut scene.meshes,
                &mut ctx,
                &mut self.stats,
            );
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("auxiliary");
        let bind_background = |uniforms: &wgpu::Buffer,
                               background: &wgpu::TextureView,
                               texture_sampler: &wgpu::Sampler,
                               captured_depth: &wgpu::Buffer,
                               linked: bool| {
            let entries = [
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: matrices.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&shadow.depth),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: ao_frame
                        .as_ref()
                        .map_or(&scene.occlusion.fallback, |frame| &frame.map)
                        .as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(background),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(texture_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: captured_depth.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: pipeline::PACKED_SHADOW_BINDING,
                    resource: shadow.packed.as_entire_binding(),
                },
            ];
            let extended;
            let entries =
                if let Some(frame) = linked_frame.filter(|_| linked) {
                    extended = entries
                        .into_iter()
                        .chain(frame.capture_entries(depth))
                        .collect::<Vec<_>>();
                    extended.as_slice()
                } else if let Some((_, views, projections)) = &augment_textures {
                    extended =
                        entries
                            .into_iter()
                            .chain(views.iter().enumerate().map(|(slot, view)| {
                                wgpu::BindGroupEntry {
                                    binding: pipeline::AUGMENT_TEXTURE_BINDING + slot as u32,
                                    resource: wgpu::BindingResource::TextureView(view),
                                }
                            }))
                            .chain(std::iter::once(wgpu::BindGroupEntry {
                                binding: pipeline::AUGMENT_CAPTURE_BINDING,
                                resource: projections.as_entire_binding(),
                            }))
                            .collect::<Vec<_>>();
                    extended.as_slice()
                } else {
                    &entries
                };
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("XRack 3D globals"),
                layout: scene
                    .pipelines
                    .globals_layout(augment_slots, linked, multisampling),
                entries,
            })
        };

        let create_default_bindings = || {
            bind_background(
                &uniform_buffer,
                &scene.background,
                &scene.background_sampler,
                &scene.background_depth,
                false,
            )
        };
        let bind_group = if augment_textures.is_none() {
            // These bindings also use the per-device fallback background and
            // samplers, which stay fixed for the lifetime of SceneGpu.
            let buffers = [
                &uniform_buffer,
                &lights,
                &matrices,
                &shadow.packed,
                ao_frame
                    .as_ref()
                    .map_or(&scene.occlusion.fallback, |frame| &frame.map),
            ];
            let previous = scene.default_bindings.iter().position(|bindings| {
                buffers == bindings.buffers.each_ref()
                    && (bindings.shadow_depth == shadow.depth ||
                    // All native atlas views span the entire D2Array. A new
                    // view over the same texture is equivalent after a redraw.
                    shaded_replay && bindings.shadow_depth.texture()==shadow.depth.texture())
            });
            if let Some(bindings) = previous.and_then(|index| scene.default_bindings.remove(index))
            {
                let group = bindings.group.clone();
                scene.default_bindings.push_front(bindings);
                group
            } else {
                let group = create_default_bindings();
                // Shadow and occlusion attachments can own large textures.
                let limit = if shaded_replay {
                    2
                } else if has_shadows || ao_frame.is_some() {
                    1
                } else {
                    RETAINED_MESH_VIEWS
                };
                scene.default_bindings.truncate(limit - 1);
                scene.default_bindings.push_front(DefaultSceneBindings {
                    buffers: buffers.map(wgpu::Buffer::clone),
                    shadow_depth: shadow.depth.clone(),
                    group: group.clone(),
                });
                group
            }
        } else {
            create_default_bindings()
        };
        let screen_sky = sky
            .as_ref()
            .filter(|_| named_geometry.is_none())
            .and_then(SkyboxInput::screen)
            .map(|input| {
                scene.screen_sky.prepare(
                    &mut scene.environment.sky_programs,
                    (ctx.device, queue, ctx.encoder),
                    raster_size,
                    if sky_uniform.is_some() {
                        culling_camera
                    } else {
                        raster_camera
                    },
                    input,
                )
            });
        let sky_bind_group = (sky_uniform.is_some() || screen_sky.is_some()).then(|| {
            bind_background(
                sky_uniform.as_ref().unwrap_or(&uniform_buffer),
                screen_sky.as_ref().unwrap_or(&scene.background),
                &scene.background_sampler,
                &scene.background_depth,
                false,
            )
        });
        let transmitted_group = capture.as_ref().map(|(frame, _, _)| {
            bind_background(
                &uniform_buffer,
                &frame.sampled,
                &scene.background_sampler,
                captured_depth.unwrap_or(&scene.background_depth),
                false,
            )
        });
        let resumed_group = transmitted_group.as_ref().unwrap_or(&bind_group);
        let linked_group = linked_frame.map(|_| {
            let (image, depth) = capture.as_ref().map_or(
                (&scene.background, &scene.background_depth),
                |(frame, _, _)| {
                    (
                        &frame.sampled,
                        captured_depth.unwrap_or(&scene.background_depth),
                    )
                },
            );
            bind_background(
                &uniform_buffer,
                image,
                &scene.background_sampler,
                depth,
                true,
            )
        });

        let lightmaps = draws.as_ref().and_then(|draws| {
            let params = draws.set.lightmap_parameters.as_ref()?;
            let sampler = scene.lightmaps.sampler(ctx.device);
            let mut mapped = HashMap::new();
            let native = draws
                .set
                .color_draws(draws.plan, draws.visibility)
                .map(|draw| (draw.source, draw.compacted, draws.plan));
            let individually_sorted = depthless
                .then(|| {
                    draws
                        .visibility
                        .runs(0..draws.objects.len() as u32)
                        .flatten()
                })
                .into_iter()
                .flatten()
                .map(|source| (source, false, None));
            let extension = mesh_replays.iter().flat_map(|(draw, plan)| {
                let plan = plan.as_deref();
                draws
                    .set
                    .color_draws(plan, &draw.visibility)
                    .map(move |draw| (draw.source, draw.compacted, plan))
            });
            for (source, compacted, plan) in native.chain(individually_sorted).chain(extension) {
                let Some(map) = draws.objects[source as usize].lightmap.as_ref() else {
                    continue;
                };
                let key = (map.identity(), compacted);
                if let std::collections::hash_map::Entry::Vacant(entry) = mapped.entry(key) {
                    let buffer = if compacted {
                        plan.and_then(|plan| plan.compact_lightmaps.as_ref())
                    } else {
                        Some(params)
                    };
                    if let Some((buffer, texture)) =
                        buffer.zip(scene.lightmaps.texture(ctx.device, queue, map))
                    {
                        entry.insert(bind_background(
                            &uniform_buffer,
                            &texture,
                            &sampler,
                            buffer,
                            false,
                        ));
                    }
                }
            }
            (!mapped.is_empty()).then_some(LightmapBindings {
                base: &bind_group,
                mapped,
            })
        });
        self.stats.lightmap_uploads = scene.lightmaps.uploads;
        self.stats.shared_shadow_ranges = scene.shadows.partition_reuses;

        let environment_bindings =
            scene
                .environment
                .bind(ctx.device, queue, ctx.encoder, environment.as_ref());
        let local_bindings = probe_slots.as_ref().zip(probes).map(|(slots, probes)| {
            scene.environment.local_bindings(
                (ctx.device, queue, ctx.encoder),
                environment.as_ref(),
                probes,
                slots,
                (prepared_visibility, camera.layer_mask()),
                scene_cubes,
            )
        });
        let local = probe_slots
            .as_deref()
            .zip(local_bindings.as_deref())
            .map(|(slots, bindings)| LocalReflections { slots, bindings });
        let material_probes = scene.environment.material_probes(
            (ctx.device, queue, ctx.encoder),
            node,
            material_meshes.flat_map(Mesh3D::materials).chain(
                mesh_draws
                    .iter()
                    .filter_map(|draw| draw.material.as_ref().map(|material| material.material())),
            ),
        );
        let panoramas = MaterialReflections::new(
            ctx.device,
            scene.pipelines.panorama.clone(),
            environment.as_ref(),
        );
        let reflections = ColorEnvironments {
            fallback: &environment_bindings,
            local: local.as_ref(),
            material: &panoramas,
            probes: &material_probes,
        };
        let global_reflections = ColorEnvironments {
            local: None,
            ..reflections
        };
        if let Some(named) = named_geometry {
            let draws_panels = named.combined && !panels.is_empty();
            if discard_depth_stencil {
                record_capture_depth_discard(&mut self.stats, stencil);
            }
            let mut pass = named.begin(
                ctx.encoder,
                Some(depth),
                (
                    depth_clear,
                    shared,
                    history,
                    draws_panels,
                    discard_depth_stencil && !draws_panels,
                ),
                stencil,
                named
                    .combined
                    .then_some((ctx.target, clear, capture_multisample)),
            );
            let capture = ColorOutput {
                capture_geometry: Some(named.output()),
                named_geometry: true,
                ..output
            };
            if let Some(composite) = composite {
                self.composite_inputs
                    .draw(ctx.device, &mut pass, composite, capture, clip_offset);
                self.stats.scene_capture_composite_draws += 1;
            }
            prepare_pass(&mut pass);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_bind_group(2, &environment_bindings, &[]);
            let shading = (
                if named.combined {
                    reflections
                } else {
                    global_reflections
                },
                lightmaps.as_ref().filter(|_| named.combined),
            );
            if !mesh_replays.is_empty()
                && let Some(draws) = &draws
            {
                draws.replays(
                    (&mut scene.meshes, &mut scene.pipelines),
                    (ctx.device, queue),
                    &mut pass,
                    &mut self.stats,
                    (capture, &mesh_replays, &bind_group),
                    shading,
                );
                pass.set_blend_constant(blend_constant.unwrap_or(wgpu::Color::TRANSPARENT));
            }
            draw_model_particles(
                global_reflections,
                (&particles.models, geometry.zero_data),
                (&mut scene.meshes, &mut scene.pipelines),
                (ctx.device, queue),
                &mut pass,
                &mut self.stats,
                capture,
            );
            if let Some(draws) = &draws {
                draws.batches(
                    (&mut scene.meshes, &mut scene.pipelines),
                    (ctx.device, queue),
                    &mut pass,
                    &mut self.stats,
                    (capture, None),
                    shading,
                );
            }
            drop(pass);
            if draws_panels {
                self.spatial_capture.draw(
                    GpuPaintContext {
                        encoder: &mut *ctx.encoder,
                        target: capture_multisample.map_or(ctx.target, |capture| capture.color),
                        ..ctx
                    },
                    panels,
                    (
                        depth,
                        capture_multisample.map(|_| ctx.target),
                        stencil,
                        capture_store(discard_depth_stencil),
                    ),
                    raster_camera,
                    region,
                    pipeline_state,
                );
            }
            return None;
        }
        let skybox_bindings =
            scene
                .environment
                .bind_skybox(ctx.device, queue, ctx.encoder, sky.as_ref());
        // The post-effect G-buffer already carries world normals and roughness.
        // With no existing consumer, generate just the ray-grid resolution.
        let ray_surface = trace_rays && ray::needs_surface();
        let surface_size = if post.needs_effect_surface() || !ray_surface {
            raster_size
        } else {
            ray::trace_size(raster_size)
        };
        let effect_surface = (!offscreen && (post.needs_effect_surface() || ray_surface))
            .then(|| {
                self.postprocess
                    .effects
                    .prepare_surface(ctx.device, surface_size, raster_camera)
            })
            .flatten();
        if let Some(surface) = &effect_surface {
            let mut pass = viewport_pass(
                ctx.encoder,
                &surface.view,
                None,
                Some(&surface.depth.view),
                true,
                (
                    Some(wgpu::Color::TRANSPARENT),
                    wgpu::LoadOp::Clear(raster_camera.depth_clear()),
                    None,
                ),
                false,
            );
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_bind_group(2, &environment_bindings, &[]);
            if surface_size == raster_size {
                prepare_pass(&mut pass);
            } else {
                CaptureRegion::scissor(scissor, surface_size).clip(&mut pass);
            }
            let capture = ColorOutput {
                hdr: true,
                sample_count: multisampling::SampleCount::Single,
                capture_geometry: Some(GeometryOutput::Surface),
                ..output
            };
            self.stats.custom_effect_surface_passes += 1;
            draw_model_particles(
                global_reflections,
                (&particles.models, geometry.zero_data),
                (&mut scene.meshes, &mut scene.pipelines),
                (ctx.device, queue),
                &mut pass,
                &mut self.stats,
                capture,
            );
            if let Some(draws) = &draws {
                draws.batches(
                    (&mut scene.meshes, &mut scene.pipelines),
                    (ctx.device, queue),
                    &mut pass,
                    &mut self.stats,
                    (capture, None),
                    (global_reflections, None),
                );
            }
        }
        let draw_direct_models = |pass: &mut RecordedRenderPass<'_>,
                                  meshes: (&mut MeshCache, &mut Pipelines),
                                  globals: &wgpu::BindGroup,
                                  stats: &mut SceneDrawStats| {
            if direct_models {
                pass.set_bind_group(0, globals, &[]);
                pass.set_bind_group(2, &environment_bindings, &[]);
                draw_model_particles(
                    global_reflections,
                    (&particles.models, geometry.zero_data),
                    meshes,
                    (ctx.device, queue),
                    pass,
                    stats,
                    ColorOutput {
                        pass: ColorPass::Transparent,
                        ..output
                    },
                );
            }
        };
        if multisampled.is_some() {
            self.stats.multisample_resolves = self.stats.multisample_resolves.saturating_add(1);
        }
        let opaque = capture
            .as_ref()
            .map_or(target, |(frame, _, _)| &frame.levels[0]);
        let mut material_depth = (opaque_prepass || prepasses[1]).then(|| {
            scene.material_depth.entry(depth_format).or_insert_with(|| {
                DepthPipelines::with_format(
                    ctx.device,
                    &scene.pipelines.materials[0],
                    &scene.pipelines.deformations,
                    wgpu::DepthBiasState::default(),
                    depth_format,
                )
            })
        });
        let material_stage = |transmission| DepthPass::Material {
            section: !sections.is_empty(),
            transmission,
            scene_opaque: scene_depth_prepass && !transmission,
            explicit: prepasses[usize::from(transmission)],
            cull_override: pipeline_state.cull,
            renderables,
            sample_count: output.sample_count,
            reverse_winding: output.reverse_winding,
            reverse_depth,
            lod_fade,
        };
        if opaque_prepass
            && let Some((pipeline, draws)) = material_depth.as_deref_mut().zip(draws.as_ref())
        {
            let (count, shared) = draws.depth_prepass(
                (&mut scene.meshes, pipeline),
                (ctx.device, queue),
                ctx.encoder,
                depth,
                &uniform_buffer,
                (material_stage(false), initial_depth),
            );
            self.stats.shared_depth_draws += shared;
            self.stats.material_depth_prepass_draws += count;
        }
        // A temporary Hi-Z producer is not a material prepass. Loading it
        // into color can change depth ties or alpha coverage. Only a prepass
        // already requested by the scene or material may affect color depth.
        let depth_load = if prepasses[0] || (scene_depth_prepass && requested_depth) {
            wgpu::LoadOp::Load
        } else {
            initial_depth
        };
        let blend_after_panels = !capturing && (sorted_meshes || direct_models || has_particles);
        // Store through internal draws and depth snapshots. Discard on the
        // last render pass that uses the attachment, without another GPU pass.
        let discard_pass = if !discard_depth_stencil || surfaces.is_some() {
            None
        } else if transparency.is_some() {
            (!linked).then_some(CaptureDepthPass::Transparency)
        } else if capturing && continue_opaque {
            Some(CaptureDepthPass::Transmission)
        } else if !panels.is_empty() {
            Some(if blend_after_panels {
                CaptureDepthPass::BlendingAfterPanels
            } else {
                CaptureDepthPass::Panels
            })
        } else if defer_direct_sprites {
            Some(CaptureDepthPass::SoftParticles)
        } else {
            depth_snapshot.is_none().then_some(CaptureDepthPass::Opaque)
        };
        if discard_pass.is_some() {
            record_capture_depth_discard(&mut self.stats, stencil);
        }
        let ordinary_depth = if scene_hiz
            && scene_depth_prepass
            && triangle_eligible
            && lightmaps.is_none()
            && color_plan.as_ref().is_none_or(|p| p.indirect.is_none())
        {
            world::ScenePyramid::record(
                &mut scene.depth_pyramid,
                ctx.device,
                ctx.encoder,
                depth,
                raster_size,
                reverse_depth,
            )
        } else {
            None
        };
        self.stats.scene_depth_pyramids += u64::from(ordinary_depth.is_some());
        // Resolve shared block visibility before entering the render pass.
        // Imported meshes retain their original vertex and material bindings.
        let native_triangles = if let Some(ready) = early_triangles {
            ready
        } else if triangle_eligible
            && lightmaps.is_none()
            && let Some(batch) = &draws
            && let Some(area) = region.pixels(raster_size)
        {
            scene.triangles.prepare(
                (ctx.device, ctx.encoder, queue, &mut scene.meshes),
                batch,
                (raster_camera, raster_size, area, output.samples()),
                (
                    self.triangle_path,
                    self.triangle_calibration.as_mut(),
                    light_class,
                ),
                extensions
                    .as_ref()
                    .and_then(|e| e.receiver_depth.as_ref())
                    .or(ordinary_depth.as_ref()),
                &mut self.stats,
            )
        } else {
            Default::default()
        };
        let draws = draws.map(|mut batch| {
            batch.triangles = (!native_triangles.is_empty()).then_some(&native_triangles);
            batch
        });
        let discard_opaque = discard_pass == Some(CaptureDepthPass::Opaque);
        let (mut pass, opaque_output) = if let Some(surfaces) = &surfaces {
            (
                surfaces.begin(ctx.encoder, depth, clear, multisampled, depth_load),
                ColorOutput {
                    hdr: true,
                    screen_reflections: effects.reflection.is_some(),
                    screen_indirect_light: effects.indirect.is_some(),
                    ..output
                },
            )
        } else {
            (
                viewport_pass(
                    ctx.encoder,
                    multisampled.unwrap_or(opaque),
                    multisampled
                        .filter(|_| capturing || !weighted && !defer_direct_sprites)
                        .map(|_| opaque),
                    Some(depth),
                    !discard_opaque
                        && (weighted || retain_depth || capturing || depth_snapshot.is_some()),
                    (
                        (inline_origin.is_none() && !load_color).then_some(clear),
                        depth_load,
                        stencil_ops(!load_shared, discard_opaque),
                    ),
                    capturing || !panels.is_empty() || keep_capture_samples,
                ),
                output,
            )
        };
        if let Some(origin) = inline_origin {
            set_inline_rect(&mut pass, origin, ctx.size);
        }
        pass.set_bind_group(0, &bind_group, &[]);
        pass.set_bind_group(2, &environment_bindings, &[]);
        if !offscreen {
            prepare_pass(&mut pass);
        }
        let has_composites = composite.is_some()
            || extensions
                .as_ref()
                .is_some_and(|extensions| extensions.replacements().next().is_some());
        let background_first = depthless
            || custom_clear
            || has_composites
            || offscreen && region != CaptureRegion::Full;
        if !ordered_skybox
            && !load_color
            && (skybox && !fog_background || fog_background && background_first)
        {
            if let Some(group) = &sky_bind_group {
                pass.set_bind_group(0, group, &[]);
            }
            if let Some(group) = &skybox_bindings {
                pass.set_bind_group(2, group, &[]);
            }
            pass.set_pipeline(scene.pipelines.skybox(
                ctx.device,
                opaque_output,
                custom_clear,
                screen_sky.is_some(),
                None,
            ));
            pass.draw(0..3, 0..1);
            if sky_bind_group.is_some() {
                pass.set_bind_group(0, &bind_group, &[]);
            }
            if skybox_bindings.is_some() {
                pass.set_bind_group(2, &environment_bindings, &[]);
            }
        }
        if has_composites {
            let composites = composite.into_iter().chain(
                extensions
                    .iter()
                    .flat_map(|extensions| extensions.replacements()),
            );
            for composite in composites {
                self.composite_inputs.draw(
                    ctx.device,
                    &mut pass,
                    composite,
                    opaque_output,
                    clip_offset,
                );
                self.stats.scene_capture_composite_draws += 1;
            }
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_bind_group(2, &environment_bindings, &[]);
        }
        if offscreen {
            prepare_pass(&mut pass);
        }
        if ordered_skybox && skybox {
            let [width, height] = raster_size.map(|value| value as f32);
            // Keep the full-screen ray projection and rasterize at the clear
            // depth, including custom clear values and reverse depth.
            pass.set_viewport(0.0, 0.0, width, height, depth_clear, depth_clear);
            pass.set_pipeline(scene.pipelines.skybox(
                ctx.device,
                opaque_output,
                false,
                screen_sky.is_some(),
                Some(pipeline_state),
            ));
            pass.set_bind_group(0, sky_bind_group.as_ref().unwrap_or(&bind_group), &[]);
            pass.set_bind_group(
                2,
                skybox_bindings.as_ref().unwrap_or(&environment_bindings),
                &[],
            );
            pass.draw(0..3, 0..1);
            pass.set_viewport(0.0, 0.0, width, height, 0.0, 1.0);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_bind_group(2, &environment_bindings, &[]);
        }
        if let Some(extensions) = extensions
            .as_ref()
            .filter(|extensions| extensions.has_pre_color())
        {
            let single = [opaque_output.format()];
            let multiple = surfaces.as_ref().map(|surfaces| surfaces.color_formats());
            extensions.render_pre_color(
                &mut pass,
                (ctx.device, queue),
                multiple
                    .as_ref()
                    .map_or(single.as_slice(), |formats| formats.as_slice()),
                (opaque_output.depth_format(), opaque_output.samples()),
            );
            // Extension pipelines can replace the bindings and raster state.
            prepare_pass(&mut pass);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_bind_group(2, &environment_bindings, &[]);
        }
        if !mesh_replays.is_empty()
            && let Some(draws) = &draws
        {
            draws.replays(
                (&mut scene.meshes, &mut scene.pipelines),
                (ctx.device, queue),
                &mut pass,
                &mut self.stats,
                (opaque_output, &mesh_replays, &bind_group),
                (reflections, lightmaps.as_ref()),
            );
            pass.set_blend_constant(blend_constant.unwrap_or(wgpu::Color::TRANSPARENT));
        }
        draw_model_particles(
            global_reflections,
            (&particles.models, geometry.zero_data),
            (&mut scene.meshes, &mut scene.pipelines),
            (ctx.device, queue),
            &mut pass,
            &mut self.stats,
            opaque_output,
        );
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("bindings");
        #[cfg(any(target_os = "ios", all(test, not(target_arch = "wasm32"))))]
        if !capturing
            && !offscreen
            && let Some(draws) = &draws
            && let Some(batch) = &mut self.first_draw
        {
            if batch.launch(ctx.device, queue, &mut scene.meshes, draws, opaque_output)
                && let Some(planner) = &mut scene.planner
            {
                // The first-view jobs use the exact visible variants. Avoid
                // serial compilation of hypothetical skin/cull combinations.
                planner.preload = false;
            }
        }
        if let (Some(planner), Some(batch)) = (&mut scene.planner, &draws)
            && output.receiver.taps != 0
            && planner.preload
            && !capturing
            && known_inputs
            && opaque_output.capture_geometry.is_none()
            && opaque_output.raster == RasterMode::Fill
        {
            planner.preload = false;
            render_world::prepare_resident(
                ctx.device,
                &scene.meshes,
                &mut scene.pipelines,
                batch,
                opaque_output,
            );
        }
        let mut bundled_transparency = false;
        let mut transparent_key = None;
        let bundle_pass = MeshBundlePass {
            device: ctx.device,
            bindings: (&bind_group, &environment_bindings),
            output: opaque_output,
            frame: scene.meshes.frame,
        };
        if !depthless && let Some(draws) = &draws {
            // Command observation still emits individual commands and reports the same indices.
            let use_bundle = !pass.records_commands();
            let ordinary = draws.triangles.is_none()
                && (opaque_output.compact_view
                    || (draws.plan.is_some_and(|p| p.indirect.is_some())
                        && !raster_camera.has_custom_projection()
                        && opaque_output.no_sections))
                && opaque_output.direct_lighting
                && opaque_output.global_directional_count.is_some()
                && !has_shadows
                && ao_frame.is_none();
            let shaded = shaded_replay
                && use_bundle
                && opaque_output.no_sections
                && opaque_output.draws_geometry()
                && !opaque_output.linked_transparency
                && !opaque_output.model_particles
                && reflections.local.is_none();
            let bindings = ((ordinary || shaded)
                && SceneUploads::supported(ctx.device)
                && !offscreen
                && inline_origin.is_none()
                && (shaded || region == CaptureRegion::Full)
                && surfaces.is_none()
                && !capturing
                && extensions.is_none()
                && panels.is_empty()
                && !skybox
                && !fog_background
                && lightmaps.is_none()
                && !opaque_output.stenciled()
                && opaque_output.pipeline_state == CapturePipelineState::default()
                && opaque_output.capture_geometry.is_none()
                && particles.models.is_empty()
                && !opaque_output.lod_fade
                && !opaque_output.debug_material
                && opaque_output.attachment_blends.is_none())
            .then(|| draws.bundle_bindings(&bind_group, &environment_bindings, opaque_output))
            .flatten();
            let mut bundle_key = bindings.as_ref().and_then(|bindings| {
                draws.opaque_bundle_key(
                    (&mut scene.meshes, ctx.device, queue),
                    bindings.clone(),
                    opaque_output,
                    orthographic_indices::View::new(&raster_camera, raster_size)
                        .filter(|_| !shaded),
                )
            });
            if !shaded
                && use_bundle
                && sorted_meshes
                && ground_grid.is_none()
                && draws.plan.is_none()
            {
                if raster_camera.is_orthographic()
                    && let Some(key) = &mut bundle_key
                {
                    let alpha: Vec<_> = draws
                        .transparent_batches(output, &camera, reflections)
                        .collect();
                    if alpha.iter().all(|draw| {
                        bundle_mesh_compatible(&draw.mesh)
                            && draws
                                .geometry
                                .deformation_for(draw.instances.start, output.raster)
                                .is_none()
                    }) {
                        key.transparent = Some(alpha);
                        bundled_transparency = true;
                    }
                }
                if !bundled_transparency && let Some(bindings) = bindings {
                    transparent_key =
                        draws.transparent_bundle_key(bindings, output, &camera, reflections);
                }
            }
            #[cfg(target_os = "macos")]
            if !shaded
                && use_bundle
                && opaque_output.compact_projection == CompactProjection::Perspective
                && scene.pipelines.can_prepare_compact_pipelines()
                && let Some(key) = &bundle_key
            {
                scene
                    .pipelines
                    .prepare_compact_pipelines(ctx.device, |add| {
                        draws.visit_compact_pipeline_keys(
                            ctx.device,
                            queue,
                            &mut scene.meshes,
                            (key, transparent_key.as_ref()),
                            (opaque_output, output),
                            add,
                        );
                    });
            }
            let tracked = shaded && has_shadows && ao_frame.is_some() && bundle_key.is_some();
            let animated = tracked
                && bundle_key
                    .as_ref()
                    .is_some_and(|k| k.draws.iter().any(|draw| draw.deformation.is_some()));
            self.stats.shaded_bundle_candidates += u64::from(tracked);
            let prior_draws = self.stats.color_draws;
            let hit = bundle_pass.draw(
                &mut pass,
                &mut scene.opaque_bundles,
                bundle_key,
                &mut self.stats,
                |pass, stats, key| {
                    draws.batches(
                        (&mut scene.meshes, &mut scene.pipelines),
                        (ctx.device, queue),
                        pass,
                        stats,
                        (opaque_output, key.map(|key| key.draws.as_slice())),
                        (reflections, lightmaps.as_ref()),
                    );
                    if let Some(alpha) = key.and_then(|key| key.transparent.as_deref()) {
                        draws.paint_sorted_batches(
                            (&mut scene.meshes, &mut scene.pipelines),
                            (ctx.device, queue),
                            pass,
                            stats,
                            (output, &camera, reflections, None),
                            alpha.iter().cloned(),
                        );
                    }
                },
            );
            self.stats.viewport_bundle_hits += u64::from(hit);
            if hit && tracked {
                self.stats.shaded_bundle_hits += 1;
                self.stats.animated_bundle_hits += u64::from(animated);
                self.stats.bundled_shaded_draws += self.stats.color_draws - prior_draws;
            }
        }
        if !ordered_skybox && !load_color && fog_background && !background_first {
            pass.set_pipeline(scene.pipelines.skybox(
                ctx.device,
                opaque_output,
                custom_clear,
                screen_sky.is_some(),
                None,
            ));
            pass.set_bind_group(0, sky_bind_group.as_ref().unwrap_or(&bind_group), &[]);
            pass.set_bind_group(
                2,
                skybox_bindings.as_ref().unwrap_or(&environment_bindings),
                &[],
            );
            pass.draw(0..3, 0..1);
            if sky_bind_group.is_some() {
                pass.set_bind_group(0, &bind_group, &[]);
            }
            if skybox_bindings.is_some() {
                pass.set_bind_group(2, &environment_bindings, &[]);
            }
        }
        if let Some(style) = ground_grid
            && self
                .grid
                .get_or_insert_with(|| grid::GridPass::new(ctx.device))
                .draw(ctx.device, &mut pass, raster_camera, opaque_output, style)
        {
            self.stats.ground_grid_draws += 1;
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_bind_group(2, &environment_bindings, &[]);
        }
        if depthless && let Some(draws) = &draws {
            draws.paint_sorted_batches(
                (&mut scene.meshes, &mut scene.pipelines),
                (ctx.device, queue),
                &mut pass,
                &mut self.stats,
                (output, &camera, reflections, lightmaps.as_ref()),
                draws.painter_batches(&camera),
            );
        }
        if !capturing && surfaces.is_none() && panels.is_empty() {
            if sorted_meshes
                && !bundled_transparency
                && let Some(draws) = &draws
            {
                if lightmaps.is_some() {
                    pass.set_bind_group(0, &bind_group, &[]);
                }
                let hit = bundle_pass.draw(
                    &mut pass,
                    &mut scene.transparent_bundles,
                    transparent_key,
                    &mut self.stats,
                    |pass, stats, key| {
                        if let Some(key) = key {
                            draws.paint_sorted_batches(
                                (&mut scene.meshes, &mut scene.pipelines),
                                (ctx.device, queue),
                                pass,
                                stats,
                                (output, &camera, reflections, None),
                                key.draws.iter().map(|(batch, _)| batch.clone()),
                            );
                        } else {
                            draws.sorted_transparency(
                                (&mut scene.meshes, &mut scene.pipelines),
                                (ctx.device, queue),
                                pass,
                                stats,
                                output,
                                &camera,
                                reflections,
                            );
                        }
                    },
                );
                self.stats.viewport_transparent_bundle_hits += u64::from(hit);
            }
            draw_direct_models(
                &mut pass,
                (&mut scene.meshes, &mut scene.pipelines),
                &bind_group,
                &mut self.stats,
            );
            if !defer_direct_sprites {
                draw_particles(&mut pass, false, None);
            }
        }
        drop(pass);
        if let Some(snapshot) = &depth_snapshot {
            let sampled_view = stencil.map(|_| {
                depth.texture().create_view(&wgpu::TextureViewDescriptor {
                    label: Some("XRack capture depth aspect"),
                    aspect: wgpu::TextureAspect::DepthOnly,
                    ..Default::default()
                })
            });
            self.opaque_depth.capture(
                ctx.device,
                ctx.encoder,
                (sampled_view.as_ref().unwrap_or(depth), snapshot),
                raster_size,
                (multisampling, reverse_depth),
            );
            self.stats.opaque_depth_captures += 1;
            self.stats.volume_depth_captures += u64::from(needs_volume_depth);
            self.stats.particle_depth_captures += u64::from(soft_depth.is_some());
        }
        if defer_direct_sprites {
            let discard = discard_pass == Some(CaptureDepthPass::SoftParticles);
            let mut pass = viewport_pass(
                ctx.encoder,
                multisampled.unwrap_or(target),
                multisampled.filter(|_| !weighted).map(|_| target),
                Some(depth),
                !discard && (weighted || retain_depth),
                (None, wgpu::LoadOp::Load, stencil_ops(false, discard)),
                keep_capture_samples,
            );
            prepare_pass(&mut pass);
            draw_particles(&mut pass, false, soft_depth.as_ref());
        }
        if let Some(surfaces) = &surfaces {
            let resume_blending = panels.is_empty()
                && !capturing
                && (sorted_meshes
                    || if weighted {
                        has_custom_blend
                    } else {
                        has_particles
                    });
            let destination =
                if let Some((color, depth_snapshot)) = multisampled.zip(depth_snapshot.as_ref()) {
                    ScreenTarget::Multisampled {
                        samples: output.sample_count,
                        color,
                        resolve: (capturing || !weighted).then_some(opaque),
                        keep_samples: resume_blending
                            || continue_opaque
                            || weighted
                            || !panels.is_empty(),
                        depth_snapshot,
                    }
                } else {
                    ScreenTarget::Single {
                        color: opaque,
                        hdr: output.hdr,
                    }
                };
            let [reflected, indirect, bounce] = self.screen_lighting.resolve(
                (ctx.device, ctx.encoder),
                surfaces,
                (destination, depth),
                raster_size,
                (raster_camera, effects),
            );
            self.stats.screen_reflection_resolves += u64::from(reflected > 0);
            self.stats.screen_reflection_pixels += reflected;
            self.stats.screen_indirect_resolves += u64::from(indirect > 0);
            self.stats.screen_indirect_pixels += indirect;
            self.stats.screen_indirect_bounce_passes += u64::from(bounce > 0);
            self.stats.screen_indirect_bounce_pixels += bounce;
            if resume_blending {
                let mut pass = viewport_pass(
                    ctx.encoder,
                    multisampled.unwrap_or(target),
                    multisampled.filter(|_| !weighted).map(|_| target),
                    Some(depth),
                    weighted || retain_depth,
                    (
                        None,
                        wgpu::LoadOp::Load,
                        stencil.and_then(|pass| pass.operations(false)),
                    ),
                    false,
                );
                prepare_pass(&mut pass);
                if sorted_meshes && let Some(draws) = &draws {
                    pass.set_bind_group(0, &bind_group, &[]);
                    pass.set_bind_group(2, &environment_bindings, &[]);
                    draws.sorted_transparency(
                        (&mut scene.meshes, &mut scene.pipelines),
                        (ctx.device, queue),
                        &mut pass,
                        &mut self.stats,
                        output,
                        &camera,
                        reflections,
                    );
                }
                draw_direct_models(
                    &mut pass,
                    (&mut scene.meshes, &mut scene.pipelines),
                    &bind_group,
                    &mut self.stats,
                );
                draw_particles(&mut pass, false, soft_depth.as_ref());
            }
        }
        if !panels.is_empty() {
            let color = multisampled.unwrap_or(opaque);
            let resolve = multisampled
                .filter(|_| capturing || !weighted)
                .map(|_| opaque);
            self.spatial_capture.draw(
                GpuPaintContext {
                    encoder: &mut *ctx.encoder,
                    target: color,
                    size: raster_size,
                    format: output.format(),
                    ..ctx
                },
                panels,
                (
                    depth,
                    resolve,
                    stencil,
                    capture_store(discard_pass == Some(CaptureDepthPass::Panels)),
                ),
                raster_camera,
                region,
                pipeline_state,
            );
            // Panel color and opaque coverage are available to every later
            // blended or transmissive draw in this viewport.
            if blend_after_panels {
                let discard = discard_pass == Some(CaptureDepthPass::BlendingAfterPanels);
                let mut pass = viewport_pass(
                    ctx.encoder,
                    color,
                    resolve,
                    Some(depth),
                    !discard && (weighted || retain_depth),
                    (None, wgpu::LoadOp::Load, stencil_ops(false, discard)),
                    weighted || keep_capture_samples,
                );
                prepare_pass(&mut pass);
                pass.set_bind_group(0, &bind_group, &[]);
                pass.set_bind_group(2, &environment_bindings, &[]);
                if sorted_meshes && let Some(draws) = &draws {
                    draws.sorted_transparency(
                        (&mut scene.meshes, &mut scene.pipelines),
                        (ctx.device, queue),
                        &mut pass,
                        &mut self.stats,
                        output,
                        &camera,
                        reflections,
                    );
                }
                draw_direct_models(
                    &mut pass,
                    (&mut scene.meshes, &mut scene.pipelines),
                    &bind_group,
                    &mut self.stats,
                );
                draw_particles(&mut pass, false, soft_depth.as_ref());
            }
        }
        if let Some((frame, filter, levels)) = capture {
            frame.filter(
                ctx.device,
                ctx.encoder,
                filter,
                levels,
                multisampled.is_none().then_some(target),
            );
            self.stats.transmission_captures += 1;
            self.stats.transmission_mip_passes += (levels - 1) as u64;
            if prepasses[1]
                && let Some((pipeline, draws)) = material_depth.zip(draws.as_ref())
            {
                let (count, shared) = draws.depth_prepass(
                    (&mut scene.meshes, pipeline),
                    (ctx.device, queue),
                    ctx.encoder,
                    depth,
                    &uniform_buffer,
                    (material_stage(true), wgpu::LoadOp::Load),
                );
                self.stats.shared_depth_draws += shared;
                self.stats.material_depth_prepass_draws += count;
            }
            if continue_opaque {
                let discard = discard_pass == Some(CaptureDepthPass::Transmission);
                let mut pass = viewport_pass(
                    ctx.encoder,
                    multisampled.unwrap_or(target),
                    multisampled.filter(|_| !weighted).map(|_| target),
                    Some(depth),
                    !discard && (weighted || retain_depth),
                    (None, wgpu::LoadOp::Load, stencil_ops(false, discard)),
                    keep_capture_samples,
                );
                prepare_pass(&mut pass);
                pass.set_bind_group(0, resumed_group, &[]);
                pass.set_bind_group(2, &environment_bindings, &[]);
                draw_model_particles(
                    global_reflections,
                    (&particles.models, geometry.zero_data),
                    (&mut scene.meshes, &mut scene.pipelines),
                    (ctx.device, queue),
                    &mut pass,
                    &mut self.stats,
                    ColorOutput {
                        pass: ColorPass::Transmission,
                        ..output
                    },
                );
                if let Some(draws) = &draws {
                    draws.batches(
                        (&mut scene.meshes, &mut scene.pipelines),
                        (ctx.device, queue),
                        &mut pass,
                        &mut self.stats,
                        (
                            ColorOutput {
                                pass: ColorPass::Transmission,
                                ..output
                            },
                            None,
                        ),
                        (reflections, None),
                    );
                    if sorted_meshes {
                        draws.sorted_transparency(
                            (&mut scene.meshes, &mut scene.pipelines),
                            (ctx.device, queue),
                            &mut pass,
                            &mut self.stats,
                            output,
                            &camera,
                            reflections,
                        );
                    }
                }
                draw_direct_models(
                    &mut pass,
                    (&mut scene.meshes, &mut scene.pipelines),
                    resumed_group,
                    &mut self.stats,
                );
                draw_particles(&mut pass, false, soft_depth.as_ref());
            }
        }
        if let Some(transparency) = &transparency {
            let discard = discard_pass == Some(CaptureDepthPass::Transparency);
            let mut pass = transparency.accumulate(
                ctx.encoder,
                retain_depth && !discard,
                stencil_ops(false, discard),
            );
            prepare_pass(&mut pass);
            let transparency_group = linked_group.as_ref().unwrap_or(resumed_group);
            if !particles.models.is_empty() {
                pass.set_bind_group(0, transparency_group, &[]);
                pass.set_bind_group(2, &environment_bindings, &[]);
                draw_model_particles(
                    global_reflections,
                    (&particles.models, geometry.zero_data),
                    (&mut scene.meshes, &mut scene.pipelines),
                    (ctx.device, queue),
                    &mut pass,
                    &mut self.stats,
                    ColorOutput {
                        pass: ColorPass::Weighted,
                        linked_transparency: linked_frame.is_some(),
                        ..output
                    },
                );
            }
            if weighted_meshes && let Some(draws) = &draws {
                pass.set_bind_group(0, transparency_group, &[]);
                pass.set_bind_group(2, &environment_bindings, &[]);
                draws.batches(
                    (&mut scene.meshes, &mut scene.pipelines),
                    (ctx.device, queue),
                    &mut pass,
                    &mut self.stats,
                    (
                        ColorOutput {
                            pass: ColorPass::Weighted,
                            linked_transparency: linked_frame.is_some(),
                            ..output
                        },
                        None,
                    ),
                    (reflections, None),
                );
            }
            draw_particles(&mut pass, true, soft_depth.as_ref());
            if let Some(e) = extensions.as_ref().filter(|_| world_alpha) {
                prepare_pass(&mut pass);
                e.render_world_alpha(&mut pass, ctx.device, queue, output);
            }
            drop(pass);
            transparency.composite(ctx.encoder, target);
            if let Some(capture) = capture_multisample {
                capture.reload.set(capture.keep_samples);
            }
            self.stats.linked_transparency_composites += u64::from(linked_frame.is_some());
            self.stats.transparency_composites =
                self.stats.transparency_composites.saturating_add(1);
        }
        if let Some(extensions) = extensions {
            extensions.render(&mut ctx, queue, (target, output.format()), depth);
        }
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("color");
        #[cfg(all(xrg_experiment, xrg_live))]
        if trace_stages.enabled() {
            trace_stages.pipelines(scene.pipelines.cached_draw_pipelines());
        }
        let motion = motion_history.and_then(|history| {
            let mut history = history.borrow_mut();
            let Some((draws, objects)) = draws
                .as_ref()
                .zip(objects)
                .filter(|_| !display_region.is_empty())
            else {
                *history = if reconstruction.is_some() {
                    motion::MotionHistory::tracking_depth()
                } else {
                    Default::default()
                };
                return None;
            };
            let tracking = reconstruction.is_some();
            if tracking
                && (depthless
                    || objects.is_empty()
                    || objects.len() as u64 * 80
                        > ctx.device.limits().max_storage_buffer_binding_size)
            {
                *history = motion::MotionHistory::tracking_depth();
                return None;
            }
            let mut motion_ctx = GpuPaintContext {
                size: if tracking { raster_size } else { ctx.size },
                encoder: &mut *ctx.encoder,
                ..ctx
            };
            let (inputs, count) = self.motion.record(
                &mut motion_ctx,
                queue,
                (
                    &mut scene.meshes,
                    &scene.pipelines.materials[0],
                    &scene.pipelines.deformations,
                ),
                (
                    draws,
                    objects,
                    raster_camera,
                    raster,
                    if tracking { region } else { display_region },
                ),
                &mut history,
            );
            self.stats.motion_vector_draws += count;
            Some(inputs)
        });
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("motion");
        // Only a directly cleared, one-to-one opaque view has a known
        // constant value outside its scissor. The postprocessor checks the
        // identity display transform before using this region.
        static SCISSOR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if matches!(display_region, CaptureRegion::Restricted { .. })
            && !offscreen
            && inline_origin.is_none()
            && !load_color
            && alpha == 1.
            && !supersampled
            && sample.is_none()
            && !effects.active()
            && post.focus.is_none()
            && !post.has_effects()
            && !skybox
            && !fog_background
            && !weighted
            && !capturing
            && panels.is_empty()
            && !has_composites
            && !has_particles
            && ground_grid.is_none()
            && *SCISSOR
                .get_or_init(|| std::env::var_os("XRACK_HDR_SCISSOR").is_none_or(|v| v != "0"))
        {
            post.identity_region = Some((display_region, clear));
        }
        if trace_rays
            && let (Some(color), Some(geometry), Some(z)) = (&post_target, objects, &focus_depth)
        {
            let bias = ray::lod_bias();
            let ray_lod = model.filter(|_| bias != 1.0 || lod_fade).map(|m| {
                m.ray_geometry(&raster_camera, bias)
                    .for_capture(m, raster_camera.layer_mask(), source_filter, None, models)
                    .with_section_caps(&raster_camera, source_filter)
            });
            let geometry = ray_lod.as_ref().map_or(geometry, |g| g.objects());
            self.ray.get_or_insert_with(Default::default).record(
                ctx.device,
                ctx.encoder,
                ray::Inputs {
                    queue,
                    surface: effect_surface
                        .as_ref()
                        .filter(|_| ray_surface)
                        .map(|s| &s.view),
                    color,
                    depth: &z.view,
                    camera: raster_camera,
                    objects: geometry,
                    lights: ray_lights.as_deref().unwrap_or_default(),
                    path,
                    motion: motion.as_ref().map(|m| &m.vectors),
                },
                &mut self.stats,
            );
        }
        let prepared = if let Some(plan) = reconstruction {
            if motion
                .as_ref()
                .is_some_and(|m| m.previous_vectors.is_some())
            {
                self.stats.motion_reconstruction_frames += 1;
            }
            let used = self.reconstruction.resolve(
                &mut ctx,
                plan,
                clear,
                post.reconstruction_exposure(),
                motion.as_ref(),
            );
            self.stats.reconstructed_frames += 1;
            self.stats.history_frames += u64::from(used);
            None
        } else if let Some(source) = &post_target {
            self.resolve_postprocessing(
                &mut ctx,
                queue,
                (source, Some(raster_size)),
                (
                    focus_depth.as_ref(),
                    effect_surface.as_ref(),
                    captures,
                    Some(raster_camera),
                ),
                (post, sample, motion.as_ref(), owner, retain_display),
            )
        } else {
            retain_display.then(|| self.postprocess.pin_direct(ctx.target))
        };
        #[cfg(all(xrg_experiment, xrg_live))]
        trace_stages.mark("display");
        if debug_probes
            && !display_region.is_empty()
            && let (Some(probes), Some(depth)) = (probes, focus_depth.as_ref())
        {
            self.probe_debug
                .draw(&mut ctx, probes, camera, depth, clip_offset, display_region);
            self.stats.reflection_debug_draws += 1;
        }
        if let Some(guides) = guides
            && let Some((lines, uploaded)) =
                self.debug_lines
                    .draw(&mut ctx, camera, &guides, display_region, false)
        {
            self.stats.shadow_debug_draws += 1;
            self.stats.shadow_debug_lines += u64::from(lines);
            self.stats.shadow_debug_uploads += u64::from(uploaded);
        }
        prepared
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
                source: range.start,
                instances: range,
                compacted: false,
            });
        let mut shared = 0;
        for (ordinal, batch) in color_batches.chain(raw_batches).enumerate() {
            let object = &self.objects[batch.source as usize];
            let kind = &object.mesh;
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
        let view = view.filter(|_| self.plan.is_none());
        for (ordinal, draw) in self.set.color_draws(self.plan, self.visibility).enumerate() {
            let object = &self.objects[draw.source as usize];
            if !object.mesh.has_opaque_parts() {
                continue;
            }
            let deformation = self.geometry.deformation_for(draw.source, output.raster);
            if !bundle_mesh_compatible(&object.mesh)
                || deformation.is_some_and(|binding| binding.wide.is_some())
                || (deformation.is_some() && (view.is_some() || draw.instances.len() != 1))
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
                let projection = if !reflected && model_basis {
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
        for (ordinal, draw) in self.set.color_draws(self.plan, self.visibility).enumerate() {
            let object = &self.objects[draw.source as usize];
            let kind = &object.mesh;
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
            let bundle_draw = bundle_draws
                .and_then(|draws| draws.iter().find(|entry| entry.source == draw.source));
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
                let vertices = elements.map_or(&part.vertices, |(_, vertices)| vertices);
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
                    (mesh, part, self.material_override, elements),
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
                    (mesh, part, None, None),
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
                    (mesh, part, None, None),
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
    (mesh, part, replacement, elements): (
        &MeshBuffer,
        &GpuPart,
        Option<&GpuReplayMaterial>,
        Option<(&wgpu::Buffer, &Range<u32>)>,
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
    let (index, vertices) = match elements {
        Some((index, vertices)) => (Some(index), vertices),
        None => (
            mesh.index.as_ref().map(|(buffer, _)| buffer),
            &part.vertices,
        ),
    };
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
        wgpu::BufferUsages::STORAGE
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
        && geometry.objects().iter().all(|object| {
            let mesh = &object.mesh;
            mesh.transmission_blur().is_none()
                && mesh.depth_participation().0 == [false; 2]
                && (format.is_srgb() || mesh.blended_parts().is_empty())
        }))
    .then_some(geometry)
}

pub(super) fn is_opaque_viewport(node: &Node) -> bool {
    background(node).0 as u8 == 255
        && composite_input::viewport_sources(node).next().is_none()
        && node.strings("render-extensions").is_empty()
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

impl Attachment {
    fn get<'a>(
        slot: &'a mut Option<Self>,
        device: &wgpu::Device,
        size: [u32; 2],
        format: wgpu::TextureFormat,
        sample_count: u32,
        readable: bool,
    ) -> &'a wgpu::TextureView {
        if slot.as_ref().is_some_and(|attachment| {
            attachment.size != size
                || attachment.view.texture().sample_count() != sample_count
                || attachment.view.texture().format() != format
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
                    wgpu::TextureUsages::RENDER_ATTACHMENT
                        | if readable {
                            wgpu::TextureUsages::TEXTURE_BINDING
                        } else {
                            wgpu::TextureUsages::TRANSIENT_ATTACHMENT
                        },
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

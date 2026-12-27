# Hardware world batches in SceneView3D

For a game using ECS, start with [GameRuntime and RenderAsset](open-world.md#unified-native-game-runtime). They handle registration, viewport attachment, per-entity updates and release. A declarative scene can use `SceneView3D` and `Model3D` directly. This page covers the low-level API for hosts that need explicit batch and submission control.

[GpuWorld](../crates/xrack-renderer-wgpu/src/scene3d/world/mod.rs) draws opaque and weighted translucent GPU batches in the existing XRack renderer. The AOT and interpreter paths use the same extension registry. Install one registration per independent camera and batch. Keep the returned object alive on the UI thread.

Headless pixel tests can also use a software Vulkan adapter such as Mesa's
llvmpipe. The same workgroup, storage and texture limits apply. For performance
measurements, set `XRACK_GPU_REQUIRE=hardware` in the [GPU benchmark tool](benchmarks/gpu.md)
to require a physical GPU.

```xr
view := SceneView3D {
    width: 100%;
    height: 100%;
    camera-distance: 5;
    render-extensions: ["world/pedestrians"];
}
```

The Rust host can import one skinned glTF node and animation clip. The following example assumes the caller already holds an `AnimatedMesh`, a node index with a skin, and a virtual texture directory.

```rust
use xrack::renderer::gpu_world::{Actor, Batch, Frame, GpuWorld, TileDirectory, Volume};

let (texture, mut pages) = TileDirectory::open(directory, 128, 64, 128, 4)
    .map_err(|e| e.to_string())?;
let grid = Volume {
    origin: [-16., -4., -16.],
    spacing: 1.,
    size: [32, 16, 32],
    bounces: 4,
    reflectance: 0.8,
};
let batch = Batch::from_gltf(model, node_index, 0, 1024, texture, grid)?;
let world = GpuWorld::register_stream("world/pedestrians", batch, move |tile| {
    pages.request(tile)
})?;
world.submit(Frame {
    actors: vec![Actor { fps: 1., radius: 2., ..Default::default() }],
    ambient: [0.32; 3],
    indirect_gain: 1.,
    ..Default::default()
})?;
world.set_time(elapsed_seconds)?;
```

Use `submit` on scene changes and `set_time` to advance animation. The clip and actor buffers remain resident during clock updates. The original `register` and `register_stream` entry points keep their single-mesh behavior. Use `register_scene` for multiple mesh ranges, automatic voxelization and particles. One registration shares the palette, atlas, depth target and lighting history across its ranges.

## Automatic native instance rendering

For the optional XRG mixed-instance path, see [SceneView3D, GpuWorld and XRG](../mlir/docs/MixedVisibility.md). It does not require registering a world. A single viewport can contain both native models and a registered world extension.

Ordinary `SceneView3D` models with frustum culling enabled can use [native indirect draws](../crates/xrack-renderer-wgpu/src/scene3d/instance_compact.rs) without registering an extension. The path applies to at least 3,072 compatible rigid instances in a viewport. Adjacent instances with matching mesh and winding form a run. Runs can use different meshes, index formats, texture bindings and opaque materials. A mesh may contain multiple opaque triangle parts. It requires compute, storage buffers and indirect execution. The native hierarchy accepts 65,535 nodes including cameras. Imported instance tables retain a separate 4,096-row limit. For larger independent crowds use `GpuWorld`.

The GPU reads resident transforms, expands local bounds by the vertex displacement contract, tests the six homogeneous clip planes, performs a stable prefix scan, gathers the original vertex records and fills per-part indirect draw arguments. Color rendering keeps the original materials. Picking and shadow fitting retain their prepared scene geometry. Transparent ordering, layer or distance masks, reflection probes, data streams, lightmaps, custom takeovers, section planes and capture views retain their existing renderer paths.

Each run receives a disjoint range of visibility blocks and destination rows. A segmented scan fills its indirect arguments for all material parts, including a zero count for an empty run. The GPU gathers the unmodified instance records in order. Binding the vertex slice at the run's offset keeps firstInstance zero. Separated runs of the same material remain separated so equal-depth ties preserve scene order.

Inspect `Renderer::scene_draw_stats()` for `gpu_frustum_dispatches`, `gpu_frustum_batches`, `gpu_frustum_candidates` and `gpu_indirect_draws`. Native GPU counts remain on the device. Host counters for known color instances, vertices and CPU culling exclude those indirect counts. The editor's **ECS Diagnostics → Render submission graph** shows the shared submission graph and per-thread cumulative counts, including stages with zero submissions.

## World material palettes

For an explicit [GPU world](../crates/xrack-renderer-wgpu/src/scene3d/world/materials.rs), assign a linear color, an emissive factor and a normalized atlas rectangle to each opaque triangle range. Both the ordinary vertex path and the meshlet path use original triangle indices, including the last partial cluster. The native renderer retains its existing material pipelines. The explicit world palette supports opaque color and emission on one shared atlas.

```rust
use xrack::renderer::gpu_world::{MaterialRange, WorldMaterial};
let left = WorldMaterial { atlas: [0., 0., 0.5, 1.], ..Default::default() };
let right = WorldMaterial { atlas: [0.5, 0., 1., 1.], ..Default::default() };
world.set_materials(vec![left, right], &[
    MaterialRange { mesh: 0, lod: 0, triangles: 0..32, material: 0 },
    MaterialRange { mesh: 0, lod: 0, triangles: 32..64, material: 1 },
])?;
world.update_material(1, WorldMaterial { emission: [0.1, 0.4, 0.8], ..right })?;
```

Mesh and palette indices start at zero. LOD zero is the original mesh. Specify each proxy separately because its topology can differ. Unassigned triangles use the original actor appearance. Empty, overlapping and out-of-bounds assignments reject the complete edit. The palette accepts up to 4,096 entries. An entry edit preserves the triangle mapping, actor buffer, vertex buffers and poses. A single palette edit uploads 48 bytes. Multiple edits before the next draw coalesce into the smallest contiguous range. Compare `material_bytes`, `material_uploads` and `material_index_uploads`. Emission here affects the visible surface. `Instance::emission` controls the object's contribution to the voxel light volume.

### Surface response and transparency

`WorldMaterial.pbr = Some(MetallicRoughness { metallic: 0.7, roughness: 0.35 })` selects GGX direct lighting with Smith visibility and Schlick Fresnel. Both factors must be finite and within 0 through 1. The factors occupy unused lanes in the same 48-byte surface record. The cache supplies diffuse indirect light. Specular environment maps, normal maps and layered coatings remain on the native material path. Omitting `pbr` retains the original diffuse response.

Call `world.set_opacity(0.45)?` to submit a translucent batch in the viewport's weighted accumulation pass. Use `1.0` to restore opaque drawing and hide an entire batch by submitting no actors. This path requires a depth-tested viewport and excludes explicitly sorted views and named captures. A translucent world uses the existing opaque depth buffer, skips depth writes and casts no opaque shadows. When present it selects weighted accumulation for the viewport instead of linked-list storage. Its triangles remain pickable. Keep Hi-Z occluders and particle systems in separate opaque batches. The opacity is uniform across one world.

### Tangent normals, packed channels and reflection

`set_material_layers` takes one `MaterialLayers` per palette entry. The following snippet assumes a four-quadrant virtual atlas, an existing single-entry metallic-roughness palette and base color in the upper-left quadrant.

```rust
world.set_material_layers(vec![MaterialLayers {
    normal: Some([0.5, 0., 1., 0.5]),
    orm: Some([0., 0.5, 0.5, 1.]),
    environment: Some([0.5, 0.5, 1., 1.]),
    normal_scale: 1.,
    reflection_strength: 0.8,
    clearcoat: 0.45,
    coat_roughness: 0.25,
}])?;
```

Normals and occlusion/roughness/metallic (RGB) use the atlas's linear view. Color and the equirectangular environment use its sRGB view. The tangent frame follows derivatives of skinned positions and UVs. Degenerate UVs retain the geometric normal. Supply a roughness-prefiltered mip chain for reflections, with padding at atlas boundaries. A one-level atlas uses a single reflection level. Clearcoat adds a second dielectric GGX lobe over an attenuated base. All channels use GPU page feedback. These optional layers use a separate 64-byte record per entry plus a fallback record. Uploading a different base palette clears the secondary table. Use `update_material` for an in-place base edit or `set_material_layers(vec![])` to clear it.

### Device reservations

`Renderer::set_world_memory_limit` limits reservations for explicit worlds sharing a device on the same owner thread. `world_memory_usage()` samples live reservations, high water, refusals and shared scratch storage. The budget covers the logical batch capacities, atlas leases, Hi-Z storage and static voxel inputs. Equal-size probe workspaces reuse one injection and two propagation buffers in submission order. The last lease releases them. The experimental XRG path uses its own scratch planner. Driver allocations, staging, native scene caches and render attachments are separate estimates. The host can still use the more conservative sum of per-shard reservations to decide whether to admit an ECS projection.

## Physical texture budgets

```rust
use xrack::renderer::gpu_world::TextureLimits;
renderer.set_world_texture_limits(TextureLimits {
    atlas_bytes: 256 * 1024 * 1024,
    upload_bytes_per_frame: 8 * 1024 * 1024,
})?;
let usage = renderer.world_texture_usage();
```

World registrations and captures on the same device and owner thread share the pool. Its default limits are 512 MiB of RGBA page arrays and 16 MiB of uploads per renderer frame. This accounts for physical atlas texels, including the root, independently of other renderer resources and driver overhead. An atlas may receive fewer slots than requested. If two slots or one upload can never fit, initialization reports a budget error. Inspect `atlas_bytes`, `atlas_slots`, `upload_deferrals` and `last_error`. Previously deferred requests have priority at the next frame. The per-atlas upload cap still applies.

Use `release_gpu()` to return the lease and discard device state. A later draw recreates the resources. Remove the registration from the viewport before releasing it if it should stay cold. `reset_stream()` clears mappings and retries failed tile sources while keeping the atlas, poses, particles and lighting cache. Reduce upload limits before creating atlases or after releasing them.

## GPU scene and render graph

The [scene catalog](../crates/xrack-renderer-wgpu/src/scene3d/world/scene.rs) stores the base mesh at index zero. Additional meshes follow in declaration order. All vertices use the same influence schema and UV atlas. Each LOD chain contains progressively smaller triangle lists and strictly descending radius thresholds. Here the caller provides a reduced vertex list with compatible skin indices.

```rust
use xrack::renderer::gpu_world::{GeometryLod, GpuScene, Instance, Particle, ParticleSystem};

let scene = GpuScene {
    lods: vec![GeometryLod { below_pixels: 12., vertices: proxy }],
    particles: Some(ParticleSystem {
        particles: vec![Particle {
            position: [0., 1., 0.], radius: 0.05,
            velocity: [0.2, 0., 0.], lifetime: 2.,
            color: [1., 0.45, 0.2],
        }],
        gravity: [0., -9.81, 0.], restitution: 0.65, drag: 0.08,
    }),
    ..Default::default()
};
let world = GpuWorld::register_scene("world/pedestrians", batch, scene, move |tile| {
    pages.request(tile)
})?;
world.submit_scene(frame, bindings)?;
world.update_actor(0, updated_actor, Instance::default())?;
```

Supply one `Instance` for each actor in `frame`. An invalid binding leaves the previous scene active. `update_actor` marks an 80-byte range. Adjacent writes merge, and a frame with more than 64 fragmented writes can combine them into larger spans. `statistics().actor_bytes` counts uploaded actor data.

## One dependency model for the renderer

The [shared pass compiler](../crates/xrack-painter/src/renderer/graph.rs) lives below both the painter and the scene renderer. Use `xrack::renderer::render_graph::PassGraph` to specify dependencies and compile from the requested outputs. The compiler visits each producer once, prunes unused branches and rejects cycles, missing producers and invalid phase transitions. Inspect `submission_order()` for the frame's command order.

| Scope | Execution and lifetime |
| --- | --- |
| Frame | Window, embedded, preview and snapshot paths submit their command buffers through the same ordered stages. Uploads and rounded masks precede opacity layers. Native scene work and coverage precede the painter. Surface transfers precede readback. Explicit flushes remain where a later operation needs the result immediately. |
| SceneView3D | Capture dependencies and item textures share the iterative traversal. The built-in capture planner still detects strongly connected components and removes feedback reads before drawing. Its material, shadow and post-processing pipelines retain their own state. |
| World | The [world plan](../crates/xrack-renderer-wgpu/src/scene3d/world/graph/mod.rs) uses the same compiler. It resolves compute work before the open color pass and caches plans by active dependencies and dirty light levels. Inspect `statistics().passes` to see the executed stages. |
| Transient resources | Canvas, layer rendering and Hi-Z use one renderer-owned [attachment pool](../crates/xrack-renderer-wgpu/src/frame/transient_textures.rs). Reuse requires matching dimensions and format plus queue completion. Persistent atlases, skin buffers and light history stay with their owners. |

- **Geometry**. Classification uses projected sphere radius in physical pixels and a configurable hysteresis band. The [compaction pass](../crates/xrack-renderer-wgpu/src/scene3d/world/compact.wgsl) preserves actor order inside each mesh and LOD bin. Bins are drawn in catalog order. There are up to 32 ranges, including the full-resolution meshes. Provide a conservative bound that encloses every animated pose.
- **Occupancy**. The [voxelizer](../crates/xrack-renderer-wgpu/src/scene3d/world/voxel.wgsl) processes original skinned triangles for actors intersecting the volume even outside the frustum. It projects along the dominant normal axis and marks covered cells conservatively. Surface occupancy feeds the indirect light solver, direct-light grid traversal and particle collisions. Set `Instance.voxelize` to false for decorative surfaces. Set `GpuScene.voxelize` to false to omit the grid entirely.
- **Existing objects**. With `include_view`, [the native bridge](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/view.rs) also accepts opaque, shadow-casting rigid triangle sections of the viewport's primary geometry. It reuses local vertex streams across transform changes. Deformed, translucent and custom shader sections are excluded. These objects contribute blockers and keep their normal material path. Only the world batches sample the new indirect radiance.
- **Particles**. [GPU simulation](../crates/xrack-renderer-wgpu/src/scene3d/world/particle.wgsl) integrates persistent world-space particles at 120 Hz with drag, gravity and axis-wise restitution. Contact probes use the same occupancy grid and explicit solid boxes. Each recorded frame performs up to 16 fixed steps, requesting redraw to catch up. Rewinding the clock restarts from immutable seeds. Draws use ordered live indices and depth-tested opaque disks. The 32-substep per-tick sweep bound means extremely fast particles can tunnel. These particles drive visual effects and do not generate authoritative gameplay events.

`coarse_instances`, `occupied_voxels` and `live_particles` are delayed GPU counters. `voxel_updates`, `view_geometry_uploads` and `particle_steps` distinguish grid rebuilds, topology changes and simulation progress.

## Meshlet visibility

Use `GpuScene { meshlets: true, occluders: vec![1], ..Default::default() }` when mesh 1 is an opaque structural occluder. IDs use catalog mesh order, including zero for the base mesh. Leave `occluders` empty for cluster frustum culling alone. These switches are opt-in. A shallow view with little occlusion can be faster with the original indirect geometry bins.

1. Draw selected opaque occluders at their current LOD into transient depth. The [Hi-Z pyramid](../crates/xrack-renderer-wgpu/src/scene3d/world/hiz.wgsl) keeps the nearest and farthest depths in every footprint, including clear texels. Reduction handles odd sizes and reversed depth. Multisampling and capture paths disable single-sample occlusion.
2. [GPU visibility](../crates/xrack-renderer-wgpu/src/scene3d/world/meshlet.wgsl) projects each animated sphere. Set `Actor.radius` to cover all poses in unscaled local coordinates. An underestimated bound can hide valid triangles. A sphere entirely ahead of the depth interval can pass as a unit. One entirely behind it can be rejected. A one-pixel margin protects boundaries.
3. The GPU appends ambiguous actors to a work queue and writes an indirect dispatch count. Only this queue needs exact skinned bounds for groups of up to 64 triangles. Eye-plane straddlers remain eligible for hardware clipping. An empty queue requires no CPU readback.
4. Stable compaction retains catalog and actor order, including coplanar ties. Each mesh and LOD gets an indirect command. GPU binary searches find its start and end within the compact list. Padding is limited to the tail of a cluster within that range. One registration supports up to 1,048,576 potential clusters subject to device limits.

Compare `meshlet_vertex_slots` with `meshlet_unbinned_slots` to see how many vertex invocations range grouping avoids. The latter is the old longest-cluster count multiplied by the number of visible clusters. Neither counter includes fragment shading. For ordinary indirect color draws, exact matches of vertex position, normal, UV, joint data and material share indices within each range. Triangle addresses remain unchanged for picking and occupancy. `set_indexed(false)` before allocation selects the reference path. `set_single_sided(true)` additionally drops back faces from drawing and picking. Only opt in on suitable counter-clockwise meshes. Transparent shells, thin sheets, open ends and mirrored geometry can show differences. Hi-Z occluders stay two-sided.

Starting at 16,384 actors or candidate clusters, visibility packing builds masks for blocks of 32 entries, computes their prefix offsets and scatters the live indices in stable order. Smaller inputs use the single-workgroup kernels. Actor and meshlet packing share one scratch buffer because their graph stages finish using it before the next writer. The budget charges the larger requirement once. Use the GPU pass timings for `mask_bins`, `prefix_bins` and `scatter_bins` for actors, and `mark_meshlets`, `prefix_meshlets`, `scatter_meshlets` and `publish_meshlets` for clusters.

Read `refined_meshlets / tested_meshlets` for the fraction needing exact bounds when the denominator is nonzero. `rejected_frustum`, `rejected_hiz`, `visible_meshlets` and `submitted_triangles` describe the final decision without padding. The benchmark's `cluster_ns` includes the sphere pass, indirect refinement and compaction. Statistics arrive asynchronously.

## Animation reuse

The classify pass elects an active representative for each clip hash. Equal sample ranges, playback speed, phase and sampling policy share GPU joint matrices across instances. Distinct keys that hash to the same slot compute separate poses. All geometry consumers including depth, color, meshlet tests and voxelization read the same indirection. `sampled_poses` and `shared_poses` arrive through asynchronous feedback. The final palette stores the three rows used by geometry, or 48 bytes per joint. glTF hierarchy calculations keep full 64-byte local matrices. Capacity still covers the worst case of one pose per actor. Batches with capacity for at least 2,048 actors can dispatch one workgroup per distinct active pose through an indirect owner list. Small raw rigs with fewer than 16 joints keep the flattened dispatch. Clock-only updates reuse the owner list. Shadow casters outside the main camera remain eligible.

`world.set_coarse_animation_hz(12)?` opts distant geometry LODs into stepped animation. The valid range is 0–240. Zero preserves continuous playback and is the default. Full-detail meshes and active voxel contributors always sample continuously.

## Optional GPU surface response

`GpuWorld::set_surface_response` selects effects per resident batch. A default `SurfaceResponse` disables all four. Positions, shadow vertices, meshlet bounds and GPU picking use the same height-dependent bend. Wind does not require per-instance CPU uploads. The indirect occupancy grid retains the rest pose so decorative leaf motion does not force a volume rebuild every frame.

| Setting | Behavior |
| --- | --- |
| `wind_xz`, `bend_height`, `wind_hz` | Horizontal displacement in mesh units at the reference height. The root stays fixed. The normal follows the bend. |
| `transmission` | Thin-surface diffuse response to lights on the opposite side. Use a two-sided batch for leaves viewed from either side. |
| `sheen` | Grazing highlight weighted by surface roughness and the nonmetallic fraction. |
| `light_radius` | Four visibility samples on the disk of a local light. Zero keeps a single center ray. Native directional shadow cascades remain independent. |
| `indirect_response` | Adapt temporal accumulation to sudden changes in indirect energy. Start with `set_indirect_history(0.65)` and an indirect response near one. Clear the history weight on a camera cut. |

Enable `set_probe_shadows(true)` on a linked lighting group before GPU allocation to cache the four visibility masks per receiver cell. Cached filtering is local to the high-detail volume. Receivers outside that volume use one center ray. This trades fine penumbra detail for throughput. Toggling between one and four mask planes requires releasing the GPU allocation first. The renderer includes those planes in its reservation estimate.

Use the [native terrain route](engine-production.md#native-4k-terrain-and-camera-latency) to compare the default settings with `--enhanced`, then with `--enhanced --cached-soft-shadows`. To isolate costs, select a subset with `--effects wind,transmission,indirect,sheen,soft-shadows`. All these options use the same asset bundle, actor count and camera.

## Multi-level world lighting

Set `GpuScene.light_levels` to 1 through 4. Each persistent grid has the same dimensions and twice the cell spacing of its predecessor. With `follow_camera` enabled, the origins snap to cells around the camera. Call `world.focus_lighting(Some([x, y, z]))` to follow another focus in local world meters. Pass `None` to restore the scene policy. Keep coordinates relative to the current floating origin.

Only levels that cross a grid boundary need refreshing for focus motion. Lighting and occupancy use independent dirty masks. Light or solid changes can refresh all irradiance levels without rebuilding unchanged triangle coverage. Motion of actors marked `Instance { voxelize: false, .. }` leaves occupancy intact. Changing participation or removing a contributor invalidates its old or new footprint. A full frame submission with nonzero history still integrates another temporal sample. A transition back to zero history also integrates once. A shifted grid drops incompatible temporal samples. One GPU voxel pass transforms each triangle once and writes every dirty level. Propagation reuses the same pair of scratch buffers for all levels. Sampling blends across a one-cell transition. Occupancy counters describe the finest grid. The arrays `grid_origins` and `level_updates` give placement and work per layer, in fine-to-coarse order. Movement can still trigger a full refresh of a dirty grid. Profile large grids and avoid allocating more levels than the hardware budget permits.

### Dynamic geometry repair

[Damage tracking](../crates/xrack-renderer-wgpu/src/scene3d/world/damage.rs) retains separate old and new bounds for sparse edits, including multiple submissions before the next draw. Every clock update also invalidates animated contributors using the supplied all-poses radius. Rigid meshes from the viewport use transformed bounds. Each grid has at most 16 bricks per axis with power-of-two edges from 1 to 8 cells. Changed bricks are deduplicated independently per level. A teleport does not mark the intervening corridor.

A GPU pass clears only selected bricks and corrects the occupied-cell counter. A second GPU pass selects overlapping contributors, including unchanged objects previously hidden by a moved object, then writes the indirect dispatch size. The same brick mask clips revoxelization of skinned and native triangles. Grid shifts and dense damage use full clears. Damage covering at least half a level or exceeding the bounded list of 256 footprints falls back to the full path. Changing coverage can affect distant shadows, so irradiance is recomputed on affected levels. Point-light-only changes use the narrower repair described below.

Inspect cumulative `partial_voxel_updates`, `cleared_voxel_tiles` and `cleared_voxel_cells`. Call `invalidate_voxels()` before a draw to force the full reference path. Use `--voxelize --moving-actors 16 --levels 3 --meshlets --materials` with `world_gpu_bench` and repeat the same run with `--rebuild-voxels` to compare. The `voxel_ns` column includes the repair clear and selection kernels. Full-buffer clears and other copy commands need separate wall-time measurements.

## Execution boundary

The CPU imports assets, feeds the device with scene inputs, encodes commands and services asynchronous page I/O. The new path requires an adapter identified as a discrete, integrated or virtual GPU, compute support, storage buffers and sufficient capacity. Unsupported devices and invalid batches do not switch to a CPU renderer. Registration checks asset dimensions. Device initialization happens on the first draw. Check `statistics().last_error` and the renderer diagnostics for failures.

| Stage | Work on the device |
| --- | --- |
| [Visibility and skeletal animation](../crates/xrack-renderer-wgpu/src/scene3d/world/pose.wgsl) | Test animated bounding spheres against XRack's actual clip planes. Interpolate uniform samples directly or evaluate glTF translation, rotation and scale channels, resolve each parent chain and multiply inverse bind matrices. Compact visible indices and generate indirect arguments. |
| [Dynamic light volume](../crates/xrack-renderer-wgpu/src/scene3d/world/radiance.wgsl) | Inject point lights and emissive solids, test light segments against opaque bounds, propagate diffuse radiance through a ping-pong volume and filter against history. The fragment stage interpolates the result in world space. |
| [Virtual page feedback](../crates/xrack-renderer-wgpu/src/scene3d/world/pages.wgsl) | Accumulate demand from texture derivatives and fragment addresses. Choose physical victims and missing pages under the per-batch cap. Keep the root resident. |
| [Opaque draw](../crates/xrack-renderer-wgpu/src/scene3d/world/draw.wgsl) | Use eight vertex influences, filter virtual texels across tile edges, shade with direct and indirect light, and draw via `draw_indirect` in the viewport's opaque pass. |

Virtual texture demand is counted at the requested mip, even when the fragment samples its resident ancestor. Four bilinear taps within one page contribute one atomic addition of four. At a tile seam all four taps vote separately. Pixel coordinates spread writes across independent counters for each page. The GPU sums the counters before choosing missing pages and eviction candidates. The counter buffer stays below 512 KiB per batch.

Under a smaller device upload budget the host visits selected pages in GPU demand order. A provider returning `Ok(None)` can be skipped while other tiles are ready. Both the old mapping and the root fallback remain usable until a successful upload publishes the replacement. `pending_tiles` counts outstanding commands, `uploaded_taps` accumulates demand for completed uploads and `tile_replans` counts discarded plans after provider stalls. Inspect them alongside `missing_pages`, `failed_tiles` and `upload_deferrals` to distinguish I/O delays from device limits.

The host maps a small asynchronous I/O command buffer (40 fixed bytes plus 16 bytes per allowed request, 16 per mesh/LOD range and another 48 bytes when meshlets are active). It never synchronously reads the visibility list, poses, probes, or color surface to drive a draw. Mapping a screenshot in a test or benchmark is a separate operation. The pre-color pass writes color and depth. Auxiliary screen-lighting targets remain independent. Use the picking and shadow options below to connect a world batch to a native scene.

## Shared picking and shadow casters

For direct use, call `world.set_native_shadows(true)`. [GameRuntime](open-world.md#unified-native-game-runtime) enables this when creating a batch. In a native viewport with shadow maps enabled and no section cuts, participating actors cast into the native shadow atlas. Each shadow view runs a GPU frustum test against the light camera, including casters outside the main camera frustum. Depth-only commands use the resident posed vertices and indirect instance bins. Full geometry is the default. Call `set_shadow_lod(1)?` for an independent authored shadow proxy. This does not change the color pass, pick triangles or voxel proxy. Use `Instance.voxelize = false` to omit a decorative actor from both occupancy and native shadow casting. The opposite direction uses `GpuScene.include_view` and voxelization to include eligible native geometry in the world light volume. Transparent casters and native section cuts on world geometry are outside this path.

Use `native_model` to translate a prepared opaque rigid placement to ECS model and style components, including layer, tint, pickability and caster flags. `register_rigid` translates ordinary triangle meshes with uniform opacity, linear base color, emission and scalar metallic-roughness factors. Keep textured, layered, mixed-opacity or programmable materials on their native path or supply an explicit GPU asset and atlas. Avoid presenting the same placement twice. `RenderWorld::set_layer_mask` selects the active camera layers for extraction.

Generate a world ray with `SceneCamera::screen_ray`. Queue `GpuWorld::pick(ray, excluded_rows)` before rendering, then poll the ticket after device progress. The next prepared view uses the chosen geometry LOD, deformed vertices and current visibility flags. A two-stage GPU reduction returns one 32-byte result. Each batch accepts at most 16 queued rays. `RenderWorld::pick` can include an existing native `SceneModel`. `poll_pick` merges the nearest results, checks row identity and resolves the ECS generation. Discard stale requests after structural edits. The query covers geometry triangles, excluding particles and postprocessing.

### Depth-only vertex reuse

For opaque native shadows the world can reuse a position across UV, normal
and material seams. The depth index keeps identical position, joint and
weight bits within the same mesh and LOD. Indexed color rendering continues
to respect the seams. Streamed, meshlet and cloth batches keep their existing
paths. A dedicated index is allocated only when it improves vertex reuse.
The reservation includes its upper bound before the first draw. An index
uses two bytes when all vertices fit in 16 bits and four bytes otherwise.

Inspect `shadow_vertices` and `shadow_index_bytes` in world statistics.
Use `GpuWorld::set_shadow_vertex_reuse(false)` before allocation or
`--color-shadow-indices` on either city benchmark to compare with the color
index. Keep light count, cascades, time, wind and sample positions fixed.

## Shared voxel lighting

Before the first allocation, call `world.set_light_group(Some("street"))?` on contributing voxel worlds. With the ECS facade call `runtime.render.set_light_group(asset_key, Some("street"))?` before activating the asset. Only members in the same prepared viewport with identical grid sizes, level counts, origins and spacings exchange occupancy. Use `None` before allocation or after releasing GPU resources for an independent world.

Local voxel repairs complete before merging. When the group has no voxel emitters and every participant permits light reuse, the [occupancy kernels](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/lighting/occupancy.rs) combine several owners per dispatch. Small groups publish all local IDs in one pass. Larger groups reduce into the leading participant's resolved grid and publish it to batches that fit the device binding limit. The leader restores its own IDs last. The original local grids stay intact for incremental updates. Sum `light_merge_dispatches` across participants to count physical occupancy dispatches.

With voxel emitters or `set_light_reuse(false)`, the ordered merge preserves the contributor order. It visits batches in registration-name order, packs foreign HDR emission with RGB8 and a shared six-bit exponent, then restores exact local IDs for self-shadow rejection. Native blockers take precedence, followed by local geometry. Later names win foreign overlaps. Each recipient evaluates its own light list and history against the merged blockers and emitters. Give members matching point lights and solids for a continuous scene. The material palette's visible emission is separate from `Instance::emission`.

A linked world reserves four extra bytes per cell per level. Membership or occupancy changes rebuild the merged grids and relight the full linked volumes. Sparse local repairs remain independent. Static membership and occupancy skip merges. The merged buffer never becomes a source for a later repair. `light_peers` and `light_merges` report current contributors and cumulative rebuilds. Particle collision still uses local occupancy.

A group can solve indirect lighting once per frame when the occupied cells are non-emitting and all members share lights, solids, reflectance, bounce count and compatible history. Changing any of these inputs splits the solves. The GPU copies the solved levels into each peer's persistent history. Check `shared_light_frames` and call `set_light_reuse(false)` for an independent reference. This optimization leaves per-actor self-shadow rejection local.

## Asset and quality contracts

- Provide tightly packed RGBA8 sRGB files named `mip-x-y.rgba`. Mip zero is the sharpest level. A square tree with 64 tiles per edge has the persistent root `6-0-0.rgba`. Each 128-pixel tile occupies 65,536 bytes. The host can substitute its own asynchronous source with `register_stream`. Return `Ok(None)` while loading. On failure the previous mapping survives and the failed page samples an ancestor. Repair its source and call `reset_stream` to recreate the cache. The default [tile directory](../crates/xrack-renderer-wgpu/src/scene3d/world/tiles.rs) runs reads through the existing bounded Tokio asset pool.
- The skin accepts up to 192 relevant nodes including ancestors. glTF clips support step, linear and cubic spline channels. A glTF actor uses `first = 0`, `samples = 1`, a playback rate in `fps` and a time offset in seconds in `phase`. `Skin::Baked` instead uses sample indices, counts, samples per second and a phase in samples. Its palette includes inverse bind transforms. The [import adapter](../crates/xrack-renderer-wgpu/src/scene3d/world/animation.rs) rejects morph tracks in this batch path. The host supplies an atlas and conservative radius for all poses.
- Start with a small light volume and measure. Volumes are dense, finite and axis-aligned. Each dimension is bounded at 128 probes. The scene accepts up to 128 point sources and 128 explicit boxes. The injection cost grows with the number of probes, lights and occluders. Supply proxies for the surfaces that block or emit light, including moving ones. Thin walls below the cell spacing can leak. This technique approximates diffuse lighting on a finite lattice. Automatic surface voxelization is enabled for the scene API. Use zero history when discontinuously replacing lighting.
- `statistics().visible` and `missing_pages` reflect the most recently completed feedback transfer. `draws` records indirect command submissions. `actor_uploads` and `probe_updates` distinguish whole-frame submissions from playback-only updates.

### Point-light repair

For zero-history submissions with unchanged geometry and blockers, the renderer accumulates old and new light footprints across submissions. Each grid expands the space affected by changed lights by the bounce radius. Injection and propagation compute an additional halo so that reused scratch buffers cannot leak stale neighbors. Only the inner box updates the persistent grid. An unchanged or disjoint grid can skip work. `updated_probe_cells` counts these final writes. Moving geometry, changing solids, grid shifts and temporal accumulation can still require full levels. This optimization limits work on a finite lattice.

## Mixed city benchmark

The [city workload](../benchmarks/world/city_gpu_bench.rs) is a render test with a moving camera in [one viewport](../tests/support/city/viewport.xr). All geometry is generated locally. The default run isolates rendering. To measure a mixed load, add `--gameplay-agents N` for up to 1,024 existing pedestrian slots. The [simulation](../benchmarks/world/city_simulation.rs) runs one fixed step per submitted frame and sends the resulting actor poses through the in-memory motion codec before updating the GPU batches. It runs AI with distance tiers, capsule physics, animation events and a positional audio submix. No network socket or audio device is involved. The synthetic flat streets disable stair sweeps for those agents. Use `--stair-sweeps` for the default character behavior or `--supported-stairs` for sweeps that require a supporting rigid body. The street test uses zero gravity and capsule collisions without a rigid support surface. Use the [desktop rehearsal](game-readiness.md#repeatable-desktop-rehearsal) for repeated comparisons.

```sh
bazel run --config=fast-ui //benchmarks:city_gpu_bench -- --frames 600 --warmup 36 --in-flight 2 --late-input --input-hz 120 --gameplay-agents 1024 --drop-every 7
```

`--drop-every 7` discards each seventh local datagram. `gameplay_ns` is included in `update_ns`. Frame intervals describe offscreen throughput. `completed_ns` measures the individual frame to GPU retirement, and `input_to_done_ns` includes simulated input age. Neither measures monitor presentation.

Use `GpuWorld::update_actors` for sorted sparse changes to an existing batch. It validates all slots before writing, merges contiguous runs, accounts for previous and new voxel bounds, and invalidates the batch once. Repeated or out-of-order indices are rejected.

| Group | Instances | Geometry |
| --- | ---: | --- |
| Foreground pedestrians | 12 | 49,972 triangles each, 11-joint animated meshes, no reduced color LOD |
| Other pedestrians | 1,012 | 2,040, 408 or 88 triangles, animated |
| Towers | 768 | Windows, facade bands and rooftop structures with three levels |
| Trees | 2,048 | Trunks and canopies with three levels |
| Ground vegetation | 96,160 | Two beds of 48,080 tufts with three levels |

The 100,000 objects are actor entries, not a count of characters or final visible pixels. The native ground and paths receive the three directional cascades. A 2048 × 2048 atlas per cascade uses 48 MiB of depth storage. The 128 moving point lights use voxel visibility and two levels of indirect lighting. They do not each allocate a cubemap. Each measured camera step advances scene time by 1/60 second. The benchmark checks all layers, shadow submissions and output size. `visible_per_range` and `color_triangles` are delayed GPU counters for geometry submitted before pixel depth rejection. The output reports the last available sample.

```sh
out="$(mktemp -d)"
bazel run --config=fast-ui //benchmarks:city_gpu_bench -- --in-flight 2 --warmup 36 --frames 600 --csv "$out/full.csv" --png "$out/full.png"
bazel run --config=fast-ui //benchmarks:city_gpu_bench -- --in-flight 2 --warmup 36 --frames 600 --shadow-proxy --probe-shadows --csv "$out/detail.csv" --png "$out/detail.png"
bazel run --config=fast-ui //benchmarks:city_gpu_bench -- --in-flight 2 --warmup 36 --frames 600 --shadow-proxy --probe-shadows --lod-scale 0.45 --csv "$out/balanced.csv" --png "$out/balanced.png"
```

All three commands produce 3840 × 2160 output. The second and third use coarser caster geometry where available and cache point shadow visibility at probe centers for buildings and vegetation. Pedestrians retain per-pixel point visibility. The third also biases supporting geometry toward its cheaper levels. `--no-shadows`, `--lights`, `--omit` and `--shadow-size` are diagnostic overrides. Use new file names for every run. Capturing a PNG renders one extra frame with the last pose after timing.

`OffscreenQueue` bounds the number of in-flight submissions to one, two or three. Retiring waits for the original queue submission of the oldest frame and keeps its output leased until the consumer returns. A full ring applies backpressure before writing any frame data. A timeout retains the entry for retry. The benchmark measures from the last warm-up completion, without emptying the queue between warm-up and measurement. It drains outstanding submissions at the end. More overlap can improve throughput while increasing frame latency.

### Grounded crowd workload

Use `--terrain` to add gravity, one fixed road and twenty raised crossings to the capsule simulation while keeping the same rendering assets. Physics uses the capsule center and rendering uses its foot. `ground_contacts` counts supported actors across all steps. `crossing_ascents` counts changes from the road to a raised surface. Both counters include warmup. This is a collision stress test, with no additional rendered terrain.

```sh
bazel run --config=fast-ui //benchmarks:city_gpu_bench -- --frames 600 --warmup 36 --in-flight 2 --late-input --input-hz 120 --gameplay-agents 1024 --drop-every 7 --terrain --supported-stairs --parallel-characters
```

Add `--overlap-simulation` to run a dedicated simulation task on Tokio. The worker owns the game and returns at most one pending pose batch. Render state stays on the main thread. `input_to_done_ns` measures the most recent synthetic camera input through observed GPU completion. `simulation_to_done_ns` starts at the command requesting the matching physics step. In overlap mode `gameplay_ns` measures the worker computation plus the pose upload, outside the synchronous update interval. Neither timestamp includes screen presentation. For immediate camera sampling, the benchmark requests the next simulation step after submitting to the GPU. With `--late-input`, it requests the next independent step as soon as the previous poses are published. This gives the worker the command encoding interval as well as the remaining GPU time. The AI in this test has no dependency on the next camera input. If gameplay needs a new input event, wait for that input before sending a step. Omit `--late-input` to measure the immediate policy. In the acceptance script this option is called `--immediate-input` and applies to gameplay runs only.

Omit `--parallel-characters` for sequential character queries. With the option enabled, the ECS Tokio pool sweeps large groups against a shared snapshot at the beginning of each physical step. Only the simulation owner writes poses back. Dynamic bodies and per-hit reporting retain the sequential controller. A crowd in which characters carry one another may have different trajectories with simultaneous motion. Compare ground contacts, ascents and pose counts alongside timings. Keep the same resolution, shadow settings, input cadence and warmup across runs.

For a simultaneous character group, [the narrow phase](../crates/xrack-runtime/src/scene3d/physics/character_queries.rs) tests an expanded bound over each linear sweep between upright capsules or against a box with aligned axes. Possible hits go through Rapier. Exact repeats can reuse a result only for the same primitive geometry, pose, direction, sweep distance, skin and collision options. A character touching a wall or multiple surfaces can retain 32 results between steps. The result table is derived data and is absent from checkpoints. Other shapes and orientations keep the general dispatcher.

### Sample input close to submission

With two slots, the CPU can prepare a frame while the GPU finishes the previous one. Sampling immediately when a slot opens can leave the newly recorded camera pose queued for almost another frame. Use `OffscreenPacer` to delay that sample. This is opt-in and leaves the renderer and the window event loop free of sleeps.

1. When one frame is outstanding, handle events until `input_deadline()`. Sample immediately for a missing or expired deadline. Keep the newest continuous input state and preserve discrete events such as button presses.
2. Record the monotonic sample time, update the scene, submit to the free slot and record the submission time.
3. Retire the **previous** frame. Call `observe(sampled, submitted, retired)` using the new frame's sample and submit times plus the previous frame's observed completion. Reset the pacer after draining, suspending or changing workloads.

The estimate uses eight recent completion intervals and CPU preparation costs, reserves at least 1.5 ms for scheduling jitter and backs off when a submission nearly misses its overlap window. A recurring spread between the second shortest and second longest intervals can increase that reserve up to one third of the shorter interval. A single exceptional observation cannot set the spread. Long gaps discard history. The benchmark sleeps only in the headless producer. A native host can schedule an event-loop wakeup at the returned deadline.

```sh
out="$(mktemp -d)"
bench="$(bazel info bazel-bin)/benchmarks/city_gpu_bench"
bazel build --config=fast-ui //benchmarks:city_gpu_bench
"$bench" --in-flight 2 --warmup 60 --frames 3600 --late-input --csv "$out/long.csv" --png "$out/long.png"
"$bench" --in-flight 2 --warmup 36 --frames 600 --input-hz 240 --csv "$out/early.csv"
"$bench" --in-flight 2 --warmup 36 --frames 600 --input-hz 240 --late-input --csv "$out/late.csv"
```

Each command keeps full caster geometry, per-pixel point light visibility and the authored LOD thresholds. Use the fixed path without `--input-hz` for paired image checks. Adding `--input-hz` synthesizes a continuous pan signal on an independent clock. Its newest tick changes the rendered camera, so two runs can have different final images. This measures sampled state freshness through offscreen completion. It excludes hardware input, missed intermediate ticks, presentation and scanout.

- `pacing_ns` records the time before sampling. It contributes to the throughput measurement.
- `input_tick`, `input_age_ns` and `input_to_done_ns` are blank without simulated input. Otherwise the last field sums the tick's age when sampled and the time from sampling to completion.
- `interval_ns` measures the interval between two observed GPU completions. This is the frame pacing metric. `--max-interval-us 16666` turns the 60 Hz ceiling into a strict per-interval check.
- `completed_ns` includes time from the start of an update through that frame's retirement. At depth two this can span two completion intervals. It is not display latency.
- `update_ns`, `encode_ns` and `wait_ns` separate scene updates, recording and submission, and waiting for the oldest slot. Waiting overlaps unrelated work at depth two or three. Do not sum these fields to infer a pipelined frame interval.
- GPU timestamps are associated with their original frame ID. Blank fields indicate missing or truncated samples. `viewport_ns` measures the main pass, `shadow_ns` includes caster culling and depth rendering, and `gi_ns` includes light binning and optional cached visibility. Device passes do not include display presentation.

### Light-only updates and shadow probes

`GpuWorld::set_lights` validates and replaces at most 128 lights without copying the actor population. For more than eight lights the GPU builds 8,192 conservative cells with 128-bit masks in world space. A balanced volume uses 32 × 8 × 32. Long streets can use 32 × 2 × 128 or its horizontal transpose, and wide floors can use 64 × 2 × 64. Lighting injection and shading read the same layout key. The GPU intersects light spheres with candidate grid cells in world space and pads for floating-point error and probe footprints. The fragment shader visits set bits in source order and exits after the last nonempty word. Segments safely inside the finest of one or two grids walk linear voxel addresses. Boundary cases, larger stacks and radiance injection retain the clipped traversal. Both paths test voxel ownership. Each directional shadow cascade compacts casters independently, reserving a span per nonempty geometry range in each workgroup. `set_light_grid(false)` selects the all-lights reference. A single-page material atlas omits fragment feedback writes. Multi-page atlases still collect virtual texture demand.

`set_probe_shadows(true)` is an optional approximation for linked voxel worlds configured before first allocation. It samples local light visibility at centers in the innermost grid and preserves surface attenuation and the material response per pixel. Thin occluders and probe boundaries can change appearance. Outside that grid the shader traces the original per-pixel rays. Static meshes with one identity joint and unit first weight skip skeletal work. Animated meshes retain the full pose path.

## Measure locally

```sh
bazel test --config=fast-ui //tests:custom_render_test --test_arg=world_ --test_arg=--nocapture
bazel run --config=fast-ui //benchmarks:world_gpu_bench -- --actors 10000 --frames 60 --relight --lod --voxelize --particles 4096 --csv /tmp/xrack-gpu.csv
```

For an independent-phase skeleton stress run, use a fresh output directory.

```sh
out="$(mktemp -d)"
bazel run --config=fast-ui //benchmarks:world_gpu_bench -- --actors 100000 --shard-size 25000 --unique-poses --uhd --materials --pbr --lod --voxelize --levels 2 --frames 60 --csv "$out/frames.csv" --png "$out/final.png"
```

With `--lod --voxelize`, add `--voxel-proxy` to use the first proxy for occupancy. The API is `world.set_voxel_lod(1)?` before the first draw. The default is zero for full detail. Shorter mesh chains clamp to their coarsest level. This choice is independent of the camera and can change thin blockers, shadowing and particle collisions. Inspect scene-specific pixel differences before opting in.

The UHD viewport is 3840 × 2160. Each synthetic actor has a 64-joint animation and 128 triangles at the highest detail, with a 32-triangle distance proxy when LOD is enabled. The measured endpoint is an offscreen snapshot. The benchmark validates the visible count, independent pose count and per-shard draw statistics. `GpuWorld::fit_capacity(BatchLimits::from_device(&renderer.device))` reduces each fresh shard to fit pose storage, visible lists, compute dispatch and meshlet limits. Geometry must still fit one storage binding.

For a completion measurement, use a persistent offscreen attachment without per-frame RGBA transfer.

```sh
out="$(mktemp -d)"
bazel run --config=fast-ui //benchmarks:world_gpu_bench -- --actors 100000 --shard-size 25000 --unique-poses --uhd --materials --pbr --lod --voxelize --voxel-proxy --levels 2 --completion --frames 600 --csv "$out/frames.csv"
```

The reference command uses the 32-triangle distance proxy. Add `--distant --distant-voxels --single-sided` for an 8-triangle, single-sided distant crowd under a seven-pixel projected radius. Add `--mixed-lod` to enlarge one actor per sixteen and exercise mixed geometry. Use `--meshlets` to test cluster compaction and `--independent-gi` to prevent shared lighting solves. The synthetic poses are independent, but the far proxy references only part of the 64-joint rig. These are geometry and feature stress tests.

`host_completed_us` measures the frame update, offscreen layout, recording, submission and an explicit wait for device completion. The GPU columns sum available timestamped passes. For display verification separately record actual presentation intervals. `--max-frame-us 16666` fails on any measured completed frame above the 60 Hz ceiling. `--png` and `--rgba` use the separate screenshot endpoint and are incompatible with `--completion`.

The [benchmark](../benchmarks/world/world_gpu_bench.rs) uses 16 warm-up frames followed by the requested sample count. The default batch has 64 joints and 384 triangle vertex references per instance. Use `--gltf /absolute/path/mesh.glb --clip 0` to measure a different workload. `--relight` submits a new frame with varying emission. Identical actor data stays resident. `--lod` enables a 96-vertex alternative for the synthetic workload below eight pixels. `--voxelize` enables triangle occupancy and `--particles` accepts up to 65,535 seeds. Without it the scene advances only the animation clock. `--scale 10` requests 960 × 800 physical pixels. Use fresh paths for `--csv` and `--png`.

For a matched visibility comparison add `--cover` to the baseline, then use `--cover --meshlets` and `--cover --meshlets --hiz` with the same frame and actor counts. The occluding mesh adds one actor. Supply `--levels 3` to test three light grids. Geometry, occlusion and lighting contribute separate timing columns. GPU columns require hardware timestamp queries. They sum recorded pass intervals and can exclude copies and gaps. Blank cells indicate unavailable query results. `host_snapshot_us` includes encoding, submission and waiting for the offscreen image. Neither metric measures presentation rate. The [renderer tests](../tests/rendering/custom/custom_render_test.rs) compare actual pixels, page replacement and fallback, occlusion, MSAA, animated glTF geometry and the generated and interpreted hosts.

### Exact local lighting and memory limits

Surface shading and probe injection use the same conservative point-light bins, in source order. For a disk entirely inside the finest grid, the four fragment rays share the grid test and disk axes. Each ray still walks its own voxel boundaries. Cross-grid rays, additional grid levels and box occluders use the general path. Disable the light grid to compare against an exhaustive traversal. Neither path requires the optional probe shadow approximation.

Changing only light energy refreshes irradiance and preserves light bins and probe visibility masks. Moving or resizing a light rebuilds the bins. Changing disk radius, grid origin or occupancy in a linked batch refreshes affected visibility caches. The directional atlas has independent invalidation.

Use `Renderer::set_world_lighting_limit(bytes)` to bound persistent probe histories, light bins, visibility planes and occupancy buffers across GPU worlds on a device. `world_memory_usage().lighting_bytes` is part of `reserved_bytes`. The separate scratch pool and viewport shadow attachments are outside this sublimit. A rejected reservation leaves existing batches intact. Release or resize them before reducing the limit.

### GPU cloth panels

Register a panel with `GpuWorld::register_cloth`. Supply a `ClothGrid` with at least two points per axis and up to 256 points, the same volume, virtual texture and tile loader as a regular batch, and submit a single actor with bounds covering the entire motion. The rest sheet lies in the local XY plane. Pin its upper edge to two animated joint positions, transformed to actor space.

Call `step_cloth` once per rendered update. A step contains local acceleration, a floor height, up to four capsule contacts and an interval of 10 microseconds to 100 milliseconds. Combine fixed ticks before submission. The solver subdivides the interval at 120 Hz and projects structural, shear and contact constraints in workgroup memory. The mutable triangle stream feeds native shadows, picking, voxelization and color. The solver retains velocity across frames and returns to the rest pose after GPU release. Use the CPU cloth panel for gameplay that needs direct access to particle positions.

## Match the enhanced city shading in an offscreen run

~~~sh
bazel run --config=fast-ui //benchmarks:city_gpu_bench -- \
  --enhanced --warmup 36 --frames 600 --in-flight 2 --late-input \
  --csv "$out/enhanced.csv" --png "$out/enhanced.png"
~~~

The [shared effect settings](../tests/support/city/lib.rs) apply the same vegetation
wind, leaf transmission, fabric sheen, indirect response and four-sample
local lights used in `city_window --enhanced`. The offscreen scene has 100,000
resident actors and fixed camera phases. The travelling window adds
streamed terrain, different actor counts and a moving lighting focus.
Compare variants within each workload. Omit `--input-hz` for paired PNGs.
Keep `--probe-shadows` and `--shadow-proxy` off for the full shading and
caster reference. Offscreen queue completion is independent of presentation.

### Conservative local shadow bounds

The enhanced city workloads default to 12 angular bins on each face axis. Use `--shadow-bins 0` for the direct walk, or set a side length explicitly. The public renderer API still requires the caller to opt in before allocating each world.

The light grid retains 8,192 cells. The GPU selects a shape from the actual lamp extents so a long street or a thin floor can use more cells along its longest axes. Direct lighting, radiance injection and probe shadows all read the layout that built the current masks.

On a linked, voxelized batch with one or two lighting levels, call
`GpuWorld::set_shadow_bins(8)` before device allocation. A side length of
4 through 16 selects the angular resolution. Zero disables the extra pass.
The setting is independent of directional cascades. It is mutually
exclusive with `set_probe_shadows(true)`.

The compute pass projects a conservative volume from each light onto six
faces. For each angular bin it records the nearest possible blocker,
the nearest possible blocker with a different owner, and the distance at
which the first owner is guaranteed to cover the entire light disk.
The shader ignores the receiver's own geometry. If the bounds are
inconclusive it still walks the individual rays. A beam can span both lighting
grids. Coarse cells inside the fine grid use the same exclusion rule as the
per-pixel walk. Distances are compared in fine-cell units. Large light
footprints and scenes with explicit box blockers can fall back to the
original traversal.

The cache reserves `128 × 6 × side² × 16` bytes per opted-in batch. At
side 8 this is 768 KiB. A qualifying batch needs more than eight local lights
and the spatial light grid. The `shadow_bound_updates` counter tracks
completed updates for that batch. New occupancy, moved lights, a changed emitter radius
or a shifted grid invalidates bounds. A power-only change keeps the bounds.

After a viewport merges its occupancy, batches with the same grid, bin
count, emitter disk radius and ordered light positions and ranges can share
one angular scan. One dispatch processes up to four batches, subject to
the device storage buffer limit. Each output uses that recipient's own
voxel owners so a receiver can ignore its own geometry even in overlapping
cells. No color pass lookup or host readback is added. Use
`set_light_reuse(false)` to request separate work. Across a linked group,
subtract the sum of `shared_shadow_bounds` from the sum of
`shadow_bound_updates` to count the resulting dispatches.

Add `--shadow-bins 8` to the city benchmark, native drive or acceptance
script for a comparison with the default. Inspect the cost of both
`build_shadow_bounds` and the viewport. A scene with few shaded pixels
may cost more to classify than to trace directly.

## Particle programs and ordered compaction

GPU World advances particles at 120 Hz. Programs containing only wind and
drag use precomputed increments and decay factors in `simulate_linear`.
Attraction, vortices and speed limits select the general kernel. Changing
the program keeps positions, velocities and the simulation clock intact.

Below 16,384 particles one workgroup packs live IDs. Larger systems mark
32 consecutive IDs per mask, compute exclusive offsets and scatter in
source order. The scratch buffer takes eight bytes per mask. The indirect
draw count and live particle feedback are produced on the GPU. Check
`parallel_particle_pack` and `linear_particle_program` in world statistics.

For adapter-side timing and readback validation run
`bazel test //crates/xrack-renderer-wgpu:xrs_gpu_test --test_arg=stable_particle_compaction --test_arg=--nocapture --test_env=XRACK_PARTICLE_PROFILE=1 --test_output=all`.
The test compares every live ID, including partially filled final groups.
No GPU duration is reported for unavailable timestamp queries.

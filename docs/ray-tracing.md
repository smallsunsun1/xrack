# Optional ray tracing

XRack can trace opaque scene meshes with either inline wgpu Ray Query or a
GPU compute shader that traverses a software BVH. Both are experimental.
On a discrete NVIDIA adapter selected through Vulkan or DX12, XRack requests
native inline queries and runs a small hit/miss probe before using them.
The default stays raster on other devices and after a failed automatic
probe. Explicit `auto` may use a compute BVH instead. An explicit `query`
request fails if the probe fails. Choosing `off` disables every view.
An authored `SceneView3D { ray-tracing: true; }` may opt in to portable
traversal without changing device features. The boolean overrides the
inherited view setting, subject to the process-wide off switch.

For a game with a 3D world, UI previews and a map, set
`XRACK_RT_SCENE_ONLY=1` before startup and bind `ray-tracing` only on
the world view. The setting controls which view submits work. Device
selection and the choice of compute or hardware queries are unchanged.
The Bazel `//tests:scene3d_test` target selects this setting for the
raster and explicit-ray fixtures. Two isolated processes also verify
the application's automatic device policy and forced compute path
tracing without that setting. The door test exercises explicit rays
alongside screen-space lighting in the same renderer.

```sh
bazel build --config=fast-ui //examples/ironwood:play //examples/ironwood:frame_bench //:studio
bin="$(bazel info bazel-bin)"
XRACK_RAY_TRACING=auto XRACK_RT_STATS=1 "$bin/examples/ironwood/play"
"$bin/crates/xrack-game-editor/xrack-studio" --ray-tracing compute --ray-debug instances
```

A native host can call `xrack_renderer_wgpu::configure_ray_tracing("auto", "off")`
once before creating its first renderer. Configuration is process-wide.
Changing a shell variable after startup has no effect.

On Mesa 25.2.8, the llvmpipe software Vulkan driver reports Ray Query
support but can crash when building the first triangle acceleration
structure. XRack uses the compute BVH in `auto` mode on this driver.
Explicit `query` mode returns an unsupported-adapter error.

| Setting | Values |
| --- | --- |
| `XRACK_RAY_TRACING` | `off`, `auto`, `query` or `compute`. Omit for the adapter policy above. |
| `XRACK_RT_SCENE_ONLY` | Set to `1` to trace only views with an explicit `ray-tracing: true` binding. Unset or `0` keeps the inherited adapter policy. Global `off` still wins. |
| `XRACK_RT_MODE` | `hybrid` (default) or `path`. Selecting `path` implicitly requests `auto` when no backend was supplied. |
| `XRACK_RT_EFFECTS` | Comma-separated `shadow,ao,reflection,gi` by default. `direct` adds experimental point-light visibility. `path` selects the reference integrator. |
| `XRACK_PT_SMOOTH_SHADOWS` | Correct the direct-light horizon on smooth convex triangles. Set to `0` to use the geometric horizon throughout. |
| `XRACK_PT_BOUNCES` | Secondary segments per camera sample, 1–8, default 3. |
| `XRACK_PT_ROULETTE` | Default 1. Keep the first indirect segment and probabilistically terminate low-energy suffixes. Set to 0 for a fixed bounce limit. |
| `XRACK_PT_RESTIR` | Set to `1` for temporal random replay or `spatial` to add a compatible neighbor's path. Requires path mode, denoising and temporal history. Off by default. |
| `XRACK_PT_CACHE` | Reuse short-lived indirect radiance on rough dielectric surfaces in full-grid RR views with motion vectors. Enabled by default. Set to 0 for a fresh indirect path at each hit. |
| `XRACK_PT_QUEUE` | Set to 1 for the experimental tile-local sorting pass. It disables column dispatch and the separate indirect worklist. |
| `XRACK_PT_COMPACT` | Set to 0 to trace direct and indirect paths in the same pass. Windows NVIDIA Vulkan can split full-grid paths using column dispatch. This covers RR with the indirect cache and full-grid filtered paths with material capture and a layered, emissive or transmissive shader. Plain filtered paths stay inline. Path replay stays inline. |
| `XRACK_PT_STRIPES` | Automatic for native Windows NVIDIA Vulkan path tracing. Set to `1` for the single-dispatch reference or `2` through `32` for a column count. Explicit tile queues and software traversal keep their own dispatch. |
| `XRACK_DLSS_RR_HIGHLIGHTS` | Set to 0 to disable the moving-light highlight correction after Ray Reconstruction. Enabled by default. |
| `XRACK_DLSS_PROFILE` | `quality` (default), `balanced` or `performance` for explicit DLSS. See the [Vulkan integration](../crates/xrack-renderer-wgpu/native/ngx/README.md). |
| `XRACK_PT_DENOISE` | 1 by default. Set to 0 to turn off both the spatial filter and temporal accumulation in path mode. |
| `XRACK_RT_STRIDE` | 1–4, default 1 for path mode and 2 for hybrid. Each traced pixel gets one camera sample. Stride 2 uses a quarter of the raster sample count. |
| `XRACK_UPSCALER` | `auto`, `native`, `temporal` or `dlss`. See [NGX setup](../crates/xrack-renderer-wgpu/native/ngx/README.md). |
| `XRACK_DLSS_RR` | Set to 1 with explicit DLSS, Vulkan, stride 1 and motion vectors to request Ray Reconstruction. Verify `dlss_rr_frames`. |
| `XRACK_RT_DISTANCE` | Camera-to-bounds admission distance and upper limit for secondary rays in world units, default 250 |
| `XRACK_RT_DEBUG` | `off`, `instances`, `shadow`, `ao`, `reflection`, `gi`, `lights`. The Studio equivalent is `--ray-debug` with `--ray-tracing`. |
| `XRACK_RT_STATS` | Set to 1 to sample pose and acceleration structure updates, instance counts, skipped geometry, surface and sampling modes. Use `all` for every ray frame. |
| `XRACK_RT_SLOTS` | Set to 1 to reserve spare Metal TLAS slots. Requires refit and native queries. Disabled by default because a larger tree can make traversal slower. |
| `XRACK_RT_LOD_BIAS` | Scale authored mesh and subtree LOD thresholds for secondary geometry. Default 1. Values above 1 select coarser levels sooner. Values are limited to 0.125 through 16. |
| `XRACK_RT_WAVEFRONT` | Set to 1 for compacted, indirect GPU dispatch of shadow, diffuse and reflection rays. This is an opt-in memory/performance tradeoff. |
| `XRACK_RT_RESTIR_GI` | Set to 1 with `gi` for experimental spatiotemporal secondary-hit reuse. It selects the fused shader when wavefront is also requested. |
| `XRACK_RT_GPU_SKIN` | Set to 0 to force CPU pose generation. Native queries use compute skinning for eligible meshes by default. |
| `XRACK_RT_REFIT` | Set to 0 to rebuild changed acceleration structures. Unchanged meshes are still retained. |
| `XRACK_RT_VK_REFIT` | Use 0 for a full-build control or 1 to request skinned Vulkan BLAS updates on x64 Windows or Linux. Automatic on x64 Windows with NVIDIA Vulkan when refits are enabled. |
| `XRACK_DLSS_MERGE_GUIDES` | Set to 0 to measure the separate motion/depth and material passes. The combined path requires five attachments and 28 bytes per sample. |
| `XRACK_RT_GBUFFER` | Set to 0 to use a short primary ray at each receiver. |
| `XRACK_RT_ADAPTIVE` | Set to 0 to disable interleaved reuse of stable pixels. |
| `XRACK_RT_TEMPORAL` | Set to 0 to disable reprojected per-pixel history and interleaving. |
| `XRACK_RT_VERIFY_SKIN` | Set to 1 for a blocking diagnostic comparing GPU vertex positions with the CPU deformation reference. Leave it unset when timing. |

On discrete GPUs using native Ray Query, explicit ReSTIR GI can allocate
two 32-byte-per-pixel histories up to 3840 × 2160 if the adapter supports
the required buffer size and storage binding. At stride 1 the pair costs
506.25 MiB at UHD, in addition to other ray resources. Other devices keep
the 96 MiB per-buffer ceiling. If a history cannot fit, hybrid tracing
continues without resampling. Verify `restir_gi=true` and `pixels=` with
`XRACK_RT_STATS=1`. Path mode uses its own integrator and history, and
does not run ReSTIR GI. The optional [DLSS Bazel bundle](../crates/xrack-renderer-wgpu/native/ngx/README.md)
can be used with either ray mode. Stride applies to the raster size before
super resolution.

The selected adapter must support the requested storage and texture limits.
The `query` backend uses the experimental wgpu token. An adapter reporting
Ray Query support may implement intersection in software. Validate both
correctness and throughput on each target. `auto` can fall back during device
initialization. A device loss or driver error after initialization requires
renderer recovery.

## Integration and limits

- The ordinary depth-tested 3D viewport supplies mesh geometry before frustum
  culling, the current camera, lights and the resolved linear color buffer.
  Captures, inline geometry and the dedicated GPU World resolve keep their
  existing behavior. Ray effects run before final display postprocessing.
- [Local mesh extraction](../crates/xrack-runtime/src/scene3d/object/pose/vertex_deformation.rs)
  follows the current skin, morph and model-blend pose. [Scene preparation](../crates/xrack-renderer-wgpu/src/scene3d/ray/scene/mod.rs)
  shares rigid geometry. [GPU skinning](../crates/xrack-renderer-wgpu/src/scene3d/ray/skin.rs)
  retains the bind pose and sparse position deltas in ray triangle order.
  The shader applies morph weights before joint transforms and writes BLAS
  vertices and face data in one compute pass. Each live pose keeps an
  independent parameter buffer and bind group. On non-Apple backends,
  animated BLAS builds share one batch, followed by the TLAS and face
  copies. Ordinary geometry commands are recorded before the trace on the
  same view encoder. Canceling a frame drops the unpublished geometry and
  history together. Native refits and explicit pose verification retain
  their separate ordering requirements. Poses without a compatible
  refit are rebuilt. Model blending, morph-only meshes, oversized inputs and
  the portable BVH retain CPU deformation. Transform-only changes reuse
  the mesh and its face data. When a raster material edit replaces a mesh
  wrapper, [ray input matching](../crates/xrack-renderer-wgpu/src/scene3d/ray/scene/reuse.rs)
  checks the shared geometry, selected triangle ranges and packed ray
  properties. A matching rigid mesh keeps its BLAS. A matching skinned
  mesh keeps its bind pose. The dynamic pose still updates every frame,
  and the UV map table checks the mapped materials independently.
- `XRACK_RT_STATS=1` reports reused pose allocations in `pose_reuse` and
  simultaneous morph and skin jobs in `morph_skin`. Use
  `XRACK_RT_VERIFY_SKIN=1` in a separate validation run to compare the
  output positions to CPU deformation. Readback invalidates timing results.
- [Ray depth](../crates/xrack-renderer-wgpu/src/scene3d/ray/depth.wgsl)
  inverts the jittered projection with depth measured from the far plane.
  Both forward and reverse depth can reconstruct distant receivers without
  subtracting large inverse-matrix terms in the shader. Raster-only cutouts
  must be closer than the ray hit in device and world depth. Secondary hits
  can borrow visible material only within the raster surface's own footprint.
- [Vulkan refit](../crates/xrack-renderer-wgpu/src/scene3d/ray/vulkan.rs)
  updates posed geometry in place. Only the same owned BLAS, triangle layout
  and vertex allocation are eligible. The queue submits the skinning prefix,
  raw updates and TLAS build together. Distinct scratch buffers are retained
  until queue completion, with a 64 MiB working budget. An unsupported or
  oversized batch takes the full build path. Every 32nd reused pose rebuilds
  its BLAS to limit tree degradation. Compare `rebuilt`, `skin` and `refits`
  with moving geometry. `pose_reuse` alone only confirms buffer reuse.
- [Metal refit](../crates/xrack-renderer-wgpu/src/scene3d/ray/metal.rs) uses
  dedicated raw encoders for updates. In wgpu-core 30 the public
  `PreferUpdate` request still performs a rebuild. Updated BLASes retain
  their original buffers and vertex counts. A TLAS can only be refitted
  with the same ordered BLAS dependencies. New topology, changing instance
  counts and unsupported backends use a full build. The compute BVH updates
  leaf bounds and propagates them up its tree, rebuilding after
  32 consecutive refits or after a count change.
  A view admits up to 32,768 instances. Hardware ray queries allow up to
  64 MiB of packed triangles, or 1,048,576 unique faces at 64 bytes each.
  The compute BVH retains an 800,000-face limit for its additional traversal
  tree. Both paths respect the device's maximum buffer size and storage
  binding size. The packed buffer holds only the admitted faces. Acceleration
  structures, pose updates and material buffers have separate memory costs.
  Far or over-budget entries are omitted from ray traversal and counted in
  `ray_budget_skips`. The active set releases departed geometry. There is no
  asynchronous disk pager for BVH nodes.
- The primary hit reuses world normals and roughness in the post-effect
  G-buffer. If the scene lacks one, a surface pass draws at ray resolution.
  A path camera ray samples the pixel center. If the material pass has
  the same extent, use its single-sampled depth for the primary hit,
  visible secondary materials and skin diffusion. At a strand or fabric
  edge, sample zero of the separate MSAA pass can belong to another
  surface. This pairing needs no extra draw or depth allocation. The
  main color pass keeps its selected sample count. Hybrid, diagnostic
  and differently sized captures keep the main depth binding.
  Unsupported surfaces retain raster shading. Cutouts, transparent
  overlays, procedural vertex programs and particle geometry can still
  lack matching intersections. An overlay can inherit the opaque
  receiver's lighting change.
- [Lighting](../crates/xrack-renderer-wgpu/src/scene3d/ray/trace.wgsl)
  adds bounded directional contact shadows, diffuse visibility, one diffuse
  bounce and rough reflections. The first shadow-casting directional light
  drives contact tests. Screen hits reuse raster shading. For offscreen hits
  a small previous-frame world-space radiance cache precedes a normal and
  base-color approximation. The cache stores quantized RGB565 and a hash tag.
  Raster shadow slots, SSAO, screen reflections and screen diffuse
  lighting each suppress the matching hybrid correction. The two screen GI
  strengths are tested independently. Reflection replaces a share of the
  shaded result and the remaining share receives diffuse bounce. This is
  viewport-level arbitration with approximate material weights.
- Reprojection checks depth, normal, luminance and motion. Changing owners,
  viewport or a large change in the light, instance or triangle count
  clears history. Hybrid traversal also rejects lighting and geometry
  changes. In denoised path mode motion vectors can retain an estimate
  across small changes. Static views without projection jitter accumulate
  up to 1,024 observations.
- The optional point-light experiment samples up to 32 lights without
  raster shadow maps. It subtracts a bounded estimate of occluded light
  after testing visibility. Unoccluded lights keep the raster result.
- [Path integration](../crates/xrack-renderer-wgpu/src/scene3d/ray/path.wgsl)
  uses the same retained geometry and acceleration structures. Three spare
  vertex lanes store RGB emission. The path material word carries metallic,
  transmission, roughness and IOR. A camera ray tests glass even when it
  did not write opaque depth. Each hit reuses the forward light buffer,
  scope checks, directional lights, spot cones and punctual falloff. For
  up to 16 lights the shader visits the complete list in order without
  decoding a cluster mask. Larger sets use the existing light grid.
  Shadow rays terminate at the first blocker. Each vertex also samples a triangle
  from a 32-entry stratified table weighted by world area and luminance.
  Temporary selection storage is bounded to 4096 records. Subsequent segments sample diffuse,
  GGX reflection or dielectric refraction with total internal reflection.
  Closed, consistently wound nested volumes use the incident and transmitted
  indices at each boundary. A stack holds up to eight crossings, including
  the first interface of a compacted path. Reflection keeps the incident
  medium. An unmatched exit uses the material index and preserves the
  outer stack. Intersecting, non-nested shells need authored cleanup.
  A positive `thickness` with `attenuation-color` and a finite, positive
  `attenuation-distance` enables Beer–Lambert absorption. On a closed
  mesh the renderer integrates the actual segment lengths. A clear inner
  region suspends absorption in the outer glass until the ray exits it.
  A ray missing the far interface uses the authored thickness as its path
  length estimate. A first back face places the camera inside the medium.
  Total internal reflection keeps its extinction and refractive index.
  Split paths retain the previous sampling density and the medium needed
  by the next bounce, including a camera reflection inside glass.
  Emissive triangle and BSDF samples share a solid-angle power heuristic.
  Ray misses sample the viewport lighting cube with the raster orientation
  and intensity. Without a probe, the clear color is visible to glossy
  and transmitted rays only. Authored ambient fill and material occlusion
  apply at the first hit. Camera depth and height fog run once on the
  resulting radiance before the common display exposure and tone mapper.
- Path-traced clearcoat uses a second GGX reflection lobe. Both camera and
  secondary hits evaluate coat amount, roughness, a separate tangent normal,
  vertex masks, texture channels and the material Fresnel curve. Coating
  reduces the underlying response, including emission and transmission.
  The sampling probability and the light-sampling weight include both lobes.
  Coat descriptors occupy 34 additional words per coated material record.
  Scenes without any extra layers skip the coat code. Coated hits
  bypass the diffuse radiance cache to keep moving highlights responsive.
  [The GPU check](../crates/xrack-renderer-wgpu/src/scene3d/ray/coat_test.rs)
  compares bare, polished, satin, mapped and transmissive surfaces.
- Brushed metals use the same anisotropic GGX axis widths during direct
  lighting, bounce sampling and multiple importance sampling. Set
  `anisotropy-strength` from 0 to 1 and `anisotropy-rotation` in degrees.
  An optional `anisotropy-map` supplies direction in red and green and a
  strength multiplier in blue. The base lobe can sit below a clear coat.
  Static meshes use compatible authored tangents or angle-weighted tangent
  frames from shared draw indices. Split normals, UV seams and mirrored
  islands stay separate. Deformed meshes use current triangle derivatives.
  Degenerate UVs fall back to local axes. Unpainted faces store the tangent
  in spare color words. Vertex-painted brushed faces need three extra
  32-bit words when a smooth frame is available.
- Thin-film interference follows the [glTF iridescence extension](https://github.com/KhronosGroup/glTF/blob/main/extensions/2.0/Khronos/KHR_materials_iridescence/README.md).
  Set `iridescence-factor`, `iridescence-index-of-refraction` and
  `iridescence-thickness-maximum` (nm). The factor map multiplies strength
  by red. A thickness map interpolates from minimum to maximum using
  green. The `iridescence-channel` and `iridescence-thickness-channel`
  overrides apply independently. Both maps are linear. A uniform film
  uses the maximum thickness. Zero strength or thickness skips interference.
  The same two-interface spectral fit evaluates metals and dielectrics in
  the forward and path passes. Film, sheen, anisotropy and clearcoat can
  occupy one material. An active film costs 22 words per section.
- Changing a layer on the same mesh can leave depth, base color and
  normal history unchanged. The renderer resets path history for that
  view on a detected change to layered sections and passes the same cut
  to Ray Reconstruction. A new pose with an unchanged finish can keep
  temporal reprojection. Program storage grows with the material,
  traversal, sampling and light-list combinations encountered by the view.
  On DX12 the compute fallback compiles a shared program for coated,
  brushed, fabric and thin-film surfaces to avoid a stall on each layer
  change. Per-hit flags still select the actual lobes. Plain, opaque
  and textured variants stay distinct. Vulkan and native queries keep
  their exact variants. For compute traversal, set
  `XRACK_PT_SHARED_LAYERS=0` to force specialization or `1` to force
  sharing. `XRACK_RT_STATS=1` reports program construction time in ms
  for each new key, including lookups in the device cache.
- For smooth, convex triangles lit near the horizon the path pass can
  lift a direct shadow ray using barycentrically weighted distances to
  the vertex tangent planes. It still traces to the light. Flat, hard,
  inward-facing and untracked normals keep geometric rejection.
  This targets the [shadow terminator problem](https://jo.dreggn.org/home/2021_terminator.pdf).
  It does not change silhouettes or retessellate geometry. Compare on the
  same mesh with `XRACK_PT_SMOOTH_SHADOWS=0`.
- Fabric sheen follows the [glTF sheen extension](https://github.com/KhronosGroup/glTF/blob/main/extensions/2.0/Khronos/KHR_materials_sheen/README.md).
  Set `sheen-color` and `sheen-roughness` on a metallic-roughness
  material. `sheen-color-map` uses sRGB and `sheen-roughness-map` reads
  linear alpha by default. `sheen-roughness-channel` can select a
  different channel. Both primary and reflected hits use the forward
  renderer's Charlie distribution, Ashikhmin visibility and directional
  albedo fit. The fabric layer attenuates the underlying lobes and sits
  below clearcoat. A uniform hemisphere proposal samples broad grazing
  reflections. Its probability participates in the BSDF and light PDFs.
  Each active section adds 22 words. Uniform fabric can share a single
  neutral face, and a zero tint needs no extension. Hits with sheen skip
  diffuse cache reuse. The [GPU regression](../crates/xrack-renderer-wgpu/src/scene3d/ray/coat_test.rs)
  includes a textured sphere behind the camera visible only in a mirror.
- The material capture uses the raster surface shader. Primary hits and
  depth-matched visible secondary hits reuse base color, metalness,
  emission, roughness and normals. The camera receiver carries its checked
  surface match into the integrator, avoiding a second projection, depth
  reconstruction and normal read. Secondary hits and uncertain edges
  still validate independently. A closer raster-only silhouette remains
  visible over the opaque ray scene. Off-screen hits can use transformed
  UV0 or UV1 coordinates for base color, emissive, metalness, roughness,
  tangent normal and transmission textures. A projected camera footprint
  grows with travelled distance. It uses the transformed UV gradients,
  triangle scale and grazing angle at the hit. Minification honors nearest
  and linear mip filters. A base-only sampler keeps level zero. Authored
  mip levels are preserved. Generated color levels filter in linear light,
  with separate data levels even when both views share the base image.
  The sparse table is capped at the lesser of 96 MiB and the device buffer
  limits. Allocate base maps and descriptors first and use remaining space
  for the smallest mip levels across materials. Missing intermediate levels
  interpolate between resident levels. A map whose base cannot fit uses
  scalar factors. If the descriptors cannot fit, optional layers are omitted.
  Glass transmittance uses authored thickness and attenuation distance.
- Set `subsurface`, `subsurface-radius`, `hair-strength` and `hair-tangent`
  on a dielectric material to include its optical response in the ray
  table. A reflection can hit the material behind the camera. The local
  strand tangent follows each instance's transform. Skin diffusion uses
  the radius in the visible image. Secondary hits evaluate spectral wrap.
  On a visible dielectric, `material_subsurface` or `material_hair` in
  a shader can replace the response per pixel. The internal ray material
  pass uses negative half-float codes in the otherwise zero metallic
  channel. Named captures and DLSS reflectance guides retain their normal
  meanings. Skin uses spectral diffuse wrap and short-range screen-space
  diffusion with material, depth and normal rejection. Both forward and
  path shading taper the wrap to zero at the shadow boundary. Each
  channel preserves the integrated Lambertian response, and the weight
  relative to a cosine sample stays finite at grazing incidence.
  This models shallow transport. It cannot follow a random walk through
  hidden tissue.
  Hair uses the strand tangent to orient the anisotropic GGX lobe in both
  sampling and evaluation. Off-screen procedural shaders, deformed UVs
  and participating media still have limited support.
- The built-in filter stabilizes reprojection with depth, normal and
  luminance tests and filters detail relative to diffuse albedo.
  In full-grid path views with motion vectors and alternating raster offsets,
  the filter removes the jitter delta when testing for a stationary receiver.
  A residual below 0.1 pixel per axis keeps the original pixel coordinate.
  This avoids repeated rounding to a neighboring pixel. Moving or jittered
  views with a validated prior sample can average up to 12 observations.
  A jittered view that moves to another pixel caps this at six to limit
  trails when an upscaler also uses history. Smooth surfaces and changes
  in raster lighting shorten the span.
  Reservoir replay and RR retain their own correspondence rules.
  For built-in denoising, the signal stores far-relative depth and removes
  a bounded diffuse color before temporal accumulation. Each spatial tap
  then reads the filtered signal and its guide. The center restores the
  current material color after filtering. This keeps texture details
  attached to the current receiver and avoids a material lookup per tap.
  The skin diffusion stage decodes its own neighbors with the corresponding
  local color. Hybrid lighting and unfiltered paths keep their radiance
  convention. Fresh samples on tagged skin can use a wider spatial kernel
  with depth, normal and luminance rejection.
  The opt-in RR path submits unfiltered ray results and guide buffers
  to NGX. Confirm successful RR with the dedicated counter.
- Path resampling is separate from ReSTIR GI. A fresh sample competes
  with a temporal representative and optionally one randomly chosen
  neighbor of the reprojected pixel. Both replay candidates re-evaluate
  the complete path with current visibility and material data. Duplicate
  seeds and invalid depth or normal matches are rejected. Spatial replay
  is experimental. It can trace three paths per refreshed pixel.
- The indirect cache stores albedo-demodulated secondary radiance. The
  camera intersection and direct shadows are still evaluated every frame.
  Age is capped at three reused frames. Refreshes rotate across 8 × 4
  blocks. Depth, normal, material, camera and illumination checks reject
  unreliable history. Glossy surfaces and glass always trace fresh paths.
  Minor movement of a local light can leave a short indirect response.
  For a moving spotlight, reuse depends on the cone width, change in
  direction, distance traveled and light range. Moderate motion refreshes
  indirect samples while preserving RR history. A sudden turn, a change in
  cone shape or a scene cut also resets reconstruction.
  A rotating directional light has a smaller tolerance across the whole
  scene. A change of up to 0.01 in the unit direction vector (about
  0.57 degrees) keeps both histories. Up to 0.04 (about 2.3 degrees)
  keeps RR history but refreshes indirect paths. Larger steps reset both.
  The comparison is per rendered step. Changing the light's identity,
  shadow flag or layer mask still triggers a cut. These rules apply to the
  RR path. They do not disable direct visibility tests.
- The vendor path also keeps pixel motion for gentle turns of an
  orthographic camera with a fixed lens. It rejects changes of projection,
  turns of two degrees or more, and motion that exceeds the four-percent
  pan limit along either image axis. The translation-only fallback still
  resets on every rotation. The [moving material benchmark](benchmarks/gpu.md#moving-layered-materials-and-ray-reconstruction)
  checks continuous reconstruction at full output size.
- A highlight can travel across a stationary object as a directional
  light turns. With valid RR history, compare the current HDR input
  against the reconstructed image at matching sample positions. A
  quarter-width, quarter-height compute pass estimates the signed
  difference. Each workgroup shares the moments of its 4 × 4 pixel
  cells, then smooths them horizontally and vertically with a nine-tap
  binomial kernel. This gives less weight to isolated
  bright paths, noise with changing sign and pixels near silhouettes.
  Apply the estimate before tone mapping. The result never feeds back
  into the next reconstruction. The pass fades in with light motion.
  Static or masked lights, cuts, other upscalers and native rendering
  skip it. At 2560 × 1440 input the extra RGBA16F scratch target uses
  1.76 MiB. Memory trimming drops it before the retained color history.
  The GPU report counts these passes in `rays.dlss_rr_highlight_frames`.
  Both the cache and the path reservoir use 16 bytes per traced pixel for
  two RGBA16F histories. Above the texture width limit or a combined
  160 MiB budget, the cache is disabled and explicit replay is preserved.
- When compaction is active the first pass evaluates camera intersections,
  emission, direct light and visibility. Completed pixels publish immediately.
  A surviving indirect path appends one 96-byte entry with its surface, ray,
  throughput, sampling probability, lighting and pixel seed. The second pass
  finishes exactly those paths. With RR it writes the normal and specular
  distance and updates the cache. With the built-in filter, the first pass
  writes the normal and luminance. The same slots in the worklist carry
  the previous pixel, luminance change, roughness and history flags. The
  second pass applies the same temporal filter, including the jitter
  correction for super resolution. It does not reuse indirect light or
  shorten the primary query. The camera pipeline stops its loop at the
  first vertex. The indirect pipeline starts at bounce one, so its code
  can omit camera-only ambient light, guides and history checks. The inline
  path visits both types of vertex. All three use the same bounce budget,
  random seeds, visibility tests and throughput rules.
  Each column reuses the same allocation. At 2560 × 1440 the default grid
  reserves 44,236,928 bytes including counters. At 3840 × 2160 the grid
  uses 18 columns of up to 216 pixels and reserves 44,789,888 bytes.
  If all rays in one column would exceed 48 MiB or a device limit, the
  inline path stays active.
  Check `compact` and `scratch_bytes` with `XRACK_RT_STATS=1`. The ordering
  and floating-point evaluation can differ across these shader variants.
- The optional tile-local queue holds at most 128 pixel indices and two counters in
  520 bytes of workgroup memory. A 16 × 8 tile separates likely refreshes
  from potential cache hits before checking visibility. There is no
  device-wide queue, global sort, or CPU synchronization. The extra
  workgroup barrier can outweigh the scheduling savings.
- `XRACK_RT_STATS=1` reports selected paths. Set `XRACK_RT_STATS=all`
  to audit GPU counts for primary hits, indirect cache hits and accepted
  temporal and spatial proposals. Exclude these diagnostic readbacks
  from timing runs.
- The default desktop build of `//examples/ironwood:frame_bench` uses
  `XRACK_XRG=live-mlir`. It routes scalar Fresnel and distance attenuation through
  XRS and links the optimized functions back into Naga. Ray queries and
  resource bindings stay in Naga. The WGSL path remains available on failure.

## Slot reuse and optional lighting experiments

With spare slots enabled, the Metal TLAS retains slots for recently hidden instances. The physical
BLAS reference of a slot stays fixed while its custom index addresses the
current material row. A vacant slot has mask zero. Reactivating a matching
BLAS can reuse it. Adding an incompatible BLAS or exceeding a per-mesh
high-water mark triggers a rebuild. Spare slots are capped at half the live
count rounded up, at most 256. Retired geometry is limited to 48 meshes,
96,000 triangles within the scene budget, and 32 subsequent synchronizations.
A single camera can request a separate ray LOD without changing raster or
picking geometry. It uses authored projected-size and distance levels. Scenes
without these levels cannot benefit from the bias.

[Wavefront rendering](../crates/xrack-renderer-wgpu/src/scene3d/ray/wave.rs)
uses an 8×8 classification pass. The GPU skips the sky, dropped receivers
and reusable history. Workgroup-local counters compact receiver IDs and
three ray classes. A compute pass emits four indirect dispatch sizes,
then separate intersection passes write to disjoint hit arrays. Shading
indexes by the original pixel, preserving its random seed. Set
`XRACK_RT_STATS=all` to audit the four queue lengths via asynchronous readback.
Leave logging disabled for timing. Shadow rays store only the hit distance while diffuse and
mirror rays preserve both IDs. Scratch usage is 76 bytes per trace pixel
plus counters and arguments, about 150 MiB at 1920×1080. The renderer uses
the fused path for debug output, direct-light resampling, path mode, GI
resampling or unsupported buffer sizes and dispatch limits. The queue budget
is 256 MiB.

[Indirect resampling](../crates/xrack-renderer-wgpu/src/scene3d/ray/gi.wgsl)
starts from a fresh cosine-weighted sample. It combines the reprojected
previous reservoir with a neighboring reservoir in area measure, rejects
depth and normal discontinuities and reconnects the selected hit with a
visibility ray. Its normal and hit distance are checked before shading.
Interleaved stable receivers carry the previous reservoir without adding a
new observation. Misses and disocclusions clear it. The world cache ages
over three frames. The two history buffers together
use 64 bytes per trace pixel, limited to 192 MiB. The shader bounds sample
weights and reuse counts, so it can introduce bias. Changing lighting or
geometry can still cause temporal errors. Use `restir_gi=true` in the
trace log to verify activation and compare against ordinary one-bounce GI.

## View-local ray histories

Each rendered camera retains its own acceleration structures, motion and
temporal samples. Views can share compiled ray programs. Identity includes
the scene generation, view path, row scope, element and capture names.
A size or history revision change starts a new sequence. Missing a view
in a submission or abandoning an encoder invalidates its temporal state.

The first four recorded owners are eligible for retention. The first
keeps its usual budget. Up to 256 MiB in additional history, continuation
queues and material tables may persist across frames. This accounting
excludes geometry, motion and driver-owned acceleration structures.
Other views render without scheduling idle refinement. A repeated encode
of one owner in the same frame cannot reuse resources still in flight.
Set `path-accumulation-frames` separately on each `SceneView3D`.

## Incremental compute BVH

For portable traversal, both primary and shadow rays evaluate triangle
edges in a common ray space. The dominant ray axis sets the projection.
The arithmetic budget at an edge scales with the two products in its
determinant. It does not add a fixed distance to geometry. This uses the
ray-space construction in [Woop, Benthin and Wald](https://jcgt.org/published/0002/01/05/paper.pdf)
with a single-precision edge bound in WGSL. The GPU regression checks
shared edges and the outer silhouette independently. The inline hardware
query path still uses the device's triangle tests.


The compute backend uses an eight-bin [surface area heuristic](https://www.pbr-book.org/4ed/Primitives_and_Intersection_Acceleration/Bounding_Volume_Hierarchies)
for rigid meshes with at least 128 triangles. It evaluates all three axes
and stores two or three triangles per leaf. Every split gives each child
at least one eighth of the triangles. Degenerate ranges fall back to a
median split. The extra work and nodes trade one-time build cost and
memory for fewer per-ray triangle tests. At 32 bytes per node, the static
mesh tree costs less than 32 bytes per triangle. Set `XRACK_RT_BVH=median`
to compare the previous layout. Animated poses, small meshes and the
instance tree keep the four-triangle or four-instance median strategy.
Hardware Ray Query builds its own acceleration structures.

When mesh identities and the top-level topology are stable, the compute
backend keeps the immutable mesh-node tail and the GPU tree buffer. It
compares the previous instance bounds using the original row indices.
Only affected leaves and ancestors with changed bounds propagate upward.
The upload merges nearby node ranges and caps the number of writes at 16.
A different mesh set or a rebuilt tree uses a complete upload. A second
unsubmitted view uses independent storage.

`gpu_report()["rays"]` includes `tree_upload_bytes` and `updated_nodes`.
They count compute BVH node payload and changed top-level nodes. Instance
records, native acceleration structures and face data are separate.
Use the moving reflection scene and compare with `XRACK_RT_REFIT=0` at
the same frame index. A stationary scene may never exercise a refit.

For a paired CI check, run `tools/profiling/gpu_bench.py` with
`--scenes shadow,reflection,indirect,lod --modes off,compute` and two
fresh output folders. Pass `--no-refit` for the control. On the second
run, pass `--baseline <control-folder> --quality-only --check-refit`.
This checks image drift across all cases and requires the moving reflection
fixture to refit at least half its frames and halve BVH upload bytes on
the same adapter. Shared runners record timings without gating on jitter.
Use the normal timing and memory comparison on an idle, pinned device.

## Validation

### Check path dispatch and material capture

The automatic path uses 8 × 4 workgroups in separate compute passes on the
same command encoder. At a 2560 × 1440 DLSS Quality input it schedules
eight vertical strips. Each invocation recovers its absolute coordinate
before bounds checking, sampling, reprojection or writing reconstruction
guides. The last strip can overrun the edge. It cannot wrap into another row.
This leaves the number of rays, bounces and effects unchanged. At startup,
`XRACK_RT_STATS=1` reports the number of columns and workgroups per column.
For GPU timing, include every `Ray scene queries` pass in the same view.

When the scene requests its opaque depth prepass, the full-resolution
ray material capture can use a single-sample conservative depth seed.
The existing depth bias preserves equal-depth tie handling. This does not
change the main color sample count. Explicit material prepasses, custom
depth tests, scissored captures and the separate reduced-resolution guide
path are excluded from this extra draw.

See [headless GPU validation](benchmarks/gpu.md) for adapter selection, strict probes and cross-build regression gates.

For an offscreen comparison in a single process configuration use
`python3 -B tools/profiling/ironwood_rays.py "$bin/examples/ironwood/frame_bench" /tmp/ironwood-wave --variant wave`.
Both sides enable ray tracing. The driver alternates the configurations
and checks the active backend and shader variant in a separate capture.
The other available variants are `slots`, `combined` (wavefront plus spare
slots), and `restir-gi`. Run these GPU workloads sequentially. A GPU wait
timeout invalidates the sample. Do not include partial output in the result.


```sh
bazel test --config=fast-ui //crates/xrack-renderer-wgpu:ray_query_test \
  //crates/xrack-renderer-wgpu:texture_budget_test //examples/ironwood:gpu_test
python3 -B tools/profiling/ironwood_rays.py "$bin/examples/ironwood/frame_bench" /tmp/ironwood-ray-run
```

To compare a saved pre-change game binary with the current window build
on macOS, run `python3 -B tools/profiling/ironwood_rays.py "$bin/examples/ironwood/play" /tmp/ironwood-window-run --baseline /path/to/previous/play --window`.
This starts a disabled control and alternates both ray-enabled versions
for two rounds. Each window runs for 14 seconds and measures seconds
3 through 12. The script verifies the active backend and raster dimensions,
and saves a presentation report and raw logs per process.

Use a fresh output directory. The driver alternates the order of enabled and
disabled runs, reports completed GPU queue throughput and CPU-observed
retirement intervals, and records screenshots separately. A changed pixel
count measures image difference only. Check shadows, reflected content and
temporal stability visually. For presentation measurements use the
[window benchmark](../examples/ironwood/README.md) and record the actual
display size and frame cadence separately.

## Reproducing the lighting checks

```sh
bazel run --config=fast-ui //examples/puzzle3d:play_material_study
bazel build --config=fast-ui //benchmarks:gpu_bench //examples/ironwood:frame_bench
```

The four spheres use the same glTF and HDR light. Rotate the key or toggle
the area emitter. The skin material uses an analytic diffusion approximation
for a local sphere. Its shader broadens the diffuse terminator per color
channel and keeps specular sharp. It assumes constant local curvature and
does not integrate transport through an arbitrary mesh. See the existing
`authored_texture.xr` for parallax height mapping.

For a native RR comparison on Windows and NVIDIA Vulkan, run the same
camera route in fresh processes with `XRACK_PT_COMPACT=0` and then with
the variable unset. Keep `XRACK_PT_STRIPES` automatic. Check
`XRACK_RT_STATS=1` for `rr=true`, `compact=true` and the input and output
sizes. The inline control should show `compact=false`. Measure movement
and turns separately from initial loading, and compare both fixed seconds
and sliding one-second windows of distinct displayed frames. Compare still
frames taken at the same simulation tick separately from frame rate.

On Windows, use a current driver and a working DXC installation. Run the
following commands from PowerShell. Use a new report directory per run.
The GPU lab checks the actual device identity and native hit/miss result
and rejects fallback or a path run with zero integrator frames.

```powershell
foreach ($backend in @("dx12", "vulkan")) {
    python tools/profiling/gpu_bench.py --backend $backend --adapter "RTX 4080" --require dedicated --scenes study,ironwood --modes off,query,path-query,path-compute --bounces 3 --stride 2 --frames 32 --warmup 8 --rounds 3 --output ".tools/rtx4080-$backend"
}
```

Compare the same scene, device, driver, stride and bounce count. The reports
contain cold and steady times, allocation counters, ray counts and captured
pixels. Use `--stride 1` for one sample per full-resolution pixel. Use
`--no-denoise` to capture the unfiltered path result. These measurements
end at offscreen completion. The benchmark never substitutes an onscreen
presentation rate.

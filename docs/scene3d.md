# 3D scenes

`SceneView3D` renders a wgpu scene inside a regular XRack window. The viewport takes part in 2D layout alongside buttons, tables, and toolbars. Bind models, cameras, and materials in `.xr`, then update the scene through properties and callbacks.

## Run your first 3D scene

Run this command from the repository root. The example renders a box, cylinder, and cone, with 2D controls for switching materials and cameras.

```sh
bazel run //examples/puzzle3d:play_primitive_meshes
```

You can also open the [example source](../examples/puzzle3d/primitive_meshes.xr) in VS Code and run **XRack: Open Live Preview**. The **3D Stats** panel shows viewport size, meshes, shadows, particles, and render passes. GPU timings require timestamp query support. [VS Code and preview](editor.md)

## Compose a viewport in .xr

This component puts a cube and a rotation button in the same column. Clicking the button changes the angle and updates the `model <- …` binding. You can name the `Actor` record differently. The compiler checks scene inputs against the record's field names and types.

```xr
struct Actor {
    id: string, mesh: string,
    x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float,
    yaw: float, pitch: float, roll: float, color: color,
}

export component BoxDemo inherits Window {
    width: 440px;
    height: 320px;
    private property <float> angle: 20;

    VerticalLayout {
        view := SceneView3D {
            vertical-stretch: 1;
            camera-yaw: 24;
            camera-pitch: 15;
            camera-distance: 4;
            scene-background: #202634;
            model <- [Actor {
                id: "box", mesh: "primitive:box",
                x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                yaw: root.angle, pitch: 0, roll: 0, color: #79c4ad,
            }];
        }
        turn := Button {
            text: "Rotate";
            clicked => { root.angle += 15; }
        }
    }
}
```

- **Models and resources**. Use `@mesh-url("models/example.glb")` to refer to local models constructed with applications. Declares `xr_ui_library(assets = [...])` resources in Bazel. Available when opening a local file selected by the user `MeshLoader3D` Read `asset: meshasset3d`, write it in the volume of the record `mesh-asset: loader.asset`.
- **Camera & Interactive**. `view.project(world)` returns the projection, `view.pick(point)` returns the object ID, `view.hit(point)` returns the hit details. The pick-up point is in logical pixels relative to the upper left corner of the view. The physical query `Physics3D` initiated from the world coordinates can be used on visual `ray-hit` depending on the visible geometry query.
- **Lights and materials**. The viewport receives the list of lights, the environment and the shadow settings. Model records receive PBR materials and material slots, with a reference to the poster `@texture-url`. Available `@material-shader-url` to load programmable materials, with `@shader-url` to load the video mouth after processing.
- **2D and 3D synthesis**. A window can be used `render-mode: "underlay"` or `"overlay"` to select a drawing layer for a relatively ordinary content. It also uses the visual output as the texture of other elements.
- **Physics and particles**. `Physics3D` Provides world, joints and space queries. `particle-emitters` and `particle-affectors` describe the launcher and the influencer, respectively, and can set tails, models and light for particles.

## Streaming placement chunks

Use `xrack_runtime::scene3d::InstanceChunks3D` when different areas of a
world change or unload independently. Keep one `InstancePool3D` per area
and choose a stable `u64` key for each area. The index holds immutable
snapshots. Publish only changed pools.

```rust
use xrack_runtime::scene3d::{InstanceChunks3D, InstancePool3D, InstanceTableRow};

let mut chunks = InstanceChunks3D::default();
let mut block = InstancePool3D::default();
let car = block.insert(InstanceTableRow::default()).ok_or("invalid pose")?;
let origin = xrack_runtime::Point3D::new(990., 0., 0.);
assert!(chunks.publish(17, origin, block.snapshot(), 4.0));

// Mount each chunk at its world-space origin. Placements remain local.
for (key, position, table) in chunks.visible(&camera) {
    upload_visible_chunk(key, position, table);
}

block.remove(car);
chunks.publish(17, origin, block.snapshot(), 4.0); // An empty chunk unloads.
```

Here `upload_visible_chunk` is an application callback that supplies the
table to an `instancetable3d` property. The radius must cover the largest
distance from any instance origin to its mesh, including scale and motion.
Sliced or non-pool inputs and invalid radii are rejected. The result is a
conservative list of whole chunks in key order. The GPU can still cull
individual rows. Include additional areas for off-camera shadow casters or
simulation. Use the index directly for explicit lifetime management, or
use the camera-driven stream below to choose the working set.

Chunk insertion and removal invalidate the top-level BVH, rebuilt lazily
at the next query. Changing bounds within an existing large set refits the
affected leaf and its ancestors. Updates within unchanged bounds only
replace the snapshot. `index_work()` reports cumulative rebuilds and
refitted nodes. Removing a chunk leaves previous snapshots valid.

### Predictive streaming

`InstanceStream3D` indexes a catalog of `ChunkSpec3D` records. Give each
record a unique integer key, a world-space origin, conservative world
`bounds`, a mesh radius, and an estimated byte cost for the full chunk.
The estimate should include the local matrices and all destination meshes
that share those rows. This controls admission of snapshots. The renderer
still owns its [instance buffer budget](#instanced-mesh-detail-and-uploads).

```rust
use xrack_runtime::{Bounds3D, Point3D, scene3d::{
    ChunkSpec3D, InstanceStream3D, StreamBudget3D,
}};

let catalog = (0..100).map(|key| {
    let x = key as f64 * 500.;
    ChunkSpec3D {
        key, origin: Point3D::new(x, 0., 0.),
        bounds: Bounds3D::new(
            Point3D::new(x - 205., -120., -6.),
            Point3D::new(x + 205., 120., 6.),
        ),
        radius: 5., bytes: 800_000,
    }
});
let mut stream = InstanceStream3D::new(catalog).ok_or("invalid catalog")?;
let budget = StreamBudget3D { bytes: 1_600_000, max_in_flight: 2, margin: 20. };
```

Keep the stream between frames. For a camera moving at 100 world units per
second along X and a half-second lookahead, use `[50., 0., 0.]` for the
predicted translation. Here the application provides a Tokio runtime,
`read_pool` and `mount`.

```rust
let frame = stream.update(&camera, [50., 0., 0.], budget).ok_or("invalid motion")?;
for request in frame.requests {
    runtime.spawn_blocking(move || {
        if !request.cancelled() {
            if let Ok(mut pool) = read_pool(request.key) {
                request.complete(pool.snapshot());
            }
        }
    });
}
for (key, origin, table) in frame.visible {
    mount(key, origin, table);
}
```

A subsequent update drains completed requests without blocking. Visible
chunks take priority over predicted chunks, then chunks retained by the
exit margin. Ties use distance and key. Lower the byte budget to evict
lower-priority entries. Remove old mounts on eviction or when they leave
the visible list. Retain the same component and table identities when
the key stays visible. The application can query `ready()` for prefetched
chunks or choose a separate interest volume for physics and shadows.

A dropped request reports failure. Failed chunks may retry on a later
update. Stale completions cannot replace a newer generation. Cancelled
workers still consume a concurrency slot until they return their request.
Rejecting an out-of-bounds snapshot protects the spatial index from
incorrect catalog data. An idle host should schedule another update when
a worker finishes. See the dual-host stream test in
[traffic.rs](../benchmarks/driving_sim/traffic.rs).

## Instanced mesh detail and uploads

Use `@mesh-url("vehicle.glb", auto-lod)` on a model with an `instance-table`.
The importer generates simplified meshes when it can preserve the asset within
the error budget. A regular mesh URL keeps the original geometry.

* For a rigid table with a single unmodified mesh, an orthographic camera
  estimates the largest individual copy in logical pixels. Spacing the rows
  farther apart does not force full detail. A shared level can reuse the
  existing poses without sampling the whole table again.
* Large opaque runs that still need the primary level can classify rows on
  the GPU for a standard lens. The compute passes test the frustum and
  projected extent, scan visible bits in source order, and gather into
  disjoint per-level ranges. Indirect commands read the counts on device.
  This path uses extra scratch space proportional to rows times levels.
  `gpu_lod_batches` counts submitted bins, including empty ones. Indirect
  draw count does not reveal the number of triangles that reached the GPU.
* A view may mix automatic levels with ordinary rigid meshes. A fixed mesh
  gets one bin with no size test. Each automatic level binds its own mesh
  and matching material range. Eligible indexed meshes can use palette
  multi-draw even when another level has a different number of parts.
  Eligible rigid translated tables keep the primary placement stream on
  the GPU while the camera still selects the primary mesh at group level.
  Repeated views with the same seed and projection reuse the LOD draw
  template. The GPU still classifies and counts live instances per view.
  Check `resident_lod_plan_hits`, `resident_table_views` and
  `gpu_lod_batches` together. Group bounds, fades and camera-dependent
  fallback decisions remain on the CPU. Enabling automatic
  simplification can change individual pixels.
* Manual factors, authored distance levels, fading, skinning, morphs and
  unsupported streams keep their corresponding CPU paths. Shadow passes
  that require the complete caster list do not use per-copy GPU bins.
  When an automatic group selects its primary mesh, the shadow pass can
  reuse its resident transforms. The camera may then cull occluded
  materials separately. Depth prepasses without shadows can reuse the
  per-copy LOD bins. A change to a group-level replacement or a fade
  still selects the ordinary geometry path.
  Picking uses the CPU-selected geometry and stable placement identity.
* On a compute-capable device, large rigid tables can retain their local
  affine matrices on the GPU. The parent update pass composes world rows
  before culling and drawing. It uses absolute transforms, so replaying a
  motion does not accumulate drift. Groups with an identical table and
  slice share a single local buffer. For direct rigid tables the CPU keeps
  the world origin and winding, composing the forward basis for bounds
  and the inverse for local queries on demand. Captures and reparenting
  materialize the full transform first. Automatic LOD computes group
  bounds and the largest copy radius in one traversal.
* The fast path requires a reusable stream of at least 1,024 rows, opaque
  rigid placement, contiguous source indices, an identity mesh offset and
  unchanged per-row material, lighting and selection data. It accepts up to
  64 changed groups of at least 128 rows each. A translation descriptor
  costs 32 bytes per moving group. An affine descriptor costs 64 bytes.
  Local matrices cost 48 bytes per unique source row on the first upload.
  Include this cost when comparing short-lived tables.
* Population changes, unsupported devices, changes to winding, custom
  data, sparse edits and deforming geometry retain their existing upload
  paths. Repeated translation columns can still use an exactly verified
  period. Independent movement can require dense coordinate uploads.

Use the differences between two `Renderer::scene_draw_stats()` samples to
check `gpu_parent_dispatches`, `gpu_parent_instances`, `gpu_parent_bytes` and
`gpu_local_transform_bytes`. The last two are included in
`instance_upload_bytes`. A warm steady-state run should have no local
matrix uploads if the same table remains resident. The benchmark checks
these counters alongside pixel coverage and GPU level selection.

To compare the original, automatic and forced levels, use an empty output
path on a compute-capable GPU. Pass `--baseline /path/to/old/driving_sim_bench`
to include a previously built binary with the same replay interface.

```sh
bazel build //benchmarks:driving_sim_bench
python3 -B benchmarks/driving_sim/verify_lod.py .tools/fleet-lod-run
```

The replay checks for 10,000 populated cells, identical transforms, and
actual indirect execution in a separate mixed-scale grid. It saves raw RGBA
frames, upload and submission counters, sampled silhouette overlap, and
warm offscreen throughput including queue drain. It does not measure VSync
or desktop composition.

### Updating and picking a shared model

A shared mutable model with up to 16,384 rows can reuse authored nodes by
stable row key. For a fixed hierarchy of uniquely named visible nodes and
single static meshes, both backends also keep the depth-first order, subtree
ranges and mapping from model rows to draw objects. A leaf edit visits that
row. A parent edit visits its subtree in parent-first order, even when children
were authored first. Overlapping updates are merged.

The cache can keep two generations. A pinned scene, its geometry and its
object slice remain immutable. When a generation becomes available, it
replays the edits accumulated since its last use. The first frame, a change
of structure, an incompatible row or two busy generations require a rebuild.
A weak GPU reference can require moving contiguous object storage. Full
scene comparisons, material changes and the cost of drawing visible triangles
remain separate from projection.

#### Spatial indices, culling and GPU commands

After a retained scene has been queried, the next sparse edit carries its
visibility index forward. The index maps each object to its BVH leaf and
each node to its parent. Refit updates the changed boxes and takes the union
of affected children from the leaves up. A fixed frustum retests pending
rows and shares the previous mask until a visibility bit changes. Camera,
viewport or section-plane changes invalidate the view result. Edits covering
more than a quarter of a snapshot fall back to a fresh index. Other query
caches remain lazy.

An immutable publication ID links each scene to its immediate predecessor.
The renderer patches contiguous spans of 72-byte instance records only when
the resident stream matches that predecessor and its draw layout is still
compatible. Missed publications, a changed mesh or winding, outstanding
readers and earlier draws using the buffer can require normal preparation.

For one opaque rigid batch with one triangle part and at least 3,072
instances, the indirect path can bind the original vertex buffer directly
at each visible span. Visibility changes split or join the spans. A stable
count keeps the GPU command intact. Changed counts rewrite the affected
20-byte records. This path requires GPU indirect support and an unfiltered
camera pass without shadows. More than 128 spans, custom instance data,
transparent materials, LOD bins and other ineligible passes retain the
ordinary rendering path. This optimization avoids per-instance preparation
on the supported path. It does not implement partial framebuffer redraw.

Inline lists, nested model dependencies and pending geometry jobs keep the
full projection path. Physics, cameras, constraints, LOD groups, imported
animation and instance tables use their existing preparation paths. To
exercise sparse edits, run `bazel test //tests:spatial_repeat_test`. The test
checks a 10,000-row hierarchy against a fresh projection and checks the
visited row count independently of wall-clock timing.

After a frame is submitted, native Rust clients can query the same immutable
object slice that was drawn. For example, keep the ticket between frames.

```rust
let mut ticket = renderer.pick_instances(
    geometry.objects(), origin, direction, 500.0, None,
);
// In a later event-loop iteration, after normal GPU progress
if let std::task::Poll::Ready(hit) = ticket.poll() {
    if hit.valid {
        println!("{} instance {}", hit.object_id, hit.instance_index);
    }
}
```

For an eligible full resident stream of at least 128 instances, a compute
pass reads the draw matrices and rejects ray misses against conservative
boxes. Readback costs four bytes per 32 instances. Exact triangle tests run
on the CPU in source order for surviving rows. The first query on a snapshot
also scans its local bounds. Check `uses_gpu()` for dispatch and
`candidate_count()` after completion. Unavailable compute, a different
snapshot, a compacted view or readback failure falls back to a CPU query.
The ticket refers to its original snapshot. Drop obsolete tickets when a
newer pointer position supersedes them. Ordinary synchronous DSL picking
continues to use the existing CPU path.

## GPU material visibility for SceneView3D

The native renderer can classify **individual material parts** of large
opaque instance batches. Each part has a local mesh bound, an ordered
instance stream and its own indirect command. A wheel and a cab can have
different visible instance counts. GPU prefix sums preserve source order.
Compatible indexed meshes use a resident palette and a multi-draw call.
No count readback is required for drawing. With no eligible blockers and more than two parts
per instance on average, automatic mode shares one frustum result between
the parts while still generating a separate indirect command for each.
`XRACK_XRG_CULL=hybrid` forces the fine-grained comparison on eligible
multipart meshes even in that case.

For current-frame occlusion, the CPU projects faces of solid built-in
boxes and inscribes a conservative screen rectangle in each eligible
projection. It retains up to eight of the largest rectangles. The GPU
rejects a part only if its complete projected bound lies strictly inside
one rectangle, behind the far side of the box. Border uncertainty, near
plane crossings and ambiguous depth keep the part visible. A moving box
can reveal rows immediately. Imported models are candidates for culling
but their bounding boxes do not prove coverage. Ordinary scene picking
continues to query the original geometry.

### Shared submission and depth

`GpuWorld` and `SceneView3D` share triangle material assignment, indirect
record addressing and submission, and the current-frame depth pyramid.
The adapters retain their respective object identities. Game material
layers and the ordinary viewport's compact PBR factors have different
payloads.

* For 2–64 compatible opaque, untextured parts on one indexed mesh, a
  vertex slot selects a material in a single bound table. The shader reads
  that slot in both the vertex and fragment stages. One indexed multi-draw
  covers the original commands in order. This is indexed access to material
  factors. A shared
  vertex with conflicting material IDs, mismatched pipeline states, custom
  programs or an unsupported indirect base instance keeps individual draws.
  A backend can expand a multi-draw into multiple native commands.
* On devices supporting non-uniform resource indexing, compatible opaque
  parts can share parallel arrays of base textures and samplers. A slot
  selects both resources and its own material factor. The capacity is the
  smaller of half the total descriptor budget and the sampler budget,
  capped at 64 and requiring
  at least eight slots. A mesh can mix nearest and linear filtering. It
  still needs UV0 without transforms and no additional maps. Vertex colors,
  custom channels, live item textures and unsupported variants retain
  individual draws. Each descriptor table belongs to one mesh.
* Rigid models composed exclusively of large static instance tables (at
  least 128 placements each) keep their source templates and local transforms.
  Combining those models can expand the final viewport directly, skipping
  the intermediate arrays of transformed objects. Explicit geometry queries
  still materialize a snapshot on demand. LOD, skins and authored collision
  geometry keep their existing preparation paths.
* Rust applications can batch insertion, removal and motion with
  `xrack_runtime::scene3d::InstancePool3D`. Publish a snapshot to an
  `instancetable3d` input once per tick, as in the
  [traffic benchmark](../benchmarks/driving_sim/traffic.rs). The same
  table works with a generated setter or the interpreter's
  `Value::InstanceTable3D`.

  ```rust
  use xrack_runtime::{Point3D, scene3d::{InstancePool3D, InstanceTableRow}};

  let mut pool = InstancePool3D::default();
  let vehicle = pool.insert(InstanceTableRow::default()).ok_or("invalid pose")?;
  let moved = pool.update(vehicle, InstanceTableRow {
      position: Point3D::new(12., 0., 3.),
      ..Default::default()
  });
  assert!(moved);
  app.set_fleet(pool.snapshot());
  ```

  Keep the handle for subsequent updates. Removing a vehicle moves the
  last row into its slot, so a saved row index can refer to another vehicle.
  Use `pool.index(handle)` to resolve the current slot. Old snapshots keep
  their original keys. The pool accepts positive scales, white tint and
  zero custom data. Use ordinary instance tables for other attributes.
  A snapshot shares immutable pages of 32 placements, row keys and origin
  bounds. An update rebuilds the touched pages and a small page directory.
  Removing a tail row also refreshes the shortened page. A snapshot can
  outlive subsequent edits to the same pool. An unchanged snapshot reuses
  its table identity. The renderer
  coalesces adjacent dirty rows and uploads 48 bytes per changed transform
  once per shared source range, even across several meshes. Check
  `resident_patch_rows` and `resident_patch_ranges`. Skipped versions
  force a local matrix refresh before any new deltas can apply.
* After a successful opaque GPU material pass, eligible translated tables
  can skip the final world-space array on subsequent frames. The runtime
  computes coordinate extrema once per immutable source. Translating both
  corners proves all row origins are in range. A conservative failure,
  including a slice whose source exceeds the limit, preserves the filtered
  expansion path. A layout check compares source identities, slice offsets,
  counts and local mesh state. Current loose box transforms drive occlusion.
  The GPU composes absolute transforms again before culling. The seed
  geometry provides immutable draw metadata, never the current picking data.
  Up to four recently used layouts, each with at most 64 runs, can be
  retained. Mesh and material changes, new table identities, view filters
  and ray tracing can still require a new seed or full geometry.
* `selected-object` and `selected-nodes` are resolved against the live model.
  Selection follows the authored object or node row, not an arbitrary
  individual copy. The GPU changes the selection bit when composing the
  absolute pose. Clearing a selection clears the bit on the next draw.
* A table's `instance-start-index` and `instance-count-override` can move,
  shrink and regrow inside the originally uploaded range. GPU slots keep
  their absolute ordinals. Frustum and occlusion passes skip inactive slots
  before counting draws. Bounds and picks use the current logical rows. The
  full reserved range still consumes GPU memory and dispatch work. This
  path requires at least 128 live rows per table and at least 3,072 rows
  in the initial rigid draw set. A pool that grows at the same starting
  index reserves at least the requested size or about 12.5% more slots,
  rounded to a 32-row boundary within the table limit. Existing instance
  data moves by device copies. The renderer rebuilds layout metadata
  on a capacity change, then reuses the reserved slots. Monitor
  `resident_growths` and `resident_migrated_bytes` for these events.
  Migration bytes count device copies of destination instance rows
  separately from host uploads. Replacing the source, changing the
  material layout or exceeding device limits can still require a new seed.
* Cameras with the same pose, live range and selection can reuse the same
  composed vertex buffer. Visibility, depth and indirect outputs belong to
  each view. Different highlights or poses in the same frame must not
  overwrite a buffer still in use by a sibling view.
* Camera depth, ambient occlusion and shadowed views can use the same
  resident rigid transforms. With opaque material occluders and no early
  depth consumer, the shadow pass reads the unpermuted source. Camera
  classification, scan and gather are recorded after shadow depth and
  before the color pass. This lets the GPU schedule independent work
  without another queue submission. `deferred_visibility_views` counts
  this ordering. It does not measure hardware overlap. Early depth, AO
  and views without suitable occluders keep the common frustum stream.
  The default fits light ranges on the
  CPU using live poses. Between frames, call
  `renderer.set_gpu_shadow_fitting(true)` to move range calculation for
  eligible uncascaded directional lights to the GPU. Measure both modes
  on each target. On M1 Max the compute path reduced submitting-thread
  time but also reduced throughput. The GPU projects live instances into light space
  in tiles of up to 128 rows. A second compute pass reduces those bounds
  and writes the projection used by depth and shading in the same command
  stream. This includes off-camera casters and excludes unused capacity.
  `resident_shadow_fits` counts projections encoded on the device.
  Cascades, point and spot lights, authored shadow envelopes and fog
  receiver bounds retain CPU fitting. Only a complete run may use
  both partitions of a camera-compacted buffer. A partial range reads
  the original instance stream. Debug and filtered passes may still expand
  geometry. Compare both hosts with `//benchmarks:traffic_gpu_test`.
* Each retained pool layout owns its local matrix revision and associated
  pose bindings. Returning to an unchanged chunk preserves its patch base.
  Missing an intermediate revision still requires refreshing the source.
  The cache budget includes all retained local buffers and pose packets.
* The renderer retains up to 32 MiB of instance rows, local transforms
  and pose packets by default. Use `renderer.set_scene_instance_budget(bytes)`
  between frames to adjust the cap. The renderer evicts the least recently
  used layouts at frame boundaries. Zero disables retention. This budget
  excludes textures, visibility outputs and in-flight frames. Memory
  warnings that call `trim_render_caches()` also release this cache.
* A stable table and a bounded number of independently moving rigid
  siblings can share one resident placement stream. Loose objects use an
  identity placement. The GPU reconstructs each world transform from the
  current absolute pose. A second view cannot overwrite an in-flight pose
  packet. CPU scene snapshots and validation still support picking and
  changes to mesh, material, selection and ordering.
* With `depth-prepass: true;`, eligible indirect color draws can use the
  same Hi-Z reduction as the game renderer. An opaque curved or imported
  mesh can now occlude other instances. Reduction includes every MSAA
  sample. The nearest bound must be strictly behind the farthest covered
  depth across its guarded screen rectangle. The prepass and reduction
  have a cost, so compare them with the default box path before opting in.
  Missing depth sampling support, unsupported projections or view filters
  retain the existing rendering path.

`SceneDrawStats` distinguishes `multi_draw_calls` from
`multi_draw_commands`. Inspect `material_palette_uploads`,
`material_palette_binds`, `texture_palette_uploads`, `texture_palette_binds`,
`resident_pose_reuses`, `gpu_parent_bytes`,
`gpu_local_transform_bytes` and `instance_hiz_views` to check which work ran.
`resident_table_slots`, `resident_table_cpu_bytes` and
`resident_table_gpu_bytes` are current gauges. They cover cached row arrays,
keys, and retained pose and instance buffers. They exclude mesh payloads,
temporary visibility outputs and driver overhead. Shared arrays count once.
`resident_selected_views`, `resident_shared_views`, `resident_inactive_rows`,
`resident_table_seeds` and `resident_table_evictions` are cumulative.
Call `Renderer::trim_scene_instances()` between frames to release instance
caches independently of meshes and textures. The broader
`trim_render_caches()` also trims instance caches.

`resident_table_views` counts draws using the layout check. Compare
`resident_table_runs` against `resident_table_rows` to see how many CPU
descriptors represented the submitted rows. These counters do not prove
that other consumers skipped materialization. The traffic benchmark also
checks the current model's geometry after every submit.

The implementation targets rigid indirect batches of at least 3,072
instances with compatible opaque triangle materials. The layout is bounded
to 512 part commands and 32 MiB of compacted instance rows. It examines
up to 64 box candidates. Custom vertex programs, joined material ranges,
deformation, transmission, transparent passes, shadows, explicit depth
prepasses, section planes, custom projections and GPU LOD bins may require
other paths. A single changing homogeneous mesh can use the sparse stream
path instead.

`Renderer::scene_draw_stats()` reports `gpu_material_candidates`,
`gpu_material_commands`, `gpu_occlusion_views` and `gpu_occluders`.
Candidates count visibility tests before rejection, one per instance/part
pair in split mode or one per instance in the shared path.
For a separate diagnostic run, `Renderer::copy_material_commands()`
copies the last material batch's native indirect records into a readback
buffer. Avoid mapping it in a normal frame loop. See the
[4K traffic benchmark](../benchmarks/README.md#4k-traffic-and-material-visibility).

## Hardware world batches

The renderer automatically selects [native GPU visibility](gpu-world.md#automatic-native-instance-rendering) for large opaque scenes with multiple meshes and material runs with frustum culling enabled. A camera counts toward the 65,535-node scene limit. A single imported instance table still accepts up to 4,096 placements. For explicit crowd batches, see the [per-device atlas limits](gpu-world.md#physical-texture-budgets) and [animation reuse](gpu-world.md#animation-reuse) contracts.

[GpuWorld](gpu-world.md) accepts raw skinned glTF clips or uniformly sampled palettes. It runs animation, visibility, virtual page feedback and dynamic radiance passes on the adapter before drawing into the viewport. The same native registration serves both generated and interpreted applications.

## Host objects and streaming

[Ironwood](../examples/ironwood/README.md) runs a fixed-step battle with the [Rust ECS](ecs.md).
The host sends positions, poses and health to the generated component. The
same camera projection drives both selection and the health overlays.

```rust
use std::rc::Rc;
use xrack_runtime::scene3d::{GameWorld3D, Prefab3D};

let mut world = GameWorld3D::default();
let prefab = Rc::new(Prefab3D::new(100_u32));
let unit = world.spawn(prefab.clone());
let sibling = world.spawn(prefab.clone());
if let Some(node) = world.get_mut(unit) {
    *node.edit() -= 10;
}
world.refresh(&prefab, &Rc::new(Prefab3D::new(120)));
assert_eq!(world.get(unit).map(|o| *o.component()), Some(90));
assert_eq!(world.get(sibling).map(|o| *o.component()), Some(120));
```

Each `GameObject3D<T>` has one typed component payload, a local transform and
a `SceneScope`. A payload may hold multiple application components. The first
`edit()` clones the whole payload. `reset_component()` resumes inheritance.
`set_local(None)` removes a transform override. `refresh` updates matching
defaults and preserves the existing child topology. To move a subtree while
preserving its world placement, call `reparent(id, parent, true)`. It returns
false for a missing object, a cycle or a noninvertible new parent.

Attach connections and leases to the object's scope. Transfer ownership of
physics handles with `own_body` and `own_joint`. Despawning a subtree retires
children first. Object IDs are local to the running process. A scene token
expires when its owner is dropped, so a worker can discard late results.

For host-selected meshes, create an `xrack_scene_import::MeshRequest` from a
path, import options and a revision. `MeshLibrary::request` uses a bounded
worker pool. Call `poll` on the UI thread and hold the returned `Rc<MeshFile>`
from `get` while using it. Watch the paths in `MeshFile::inputs` and advance
the revision on edits. The caller supplies the byte reservation. This budget
covers CPU data and is separate from GPU residency.

`xrack_assets::TerrainStream` accepts ordered integer cell coordinates and a
level of detail. Each update expires departing cells, reuses cached values,
then loads up to the supplied number of cold cells synchronously. Use
`TerrainCell::relative_to` to subtract the origin before conversion to floating
point. Ironwood uses the stream for scenery around the camera. Its ground mesh
stays resident.

## Find examples by feature

[3D charts](controls.md#3d-charts) can be used if the data is a column, scatter or height grid. `charts3d.xr` Based on the same `SceneView3D`, provide coordinates, data series and click pick-up. Run `bazel run //examples/charts:charts3d` experience three components.

The `play_*` target in the following table can be started `bazel run //examples/puzzle3d:<target>`. You can also open the corresponding `.xr` learning statement and binding directly in VS Code.

| Functions | Example Source | Bazel Target |
| --- | --- | --- |
| Basic figure and pick-up | [primitive_meshes.xr](../examples/puzzle3d/primitive_meshes.xr) | `play_primitive_meshes` |
| Coordinate axis and three-sided grid moving with scene node | [axis_grid.xr](../examples/puzzle3d/axis_grid.xr) | `play_axis_grid` |
| Local model load and click pick-up | [declarative_mesh.xr](../examples/puzzle3d/declarative_mesh.xr) | `play_declarative_mesh` |
| Preload by grid source list frame to prepare the GPU buffer before creating the view | [resource_preload.xr](../examples/puzzle3d/resource_preload.xr) | VS Code preview `DirectMeshPreloadDemo` |
| Load a complete 3D subscenary on demand and view single mounted cases | [loader3d.xr](../examples/puzzle3d/loader3d.xr) | `play_loader3d` |
| Two separate 3D physical sub-scenes, moving and unloading one of them | [loader_physics.xr](../examples/puzzle3d/loader_physics.xr) | VS Code Preview |
| Local rotation axis, motion takeover and release in the loading scene | [loader_physics.xr](../examples/puzzle3d/loader_physics.xr) | VS Code preview `KinematicPivotDemo` |
| Declared roles, mobile platforms, ground status and `shape-hit` | [character_controller.xr](../examples/puzzle3d/character_controller.xr) | VS Code preview, dot **Step** to see hit count |
| Gravity, blockage and axle lock binding of the dynamic remix. | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code preview `RigidBodyDynamicsDemo` |
| Quality patterns, world density and apparent inertia of complex collisions | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code preview `RigidBodyMassModesDemo` |
| Sharing of physical materials, impact filtering and pause simulations | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code preview `PhysicsBodySettingsDemo` |
| Access, departure and physical contact back. | [physics_transitions.xr](../examples/puzzle3d/physics_transitions.xr) | VS Code Preview |
| Targeted induction reports back to contact points in the rigid grouping | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code preview `PhysicsReportsDemo` |
| Independently interactive 3D commission from the GPU instance | [instance_repeater.xr](../examples/puzzle3d/instance_repeater.xr) | `play_instance_repeater` |
| Example, reorder and select 3D commission by stable node reference | [repeater3d.xr](../examples/puzzle3d/repeater3d.xr) | `play_repeater3d` |
| Switch the whole sub-tree by camera distance | [subtree_lod.xr](../examples/puzzle3d/subtree_lod.xr) | `play_subtree_lod` |
| Specify the reference camera and light width for the subtree LOD | [subtree_lod_camera.xr](../examples/puzzle3d/subtree_lod_camera.xr) | `play_subtree_lod_camera` |
| Declaration and import lights for subtree LOD | [subtree_lod_lights.xr](../examples/puzzle3d/subtree_lod_lights.xr) | `play_subtree_lod_lights` |
| Subtree LOD particles, follow the launch and force fields | [subtree_lod_particles.xr](../examples/puzzle3d/subtree_lod_particles.xr) | `play_subtree_lod_particles` |
| Fog following node and viewports for LOD | [subtree_lod_fog.xr](../examples/puzzle3d/subtree_lod_fog.xr) | `play_subtree_lod_fog` |
| Reflecting probes for LOD following nodes and visions | [subtree_lod_probes.xr](../examples/puzzle3d/subtree_lod_probes.xr) | `play_subtree_lod_probes` |
| Separately set the screenscreen and sky box of the reflector probe | [probe_background.xr](../examples/puzzle3d/probe_background.xr) | `play_probe_background` |
| Original size KTX2 Sky Box and Independence IBL | [skybox.xr](../examples/puzzle3d/skybox.xr) | `play_skybox` |
| KTX2 and six stand-alone image-driven reflectors | [reflection_cubemap.xr](../examples/puzzle3d/reflection_cubemap.xr) | `play_reflection_cubemap` |
| 2D / 3D Collapse | [window_layers.xr](../examples/puzzle3d/window_layers.xr) | `play_window_layers` |
| Viewport Output as Texture | [viewport_texture.xr](../examples/puzzle3d/viewport_texture.xr) | `play_viewport_texture` |
| World plane and any axle drag, schedule restrictions, grid adsorption and cancellation | [plane_drag.xr](../examples/puzzle3d/plane_drag.xr) | `play_plane_drag` |
| Rotation around the world axis, multi-circumulation, aerobic adsorption and cancellation | [rotation_drag.xr](../examples/puzzle3d/rotation_drag.xr) | `play_rotation_drag` |
| Equal Zoom, Zoom along the model local axis, Multiply adsorption and Limit | [scale_drag.xr](../examples/puzzle3d/scale_drag.xr) | `play_scale_drag` |
| Supporting fixed pixel sizes through axle, plane and circle handles smoothing, rotation and scaling | [gizmo3d.xr](../examples/puzzle3d/gizmo3d.xr) | `play_gizmo3d` |
| 3D pointer, penetrating and visible box selection, multi-object highlight and rearrange stabilization options | [scene_selection.xr](../examples/puzzle3d/scene_selection.xr) | `play_scene_selection` |
| Stable reference to pick up masked models of the same name and track the model reordering | [Stable NodePicking Demo.](../examples/puzzle3d/scene_selection.xr) | VS Code Preview |
| Click multiple surfaces, measure segment distance, cumulative distance and three point spatial angles | [measure_scene.xr](../examples/puzzle3d/measure_scene.xr) | `play_measure_scene` |
| Tie surface tags to moving GPU instance, and read the example index and change by stable reference | [surface_anchor.xr](../examples/puzzle3d/surface_anchor.xr) | `play_surface_anchor` |
| Group transformation, cancellation, undo and redo following the box | [group_gizmo3d.xr](../examples/puzzle3d/group_gizmo3d.xr) | `play_group_gizmo3d` |
| Target with a name, automatic and custom lens, or check the lens for the preview scene tree **View through camera** | [named_camera_fit.xr](../examples/puzzle3d/named_camera_fit.xr) | `play_named_camera_fit` |
| Smoothly switch direction with perspective cubes, zoom in the image and cursor fixed points under a positive and peri-view lens | [view_cube.xr](../examples/puzzle3d/view_cube.xr) | `play_view_cube` |
| Raycast suspension, ordered timing gates and a live 2D contact panel | [Rover Relay](../examples/relay-outpost/rover-relay.xr) | `play_rover_relay` |
| Third person called camera shielding, camera relative movement and physical sensing endpoints. | [Relay Outpost](../examples/relay-outpost/outpost.xr) | `bazel run //examples/relay-outpost:play` |
| Query for world encirclement boxes of specified sub-trees and automap them | [subtree_bounds.xr](../examples/puzzle3d/subtree_bounds.xr) | `play_subtree_bounds` |
| Read and save node world position and convert local coordinates | [node_world_pose.xr](../examples/puzzle3d/node_world_pose.xr) | VS Code Preview |
| Two loading instances separate disperse, aggregate and transfer model triangles | [spatial_model_blend.xr](../examples/puzzle3d/spatial_model_blend.xr) | `play_model_blend -- --spatial` |
| Cut 3D wrap box by cone, mouth and profile, then draw 2D frames | [project_bounds.xr](../examples/puzzle3d/project_bounds.xr) | `play_project_bounds` |
| Shared small and regular maps of the main scene, layered images and associated pick-ups | [minimap.xr](../examples/puzzle3d/minimap.xr) | `play_minimap` |
| 3D anchor label with changes in main camera, model mask and cut | [scene_point_visibility.xr](../examples/puzzle3d/scene_point_visibility.xr) | `play_scene_point_visibility` |
| Every material independent HDR environmental probe | [material_probe.xr](../examples/puzzle3d/material_probe.xr) | `play_material_probe` |
| Draw the same SVG path as 2D graphics and a pickable 3D grid | [path_geometry.xr](../examples/puzzle3d/path_geometry.xr) | `play_path_geometry` |
| Customised WGSL material | [material_shader.xr](../examples/puzzle3d/material_shader.xr) | `play_material_shader` |
| Declaration 3D Level and Interactive Item2D | [spatial_items.xr](../examples/puzzle3d/spatial_items.xr) | `play_spatial_items` |
| Item2D, central anchor, secondary camera. | [item2d_billboards.xr](../examples/puzzle3d/item2d_billboards.xr) | VS Code Preview |
| Interactive Item2D following the world to hang, keep the logical pixels in size and avoid on the edge of the picture | [item2d_screen_pixels.xr](../examples/puzzle3d/item2d_screen_pixels.xr) | `play_item2d_screen_pixels` |
| Send a control point to the mounted Item2D with a world ray | [spatial_controller.xr](../examples/puzzle3d/spatial_controller.xr) | VS Code Preview |
| The world coordinates cut and capture depth, panel pick-up | [scene_section.xr](../examples/puzzle3d/scene_section.xr) | `play_scene_section` |
| Close the contours and keep holes and examples for pick-up | [section_caps.xr](../examples/puzzle3d/section_caps.xr) | `play_section_caps` |
| Multi-platform cut-off, interlocking locks and dynamic editorial cut-ups | [section_volume.xr](../examples/puzzle3d/section_volume.xr) | `play_section_volume` |
| Colour all sides independently and check for numbers | [section_styles.xr](../examples/puzzle3d/section_styles.xr) | `play_section_styles` |
| Load, move and rotate declarative profile | [declared_section.xr](../examples/puzzle3d/declared_section.xr) | `play_declared_section` |
| Independent tailoring model, mount branch and Item2D in two loading instances | [scoped_sections.xr](../examples/puzzle3d/scoped_sections.xr) | `play_scoped_sections` |
| Check local cuts, seals and shadow depth | [section_shadows.xr](../examples/puzzle3d/section_shadows.xr) | `play_section_shadows` |
| Independently cut elfs, drag tails and model particles. | [particle_sections.xr](../examples/puzzle3d/particle_sections.xr) | `play_particle_sections` |
| Controls the play, position, reverse and fade-out of glTF animations | [animation_player.xr](../examples/puzzle3d/animation_player.xr) | `play_animation_player` |
| Move and turn along a straight line or sample path to support closed loops and debug guides | [path_followers.xr](../examples/puzzle3d/path_followers.xr) | `play_path_followers` |
| Walking on multiple layers of road map, re-routing the gates and waiting for passage | [Switchyard](../examples/switchyard/switchyard.xr) | `bazel run //examples/switchyard:play` |
| Follow road points with physical roles, blocked by physical boxes and rerouted according to the physical location of the door | [Depot Patrol](../examples/depot-patrol/patrol.xr) | `bazel run //examples/depot-patrol:play` |
| Sweeping bands and barrel grids along the 3D path and fetching surfaces | [path_sweep.xr](../examples/puzzle3d/path_sweep.xr) | `play_path_sweep` |
| Show a plane reflection with a reflection camera and mirror. | [planar_reflections.xr](../examples/puzzle3d/planar_reflections.xr) | `play_planar_reflections` |
| A map of the transparency area will be dropped on the plane and on the slope and will verify the catch. | [decals.xr](../examples/puzzle3d/decals.xr) | `play_decals` |
| Edit 3D axis, rotation and scaling under mirror and non-balanced scaling parent nodes | [transform_handles.xr](../examples/puzzle3d/transform_handles.xr) | VS Code Preview |
| I'm going to do an autopsy and seal for the reflector. | [section_reflections.xr](../examples/puzzle3d/section_reflections.xr) | `play_section_reflections` |
| Operate Item2D and interactive graphs in the image of a named sub-cam | [capture_input.xr](../examples/puzzle3d/capture_input.xr) | VS Code Preview |
| Click Item2D after filtering foreground models and interactive paste | [filtered_viewport_input.xr](../examples/puzzle3d/filtered_viewport_input.xr) | VS Code Preview |
| Distribution of inputs by depth between loading panels and case-based interactive tabs to support penetrating decorator panels | [viewport_ui_depth.xr](../examples/puzzle3d/viewport_ui_depth.xr) | VS Code Preview |
| Select models, embedded panels and interactive tabs from close to distant and use the selected 2D hit for contact points | [UNifiedSceneHitDemo](../examples/puzzle3d/viewport_ui_depth.xr) | VS Code Preview |
| Orderd drawing phase in the same catch | [capture_subpasses.xr](../examples/puzzle3d/capture_subpasses.xr) | `play_capture_subpasses` |
| Merge multiple sample colours, depths, method lines and materials attachments | [capture_sampled_depth.xr](../examples/puzzle3d/capture_sampled_depth.xr) | VS Code Preview |
| Recursively select the scene branch and repeat geometrical drawing of templates | [capture_model_outline.xr](../examples/puzzle3d/capture_model_outline.xr) | `play_capture_model_outline` |
| Stable quote main viewer model and share capture depth | [capture_model_outline.xr](../examples/puzzle3d/capture_model_outline.xr) | `play_capture_model_outline -- --route` |
| Take over the model and synthesize the attachments in the primary extension | [play_capture_model_outline.rs](../examples/puzzle3d/play_capture_model_outline.rs) | `play_capture_model_outline -- --native-route` |
| Reuse the grid, examples and shape changes of the main channel for original redrawing | [play_capture_model_outline.rs](../examples/puzzle3d/play_capture_model_outline.rs) | `play_capture_model_outline -- --native-redraw` |
| Specify replacement material for primary grid redrawing | [play_capture_model_outline.rs](../examples/puzzle3d/play_capture_model_outline.rs) | `play_capture_model_outline -- --native-material` |
| Native extension redraws and merges colours and geometric attachments with a secondary camera | [native_capture_replay.xr](../examples/puzzle3d/native_capture_replay.xr) | `play_capture_model_outline -- --native-capture` |
| Mixing and Channel Writing for Named Data Attachments | [capture_attachment_blends.xr](../examples/puzzle3d/capture_attachment_blends.xr) | `play_capture_attachment_blends` |
| Named render capture | [scene_capture.xr](../examples/puzzle3d/scene_capture.xr) | `play_scene_capture` |
| Indirect light and second permutation of screen space | [screen_indirect.xr](../examples/puzzle3d/screen_indirect.xr) | `play_screen_indirect` |
| Environmental shielding, sampling slots and depth guidance softening | [occlusion.xr](../examples/puzzle3d/occlusion.xr) | `play_occlusion` |
| Constants, linearity and square decay of contrast light and spotlight | [light_falloff.xr](../examples/puzzle3d/light_falloff.xr) | VS Code Preview |
| Light Paste | [lightmaps.xr](../examples/puzzle3d/lightmaps.xr) | `play_lightmaps` |
| Congenital joints | [physics_joints.xr](../examples/puzzle3d/physics_joints.xr) | `play_physics_joints` |
| Stereo effect with scene node | [sound_effect.xr](../examples/sound_effect/sound_effect.xr) | `bazel run --config=media //examples/sound_effect -- --spatial` |
| Particle tails. | [particle_trails.xr](../examples/puzzle3d/particle_trails.xr) | `play_particle_trails` |
| Independent particle clock, local influenceor and Loader3D load | [particle_systems.xr](../examples/puzzle3d/particle_systems.xr) | VS Code Preview |

Opens [Model3D and shared environment examples](../examples/puzzle3d/model3d_features.xr) in VS Code to observe the shared HDR environment of two sets of visuals, as well as the self-defined geometry, GPU examples, animated clips and shape variation weights of the direct statement. The view can still cover the background and exposure independently.

Opens [Model3D Animation and Monpe example](../examples/puzzle3d/model3d_deformation.xr) in VS Code to boost the glTF animation layer, to overwrite imported joints and to load custom grid skeletons by transject `Loader3D`.

[Example of declaration animated dots](../examples/puzzle3d/model3d_attachments.xr) Hangs a clickable panel, a tag and a backup camera to the glTF joint. Click **Advance clip** on the VS Code preview to move the hanger, and then click on the panel behind the move. **Use model origin** Cut the same node back to the model coordinate system.

[Example of a statement towards tracking](../examples/puzzle3d/spatial_look_at.xr) Tracks the same glTF animation hanger with cameras, spotlights and tape nodes. **Tracking camera** Cuts to the tracking lens, **Hide beacon** hides the target and restores the declarative posture of the nodes.

The same document `SpatialPointAimDemo` displays coordinates tracking. When this component is selected, click **Hide beacon** to switch from the named target to the bound coordinates and change the coordinates with **Move point**.

[Example of a statement lens](../examples/puzzle3d/spatial_camera_lenses.xr) Switch horizontal vision angles in the same scene, fixed wide-high positive lens, axle view cone and OpenGL projection matrix. **Tilt clip** Tilt-perceived-perceived cropping plane, **Reverse Z** toggle depth direction.

The same document `CameraCullingDemo` can be switched to the main lens, to the viewport and to the by-catch by name. **Use inherited** Cuts to the lens of the inheritance visual setup, previewed **3D Stats** and can be used to observe the number of instances submitted.

`CameraViewportMappingDemo` Collapse the drawings on the world markers with the current lens ' s normalized coordinates. **Resize viewport** Adjusts the width of the viewport. Toggle the camera or reverse depth, the projection of the current lens continues to be used at the edge of the picture.

[Declarative Lights Example](../examples/puzzle3d/spatial_lights.xr) Configures directional light and independent shadows in the `Loader3D` loaded scene. **Soften shadow** Modifys the receiving end sampling, **Toggle scope** limits the light to the ground group, **Load right rig** loads another example of a light using the same node name.

[Example of loading reflector probe](../examples/puzzle3d/spatial_reflections.xr) Use the same name probe in the nested-filled scene, with each mirror sample reflection. **Unload left** Unmounts the left scene, **Refresh right** refreshs the right side sticker separately, **Move right** and moves the right side model and probe.

[Example of declaration fog](../examples/puzzle3d/spatial_fog.xr) In two loading cases, the warm box fog and the cold elliptical fog are placed. The left main viewer and the right side have a name for reading the same scene and the right side capture uses layer 2. The bottom button will unload the heat, move and rotate the cold fog, and switch the main view layer separately.

[Example of declared asset control](../examples/puzzle3d/model3d_asset_controls.xr) Toggle glTF coating and argon variants in the same `Loader3D` subsituation, select the importing camera and dim the importing light.

[Declaration LOD Example](../examples/puzzle3d/spatial_lod.xr) Toggle the entire grid with local aerosols in the same `Loader3D` subsituation and replace the grid of the independent model with `lod-of`. The main moving camera is on the left and the name of the fixed camera is on the right. Both sides can be shown at different levels at the same time, or can be selected using the same reference camera.

[Example of a statement](../examples/puzzle3d/spatial_instancing.xr) Shares hidden prototypes in the same loading scene and controls the Shader colour of both models with case data. Below is a list of examples of GPUs bound to the same coordinates. You can move the root of the coordinates, change the instance channel, or hide the example on the left with a distance range.

[Examples of random examples of declarations](../examples/puzzle3d/spatial_random_instances.xr) binds `Model3D` directly to the creation parameters in `Loader3D`. **Instances** Toggle the number of instances, **Toggle slice** shows only two cases in the middle, **Swap instance source** toggle to the list of examples provided by the business.

[Example of instance window](../examples/puzzle3d/spatial_instance_windows.xr) Shares a list of torrents that draw the same window using `Repeater3D` and `Model3D` respectively. Point **Pulse second** modifys the internal status of the second commission and changes the scope by using **Count** or **Start** to see how the overlapping parts of the window can be preserved.

[Example of declarative photograph](../examples/puzzle3d/spatial_lightmaps.xr) Shares an atlas with two `Model3D`. **Swap atlas tiles** Exchange blocks, **Use live light** cut back real-time photos, **Load rig** mount the same group of models through `Loader3D`. Use `xrackc --emit lightmaps --bake-viewport direct` to bake a new atlas from the initial scene of the example.

[Example of a declarative collision shape](../examples/puzzle3d/spatial_colliders.xr) Use `view.prepared-model()` to query independent collision geometry. The collision body on the right path moves with the loading scene and there is a non-stop sensor area on the left. Check **Colliders** to show the line frame used for the actual query, then hide, rotate or move the whole scene, and observe the search results below.

[Example of declarative rendering control](../examples/puzzle3d/spatial_render_controls.xr) The left side can switch the drawing order of the red transparency tablet to the weighted transparency. Each time the right **Step motion** rotates a small angle, **Bar vectors** and **Scale** adjusts the crossbar's historical projection. Both sets of models are mounted by `Loader3D`.

[Dynamic Hangup Example](../examples/puzzle3d/dynamic_scene_attachment.xr) Hangs the output `Loader3D` to `boom/tip`. **Move boom** Rotating Father, **Detach** removes the attachment, **Spare copy** and then hangs the same loading scene to the frame. **Mark payload** Updates the status of the load component. You can view the attachments in the preview view tree.

The **ComposedPlacementDemo** demonstration **Mount**, **Repeat** and **Repeat rows** in the same example of the combination scene that contains the attachment. **Reverse parts** Regrouping widgets, **Swap rows** Reordering repeat examples to check parent-child relationships in each instance in the field view tree. Run `bazel run //examples/puzzle3d:play_dynamic_scene_attachment -- --composed` to open a primary window.

Select a brick in **Loader3D** or **Attach** mode and click **Reverse parts**. Renumbering changes the line number and the selection status of square bricks follows the original node reference. Following the selection brick in VS Code **3D Edit**, hold down Shift click **Reverse parts** and the scene tree selection and encirclement frame will follow the original brick.

[Example of Node Properties](../examples/puzzle3d/node_scene_attachment.xr) To bind the same load result to two nodes with `scene-model`. **Advance clip** Moves the glTF animation wall, **Drop carrier** Pushes the right side of the body, **Unload beacons** unmounts the two attachments. The preview scenario tree displays beacons under each parent node.

[Attached branch LOD and capture](../examples/puzzle3d/attachment_lod_capture.xr) Toggle the close view and viewport of the attached on the left side by the main camera distance, and the fixed camera on the right side is captured from the same scene `detail`. Switch **Recursive** or **Exclude detail** to view the capture range, while the scene tree marks the current branch by the camera of each view.

[Full visual properties and material reference](controls.md#sceneview3d) · [Use of visual search methods](controls.md#query-sceneview3d-directly) · [All 3D Example](../examples/puzzle3d/)

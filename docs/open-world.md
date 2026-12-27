# Streaming and simulation in XRack

Use the [headless workload](../crates/xrack-game/world_bench.rs) for a complete path from two observers through cell loads, gameplay steps, per-peer delta packets and a checkpoint round trip. The public Rust entry point is `xrack::game` with the game feature. All modules also work through `xrack_game`.

For GPU-driven virtual textures, light volumes and crowds use [hardware world batches](gpu-world.md). For networked simulation, revisioned shared scenes and conflict recovery see [live sessions](live-sessions.md).

When reusing a dedicated renderer across worlds, call
`runtime.shutdown_with_renderer(&mut renderer)` between frames. The stage
first drains and releases its ECS and streaming state. A successful shutdown
then releases the renderer's instance cache. A failed drain leaves it intact.
For a renderer shared by multiple active worlds, use `shutdown()` and let
the host choose when to trim. Frame CSV exports append cumulative resident
table counters and current CPU/GPU row byte gauges. Uncaptured graphics
fields remain empty.

## Plan an edit and build distant instances

`edit-cell --plan` reads the indexed scene directory, expands dependencies in both directions and reports selected cells, required neighbors, page count, object count and encoded page bytes. The same selection logic enforces `--max-page-bytes` before loading page objects. The limit excludes shared metadata, decoded model memory and GPU allocations.

```sh
studio="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-studio"
"$studio" edit-cell "$scene" --x 1 --z 0 --radius 1 --plan
"$studio" edit-cell "$scene" --x 1 --z 0 --radius 1 --max-page-bytes 8388608
```

For a compiled world snapshot, `bake-hlod` computes separate medium and far proxy sets for each cell. Explicitly list only decor that may be grouped. The baker leaves other assets and collision-bearing placements separate, strips gameplay collisions from presentation proxies, and keeps material asset and layer identities apart. Each tier chooses the finest power-of-two grid that fits its budget. If even the coarsest grouping is too large, publication fails without replacing the existing catalog. A successful bake publishes a new HLOD catalog for that snapshot revision.

```sh
bazel build --config=fast-ui //:studio //benchmarks:city_window
work="$(mktemp -d)"
city="$(bazel info bazel-bin)/benchmarks/city_window"
"$city" --grid --world "$work/grid" --cook
"$studio" bake-hlod --world "$work/grid" --assets 2,3 --medium-rows 192 --far-rows 48
"$city" --grid --world "$work/grid" --predict --4k
```

Run the baker again to check `reused_levels`. The cached recipe includes the cell payload, eligible assets, row limit and scale cap. Changing a single cell invalidates that cell's levels. The two-observer benchmark verifies the return trip and waits for acknowledgement of its final draw before closing.

## Unified native game runtime

Enable the `game` Cargo feature or depend on `//crates/xrack:xrack_with_game`. [GameRuntime](../crates/xrack/src/engine/mod.rs) owns the fixed-step app, an optional streaming stage and the owner-thread [RenderWorld](../crates/xrack/src/engine/render/mod.rs). It is available on native targets. A simulation server can still use `GameApp` alone.

```rust
use std::time::Duration;
use xrack::{
    engine::{GameRuntime, Model, RenderStyle},
    game::{GameApp, transform::LocalTransform},
    layout::Interaction,
    scene3d::{Mesh3D, Transform3D},
};

let mut runtime = GameRuntime::new(GameApp::new(Duration::from_millis(20))?);
runtime.render.add_mesh(7, Mesh3D::Box)?;
let entity = runtime.app.world.spawn((
    LocalTransform::at(0., 0., 0.),
    Model { prefab: 7, transform: Transform3D::IDENTITY },
    RenderStyle::default(),
));
runtime.set_profiling(true);
// In a host with a renderer and a component containing one SceneView3D.
let (image, sample) = runtime.render_frame(elapsed, &mut renderer, &component, None,
    |renderer, root| renderer.snapshot(root, 1280, 720, 1., &Interaction::default()))?;
```

Pass `Some("main_view")` to select a viewport when several are present. The callback receives a snapshot with the resident assets attached. It can draw to a render target or, as above, capture an image. Use the original component on every frame. The runtime updates the texture budget and GPU statistics, and retires empty batches. The component keeps its authored objects and extensions. For a host that already runs `advance`, use `runtime.render.scene(&root, target)?` to prepare the snapshot without advancing twice. Low-level hosts can still use `frame` and manage the extension list themselves. See the [AOT and interpreter integration test](../tests/game/engine_test.rs).

For larger scenes use `runtime.render.add_asset(key, RenderAsset::mesh(mesh)?.capacity(4096))?`. [RenderAsset](../crates/xrack/src/engine/native/mod.rs) also accepts geometry LODs, occluders, a streaming texture source, lighting volumes and a particle system. `RenderAsset::animated` imports a skinned node and clip with an explicit animation radius. Supply textures separately. The [unified scene guide](../mlir/docs/UnifiedScene.md) describes selection, resource requirements and optional compilation.

### Lifetime and extraction

- `advance` uses the catch-up limit, pause state and interpolation fraction of the existing fixed-step clock. Each fixed step validates the schedule, admits cells before rotating events, then runs input, update, physics, post-update and extraction. The rendering projection is published once, including on zero-step interpolation frames. `step()` explicitly advances one tick even while paused. `shutdown()` retires the streamed roots, clears the physics host, drops registrations and rejects further frames.
- `Model` aliases `Instance3D<u32>`. Its key selects a registered asset. Its transform is a local mesh offset under `GlobalTransform`, or a world pose when used alone. The projection rejects shear, reflections and non-uniform scale. `AnimationState` selects a named clip registered with `render.clip` and controls its sampled frame. Without it, the GPU clock drives `RenderStyle.clip`.
- The renderer reconciles membership changes in creation order per asset, then uses ECS revisions for sparse transforms, visibility and playback. Recycled entity slots are distinct generations. An unchanged projection skips row writes. For a moving instance with a zero mesh offset and constant basis, the projection can update translation alone. At the next simulation tick it checks the actual basis again, including skipped ticks and teleports. Use `Extraction.translated` to count these rows and `projected_actor` to inspect the last published pose. Scrubbing from the committed endpoint into the same tick reconstructs the interval. `RenderWorld::invalidate` requests a complete reconciliation. All new batches are validated before replacing the previous projection. On a render admission error the last projection survives, while already completed simulation ticks stay committed.
- Each registered factory receives a zero-based batch index. Generate a unique extension name for each index. The first visible entity lazily creates a batch. Further entities fill successive batches at the declared capacity. Removing or hiding the final reference drops the registration and returns its atlas lease. `unregister` also drops the factory and any source handles it retained. Keep factories fast and load files in the streaming stage.
- One authored tree accepts up to 65,535 nodes including cameras. Zero is reserved for unscoped objects in the packed lighting and section ranks. Imported mesh instance tables keep their separate 4,096-entry limit and their original nested placement addresses. ECS render batches are independent of that tree. The regression uses 100,000 live entities, four 25,000-instance GPU batches and a separate 100,000-record partition catalog. The test geometry is a two-triangle quad. Each batch owns its pose buffers, palette, atlas and light volume. Set conservative radii for the intended workload. Use [light groups](gpu-world.md#shared-voxel-lighting) to exchange occupancy across shards. `GameRuntime::frame` fits new batches to the renderer's storage binding and dispatch limits. If calling `advance` or `step` before the first render, call `runtime.render.configure_device(&renderer)` before projecting the initial population. Existing GPU rows retain their addresses.

### Optional frame-time control

A fixed `runtime.render.set_lod_scale(0.8)?` changes only the projected radius used to select authored geometry. It does not reduce resolution or shrink culling bounds. `runtime.set_lod_budget(Some(LodBudget::new(Duration::from_millis(12), 0.5)?))?` instead targets a 12 ms GPU viewport budget with a minimum scale of 0.5. Three consecutive over-budget samples reduce scale by 20%. Ninety consecutive samples below 65% of target restore 10% at a time. The controller ignores missing, truncated, stale, duplicate and empty GPU samples. It reads the interval from the earliest scene pass to the last scene pass across views. Overlapping work counts once and UI markers do not extend the interval. The LOD controller alone leaves draw inspection disabled so native mesh bundles can replay. After an automatic resolution change it holds geometry detail for eight frames to let the new cost settle. It applies the next scale to live and newly created shards. The default is fixed detail. Call `set_lod_budget(None)` to return to unit scale. A batch without authored LODs keeps the same geometry.

### Shared resource and streaming budgets

Use `GameRuntime::with_stage(app, Regions::new(partition, registry, source, bytes, workers))` to couple cell lifetime to a fixed-step app. Implement [RegionSource](../crates/xrack/src/engine/regions.rs) with a byte estimate, a cancellable Tokio loader, an owner-thread mount and an optional wake hook to rebuild transient components. A `CellContent` can own terrain, a navigation grid, static visual and physics objects, and additional scene leases. Static placements are relative to the 128 m cell. Fixed boxes are axis-aligned and use unit body scale. Use the visual model offset for scaling. The navigation grid uses cell-local XZ coordinates. Supply `can_enter` for custom boundary policies. The default checks the destination only. Swept collision and intermediate route validation remain the movement system's responsibility.

Set `runtime.stage.sources` from the observers before advancing. Set `runtime.stage.budget` to control starts, mounts and simulation activity. Use `runtime.stage.rebase(&mut runtime.app.world, origin)` to move static and dynamic roots together. Each live root pins its dependencies through the final sleep, even if retirement spans multiple ticks. `runtime.stage.report()` retains the last failure details. Failed mounts can retry on subsequent steps.

`MemoryLimits` combines streamed allocations, outstanding jobs and resident render reservations. Its default CPU and GPU ceilings are 512 MiB and 1 GiB. GPU storage includes the requested atlas capacity, which also has a shared per-device texture and upload cap. Idle stream data can be evicted. Budget changes that cannot accommodate pinned payloads or live batches are rejected. The estimates cover declared asset payloads and major batch buffers. They exclude ECS storage, arbitrary captured factory data and allocator padding.

After extraction, `GameRuntime::frame` limits the transient attachment cache to the unused GPU reservation and the device ceiling. Desktop discrete GPUs can retain up to 128 MiB, integrated GPUs up to 64 MiB, and mobile, web and other devices up to 24 MiB. Applications can reduce this with their own budget. The pool allocates on demand. An RGBA8 3840 × 2160 image needs 31.64 MiB. A zero allowance disables reuse. Idle textures are evicted immediately. Submitted textures remain charged until the queue signals completion. Required attachments that cannot be cached are tracked separately and may temporarily exceed the budget. This limit controls reusable memory, not every allocation on the device.

`Renderer::transient_usage()` reports described texel bytes in the shared attachment pool. Cached bytes include idle and busy reusable textures. In-flight bytes include busy reusable textures and uncached submissions, so do not add those counters. The peak is the maximum of cached plus uncached bytes. Frame CSV exports these measurements and, where available, the resource sample frame and the backend allocator's device-wide allocated and reserved bytes. Missing counters have empty CSV fields. The world columns report explicit batch reservations, peak bytes, budget refusals, shared GI scratch bytes and savings. The last three columns sum history copies and compacted versus unbinned meshlet vertex slots across live shards. Backend totals can include unrelated renderers on the same device.

### Diagnostics and verification

The [frame sample](../crates/xrack/src/engine/diagnostics.rs) records fixed steps, dropped time, simulation and extraction durations, per-system timing for the last profiled step, scene changes, cell activity and memory reservations. Simulation includes the streaming interval. `Traffic` reports process-wide channel bytes before TLS overhead and framed packet counts since the last sample. Concurrent rooms and editor connections contribute to those totals. Renderer timestamps may arrive late. Preserve the GPU frame number when plotting them. `actor_upload_bytes` sums cumulative counters on the currently live batches. It can decrease when a batch retires. Blank GPU fields mean no complete sample was available.

When profiling is enabled, `runtime.history` retains up to 120 owner-thread samples by default. Set a smaller limit with `set_capacity` or use zero to disable retention. `slowest_cpu()` selects the largest simulation plus extraction interval. `history.export(frames, systems, gpu)` accepts three Rust writers. It exports frame measurements, the last ECS stage samples per tick and GPU pass durations with duplicate GPU frames removed.

For a single stream, call `FrameSample::csv_header` once and `sample.write_csv` for each frame. The existing editor uses the runtime in play mode. Its ECS panel combines fixed-step measurements with the most recent sampled 3D viewport. The simulation tick and viewport frame identify independent samples.

```sh
bazel test --config=fast-ui //crates/xrack:streaming_test //tests:engine_test
out="$(mktemp -d)"
bazel test --config=fast-ui //benchmarks:scene3d_benchmark --nocache_test_results \
  --test_arg=--ignored --test_arg=benchmark_projection --test_env=XRACK_ENGINE_PROFILE="$out"
```

The optional benchmark records CPU extraction, host snapshot time including readback, GPU pass timings and the final image for each run. Full reconciliation and change-driven extraction use identical transforms, one mutable row per frame and the same GPU renderer. The baseline explicitly invalidates the projection every frame. GPU timings describe offscreen work. Window presentation requires its own measurement.


### Platform validation

The desktop core suite includes fixed-step streaming, multiplayer loopback and world lifecycle checks. Manual CI dispatch exposes `game-mobile` to cross-compile the game facade for iOS and Android arm64. The `spatial-gpu` option requires real GPU adapters and includes the 4K crowd workload. The CSV is published separately for each host target. Capture display timing on physical hardware before treating either build success or offscreen completion as evidence of presentation cadence.

```sh
bazel build --config=ios-device-check //crates/xrack:xrack_with_game
bazel build --config=android //crates/xrack:xrack_with_game
bazel test --config=fast-ui --define=xrg_live=true //tests:ci_gpu_compiler
```

## Choose the scope of an identity

| Type | Lifetime | Use |
| --- | --- | --- |
| `Entity` | One live ECS generation | Query the current world |
| `EntityRef` | One authored map | Resolve a local object through `ObjectLayer` |
| `PersistentId` | One versioned world | Store and resolve long-lived references across unloading and reentry |
| `NetId` | One replication stream | Identify a projected row on the wire |

Use a permanent namespace for each authored map. `PersistentId::authored(namespace, object)` combines two 32-bit keys. Reserve a separate namespace for runtime spawns. Never reuse a deleted ID. The owner cell can change without changing either part of an ID. `resolve` returns `Active`, `Asleep`, `Deleted` or `Unknown`. Save the persistent key in durable relationships and resolve the live handle again on wake.

## Run one step

1. Construct a [WorldPartition](../crates/xrack-game/src/partition/mod.rs) with a content revision string. Insert authored roots and their component records. Call `seal` once. Subsequent insertions and deletions are runtime changes. Register every persistent gameplay component with the same `Registry` used on restore.
2. Before each unpaused fixed step, call `collect` to read back root transforms. Use `collect_ready` instead when a move may cross an unready physics or navigation boundary. Its predicate can check all crossed cells. A rejected handoff restores the previous pose and clears body velocity. Collect before saving or changing the origin.
3. Pass all simulation sources to `plan`. Radii are Chebyshev distances in cells, ordered from full rate through reduced, background and retention. The smallest tier wins. Retention only applies to cells that already have live actors. `pin` adds the pinned actor's cell as a full-rate source.
4. Map the ordered cells to [TerrainCell](../crates/xrack-assets/src/terrain.rs) keys. The benchmark uses synchronous fixture data for repeatability. For real I/O use `TerrainStream::update_async` with a byte estimate and a launch budget. Poll it even when the launch budget is zero. Keep activation on the owner thread. A cancelled request must never publish its result.
5. Pass the plan, `app.time().tick + 1`, a `SimulationBudget` and a readiness predicate to `advance`. It stages component activation in a batch, preserves live actors if decoding fails and reports wakes, sleeps, waiting and deferred work. Recreate transient host bindings for newly woken entities. Then call `app.step()` once.
6. Run rate-limited systems only when `SimStep.tick == FixedTime.tick`. Use `SimStep.elapsed` for elapsed-time calculations. Deadlines include sleep and deferred work. Apply bounded catch-up for collision-sensitive motion. Unrelated systems and the physics solver retain their normal schedule.
7. Extract a view separately from authoritative simulation. A view change can retire a renderer proxy while the persistent object remains active.

`WorldPosition` uses 128-meter XZ cells with signed integer coordinates and local meters. Subtract the integer origin before casting for rendering. `rebase` updates managed roots and invalidates their interpolation history. Shift external systems such as static collision geometry, roads, cameras and nonpartition entities in the same host transaction. Partition actors must be independent ECS roots. Keep visual children on scene-owned proxies. The current catalog and component records stay in memory. The launch and cache budgets cover the requested resources, independently of that catalog.

### Predict ahead and consume scheduled updates

Use `Regions::prefetch_ahead(source, [1, 0], 2, 16)` to request at most
16 predicted cells up to two cells ahead. The direction is normalized
against the larger axis. Use a zero direction to clear the prediction.
`StreamingSource::lookahead` returns the same ordered frontier for custom
hosts. The existing byte and worker budgets still apply. Speculation
cannot activate a cell or wake an actor.

`FrameReport::steps` contains only roots granted this tick, ordered by
deadline, tier and persistent ID. Use the supplied elapsed tick count
for reduced and background updates. `due_by_tier` reports demand before
the update cap. Selection partitions a capped prefix before sorting it.
Root movement collection consults the transform change cursor and falls
back to a full validation on membership, identity or hierarchy changes.

## Coupled streaming

With the `game` feature or Bazel `//crates/xrack:xrack_with_game`, use [`xrack::streaming::WorldStream<T,H>`](../crates/xrack/src/streaming.rs) on native targets. `T` is the CPU payload loaded on Tokio. `H` is an owning handle installed on the game thread. It can retain a GPU world, a navigation tile or a set of colliders. Use one stream per partition.

```rust
let report = stream.advance(
    (&mut partition, &mut app.world, &registry),
    (tick, &sources),
    stream_budget,
    |cell| index.estimated_bytes(cell),
    move |cell, token| loader.read(cell, token),
    |cell, bytes, token| host.install(cell, bytes, token),
)?;
app.step()?;
```

The byte estimate is the reservation for a payload. Include decoded storage in the estimate. Configure the renderer's separate [GPU atlas limits](gpu-world.md#physical-texture-budgets) before mounting. Call this interface once per fixed tick in place of the separate collect and advance calls. The cell plan drives loading in priority order. The stream checks readiness before accepting a boundary crossing or waking roots. A blocked actor returns to the last published pose. Keep a streaming source on the approach to a destination.

Use `StreamBudget` to bound new jobs, owner-thread mounts and ECS activity separately. `StreamReport` includes blocked IDs, failures, pending cells, releases, byte usage and the simulation report. Failed cells can retry. The cell scope cancels stale callbacks before dropping its handle. A cell remains pinned while any of its roots is still awaiting retirement. Idle CPU data stays reusable until eviction or `trim()`. Canceled jobs remain charged until they finish.

### Route lookahead

Use `WorldStream::set_prefetch(&cells)` or `Regions::set_prefetch(&cells)` with up to 128 predicted cells in priority order. A route planner can replace this list each tick or clear it with an empty slice. Once all requested cells are mounted, extra launch slots and unused cache bytes can load predicted CPU payloads. The normal mount budget and entry checks still apply when a predicted cell becomes active. Lookahead alone never mounts a collider, allocates a render slot or wakes an entity.

A persistent entity with `Blackboard.interval = 0` uses the current partition's `SimStep` grant for AI decisions. A deferred agent can keep steering but cannot repeat a cast without a new decision. Independent actors default to deciding every tick.

## Checkpoints and replication

Use `capture_resource::<T>` for global resources immediately before `checkpoint` or `write`. The [world journal](../crates/xrack-game/src/partition/archive/mod.rs) carries the origin, tick, pins, tombstones, changed actor records, affine bases, body velocities and captured resources. `write` stages the journal and refuses a destination from another world. The 64 MiB limit applies to this journal. Use a unique content revision string for each distinct baseline.

Load the same sealed baseline, restore into a fresh catalog and call `restore_resource::<T>` on a fresh ECS world. Resume the host with the saved tick and the same fixed delta. Reinstall plugins and rebuild host-local physics and controller bindings before publishing. [Recovery tests](../crates/xrack-game/src/partition/tests.rs) cover invalid component schemas, migration, dormant timers and exactly-once rewards. Single-map projects can keep using `SceneSave`.

Create one [InterestSet](../crates/xrack-game/src/partition/interest.rs) per peer and timeline. Its eligibility closure is authoritative. Excluded or retired roots leave the projection immediately. Within range it keeps bounded rows and refreshes older payloads first. Use `StateFrame::write_to` with the last acknowledged baseline or `None` on reconnect. The update budget limits row count. Measure encoded bytes separately. Transport, authentication and acknowledgements remain host responsibilities.

### Asynchronous world checkpoints

Use a single [JournalQueue](../crates/xrack-game/src/partition/archive/queue.rs) per save slot and pass it the application's Tokio handle. At a fixed-step boundary, call `submit` with the partition, world and registry. The owner thread captures mutable state. A blocking worker encodes and writes it atomically. One newer snapshot can wait behind an active write. Additional requests replace the pending snapshot, whose completion reports `Superseded`. Await the latest `PendingSave::finish` before closing the runtime. A different baseline or an older tick cannot replace a newer committed save through the queue. Restoration produces an independent partition for validation before swapping gameplay state.

Await the final pending write before shutting down the runtime. A queued write discarded by Tokio reports an error to the waiter. In this process, a reopened queue checks the committed tick under the same lock as publication. Use one writing process per slot. A journal is independent of the scene save used for an ordinary Studio level.

### Player prediction

[PredictiveClient](../crates/xrack-game/src/network/room/prediction.rs) wraps either `RoomClient` or `FailoverClient`. Provide a deterministic transition function for one tick. An absent command means an idle tick. Set the input lead within the server's announced horizon. Poll the connection regularly, use `state()` for immediate local feedback and `authoritative()` for confirmed actions. A full queue returns `WouldBlock` without applying the command locally.

A routed client can call `route(&regions, |p| p.0)` after polling a position update. The decision uses the confirmed position. A predicted crossing leaves the room lease unchanged. `routed_address()` reports the active endpoint, and `stats().previous_stream_dropped` counts speculative commands dropped at the last handoff.

Rejected input is removed before replaying later local commands. `watch` and `sample_peer` store interpolation history only for selected, relevant remote actors. Migration and connection replacement discard pending input, the old baseline and peer samples before taking a new server-owned identity. Avoid sending rewards, achievements, sound effects and RPCs from the prediction callback. Commit those effects from authoritative state.

## Optional gameplay plugins

| Capability | Host contract |
| --- | --- |
| [Physical motion](../crates/xrack-game/src/physics/motors.rs) | Attach `CharacterMotor` to an independent root with a local transform. Read `Grounding` after physics. For a vehicle, attach `Vehicle` to a dynamic `Body` and read `WheelState`. Local forward is +Z. Steering and throttle are signed normalized inputs. Use `Colliders` for a shared slice of prepared compound or mesh shapes. |
| [Routes and agents](../crates/xrack-game/src/transit.rs) | Author static `Junction` roots and outgoing `Lane` records. Bake the graph after assigning poses, insert it as a resource and add `TransitPlugin`. `Traveler` chooses road or foot links, observes schedules, closures, signal phases, conflict groups and parking capacity. The graph uses straight links, fixed-tick movement and at most one junction crossing per update. It owns the transform of a kinematic agent. |
| [Interactions and missions](../crates/xrack-game/src/activity/mod.rs) | `ControlDeck` grants exclusive, generation-checked slots for seats, interactions and temporary camera control. `ActivityPlugin` prunes expired leases and advances `Sequence` components. `Facts` and the cursor survive saves. Consumers of `Started` events supply actual dialogue, animation or camera assets. Skip preserves conditions and rewards. |
| [Animation](../crates/xrack-game/src/motion/mod.rs) | Search precomputed motion features with contact constraints, align a root to a contact, blend physical bone overrides and sample additive expression clips. `Fabric` solves pinned distance constraints on strands and cloth grids. The host supplies rig bindings, anchors and rendering. |
| [Presentation](../crates/xrack-game/src/presentation.rs) | Supply disjoint HLOD proxy groups and a readiness predicate. Use the projected frame with `SceneBridge`. Select lights before the Forward+ mask. Use `Atmosphere` and `audible` to drive environment channels and active voices. Keep virtual voice clocks outside the mixer. |
| [Surfaces](../crates/xrack-game/src/surfaces.rs) | `WavePatch` advances a height field and produces a mesh asset. `Probes` distributes injected energy across a CPU lattice. `scatter` places a repeatable vegetation subset on grass. These are local reference solvers. Refresh meshes at a bounded rate. |
| [Virtual pages](../crates/xrack-assets/src/pages.rs) | Submit prioritized, versioned tile requests. `PageTable` caps physical slots and successfully uploaded bytes, returning resident mip fallbacks while pages load. Supply an atlas uploader and sample the resulting mappings in the host material. |

## Regression and performance

```sh
bazel test --config=fast-ui //crates/xrack-game:game_test //crates/xrack-game:world_test //crates/xrack-assets:assets_test
bazel run --config=fast-ui //crates/xrack-game:world_bench -- --cells 12500 --ticks 10000
```

Each cell has eight authored actors. The two sources follow a repeatable route. The first tick is reported separately. The measured loop includes cell planning, synthetic 4 KiB resource blocks, ECS work and network delta encoding and application. It excludes startup, the final archive check, UI rendering and GPU presentation. `cache_bytes` measures resource payloads only. Compare matching routes and machines. Use `--trace /absolute/new-file.csv` to keep completed tick records and `--p99-us N` to enforce a measured threshold on a reference machine. For native frame timings follow the [frame profiling guide](testing/README.md).

For content production see the [editor workflows](../examples/game-editor/README.md#roads-packages-and-collaboration).

### Preview HLOD storage before publication

Run `bake-hlod --world WORLD --assets 2,3 --medium-rows 192 --far-rows 48 --preview` with a Studio executable. The preview validates every proxy and can populate immutable cache artifacts. It leaves the active index unchanged. Check `medium_bytes`, `far_bytes`, `peak_cell` and `peak_cell_bytes` in the JSON report. Remove `--preview` and pass `--max-bytes N` to publish only if the summed tier payloads fit the encoded budget. The sum counts each cell and tier separately and excludes the original full-detail data and decoded GPU resources.

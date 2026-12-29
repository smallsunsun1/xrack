# XRack engine features and validation

Use [XRack Studio](../crates/xrack-game-editor/README.md) and the [custom game host](../examples/game-editor/README.md) to inspect materials, particles, keyframes, procedural layouts and partitions loaded from disk. The platform host still uses `GameRuntime`. XRG compilation through MLIR is optional.

Follow the [delivery and runtime guide](game-readiness.md) to test packaging, installation, level playback and saved games in a temporary directory. Measurements below describe specific builds and devices. They do not certify frame rates on other systems.

## Core services

| Area | Entry point | Scope and limitations |
| --- | --- | --- |
| 1. World and ECS | [CompiledWorld](../crates/xrack/src/engine/content.rs) maps `PersistentId` to a partition and a local index. `Regions` attaches `Authored`, a pose, a model and an optional fixed collider. `resolve_placement` returns the current entity and its draw slot when visible. | Static placements and moving persistent entities keep separate identities across partition changes. The application supplies dynamic game state. |
| 2. Asset compilation and caching | [Cache](../crates/xrack-game/src/content/cache.rs) hashes length-prefixed, ordered inputs, the recipe version and the target with SHA-256. It hashes object content separately. It generates linear RGBA8/BGRA8 mip chains and rigid geometry pages. `RenderAsset::cooked_texture` reads square power-of-two textures and converts sRGB pages on demand. | The local file cache requires callers to supply recipe dependencies. [glTF texture import](../crates/xrack-scene-import/src/mesh_materials.rs) and [material upload](../crates/xrack-renderer-wgpu/src/scene3d/material.rs) support device-specific Basis KTX2 conversion. Shared caches and more DCC import coverage remain open. |
| 3. Large worlds | [Snapshot and Edit](../crates/xrack-game/src/content/mod.rs) load blocks on demand, import Tiled regions in namespaces and preserve identity on cross-partition moves. One commit can publish several partitions. `set_load_group_size` sets the number of partitions read by one Tokio task. | The index stays in memory. Each partition supports up to 65,536 objects. The directory and individual blocks each have a 64 MiB limit. The single-map editor has separate size limits. |
| 4. Reflected logic | [rules::Graph](../crates/xrack-game/src/rules.rs) checks numerical, boolean, and text types, and writes the results to component fields through the reflection interface as required. | Declare dataflow graphs in topological order with at most 256 nodes and one sink. [Visual logic editor](../examples/game-editor/README.md#xrack-visual-logic) edits standalone XRack Object source with per-frame functions, locals, branches and pose and movement signals to Rust. [Component field](../examples/game-editor/README.md#reflected-component-fields) comes from the ECS registry and supports integer, float and Boolean fields on the current object. A single EntityRef hop permits scalar reads on a linked object. Writes target only the current object and are validated together each frame. Rust registers [Methods and events](../examples/game-editor/README.md#reflected-rust-methods-and-events) explicitly. Methods accept up to two typed arguments including vector3d and events follow entity generations. |
| 5. Abilities | `AbilityPolicy::cast` adds hierarchical tags, requirements, blocking, immunity, dispelling and stacks that expire by tick. | The host selects a policy and supplies the authoritative tick. A blocked cast costs no mana and starts no cooldown. |
| 6. GPU residency | The [device pool](../crates/xrack-renderer-wgpu/src/scene3d/world/budget.rs) reuses identical packed vertex streams across viewports and shards on one device. It compares raw bytes after a hash hit. The final lease releases device memory. | Comparison copies have a 16 MiB budget per device. Overflows and collisions use independent buffers. Device statistics deduplicate allocations while game reservations count logical assets conservatively. |
| 7. Diagnostics | [FrameHistory](../crates/xrack/src/engine/diagnostics.rs) provides `audit` and `export_asset_frames`. Join these with `GameRuntime::write_residency` by frame, asset, shard, instance, partition or persistent ID. | Deduplicate asynchronous results by GPU frame number and exclude truncated or missing queries from percentiles. Summing viewport GPU times cannot establish display latency. |

### Run a compiled world

```rust
use std::time::Duration;
use xrack::{
    ecs::Registry,
    engine::{CompiledWorld, GameRuntime},
    game::{GameApp, content::Snapshot, partition::StreamingSource},
};

let world = CompiledWorld::new(Snapshot::open("installed")?);
let mut regions = world.regions(Registry::default(), 256 << 20, 4);
regions.sources.push(StreamingSource::near([0, 0]));
let mut game = GameRuntime::with_stage(GameApp::new(Duration::from_millis(20))?, regions);
world.register_geometry(&mut game.render, 64 << 20, 1.0)?;
game.set_profiling(true);
let sample = game.step()?;
```

Continuously update `game.stage.sources`, call `step` or `render_frame`, and check the waiting and failure details of `game.stage.report()`. The first step allows asynchronous requests that have not yet completed. `register_geometry` synchronously loads the specified shared geometric budget, suitable for calling during the level preparation phase. Content blocks are read by background tasks. When logical objects re-enter, the current entities should be re-found, and the previous ECS or GPU slots cannot be held for a long time.

## Advanced features

| Area | Current implementation | Follow-up work |
| --- | --- | --- |
| 1. Virtual geometry | [Geometry](../crates/xrack-game/src/content/geometry/mod.rs) performs spatial sorting on the rigid triangular mesh, grouping vertices level by level, and paginating with a maximum of 64 triangles. The complete hierarchy is selected based on position error estimation and budget constraints. When pages are missing, a coarser complete hierarchy is used. The GPU generates the required data based on the view cone and projection size. The path can choose to replace the entire level or refine individual clusters as needed. Static batches can share physical pages. | Supports binary forests, two-parent grouping, dual-page joint switching, and Hi-Z sharing within the viewport. The main color channel supports conditional micro-triangle rendering. There are still limitations regarding multi-parent grouping and rasterization with full material calculation. |
| 2. Virtual shadows | [GPU page table](../crates/xrack-renderer-wgpu/src/scene3d/world/resolve.wgsl) sends requests from the actual receiving point, using a shared residency page. The invalidation range includes the old and new locations of the proxy objects. For excessive requests, the request is redirected to the direct query. | This path supports parallel light along the +Y direction, box bodies, and optional static triangular meshes. The native atlas also has a page for directional light details, and GPU-based point requests can be used. |
| 3. GI, reflection, and distance field | The same set of WGSL calculates the signed distance for the illuminated box body. It uses bounded step queries to calculate diffuse reflection and specular reflection, and reuses the geometric buffer on the GPU. | Up to 128 boxes. Auxiliary paths can have a separately bounded mesh, unsigned distance field, and lighting cache. The regular 3D viewport can also enable [Scene-based optical rendering](ray-tracing.md), using a separate triangle acceleration structure. |
| 4. Temporal reconstruction | [resolve::View](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve/mod.rs) handles cross-resolution depth guidance reconstruction, jitter, motion reconstruction, anti-occlusion rejection, response masks, and neighborhood clipping. `LodBudget::adjust_resolution` allows for adjustment of the source size using a separate controller. | The native dedicated GPU channel requires the host to provide surface data and motion vectors. There is no default temporal processing that can replace the ordinary SceneView3D. |
| 5. Animation | [PoseDatabase, IK and retargeting](../crates/xrack-game/src/motion/solver.rs) provides weighted exact nearest neighbor, contact constraints, two-bone IK, FABRIK, and local rotation-based transformation. | The Studio supports [Action library and mixed space](../examples/game-editor/README.md#locomotion-blend-space), multi-objective IK, and [Role redirection](../examples/game-editor/README.md#character-retargeting). However, it is still necessary to prepare action characteristics and skeleton mappings. These are subject to limitations regarding the character's hierarchy, channels, and quantity. |
| 6. AI and Navigation | [NavMesh](../crates/xrack-game/src/navigation/mesh/mod.rs) excludes steep slopes from triangles. It matches edges with millimeter-precision and height, and supports dynamic blocking, one-way cross-layer linking, visual cone and occlusion callback, as well as prediction of ground group orientation. | The triangular topology is reconstructed after changes in partitions, obstacles, or links. The original `route` retains the portal midpoint, while `route_smoothed` reuses the funnel algorithm from XRack, preserving the height and one-way cross-partition channels. Portal radius filtering cannot replace full collision detection. Voxel baking and large-group dispatch are still required. |
| 7. Physics | [Tires](../crates/xrack-game/src/physics/motors.rs) supports separate inner and outer steering angles, speed-sensitive steering and front and rear brake forces. `damage_bond` breaks joints between prefabricated fragments based on accumulated impulse. `Fabric::collide_sphere` handles cloth collisions with spheres. | The host supplies impulse data. Runtime geometry cutting, cloth self-collision and full vehicle body deformation remain unsupported. |
| 8. GPU effects | [ParticleProgram](../crates/xrack-renderer-wgpu/src/scene3d/world/forces.rs) can combine 16 ordered wind fields, attractions, vortices, air resistance, and speed limits. It updates the existing particle simulation without the need to reconstruct the positions. | Bounded operation sequence, no universal event graph, arbitrary communication between emitters, and debugging with nodes with breakpoints. |
| 9. Real-time network | [Outbox, Inbox](../crates/xrack-game/src/network/snapshots.rs) supports supplementary bounded UDP motion snapshots. It supports priority ordering, weighted waiting time, expiration-based packet discard, visible object filtering, interpolation, and limited prediction capabilities. | It is necessary to synchronize entities and timelines through reliable channels, and filter out ticks before the new baseline. Raw UDP is suitable for local testing or trusted links. For public networks, protected datagram transmission, congestion control, and wide-area stress testing are required. |

### GPU integration

`xrack::renderer::gpu_world::resolve::View` is created based on the camera, with the source and target being allocated independently. The producer writes to `input()`, with each pixel being 64 bytes in size, containing world position, linear depth, normal, roughness, linear albedo, response mask, motion UV, and sight angle. After changing the source size using `set_scale`, the elements are arranged closely according to the new size. `encode` records requirements, page mapping, updated shadow pages, shading, and reconstruction commands, with an output RGB and linear depth four-channel floating-point buffer. This buffer is consumed within two frames. The `cut` is used for switching scenes, and `reset` is called when the recorded commands are abandoned. The host is responsible for texture conversion and final synthesis. During operation, decisions are not made based on pixel readback.

## Authoring and delivery

| Area | Verified behavior | Limits |
| --- | --- | --- |
| 1. Material and particle | [Panel](../crates/xrack-game-editor/ui/studio.xr) calls the shared material image and particle program, allowing for comparison through GPU screenshotting. | A parameter panel and pattern templates are available. There is no full effects graph editor. |
| 2. Time line | [Sequence](../crates/xrack-game/src/content/studio.rs) supports multi-track sampling, insertion, deletion, smooth interpolation, loop markers, and jump functions. The panel displays four tracks. | There are no features such as multi-camera editing, nested sequences, or video output yet. |
| 3. PCG | Fixed seeds, blank space for cross-partition roads, independent object IDs, density and block parameters. The panel can be previewed, and partitions can be generated accordingly. | The example layout is regularized, and there is no universal procedural diagram or complex road generation yet. |
| 4. Audio | [Mixer](../crates/xrack-game/src/audio/mix.rs) features dual-channel audio, attenuation, occlusion low-pass, delayed transmission, bus configuration, virtual voice part clock, and WAV output. | Fixed-tick animation and combat cues can schedule positional voices through `Mixer::enqueue_feedback`. Applications still supply sample assets and device output. HRTF and room acoustics require separate integration. |
| 5. Collaboration and review | In addition to the existing [Shared sessions](live-sessions.md), `Edit::rebase` incorporates changes to independent objects. Any conflicts will be retained in the local draft. `Review` is responsible for reviewing the release list. | Local file locking and optimistic merging are not available. No remote asset approval services are provided. |
| 6. Patches and content packages | [release](../crates/xrack-game/src/content/release.rs) publishes incremental data based on targets and baselines. It also verifies dependencies and hashes of installation objects. | The content package is separated from the program. Platform SDK signatures, store distribution, and DLC rights management require separate handling. |
| 7. Plugins | `Session::register` accepts trusted Rust tools and uses shared validation and undo history. The color tool uses this entry point. | Native modules are statically linked. Studio also supports [separate trusted plugin processes](../crates/xrack-game-editor/README.md#separately-built-editor-plugins) with a limited JSON command interface. There is no general dynamic ABI or plugin distribution service. |

## Validation workloads

`world_bench --compare` generates a static 16 × 16 km layout in a temporary directory with 15,625 partitions and 1,000,000 objects. Each of two disjoint regions loads 1,681 partitions, 107,584 static entities and the same number of render slots. With 4 workers and 1 partition per task, two initial loads took 11,423 and 11,509 ms. Switching took 11,774 and 11,890 ms. With 32 partitions per task, loading took 481 and 452 ms, switching 505 and 503 ms. The slowest step still took 52.59 ms. A steady step inspected 0 unchanged instances. Building the entire directory took 104.63 seconds. Reopening the index took about 134 ms. This measured storage, mounting and extraction without submitting GPU frames.

The independent `//benchmarks:city_gpu_bench` runs in triple mode on the Apple M1 Max with an `--in-flight 2 --warmup 16 --frames 64` configuration. It has a resolution of 3840 × 2160, 100,000 instances, 128 lights, three layers of shadows, and an average frame rate of 64.40 FPS when the scene is rendered offscreen. This scenario does not include any gameplay or networking features, and no additional box proxy agents are used for channel reconstruction. It is not possible to infer the performance of millions of objects on a single screen or the actual frame rate of the window from these two independent results.

### A million-object city in a native window

[city_window](../benchmarks/world/city_window.rs) uses the same disk directory for testing loading, ECS, fixed-step simulation, rendering, and window submission. There are 260 partitions in ten discrete urban areas, with the center of each area being separated by 14 partitions. Each time, 26 partitions are read from the disk. 100,000 rendering entities are created using persistent IDs and partition coordinates. There is also a fixed ground collider. Each area contains 1,024 pedestrians with skeletons, 500 vehicles, 768 buildings, 2,048 trees, and 95,660 pieces of vegetation. The rendering uses 128 moving point light sources and a three-level hierarchy of shadows. Pedestrians move at 20 Hz, while 8 vehicles use rigid body and suspension simulation. The rest move along the lanes. The visible quantities are based on asynchronous GPU feedback.

[RenderWorld::schema](../crates/xrack/src/engine/render/mod.rs) only copies the projection rules that can be sent. The Tokio worker thread verifies the partition, creates a new region, and calls `prepare` to complete coordinate conversion, sorting, instance array, and default slot index. The window thread calls `publish` to check the world version, rules, shard capacity, and memory budget, and then reuse the existing GPU batch. Results that have expired will be rejected before the batch is modified. Regular updates within the same region continue with incremental extraction. `GameApp::attach_host` ensures that the physical host remains in the window thread. `World::recycle` discards old component values, events, resources, and hierarchy, retains empty columns and slot capacity, and assigns a new world identity.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //benchmarks:city_window
bin="$(bazel info bazel-bin)/benchmarks/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/map" --cook
"$bin" --world "$dir/map" --4k --interval 3 --cuts 3 --synchronous --report "$dir/sync"
"$bin" --world "$dir/map" --4k --interval 3 --cuts 3 --report "$dir/ahead"
"$bin" --world "$dir/map" --4k --interval 2 --cuts 9 --report "$dir/all"
mkdir "$dir/gpu"
"$bin" --world "$dir/map" --4k --gpu --interval 3 --cuts 2 --report "$dir/gpu" >"$dir/gpu/run.log" 2>&1
python3 tools/profiling/city_window.py "$dir/sync" "$dir/ahead" "$dir/all" "$dir/gpu"
bazel test //benchmarks:city_window_test //tests:engine_test //crates/xrack:streaming_test
```

In each iteration, an empty report directory is used. `--4k` sets the internal dimensions of the 3D viewport, while the window surface size is recorded separately. By default, a preview of the current area is preloaded before switching, and the display continues as if the area is still available. `--synchronous` synchronizes the loading process during switching. Each switch operation resets the local simulation. Testing covers the entire area, but does not cover continuous boundary crossings or saving character states across regions. The native window retains the first frame's pipeline creation records, and the timing starts from the second frame callback.

[Analyze script](../tools/profiling/city_window.py): By default, the first and last seconds of each frame are removed. Measures such as frame number mismatch, truncation, and cutting off the measurement intervals are avoided. `switch_ms`: It determines the time used by the window thread during the switching. `submit_gap_ms`: It selects the frame with the maximum adjacent submission interval between the cut-off frame and the two frames after it. `gpu_completion`: Only those frames with a complete Metal mark are counted as completed. `display`: All selected frames must have actual rendering time. If not, `null` is returned. The default construction does not rely on the optional XRG real-time MLIR optimization.

#### Window samples on Apple M1 Max

The same directory is executed in the order of warm-up, prefetching, prefetching, and warm-up again. Each cycle lasts for 12 seconds, with transitions occurring at 3, 6, and 9 seconds. There are 6 switches for each scenario. The entire cycle with overlapping background compilation is discarded and rerun. The window has a resolution of 2560 × 1440, while the 3D viewport has a resolution of 3840 × 2160. It uses a single sampling rate, and there are 128 lights. The graphics driver has been warm-uped. The preparation time for entering the city for the first time is 182–187 ms, and the rendering time for the first frame is 157–165 ms. These times are counted separately.

| Indicators | Synchronous | Pre-fetching by one second in advance |
| --- | ---: | ---: |
| Median time taken for window thread switching | 85.90 ms | 2.38 ms |
| Median of the maximum submission interval near the cut-off region | 101.82 ms | 19.60 ms |
| The slowest submission interval for two rounds | 111.51 ms | 19.92 ms |
| Number of submissions with an interval exceeding 33.33 ms | 6 | 0 |
| Frames per second | 71.73, 71.76 | 73.61, 73.40 |

The benefits are achieved by eliminating the pauses caused by synchronous reading, construction, and sorting. During the prefetching cycle, the single-step simulation of P95 takes approximately 1.76 ms, while incremental extraction of P95 takes about 1.15 ms. Each frame can re-check a maximum of 1,524 moving entities. When switching regions, the instance data of the entire region still needs to be committed at once. The drawing commit stage in the 221nd frame of the first prefetching cycle takes 8.78 ms, compared to 3.29 ms for the previous frame. When Metal is enabled separately for marker testing, the frequency reaches 73.26 Hz. During the test, the system locks the screen, and there is no valid Metal display, so this cannot be used to confirm the 4K 60 FPS on the screen.

The additional 20 seconds of testing covered ten regions, with 9 switches retained. The slowest submission interval was 19.97 ms. Each switch used 7 batches, and when exiting, the remaining batches and physical body count were both zero. The process RSS was sampled every 200 ms. The peak usage of ECS capacity before and after the operation was 1,090.6 MiB and 896.2 MiB, respectively. RSS continued to increase with each region switch. The 20-second recording did not confirm the long-term memory limit.

### Continuous worlds, static instance paging and long runs

[Continuous driving benchmark](../benchmarks/world/district/route.rs) generates a road that is 5,888 meters long. There are 46 segments of the road, each covering 6 disk partitions. Each segment contains 21,706 static objects, along with 1,524 movable objects, for a total of 1,000,000 persistent IDs. The game retains the same ECS, fixed clock, physical host, and GPU registration. The segments where vehicles are located, as well as the subsequent and preceding segments, have a total of 110,054 rendering instances and one ground collider. The camera moves with the kinematic vehicle, and returns in the same direction as before. Pedestrians and traffic flow cycle around the camera, and 8 independent dynamic vehicles travel back and forth. The demonstration uses a clear driving path, without implementing a city network in any direction.

[Static page interface](../crates/xrack/src/engine/render/pages/mod.rs) is suitable for two pages with the same set of prefabricated entities, where each type has an equal number of instances. The backend uses `RenderSchema::prepare_page` to create new pages. When entering the scene for the first time, use `StaticPage::spawn` to place entities and perform standard extraction. Subsequently, `RenderWorld::exchange_page` is called between two extracts. The identity of old entities becomes invalid, and the new static objects use the same GPU slots as before. Pages with additional components, parent-child relationships, unextracted modifications, or different layouts will be rejected. The validation boundary for a single submission is per page. Areas with different layouts should still follow the normal ECS operations for addition, deletion, and extraction. The uniqueness of cross-page IDs is ensured by the content directory and the loader. Simulated entities should have their own distinct identities.

Each segment is divided into eight pages. The loader predicts the next segment approximately 650 ms in advance, and can prepare up to one segment at a time. When the boundary is actually crossed, the data is released frame by frame, with updates being made to the end of the scene. The original segment is still retained during the read delay, and the number of frames waiting to be processed is recorded. Each callback checks the entities, persistent IDs, and GPU slots of the main vehicle, pedestrians, and dynamic vehicles. The rendering progress of each batch is also checked. After returning to the starting point, all static identities are reviewed. In normal scenarios, local positions can now range from -16,384 to 16,384 for each axis. The offset of the instance table and the pivot point remain at ±200. In a larger world, it is still necessary to shift the coordinate origin.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //benchmarks:city_window
bin="$(bazel info bazel-bin)/benchmarks/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/road" --travel --cook
"$bin" --world "$dir/road" --travel --4k --rebuild --report "$dir/full"
"$bin" --world "$dir/road" --travel --4k --pages 8 --report "$dir/burst"
"$bin" --world "$dir/road" --travel --4k --report "$dir/patch"
"$bin" --world "$dir/road" --travel --4k --stress --report "$dir/stress"
"$bin" --world "$dir/road" --travel --4k --span 41 --speed 128 --laps 2 --report "$dir/long"
python3 tools/profiling/city_window.py "$dir/full" "$dir/burst" "$dir/patch" "$dir/stress" "$dir/long"
```

`--rebuild` removes and creates ECS entities and projects each entire segment. `--pages 8` reuses GPU slots and replaces the full segment in one operation. The default publishes one page per frame. `--stress` adds 3,072 pedestrians and simulates suspension and rigid bodies for 128 vehicles. The others follow lanes. On macOS compare process scheduling with `--activity`. The flag applies to the benchmark process only and allows idle sleep. `--gpu` collects additional Metal completion markers. Redirect stdout and stderr to `run.log` in the report directory.

For [Analysis tools](../tools/profiling/city_window.py), the cumulative GPU write difference read in the frame-by-frame callback belongs to the previous frame. For `static_bytes`, it counts the static instance upload related to page switching, excluding initial installation and moving entities. Frame-by-frame records are written to disk through bounded channels. The long-test `callbacks` covers the entire callback after the warm-up at the beginning. `submit` and `display` only cover the frames retained by the window recorder. `first_profile_frame` provides the first frame for statistics. The script will reject records with misaligned frame numbers, missing vehicles, missing drawings, or additional static slots in the incremental path upload.

#### Native 4K terrain and camera latency

The driving package can include a ring of five 128 m terrain tiles. `Terrain::publish` stores each height grid in the same snapshot as the scenery. Before starting, the host checks every adjoining edge and verifies the complete ring. It creates a rigid mesh and a collision height field from each tile. The five mesh variants share one `RenderAsset::rigid_set`, with the mesh selected through `RenderStyle.binding.mesh`. The variants repeat along the road. Each crossing remaps one terrain slot with the scenery, preserving the live vehicle and character identities.

```sh
bazel build --config=fast-ui //benchmarks:city_window
bin="$(bazel info bazel-bin)/benchmarks/city_window"
work="$(mktemp -d)"
"$bin" --world "$work/road" --travel --cook --relief
mkdir "$work/run"
"$bin" --world "$work/road" --travel --4k --stress --span 41 --speed 128 \
    --in-flight 2 --late-prepare --input-hz 120 --gpu --activity \
    --report "$work/run" >"$work/run/run.log" 2>&1
python3 tools/profiling/city_window.py "$work/run"
```

The example enables Metal profiling. Omit `--gpu --activity` outside macOS. Use `--in-flight 1` for a single slot or omit `--late-prepare` to allow speculative preparation with two slots. The corresponding native option is `GameWindowOptions.prepare_ahead`. It defaults to true. Set it to false to defer preparation until a slot is available. The independent `--limit-hz` cap controls animation requests.

For an uncapped two-slot Metal window, try `--late-input`. This opt-in policy uses recent GPU completion times and CPU preparation costs to schedule the next input sample. It takes precedence over speculative preparation. The event loop can continue processing events while it waits. On a stable surface, when drawable prefetch is active, the host registers one request during this wait. Acquisition starts when a GPU slot is free, while input sampling follows its own deadline. A drained queue, missing completion or a pause resets the prediction. The single-slot, capped and non-Metal paths retain their normal behavior. Rust hosts can enable the same policy with `GameWindowOptions { late_input: true, ..Default::default() }`. Ironwood accepts `--queue-depth 2 --fps 0 --late-input`.

To measure the tradeoff, repeat the same route with `--late-prepare`, then with `--late-prepare --late-input`. Compare input-to-GPU latency, completion intervals and missed deadlines together. A shorter wait for one frame can cost throughput when the workload changes.

When the event loop wakes more than 1.5 ms late, the predictor temporarily
advances the next wake request. It reduces this allowance by 75 microseconds
per sample as the timer recovers. An early GPU retirement can end a wait
immediately. The render CSV reports the requested delay in `input_defer_us`
and the time past that deadline in `input_overshoot_us`. A zero request
means no deliberate deferral at microsecond precision. These times can
overlap `gate_us`. The `input_wakes` summary in `city_window.py` computes
percentiles only over deferred samples in the retained render records.

The synthetic camera input clock samples the most recent eligible event before drawing. `FrameProfileOptions.origin` lets the simulation and window use a common monotonic origin. The analyzer reports separate CPU submission, GPU marker and display latencies. Only an actual drawable presentation counts as a display sample. Use `--require-display` to fail validation with missing display timestamps. A 3840 × 2160 scene texture can be presented in a smaller window. Check both raster and surface sizes. For long runs the render ring retains 4,096 frames while the simulation log covers the entire drive.

Read `route_clock.gpu.worst_window` and `route_clock.display.worst_window`
for the longest interval and its immediate neighbors on each complete clock.
Each row uses the simulation tick that produced that native frame. A recent
frame also includes the acquisition, gate and encoding measurements. Within
each encoding stage, `wall_ms` is elapsed time and `thread_ms` is time spent
executing on the thread. A gap can include blocking or time scheduled away.
The trace alone cannot identify the cause. Missing thread clocks stay null.
A frame outside the render ring has `render_recorded` set to false and keeps
its simulation diagnostics.

#### Continuous road measurements

The Apple M1 Max uses the same million-object directory, 3840 × 2160 internal rendering, 2560 × 1440 window resolution, and single-sample format. The tests were conducted in the order of full size, frame by frame, frame by frame, and full size again. The speed was 96 m/s, with each round consisting of 8 cross-regional tests. The first and last seconds were excluded from the calculation. The upload volume in the table is expressed in decimal MB.

| Mode | Window submission frequency | Slowest submission interval | Each round of static upload processing | Maximum static upload per frame |
| --- | ---: | ---: | ---: | ---: |
| Full reconstruction | 81.10, 81.44 Hz | 58.49 ms | 52.09 MB | 8.68 MB |
| Reused slot, entire segment transferred in | 82.98 Hz | 28.77 ms | 13.89 MB | 1.74 MB |
| Reuse slots and replace them over eight frames | 83.37, 83.47 Hz | 17.53 ms | 13.89 MB | 0.22 MB |
| Frame division, 4,096 pedestrians, 128 dynamic vehicles | 71.08 Hz | 21.33 ms | 13.89 MB | 0.22 MB |

The time taken to extract the 411th frame of the first round was 36.20 ms, compared to 0.98 ms for the previous frame. The reordering of all instances resulted in writes to instances that had not moved. The incremental version retains entities and slots in the overlapping areas, with each segment only containing 21,706 × 80 bytes. The frame arrangement further reduced the peak value, but did not reduce the total amount of frames. The independent marker group measured the GPU's frequency at 82.88 Hz. The timestamp for the screen lock is missing, so these values cannot be used as the actual frame rate.

The long-distance operation was completed with a frame rate of 128 m/s, consisting of two round-trip trips. It went through 164 boundary checks and 3,340 simulation steps. Both groups passed the identity, physical, and resource exit verifications. The normal lock screen operation took 194.98 seconds, with a total of 27.95 seconds of simulation time discarded. The operation for marking activities alone took 170.70 seconds, with a total of 3.70 seconds of simulation time discarded. The peak RSS was 805 MiB. There was no isolation of the system's background load during both rounds of operations. There were other compilation tasks in the latter half of the activity marking group. The current data indicates that the continuity and incremental upload are valid, but it cannot guarantee a stable frame rate, background dispatch performance, or the maximum memory limit for processes.

For a single round of observation, use `--travel --4k --activity --span 41 --speed 128 --laps 1` for re-measurement. The compilation monitoring only hit at 0.1 and 0.4 seconds after startup. The test run lasted 85.01 seconds, with 7,020 window callbacks, 1,700 fixed steps, 82 cross-regional operations, and zero simulation time for both waiting frames and discarding. After removing the first and last seconds, the callback frequency was 82.46 Hz. The native window records started from frame 2,925, with a submission frequency of 81.10 Hz for the retained interval, and the longest submission interval was 22.56 ms. This cannot be extrapolated to submissions that were not retained before. The peak RSS was 772.63 MiB.

### Two-dimensional worlds, variable capacity and tiered residency

[WorldGrid](../crates/xrack/src/engine/grid.rs) manages static scenes, while moving characters and physical objects are under the same management as `GameRuntime`. In each frame, the simulation and extraction processes are carried out first, followed by the invocation of `WorldGrid::update`. Finally, the extended list of viewports and external cameras are updated. The load list can be changed, and the distance is calculated based on the Chebyshev distance on a two-dimensional mesh. Overlapping areas select the highest detail requirement of all loaded sources, and the retention radius allows for the preservation of more distant partitions. The first loaded source determines the floating origin. Here, multiple loaded sources are observers within the same process, and network replication is still the responsibility of the game host.

```rust
use std::sync::Arc;
use std::time::Duration;
use xrack::engine::{GameRuntime, GridBudget, RenderStyle, WorldGrid};
use xrack::game::{GameApp, content::{Snapshot, hlod::Hlod}, partition::StreamingSource};
use xrack::scene3d::Mesh3D;

let snapshot = Arc::new(Snapshot::open("installed")?);
let proxies = Hlod::open(&snapshot)?;
let mut grid = WorldGrid::new(
    snapshot, Some(proxies), [0, 0], GridBudget::default(),
    |row, _tier| Ok(RenderStyle {
        tint: row.tint.map(|v| f32::from(v) / 255.),
        ..Default::default()
    }),
)?;
let mut game = GameRuntime::new(GameApp::new(Duration::from_millis(20))?);
// This minimum example uses a directory that only contains mesh 1. Formal projects need to register all close-range and proxy resources.
game.render.add_mesh(1, Mesh3D::Box)?;
let elapsed = Duration::from_millis(16);
game.advance(elapsed)?;
let sources = [StreamingSource::near([0, 0]), StreamingSource::near([3, 2])];
let report = grid.update(&mut game, &sources, Some(elapsed))?;
let extensions = game.render.extensions();
```

- [Offline proxy](../crates/xrack-game/src/content/hlod/mod.rs) writes two-level immutable content blocks and `hlod.json` through `Hlod::bake`. It aggregates by similar resources, layers, and spatial mesh. Actual objects close to the centroid are selected, and the original distribution is approximated using average color and capped area scaling. Each level can have its own independent proxy mesh. Unconfigured buildings retain their independent instances. Proxies do not participate in picking and physics. The directory binds the source snapshot version, and recompilation is required when the version changes. This instance path does not merge triangles. When it is necessary to merge buildings and bake basic colors, use the following `Hlod::bake_merged`, and distribute them together through `publish_with_hlod`.
- Before submission, [Variable capacity paging](../crates/xrack/src/engine/render/pages/resize.rs) checks the version, ownership, resources, capacity, and memory. The original equal-capacity interfaces are retained, and `replace_page` can be loaded from an empty page, with the resource combination changed or the instance exited. When deleting, only the necessary instances at the end are moved to fill the empty slots. Other entities can retain their identities, but the slots may change. The global uniqueness of persistent IDs is managed by the content directory, and the business code should re-question the slots. Support for adding and releasing shards on demand is provided. Each page is submitted independently, and there is no cross-page rollback for the entire frame.
- [Sparse upload](../crates/xrack-renderer-wgpu/src/scene3d/world/scatter.wgsl) uses direct writing without exceeding 64 consecutive intervals. After fragmentation, bitmap de-duplication is used. The GPU writes back according to the target line number, with each record consisting of an 80-byte instance and a 4-byte index. `actor_bytes` and `actor_index_bytes` are counted separately. The first frame still uploads the complete residency table.
- When the origin is moved, the two interpolation endpoints of the local root and global transformation of the ECS are synchronized with the translation of the independent model. The integer partitions and absolute `WorldPosition` remain unchanged. The positions of the external camera, game path, and host status are adjusted according to `report.shift`, or recalculated based on `grid.origin()`. The GPU uses the same displacement for rendering, culling, shadows, vertices, and picking. When the cumulative offset reaches 8,192 meters, the stored anchor points are refreshed and the instances are re-rendered. The maximum translation per axis is 1,048,576 meters. Batches with active particle simulations cannot be relocated. The host should select an initial origin close to the player during the first load.
- The CPU decoding and projection use Tokio background tasks and bounded `AssetPool`. `predict` provides a retractable prefetch hint, only preparing CPU data without activating it in advance. `GridBudget` limits the number of partitions, start-ups, submissions, and processing lines. When the time taken for the previous frame exceeds the target by about 8%, the line budget is halved, and it gradually increases after recovery. `None` uses a fixed line budget. A single partition can exceed the adaptive soft target, but cannot exceed the hard limit on the number of lines. CPU time is a soft deadline, and relocating and indivisible single-page submissions may time out. Resources are emptied frame by frame through empty predictions and loading sources, followed by the unloading of resources or switching projection rules.

#### Reproduce the 2D window tests

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //benchmarks:city_window
bin="$(bazel info bazel-bin)/benchmarks/city_window"
dir="$(mktemp -d)"
"$bin" --grid --world "$dir/map" --cook
"$bin" --grid --world "$dir/map" --4k --full-detail --report "$dir/full"
"$bin" --grid --world "$dir/map" --4k --report "$dir/grid"
"$bin" --grid --world "$dir/map" --4k --predict --report "$dir/predict"
"$bin" --grid --world "$dir/map" --4k --fixed-budget --report "$dir/fixed"
python3 tools/profiling/city_window.py "$dir/full" "$dir/grid" "$dir/predict" "$dir/fixed"
```

[Test program](../benchmarks/world/district/grid.rs) generates 32 × 32 partitions with different densities, totaling 1 million static objects. Two kinematic vehicles start from nearly the same position and separate along an octagonal path in a two-dimensional plane before converging. The reference coordinate system uses integers starting from one billion units. The origin is automatically changed 7 times according to the position of the first loaded source. Each frame has a maximum of 5,200 rows, 8 submissions, and 6 read requests. The CPU soft budget is 2.4 ms. Each round takes 16 seconds, with one second excluded at the beginning and end. The window uses 3840 × 2160 internal rendering and 2560 × 1440 surface resolution. macOS sampling uses `--activity`, and rounds that overlap with compilation tasks are excluded. `--predict` uses the position 200 milliseconds after the known trajectory. The following are the average values for two rounds on Apple M1 Max. The traditional calculation includes moving instances and sparse indexing, excluding the initial loading phase.

| Configuration | Peak static instance | Encoding and reading request | Instance upload | Submitted per second | The cumulative time remaining to be processed |
| --- | ---: | ---: | ---: | ---: | ---: |
| Full precision | 158,911 | 94.75 MB | 116.80 MB | 118.36 | 3.18 s |
| Two-tier proxy | 72,548 | 59.98 MB | 86.59 MB | 119.40 | 4.40 s |
| Two-tier proxy and prediction mechanism | 73,564 | 60.61 MB | 86.37 MB | 119.47 | 4.36 s |

The proxy reduces residency and upload operations, and the hierarchy switch brings more pending tasks. The presence of pending tasks does not mean window congestion. Prefetching and fixed-row budgets have little impact on the average submission frequency of this load. When using the old continuous interval merging strategy with the same proxy configuration, the average upload size per round was 214.88 MB, which was reduced by 59.70% after index-based writing. The submission interval in frame 189 of the proxy group is 24.73 ms, with the time taken to obtain the window surface being 22.66 ms, and the partition processing time being 0.043 ms. The submission interval in frame 188 is 7.95 ms, with the time taken to obtain the surface being 6.34 ms. The independent Metal markers detected a GPU completion rate of 119.48 Hz. There was no complete actual display response during the screen lock period.

### GPU geometry page requests and merged building proxies

[GeometryStream](../crates/xrack-renderer-wgpu/src/scene3d/world/paging/mod.rs) provides an optional path for the transparent rigid mesh. The existing `RenderAsset::geometry` and `CompiledWorld::register_geometry` maintain their preloading behavior. Streaming uses the same SceneView3D, GPU camera, visibility, indirect rendering, and picking. Geometric request buffering and independent writable vertex pools are only created after this path is selected.

1. Place the most detailed LOD for each mesh in the persistent area. The variable detail levels are organized in pages of 64 triangles, with shorter last pages. Vertices occupy 32 bytes in the source file, and 112 bytes when uploaded to the scene vertex buffer.
2. In the same calculation, [Category Shader](../crates/xrack-renderer-wgpu/src/scene3d/world/pose.wgsl) culls invisible instances, selects the target LOD, and accumulates requirements. When there is a page shortage, it uses the coarser mesh within the same hierarchy of the mesh. The picking and color are based on the same parsed visible range. Shadows and volumetric lighting use a persistent coarse model, with different contour precision compared to the close-range colors.
3. [Residency management](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/paging/mod.rs): Asynchronous reading of demand count. Continual page ranges are allocated based on the number of visible instances, with priority given to reusing existing positions. Idle space can accommodate a smaller intermediate layer, and fragmented blocks are re-arranged only when allocation is necessary. Background task groups read content hash corresponding pages. The rendering side uploads content according to the budget, and the hierarchy is released only after completion. If reading fails, the rough model is retained, and `GpuWorld::reset_stream` can be called after file repair. Discarding temporary storage resources also occurs simultaneously.
4. The page pool and single-frame upload limits are calculated based on the rendering batch. Multiple instances can share the same batch. The total amount of multiple batches is still subject to the device's memory limit. In the statistics, `geometry_upload_bytes` represents the cumulative transmission of additional geometry pages, and `geometry_pool_bytes` represents the variable page pool capacity. Neither of these includes persistent roots. The sharing of read-only geometry, skeletal animations, and the path for material distribution based on triangles still use the original resource allocation method.

```rust
use xrack::engine::{GeometryBudget, RenderWorld};

let mut render = RenderWorld::default();
let budget = GeometryBudget { pages: 160, uploads_per_frame: 16 };
// "World" refers to the installed CompiledWorld. Each source mesh can have up to 128 instances at a time.
world.register_paged_geometry(&mut render, budget, 2.0, 128)?;
let proxy = xrack::game::content::hlod::Hlod::open(world.snapshot())?;
world.register_hlod(&mut render, &proxy, Some(budget), 2.0)?;
```

[MergeSettings](../crates/xrack-game/src/content/hlod/merge.rs) specifies spatial group counts and source geometry levels for midrange and distant views, plus a linear base color and optional XRT1 texture for each asset. `Hlod::bake_merged` transforms each building group around a shared local pivot, bakes instance and base colors, reuses tiles by asset and color, adds a one-pixel border and remaps UVs. Groups keep separate layer masks. Baking supports opaque textures with normalized UVs. It excludes normals, roughness, metallic, transparency and custom material graphs. Increase the group count if an atlas exceeds 1024 × 1024. Objects without a merged material retain instance LOD rules. The near scene owns source identity, interactions and collisions.

In `Snapshot::publish_with_hlod`, the proxy index, various placement records, mesh index, all geometry pages, and the atlas are written to the same release package. In `Snapshot::install`, all dependencies are copied and verified based on the approved summary. If there are missing or corrupted files, the world directory is not switched. The installed proxy index is named according to the world version. The original `publish` can still be used in projects without a proxy.

#### Reproduce in a native window

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //benchmarks:city_window
bin="$(bazel info bazel-bin)/benchmarks/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/map" --geometry --cook
"$bin" --world "$dir/map" --geometry --4k --resident-geometry --report "$dir/eager"
"$bin" --world "$dir/map" --geometry --4k --report "$dir/pages"
"$bin" --world "$dir/map" --geometry --4k --geometry-pages 32 --report "$dir/small"
"$bin" --world "$dir/map" --geometry --4k --geometry-uploads 32 --report "$dir/faster"
python3 tools/profiling/city_window.py "$dir/eager" "$dir/pages" "$dir/small" "$dir/faster"
```

[Test program](../benchmarks/world/district/buildings.rs) generates 96 buildings with high detail from the city's reference point, producing 12 medium-distance and 12 long-distance proxies. The window comparison only shows medium-distance proxies. The same camera moves back and forth along a street of 620 meters, comparing full residency with on-demand loading. Additional regression tests verify the switching between `WorldGrid` in original objects, medium-distance, long-distance, and exit scenarios. macOS can be added with `--activity`, and `--gpu` adds independent completion markers. When measuring the submission interval, the first and last seconds are removed. The first frame and preparation time are listed separately, and the cumulative transmission includes pages loaded on demand at startup. The rollback ratio is based on the visible instance count observed through asynchronous feedback, and should not be considered as per-pixel errors.

#### Geometry streaming results

The Apple M1 Max uses 3840 × 2160 internal rendering, 2560 × 1440 window resolution, and single sampling. Both modes utilize persistent coarse-level shadows and voxel-based outlines. The measurements in a static scene show that only the camera and dynamic point lights are moved per frame. The memory columns represent the batch buffer reservations of the engine, excluding those in window margins and textures. The preparation time includes opening the content directory, proxy registration, and the first ECS projection. This does not include the time required for creating the first frame pipeline and adding subsequent detail pages.

| Mode | Number of pages per batch | Maximum upload per batch and per frame | Buffer reservation | Steady-state regression sampling ratio | Average color triangles per frame |
| --- | ---: | ---: | ---: | ---: | ---: |
| Full residency | Complete geometry | Load upon startup | 181.98 MB | No need to roll back | Approximately 31,500 |
| Default pagination | 160 | 16 | 48.42 MB | 3.21% | Approximately 30,500 |
| Low budget | 32 | 16 | 15.39 MB | 100% | Approximately 5,600 |
| Increase the upload limit | 160 | 32 | 48.42 MB | 2.12% | Approximately 30,900 |

When switching from full residency to the default page pool, the reserved resources decreased by 73.39%. The resource preparation times for the two rounds of default pagination were 8.61 and 7.92 ms. The preparation time for full residency on this device exceeded 400 ms. The default group first observed complete target details approximately 139–154 ms after the timer started. The default group additionally uploaded about 139 MB of detailed data per round. The window submission rates for both the default group and the full residency group were approximately 116 Hz. The slowest submission frame in the first round of default pagination was the 413th frame, with an interval of 11.45 ms. The acquisition phase and rendering phase took approximately 2.57 and 7.96 ms, respectively. The values corresponding to the previous frames were 10.19, 0.04, and 5.98 ms, and there was no additional geometry upload in either of the two frames. There was no complete Metal actual display receipt during the screen lock period.

In the 32-page test, it can be seen that the target hierarchy cannot be fully managed. The rendering continues to use a higher hierarchy. Even if the submission frequency is similar, the number of pixels and triangles does not remain constant. For small scenes that require immediate high detail, full residency can still be used. For static scenes with limited budget, it is necessary to consider details, first frame, upload bandwidth, and preparation costs, and then decide on the page pool and transmission limit per batch.

### Independent clusters and a physical page pool shared across batches

The entry point for [Offline construction](../crates/xrack-game/src/content/geometry/clusters.rs) is `Geometry::with_clusters`. Merged buildings can be used with `Hlod::bake_clustered`. The geometric index of the binary forest uses version 2, retaining all original LODs and page references. Version 1 and load paths that do not enable clusters are still available. Dependencies enumerated through `Geometry::pages` also include all resident roots and refined pages, which are included in the release package's hash verification.

- Triangles are organized in a spatial order, with the aim of placing independently connected components in the same area. Each node can contain up to 32 triangles. Two sub-clusters occupy one page, and GPU performs replacement only when the entire page is ready. Adjacent areas can use different depths. If the constraints cannot be met, multiple resident roots are retained.
- During simplification, vertices shared across regions, open edges, non-manifold edges, and attribute seams are retained. The adjacency of edges during folding and the orientation of faces are also checked. Independent small decorations can be removed as a whole group. Structures with long sides will be preserved, but at the cost of making the persistent mesh larger. Shared positions are matched using precise floating-point coordinates. Seamless transitions and T-joints in the original model need to be handled separately.
- [shader](../crates/xrack-renderer-wgpu/src/scene3d/world/clusters.wgsl) selects available geometries based on the conservative bounding spheres of each node, projection errors, and ancestor states. Even if ancestors are missing, the GPU can pre-request descendant pages based on existing metadata. When memory is limited, priority is given to ensuring high-error areas and the path from the root to the child nodes. Color and ray picking share the same visible cluster descriptor, and the picked triangles are numbered `node index × 32 + local cluster index`. Basic shadows and volumetric use persistent roots. Direction light detail pages can use existing child clusters.
- The capacity of [Page pool](../crates/xrack-renderer-wgpu/src/scene3d/world/paging/arena.rs) is equal to the sum of the original number of pages of each member. Each batch has its own root interval, and the detailed pages are allocated according to the overall requirements of the previous frame. The ownership of the frame is fixed, and when reusing physical slots, the allocation number rejects the old mapping. Free slots try to retain the most recently used pages. The total upload limit and the local limits of each member take effect simultaneously. Each device is accounted for independently, and the shared buffer is released after the last user exits.
- The native host can register a single mesh using `RenderAsset::clustered_geometry`, or use `CompiledWorld::register_clustered_hlod` to register baked proxies. For fixed batch groups that have been mounted but not yet rendered, use `GpuWorld::share_cluster_pool`. This group cannot directly add members during runtime. A single cluster can only have one mesh. By default, rigid geometry is used. If weights need to be manually provided, skeletal deformation can be used. Independent material tables per triangle are not supported. Cluster-level occlusion can be enabled separately before allocating GPU resources.

These commands target macOS. On other desktop platforms omit `--activity`, skip the Metal-only `--gpu` comparison and omit `"$dir/markers"` from the summary.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //benchmarks:city_window
bin="$(bazel info bazel-bin)/benchmarks/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/map" --geometry --clusters --cook
"$bin" --world "$dir/map" --geometry --4k --activity --report "$dir/whole"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --report "$dir/private"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --report "$dir/shared"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --pool-uploads 32 --report "$dir/capped"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --geometry-pages 138 --report "$dir/equal"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --gpu --report "$dir/markers"
python3 tools/profiling/city_window.py "$dir/whole" "$dir/private" "$dir/shared" "$dir/capped" "$dir/equal" "$dir/markers"
```

The native window records the total number of visible clusters, the number of instances for mixed depths, the number of parent clusters temporarily used due to missing sub-pages, the actual peak occupancy per instance, and the upload volume of details per frame. `unresolved_selected_pct` statistics also require detailed breakdown of the proportion of selected parent clusters. `fallback_sample_pct` uses the entire visible instance as a unit, and any missing pages within an instance are counted as backtracking. Both metrics come from asynchronous feedback and cannot directly represent pixel errors at the moment of display.

#### Shared page pool measurements

The city window of the Apple M1 Max has 12 blocks and 96 buildings. The baking time for 24 agents is 75.14 seconds. The round-trip time is 16 seconds. The 3D viewport size is 3840 × 2160, and the window resolution is 2560 × 1440. The sampling rate is single. The following table shows the records where parallel compilation was not detected during one round. The statistics for submission and visibility exclude the first and last seconds each. The cumulative upload includes all detailed pages, excluding the initial resident root and material files. The buffer reservation represents the total batch buffer capacity, calculated in decimal format per MB.

| Method | Buffered Reserved MB | Total uploaded MB | Page count for replacement | Average Color Triangle | Proportion of Clusters to Be Refined | Submit Hz | Submission interval: P99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Full-level loading | 48.42 | 139.07 | 4,795 | 30,487 | Not applicable | 115.52 | 10.52 |
| Each with 160 pages | 54.12 | 91.86 | 2,520 | 23,218 | 19.67% | 117.74 | 10.48 |
| Shared by 1,920 pages | 54.12 | 78.12 | 1,872 | 27,255 | 0.60% | 118.15 | 10.53 |
| Shared by 1,656 pages | 48.44 | 83.41 | 2,395 | 27,237 | 0.65% | 117.91 | 10.49 |
| Share 1,920 pages, with a maximum of 32 pages uploaded per frame | 54.12 | 78.16 | 1,874 | 27,240 | 0.60% | 117.34 | 10.46 |

When the same set of cluster data uses the same total capacity, the peak value in the nearby area increases from 160 pages to 260 pages. After sharing, the upload volume decreases by 14.97%, and the average number of triangles drawn increases by 17.39%. It can be seen that 74.39% of instances use multiple depths at the same time, and 19.30% still have at least one missing page. After increasing the maximum group size by 32 pages per frame, the measured peak upload value per frame drops from 110 pages to 32 pages. There are differences between the overall loading and the regular roots of the cluster tree, as well as the refinement rules. Therefore, additional evaluation of image errors is required during comparison.

The submission interval for frame 573 is 11.28 ms. The time taken for acquiring the surface and rendering is 0.03 ms and 6.75 ms, respectively. A new upload of 602,784 bytes has been added. Frame 572 corresponds to 8.37, 0.03, and 5.44 ms, with no uploads during this time. The frequency of completing the sharing group's records on the GPU is 117.76 Hz. There are no complete display responses during the lock screen period, so these results only reflect the rate of submission and completion. The difference in P99 across rounds is not sufficient to prove a stable improvement in performance.

### Shared subclusters, same-frame occlusion and directional shadow detail

These three options can be selected independently, without the requirement to link with real-time MLIR. The original level-of-detail loading, binary cluster tree, and basic shadow graph are still available.

#### A cluster DAG with two parents

Bake with `Geometry::with_cluster_dag` or `Hlod::bake_cluster_dag`. After retaining constraints such as outer boundaries and attribute seams, if a pair of child clusters can indeed reduce the number of triangles, but still exceed 32 triangles, the baker will distribute the remaining geometry among two permanent parent clusters. They share the bounding sphere, errors, and child pages. The first parent cluster is the page owner, and the second only references the same pair of child clusters. Both parent clusters disappear at the same time, and both child clusters appear at the same time. The shared pages are only loaded once.

The index for a single-page dual-parent group uses version 3. For indexes with dual-page linkage, version 4 is used. The ordinary binary tree still uses version 2. Decoding will reject indexes from different sources, with inconsistent bounding spheres, inconsistent errors, non-adjacent duplicate parent nodes, and indexes that have no additional geometric details after replacement. `GeometryStream::cluster_dag` is used for manual construction. The original `GeometryStream::clustered` retains the single-parent constraint. The current baker only generates dual-parent groups located in the root layer. At runtime, pairing within the same source page is also accepted. Cross-parent page topology regrouping is not currently supported.

After enabling DAG baking, if a pair of sibling nodes share the same geometric edge and each has a cluster of pages, the baker will associate the two refinement actions. During runtime, the one with a higher projection error is selected, and physical slots are requested for both pages together. The upload volume per frame can still be limited to just one page. Before both pages are available, colors, picking, and detailed shadows are retained in the parent cluster. The same pair of sibling clusters has only one physical owner, and the dual-page linkage retains the original two data pages. When manually constructing, use `GeometryStream::with_refinement_pairs` to pass the first index in each pair of adjacent nodes. Repeating grouping, no sub-pages, or sibling relationships from different source pages will be rejected before installation.

`GeometryStream::with_skinning()` uses the root and detailed vertex weights provided by the host, skeletal indices, and the original pose palette. The mesh baker still generates rigid assets. When using deformation, the `Actor::radius` provided by the caller must cover the entire animation. The cluster-level coarse filtering temporarily uses this conservative sphere. Depth, color, rays, and detailed shadows are based on the skeletal poses calculated by the GPU.

#### When to build the depth pyramid

Call `GpuWorld::set_cluster_occlusion` after configuring the cluster stream and before allocating device resources. This path requires an opaque double-sided geometry. Multiple sampling viewports skip the cluster-level Hi-Z.

| Mode | Behavior |
| --- | --- |
| `ClusterOcclusion::Disabled` | Default values. Perform conventional cone test, projection error refinement, and indirect rendering. |
| `ClusterOcclusion::Always` | When the visibility changes, the depth of pre-rendering for the selected triangles is used within the batch. After the reduction, clusters that are completely occluded are culled. This method is suitable for checking the culling effect and the cost of measurement. |
| `ClusterOcclusion::Adaptive` | Each device allows a maximum of one batch to be tested per frame, provided that the batch has not been continuously used. Batches with low performance are allowed at least 96 attempts before being re-tested. Enabled batches can run independently. |
| `ClusterOcclusion::Viewport` | All batches that are actively added share a single depth pre-rendering and pyramid reduction process in the viewport. Each batch has its own compressed remaining rendering commands. |

The adaptive strategy only reads the feedback that has been pre-painted. The number of candidates equals the sum of the clusters that are retained and those that are culled from the Hi-Z cluster. It will continue to operate when there are at least 32 candidates and the culling rate reaches 25%. It will stop when there are insufficient candidates or the culling rate is less than 12.5%. The threshold is an initial empirical value and has not been calibrated according to the device. Historical data only affects whether additional work needs to be performed. Each culling operation uses the depth of the actual visible geometry in the current frame. Clusters that are not certain in the near clipping plane are retained. The recompressed descriptor can be used for both color renderinging and picking. The need for geometric loading is calculated before the occlusion test. Culling due to occlusion does not directly save page transmission.

Each batch uses the same occlusion buffer on the same device, and the amount allocated is recorded in `DeviceUsage::cluster_depth_bytes`. The batch mode requires a rebuild before each use. In the viewport mode, the depth, color, and pickups are read after the final culling. Static batches also restore unoccluded geometric selections to prevent being blocked by the old depth after removing objects ahead. `depth_builds` records the physical build once, while `viewport_depth_tests` accumulates over batches. The buffer is released when the last batch is finished or when multipampling is used. For `selected` with a fixed route, it is the cluster feedback before culling. For `hidden_clusters`, it comes from rendering feedback. Both types of readbacks are completed asynchronously.

#### Directional shadows

After enabling native projection, call `GpuWorld::set_virtual_shadows(true)` before device allocation. The `focus_lighting` of the first projection batch with this feature enabled is used as the focus point for the same viewport. If not specified, the center of the bounding box of that batch will be used. All batches should have the same focus point.

- [Catalogue planning](../crates/xrack-renderer-wgpu/src/scene3d/shadow/mod.rs) retains the complete base layer. For each eligible directional light projection view, the selection can be made within 4 × 4 logical regions. The physical page size is half that of the base layer, with a margin at the edge for filtering purposes. The logical page mapping reuses two spare components of the original projection parameters. The sampler addresses each filtered sampling point individually, and when crossing pages, it reverts to the base layer.
- For [Culling of light source space](../crates/xrack-renderer-wgpu/src/scene3d/world/caster.wgsl), select the thinnest geometry available along the same cluster page table. Check the availability of ancestors. Retain instances that can still be projected outside the viewport. Use available ancestors for missing pages. Changes in geometric details will cause the detailed shadows to become invalid, but the base layer can still be reused. The volumets continue to use the original resident geometry.
- Use a budget of 64 MiB for the native depth map set. If there are no idle logical surfaces, mixed depth precision, inappropriate size, or the focus is outside the projection, continue using basic shadows. Existing point lights and spot lights do not have detailed pages allocated for them. When there is a viewport shared depth, prioritize using point-of-reception feedback. In other cases, follow the focus point selection page. This is a different path from the independent shadow query in the `resolve` module.
- For [GPU request](../crates/xrack-renderer-wgpu/src/scene3d/shadow/receivers.wgsl), a depth sample is taken every 4 × 4 pixels within the viewport's clipping range. The world coordinates are restored from the clipping space and projected onto the 4 × 4 logical pages of each view with directional lights. After summarizing the local histograms of the workgroup, the page with the highest coverage is selected on the device. Each view only returns a 32-bit result, and the entire read-back process occupies 96 bytes. The CPU consumes the results asynchronously. If there is a change in direction or significant position differences, focus back is used. Historical feedback only determines the position of new pages, while the shadows' depth still comes from the current geometry. Each projection view can be refined up to one page. In statistics, the number of selections for `receiver_shadow_pages` is accumulated based on the projection batch, and it cannot be directly converted to the number of physical pages.

The following script uses the same window on macOS. For other desktop platforms, `--activity` is omitted. If necessary, `--gpu` can be used for separate Metal-related tasks.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //benchmarks:city_window
bin="$(bazel info bazel-bin)/benchmarks/city_window"
out="$(mktemp -d)"
"$bin" --world "$out/tree" --geometry --clusters --cook
"$bin" --world "$out/dag" --geometry --clusters --cluster-dag --cook
city_capture() {
    map="$1"
    run="$2"
    shift 2
    "$bin" --world "$out/$map" --report "$out/$run" --4k --activity --geometry --clusters --shared-pages "$@"
}
city_capture tree forest
city_capture dag baseline
city_capture dag forced --cluster-hiz
city_capture dag viewport --viewport-hiz
city_capture dag receivers --viewport-hiz --virtual-shadows
city_capture dag adaptive --adaptive-hiz
city_capture dag shadow --virtual-shadows
city_capture dag combined --virtual-shadows --adaptive-hiz
python3 tools/profiling/city_window.py "$out/forest" "$out/baseline" "$out/forced" "$out/adaptive" "$out/shadow" "$out/combined" "$out/viewport" "$out/receivers"
```

#### Full-frame trade-offs on the city route

For the same Apple M1 Max, Bazel's default configuration is used. There are 96 buildings and 12 blocks, located along a 620-meter street. The resolution is single-sample, with an internal frame size of 3840 × 2160, and a native window size of 2560 × 1440. Each round takes 16 seconds, with one second removed from the start and end for frame interval and visibility statistics. The upload volume of dynamic pages and the number of depth constructions cover the entire process. A total of 29 rounds were recorded, with 13 rounds showing background compilation, testing, or high-load indexing. The results from separate Metal processes are not included in the main table. The following table summarizes the remaining 15 rounds, with the arithmetic average taken for each round. The first 11 rounds used the construction method before adaptive scheduling. The forced activation and deactivation of the two constructions were compared using the same depth algorithm.

| Configuration | Effective Rounds | Submit Hz | Submission interval: P99 ms | Depth construction per frame | Cull clusters for each frame | Color triangles per frame | Total uploaded MB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Binary tree | 2 | 117.88 | 10.51 | 0.00 | 0.00 | 27,248 | 78.18 |
| Dual-parent cluster DAG | 3 | 117.38 | 10.52 | 0.00 | 0.00 | 27,218 | 84.66 |
| DAG + Forced Hi-Z | 2 | 34.58 | 35.03 | 11.96 | 22.37 | 26,092 | 84.16 |
| DAG + Adaptive Hi-Z | 2 | 115.94 | 11.12 | 0.13 | 0.20 | 27,221 | 84.66 |
| DAG + detailed shadows | 2 | 110.37 | 11.13 | 0.00 | 0.00 | 27,171 | 84.63 |
| Forced Hi-Z + Detailed Shadows | 2 | 34.41 | 34.59 | 11.96 | 22.75 | 26,077 | 84.23 |
| Adaptive Hi-Z + Detailed Shadows | 2 | 108.74 | 11.92 | 0.13 | 0.21 | 27,178 | 84.76 |

- In total, 24 baking proxies generated 231 double-parent groups. Among the 12 medium-shot proxies used in the scene, 159 groups were utilized. The number of triangles for the root elements decreased from 15,858 to 12,368, a reduction of 22.01%. The logical size of the medium-shot geometry page increased from 18.79 MB to 19.41 MB, with a cumulative upload increase of approximately 8.3%. The batch buffer reservation decreased from 54.12 MB to 52.97 MB, excluding depth textures and temporary buffers.
- In forced mode, full-resolution pre-rendering and depth reduction are performed for each cluster. In this scenario, only approximately 22 clusters are culled per frame. Calculated based on the size of each layer, the duplicated depth buffer occupies about 22.12 MB. Storing 12 copies of this data requires 265.43 MB. In adaptive mode, low-value builds can be reduced, but there is still a cost associated with sampling. This approach prioritizes eliminating occlusion. For batches where occlusion is dense and changes with the camera angle, adaptive mode can be used.
- At the 26th round, adaptive and detailed shadows were enabled. The submission interval at frame 585 was 13.16 ms, with preparation, acquiring the surface, and rendering times being 0.10, 0.04, and 10.69 ms respectively. At frame 584, the corresponding times were 12.73, 0.10, 0.04, and 8.33 ms. The interval between two frames and the rendering time cannot be added individually. In the 24th round, additional Metal processing was performed, with a GPU completion frequency of 108.06 Hz. There was a lack of complete display feedback during the screen lock period. The number of triangles, shadow details, and the number of camera sampling points vary with each round, so there is no measurement or other metrics to determine the speed improvement.

#### Cost of shared viewport depth

For the same Apple M1 Max device, with the same 4K single-sample cluster assets, we compared two methods of forced occlusion. The batch test showed that approximately 22 clusters were culled per frame on average, with a single submission rate of 35.15 Hz. In the viewport mode, only one physical pre-rendering and depth reduction were performed, resulting in the culling of approximately 77 clusters across batches. The average submission rate for two rounds was 92.44 Hz. When Hi-Z was disabled, the single submission rate was 117.33 Hz. Retaining the viewport mode is suitable for evaluating scenarios with strong occlusion relationships. When the directional light detail page was enabled and point-of-reception feedback was used, the viewport mode achieved a submission rate of 85.15 Hz in the 9th round. The actual number of triangles rendered in each mode was different.

The architecture of this route consists of independent geometric components. Re-baking does not result in the need for double-page linkage for common edges. The double-page behavior is covered by connected meshes and rate-limiting loading. Before switching, check the picking on both sides to avoid masking half-edge replacements with the entire frame having equal pixels.

#### Optional triangle surface cache

[resolve::View](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve/mod.rs) accepts independent surface input. Using [set_surface_mesh](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve/surface.rs), a world coordinate triangle and linear lighting colors are provided. The XZ range follows the view settings, and the Y range extends from the incoming base surface for a scene span. Mesh changes render the directional light table and temporal history ineffective. The same data is not rebuilt repeatedly. Empty slices can be used to restore the path that only uses box proxies. If the recorded commands are abandoned, `reset()` needs to be called.

[GPU construction](../crates/xrack-renderer-wgpu/src/scene3d/world/surface.wgsl) uses the unsigned distance from the center of each voxel to the nearest triangle and the light-emitting color of that surface. During the query, the distance from the sampling point to the voxel center is subtracted, allowing for a consistent step size for both diffuse reflection and specular reflection. The voxel resolution affects the approximation results for thin surfaces and contact areas. The updates for fixed topology can reuse GPU buffers and voxel ownership.

The directional light along the +Y direction will assign triangles whose projection bounding box does not exceed 8 × 8 pixels to the compute shader. Other triangles will undergo hardware depth rasterization. The higher occlusion position among the two results is used, and it is combined with the occlusion from the bounding box. This auxiliary lighting mechanism is independent of the main color triangle filtering below. It requires explicit input of triangles and surfaces.

The current support covers projections with a cube mesh side length ranging from 4 to 128, up to 65,535 triangles, and a maximum side length of 2,048. However, this still remains subject to constraints on device storage and allocation limits. The upper limits represent the input range, and the maximum combinations have not been verified for real-time frame rate.

- [Spatial index](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve/tree.rs) constructs a bounding box tree by dividing the space into regions based on the centroid of the triangle. The CPU updates the topology and boundaries, while the GPU skips sub-trees that are not likely to be closer, following a pre-order index. When the areas are equal, the original face order is preserved. The tree is reconstructed when more than one-fourth of the areas change.
- After the position or lighting properties change, continue to call `View::set_surface_mesh`. Reuse the existing pipelines and buffers under the same domain, same number of faces, and same resolution. Each voxel records the last closest face. When there are up to 32 changes in faces at a time, voxels whose ownership does not change only compare their original ownership with the updated set. If the result remains unchanged, the write operation is skipped. When the ownership changes, the spatial index is rechecked. More edits involve a full index query. The calculation and dispatch still cover the entire voxel domain. The cache is rebuilt when the number of faces, domain, or resolution changes.
- The geometric changes will recalculate the mesh depth of auxiliary directional lights, and use new and old range markers for the affected physical shadow pages. Only the depth and page tables are modified when there is self-illumination. Surface changes will reject the old lighting history. The first two 32-bit integers of `View::surface_counters()` represent the number of voxels rewritten in this frame and the number of full tree queries. The test compares the updates for moving and glowing with the original GPU buffer from full reconstruction, covering an input of 5,000 triangles.

### Sharing the main color pipeline between ordinary models and streamed geometry

[GPU triangle filtering](../crates/xrack-renderer-wgpu/src/scene3d/render_world/triangles.wgsl) receives the regular vertices of the model, or the leaf clusters that have been selected in the virtual geometry. Each group contains 32 triangles. First, the projection and generation of visible masks are performed, followed by the calculation of stable prefixes. Finally, the ordered indices and indirect rendering parameters are written out. It retains the order of the source triangles, as well as the original material, picking, and lighting. There is no requirement for additional `GpuWorld` registrations for regular applications. The regular model still reads from the persistent resources, while the backend reads page by page, using `GeometryStream` with hierarchical metadata.

- `TrianglePath::Auto` is the default policy. Streaming is done in groups of 32 triangles. When 1,024 groups are reached, they enter the candidate list. The normal model is estimated based on the actual number of vertices. The streaming geometry is estimated by multiplying the number of cluster nodes by the batch capacity. Each submission can contain up to 32,768 groups. The normal model has an additional cache limit of 64 MiB. Each device also needs to meet the limits on storage, indirect rendering, and workgroup resources.
- You can call `Renderer::set_triangle_path` before the first rendering after creating the scene, which is a common strategy for ordinary models. Use `GeometryStream::with_triangle_path` for streaming meshes. Choose `Hardware` to use the existing rendering method. Choose `Hybrid` to skip the scale threshold, while still retaining the compatibility check.
- For ordinary import meshes, only single-material partitions, single instances, and rigid triangles are processed. Objects with custom shaders, skinning, deformation, lighting maps, or special captures use the original path. In the calculation phase, microtriangles that are not explicitly covered are removed from the model. The sample points still use the original material vertex entry.
- With streaming geometry that uses single-sample, double-sided, opaque, and persistent textures, it is possible to directly determine the triangles that fall entirely within a single pixel. The compute shader calculates the barycentric weights and depth, and then uses single-pixel primitives to reuse the original primitive shading and hardware depth testing. Primitives that cross pixel boundaries, are close to the clipping plane, or have uncertain coverage are retained for hardware rasterization. MSAA does not use single-sample coverage for judgment.
- In the same renderer, ordinary models can use the shared depth generated by the streaming batch of `ClusterOcclusion::Viewport`. The test is only conducted when the raster size and depth direction are completely matched, it is a single-sample format, and they are located in the same viewport. The depth is transferred from the streaming batch to the ordinary model, and the ordinary model does not currently write this depth back. When there is no shared depth, the same mesh, instance slot, transformation, projection, clipping range, and sampling settings can reuse the previous GPU index. If the recording fails, the cache will be cleared.
- For the regular model, use `SceneDrawStats::gpu_triangle_batches` to determine the actual number of uses. `gpu_triangle_tests`, `gpu_triangle_reuses`, and `gpu_triangle_depth_tests` represent the batches of recalculations, reuse, and viewport usage. For the streaming batch, use `Statistics::ordered_triangles` and `micro_samples` to check the number of triangles corresponding to the new indices and the number of rasterized samples. The counting is an asynchronous feedback mechanism.
- The regular model directly reads the existing vertex buffers and their 16-bit, 32-bit, or indexless mappings. The device must allow these buffers to be used as read-only memory at the same time. The `gpu_triangle_source_bytes_saved` saves the duplicate source data when filtering the cache, but this cannot be directly regarded as a reduction in the visible memory for the entire frame.
- The default threshold is fixed. When online calibration is required, call `Renderer::set_triangle_calibration(true)` before the first rendering and check the return value. This applies only when `Auto` and supported GPU timestamps are available. Retain the results of the last 16 loads for each of viewport, sampling, motion, lighting, and geometry metrics. Warm-up each valid candidate first, then rotate through six rounds. The strategy switches only after winning at least five rounds and the median value has decreased by 4%. It can be rechecked after 240 similar renderings. The measurement scope includes GPU work per viewport, invalid timestamps, failed recordings, and multi-viewport frames are not included. The strategy is only retained within this renderer.
- For [MLIR calibration](../mlir/docs/FrameProfile.md), independently select the order of forward passes and the shadow receiving shader. When the `tune` mode is enabled, the normal geometry calibration will revert to `false`, preventing interference between the two sets of variables.

### Unified geometry import and budgeting

In [GeometryPolicy](../crates/xrack/src/engine/native/automatic.rs), `vertex_bytes` limits the expanded vertex buffer for each GPU batch, including resident roots and detail pages. The default is 8 MiB. Each vertex takes 112 bytes and each detail page holds 192 vertices. Each batch has its own accounting. Textures, indices, temporary buffers and other batches also count against the device budget.

1. The original mesh can be called via `PreparedMesh::import` in the worker thread. Small meshes are retained directly. Large meshes are cached at the LOD and cluster hierarchy level through `Geometry::compile_streamable`. Streaming supports single surfaces or already baked catalogs. Inputs that do not support multiple surfaces will result in an error.
2. For already baked data, we can first use the `GeometryPolicy::select` read-only metadata, and then use the `PreparedMesh::load` to load the persistent parts. We prioritize using the full precision persistent mode. If that isn't possible, we will choose a cluster hierarchy that can be refined at least once, a paginated stream that can accommodate full detail-level information, and finally, the highest precision persistent mode that can accommodate all data. If even the highest level cannot be used, an error will be returned.
3. Register with `RenderWorld::add_prepared_mesh` in the renderer's thread. Use `CompiledWorld::register_adaptive_geometry` or `register_adaptive_hlod` for the entire batch. The actual selection and capacity will be determined based on the resources. If the batch registration fails, the installed resources will be revoked. The budget is chosen during registration, and the GPU will determine which pages to request later.

```sh
bazel build //benchmarks:city_window
tour="$(bazel info bazel-bin)/benchmarks/city_window"
dir="$(mktemp -d)"
"$tour" --world "$dir/map" --geometry --cook --clusters --cluster-dag
"$tour" --world "$dir/map" --geometry --geometry-kib 1536 --4k --report "$dir/paged"
"$tour" --world "$dir/map" --geometry --geometry-kib 4096 --4k --report "$dir/resident"
```

Compare `automatic_kib`, `vertex_storage`, `reserved_buffers`, and the number of triangles uploaded for details with the actual number of triangles drawn. Reducing the budget may affect the detail coverage and shadow geometry. The speed difference across budgets cannot be directly used as an indicator of acceleration with the same quality level.

### Geometry working sets and motion prediction

`CompiledWorld::register_budgeted_hlod` receives the HLOD resources required for this round. The same resource is only counted once. A buffer is reserved at the highest possible hierarchy level, and any remaining resources from the smaller meshes are allocated to other meshes. The `GeometryPolicy::vertex_bytes` at this entry limits the total number of vertices that can be passed in. The caller can choose the current hierarchy or pass in `hlod.merged().keys().copied()` to cover all hierarchies. When the size of the collection or hierarchy changes, the budget needs to be re-evaluated.

Call `RenderWorld::pool_geometry(&plans, uploads_per_frame)` after the first extraction and before the first draw. Cluster-streamed batches on a device share physical pages and an upload cap per frame. Whole-level streaming and resident objects retain their own settings. Each asset is limited to one shard. Allocations remain fixed throughout a rendered frame. When several observers request the same page, the largest request wins. The next frame allocates by priority and dependencies, granting both pages of a refinement pair together. A single pool is currently limited to one storage binding and 1,500,000 vertices.

`GeometryMotion::sample` uses the camera position and monotonic time under the same world origin, and outputs a predicted displacement that is smoothed and limited by distance. Movements that stop, change abruptly, or occur within 250 milliseconds will clear the motion trend. When switching world origins, `reset()` is called. The result can be passed to `GpuWorld::set_geometry_lookahead`, and zero vectors can be used to disable this feature. The prediction only considers translation. It cannot predict angular changes or sudden turns. The GPU prioritizes requests for refining the actual view cone over prediction requests. Prefetching uses bounded resource caches and existing Tokio worker threads, and objects in the future view will not be drawn in advance.

```sh
# Reuse the map generated in the previous section. Compare the 18 MiB vertex budget for 12 blocks in the same batch
"$tour" --world "$dir/map" --geometry --geometry-kib 1536 --4k --report "$dir/private"
"$tour" --world "$dir/map" --geometry --geometry-total-kib 18432 --4k --report "$dir/shared"
"$tour" --world "$dir/map" --geometry --geometry-total-kib 18432 --lookahead-ms 180 --4k --report "$dir/predict"
python3 -B tools/profiling/city_window.py "$dir/private" "$dir/shared" "$dir/predict"
```

`predicted_reads` counts the pages that are first read into the CPU cache. `predicted_read_hits` counts the number of times such pages are used later for uploading. `predicted_uploads` counts the pages that are pre-written to the GPU. `predicted_hits` counts the number of times they become actual requests during their residency. The same page can correspond to both types of hits. The evaluation also takes into account `fine_upload_bytes`, `evicted`, `unresolved_selected_pct`, and `sampled_triangles_mean`.

On Apple M1 Max, Metal ran the same 16-second route past 96 buildings in 12 middle-distance blocks. Rasterization used single-sample 3840 × 2160, with a 2560 × 1440 window surface. The table gives one run per configuration. Asynchronous GPU visibility statistics exclude 1 second at the beginning and 1 second at the end. Upload totals span the full route. The independent and shared pools used equal numbers of resident roots and physical pages.

| Vertex budget | Details page | Strategies | Average triangle | Proportion of Clusters to Be Refined | Upload the details. MiB | Pre-reading is used for uploading/initiating |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| 9 MiB | 241 | Independent | 6,293 | 91.52% | 28.82 | Off |
| 9 MiB | 241 | Sharing | 9,679 | 84.58% | 54.95 | Off |
| 9 MiB | 241 | Shared and predicted: 180 ms | 9,677 | 84.63% | 54.78 | 1,093 / 3,089 |
| 18 MiB | 678 | Independent | 11,150 | 79.57% | 62.86 | Off |
| 18 MiB | 678 | Sharing | 21,030 | 34.79% | 98.69 | Off |
| 18 MiB | 678 | Shared and predicted: 180 ms | 21,029 | 34.75% | 99.91 | 2,168 / 2,973 |

The actual allocated memory for the 18 MiB file is 17.87 MiB. After sharing, the remaining space can be used for more adjacent blocks. However, the total number of page swaps increases from 2,545 to 4,344. With prediction enabled, only 75 pages are loaded into the GPU in advance, and 30 of these pages become actual memory usage during runtime. The 9 MiB file does not have any remaining GPU slots for prediction purposes. The hit rate of pre-reads does not necessarily reduce overall latency. This feature is currently disabled by default.


### Fixed simulation steps and incremental UI updates

In the fixed-step callback, the Rust host can use `xrack_runtime::current_step_interpolation()` to read the proportion of the current frame accumulated to the next step. Only the last fixed-step return `Some(alpha)`, with the value ranging from 0 to 1 and less than 1. The first few fixed steps in the supplementary frame, as well as the ordinary timers and animation callbacks, return `None`. After the nested dispatch ends, the outer sampling value is restored. The simulation still uses the original step size, and the proportion is only used for calculating the display pose. Do not consider this as an additional simulation update.

Ironwood interpolates once during the final fixed step. Subsequent `FrameAnimation` events still run, but an unchanged sample fraction skips redundant publication. Input and selection changes still update presentation within a simulation step. Pose history follows entity identity. Teleporting, respawning or replacing a model resets interpolation.

For ordinary duplicate rows composed of records, reading the number, length, boolean value, color, or string will subscribe to that field. When reading the entire row, the entire record is still tracked. Cached inline row groups can be shared during updates of unrelated data. Layout reuse will check the row key, subtree measurement input, text settings, and dimensions, applying the current parent transformation and clipping. Content with local transformations, scrolling viewports, or special layout requirements will still be processed according to the original path.

When publishing the list, it is necessary to distinguish between content and identity. Ironwood allows the use of the same interaction list model when selecting objects, current heroes, focused unit types, and formation pages are consistent. The general assignment rules for the list and event routing rules remain unchanged.

### Reusing models and screen-space results across frames

In the fixed-angle battlefield, units continue to move, while interface icons and most objects in the scene remain unchanged. The runtime and the default GPU renderer each check the following types of inputs. There is no need to enable the experimental XRG compiler for these operations.

| Data | Reuse prerequisites and failure modes |
| --- | --- |
| [Model3D projection](../crates/xrack-runtime/src/scene3d/spatial/mod.rs) | For repeated accesses and frozen simple leaf nodes, the built scenarios are saved. Verification of storage identity, parent path, and node name is performed. Each time resources are re-parse, and when there is a hot replacement, it returns to the regular collection process. Animation binding, child nodes, pose observation, and nested scenarios do not use this shortcut. |
| [Instance table](../crates/xrack-renderer-wgpu/src/scene3d/instances/mod.rs) | Mapsable tables start with 128 rows, with 64 rows per group. A maximum of 63 rows can be reserved. Read-only valid prefixes are included in the mapping. The shortened portion that grows back after resizing is written back again. When shared memory mapping is busy, subsequent writes will use an ordered temporary copy. |
| [Interface Atlas](../crates/xrack-renderer-wgpu/src/image/mod.rs) | For small embedded atlases, non-panelled color cutouts, when the width on both sides does not exceed 512 pixels, a maximum of 240 frames can be retained. This is combined with other recent textures within a budget of 32 MiB. Transparent interfaces are still synthesized according to the normal drawing order. |
| [Transparent coloring](../crates/xrack-renderer-wgpu/src/scene3d/pipeline/mod.rs) | The pipeline key determines whether it is allowed to omit the discard of particles. Ordinary opaque triangles without cutting, fade-out, or transparent overlay can use a separate entrance, which helps the GPU to exclude the occluded particles in advance. Custom shading, transparency, masks, particles, etc. continue to use the original entrance. |
| [Shadow atlas](../crates/xrack-renderer-wgpu/src/scene3d/shadow/mod.rs) | When the overall geometry is inconsistent, verify the actual projected objects based on each light source view under the same path and coloring constants. The projection matrix, rendering range, material input, clipping, and related particles or world version must all remain matching. |

[Incremental ambient occlusion](../crates/xrack-renderer-wgpu/src/scene3d/occlusion/incremental.rs) retains a half-resolution version of the previous frame's depth at the GPU level. A viewport of 3840 × 2160 corresponds to a depth of 1920 × 1080. The additional historical depth amounts to approximately 7.91 MiB, along with a small variation bitmap. First, the bit representation of each depth sample is compared, and 16 × 16 blocks with changes in the mask are identified. Since the sampling radius limit is 64 pixels, four blocks are extended outward from each side. Deeps that fall outside the clipping range are detected to handle the areas where objects are visible after leaving the field of view. The affected samples undergo the original AO calculation again, without any cross-frame color mixing or mask readback from the GPU to the CPU.

When the projection parameters, sampling settings, clipping area, output buffer or size change, the first update will cover the entire valid area. When softening is enabled, the depth map is too small or too large, or the device's storage binding capacity is insufficient, the original calculation path will still be used. If the camera moves rapidly causing significant depth changes, additional depth comparisons may offset the benefits of reuse. Setting `XRACK_INCREMENTAL_AO=0` can maintain the same image quality while disabling incremental calculations separately. The evaluation should consider 4K offscreen throughput, window submission, and actual Metal rendering. For specific commands, refer to [Ironwood](../examples/ironwood/README.md).

### Parallel frame acquisition and hybrid culling in game windows

**Metal dispatch**. For macOS games with two frames in progress, the [Native rendering entry point](../crates/xrack-platform-winit/src/application/redraw.rs) checks the remaining capacity in the frame queue first. When the window size is valid and consistent with the surface configuration, the Metal drawable for this frame can be obtained on [Tokio: Blocking Thread Pool](../crates/xrack-platform-winit/src/metal_presentation.rs), allowing the UI thread to prepare the scene, handle animations, and perform layout operations simultaneously. Each window being rendered only requests one drawable. Submission and rendering are still handled by the UI thread, and the upper limit of the frame queue remains unchanged. When the window is recreated, the surface identity is checked, and old size results are discarded before reconfiguring. The single-frame mode maintains synchronization in the acquisition process.

With prefetch enabled, `acquire_us` records how long the UI thread still waits after preparation. The Metal marker `event=acquire` measures the `nextDrawable` call separately. The intervals may overlap. Only drawable presentation feedback establishes presentation time. Synchronous acquisition is the default. Set `XRACK_METAL_PREFETCH=1` before launch to try parallel acquisition in the same binary.

**Some updates involve indirect rendering**. [Mixed visibility](../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/mod.rs) assigns separate vertex regions and indirect rendering parameters to each GPU batch. The main view retains the previous camera matrix, batch description, indirect command template, and instance lines. When the matrix mode, total number of instances, batch, and command layout are all matched, only the batch that contains the changed lines is passed to the compute shader. Colors, transformations, selection flags, etc. are all instance inputs. If nothing changes, the visible instances and indirect rendering parameters are reused. The rest of the batches, which are processed by the CPU, still use the visibility of the current frame.

The first mixed view in a recording may retain history. Additional views use separate temporary outputs. Cancelling a recording invalidates reuse. Instance streams above 4 MiB skip the extra copy of historical vertices. The default policy still requires at least 3,072 GPU candidates. Use `XRACK_XRG_CULL=hybrid` to force an eligible smaller scene through this path and `XRACK_XRG_CULL=off` to compare direct drawing. Both settings work with the default Rust renderer.

### Native renderer pipeline caching and background compilation

The canvas on the same `RenderDevice`, 2D layers, `ShaderEffect`, Scene3D, GpuWorld, and optional XRG are all created through GPU programs using [DevicePrograms](../crates/xrack-painter/src/renderer/programs/mod.rs). The already selected pipelines are used directly by each rendering module. Only new creation requests go through [Device cache](../crates/xrack-painter/src/renderer/programs/native.rs). Objects created through the original wgpu API are not managed.

- Isolate the cache using physical devices. Two separate wgpu Instance can be assigned the same digital ID. For native Metal, Vulkan, and DX12 backends, additional checks are performed to verify the device identity. When the identity cannot be confirmed or when running in a browser, the direct creation method is used.
- WGSL matches based on the complete source code. The fixed Naga shadows are matched according to version and generation parameters. Other dynamic IRs are still handled by wgpu for creation. The graphics and computing pipelines are matched based on module handles, layout, entry points, constant bit patterns, vertex input, rendering targets, sampling, and other complete states. The debugging name does not affect the matching process. Concurrent requests share the same creation process, and failed verifications allow for retries.
- Each device can retain a maximum of 192 WGSLs (with a total source code size of 32 MiB), 64 built-in variant instances, 256 instances of each of the two types of layouts, 512 graphics pipelines, and 256 computing pipelines. The LRU limit only restricts the references of shared cache. The actual memory allocated to the driver objects is managed by the backend. Applications can use `program_cache_stats()` to read information about cumulative hits, creation time, and usage, and use `trim_program_cache()` to release the references held by the cache. The pipelines that are already in use remain valid.
- The cache remains within the process. The snapshot of `program_requests()` holds the module and layout handle of the original device, making it suitable for replaying on the same device. After changing the device, the source code should be resubmitted or the built-in program family should be updated. The driver cache in the descriptor continues to be transmitted.

You can call [Native scheduler](../crates/xrack-renderer-wgpu/src/compilation/mod.rs) when loading a level. The following functions are initiated by the UI thread, and the rendering will automatically capture the results.

```rust
use xrack_renderer_wgpu::{Renderer, compilation::{GameProgram, PipelineRequest, Priority}};

fn prepare_level(renderer: &mut Renderer) -> Result<(), String> {
    renderer.set_gpu_budget(std::time::Duration::from_micros(11_111))?;
    renderer.prepare_game_programs(
        &[GameProgram::Mesh, GameProgram::SunShadowPcf16, GameProgram::AmbientOcclusion],
        Priority::Soon,
    )?;
    renderer.prepare_shader_effect(
        "fn shade(uv: vec2f, frame: vec4f) -> vec4f { return sample_source(uv); }",
        1,
        Priority::Background,
    )?;
    renderer.prepare_program(
        PipelineRequest::compute_wgsl("clear", "@compute @workgroup_size(1) fn main() {}", "main"),
        Priority::Background,
    )?;
    Ok(())
}
```

`PipelineRequest::shader` can be prepared independently for WGSL. `render` and `compute` accept a complete wgpu descriptor with already existing module handles. Subsequent calls to `DevicePrograms` will only succeed if the same descriptor is used. 2D effects use the same `shade` and texture quantities, and the rendering threads are still responsible for input textures and samplers. Scene3D prepares common variants of AO, display transformation, Bloom, depth of field, and mesh in advance based on scene attributes. Other variants can be explicitly submitted before switching scenes. If the rendering is still compiling during the first use, the task may wait, and the pipeline that was missed will still be created as needed.

Each renderer can accommodate up to 128 tasks and 16 MiB of pending source code. Up to two Tokio blocking tasks can be allocated. `Soon` can handle the same amount of pending requests. `poll_programs()` collects results asynchronously and advances the queue. `compilation_stats()` reads snapshots, and `take_compilation_error()` handles the most recent errors. After exiting interactive rendering, the loading cycle periodically calls `drain_preparation()` until `running + queued == 0`, then checks `failed`. When the renderer is released, unstarted work is canceled, and the creation calls in the driver may continue to be completed.

The GPU timestamp covers all 3D viewports from the first to the last one. Geometric calibration and optional XRG experiments take priority in terms of usage. Valid samples are smoothed based on the latest value, with a 25% margin. If a new background task is requested twice in a row, it will be paused. If the usage drops below 80% for three consecutive times, only two tasks are allowed. One task is allowed in the middle range. `Soon` must have at least one execution location. If there is no valid feedback after 16 frames, single-task mode is resumed. After explicitly specifying the budget, the texture upload quota of GpuWorld can be adjusted to one-fourth, half, or all of the hard limit, allowing the first page that meets the hard limit to continue. The dispatch does not modify resolution, shading quality, or physical frame rate. The performance of the entire frame still needs to be checked individually, along with UI, window waiting times, and actual display results.

| Process switch | Function/Effect |
| --- | --- |
| `XRACK_PROGRAM_CACHE=0` | Bypass the device cache and disable the warm-up that depends on it. Keep the local caches of each module intact |
| `XRACK_ASYNC_PROGRAMS=0` | Close the new backend queue, and continue using the synchronously created objects |
| `XRACK_GPU_BUDGET_US=11111` | Enable continuous sampling and texture upload settings. By default, sampling is only performed when there is compilation work. Refer to budget 11,111 microseconds |
| `XRACK_OVERLAY_PREWARM=0` | Independent warm-up for the original atlas and masks in the canvas |

Use the following commands to reproduce the GPU stress test. Uncomment the three options at the end to test the scenario cost separately. Replace the budget with `4000` to check whether the scheduler can prioritize processing of programs that are about to be used when the budget is exceeded. After the test, report the results of the last frame and the state after the loading queue is emptied. The latter is not included in the FPS calculation.

```sh
bazel run //benchmarks:world_gpu_bench -- --actors 100000 --frames 60 --completion \
  --unique-poses --uhd --lod --mixed-lod --distant --materials --pbr --particles 16384 \
  --warm-programs --compile-variants 32 --gpu-budget-us 11111
```

### Cross-process warm-up and Vulkan pipeline archives

The application can point `XRACK_PIPELINE_CACHE_DIR` to a dedicated writable directory. The renderer records the list of built-in programs that are actually requested during this rendering process, as well as their order of first request. At the end of the process, atomic updates to the JSON file are performed. The `renderer.save_program_profile()?` can also be called during level switching. The warm-up process starts before constructing the canvas, while the background operations still follow the GPU budget. The actual priority of tasks can be increased. `compilation_stats().restored` records the number of tasks scheduled from the last run. Successes, failures, and cache hits are counted separately. The application name, adapter, driver information, and version are all used to categorize the records. If the format version does not match, or if the program or file is unknown or duplicate, or if the file size exceeds 2 KiB, the record starts from scratch. Only built-in programs that are known can be recreated. Files that do not contain user shaders, device handles, or executable code are not allowed. Requests triggered by warm-up will not be recorded in the next round.

Metal uses the aforementioned warm-up records and system-driven cache. wgpu 30 can also export the driver binary on Vulkan devices that support `PIPELINE_CACHE`. Before constructing the renderer, the host calls [`RenderDevice::attach_vulkan_archive`](../crates/xrack-renderer-wgpu/src/compilation/archive.rs), retaining the returned archive object. Any subsequent graphics and compute pipelines that do not explicitly specify other driver caches will share this cache. `archive.save()` is called outside the frame loop when the loading is complete or the process exits. Other backends return `Ok(None)`.

This interface is `unsafe`. The host must ensure that the directory is private. Existing binary files can only come from the wgpu data stored in this interface. Downloadable resources, mod directory, or untrusted shared directories cannot be used. Each adapter has its own archive. A checkpoint is published through a temporary file with a 64 MiB payload limit. The current header records the version, length and CRC. These fields detect corruption. The host must establish the source of the data. The normal warm-up directory will not trigger the import of driver binaries.

### Preparing a native Windows title

On Windows x64, `XRACK_WINDOWS_FRAME_THREADS=performance` requests the
highest available [CPU set efficiency class](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-system_cpu_set_information)
for the window thread and the render worker when used. Set this before
opening the window. Enable `XRACK_GPU_CAPABILITIES=1` to check the selected
set counts. `XRACK_WINDOWS_FRAME_THREADS=system` is the default.

The [thread selection](../crates/xrack-renderer-wgpu/src/frame_threads.rs)
respects existing CPU set assignments and the process affinity mask.
It leaves scheduling unchanged on homogeneous systems, multiple processor
groups or missing APIs. The main thread returns to its previous policy
when the event loop exits. The render worker owns its selection for its
lifetime. Compare P95 and P99 frame times and the slowest full second
on the target system before choosing a profile.

An application can create one `xrack::platform::WindowWarmup` on the UI thread before opening the first desktop window. Retain it in the title controller. Pass a stable application identifier to `new`. The Windows host associates it with the next newly requested desktop device, attaches its Vulkan archive before creating the first renderer and starts one preparation worker. Other windows on that device share the in-memory program cache.

The application owns the ordered shot list. Call `poll(index, last, factory)` for a one-based index on each title update until it returns `Ok(true)`. The factory runs on the worker once per batch and returns a fresh component and a closure to select a shot. A weak handle made **inside** the factory can update that component. Never bind the worker view to player state, audio, saves or the interactive window. Choose preview dimensions in the scene and include any required full-size variants. The offscreen target is 320 × 180 at scale 0.25. A receipt means the detached view has submitted its draw. It does not measure display FPS or guarantee that future material variants are cached.

Use `cancel()` when leaving the title or changing settings. The caller discards the old reply without waiting for the driver. A new batch starts at 1. Stop polling on error and allow normal on-demand drawing. A slow compile can still delay a foreground draw requesting that exact pipeline. The worker shares a GPU device with the native window. The renderer's presentation handoff remains independent of this loading worker.

The binary cache is local to the Windows user under `LocalAppData/XRack/Vulkan-v2`. Its subdirectory depends on the application identifier, vendor, adapter and driver. Do not distribute or import these files. `XRACK_VULKAN_CACHE=0` disables this archive for diagnostics. `XRACK_WARMUP_TRACE=1` reports per-shot elapsed time, restored byte count and write size. Restored bytes measure input to the driver, not a hit rate. The worker checkpoints after the final shot and again at shutdown so later gameplay can contribute additional pipelines. Closing a window may wait for an outstanding driver call.

Each checkpoint reports whether it stored new bytes or found the same length and CRC. If the driver merges an old archive with new programs and exceeds 64 MiB before the first successful checkpoint, the writer atomically publishes an empty envelope. The next launch starts with a fresh cache. If later gameplay crosses the limit, the writer retains the title checkpoint. A working set that exceeds the limit even on a fresh launch needs a smaller warm-up workload or separate application namespaces. The archive never sends truncated binaries to Vulkan. Writers use a nonblocking file lock and check the loaded header before replacing the archive.

### Streaming into the active device cache on Windows

The primary Windows desktop renderer registered with `WindowWarmup` also uses bounded background uploads for explicit `preload-meshes`, `preload-model` and `preload-textures` requests. Native embedders on Windows can opt in with `Renderer::set_streaming_uploads(true)` before starting a sequence of frames. Other renderers keep the existing frame-limited path.

The scene chooses an ordered list of sources. Use stable identifiers and change lists at room boundaries, changes of intent or a discrete navigation milestone. The renderer shares two asset workers and an estimated 48 MiB admission budget between the geometry and image queues. A larger source reserves the entire allowance and runs on its own. This budget covers outstanding jobs, not total VRAM or all driver allocations. A preload with a live ticket keeps requesting redraw until the owner can publish the result.

For an imported triangle mesh, a worker builds immutable vertex, index and applicable deformation buffers. It does not modify the owning renderer, evaluate animation or bind scene captures. The owner adopts buffers with the same vertex-stream identity and raster parameters used by the normal draw path. For a 2D image, a worker prepares the requested color encoding and mip levels and submits texture writes on the same device queue. The owner adopts those views only if a foreground draw has not populated the image entry. Procedural primitives, mutable model blends, expanded points and lines, cubemaps, volumes, other texture variants and material binding use the normal path.

Replacing a list retires its tickets. Late results cannot publish readiness for another list. Rendering a visible asset never waits for a speculative ticket. On a miss it can still incur the regular synchronous cost. The renderer retains the normal resource lifetimes after adoption. The preload mechanism does not evict resources in active use or change the image quality. Read `preload-ready` as completion of the current explicit upload requests, not a guarantee that future shaders are warm or a frame is visible.

Use `XRACK_STREAM_UPLOADS=0` for a same-build desktop comparison. `XRACK_STREAM_TRACE=1` logs the resource kind, estimated admission bytes, worker CPU elapsed time and whether the ticket accepted the result. This last signal precedes owner adoption and is not a GPU fence.

### Line of sight and terrain height

The `Grid::height_line` moves forward one step along the principal axis each time, and the integer remainder of the secondary axis is retained. The starting position includes the empty spaces at both ends. Coordinate rounding, obstacle detection order, and height interpolation are consistent with direct calculations for each sampling point. When the coordinates exceed the boundary, the last row is missing, or the sampled height is invalid, it is treated as a blocked state.

### Incremental scene updates

`SceneRows::update_changed` accepts sparse updates that increase in index order when the entity list and order are stable. All samples must be processed before the corresponding row is written. Therefore, the sampling function reads from the last complete snapshot. The row keys remain unchanged, and each row continues to be updated according to the field notification mechanism for dependent entities. The edited version of the entire model can be added only once per batch. No notifications are given if there is no actual change. Changes to entities, their order, or sorting are still handled by `update` for reconciliation purposes.

`Node::set_properties` processes attributes in the order of their source. For shared snapshots, scalar, string, and 3D transformations that occur before the actual change will not trigger replication. 3D transformations are sorted based on floating-point values. Models, textures, resource handles, etc., still replace the underlying data. Direct writes to the attribute table still follow a conservative invalidation path.

The mounted viewport only retains the local pose samples used in the previous frame. There are a maximum of 256 groups, totaling 4,096 mesh placement items. The real-time resources are still parsed each time. The exact bits of the skeleton object, clip objects, sampling time, instance range, and pose requirements must be the same. World transformation, picking, and parent-child relationships are still calculated based on the current frame. Bone coverage, hierarchical animation, additional cameras or lights, and deformation weights all continue to be evaluated independently. When resources are reloaded or the viewport is unloaded, old poses will not be applied to new assets.

For the shared dual-light source traversal, first select the 32-bit mask that contains the next light source. Then find the least significant bit. The light sources will not be rearranged, and the shadow sampling will not be changed. HDR synthesis uses the same binding as the input texture view, pipeline, and settings. The content of the input texture is still read by the GPU per frame. Paths without tone mapping can retain two sets of alternating view bindings of the same size. When the size changes, the old binding will be released.

### Mixed visibility and indirect drawing

Batch instances can simultaneously include GPU culling and regular rendering. Each viewport maintains two types of visibility description tables: long and short. The main viewport reuses the existing GPU storage, only uploading the interval between the initial and final descriptions that have changed. The number of instances allocated is determined by the number of valid descriptions for this operation. The end of the old table will not be included in this rendering. When the clipping matrix changes, all instances are rechecked. Additional viewports use independent resources.

Inspect `visibility_run_allocations`, `visibility_run_updates` and `gpu_visibility_binding_hits` in `SceneDrawStats` for allocations, partial updates and binding reuse respectively. Small instance sets can still use direct draws. Indirect drawing works independently of the optional MLIR optimization.

### Game window scheduling from presentation feedback

In macOS, for dual-frame and unlimited-frame game windows with Metal rendering enabled, and when the window size is stable, one frame can be prepared in advance. When both GPU submissions are not completed, the UI thread will first update the animation and scene, and then check the capacity of the drawable again before taking it. If there is still no space available, the event loop will wait for the completion notification. When the process resumes, the frame callback result will be reused, and the scene update will be checked. The third drawable will not be retained. The behavior of waiting and preparing in advance can be resumed using `XRACK_GAME_PREPARE_AHEAD=0`.

For dual-frame and unlimited-frame game windows, frame preemption is performed by default under the pressure of frame fetching. If there is a consecutive wait of at least 0.7 milliseconds, or a single wait of 4 milliseconds, the subsequent frames that need to be fetched can be obtained asynchronously during the preparation phase. After a single long wait, 12 fetches less than 0.25 milliseconds each can be used to exit the preemption. The wait is reset after at least 100 milliseconds. If there is a frame fetching pressure and both GPU slots are occupied, one request will be registered first. When the next GPU completes the notification to release the slot, the work can be delivered to the Tokio blocking thread pool, allowing parallel processing with the remaining CPU resources of the current frame. Capacity will be rechecked during the interleaved process of registration and completion notifications. The same request can be initiated at most once. Old tasks will be canceled if the window exits or the queue times out.

When the prefetch is completed and the UI is ready, the results can be retrieved directly and non-blockingly. If the UI is ready first, the window will return to the event loop. Tokio worker threads notify the corresponding window, and the window checks the task identity, surface, and size during the next frame drawing request, reusing the results of previous frame callbacks. Late notifications will not wake up the next frame retrieval request. Windows that are not activated for prefetching, encounter difficulties for the first time, or do not support native Metal rendering may still wait synchronously.

The default dispatch follows the estimated cycle of the presentation, and only wakes up on time when a deep display queue persists. Fixed frame rates and single-frame queues continue to follow the existing dispatch rules. `XRACK_GAME_PIPELINE=auto` disables the wake-up bias compensation but retains feedback. `XRACK_GAME_PIPELINE=off` disables automatic prefetching and feedback scheduling, but still allows for early preparation.

- After the actual display confirmation is stable, the next animation wake-up is delayed only if the latency from submission to display is still high. The slight deviation in the wake-up is carried over from the previous period to avoid cumulative timer jitter. The pause in the delay after missing a frame is re-estimated after continuous frequency changes. The waiting process retains the native event handling and user input.
- Directly measure `nextDrawable`. When frame fetching waits continuously, use Tokio for prefetching to allow the UI to prepare animations and layouts simultaneously. After a short wait accumulates, return to synchronous frame fetching. Only one prefetch request can occur per window at a time. When the window size changes, release the old result first. If multiple clocks overlap, avoid adding the remaining wait time of the UI to the time required for frame fetching.

Explicitly setting `XRACK_ADAPTIVE_PACING=0` or `XRACK_METAL_PREFETCH=0` can respectively disable the feedback rate limit and prefetching. Setting the latter to `1` will enforce prefetching for windows that meet certain conditions. For details on the sampling field and GPU timestamp, see [Frame performance analysis](testing/profiling.md#frame-profiling).

### Viewport outputs, temporal reconstruction and tiled rendering

The default path follows the grid size, sampling, and HDR pipeline specified in the scenario. The following native experiments are selected before the process starts, and all retain the existing display output size and UI logical coordinates. The performance of different modes needs to be compared with the image error.

| switch | Purpose |
| --- | --- |
| `XRACK_TILE_RESOLVE=1` | Viewport that meet the conditions are directly written into the sRGB color profile. Utilize hardware multi-sampling for processing to avoid intermediate HDR images and independent display conversions |
| `XRACK_RENDER_SCALE=75` | Draw the 3D model with a scale of 75% of the input size per axis. The GPU will rescale the model back to the original size. The fixed values range from 50 to 99, in integer percentages |
| `XRACK_RENDER_SCALE=auto` | Starting from 100%, the value can be adjusted between 65% and 100%, based on the GPU rendering time and available display capabilities. If timestamp support is not available, the size should be maintained as it is |
| `XRACK_SCALE_TARGET_US=10000` | Automatic GPU rendering time budget, default is 10 ms, ranging from 1,000 to 100,000 microseconds. This is independent of the background compilation budget and the maximum frame rate |
| `XRACK_WIDE_CULL=0` | Restore the long batch that was culled to a workgroup of 32 threads, facilitating comparison with the 128-threaded configuration |

In **Image quality configuration**, the host can switch between renderers using [`RenderQuality`](../crates/xrack-renderer-wgpu/src/quality.rs). The native game window provides `run_game_window_with_quality(component, options, profile, Some(RenderQuality::Balanced))`. The offscreen host can call `renderer.set_render_quality(RenderQuality::Quality)` before rendering. Switching between modes will reset the low-resolution images, motion history, and dynamic budget feedback. Repeating the same mode setting will not reset these values. When there is no host override, the startup configuration is selected in the order of `XRACK_RENDER_QUALITY`, `XRACK_RENDER_SCALE`, and native.

| gear | 3D axis ratio | Scene input at 3840×2160 resolution | Historical sampling |
| --- | ---: | --- | --- |
| `native` | 100% | 3840×2160 | Keep the original settings of the scenario |
| `quality` | 85% | 3264×1836 | Object movement, surface ID, and depth |
| `balanced` | 75% | 2880×1620 | Object movement, surface ID, and depth |
| `performance` | 60% | 2304×1296 | Camera reprojection and color clipping |
| `auto` | 65%–100% | 2496×1404 to 3840×2160 | Use the camera for refocusing during downshifting |
| Numbers, such as `75` | 50%–99% | 2880×1620 | Retain the original camera projection |

After reducing the proportion per axis, the number of pixels changes proportionally to the square of the proportion. A 75% scene requires processing approximately 56.25% of the original grid pixels. Independent shadow maps, animations, compositing, and UI still incur their own overhead. The automatic mode does not change the game simulation step size, skip rendering frames, or actively remove scene objects. The original culling and detail hierarchy rules still apply.

**On-chip accessories and display conversion**, [Viewport Rendering](../crates/xrack-renderer-wgpu/src/scene3d/mod.rs) reuse the existing temporary MSAA attachments and discard strategies. Direct sRGB optimization allows for neutral display transformations without the need for subsequent HDR reading, additional color adjustment, transparent blending, and custom postprocessing. Ordinary HDR is first encoded using high-precision spatial averaging. The direct mode may limit the brightness of each sample, especially affecting high-contrast outlines. Whether hardware uses on-chip storage is determined by the backend. This option does not guarantee pixel-per-pixel consistency of the image.

**Temporal reconstruction** runs for each eligible opaque viewport of at least 1280 × 720. The [reconstruction code](../crates/xrack-renderer-wgpu/src/scene3d/reconstruct.rs) keeps two linear color targets, jitter state and optional motion history per view. It exchanges targets only after a successful submission. Entries are keyed by scene generation, path, row scope, viewport ID and capture name. A missing view retires its history and a failed submission invalidates all pending histories. Live color and motion targets count toward viewport memory. Existing temporal sampling, retained output and incompatible effects retain their own rendering paths. The native upscaler can splice one vendor command sequence per frame. Remaining eligible views use portable reconstruction. A change of backend resets history for that view.

Two-phase jitter coordination with historical re-projection. The view identity, historical versions, dimensions, and clipping must be consistent. Camera switching, projection changes, and submission failures can make the historical data invalid. The camera mode only reuses the history when there is a similar projection or small orthogonal translation. The object mode reuses [Motion Vector Channel](../crates/xrack-renderer-wgpu/src/scene3d/motion.rs), recording the surface identity and logarithmic eye space depth of the current and previous frames at the input resolution. After re-projection, the corresponding relationships between objects and depth are checked based on four adjacent samples. The results are mixed using effective coverage weights, and finally, the current neighborhood limits the historical color. If there is no valid ID, transparent coverage, inconsistent depth, or missing historical data, the current frame is used directly. Additional motion channels increase memory and GPU overhead.

Automatic resolution gives each eligible view a separate GPU feedback controller. With one measured viewport, the controller uses the full frame including UI. With several, it measures the first-to-last GPU timestamp for each view, excludes shared UI and divides the target equally among automatic views. Fixed presets do not request feedback. Truncated readings and stale results do not change quality. Slow display refresh alone does not reduce resolution.

Frame-cache pressure first retires idle scratch targets and retained layers. If the renderer is still over budget after submission, it discards secondary reconstruction histories before the primary history. Among secondary views it discards automatic histories before fixed presets. A retired view starts cold on its next draw. A recording in progress keeps all of its targets.

When the **Permanent visibility data** camera moves, the batch description, parameter buffer, and binding of the same instance stream are reused for native indirect rendering. When the camera changes, only 80 bytes of query parameters need to be updated in the order of command encoding. Other viewports use a separate workspace to avoid overlapping unsubmitted rendering. When the model or binding buffer changes, it is re-matched, and the cache becomes invalid when the upload is canceled. The mixed culling uses the same camera parameter update method.

For **Mixed culling**, the long batch of [compute shader](../crates/xrack-renderer-wgpu/src/scene3d/instances/visibility.wgsl) generates an ordered compressed offset using four 32-bit masks, retaining the reverse arrangement of offscreen projectors. When the device limit is insufficient, 32 threads are used to achieve this. Only the parameters and bindings that are resident in the first viewport can be reused. Additional viewports use independent outputs. The cache keys override the sources, outputs, cameras, indirect parameters, and batch table buffers. Changes to the projection shadow strategy can also cause the visibility cache to become invalid. The original scene scale threshold is retained, and small scenes can be forced for comparison using `XRACK_XRG_CULL=hybrid`.

### Lighting, compositing and submission at native resolution

The following options do not adjust the scene input size. During comparison, Ironwood's `--quality native` is explicitly used, and `XRACK_TILE_RESOLVE` is not enabled. When controlling variables, we check the actual pixels, the overhead after emptying the queue, and the actual display time.

| Process options | Behavior |
| --- | --- |
| `XRACK_LIGHT_GRID=dense` | By default, if the 33rd light is visible and there are directional lights among the first 32 lights, the 960-grid character mask will continue to be used. For other quantities, the original layout will be retained |
| `XRACK_LIGHT_GRID=legacy` | The original world space Forward+ partition, with 17–32 lights using 960 cells, and 33–64 lights using 480 cells |
| `XRACK_LIGHT_TAIL=0` | The traversal optimization for the Naga variant with single projection shadows, where the 33rd light is turned off. The original sampling position and PCF quantity are retained |
| `XRACK_LIGHT_PAIR=0` | The double-word mask traversal for the variant with shadows in the projection of a single projection when the number of light sources is 33–64. The dedicated path for the 33rd light source is given priority, and the order of light sources, sampling, and shadow quality remain unchanged |
| `XRACK_LIGHT_FALLOFF=generic` | For convenience, use the complete lighting attenuation formula. By default, for local lights in the full viewport, use the standard inverse square attenuation formula. In this case, simply use the square of the distance as the denominator, eliminating the need for additional square roots. Use the complete formula for custom coefficients and non-finite distances |
| `XRACK_UI_BIND_CACHE=0` | Disable the cross-frame reuse UI bind group, still share within the frame |
| `XRACK_VIEW_IMAGE=0` | Reuse the common UI element program for the significantly pre-multiplied images |
| `XRACK_WINDOW_RESOLVE=0` | Disable direct resolve in compatible offscreen queues and native Vulkan or Direct3D 12 game windows |
| `XRACK_LIGHT_GRID=packed` | The CPU calculates the intersection of conservative spheres, and high-level masks are packaged based on the actual number of light sources |
| `XRACK_LIGHT_GRID=gpu` | In the real-time lighting path that supports calculations, the GPU generates masks and copies them back to the same lighting uniform in an orderly manner. This process is used when there are static elements, devices that do not support it, or when culling is disabled |
| `XRACK_PAINT_PREWARM=0` | Close the newly added regular brush and concave polygon template states. Keep the original atlas and mask warm-up |
| `XRACK_ATLAS_QUADS=0` | Disable the new four-vertex band, allowing each set instance to use six vertices |
| `XRACK_HDR_AREA_FUSION=1` | Combine overscan area filtering and neutral HDR to sRGB conversion in eligible Metal viewports |
| `XRACK_GAME_PIPELINE=deadline` | Default policy for unlimited frames and dual-frame windows, requesting wake-up slightly earlier based on the deviation of recent scheduled awakenings |
| `XRACK_XRG_SUBMISSION=live-rust` or `live-mlir` | Only experiment with the XRG renderer for reading, choose Rust or available MLIR dispatch for the same submission |

For **Light No. 33** and [Lighting upload](../crates/xrack-renderer-wgpu/src/scene3d/lighting/mod.rs), we first confirm that the directional light is definitely in the space candidate of each cell. In the original mask, its bits can store the coverage status of the 33th light. The borrowed bits are recorded using negative quadratic powers. During decoding, we first restore the directional light, and then separately restore the higher bits. The light source number, scope check, iteration order, and shadow slots are not rearranged. When there are no available bits to borrow or when the compact partition is turned off, the original layout is used. When using `packed` or `gpu`, the original high-bit packaging logic still takes effect. The single projection lighting program directly checks the unique high-bit when there are 33 lights, without traversing empty words.

For **Canvas and output**, a maximum of 256 bind groups from the previous round can be retained. When multiple bind groups are used, it is necessary to check the texture IDs and sampling parameters of the main image, font image, and crop mask. When releasing or reallocating images, the corresponding bind groups are cleared. When the uniform buffer is expanded, all bind groups need to be recreated. The rules for image transformation, mixing, cropping, and sampling remain unchanged. For large images that meet the criteria, the pixel program omits the irrelevant brush branches.

The first large, opaque, pixel-aligned 3D viewport can resolve directly to an RGBA8 target configured with an sRGB view. Eligible targets include renderer-owned Metal, Vulkan and Direct3D 12 offscreen queues and compatible Vulkan or Direct3D 12 game surfaces. Arbitrary host textures and native Metal drawables keep their existing paths. Maintain the HDR intermediate precision and 4× MSAA rendering order. The canvas is then loaded with the same attachment, eliminating the need for a complete scene texture synthesis. Other targets, scaling, previously drawn views, semi-transparent views, non-full-screen clipping, feedback, or views that need to be retained continue to use independent textures. Use `direct_underlays` to determine whether it is a hit. The offscreen saved textures should not be included in the scaling window.

**Partitioned lighting** and [Layout and compute shader](../crates/xrack-renderer-wgpu/src/scene3d/lighting/bins.rs) retain the original uniform size. The first 32 lights use an index mask with one character per cell, while the valid bits of the remaining lights are arranged consecutively by cell. Lights 33–34, 35–36, 37–40, and 41–48 use 900, 810, 768, and 624 cells respectively. Larger light sources continue to follow the original layout. When different cells share an overflow character, the GPU performs atomic or bitwise operations on non-overlapping bits. Surface, fog, and particle effects follow the same decoding rules, iterating through the original light source IDs. This method does not limit the number of scene lights. The number of partitions can be checked using `XRACK_VIEWPORT_TRACE=1`, and the actual distribution can be verified using `XRACK_DRAW_TRACE=1`. The GPU mode adds an additional step of calculation and buffer copying, which is necessary for small scenes or when there are few changes in lighting.

**Pipeline and synthesis**: Reuse the warm-up of the conventional brush shader for actual rendering, with consideration given to the number of loops, edges, and coverage states in the constructor. Prepare vertex entries for both canvas and image targets for window formats and RGBA8 auxiliary attachments, to avoid temporarily compiling the entire pipeline during the first rendering of auxiliary layers. The warm-up is executed by existing Tokio tasks, and can still be created on demand when needed. Counters are differentiated between rendering threads and background tasks based on the calling thread. Creation timing is included within the request time. Transparent atlas instances are still created in the original rendering order. Vertex shaders carefully limit quadrilaterals outside the soft clipping boundary, and the shader calculates the actual coverage based on the pixel center. HDR fusion is only used when oversampling is performed and there are no other readers in the intermediate texture. The original path is still used for historical rendering, subsequent color adjustments, explicit effects, ordinary MSAA, and other backends. The direct sRGB option cannot be considered a lossless alternative due to its limitations.

For **Dispatch and performance feedback** and [Frame-level XRG submission plan](../crates/xrack-renderer-wgpu/src/frame/submission.rs), the stage dependencies of the official renderer include upload, rounded corners, source of transparent atlas, synthesis, scene, coverage rate, canvas, transmission, and readback. Empty stages continue to pass the dependencies. Verify that each stage appears exactly once and is located after all predecessors. If the compilation fails or the backend is missing, the original order will be used. Adjustments are only allowed within the same submission, and cannot cross the encoder that has already been submitted. A maximum of 32 plans can be cached based on the actual set of stages. The regular renderer does not link with MLIR.

When `XRACK_XRG_VIEW=tune` is enabled, the experiment dispatch will include the submitted phase collection in the frame signature. Candidates will be evaluated based on the overall span of the 3D and UI intervals. It is not possible to directly add overlapping durations. The readback for diagnosis will not generate new performance types. Use the same `XRACK_XRG_PROFILE_CACHE` and `XRACK_XRG_SUBMISSION`, and use `XRACK_XRG_VIEW=auto` to restore the stable selection. The cache only contains policy numbers and timing information. Executable code is not saved. Different partition modes, set implementations, and dispatch backends use separate cache keys. The default path remains native in daily use. Enabling or disabling the above candidates requires pixel and performance optimization.

### Canvas drawing and layer dependencies

[Canvas Scheduler](../crates/xrack-painter/src/renderer/wgpu/layers.rs) checks for a canvas with at least 1,048,576 pixels, where the submission of slices is not enabled in wgpu. Within a safe range, record offscreen layers first, and then composite the screen content in the original order. The drawing order within each target remains unchanged. This step is performed before generating vertex fan indices, template states, and dynamic offsets. It is also used in the regular Rust path.

- Dependency is checked based on the underlying texture. Different image IDs may refer to the same texture. Screen commands that read color maps, font styles, or crop masks can prevent subsequent writes to the same resource from happening in advance.
- The order of the screen's own alias, external textures, unparseable textures, filters, background blur, and the command stream that indicates no return to the screen remains unchanged. The original commands are also preserved when there are no switches to be omitted.
- `XRACK_LAYER_SCHEDULE=0` can be used for individual rollback. Use `XRACK_VIEWPORT_TRACE=1` to view the dispatch segments, and use the GPU timestamp to confirm the actual counts of `UI canvas` and `UI offscreen layer`. The saving and restoration of the full screen in RGBA8 format in 4K involves 63.3 MiB of logical color data. The physical bandwidth is also affected by cache, compression, and backend behavior.

### Hierarchical depth reduction and GPU scheduling

**Drawing command.** and [Indirect drawing table](../crates/xrack-renderer-wgpu/src/scene3d/render_world/draws.rs) are responsible for addressing commands related to model components, LOD levels, mesh clusters, and shadows. Regular rigid bodies and mixed scenes share the same allocation and reuse logic. For single components, the number of vertices or indices and their starting positions are stored in two empty positions in the bounding box description. Two culling cores share `write_parts`, directly generating five command words. Single-component streams do not require additional parameter templates for uploading. Multiple components retain a static geometry range table, and the GPU updates the instance count of each component. Multiple world drawing commands that are continuous and without padding can be submitted at once. Records with aligned padding are submitted one by one at the actual step size. Other views use separate tables to avoid overwriting previous commands when subsequent views are recorded.

For **Cross-frame playback.**, when dealing with ordinary opaque materials and meeting pipeline and resource constraints, it is possible to record both direct and indirect rendering in the same Render Bundle. When the camera changes, the visibility needs to be recalculated. However, the same parameter buffers, offsets, instance streams, materials, depth formats, and bind groups can reuse the rendering commands. High-cost command observations, rendering for animation deformation, additional texture capture, shadows, and environmental light occlusion still retain their original conditions. The actual number of instances for indirect rendering is handled on the GPU, and the analyzer synchronizes the readback result with the completion count.

**Hi-Z.**: When depth occlusion is enabled in the GPU world, [Deep Reduction Kernel](../crates/xrack-renderer-wgpu/src/scene3d/world/hiz.wgsl) uses a 8 × 8 workgroup. Each thread generates a pair of nearest and farthest depths from the 2 × 2 input. These depths are then merged in the workgroup shared memory. After a maximum of four levels, cross-workgroup communication is required, and the dispatch ends at this point. The complete result is written out at each level, with odd edges and cleared pixels retained. The occlusion is still determined by the depth of the current frame. This optimization does not automatically enable occlusion culling, nor does it convert a regular SceneView3D into a mesh cluster scene.

Optional [Optimization of the XRG filter chain](../mlir/lib/Dialect/XRG/Transforms/FilterChains.cc) identification depth interval reduction. Rust constructs dependency relationships through type-based builders, declaring all intermediate layers as outputs. The ordinary image filter still requires intermediate versions to be private. The depth kernel retains all intermediate results, allowing them to be read by other stages. At compile time, dependencies are grouped by adjacent dependencies, kernel type, and fourth-level limit. Rust verifies the returned plan and generates a parameter table for it. The runtime uses the same set of GPU kernels. Experiments with enabled `--define=xrg_live=true` can set `XRACK_XRG=live-mlir` and pass through `XRACK_XRG_DUMP=1` to verify the plan. The default target does not link MLIR.

| Configuration | Behavior |
| --- | --- |
| `XRACK_HIZ_REDUCTION=split` | Step-by-step reduction, as a comparison between correctness and time consumption |
| `XRACK_HIZ_REDUCTION=tiled` | Default block reduction, with 12 levels of merging at 4K down to 3 dispatch levels |
| `XRACK_HIZ_REDUCTION=auto` | Collect the GPU time required for adjusting the current pyramid blocks and performing step-by-step reduction. Re-select the configuration after changes in size or depth requirements |
| `XRACK_INCREMENTAL_AO=auto` | Compare the incremental and full data AO in the view that meet the incremental conditions. After the full data is calculated, re-enter the incremental mode. The first frame after reconstruction of the history is not included in the incremental samples |

Both automatic modes share [Timestamp sampling](../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/profile.rs). Each path is warmed up first, and then six pairs of real renders are measured in sequence. The switch occurs only when at least five pairs are faster and the median time consumption decreases by at least 5%. After that, the evaluation is performed after 240 calls. Existing viewport timestamps are prioritized for reuse. Otherwise, asynchronous reading of dedicated query buffers is used. If no timestamp support is available, the default path is used. Missing, invalid, or timed-out samples are not counted as successful. The decision is only for the current stage, and the overall performance of the frame still needs to be verified with a replay without instrumentation.

#### 4K depth pyramid comparison

The first round was run on Apple M1 Max and Metal. The `world_gpu_bench` included 4,096 characters and a foreground occlusion. Mesh clusters and Hi-Z were enabled, with a fixed resolution of 3840 × 2160. After warm-up for 16 frames, 80 frames were recorded. Each frame was waited until the GPU completed processing. The four strategies had identical RGBA summaries across 5 readback frames, and the last frame rejected 5,956 mesh clusters.

| Reduction strategies | Dispatch per frame | Close the entire frame of the timestamp FPS | Enable timestamp for entire frames in FPS | Reduction in GPU time |
| --- | ---: | ---: | ---: | ---: |
| step by step | 12 | 161.65 | 153.83 | 0.230 ms |
| Rust Fragmentation | 3 | 169.27 | 154.10 | 0.282 ms |
| Automatic selection | After the trial, 3 | Not measured | 159.43 | 0.250 ms |
| MLIR blocks | 3 | Not measured | 167.64 | 0.217 ms |

There are two rounds of dispatch for each policy without timestamps, with the order being step-by-step, block-by-block, block-by-block, and step-by-step. The four rounds of policy diagnosis use the average of the FPS values and the median of the reduction time. The actual `[4, 4, 4]` exported by MLIR is used in Rust block-based systems, sharing the same kernel and dispatch format. There is a significant difference in performance between the two, and the timing differences cannot be attributed to the compiler. The block-based approach reduces the number of dispatch operations recorded by the CPU, with a reduction of approximately 4.7% in throughput. The GPU time did not decrease significantly. This load is counted separately from Ironwood's normal scenarios.

After adding the command to generate single-component results, retesting was performed in the final program using the same sequence. When no timestamp was used, the respective FPS values were 161.38 and 167.57 for individual tasks and block-level tasks, resulting in a 3.8% increase in throughput. With timestamps enabled, the FPS values were 157.48, 162.98, 159.94, and 159.57 for individual tasks, Rust block-level tasks, automatic tasks, and MLIR block-level tasks. The average time spent on these tasks on the GPU was 0.224, 0.217, 0.234, and 0.235 ms respectively. The automatic group completed a timestamp decision at each round. The order of Rust and MLIR changed during the two measurements, indicating that this dataset does not prove that one of the compilation backends is faster.

```sh
bazel build //benchmarks:world_gpu_bench
bin="$(bazel info bazel-bin)/benchmarks/world_gpu_bench"
XRACK_HIZ_REDUCTION=split "$bin" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion --no-timing
XRACK_HIZ_REDUCTION=tiled "$bin" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion --no-timing
XRACK_HIZ_REDUCTION=auto "$bin" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion
bazel build --define=xrg_live=true //benchmarks:xrg_world_gpu_bench
XRACK_XRG=live-mlir XRACK_XRG_DUMP=1 "$(bazel info bazel-bin)/benchmarks/xrg_world_gpu_bench" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion
```

### Command replay with animation, shadows and ambient occlusion

Desktop Vulkan and Direct3D 12 renderers on discrete and integrated GPUs keep
uniform buffers in stable slots. Each changed slot receives an ordered staging
copy before the owning view draws. The mesh bundle can then keep its bind groups
across camera and lighting changes. Direct CPU mapping of vertex streams remains
a separate device capability. Set `XRACK_STAGED_BUNDLES=0` before creating the
renderer to compare with the old path. Metal keeps its existing device policy.

For direct lights, a change confined to the ambient color can update just the
first 16 bytes. Before taking this path the renderer checks both the light
sources and the contents of the destination slot. Switching views can put a
different set in that slot. In that case the complete lighting data is checked
again. Inspect `light_header_updates` and `viewport_bundle_hits` as deltas.

[The main color channel in regular scenarios](../crates/xrack-renderer-wgpu/src/scene3d/mod.rs) can create a Render Bundle for opaque rendering with skinning, deformation, dynamic lighting, shadows, and environmental light occlusion. Joint matrices, deformation weights, lighting, and shadow projection are written to the bounded constant buffer pool in the order specified by the frame. Model components that share the same joint pose within a view share the same upload slot. GPU data is still updated when the animation content changes. Additional checks are performed on AO depth to ensure that joint poses and deformation weights are respected, preventing the reuse of old depth results when the same bind group points to a new pose.

Each signature includes the viewport clipping area, attachment format and number of samples, the shading path for receiving shadows, materials and mesh, deformation binding, instance flow and indirect rendering parameters, etc. The shadow atlas may be rotated between two textures, each retaining the corresponding binding and commands. If the signature changes, resources are replaced, or command recording fails, the process will be redone or proceed step by step. Scenes with procedural materials, real-time capture, local reflection probes, additional attachments, or special pipeline states are still subject to the original conditions. Transparent sorting is still processed independently. Direct rendering continues when the device does not support the required buffer update path.

| ability | Direct impact | Applicable boundaries |
| --- | --- | --- |
| In regular scenarios, it’s a Hi-Z connection | Construct a pyramid from the full resolution scene depth pre-rendering, utilizing the GPU world's reduction kernel and dispatch plan. During multi-sampling, all samples are reduced, including the background in the outline areas. | Used for large occlusion triangles that meet certain conditions. Half-resolution AO depths will not be used as a basis for occlusion judgment. Temporary pre-rendering is only used for occlusion determination, and the color channel will still be loaded according to the original depth loading strategy. |
| Cross-channel visibility | The colors share a common visible prefix and indirect parameters with the depth drawing of compatible cameras. When shadows are enabled, the GPU writes the rows outside the camera in reverse order at the end of the same instance interval. | In cases where the entire original batch of objects requires a light source, the prefix and suffix of the depth shadows are read. If the projection range only covers a part of the batch or there is additional data, return to the original row. Projection objects that are not visible to the camera cannot be directly deleted. |
| Material batch | The contiguous opaque triangle regions that use the same material slot, volume transformation, visibility, lighting, and depth rules are merged into the first indirect command. | When importing, the CPU determines whether the scope is compatible. The GPU updates the number of visible instances. The subsequent command offsets are retained. Materials are not rearranged, and no cross-mesh merging occurs. The picking process continues to use the original components. |

Setting `XRACK_SHADED_BUNDLES=0` can disable the additional complex scene playback and the corresponding dynamic constant slots. The default viewport will reuse the existing `depth-prepass`. Setting `XRACK_SCENE_HIZ=1` allows for additional depth pre-rendering for eligible scenes. `XRACK_SCENE_HIZ=0` disables this optimization for regular scenes. Forced pre-rendering increases rendering, bandwidth, and depth optimization costs, and should be considered based on load constraints. MLIR remains optional.

When setting the native window for `XRACK_FRAME_PROFILE_DIR`, `*.render.csv` adds `shaded_candidates`, `shaded_hits`, `animated_hits`, `bundled_draws`, `shared_depth_draws`, `shared_shadow_ranges`, `merged_ranges`, and `depth_pyramids` per frame. The first four items count the use of shadows and AO in the opaque main channel. A window frame may contain multiple viewports, so the general animation playback ratio should be based on the number of occurrences. Recording these counts does not require reading back the instance list from the GPU, nor does it require opening individual drawing observations.

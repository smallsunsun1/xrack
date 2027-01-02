# XRack benchmarks

Run from the repository root. Keep peer implementations, timing harnesses and comparison scripts here. [Regression tests](../tests/) own correctness assertions and can provide shared workloads through [test support](../tests/support/). Running the XRack suites does not require a Qt SDK.

For rich text, use the [frame comparison and regression checks](../docs/testing/rich-text.md#automated-performance-checks). The driver can compare XRack with Qt Quick, check the output with and without scroll replay, or record XRack alone. The regression check compares matched process CPU, UI pass timestamps and memory samples on a single host.

For the CPU cost of editing one label in a window with roughly ten thousand nodes, run `bazel run --config=fast-ui //benchmarks:layout_subtree_benchmark -- 31`. The CSV reports the first frame, median and P95 in nanoseconds after five warm-up edits. The last two columns count calls to fixed text metrics and reused local layouts per edit. The benchmark excludes source construction, GPU drawing and presentation. Append `--unique` after the iteration count to give every unchanged label distinct text of the same length. Run the same harness against both builds and alternate binary order. The 127 and 128 label groups straddle the former local subtree limit.

Run `bazel run -c opt //benchmarks:layout_subtree_benchmark -- 101 --batch-edits` to include the writes, frame preparation, scene index synchronization and one item lookup. Each iteration changes 32 background colors with a retained previous scene. Compare direct writes, repeated child callbacks and a grouped callback on both a wide container and a tree of small groups. The benchmark checks that the previous scene is intact, all 32 changes are recorded and the same layout survives. It reports P50 and P95 after ten warm-up iterations. GPU work and presentation are excluded. macOS CI saves these samples as `node-edits.csv` in the UI performance artifact.

Run `bazel run -c opt //benchmarks:layout_subtree_benchmark -- 101 --item-views` to measure edits with a retained previous scene. The table cases compare 16 and 4096 columns with 10,000 model rows. They check the measurement and paint decisions and verify that the column definitions remain shared. The path cases edit a leaf at depths 8, 32 and 64 and include the cost of releasing the previous snapshot. Times are per update and exclude drawing.

Run `bazel run -c opt //benchmarks:layout_subtree_benchmark -- 151 --incremental`
to time a single retained edit at 128 to 65,536 siblings, anchors, grid
tracks, a transformed group, independent vertex and index updates, and
equal versus changing formula results. The CSV reports nanoseconds per
update after warmup. The geometry cases compare their final layout against
a fresh solve. For the upload and pixel checks run
`bazel test -c opt //benchmarks:traffic_gpu_test //tests:window_damage_test`
with a real adapter.

For per-stage offscreen timings, run
`bazel run --config=fast-ui //benchmarks:frame_regions_bench`.
The three cases move 20 of 800 sprites, move a HUD over a stationary world,
and turn the camera under the same HUD. Each uses 640 × 360 pixels, 24
warmup frames and 120 measured frames. In each JSON record, `ns_p50_p95`
contains pairs of nanoseconds for preparation, encoding and submission,
GPU wait, and total frame time, in that order. Compare the pixel hashes,
cache hits, projection counts and color draws before interpreting timings.
GPU wait includes synchronization. These measurements exclude presentation.
Run `bazel test --config=fast-ui //benchmarks:frame_regions_gpu_test` for
byte comparisons against independent, uncached draws.

Use `--check-work` to run all six cases and check the expected work.
The sparse sprite case refreshes 20 of 800 quads in each measured frame.
Use `--layers` to isolate the three overlapping sprite layers. A different
column of 20 sprites moves in each layer. The first sprite of every group
renews its image binding, so 62 quads are prepared and 2,338 are reused.
Combine `--layers --check-work` to check these counts without rendering 3D.
The report separates `reused_sprites` (CPU preparation) from
`compact_color_quads` (two-corner GPU instances when supported).
`vertex_bytes` reports dynamic vertex uploads, not texture or driver memory.
A changing frame must produce different pixel hashes. Compare hashes only
for identical inputs on the same device, driver and backend.

For a complete game run, use
`bazel run -c opt //benchmarks:lantern_relay_bench -- --uhd`.
It runs the same jump route as the native demo. One full warmup round
precedes three measured rounds. Each sample covers one simulation tick,
layout, encoding and waiting for GPU completion. The output is a 3840 × 2160
offscreen target with a centered 3600 × 2160 playfield. The default without
`--uhd` is 1920 × 1080. `--flat` disables normal and ORM inputs.
`--moonlight` enables the directional light, soft shadows, inertial
animation and the moving lamp's particle trail. The JSON reports
`trail_peak` and `blending_steps` from the warmup run.

The benchmark retains the padded 424 × 424 moving mask as its baseline.
Use `--grid` to test the player's default shared occupancy map or
`--full-mask` for a 960 × 448 visibility map. Compare the same effect
settings in each run. `measured_map_texels` counts actual base-level
repaints during the three measured rounds. For this static map the grid
case checks that none of the five inputs are redrawn after warmup.
Allocation, capture and reuse counters include warmup.
`--capture <directory>` saves four PNGs during warmup only. Pass an
absolute directory to a Bazel run. For an animation review, use
`--sequence <new-directory>` instead. This exports a single run as
`frame-0001.png` through the winning frame at 60 simulation steps per
second. It skips the timing rounds and refuses to replace an existing
directory. Use a separate run to measure performance.

`ns_p50_p95_p99` reports total frame times in nanoseconds.
`stage_ns_p50_p95_p99` reports simulation, preparation, submission and
GPU wait. Optional `--profile` adds exclusive recording times in
`encoding_ns_p50_p95_p99` in the order used by `EncodingSample`
(other, poll, scene, scene submit, UI, encode, queue submit). Compare
profiled runs separately. `over_60hz_budget` counts measured steps above
16.67 ms. Compare identical viewports and drivers. This benchmark excludes
the swapchain and display compositor.

The compiler workflow retains a `render-baseline-<target>` JSONL artifact
on macOS and Linux x64, and on the other runners for explicit hardware GPU
dispatches. The regular Linux job uses software Vulkan. Inspect the recorded
adapter type before comparing runs. Timings on shared hosts are diagnostic.
The work counters and separate pixel tests are regression checks.

Pass `--direct` to measure inline views with a moving HUD and then a moving
camera. The JSON includes the number of inline renders and retained hits.
For a real Metal window, the following benchmark exits after 180 animation
callbacks. Add `--moving` to orbit the camera.

```sh
bazel build --config=fast-ui //benchmarks:frame_regions_bench
XRACK_FRAME_PROFILE_DIR="$PWD/.tools/inline-profile" XRACK_FRAME_STREAM=1 \
    bazel-bin/benchmarks/frame_regions_bench --window
```

Compare `draws` in the stream against the full-frame timestamps in
`.timeline.csv`. Check separately for missing presentation callbacks.
See [frame profiling](../docs/testing/profiling.md) for timing boundaries.

| Workload | Entry point | What it measures |
| --- | --- | --- |
| [Compiler](compiler/) | `//benchmarks:compiler_benchmark` | Transform bindings, game queries and agent batching |
| [Runtime](runtime/) | `//benchmarks:item_property_benchmark` | Property lookups |
| [UI](ui/) | `//benchmarks:ui_frame_benchmark`, `//benchmarks:ui_text_benchmark`, `//benchmarks:transcript_layout_benchmark` | Preparation, table updates, text reflow and scrolling |
| [Drawing](gpu/) | `//benchmarks:drawing_benchmark`, `//benchmarks:gpu_bench` | Draw workloads and [headless GPU workloads](../docs/benchmarks/gpu.md) |
| [Retained items](paint_nodes/README.md) | `//benchmarks:paint_nodes_benchmark`, `//benchmarks:paint_window` | Offscreen drawing, native presentation and Qt Quick comparisons |
| [Charts](charts/README.md) | `//benchmarks:canvas_benchmark` | Canvas rendering and Qt Quick comparisons |
| [Driving simulator](../examples/driving_sim/guide.md) | `//benchmarks:driving_sim_bench` | Matched traffic replays with [Qt Quick 3D](driving_sim/) |
| [Spatial scenes](scene3d/) | `//benchmarks:scene3d_benchmark` | Readback and projection costs |
| [Worlds](world/) | `//benchmarks:world_gpu_bench`, `//benchmarks:city_gpu_bench`, `//benchmarks:city_window` | Crowd, city and render graph workloads |
| [MLIR](mlir/) | `//benchmarks:plan_bench` | Render graph planning |
| [Render graph](gpu/rdg.rs) | `//benchmarks:rdg_bench` | GPU filter fusion, retired heap reuse and compute set selection |

## Render graph comparisons

Use a release build with the desktop compiler and an idle adapter. Select the backend with `WGPU_BACKEND` and `XRACK_GPU_BACKEND`. For a second process in the opposite order, pass `--reverse`. The default resolution is 1280 × 720.

```sh
bazel run --config=fast-ui //benchmarks:rdg_bench -- fusion --warmup 12 --pairs 64
bazel run --config=fast-ui //benchmarks:rdg_bench -- heap --warmup 12 --pairs 64
bazel run --config=fast-ui //benchmarks:rdg_bench -- queues --warmup 12 --pairs 64
bazel run --config=fast-ui //benchmarks:rdg_bench -- queue-images --warmup 12 --pairs 64
```

- `fusion` compares interleaved private filters with explicit dispatch boundaries and with XRG-selected fusion. Both arms forward eligible image rows.
- `heap` compares two retained aliasing graphs. One evicts retired blocks before submission, the other reuses an idle block. Eviction itself is outside the timed interval.
- `queue-images` runs a three-stage image chain on the independent queue. Dedicating the first image keeps three private images alive. The second arm permits reuse after the last read and requires two private images. Both arms check the selected kernels and read back the final texture. `private_bytes` is the queue scratch allocation in bytes.
- `queues` allows private storage for one of two producers. The reference runs the original set. The other arm uses GPU-selected membership. Both execute the policy selected after calibration. The report distinguishes the winning offload candidate from the active compute set. A serial choice restores the original set and records no independent work.

Each pair alternates its first arm. The program checks all requested readbacks before and after the series. A missing or invalid timing drops its pair. The last JSON line contains CPU submission and GPU submission P50 and P95 in nanoseconds, including GPU transfer work. CPU polling, mapping and comparison are outside those intervals. The arrays in `raw_ns` contain reference CPU, candidate CPU, reference GPU and candidate GPU times. This test does not measure frame presentation. See [render graph verification](../mlir/docs/FrameGraphValidation.md).

Save each process's standard output separately and pass the files to `python3 tools/profiling/rdg_compare.py run-*.log -o results.json`. The comparison checks sample counts, output equality, actual queue assignments and the supplied quantiles. The [measurement record](../mlir/docs/FrameGraphValidation.md#paired-submission-results) distinguishes the median of process timings from the median of individual gains.

Use `bazel run --config=fast-ui //crates/xrack-renderer-wgpu:rdg_plan_cases -- --timings` for CPU planning at 64 to 4,096 passes. Run `bazel test //tools:rdg_plan_test` to check the same storage bounds and replay 2,048 generated plans without a GPU.

### Paired viewport recording

The following command compares inline and deferred scene recording on one device. Set both backend selectors to `dx12` for DirectX 12. Leave `XRACK_RDG_PARALLEL` unset for adaptive worker scheduling.

```sh
bazel test --config=fast-ui //crates/xrack-renderer-wgpu:texture_budget_test \
  --nocache_test_results --test_output=all \
  --test_env=WGPU_BACKEND=vulkan --test_env=XRACK_GPU_BACKEND=vulkan \
  --test_env=XRACK_RDG_SCENE_PAIRS=96 \
  --test_arg=--ignored --test_arg=--test-threads=1 --test_arg=--nocapture \
  --test_arg=rdg_benchmark_scene_recording
```

Two renderers follow the same animated camera path with separate caches. After twelve warmup pairs, the first arm alternates. A complete run checks the two forward recording paths and compares three pairs of images in each mode. The ordinary and timestamp-enabled runs are separate. Save the log from each process and use `python3 tools/profiling/rdg_compare.py scene-*.log -o scene.json`. The comparison verifies the raw nearest ranks, matching process metadata and completed pairs.

`ui` measures window preparation. `worker` measures work from the start of the callback through queue submission. `submit` spans both stages and the intervening handoff. `retire` additionally includes the device wait. `gpu` measures the span between the earliest and latest recorded GPU timestamps in the instrumented run. The four CPU measurements overlap, and presentation is excluded.

For a queue comparison on the same deferred window path, add
`--test_env=XRACK_RDG_SCENE_TRIAL=auto` to this command. The other
settings are `compute`, `graphics` and `control` for compute-first,
graphics-first and two primary recordings. The views animate the shadow
caster and light so a cached atlas cannot remove every independent draw.
The adaptive run uses 96 warmup pairs. The comparison tool reports actual
forks, primary decisions and copied bytes in the selected pair window.
Only retired GPU samples contribute to a queue winner. Set
`--test_env=XRACK_RDG_VERIFY_FRAMES=1` to compare every image, including
warmup. Keep these correctness runs separate from timing runs because
reading pixels back between frames affects subsequent submissions.

## Incremental scene projection

`bazel run --config=fast-ui //benchmarks:scene_delta` updates a fixed
100,000-entity world. Static, single, clustered, scattered, and full
animation changes use the same bridge. The removal case drops and restores
one animation component. The final case measures two writable columns.
Initial packing is outside the repeated dispatch samples. The program
verifies the projected state and the relation between both output columns.

## ECS query and conflict costs

Run `bazel run --config=fast-ui //benchmarks:ecs_queries` to measure
100,000 entities. The first world contains 40,000 soldiers, 40,000
buildings and 20,000 obstacles. Only the soldiers have a velocity. The
driver checks the same sum with sparse and packed queries and times
adding and removing velocity on 100 buildings per iteration. A separate
world splits health updates evenly between players and nonplayers.
The first dispatch includes planning and layout creation. The warmed
columns use 31 measurements after five warmups. Every health value is
checked by creation order afterwards. These are CPU times in microseconds.

A [separate Cargo workspace](runtime/bevy/README.md) runs the same
workload with Bevy ECS and XRack under one Rust release profile.
The Bevy dependencies are only used by this comparison.

Run `bazel run --config=fast-ui //benchmarks:ecs_queries -- --advanced`
for two additional 100,000-entity workloads. The first partitions actors
by `Player OR Frozen` and its complement. Both systems write health and
position in opposite tuple order. The second shares a read-only resource
between two systems writing separate columns. Each workload runs in serial
and parallel with the same inputs. Preparation is timed separately. The
driver verifies every final value by entity after all 36 invocations.
These CPU-heavy callbacks measure available overlap, not whole-game FPS.

Run `bazel run --config=fast-ui //benchmarks:ecs_queries -- --groups` to
measure four disjoint systems writing the same two components across
100,000 entities. Two markers divide the world into four equal groups.
The driver uses participant limits of one, two and four when available.
It prepares the layout before measuring and verifies both columns against
36 updates per entity in creation order. A one-participant budget exercises
the serial fallback. The command also works with the earlier pair-only
scheduler when the same driver is compiled against that ECS version.

Run `bazel run --config=fast-ui //benchmarks:ecs_queries -- --dynamic`
to compare sequential query-set calls, a reusable dynamic batch, parallel
row callbacks and two systems selecting queries within declared access
bounds. All four paths start from the same packed data, have a budget of
up to four participants and verify both output columns on 100,000 entities.

Run `bazel run --config=fast-ui //benchmarks:ecs_rows -- --fragmented`
to toggle one actor's velocity while varying the number of unrelated
tables from 0 to 1,024. A sample averages 32 changes and layout repairs.
The driver checks the final join and the unrelated entity count.

## Automatic ECS migration

Run `bazel run --config=fast-ui //benchmarks:ecs_rows -- --migration`.
One input column starts in reverse order. Each run updates three writable
columns over 100,000 actors. The first dispatch measures setup separately.
The steady cases remove and restore zero, one or 100 components on alternating
ticks and include those edits in the sample. The driver compares all three
output columns by entity identity after serial and parallel runs.

## ECS row scheduling

Run `bazel run --config=fast-ui //benchmarks:ecs_rows` to compare serial
and parallel dispatch for small, dense and clustered inputs. Each pair
checks the complete output. The first dispatch column includes schedule
validation. Only the first eligible dispatch in a process initializes the
shared pool. The warmed columns use 41 batches after five warmups.

Pass `-- --changes` to compare a full derived-component update with
`Changed<Velocity>` for 0, 1, 1,000 and 100,000 modified inputs. The input
writes occur outside the timer. These are CPU scheduling costs. To compare
revisions, retain both optimized binaries and alternate the launch order.

## Run one case

```sh
bazel test -c opt //benchmarks:compiler_benchmark --nocache_test_results \
  --test_arg=--ignored --test_arg=benchmark_transform_binding \
  --test_arg=--nocapture --test_output=all
```

Manual Bazel targets require an explicit label. Some Rust harnesses also mark timed cases `#[ignore]`. To see those cases, build the target and run its binary with `--ignored --list`. Use the same optimization mode, backend, resolution and input for each comparison. Check pixels or checksums first and report CPU preparation, GPU waits and presentation separately.

See [benchmark recipes](../docs/benchmarks/README.md) for individual commands, [profiling](../docs/testing/profiling.md) for traces and [the CI inventory](../tests/ci_suites.bzl) for automated checks. The game-specific entry points remain with their simulations and parity tests. See [Beacon Relay](../examples/beacon-relay/planner_benchmark.rs), [Ironwood](../examples/ironwood/frame_bench.rs), [the map editor](../examples/game-editor/world_bench.rs) and [the game runtime](../crates/xrack-game/world_bench.rs).

## 10,000 moving helicopters on Metal

Build the optimized [driving simulator benchmark](../examples/driving_sim/guide.md)
and use the same Qt 6.8.3 macOS SDK with Quick 3D, Timeline and Balsam.
Choose a new output directory. Optionally pass `--baseline /path/to/previous/driving_sim_bench`
to check a second XRack build against the same trace and snapshots.

```sh
bazel build -c opt --repo_env=CARGO_BAZEL_ISOLATED=false //benchmarks:driving_sim_bench
python3 benchmarks/driving_sim/fleet.py --qt "$QT_PREFIX" \
    --output .tools/helicopters --repeats 3 --frames 48
```

The fixture generates an indexed GLB with four opaque materials and 10,948
triangles. Four groups share 2,500 placements. All aircraft translate together
under a fixed orthographic camera, with rigid rotors, two directional lights,
4× MSAA and a 2348 × 1100 target. There are no texture maps, shadows or LOD
changes. XRack interprets the fixture and Qt replays its transforms using
Quick 3D instancing. The runner verifies every frame's instance count and
checks all 10,000 grid cells in the first and midpoint images. XRack must repeat
its pixels exactly. Qt must repeat coverage and alpha, and the report counts
RGB changes. Lighting can differ between engines.

Read `summary.json` for median per-run P50 and P95 after a full warm replay.
Render time includes command recording, submission and waiting for GPU
completion. Preparation includes interpreter updates or Qt's JSON-to-instance
conversion. Neither measurement includes display presentation. The last
trace and RGBA images are retained along with all timing samples.

### Native UHD and frame delivery

Add `--uhd` to the fleet command for a 3840 × 2160 render target with 4×
MSAA. The orthographic height changes from 156 to 192 to keep the entire
grid visible at 16:9. Compare runs at the same size. The generated
`fleet.xr` and `vehicle.glb` in the output directory are a runnable pair.

To measure sustained completion with two frames in flight, run the following
from the repository root after the fleet comparison.

```sh
bazel-bin/benchmarks/driving_sim_bench --source .tools/helicopters/fleet.xr \
  --backend interpreter --workload intersection --pixel-ratio 2 --uhd \
  --frames 120 --queue-depth 2 --output .tools/helicopters/queue
```

The queued run warms up for a full replay and drains its queue before the
timer starts. Its `queued.json` reports completed frames per second including
simulation, submission and final drain. Add `--verify-pixels` in a separate
run to get ordered hashes instead of throughput. Queue depth one still
allows the CPU to prepare the next scene while the GPU finishes drawing.

### Recording fixed-step replays

Use `--rgba-stream` on the driving benchmark or the queued Ironwood
benchmark to pipe tightly packed RGBA8 frames to a video encoder. Capture
and timing are separate runs. For example, record eight seconds of battle
with three samples per simulation tick at 20 ticks per second.

```sh
bazel build -c opt //examples/ironwood:frame_bench
bazel-bin/examples/ironwood/frame_bench --window-replay --uhd \
  --battle-size 32 --quality native --queue-depth 2 --samples-per-tick 3 \
  --skip 72 --warmup 8 --frames 160 --rgba-stream | \
  ffmpeg -f rawvideo -pix_fmt rgba -s 3840x2160 -r 60 -i pipe:0 \
    -pix_fmt yuv420p -c:v libx264 -crf 17 ironwood.mp4
```

The encoder sets the playback rate. Use `--retire-trace` without capture
to measure actual Ironwood frame delivery offscreen.

## 4K traffic and material visibility

`//benchmarks:traffic_bench` generates ten indexed GLBs, a painted variant
of each mesh, and compiles
[traffic.xr](driving_sim/traffic.xr). The same scene can run through
the interpreter. Each of the 10,000 vehicles has six opaque material
parts. Four moving solid decks occlude different portions of the grid.
The open control moves the decks outside the viewport. The workload
uses a 3840 × 2160 offscreen target, 4× MSAA and two queued frames.

```sh
bazel test -c opt //benchmarks:traffic_gpu_test
bazel run -c opt //benchmarks:traffic_bench
bazel run -c opt //benchmarks:traffic_bench -- --interpreter
bazel run -c opt //benchmarks:traffic_bench -- --open
bazel run -c opt //benchmarks:traffic_bench -- --verify
bazel run -c opt //benchmarks:traffic_bench -- --interpreter --open --verify
XRACK_XRG_CULL=off bazel run -c opt //benchmarks:traffic_bench -- --verify
bazel run -c opt //benchmarks:traffic_bench -- --gpu-timeline /tmp/traffic.csv
bazel run -c opt //benchmarks:traffic_bench -- --reference --cpu
bazel run -c opt //benchmarks:traffic_bench -- --cpu
bazel run -c opt //benchmarks:traffic_bench -- --hiz --verify
bazel run -c opt //benchmarks:traffic_bench -- --select --resize --verify
bazel run -c opt //benchmarks:traffic_bench -- --select --resize --interpreter --verify
bazel run -c opt //benchmarks:traffic_bench -- --select --resize --wide --cpu
bazel run -c opt //benchmarks:traffic_bench -- --textured --verify
bazel run -c opt //benchmarks:traffic_bench -- --textured --reference --verify
bazel run -c opt //benchmarks:traffic_bench -- --textured --interpreter --verify
bazel run -c opt //benchmarks:traffic_bench -- --wide --verify
bazel run -c opt //benchmarks:traffic_bench -- --wide --reference --verify
```

`--select` cycles through the ten authored vehicle groups. `--resize`
changes the live window on the same immutable source between 900 and
1,000 vehicles per group. It exercises absolute ordinals including
nonzero offsets. With both options active the steady 12-frame verification
run should report 12 selected views, 2,640 inactive slots in total and
zero expanded frames on a supported adapter. The GPU test also compares
independent selections in adjacent viewports with reference renders.

Run `bazel run -c opt //benchmarks:traffic_bench -- --churn --verify`
to delete a non-tail row, append a replacement and issue three pose
writes per tick. The ten fleets share a table. One pose repeats after
two ticks. The other two are adjacent. Including the swap and append,
a warm tick changes four local matrices across three ranges (192 bytes). Check
`patch_rows`, `patch_ranges`, `local_bytes` and `expanded_frames`.
Add `--interpreter` to check the same input on MLIR. Add `--resize --shadows`
for partial caster ranges or `--resize --select --wide` for indexed materials.
Omit `--verify` to measure throughput and use a separate `--cpu` run
for the submitting thread. The counts describe edits to a shared source,
not independent updates to 10,000 different matrices.

Use `--grow` to begin a fresh pool at 1,000 rows, add one placement per
frame across ten meshes and finish an 80-frame run at 10,790 vehicles.
A fresh source at the start of the measured run includes the initial
seed and capacity growth in the timing. Combine it with `--shadows` to
exercise both light cameras. Add `--gpu-fit` to opt into GPU fitting.
`growths` counts buffer expansions and `migrated` counts instance bytes
copied on the device. With GPU fitting on a supported adapter `gpu_fits`
counts two directional projections per resident frame. Compare both
modes using the same geometry and shadow map size.
Use `--snapshot-only` for the Rust-side cost of publishing an edited
pool while retaining two older snapshots. This isolates 20,000 timed
publications after 20,000 warmups, excluding mutation and rendering.

Use `--switch` to alternate two independent mutable pools every two ticks.
After warmup each pool's five changed matrices cost 240 bytes per frame.
Use `--lod` to mix five auto-simplified vehicles with five ordinary meshes
and four boxes. One oversized copy keeps the main mesh available. Read
`lod_bins` alongside the indirect counts from `--verify`. Compare with
`--lod --reference` for the same detail selection without palette draws.
On eligible adapters the warm `--lod --verify` run should record 12
`table_views`, 12 `lod_plan_hits` and zero `expanded_frames`. The plan
contains static mesh and material commands. Visibility and counts still
run every frame. Add `--resize` to exclude the largest row periodically
and exercise group-level fallback, or `--select` to change highlights
without rebuilding the mesh plan. Add `--interpreter` to repeat the
same path directly from MLIR.

```sh
bazel run -c opt //benchmarks:traffic_bench -- --lod --verify
bazel run -c opt //benchmarks:traffic_bench -- --lod --resize --verify --interpreter
bazel run -c opt //benchmarks:traffic_bench -- --lod --cpu
```

Use `--lod --shadows` for primary-mesh casters or add `--gpu-fit` to
exercise GPU light fitting. Expect 12 warm table hits with `--verify` on
supported devices. The shadow path keeps full caster detail. Use
`--lod --hiz` to compare a depth prepass with the same GPU LOD template.

For a cache-lifetime check run
`bazel run -c opt //benchmarks:traffic_bench -- --lod --soak-cycles 100`.
Repeat with `--interpreter`. Each cycle renders four changing views at
960 × 540, releases render caches, checks instance and shadow counters,
then renders the last view again. Rebuilding must execute a fresh shadow
pass and reproduce the original pixels. Compare the final hashes across
hosts. The peak tracks instance buffers and the current shadow atlas,
excluding in-flight commands, textures outside that atlas and driver heaps.

The GPU suite also predicts the next chunk from the real traffic camera,
completes requests for two chunks and shrinks the working set to one.
See [camera-driven streaming](../docs/scene3d.md#predictive-streaming).

Use `--churn --resize --shadows` with and without `--gpu-fit` to measure
the two projection paths. `deferred` counts shadowed views with a separate
camera visibility stream. Add `--open` for a control with no active
occluders. Record `--gpu-timeline FILE` separately from throughput.

The painted variant supplies six distinct base maps per vehicle. Check
`texture_tables` for binds and `texture_uploads` for newly created tables.
After warm-up, compatible adapters bind ten tables per frame and create
none. Compare the same painted assets with `--textured --reference`.
That comparison includes batching and residency as well as texture indexing.

`--wide` splits the first vehicle mesh into ten material slots with alternating
nearest and linear samplers. The triangle count and primitive order are unchanged.
A capable device should report ten texture-table binds and 64 grouped commands
per frame. Check `slots` for negotiated capacity. After warm-up the ordinary
opaque workload should report 14 runs representing 10,004 rows per frame,
including the four moving decks. `expanded_frames` should stay zero. An explicit
CPU query on the current model can still build its full geometry lazily.

Use a compute-capable adapter with indirect drawing for the explicit GPU
regression. Each timed run warms up 80 frames and measures another 80.
Alternate the default and `--reference` paths on the same binary.
The reference retains per-part culling but uses individual submissions
and the preceding instance upload path. `--cpu` measures exclusive CPU
stages inside queue submission, separately from scene preparation and
waiting for GPU completion. `--hiz` requests an opaque depth prepass
and current-frame hierarchical depth testing. The reported multi-draw
call count is at the wgpu API boundary. `XRACK_XRG_CULL=off` separately
disables material batching while retaining ordinary instance frustum
culling. The open control can share a single visible instance stream across all six
materials. Use `XRACK_XRG_CULL=hybrid` to measure separate material streams
in that control. The benchmark reports completed offscreen throughput.
It does not measure a native window's refresh rate.

`--verify` uses 12 warm-up and 12 measured frames, reads back pixel hashes
and, on the material path, the last frame's actual indirect counts. Add
`--dump-dir /absolute/path` to write twelve raw RGBA8 images (about 380 MiB).
Keep timing, timestamp capture and readback runs separate. Hardware timestamp
queries are required for `--gpu-timeline`.

### Native Metal indirect commands (experiment)

On Apple silicon, run the same workload with a private copy of Bazel's
pinned wgpu-hal 30.0.1 repository. The launcher applies a version-specific
patch under `.tools/metal-icb/` and passes the override to this invocation
only. It leaves the Cargo dependency and the normal Bazel build unchanged.

```sh
python3 benchmarks/driving_sim/metal_icb/run.py --verify
python3 benchmarks/driving_sim/metal_icb/run.py --interpreter --verify
python3 benchmarks/driving_sim/metal_icb/run.py --textured --verify
python3 benchmarks/driving_sim/metal_icb/run.py --require-icb --wide --verify
python3 benchmarks/driving_sim/metal_icb/run.py --require-icb --wide --interpreter --verify
python3 benchmarks/driving_sim/metal_icb/run.py --cpu
```

The compute encoder reads wgpu's validated indexed arguments after the
validation and transition commands. It records one native indirect command
per part. The render pass inherits the original pipeline and bindings.
The pool reuses command storage only after GPU completion. This experiment
relies on the pinned wgpu-core pass ordering and the three palette entry
points. Recheck both before updating the patch.

For the covered, untextured verification run, expect `metal_icb_batches=240`,
`metal_icb_draws=1440` and `metal_icb_errors=0`. These completion counters
include warm-up. The ten-slot variant has 1,536 part commands including
warm-up. `--require-icb` checks the measured multi-draw and native completion
counts and fails on missing commands, GPU errors or any pipeline fallback.
No native count means the experiment did not run.
A driver can reject an ICB-capable fragment shader with a texture array.
In that case `metal_icb_pipeline_fallback=1` records the retry with the
ordinary wgpu pipeline. Compare the image hashes with the matching
standard run. Keep fallback results separate from native ICB results.

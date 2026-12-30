# Frame tuning, camera cuts and resource reuse

> For the current default path and new interfaces, refer to [Unified scenes](UnifiedScene.md). Historical measurements retain their original configurations.

The diagram for [Front view](ForwardView.md) can show various valid execution sequences and material implementations. Device characteristics can only help in selecting initial values. To determine which execution scheme to use, it is also necessary to consider simulation updates, UI layout, command recording, submission, and GPU completion delays.

## Enable profiling

[Native geometry calibration](../../docs/engine-production.md#sharing-the-main-color-pipeline-between-ordinary-models-and-streamed-geometry) reuses viewport GPU timestamps and works in regular builds. With live MLIR and the [shared GPU scheduler](AdaptiveRendering.md#shared-runtime-feedback), geometry calibration and XRG `tune` can run together. They take turns measuring one candidate per frame. Use `auto` to restore the measured forward plan while testing geometry with fixed pass ordering. The independent frame controller still reserves its own measurement stream when shared adaptation is disabled.

In the default desktop build, a large mesh viewport can schedule `geometry.classify`, `geometry.prefix` and `geometry.emit` consecutively before `view.forward`. The joint plan can reorder independent index preparation, shadow and ambient occlusion branches. Inputs that depend on world depth have an explicit `world.pre_color` predecessor. The executor verifies task order, task count and receiver shader selection. It preserves the usual order if a constraint fails. Batches that hit the resident index cache skip all three compute commands. Changing recording order does not guarantee parallel GPU execution. Inspect the graphs and `geometry_first` with `XRACK_XRG_DUMP=1`, then compare actual dispatches using `--profile`.

The [standard desktop build](ImageGraph.md#application-builds) enables live MLIR. The same declarations feed the portable schedule exporter. The following modes control selection in a live build.

| `XRACK_XRG_VIEW` | Behavior |
|---|---|
| `joint` | Previous version of MLIR dispatch and fixed PCF sampling, word-level light mask specialization |
| `prepared` | Add common skinning pipeline warm-up and material specialization and geometric grouping reuse at the joint |
| `tune` | Run one candidate per draw. When both transforms apply, first compare joint scheduling against the same specialized receiver in declaration order. The next comparison includes the generic receiver. |
| `auto` | Reuse the calibration results of this device. If it does not hit any relevant data, use the static combined approach to skip the online trial selection step |

The first comparison reuses the same receiver pipeline and isolates the cost of reordering. Views with only one eligible transform compare it directly to the original. Changes to the candidate list invalidate a previous choice. `XRACK_XRG_PROFILE_CACHE` specifies the optional device configuration directory, while `XRACK_XRG_PROFILE_TAG` can isolate different game or content versions. `XRACK_XRG_TRACE=1` outputs the signature, selection, calibration decisions, recovery records, and budget for each frame. `XRACK_XRG_STAGES=1` works in conjunction with the benchmark `--profile` for view preparation and recording stages. It is recommended to separate diagnostic and formal measurement processes.

## Execution and feedback

When automatic background compilation is available, the [receiver preparation code](../../crates/xrack-renderer-wgpu/src/scene3d/pipeline/trials.rs) records the first use of each specialized draw, including draws that later replay cached bundles. It retains up to 128 distinct recipes per pipeline set. A recipe includes the surface, render target configuration, deformation mode and immutable material source, texture interface and binding layout. Geometry variants include the exact attachment formats and masks. The worker receives no render targets. Custom attachment blends, injected capture shaders and linked transparency stay on their normal paths.

Before sampling the generic receiver, the controller submits a batch for the missing variants. The foreground keeps the incumbent and defers its GPU measurement until the batch has completed. The worker uses the same device and pipeline builder. Publication requires a matching recipe, and a failed batch cannot become a GPU timing sample. The trace records `xrg-receiver-preparing` and `xrg-receiver-published`. Ordinary cold draws outside the retained set can still create their own pipelines.

[Full-frame controller](../../crates/xrack-renderer-wgpu/src/scene3d/xrg_frame.rs) is held by the Renderer. Before this frame is rendered, the signature prediction candidate from the previous frame is used. The dimensions of each view, the number of lights, the material scope, MSAA, receiver, dependent shapes, and the number of instance levels are recorded in order. The output dimensions, format, scaling, and time start point categories also contribute to the signature. Only samples are accepted if the entire frame is successfully submitted and the actual signature matches. Legal outputs are retained for the first frame or when there are structural changes, while measurements that do not match are skipped. Exploration is not performed if there is only one valid candidate or no comparison conditions are available.

- When the device supports timestamps, the calibration uses the earliest start time to the latest end time of the viewport GPU channel. Only one sample is drawn at a time and needs to be transmitted back. The query and read-back buffers of the viewport are reused, without enabling the command recorder, and no additional frames are submitted for sampling. Channels can be processed in parallel, but adding them directly will result in duplicate calculations for overlapping periods. Timestamps that are not recorded, truncated, invalid, or do not match the signature cannot be used as valid samples.
- Devices without timestamp queries keep the static MLIR schedule. Host delivery latency includes CPU work and never enters the GPU trial. The frame signature distinguishes worker submissions from immediate submissions.
- [Forward planning](../bindings/rust/graph/view.rs) produces alternatives for the declared order, receiver specialization and joint scheduling. The runtime checks indivisible regions and actual receiver bindings. A missing plan can use the precompiled XRG entry.
- The [GPU timing adapter](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/timing.rs) discards late measurements, confirms a new winner on fresh samples and hands comparison decisions to the common runtime controller.
- A complete comparison can only be made if all three candidates are available. The decision-making process does not change the number of samples or resolution. A change in the view will cause changes in the entire frame signature. Therefore, it is necessary to avoid comparing different numbers or sequences of viewports directly. Low-frequency scenes and scenes with frequent changes may not have enough time to converge.

### Check GPU feedback in Ironwood

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //examples/ironwood:frame_bench
bench="$(bazel info bazel-bin)/examples/ironwood/frame_bench"
dir="$(mktemp -d)"
export XRACK_XRG_DUMP=1 XRACK_XRG_TRACE=1
export XRACK_XRG_PROFILE_CACHE="$dir/cache"
export XRACK_XRG_PROFILE_TAG=ironwood-production
for mode in tune auto
do
  XRACK_XRG_VIEW="$mode" "$bench" --uhd --skip 101 --warmup 24 --frames 200 >"$dir/$mode.csv" 2>"$dir/$mode.log"
done
```

In this M1 Max/Metal test, 69 valid GPU samples were collected in the `tune` dataset. The first decision-making process resulted in an original order of 24.973 ms, with a common shader being 11.060 ms. The combined dispatch and specialization resulted in 11.092 ms, both of which were considered candidate medians. The difference between the latter two was not significant enough to justify replacement, so the combined approach was retained. The independent `auto` process replicated the same signature and selection. This data was used to verify the measurement, dispatch, and recovery processes, but it did not directly represent the optimization level for overall scenarios or window throughput. As long as there are no available records, `auto` will continue to use the default combined approach.

## Camera cuts

[Ironwood releases the logic](../../examples/ironwood/lib.rs) retains the ECS entities corresponding to the unit list in the local match with `XRACK_IRONWOOD_INCREMENTAL=1`. AOT commits changes line by line, and unchanged lines are preserved. The entity identifiers include world and generation information. When the list is rearranged, added, deleted, or the world is changed, it will be reissued entirely. The host interface for real-time interpretation only provides list snapshots, and duplicate assignments will be skipped when the snapshots are the same. This option is independent of the renderer and is disabled by default. The number of simulation steps, clicks, callback deliveries, and drawing frames are all retained.

In the first eligible main scene rendering, [warm-up](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/mod.rs) utilizes the existing materials to create pipelines for the skinning and culling processes that may be encountered in subsequent frames. Up to 4,096 instances can be viewed, with 16 different keys tested. Materials that do not meet the conditions, such as those that fail in capturing, transmitting, being transparent, or being custom programs, will continue to be processed as needed. The warm-up process occurs during the first rendering, which may increase the overhead of the first frame. Unused predictions will also occupy pipeline cache space.

For [Material specialization](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/receiver.rs), the scope of the built-in material per light is disabled only when all light scopes are global and have passed the check by the receiver. The pipeline cache key includes this condition. Other materials still follow the general logic.

[Shadow Drawing](../../crates/xrack-renderer-wgpu/src/scene3d/shadow/mod.rs) can share the existing instance groups with the depth and color stages. In the projection list of each light source, only consecutive instances within the original group are merged. Skipped instances, non-rigid bodies, and instances that cross the order boundary are not allowed to be merged. If there is a repartitioning offset, expansion, or capture, the original group will be retained. The three stages are still drawn separately, with the depth map, shadow map, and color targets being independent of each other.

## Multiple viewports and UI caches

Set the soft budget for each renderer using `XRACK_XRG_FRAME_BUDGET`, in bytes. At the end of each frame, temporarily store attachments, cache textures of all viewports, and retain UI layers. First, recycle idle attachments that have completed GPU processing, then handle expired viewports and UI history layers that can be recreated. Retain resources currently in use, unfinished submissions, viewports held by readers, viewports that need to be redrawn or continuously sampled, as well as historical feedback. Record any excess capacity if necessary, without reducing the quality or destroying currently used objects.

This value represents the logical usage of the cache, covering multiple viewports and UI synthesis. Textures within the same viewport cache are deduplicated by handle. There is no guarantee of corresponding physical memory usage across categories. It does not include meshes, static material assets, pipelines, external targets, and driver allocation. The original local limits for each pool remain valid.

## Calibration and performance records

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui //examples/ironwood:frame_bench
bin="$(bazel info --config=fast-ui bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
python3 benchmarks/mlir/ironwood.py --bench "$bin/frame_bench" --frame-profile \
  --output "$out/runs" --database "$out/frames.sqlite3"
```

[replay script](../../benchmarks/mlir/ironwood.py) first compares the continuous 16 frames of RGBA8 data for each size and strategy, then performs calibration and recovery in two separate processes. Each process involves executing 112 frames. Formal measurements exclude the readback and diagnostic processes, and separate processes are initiated. `tune` starts with an empty table, while `auto` uses reused calibration records. The addition of `--require-receiver` can be implemented when this optimization is confirmed to be supported. It is necessary to have evidence for specialization, online optimization selection, and cache recovery.

The JSON for `profiles/` is used for runtime optimization. The SQLite library pointed to by `--database` is used for cross-device offline comparison. If not specified, it will be written to a new output directory. Duplicate runtimes can be processed by providing the same database file and different output directories. Devices are distinguished based on actual adapter information, and frame-by-frame samples, stage time consumption, number of units, and diagnostic logs are recorded. The official frame average can be checked using the following SQL query.

```sql
SELECT a.descriptor, r.height, r.mode, count(*) AS frames,
       round(avg(s.total_ns) / 1000000.0, 3) AS mean_ms
FROM sample AS s JOIN replay AS r ON r.id = s.replay
JOIN adapter AS a ON a.id = r.adapter
WHERE r.series GLOB 'r[0-9]*' AND s.warm = 0
GROUP BY a.id, r.height, r.mode
ORDER BY r.height, r.mode
```

## Metal measurements on Apple M1 Max

Re-test separately from the initial test with [Front view](ForwardView.md). All values in the table come from the same batch of experiments. Each process progresses 110 game steps first, with a warm-up of 16 frames, and statistics are taken from steps 127 to 174. Each configuration is run six times in a staggered order. P50 and P95 are calculated based on 288 official frames for each configuration. The median of the six results from step 134 is taken as the focus, and the total time of 48 frames is calculated by accumulating the times for each process and then taking the median of the six rounds. The savings ratio is compared to the default path. Negative values indicate slower performance.

| Output | Strategies | P50 ms | P95 ms | Focus on recording MS | Focus on the entire frame in milliseconds | 48 frames per millisecond | Savings | Faster round-trip times |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 720p | Normal path | 19.36 | 27.71 | 24.26 | 48.21 | 986.21 | — | — |
| 720p | Previous version of joint optimization | 18.91 | 28.33 | 24.50 | 50.39 | 988.68 | -0.25% | 4/6 |
| 720p | Warm-up and reuse | 18.81 | 28.82 | 11.08 | 35.83 | 972.79 | 1.36% | 4/6 |
| 720p | Add incremental updates | 19.23 | 34.86 | 11.36 | 35.72 | 909.06 | 7.82% | 4/6 |
| 720p | Full frame online optimization | 18.27 | 32.72 | 11.08 | 33.64 | 955.37 | 3.13% | 5/6 |
| 720p | Calibration record reuse | 18.79 | 28.42 | 11.03 | 36.27 | 959.19 | 2.74% | 5/6 |
| 4K | Normal path | 45.84 | 55.02 | 30.56 | 71.37 | 2253.17 | — | — |
| 4K | Previous version of joint optimization | 38.51 | 48.69 | 29.67 | 63.65 | 1889.46 | 16.14% | 6/6 |
| 4K | Warm-up and reuse | 37.01 | 46.45 | 16.79 | 50.86 | 1821.84 | 19.14% | 6/6 |
| 4K | Add incremental updates | 38.10 | 52.16 | 17.21 | 52.84 | 1862.66 | 17.33% | 5/6 |
| 4K | Full frame online optimization | 38.08 | 49.69 | 16.92 | 52.46 | 1915.84 | 14.97% | 6/6 |
| 4K | Calibration record reuse | 36.73 | 47.05 | 16.84 | 49.77 | 1794.29 | 20.37% | 6/6 |

Both the common path and the previous version's optimization options disable incremental updates. Warm-up is enabled along with the reuse group, which also includes pipeline warm-up, global lighting optimization, and cross-stage geometric reuse. The last three options enable incremental updates. The additional overhead during the online group optimization process is retained in the data. The calibration record reuse group is learned in a separate process in advance. The total testing time does not include the independent calibration process.

- For the previous version of **The main benefit lies in the transition between shots.**, the number of pipeline elements used before and after focusing for 4K has increased from 4 to 6. The warm-up group has stabilized at 7. The recording time for focused frames has decreased from 29.67 ms to 16.79 ms. In step 134, the calibration record in the multiplexing group remains at 49.77 ms, with adjacent frames being 37.44 ms and 34.89 ms respectively. The total time for two clicks and one simulation update is approximately 22.06 ms, and this aspect remains a target for future optimization.
- The total time spent on warm-up for **Paired with the previous version.** 4K and the reused group decreased by 3.58%. The calibration record for the reused group decreased by 5.04%. All groups won 6/6 rounds. The 720p reused group decreased by 2.98% compared to the previous version, with only 3/6 rounds of wins. When incremental updates are enabled separately, the speed is 2.24% slower than that of warm-up and the reused group in 4K. The current data does not support enabling incremental updates by default.
- **Selection cost.**: The 4K online batching method takes 6.77% more time to read the existing calibration results. The local system uses a combined strategy for both resolutions, and the same execution plan is applied to fixed increment batching. Therefore, the fluctuations between the two batches cannot be interpreted as the cache making the same shader run faster. The time between the first rendering frame varies from 210 to 2,496 ms, including the time spent on resource initialization. The system cache has not been cleared.
- In the **Resource pressure.** diagnosis, the calibration record reuse group setting sets a soft budget of 1 MiB. The temporary target for the 4K current frame is 33,177,600 bytes. The remaining targets are retained, with an excess of 32,129,024 bytes recorded. This pressure setting is not passed to the formal timing process.
- For **Scope.**, there are 72 official processes, totaling 3,456 warm-up frames. Additionally, there are 12 diagnostic processes and 4 calibration/restore processes. The database contains a total of 5,440 frames, including warm-up frames. The diagnostic process compares each frame with 32 reference images and 160 output images. The final RGBA8 results are completely consistent. All official processes are checked frame by frame for the number of units, visible enemies, rendering, instances, and depth workload. The endpoint is completed on a screenless GPU, without window rendering. Only one physical GPU was involved in this measurement.

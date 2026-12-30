# Device costs and joint optimization of the forward render graph

> For the current default path and new interfaces, refer to [Unified scenes](UnifiedScene.md). Historical measurements retain their original configurations.

The combat view in [Ironwood](../../examples/ironwood/ironwood.xr) uses directional light shadows, point light sources, ambient light occlusion, and multiple sampling. It does not have a custom blur chain enabled, and the default ambient light occlusion also lacks a softening stage. To determine the significance of these optimizations in real-world scenarios, it is necessary to run the entire frame using the game's own input.

For the warm-up of the new pipeline, geometric grouping reuse, automatic selection during runtime, and comparison with the actual game results, please refer to [Whole frame optimization](FrameProfile.md). This guide retains separate comparisons between the dispatch method and the method specifically for the receiver, as well as the original results.

## Entry points and scope

The desktop renderer uses [live XRG](ImageGraph.md#application-builds) by default. `XRACK_XRG_VIEW` selects a policy before creating the device. Offline schedules are generated with the same MLIR passes.

| Mode | Planner | Adjust the order of the pre-Pass steps | Special Scene Shader |
|---|---|---|---|
| Unset on desktop | Live MLIR with automatic selection | Eligible | Eligible |
| `off` | Declaration order | Off | Off |
| `order` | MLIR | On | Off |
| `receiver` | MLIR | Off | On |
| `joint` | MLIR | On | On |
| `offline` | MLIR schedule table | On | On |

The image is constructed after the visibility of [Scene3D](../../crates/xrack-renderer-wgpu/src/scene3d/mod.rs), material properties, shadows requests, and AO dirty flags are determined. [View Planner](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/mod.rs) caches up to 32 structure keys per device instance. External extensions and capture views do not enter this path. The same structure is only reconstructed when encountered for the first time during playback. `XRACK_XRG_DUMP=1` is used to check the actual input, optimized SSA, selected sampling numbers, and image compilation time.

## How the graph and shaders interact

```text
shadow.atlas ───────────────────┐
ao.depth → ao.evaluate → [soften] ├→ view.forward → [display.resolve]
lighting.clusters ──────────────┘
```

1. [Rust view description](../bindings/rust/graph/view.rs) describes each stage using independent nodes. The AO results that are cached will be used as existing inputs. The grouping of light sources describes the existing CPU-side data preparation, and shadow requests may hit the cache. The number of graph nodes and the number of GPU passes should be counted separately. The main scene and display output are still handled by the original executors for actual rendering.
2. [MLIR dispatch](../lib/Dialect/XRG/Transforms/Schedule.cc) follows the longest path weight for dependency calculations. At the confluence point, the more significant independent branches are accessed first. The same weights are retained in their original order, and the order of operands remains unchanged. Depth, AO, and shadows each have different targets for reading/writing. For known GPU categories, when the AO branch is prioritized, the recording order is AO depth, AO calculation, shadow depth, main scene, and display output. This allows independent shadow raster operations to cover the computation wait time. The actual overlap degree depends on the driver. Check the topology, output root, and continuity of the AO stage before execution.
3. [xrg-specialize-receiver](../lib/Dialect/XRG/Transforms/SpecializeReceiver.cc) checks the direct SSA input for forward-painted shadows. Only when there is a unique shadow map producer, a unique light group, 17 to 32 lights, and uniform 4/8/16 fixed-sample resolutions can `xrg.receiver_taps` be emitted. After the return of [C ABI](../include/xrack-c/Render.h), Rust independently checks the producers and sampling evidence. The actual shadow slots are checked before the light binding. Blue noise, different sampling rates, world unit radius, and zero radius are retained in a universal shader.
4. In [Naga-specific features](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/receiver.rs), the type and function handle used by the host's standard material library are utilized to convert the maximum of 32-bit light mask values into a mask plus an additional zero-counting. The fixed PCF sampling is maintained, along with the original offset table, comparison sampling, set edge processing, and addition order. The original shadow layer, coordinate mapping, and light contribution are retained. After verification, the data is directly submitted to the Naga module. The pipeline key includes the number of samples. Custom shaders and incompatible geometric variants continue to use the original path.

Currently, the joint optimization covers the forward view of producers and consumers. The main scene and HDR output still have separate resource boundaries. Different viewport settings, UI synthesis, and window rendering are not included in this diagram.

## Cost model

[Public model](../bindings/rust/graph/cost.rs) separates legitimacy and candidate sorting. The temporary attachment memory benefits reported by devices, device category, upper limit of workgroup, upper limit of shared memory, and participation in fixed subgroup widths are all considered. Only the known width is used when the upper and lower limits of the subgroup are applicable. For software devices and devices with unknown architectures, there is no overlap in AO benefits. The hardware configuration provides a preliminary selection, but the actual execution time is still determined based on the feedback from each device.

| Purpose | Initial choice | Subsequent feedback |
|---|---|---|
| Front view | Sort the branches that can be parallelized and the dependencies based on the amount of work involved. Check the specialized conditions for the receiver side | In fixed mode, the selected path is retained. Additionally, [Select the best frame](FrameProfile.md) can be enabled |
| Custom neighborhood effects | Total workgroup write operations, local storage pressure, recalculation volume, and sub-group utilization rate | The results of the same operation on the same device should be consistent, and there must be a clear advantage for the new key to be considered as a candidate. The current graph still requires independent timing. The precise key should be given priority |
| Bloom | Adjust the original pixels, boundaries, and write-back estimates according to the device, and exclude those blocks that exceed the limit | Reuse existing candidates and workgroup feedback |
| AO softening | Choose the initial value from the allowed options: 8×8, 16×4, or 32×4 | Reuse existing timestamps and perform drift review |

The initial thresholds for block division, unified memory, dedicated graphics, and write operations from neighboring devices are 64, 96, 192, and 48 MiB, respectively. These values are adjusted based on thread capacity, shared storage ratio, and group filling. They serve as heuristic parameters. The software device adopts a conservative approach. These numbers do not represent the maximum bandwidth or memory allocation for devices. Currently, only real GPU data for M1 Max is available. Synthetic tests for different hardware configurations can only verify branches and constraints. If migrating to other devices, the replay should be run again.

## Compare the current optimizer settings

The same Ironwood replay can measure three policies in the application binary. `baseline` sets `XRACK_RENDER_OPTIMIZER=native`, `static` disables GPU selection with `XRACK_RDG_ADAPTIVE=0`, and `automatic` uses the default settings. The runner checks readbacks first, then rotates the policies through all six permutations. With `--quiet`, it repeats the whole group if a compiler or test process overlaps a run. `load-checks.log` records accepted and rejected groups. It reports completion time for the simulation, layout, draw and GPU wait. These are offscreen results.

```sh
bazel build //examples/ironwood:frame_bench
out="$(mktemp -d)"
python3 benchmarks/mlir/ironwood.py --optimizer --quiet \
  --bench "$(bazel info bazel-bin)/examples/ironwood/frame_bench" \
  --output "$out/runs"
```

## Reproduce the comparison

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui //examples/ironwood:frame_bench
bin="$(bazel info --config=fast-ui bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
python3 benchmarks/mlir/ironwood.py --bench "$bin/frame_bench" --output "$out/runs"
```

`--require-receiver`: Additional assertions for devices enable a dedicated receiver. `--frames` and `--check`: Each process has its own number of frames and separate readback frames. A new output sub-directory is used each time. The script only writes diagnostic data and screenshots to the specified directory, while the original RGBA data is processed in a temporary directory.

[replay](../../examples/ironwood/frame_bench.rs) starts the real Rust simulation and AOT interface through `UiDriver`. The seed is 33471. Follow the commands and the minimap to enter the enemy's sight and focus on the hero at step 134. Each simulation time advances by 50 ms. Each process first advances 110 steps, then 16 warm-up frames are displayed, and the actual recording spans steps 127 to 174. The fixed logic viewport is 1280×720. Use the game's UHD switch and triple output ratio to test 3840×2160.

The timing starts from before the game update, including UI and layout refresh, scene rendering, HUD display, command submission, and GPU completion waiting. Each frame is synchronized, and the timestamp collection and pixel readback are performed after the main test is completed. `wait_ns` includes queue and driver waiting time. It cannot be used as pure GPU time. This endpoint measures the offscreen completion latency, and it cannot be converted into the frame rate or input to the on-screen latency. The first rendering in a single column includes the cost of the first pipeline creation, and the system driver cache is not cleared.

In [Test script](../../benchmarks/mlir/ironwood.py), the entire process is rotated in six sequences for each size, with the order of execution affecting the results. Each frame involves checking the simulation steps, the number of friends and enemies, scene rendering, instances, AO, softening, and shadow processing. Each configuration is tested separately using a diagnostic tool, and GPU timestamps are used to determine the work time. RGBA8 is checked byte by byte per frame. The timestamps can overlap, and the total time of all passes is not considered as the time taken for a complete frame.

## Results

Apple M1 Max, Metal. Bazel uses opt configuration and enables `fast-ui`. There are 6 strategies for each size, with each strategy being activated 6 times. A total of 3,456 frames are retained. For P50 and P95, 288 official frames are taken from each group, and the total time of 48 frames is calculated as the median of 6 rounds. The savings ratio is based on the median of the total time for the regular targets of the same size. Negative numbers indicate an increase. The number of wins is determined by comparing the total time of the two paths within the same round.

| Output | Path | P50 ms | P95 ms | 48 frames per millisecond | Savings | Winner |
|---|---|---:|---:|---:|---:|---:|
| 720p | General renderer | 19.89 | 29.15 | 1015.50 | — | — |
| 720p | Experiment objective: Disable optimization | 20.14 | 28.71 | 1032.29 | -1.65% | 1/6 |
| 720p | only dispatch | 20.26 | 30.19 | 1037.79 | -2.19% | 1/6 |
| 720p | Shader-specific | 19.68 | 29.89 | 1007.16 | 0.82% | 4/6 |
| 720p | Joint optimization of MLIR | 19.69 | 29.06 | 1007.62 | 0.78% | 3/6 |
| 720p | Rust Reference Plan and the same specialization | 19.94 | 30.13 | 1017.03 | -0.15% | 3/6 |
| 4K | General renderer | 46.52 | 55.60 | 2279.61 | — | — |
| 4K | Experiment objective: Disable optimization | 46.68 | 55.69 | 2291.67 | -0.53% | 4/6 |
| 4K | only dispatch | 46.03 | 56.20 | 2255.62 | 1.05% | 4/6 |
| 4K | Shader-specific | 39.66 | 48.31 | 1930.36 | 15.32% | 6/6 |
| 4K | Joint optimization of MLIR | 39.40 | 48.14 | 1928.44 | 15.40% | 6/6 |
| 4K | Rust Reference Plan and the same specialization | 39.41 | 48.63 | 1944.41 | 14.70% | 6/6 |

At 4K, the combined optimization results in a 10.88% to 16.78% faster performance per round compared to the regular target. The main benefit comes from the specialization of the receiver. The difference in dispatch is minimal, and 15.40% of the improvement cannot be attributed to changes in the recording order. Using the same Naga specialization, the Rust reference plan also saves 14.70%. The contribution of MLIR lies in verifying which inputs can be specialized together along the SSA edge of the graph. The current data is not sufficient to show that the execution plan generated by MLIR is faster than the similarly optimized Rust plan. At 720p, the combined solution only won in 3 rounds, and no stable frame advantage was observed.

The 4K joint solution shows spikes during step 134 when focusing on heroes. The following values are the median values of 6 measurements taken at the same step. Each item is calculated separately.

| Simulated steps | Games and strategies: MS | Record and submit it | Time in milliseconds required for GPU to complete the wait | Entire frame: ms |
|---|---:|---:|---:|---:|
| 133 | 8.84 | 3.52 | 27.67 | 39.56 |
| 134 | 23.92 | 29.46 | 13.45 | 67.12 |
| 135 | 8.13 | 3.80 | 25.07 | 36.96 |

This peak was accompanied by two simulated clicks, a camera switch, and a scene change. The main increase occurred during the game update and command recording phases, while the wait time was reduced. The original path step 134 lasted 72.24 ms. To further identify this switch, timing can be added at the event distribution, scene preparation, and upload stages.

The first rendering took between 214 and 2,723 milliseconds, including the upload process and the creation of the underlying pipeline. The driver cache was not cleared. In the independent 4K diagnostic replay, the first MLIR graph planning, including IR export, took approximately 0.345 milliseconds, while the Rust reference planning took about 0.0035 milliseconds. This time stamp does not include the creation of the Naga and device pipelines. Formal measurements will not output IR. The diagnostic replay covered steps 127 to 142, and final screenshots and channel hashes were saved for each size and strategy. 32 ordinary reference images and 160 test images were compared frame by frame, and the RGBA8 values were identical byte by byte. This does not guarantee that the high-precision values within the shader will be exactly the same on all devices.

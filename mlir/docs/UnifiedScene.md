# Models, ECS assets and a render graph in one viewport

For gaming, only the data source and camera need to be selected. `SceneView3D` provides the viewport, camera, and existing scene semantics. `RenderWorld` handles the rendering projection using ECS. The instance flow, shaders, and batch resources on the device are managed by the renderer. XRG describes task dependencies, and the use of MLIR optimization still needs to be explicitly enabled.

## Integrate a game

- In `.xr`, use `SceneView3D`, `Model3D`, and existing materials directly. The default renderer chooses between direct rendering, batch instancing, or GPU indirect rendering based on the device and data of the current frame. When the model is provided by the game's ECS, it can be updated using [SceneRows](../../crates/xrack-game/src/presentation.rs), just like in [Ironwood](../../examples/ironwood/lib.rs). Pass in a complete entity ID and row with the same order, and retain the row keys of surviving objects. If the repeated ID and number of rows do not match, an error will occur before writing. The interpreter host can continue to publish value snapshots.
- When using [GameRuntime](../../docs/open-world.md#unified-native-game-runtime), first register the content with `render.add_mesh(key, mesh)` or `render.add_asset(key, asset)`. Add `Model { prefab: key, transform }` and optional `RenderStyle` to the entity in the ECS. The game loop calls `render_frame`, with the original drawing function as the last parameter. When there is only one viewport, pass `None`. When there are multiple viewports, use `Some("view")` to specify a unique viewport ID. Different cameras require separate batchings.
- [Extractor](../../crates/xrack/src/engine/render/mod.rs) checks changes based on the ECS revision number. When members change, the assets, entity levels, and positions need to be rechecked. The first visible instance triggers allocation, and instances exceeding the capacity are automatically grouped. The last instance is reclaimed after leaving. The animation time can be advanced independently. `render_frame` merges mount names on [Temporary scene snapshot](../../crates/xrack/src/engine/viewport.rs), retaining the original models, HUDs, and custom extensions. `GameRuntime::frame` and manual batch APIs are still available.
- Two sources can coexist in the same viewport. The same object is only submitted once. The regular model retains its original materials, picking, deformation, and transparency paths. Resident assets have their own geometry, materials, and culling restrictions. Currently, no custom models are rewritten as resident batches.

### Resource ownership

[RenderAsset](../../crates/xrack/src/engine/native/mod.rs) provides the following interfaces.

| Content | Input and constraints |
| --- | --- |
| Static geometry | `mesh` supports triangular meshes and materials that can be represented, including unified transparency. The instance requires positive and uniform scaling. Complex custom materials remain in the native model. |
| LOD, Meshlet, and Hi-Z | `lods` selects geometries based on the pixel radius of the image, with the surrounding sphere covering all hierarchies. Mesh with more than 64 triangles is automatically clustered. `occluder(true)` is declared suitable for generating opaque geometries that can be occluded. |
| virtual texture | `texture` accepts root pages and on-demand paging functions. Data can be prepared using `TileDirectory`. If no texture is provided, a white constant page will be used by default. |
| GPU skeletal animation | `animated` reads glTF skinning nodes and segments, requiring an animation radius and a separate texture source. `RenderStyle.clip.fps = 1.` plays at the original speed. Explicit ECS animation clock takes precedence. |
| Dynamic lighting | `lighting` configures the illuminance volume, hierarchy, and follow-up strategy. `set_lighting` accepts `SceneLighting`. Use `set_light_group` when there is a need for cross-batch usage. |
| GPU particle | `particles` provides initial particle and dynamics parameters. Each opaque asset has only one emitter maintained in the first shard, and it remains with that asset. |

## Default execution and optional compilation

1. [View::describe](../../crates/xrack-core/src/forward_view.rs) declares the forward passes, inputs and weights once. The [native planner](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/mod.rs) feeds them to Rust `PassGraph`. The [XRG adapter](../bindings/rust/graph/view.rs) emits the same edges with compiler roles for shadow specialization. Both check that AO and geometry each stay contiguous, that geometry respects the `world.pre_color` producer when present, and that the forward pass precedes any display resolve. The [resident world](../../crates/xrack-renderer-wgpu/src/scene3d/world/graph/mod.rs) keeps its own subgraph and cache.
2. The view omits the cached AO in the production stage based on the dirty flag. It determines whether to generate the AO or shadows first, depending on the device capabilities and sampling costs. The general diagram for 17 to 32 lights can be used for fixed PCF-specific scenarios. The applicability of single directional light projection can be extended to 128 lights after actual testing. Both use [Naga IR](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/receiver.rs)-specific receivers. The custom extensions, captured materials, and incompatible materials are subject to their respective limitations.
3. [Mixed Instance Culling](MixedVisibility.md) retains the original rendering order, only culling the areas that meet the conditions. In the default automatic mode, sufficient instance data and computing power are required. For small scenarios, the original batch processing method can be used directly. `XRACK_XRG_CULL=off` can disable mixed culling, and `XRACK_XRG_VIEW=off` can disable forward graph optimization.
4. For applications, select [a renderer configuration](ImageGraph.md#application-builds). For the separate test target, build `xrg_renderer` with `--define=xrg_live=true`. The compiler may reorder independent producers. Both routes validate dependencies, indivisible regions, task coverage and shadow receiver compatibility. A failed or incompatible forward schedule falls back to Rust. Use `XRACK_XRG_DUMP=1` to inspect the selected plan.

### Lighting across stages and indirect draws

- `SceneGpu` holds native instance streams, grids, lights, occlusions, shadows, and the planner. `Receiver` unified the representation of the number of samples, light scope, and projection layout. The actual binding, pipeline cache keys, and warm-up use the same values.
- [DrawTable](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/draws.rs) describes the byte addresses of indirect commands. The culling in the classical model and mixed culling both use 20-byte commands. Resident instances, Meshlets, and shadow casting entities also use this table to calculate their respective starting addresses and stride, and share the final indirect drawing call. The storage layout of the original shaders remains unchanged.
- [The lights are uploading](../../crates/xrack-renderer-wgpu/src/scene3d/lighting/mod.rs) and [Shared lighting for surface and volume fog](../../crates/xrack-renderer-wgpu/src/scene3d/light_eval.wgsl) use the same 3840-byte mask. For 17 to 32 lights, a 20 × 3 × 16 grid of single-character cells is used. For 33 to 128 lights, a 10 × 3 × 8 grid of four-character cells is used. The grids only determine the set of candidate elements, while the decay and accumulation order remain unchanged for each light.
- For [MLIR cross-phase specialization](../lib/Dialect/XRG/Transforms/SpecializeReceiver.cc), check the dependencies of the real producers rendered in the forward direction. When a directional light projection candidate and a lighting mask are both supplied to the same receiver, and each has only one user, `xrg.single_shadow` can be exported. Multiple users or external outputs can prevent the special layout assumption. The Rust interface reverifies this conclusion. After allocating the atlas, it is necessary to check the actual projection parameters, layers, dimensions, and slots. Sub-rectangles, packaging depth, point light shadows, and cascading retention follow common paths.
- In [Naga IR reduced](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/receiver.rs), direct sampling is used, reusing the original coordinate function, offset tables, and the order of operations. The single-projection variant recognizes multi-word masks during runtime. When the number of dynamic lights exceeds 32, there is no need to switch to the ordinary shadow material. The shadow map is still generated, and optimized for general branches related to sampling.

## Three Ironwood comparisons

First, build `//examples/ironwood:frame_bench` with the same configuration before making changes. Copy the executable file to `$BASELINE`. Then, execute the following commands in the updated repository. `$OUT` is an empty report directory for now.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui //examples/ironwood:frame_bench
bin=$(bazel info bazel-bin)
tmp=$(mktemp -d)
cp "$bin/examples/ironwood/frame_bench" "$tmp/native"
bazel build --config=fast-ui --define=xrg_live=true //examples/ironwood:xrg_frame_bench
cp "$(bazel info bazel-bin)/examples/ironwood/xrg_frame_bench" "$tmp/mlir"
python3 -B benchmarks/mlir/ironwood.py --plain "$BASELINE" --native "$tmp/native" \
  --experimental "$tmp/mlir" --output "$OUT" --quiet --require-receiver \
  --check 16 --frames 48 --database "$OUT/frames.sqlite3"
```

The three modes operate in six permutations. Each process skips 110 simulation steps, followed by a warm-up of 16 frames, and statistics are taken for 48 frames. Each frame starts from before processing the input, including simulation, layout, command recording, submission, and waiting for the GPU to complete. The execution is offscreen, without display synthesis or vertical synchronization. The independent process checks the RGBA bytes from step 127 to 142 and the execution plan. The script checks the number of units per frame, number of enemies, rendering, instances, AO, and the workload of shadows. When `--quiet` encounters concurrent compilation or heavy searching, the entire group is discarded and re-measured.

In `summary.csv`, `saving` compares the median time spent on 48 frames for each group. `p50_ms` and `p95_ms` use all individual frames after the warm-up. `first_ms` reports the first rendered frame separately. This playback covers both regular viewports and ECS updates. The GPU animations, virtual textures, particles, lighting, and occlusions in the resident batch are verified by special cases such as [engine_test](../../tests/game/engine_test.rs).

### First unified path measurements on 2026-12-17

Apple M1 Max, Metal, `--config=fast-ui`. A total of 1,728 official frames. After warm-up, there are 288 frames per configuration and resolution. Each of the two resolutions has 16 frames for random selection. The RGBA values of the three groups are identical bit by bit. Twelve valid groups passed the load test, and another 3 groups failed due to background tasks.

| Resolution | Configuration | Median total time duration of 48 frames | Single Frame P50 | Single Frame P95 | Step 134: Median |
| --- | --- | ---: | ---: | ---: | ---: |
| 720p | Before the changes | 1024.69 ms | 19.94 ms | 30.26 ms | 48.65 ms |
| 720p | Default: Rust | 946.38 ms | 19.25 ms | 28.94 ms | 36.16 ms |
| 720p | Optional MLIR | 960.24 ms | 19.14 ms | 27.97 ms | 35.24 ms |
| 4K | Before the changes | 2254.94 ms | 46.08 ms | 55.14 ms | 74.78 ms |
| 4K | Default: Rust | 1828.90 ms | 36.98 ms | 45.57 ms | 51.79 ms |
| 4K | Optional MLIR | 1823.08 ms | 37.14 ms | 46.69 ms | 52.08 ms |

The default path has improved in both resolutions after the change. The median total time for 48 frames has decreased by 7.64% and 18.89% respectively. The differences between the old and new versions include view planning, receiver specialization, cache reuse, and model incremental updates. It is not possible to determine the benefits of each aspect separately from these three sets of experiments. The median waiting time for 4K GPU operations has decreased from 32.27 ms to 24.03 ms. However, this waiting time is also affected by CPU recording and queuing processes, so it cannot be directly considered as the GPU shading time.

Both new paths choose six tasks, execute AO first, and use 16 shadow samples for the receiver. Compared to the new version of Rust, MLIR's total time consumption in 720p increased by 1.46%, while in 4K it decreased by 0.32%. The direction of change for P95 in both resolutions is also different. This scenario does not show a consistent additional benefit of MLIR. The first draw is affected by the shader and the cache state. The experiment did not clear the cache. The data only represents the offscreen replay of this machine.

### 4K queue throughput

Keep the previous fast build `$BASELINE` and the generated `$tmp/native`. For the official build, `--config=fast-ui` is omitted. This configuration sets the optimization level of the generated UI to 0. The two official versions only differ in the renderer target. The link of the regular renderer still does not include the XRG compiler.

```sh
bazel build --define=xrg_live=true //examples/ironwood:frame_bench //examples/ironwood:xrg_frame_bench
bin=$(bazel info bazel-bin)
cp "$bin/examples/ironwood/frame_bench" "$tmp/prod"
cp "$bin/examples/ironwood/xrg_frame_bench" "$tmp/optprod"
python3 -B benchmarks/mlir/ironwood_queue.py --reference "$BASELINE" --fast "$tmp/native" \
  --native "$tmp/prod" --experimental "$tmp/optprod" --output "$OUT/queue" \
  --quiet --check 16 --frames 144
```

For [Frame Replay](../../examples/ironwood/frame_bench.rs), use `--queue-depth 2` or `--queue-depth 3` with [OffscreenQueue::submit_with_layout](../../crates/xrack-renderer-wgpu/src/frame/offscreen.rs). Follow the existing layout of the game, with each frame having its own target and completion marker. Empty the warm-up queue first, with the timing covering steps 127 to 270, including the last empty step. Image verification is performed in a separate process. `--queue-depth 0` retains the original serial timing method.

[Queue experiment](../../benchmarks/mlir/ironwood_queue.py) first compares RGBA8 hashes at steps 127–142 and 205–220. It then rotates four queue configurations and a separate serial baseline in balanced order. Each run covers 144 frames. Each step advances simulation by 50 ms, while replay submits work as fast as the device allows. Throughput measures sustained rendering capacity. It cannot establish the actual window presentation rate or guarantee input latency below 16.67 ms for each frame.

### Cross-stage optimization results on 2026-12-17

The same Apple M1 Max, using Metal technology, with the same resolution, sampling rate, 4K output, and game replay. The following data comes from three independent experiments.

**Previous version of the switches for comparison** uses the fast build binary retained in the previous version. Each configuration has six rounds, with 48 frames per round. When the forward planning and line incremental update are disabled, the average time is 2295.24 ms. Only adjusting the AO and shadows order takes 2292.11 ms. Enabling only the receiver specialization takes 1931.18 ms, which is a savings of 15.86%. When both are enabled, the time is 1943.60 ms. With warm-up, reuse, and global lighting simplified, the time is 1839.74 ms, and the hero camera switch time drops from 66.23 ms to 51.66 ms. Enabling line incremental update again results in 1848.84 ms. Line incremental update is valuable for ensuring the correctness of line identities, and this replay does not demonstrate that it reduces the time alone. The benefits of each method cannot be added together.

**This time's frame by frame completion time** measures the changes before and after the modification under the same rapid build configuration. Each item consists of six rounds, with 48 frames per round. This experiment is counted separately from the first round's historical replay.

| Resolution | The previous version defaults | This version uses Rust by default | This version of MLIR | Reduction in total time spent on default paths |
| --- | ---: | ---: | ---: | ---: |
| 720p | 856.44 ms | 791.44 ms | 801.49 ms | 7.59% |
| 4K | 1755.65 ms | 1290.89 ms | 1284.15 ms | 26.47% |

At 4K, the default path beat the preceding implementation in all six rounds. Median GPU wait fell from 23.57 ms to 14.02 ms. Full-frame P95 fell from 42.86 ms to 33.63 ms. Against the current default, optional MLIR was 0.52% faster at 4K and 1.27% slower at 720p. Both paths share the final Naga specialization and draw code.

Each configuration of **This time's 4K continuous replay** has four cycles, with 144 frames per cycle. In the official version, serial waiting is completed per frame, with a median of 23.03 ms per frame, and the P95 value being 28.43 ms. The official version allows 61.85 FPS when two frames are in transit, with the range of FPS being 61.81 to 61.90 FPS. When three frames are in transit, the default version achieves 61.62 FPS, while the MLIR version achieves 61.63 FPS. The two independent sequences, each containing 16 frames, include the camera transition at step 134 and the first appearance of the 33rd light at step 210. The frame hashing for all six configurations is consistent with the reference.

The official `--uhd --skip 110 --warmup 16 --queue-depth 2` version was extended to include three additional frames: `--frames 288` and `--frames 600`. In the first 288 frames, there were enemy units present, and the AO calculation was performed frame by frame. The average frame rate was 62.54 FPS. The 600 frames experiment achieved a frame rate of 68.89 FPS. After that, in the last 300 frames, there were only 15 rendering operations per frame, making it impossible to use this value to estimate the combat scenario. The benchmark did not change the queuing strategy of the actual window.

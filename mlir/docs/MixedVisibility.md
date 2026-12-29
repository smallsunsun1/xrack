# SceneView3D, GpuWorld and XRG

> For the current default path and new interfaces, refer to [Unified scenes](UnifiedScene.md). Historical measurements retain their original configurations.

## Responsibilities and integration choices

**Who provides the data for the scenario?** and `SceneView3D` are the viewports where three-dimensional content is placed in the application. `scene3d` is the Rust module within the renderer that handles camera, mesh, materials, lights, shadows, and postprocessing. In the same viewport, objects provided by the regular scene model can be rendered, as well as batches provided by `GpuWorld` extension.

**In what order are these tasks executed?** A render graph describes tasks, dependencies and resources. XRG is the experimental XRack representation and optimizer, comprising a Rust graph description, a reference planner and the `xrg` MLIR dialect. The graph compiler produces an execution plan. wgpu records and submits the GPU commands. With XRG disabled, the existing graph and submission path remain active.

```text
Application / game logic / ECS
    └── SceneView3D viewport
         ├── SceneModel, Model3D, Light3D and other scene content
         └── Extensions selected by render-extensions
              └── Batches registered with GpuWorld
                     ↓
        Depth, shadows, culling, color passes and postprocessing
                     ↓
        Default scheduling or XRG for supported subgraphs
                     ↓
                wgpu → GPU
```

The preparation and rendering of `GpuWorld` are executed within the viewport. The above diagram shows the hierarchy by responsibilities, with different rendering stages overlapping. `GpuWorld` can have its own sub-renderings, and XRG can also be used in regular viewports that are not registered as `GpuWorld`. The GPU context, game ECS, and render graph each have their own lifecycle.

- [Ironwood's viewport](../../examples/ironwood/ironwood.xr) constructs the scene through declarations like `for f in root.figures : Model3D`. The regular path uses GPU rendering, and native GPU culling and indirect rendering can also be performed. Currently, the game does not call `GpuWorld::register_scene`.
- [Example of registering and submitting an entry on GpuWorld](../../benchmarks/world/world_gpu_bench.rs) uses `register_scene` to create a batch. `app.set_extensions` passes the name to the viewport. `submit_scene` submits the frame data. The corresponding [SceneExtensionProbe](../../tests/rendering/custom/custom_render.xr) binds both the model and the extension at the same time.
- [Registration code](../../crates/xrack-renderer-wgpu/src/scene3d/world/mod.rs) calls the internal `register_world`. The extension prepares data in `prepare` and participates in color renderinging in `render_pre_color`. It is possible to enable native shadows for the viewport. The host needs to manage batch processing, animations, material mappings, virtual texture pages, and the registered objects of each individual camera. For more details, see [GpuWorld](../../docs/gpu-world.md).
- [World sub-graphs](../../crates/xrack-renderer-wgpu/src/scene3d/world/graph/mod.rs) uses its own plan by default. After enabling the experiment, the same job description [Projected onto XRG](../../crates/xrack-renderer-wgpu/src/scene3d/world/graph/live.rs) can be used. [Conventional forward view](ForwardView.md) and the instances in the following sub-charts can also be used independently with XRG. The existing [Window submission diagram](../../crates/xrack-painter/src/renderer/graph.rs) is still responsible for determining the order of submission at each stage of the window.

The game uses GPU rendering by default. Whether to use `GpuWorld` also depends on data organization. It is suitable for large batches of similar instances that can remain on the device for a long time. Converting a complete viewport to this extension requires handling semantics such as model identity, animation, pickback, transparent sorting, and resource loading. The existing `GameRuntime::render_frame` can automatically mount and recycle batches based on assets, maintaining a stable mapping between entities and instances. Any `SceneModel` can still retain its own materials and instance flows.

## XRG visibility subgraph

The experiment uses `//crates/xrack-renderer-wgpu:xrg_renderer`, in conjunction with `--define=xrg_live=true`. When there is no environmental switch, the original policy will be applied.

| `XRACK_XRG_CULL` | Behavior |
|---|---|
| Not set or `off` | Original CPU and native GPU culling rules |
| `auto` | The list of large compatible rigid instances can reuse existing indirect rendering results. Mixed scenes attempt splitting when there are at least 3,072 eligible instances. Ranges shorter than 8 lines remain in the regular path |
| `hybrid` | Force processing of batches that meet the constraints, to verify and measure small batches. If the data, equipment, or semantic conditions do not meet the requirements, continue with the regular drawing process |

1. [Instance Planning](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/mod.rs) uses the existing ordered geometric grouping. It selects the range of the same local bounding box, rigidity, no custom programs, and ordinary opaque triangular mesh. Skinning, deformation, transparency, non-zero instance extension data, and incomplete layer masks are retained for CPU visibility. Scenarios with older versions of large rigid indirect rendering conditions are prioritized over using the native path.
2. The short range can be up to 32 lines, and the long range is divided every 512 lines. [Scheduler](../bindings/rust/graph/view.rs) identifies active short and long computations and their indirect rendering as XRG tasks, and compiles and caches the dispatch. The order of computations can be changed, but the order of command indices and instances remains unchanged.
3. For [GPU program](../../crates/xrack-renderer-wgpu/src/scene3d/instances/visibility.wgsl), it uses the existing bounding boxes and six homogeneous clipping surfaces for determination. Each group operates with 32 threads, and the layout is stabilized through visible bit masks and prefix counts. Each batch has its own output area, and the number of instances of component commands is updated by the GPU. The mixed path remains shadowed, auxiliary depth, or complex objects, and their CPU visibility cannot be claimed to eliminate CPU culling for the entire frame.
4. **Incremental updates** has two levels. When there are no filter masks and no additional data streams, the mixed layout can be reused from existing instances, and the directly rendered segments will still be re-generated according to the current camera settings. The description and command tables are compared based on their actual content. Large native rigid paths can be directly reused with the same instance stream identity, camera clipping matrix, and indirect parameters, provided that there are no competing views in the current frame. Failed frames will be discarded. The second viewport uses independent write resources.
5. In [material status](../../crates/xrack-renderer-wgpu/src/scene3d/material.rs), operations that involve binding the same material group repeatedly are skipped within the same rendering state. The records are cleared when the pipeline is switched. The same shader but different textures or parameters still require their own bindings. There is no global reordering of materials that are not adjacent to each other.
6. This time, only the visual cones are processed. The existing cluster-level Hi-Z occlusion is applicable to permanent assets, and can be enabled through `RenderAsset::occluder` or underlying registration. For more details, see [UE 5.9 Comparison](UnrealRendering.md).

## Run the example

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui --define=xrg_live=true \
  //examples/ironwood:xrg_frame_bench \
  //crates/xrack-renderer-wgpu:xrg_renderer_test
bin="$(bazel info --config=fast-ui --define=xrg_live=true bazel-bin)"
out="$(mktemp -d)"
python3 -B benchmarks/mlir/culling.py --quiet \
  --game "$bin/examples/ironwood/xrg_frame_bench" \
  --tests "$bin/crates/xrack-renderer-wgpu/xrg_renderer_test" \
  --output "$out/runs"
```

[Script](../../benchmarks/mlir/culling.py) represents all six sequences of the three rotation strategies. `--quiet` is used for POSIX hosts that have `ps`. It periodically reads process names and, upon detecting a compiler, reruns the three sets of tests within the same sequence. The original logs that are excluded are kept in `overlaps`. This check cannot eliminate the impact of system thermal states, other GPU operations, or operating system dispatch.

Ironwood uses the same experimental binary and `XRACK_XRG_VIEW=prepared`, with the only change being the culling switch. The statistical range covers from the start of the game and layout updates to the frame when the GPU completes the task. The readback and timestamp of the main timer process are disabled. Each process has a warm-up of 16 frames, with 48 frames retained. The separate image check covers steps 127 to 142. Each group is compared against the simulation steps, units, number of enemies, AO, and shadows. The actual visible quantity for indirect rendering is written by the GPU, and does not replace the number of commands submitted by the CPU.

[Dense scenes](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/mod.rs) uses a 640×360 offscreen target, including instances that are alternately visible, mirror ordering, and various meshes. Each process is warm-up 16 times, with 64 warm-ups retained. The separate fixed camera scenes only change the ambient light, checking visibility reuse. It measures the time it takes for the viewport to be rendered to the GPU, and should be compared with the Ironwood endpoint that includes game updates and HUD.

## Local verification

Apple M1 Max, Metal. The table excludes compiler load. All 18 permutations completed. The 5 attempts with detected compiler activity were repeated in full. Other tasks and tests can still affect timing. Each column reports the median total time in milliseconds across 6 processes. Parentheses count paired wins against the same round with the new policy off. Negative values mean a slowdown.

| Workload | Off | Auto | Forced | Automatic savings | Forced savings |
|---|---:|---:|---:|---:|---:|
| Ironwood 720p | 1009.49 | 989.30 | 976.63 | 2.00% (3/6) | 3.25% (4/6) |
| Ironwood 4K | 1868.43 | 1831.43 | 1916.17 | 1.98% (4/6) | -2.55% (1/6) |
| 512 instance, move the camera | 32.77 | 34.04 | 61.15 | -3.86% (1/6) | -86.59% (0/6) |
| 2,048 instances, moving cameras | 33.20 | 32.75 | 56.61 | 1.35% (3/6) | -70.50% (1/6) |
| 8,192 instances, moving cameras | 93.60 | 67.49 | 68.50 | 27.90% (4/6) | 26.81% (4/6) |
| 8,192 instances, just changing the lighting | 77.85 | 67.73 | 68.45 | 13.00% (5/6) | 12.08% (5/6) |

- Ironwood's automatic strategy does not enable mixed culling. In the forced mode, 186 candidates were submitted in step 133, 99 short-range ones, 1 long-range one, and 107 indirect commands. The layout hit, and all 3 tables were reused. In step 134, the table data changed after focusing, with 5,716 bytes being uploaded. No duplicate material bindings were observed in the actual game. There were 16 complete frames for each of the two resolutions. The automatic and forced modes were compared with the off-mode 64 times, and the RGBA8 hash was consistent frame by frame.
- There is a significant additional overhead when forcing batch splitting for 512 and 2,048 instances. This is why there is a threshold for this. The 3,072 instance limit comes from the native path limit of the repository, and it has not been verified on multiple GPUs to determine its optimality.
- There are 8,192 instance-based camera scenarios that have successfully identified the native rigid path, but the visibility still needs to be recalculated. There is a significant fluctuation in this area, with only 4 rounds being faster. In the first batch of data affected by compilation interference, there was even a reverse change. It is not appropriate to attribute 27.90% to the new shader.
- With the camera fixed and only lights changing, the automatic mode reused indirect arguments and visible instances on every measured frame. It still issued 6 indirect draws per frame and avoided 4 redundant material bindings. Independent tests also covered camera and transform changes, gaps, two viewports and extra instance data.
- The current results are not sufficient to demonstrate that rewriting Ironwood entirely as GpuWorld can lead to an improvement in performance. In this comparison, all three configurations used the same conventional viewport, and the measurements were taken based on the culling and reuse strategies.

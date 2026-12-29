# Choosing XRG and XRS at runtime

The experimental renderer supports [SSAO workgroup dynamic optimization](DynamicWindows.md) and Bloom path selection. Bloom treats the first two levels of the pyramid as selection units. The three paths are original pixel rendering, two times of Compute dispatch, and one fusion dispatch using the workgroup's shared memory. The regular renderer does not link this logic.

## Configuration

When building the application for `//crates/xrack-renderer-wgpu:xrg_renderer`, specify `--define=xrg_live=true`. Set the environment variables before starting the process. All switches are disabled by default.

| Environment variables | Behavior |
| --- | --- |
| `XRACK_XRG_VIEW=prepared`, `tune`, `auto` | Enable warm-up and cross-stage reuse, select [Fixed policies, frame calibration, or recovery based on devices](FrameProfile.md) |
| `XRACK_XRG_FRAME_BUDGET` | Optional multiple viewports, UI layers, and temporary textures, all with a soft budget in bytes |
| `XRACK_XRG_CULL=auto` or `hybrid` | For regular viewports, select [Mixed instance and indirect rendering](MixedVisibility.md) based on workload, or force the batch that supports it to be used |
| `XRACK_XRG_VIEW=joint` | Joint planning [Front view](ForwardView.md), dispatch independent branches based on cross-device cost model, specializing in shadows and lighting sampling |
| `XRACK_XRG_EFFECTS=tune` or `auto` | For [Neighborhood effects](Neighborhood.md), choose the fusion depth online or use only static preliminary selection |
| `XRACK_XRG_EFFECTS=raster` or `tile` | Try recalculating the entire set of elements, or using collaborative computing for comparative measurement |
| `XRACK_XRG_EFFECT_BUDGET` | Optional special effect texture temporary budget, in bytes |
| `XRACK_XRG_EFFECTS=fuse` | Add [Cross-Shader Fusion](EffectFusion.md), eliminating the intermediate write-back for supported per-pixel effects |
| `XRACK_XRG_EFFECTS=mlir` or `rust` | Enable [Image dependency and texture lifecycle planning](ImageGraph.md) for intra-frame color effects |
| `XRACK_XRG_AO=tune` | For SSAO softening, choose 8×8, 16×4, or 32×4 workgroups |
| `XRACK_XRG_BLOOM=auto` | Only using static cost estimation, no additional queries are requested |
| `XRACK_XRG_BLOOM=profile` | Using the same estimation as the initial value, adjust using the online GPU timestamp |
| `XRACK_XRG_BLOOM=tune` | After the fusion path wins, then review the workgroup size |
| `XRACK_XRG_PROFILE_CACHE` | Optional cache directory for persisting measurement results for profiles and tunes |
| `XRACK_XRG_BLOOM=split` or `tile` | Forced selection of the corresponding feasible solution, facilitating re-measurement |
| `XRACK_XRG_TRACE=1` | Output sample numbers, workload, preliminary selections, execution paths, timing, and final decisions |
| `XRACK_XRG_MATERIAL=mlir` | Use XRS to perform Fresnel and GGX scalar calculations, independently of the Bloom switch |
| `XRACK_XRG_COMPILE=async` | Move the compilation work for custom effects, Bloom prefixes, and SSAO smoothing to [Back-end compilation](Workgroup.md#optional-background-compilation) |
| `XRACK_XRG_MATERIAL=import` | Importing Supported Scalar Functions from the existing WGSL into XRS |
| `XRACK_XRG_GRADE` and `XRACK_XRG_FUNCTIONS` | Postprocessing [WGSL color library and function list](Authoring.md) |
| `XRACK_XRG_POST=mlir` | Using [Per-pixel fusion](RenderGraph.md#xrs-per-pixel-operator-fusion)'s tone mapping and output encoding |

When GPU timestamps are not supported, `profile` and `tune` directly use the static scheme. When the size, format, device capabilities, or dispatch of Bloom do not meet [The premise of dividing into blocks](TileFusion.md) requirements, the original pixel rendering method is still used. There may be half-precision floating-point differences in adjacent paths, so the path should remain fixed when the output is required to be constant.

## Decisions shared by the graph and shaders

[Graph plan](../bindings/rust/graph/bloom.rs) represents extraction, each downsampling level and reconstruction as explicit SSA dependencies. Merging requires the previous destination contents. Overwriting does not. Once XRG has scheduled the output roots, [Identify the continuous filter chain](Workgroup.md#select-a-fusion-range-from-the-render-graph) checks for external consumers of intermediate results. [XRS filter](../bindings/rust/graph/tiles.rs) uses this information to decide whether to write back the first level. Later blend and overwrite operations follow the same plan. The staged path still writes the first level for the second stage to read.

[Divide into blocks/parts](../lib/Dialect/XRS/Transforms/TileFilters.cc) counts the sampling points in two stages after CSE, and outputs `xrs.taps`, the size of the workgroup, and the number of bytes of shared memory for each group. The cost estimator calculates the total workload for the first level of edges, taking into account the second-level sampling and the first-level write-back. The weights are based on the settings in [M1 Max control experiment](TileFusion.md), which serve as initial values for comparing different scenarios. The estimation does not consider the name of the graphics card or the specified resolution.

## Shared runtime feedback

In a live MLIR renderer, `XRACK_RENDER_OPTIMIZER=profile` enables the managed forward graph, AO and Bloom selectors together. To limit profiling to these three, set `XRACK_XRG_VIEW=tune`, `XRACK_XRG_AO=tune` and `XRACK_XRG_BLOOM=tune`. The [renderer scheduler](FrameGraph.md#shared-specialization) issues at most one experiment per frame across these families, plugins, geometry calibration and offline effects. Multiple completed GPU readbacks can arrive together.

XRS publishes up to three `xrs.candidate_groups` after checking filter footprints, lane count and shared memory, or after successful guarded window predication. The target revalidates the entire window entry and device dispatch limits. Changing a Bloom group requires lowering its own halo, barrier and binding plan. The renderer requests those programs only after tile fusion wins. A pending or failed pipeline never receives credit for the fallback's timing.

The forward comparison controls receiver specialization, early AO or geometry and eligible submission overlap together. It accepts a measurement only when the predicted graph matches the submitted one. Once the graph and both local selectors stabilize, the [joint comparison](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/joint.rs) tests the two local winners against their measured runners-up together. It rejects missing, duplicate or changed members. This bounded search does not enumerate every combination. The forward strategy requires both a receiver and an ordering alternative. AO and Bloom can still run their joint comparison in a single-light scene. If only cached local winners are known, joint exploration waits for fresh measurements of the alternatives.

Inspect `renderer.specialization_feedback()` for candidate labels, kernel and frame medians, deferrals and rejected samples. Set `XRACK_XRG_VIEW=auto` to read the measured frame choice without starting a new frame search. Fixed paths remain available. The ignored GPU test `benchmark_compiled_families` alternates the previous independent selectors with the shared schedule, using the same device and moving camera. Run with the three tune switches above, one test thread and a fresh process per round. Each `mix` row contains frame index, arm (0 independent, 1 shared), CPU submission, completion, GPU span, Bloom span and AO softening in nanoseconds.

## Standalone Bloom encoders

For [selector](../bindings/rust/graph/adaptive.rs), each Bloom instance within each device can maintain up to 16 workloads. The most recently used entries are prioritized for retention. The keys include input dimensions, high-quality switches, first-level write-back, and channel-by extraction modes. Continuous parameters such as brightness are kept uniform, and no new shaders will be generated when they change. By default, these settings are only saved within the current process. After setting the cache directory, [Cross-process reuse](Workgroup.md#workgroup-search-and-cross-process-caching) can be used.

1. Each path is warm-up once, and then six permutations of three schemes are used to collect six rounds of paired samples. During actual rendering, only one scheme is executed at a time, and the current task is not redrawn in the same frame. The current scheme continues to be used during the wait for data period.
2. The median time of the candidate solution must be more than 5% lower than that of the current solution, and it must win at least four out of six rounds to proceed to the review. Only then will these two solutions be compared. Four new samples will be used, with the AB and BA sequences alternating. The candidate solution must win at least three more rounds and maintain a median time advantage of more than 5% before a switch can occur. The initial evaluation may be affected by cache, frequency changes, or other tasks, so the initial sample will not be reused in the review.
3. After entering a stable period, the current solution is checked every approximately 60 calls. If the performance is 25% slower than the benchmark for two consecutive times, a new comparison will be performed. Even if there is no significant slowdown, other solutions will be rechecked after approximately 600 calls.
4. [Timer](../../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/profile.rs) is calculated from the first Pass to the last Pass. Adjacent Pases may overlap on the GPU, so each pair of start and end times needs to be verified separately. The CPU submission time is not compared. When viewport statistics are enabled, timestamps from the same batch are read. In other cases, up to three asynchronous readback slots are used. Sampling is skipped when the GPU is busy. The rendering code does not submit additional commands, nor does it wait for the GPU to complete.
5. Late or eliminated sample numbers will be ignored. If a sample remains unprocessed after 120 polling attempts, the old buffer for that sample will be discarded. Samples with intervals of zero, failures, or durations exceeding one second will be treated as invalid samples. If an invalid sample persists for three consecutive times, sampling will be paused for 60 times.

[Device cache](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/tiles/mod.rs) stores XRG dispatch, XRS program, Compute pipeline, and texture binding. When exploring a solution for the first time, it may still be necessary to drive the construction of the pipeline. Measure the CPU time spent on pipeline construction, and consider using a static solution when aiming for first-time rendering latency.

## PBR evaluation

[Material graph](../bindings/rust/graph/material.rs) constructs two functions using parameters generated by TableGen, FP32 constant values, addition, subtraction, multiplication, and division operations, as well as maximum value and square root operations. It runs in standard CSE. [Naga linker](../bindings/rust/graph/naga_ir/mod.rs) checks the function signatures and rejects parameters that go out of bounds and non-finite constants. [pipeline mesh](../../crates/xrack-renderer-wgpu/src/scene3d/pipeline/mod.rs) links these two functions in standard and compact mesh shaders. Other material sampling, lighting loops, and effects are still handled by the original WGSL.

## Reproduce the experiment

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true --test_output=errors \
  --test_env=XRACK_XRG_BLOOM=profile --test_env=XRACK_XRG_MATERIAL=mlir \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test

bazel build --config=fast-ui --define=xrg_live=true \
  //crates/xrack-renderer-wgpu:xrg_renderer_test //crates/xrack-renderer-wgpu:xrs_pixels_test
bin="$(bazel info --config=fast-ui bazel-bin)/crates/xrack-renderer-wgpu"
XRACK_XRG_TRACE=1 XRACK_XRG_PROFILE_BENCH=1 "$bin/xrg_renderer_test" \
  --nocapture --test-threads=1 adaptive_bloom
"$bin/xrs_pixels_test" --nocapture material_fp32_matches_scene_library
```

The expansion comparison covers five groups of inputs. After each group is calibrated, it is checked for stability for four consecutive calls, followed by 12 rounds of static and online scenarios. The `holdout` row records the width, height, high-quality switch, number of rounds, static path, online path, and the GPU nanoseconds of both. Independent comparisons are only performed within the benchmark test. The material test uses 65,536 groups of inputs, and `XRACK_MATERIAL_DUMP` is set as the existing directory to save the MLIR and Naga functions before and after optimization.

## Metal calibration and independent validation

2026-12-16: On Apple M1 Max, 5 new processes are used, each running 5 sets of HDR inputs that do not require a fullscreen display. The timing recorded by the real Bloom pyramid only covers the highlighting process and the initial downsampling step. After each decision-making process, 12 pairs of independent samples are additionally collected, for a total of 300 pairs. The following changes refer to the median value of the ratio of online processing time to static time, minus one. Negative values indicate that the online solution is faster.

| Input | Static path | The switch is completed | All 60 pairs | Post-switch samples |
| --- | --- | ---: | ---: | ---: |
| 256 × 128 ordinary | Split | 5/5 changed to Tile | −27.44% | −27.44% |
| 1920 × 1080 Normal Resolution | Split | 0/5 | −0.78% | None |
| 1920 × 1080 high-quality resolution | Tile | 3/5 has been changed to Split | −2.96% | −3.40% |
| 3840 × 2160 Normal | Raster | 4/5 has been changed to “Split” | −1.99% | −2.08% |
| 3840 × 2160 high quality | Raster | 0/5 | +0.13% | None |

In 25 calibrations, 13 cases went through a second review, 12 cases involved switching, and 1 case kept the original plan. The median of the independent tests for the 12 groups that switched was lower, but among the 144 pairs of individual samples, only 119 pairs showed an increase in speed. 5% is the threshold for making decisions, and it cannot guarantee future improvements. There was also some variation in the results of the two rounds of measurements along the same path. During the testing period, the machine had other construction loads, and the results reflect the device's state at that time. It is not possible to directly infer the benefits of the frame for other platforms or the entire game.

The test requires explicit waiting once every three submissions, simulating multiple frames in transit. The first decision usually occurs at the 56th or 80th invocation starting from 0. The actual time required depends on the asynchronous feedback delay. The above tests do not include the initial exploration and GPU pipeline creation costs. Short scenarios need to be evaluated separately. In the material comparison, the results of Fresnel and GGX, each with 65,536 sets of FP32 data, are identical bit by bit to the original functions. Therefore, it is not possible to infer the performance of a complete material pipeline based on this.

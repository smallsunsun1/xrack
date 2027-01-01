# Choosing XRG and XRS at runtime

XRG schedules passes and XRS generates equivalent kernels. The [runtime controller](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/controller.rs) selects a legal candidate using the device budget and GPU timestamps. A Bloom prefix can use raster work, separate compute dispatches or a fused workgroup-memory kernel.

## Configuration

Bazel enables live MLIR on supported desktop targets by default. Use `--config=render-aot` to ship precompiled plans without the live compiler. See [application builds](ImageGraph.md#application-builds). Set overrides before creating the first renderer. Automatic forward, AO, Bloom and custom effect selection uses in-memory profiles. [MLIR cost policies](../lib/Dialect/XRG/Transforms/Policy.mlir) supply the static choices. A writable `XRACK_XRG_PROFILE_CACHE` directory enables persistence and `XRACK_RDG_ADAPTIVE=0` disables managed comparisons while keeping the static choices. The Bloom path controller suspends its drift probes during workgroup calibration so each sample represents one change.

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
| `XRACK_XRG_EFFECTS=mlir` | Apply [XRG image planning](ImageGraph.md) to eligible authored effects without requesting XRS fusion. |
| `XRACK_XRG_AO=tune` | For SSAO softening, choose 8×8, 16×4, or 32×4 workgroups |
| `XRACK_XRG_BLOOM=auto` | Only using static cost estimation, no additional queries are requested |
| `XRACK_XRG_BLOOM=profile` | Using the same estimation as the initial value, adjust using the online GPU timestamp |
| `XRACK_XRG_BLOOM=tune` | Compare longer legal cascades, or tune workgroup size for a winning two-level tile |
| `XRACK_XRG_PROFILE_CACHE` | Optional cache directory for persisting measurement results for profiles and tunes |
| `XRACK_XRG_BLOOM=split` or `tile` | Forced selection of the corresponding feasible solution, facilitating re-measurement |
| `XRACK_XRG_TRACE=1` | Output sample numbers, workload, preliminary selections, execution paths, timing, and final decisions |
| `XRACK_XRG_MATERIAL=mlir` | Use XRS to perform Fresnel and GGX scalar calculations, independently of the Bloom switch |
| `XRACK_XRG_COMPILE=async` | Also prepare custom effects in the background. The automatic policy already prewarms optional AO and Bloom kernels. `sync` waits for compilation on first use. |
| `XRACK_XRG_MATERIAL=import` | Importing Supported Scalar Functions from the existing WGSL into XRS |
| `XRACK_XRG_GRADE` and `XRACK_XRG_FUNCTIONS` | Postprocessing [WGSL color library and function list](Authoring.md) |
| `XRACK_XRG_POST=mlir` | Using [Per-pixel fusion](RenderGraph.md#xrs-per-pixel-operator-fusion)'s tone mapping and output encoding |

When GPU timestamps are not supported, `profile` and `tune` directly use the static scheme. When the size, format, device capabilities, or dispatch of Bloom do not meet [The premise of dividing into blocks](TileFusion.md) requirements, the original pixel rendering method is still used. There may be half-precision floating-point differences in adjacent paths, so the path should remain fixed when the output is required to be constant.

## Decisions shared by the graph and shaders

[Graph plan](../bindings/rust/graph/bloom.rs) represents extraction, each downsampling level and reconstruction as explicit SSA dependencies. Merging requires the previous destination contents. Overwriting does not. Once XRG has scheduled the output roots, [Identify the continuous filter chain](Workgroup.md#select-a-fusion-range-from-the-render-graph) checks for external consumers of intermediate results. [XRS filter](../bindings/rust/graph/tiles.rs) uses this information to decide whether to write back the first level. Later blend and overwrite operations follow the same plan. The staged path still writes the first level for the second stage to read.

[Divide into blocks/parts](../lib/Dialect/XRS/Transforms/TileFilters.cc) counts the sampling points in two stages after CSE, and outputs `xrs.taps`, the size of the workgroup, and the number of bytes of shared memory for each group. The cost estimator calculates the total workload for the first level of edges, taking into account the second-level sampling and the first-level write-back. The weights are based on the settings in [M1 Max control experiment](TileFusion.md), which serve as initial values for comparing different scenarios. The estimation does not consider the name of the graphics card or the specified resolution.

## Shared runtime feedback

In a live MLIR renderer, `XRACK_RENDER_OPTIMIZER=profile` also opts into profiling compiler-generated effects. To limit profiling to these three, set `XRACK_XRG_VIEW=tune`, `XRACK_XRG_AO=tune` and `XRACK_XRG_BLOOM=tune`. The [renderer scheduler](FrameGraph.md#shared-specialization) issues at most one experiment per frame across these families, plugins, geometry calibration and offline effects. Multiple completed GPU readbacks can arrive together.

XRS publishes up to three `xrs.candidate_groups` after checking filter footprints, lane count and shared memory, or after successful guarded window predication. The target revalidates the entire window entry and device dispatch limits. Changing a Bloom group requires lowering its own halo, barrier and binding plan. The renderer requests those programs only after tile fusion wins. A pending or failed pipeline never receives credit for the fallback's timing.

The forward comparison controls receiver specialization, early AO or geometry and eligible submission overlap together. It accepts a measurement only when the predicted graph matches the submitted one. Once the graph and at least two participating local selectors stabilize, the [joint comparison](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/joint.rs) tests combinations of the local winners and their measured runners-up. The participating stages are AO smoothing, screen lighting (SSR and GI) and highlight extraction (Bloom or Bloom with flare). The comparison key includes the active stages, their workload identities and the choices under test. It rejects missing, duplicate or changed members. Two active stages yield four combinations, and three yield eight. The first round compares all local winners against all runners-up. Each subsequent round keeps the incumbent and tests up to two untried combinations. This costs three or seven paired comparisons when uninterrupted. The final round stays active for drift checks. Each frame can carry only one calibration measurement. Frame history records the submitted choice under `joint_trial` when the expected stages and applied choices match. The controller stores the complete medians for each local candidate set. The forward selector can compare two plans when only receiver specialization or only pass reordering is available. With both opportunities it also tries the receiver-only plan. AO and Bloom can run a joint comparison independently of that search. Whole-frame challengers must win at least five of six measured pairs. After at least three complete pairs, two losses rule out a win, so the scheduler can end the round early. `Feedback::avoided` counts omitted calibration turns. The six-pair kernel and frame-veto comparisons still run in full.

For cross-launch reuse, set `XRACK_XRG_PROFILE_CACHE` to an application-owned directory. Start a live renderer in `profile` mode, then use `auto` with the same directory and profile tag. The managed cache stores a bounded set of 64 numeric records, including the incumbent, timing baseline, view signature and all measured kernel medians. Each record is checked against the device, engine and program identities and current eligibility. The first draw establishes the scene shape. Later draws can replay a complete sequence of cached rounds. A missing round or changed member keeps local choices in force while the automatic policy fills the gap. The explicit `XRACK_XRG_VIEW=auto` override only replays measured joint choices. `joint_replay` and `joint_trial` identify the path taken in frame history. Device-local kernels can still perform periodic drift probes.

The ignored `tune_screen_with_highlights` tests exercise the 4- and 8-combination searches. Use a fresh directory for the profile process and set `XRACK_TEST_REPLAY=1` only in the second process. This checks that every participating family was restored and no new joint measurement was necessary.

Inspect `renderer.specialization_feedback()` for candidate labels, kernel and frame medians, deferrals and rejected samples. Set `XRACK_XRG_VIEW=auto` to read the measured frame choice without starting a new frame search. Fixed paths remain available. The ignored GPU test `benchmark_compiled_families` alternates the previous independent selectors with the shared schedule, using the same device and moving camera. Run with the three tune switches above, one test thread and a fresh process per round. Each `mix` row contains frame index, arm (0 independent, 1 shared), CPU submission, completion, GPU span, Bloom span and the AO interval in nanoseconds.

The ignored `measure_joint_view_against_static_schedule` test starts a live renderer without a persistent cache. It alternates 384 pairs of frames with the same moving camera, 120 meshes, 20 lights, an active directional shadow, AO, SSR, GI, Bloom and lens flare. The reference uses a shared receiver trace, separate AO passes, MRT extraction and separate scratch pools. The second renderer chooses its own programs. The test requires all eight joint masks and six exact image comparisons including shadow resolution changes. Use `XRACK_TEST_HD=1` for 1080p and rotate `XRACK_EFFECT_ROUND` between processes. Separate startup, search and stable intervals when reporting results.

Standalone Bloom and flare counters record physical commands. `SceneDrawStats::bloom_tile_savings` and `lens_flare_tile_savings` count raster reductions eliminated by a fused tile kernel. Use `bloom_stages()` and `flare_highlight_stages()` to compare logical stages when the winning program changes between views. Multi-target sharing is reported separately in frame events.

### Stable workloads and long Bloom chains

AO evaluation and softening use the reflected [two-kernel plan](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion/pair.rs) on a full refresh. A cache hit, partial update or softening-only change retains its own dispatch path. The paired interval includes both kernels. Workgroup keys distinguish independent softening from a combined recording and include the evaluation mode and sample count. `shared_ao_filter` checks cache transitions, output pixels, depth producers and the forward consumer.

AO windows cache their compiled candidate list per radius and extent. Bloom caches the device estimate and candidate key for the most recent extent, quality, writeback, extraction mode and level mask. Stable decisions reuse the winning choice until the next scheduled confirmation. Pending results, drift, expiry and rejected programs return to the normal controller. The fast path never replays a timing ticket or a completed comparison event.

When XRG finds an unobserved interior level, the Bloom graph can compare its current prefix plus raster reductions against one fused three- or four-stage dispatch. The final dimensions must divide exactly by the cumulative stride. The first result can still be exported for reconstruction. XRS validates the full footprint and storage budget again before the renderer uses a candidate. A four-stage low-quality 4×4 tile needs 43,200 bytes of shared memory. Unsupported variants fall back. Reconstruction overwrites unselected levels without reading or blending their old values. Reconstruction targets are still allocated.

For the mixed comparison use `XRACK_TEST_PREVIOUS=1` with `benchmark_compiled_families` to keep both arms on shared scheduling and bypass the stable cache and longer graph search on arm 0. Add `XRACK_TEST_SPARSE=1` for a four-level mask of 9, or `XRACK_TEST_SINGLE_LIGHT=1` to isolate scheduling without receiver specialization. These switches only affect tests.

The comparison always emits exactly 256 pairs of `mix` rows, including cold frames. The summary reports how many pairs encountered a pending compilation. If a required family has yet to finish, the test can use one additional validation pair per blocked pair, up to 256. These pairs never appear in the timing series. The test still requires every family to complete and checks both model poses against the reference pixels.

### Common highlights for Bloom and lens flare

The [shared prefix](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/shared.rs) applies when the two effects use the same HDR source, thresholds, gain, bleed, channel mode and filter quality with different dense pyramid depths. Equal settings reuse the complete result as before. Sparse masks or differing parameters run independently.

The longer pyramid supplies the raw levels of the shorter branch. The branch copies just the blend destinations it needs, then uses the same expansion pipeline before the long branch overwrites those levels. Both display outputs honor retained-view leases. The GPU selector compares whole frames to include the extra texture copies. For five Bloom levels and three flare levels the shared path uses 11 render passes and two copies in place of 14 render passes. `shared_highlights_compare_pixels_and_time` checks both depth orders and compares the two paths on alternating frames.

### Shared screen-space lighting

The [immutable graph](FrameGraph.md#shared-immutable-expressions) checks whether reflections and indirect lighting can reuse the pixel address, nearest sample, surface metadata and reconstructed view position. With equal trace grids, full packed metadata and four supported HDR attachments the renderer compares a combined draw against separate SSR and GI draws. Both return separate color and guide textures. Indirect occlusion shares the GI rays. Denoising, extra bounces and compositing retain their normal dependencies. Unsupported layouts and differing grids use separate draws.

The combined choice starts first on eligible timestamp-capable devices. Inspect `SSR + GI` in the specialization report. `shared_screen_receivers_compare_pixels_and_time` exercises both choices and a mismatched-grid fallback. Add `XRACK_TEST_HD=1` for 1080p.

A viewport Hi-Z result can feed triangle visibility and directional shadow demand. The latter can reject a whole aligned 32×32 region only when its nearest bound is exactly clear. Partial tiles retain the original sampling rule. Reversed depth, unaligned scissors, missing mips and incompatible extents bypass this shortcut. A standalone AO prepass and the later opaque lighting resolve have different depth versions and retain distinct inputs.

## Standalone Bloom encoders

Standalone encoders keep up to 16 workload identities per device in the [timing adapter](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/timing.rs). It sends accepted GPU samples to the same [paired comparison](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/race.rs) used by the frame controller and compute queues. Size, quality, first-level writeback and channel mode distinguish workloads. Continuous brightness remains a uniform.

1. Warm the three candidates before collecting matched pairs. Only one candidate runs per invocation. A deferred pipeline consumes neither its warm-up nor a measured sample.
2. Each challenger normally needs five of six wins and at least a 5% median improvement. Responsive comparisons can also select a gain above 2% if all six pairs agree. A standalone change needs an independent confirmation against the published winner.
3. A stable path takes a periodic measurement every 16 eligible calls. Three sustained deviations cause a new trial. Measured confirmations can extend the hold for a stable workload.
4. [Timer](../../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/profile.rs) is calculated from the first Pass to the last Pass. Adjacent Pases may overlap on the GPU, so each pair of start and end times needs to be verified separately. The CPU submission time is not compared. When viewport statistics are enabled, timestamps from the same batch are read. In other cases, up to three asynchronous readback slots are used. Sampling is skipped when the GPU is busy. The rendering code does not submit additional commands, nor does it wait for the GPU to complete.
5. Reject late, missing, zero and excessively long timestamps. Repeated invalid samples trigger a bounded pause. A provisional winner never replaces the published choice after an invalid confirmation.

[Device cache](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/tiles/mod.rs) stores XRG dispatch, XRS program, Compute pipeline, and texture binding. When exploring a solution for the first time, it may still be necessary to drive the construction of the pipeline. Measure the CPU time spent on pipeline construction, and consider using a static solution when aiming for first-time rendering latency.

## PBR evaluation

[Material graph](../bindings/rust/graph/material.rs) constructs two functions using parameters generated by TableGen, FP32 constant values, addition, subtraction, multiplication, and division operations, as well as maximum value and square root operations. It runs in standard CSE. [Naga linker](../bindings/rust/graph/naga_ir/mod.rs) checks the function signatures and rejects parameters that go out of bounds and non-finite constants. [pipeline mesh](../../crates/xrack-renderer-wgpu/src/scene3d/pipeline/mod.rs) links these two functions in standard and compact mesh shaders. Other material sampling, lighting loops, and effects are still handled by the original WGSL.

## Reproduce the experiment

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --config=render-mlir --test_output=errors \
  --test_env=XRACK_XRG_BLOOM=profile --test_env=XRACK_XRG_MATERIAL=mlir \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:texture_budget_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test

bazel build --config=fast-ui --config=render-mlir \
  //crates/xrack-renderer-wgpu:texture_budget_test //crates/xrack-renderer-wgpu:xrs_pixels_test
bin="$(bazel info --config=fast-ui bazel-bin)/crates/xrack-renderer-wgpu"
XRACK_XRG_TRACE=1 XRACK_XRG_PROFILE_BENCH=1 "$bin/texture_budget_test" \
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

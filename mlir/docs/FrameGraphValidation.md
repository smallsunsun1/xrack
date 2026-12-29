# Render graph verification

This is a coverage and measurement record for XRack. [Epic's RDG overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/render-dependency-graph-in-unreal-engine) describes engine-wide dependency analysis, scheduling, allocation and inspection. The results here compare two XRack implementations on one machine. They do not compare frame times with Unreal Engine.

## Coverage

| Capability | Exercised path | Scope of the evidence |
| --- | --- | --- |
| Dependency analysis | [FrameGraph](../../crates/xrack-renderer-wgpu/src/rdg/mod.rs), resource versions, explicit edges, imports and exports | Undeclared operations inside a native callback remain the caller's responsibility. |
| Culling | Backward reachability after writes, before resource placement | The managed plugin test removes a dead shader and retains the consumer. |
| Shader reflection | [Naga](../../crates/xrack-renderer-wgpu/src/rdg/reflection/mod.rs), reachable entries and minimum buffer sizes | Device validation checks format and complete pipeline compatibility. |
| Subresources | Buffer byte intervals, layer and mip ranges, per-range discard and initialization | The shadow atlas registers array and layer views. Unknown view ranges remain separate. |
| Transient storage | [HeapArena](../../crates/xrack-renderer-wgpu/src/rdg/heap/mod.rs), aligned offsets, private images, cross-region handoff | Selected color and depth formats, mip chains, arrays and MSAA attachments on Vulkan and DX12. Pinned and externally retained resources stay outside the heap. |
| Pass merging | [BatchPlan](../../crates/xrack-renderer-wgpu/src/rdg/batch/mod.rs) and [ComputeChain](../../crates/xrack-renderer-wgpu/src/rdg/kernels.rs) | The draw tests cover loaded color and depth, 4× MSAA and a final resolve. The compute paths include AO, visibility, particles, GI, shadow fitting and managed plugins. |
| Async compute | [Automatic placement](../../crates/xrack-renderer-wgpu/src/rdg/overlap/automatic.rs) with separate first-use waits | Private storage producers, full-buffer transforms and read-only snapshots. No arbitrary texture exchange or Vulkan cross-family transfer. |
| Split barriers | Vulkan events and DX12 paired transitions | Applies at eligible native heap ownership changes. Ordinary resources remain under wgpu synchronization. |
| CPU recording | [Weighted partitioning](../../crates/xrack-renderer-wgpu/src/rdg/workers.rs), preparation and parallel command recording | Recorded commands retain graph order. Opaque host code is never assumed thread-safe. |
| Frame coverage | Forward bindings, shadow layers, AO, screen lighting, high dynamic range effects, custom effects, world resources and submission | Capture spans multiple domains. Executable linking is narrower, including the lighting-to-highlight handoff. |
| Inspection | [Frame history](../../crates/xrack-renderer-wgpu/src/rdg/inspect/history.rs), [Perfetto export](FrameGraph.md#inspect-dependencies-in-perfetto), resource lifetimes, queue and heap events | Timed path weights require a complete matching timeline. A fallback path is ranked by number of passes. |
| Shader fusion | Shared SSR/GI receiver work, MRT Bloom and flare, pure independent filter chains | Guarded by equivalent sample grids, formats, shader effects, output budgets and measured performance. |
| GPU specialization | Local decisions, 4- and 8-way joint comparisons, cold start, cached replay and drift | Fresh automatic launches use in-memory learning. A writable profile directory enables cross-process reuse. |
| Compiler transforms | [MLIR image rewrites](../lib/Dialect/XRG/Transforms/Images.cc) and [Rust parity tests](../bindings/rust/graph/images.rs) | Non-adjacent fusion cannot cross an impure region, preserved intermediate or storage hazard. |

## Mixed scene

Windows 11 build 26100, GeForce RTX 4080, driver 580.88, Core i7-14700KF. The [paired benchmark](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/mixed.rs) renders 120 meshes and 20 lights with a moving camera. Both paths use the same directional shadow, AO, SSR, GI, Bloom and flare settings. The reference already shares the screen trace and the first highlight extraction. It records separate AO passes and uses disjoint scratch pools. The automatic path can choose programs and reuse scratch. Each frame waits for GPU completion. The program verifies shadow depth work on both renderers and the presence of every legal joint mask.

Five processes per configuration alternated 384 pairs on one device per process. The history selected an initial winner between frames 187 and 277 inclusive. The table pools the final 64 pairs from each process. Durations are microseconds between the first and last recorded GPU timestamp. These measurements exclude presentation. The sum of kernel times can differ from the elapsed interval.

| Backend | Size | Reference P50 | Automatic P50 | Decrease | Reference P95 | Automatic P95 | Faster per-process P50 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vulkan | 1280 × 720 | 416.768 | 389.120 | 6.63% | 644.096 | 394.240 | 5 / 5 |
| Vulkan | 1920 × 1080 | 751.104 | 723.968 | 3.61% | 940.032 | 1022.976 | 5 / 5 |
| DX12 | 1280 × 720 | 348.160 | 343.040 | 1.47% | 358.400 | 352.256 | 5 / 5 |
| DX12 | 1920 × 1080 | 693.248 | 687.104 | 0.89% | 706.560 | 995.328 | 5 / 5 |

The final 64-pair interval showed a P95 increase at 1080p on both backends. Startup was noisy too. Across the first 64 pairs at 720p on DX12, P50 increased by 1.35% and P95 rose from 2462.720 to 2795.520 µs. At 1080p on DX12 the pooled startup median fell by 10.12%, while the median of the individual paired percentage decreases was 0.64%. Other compilation activity and GPU frequency changes can affect results. Recheck startup and steady state separately on each target machine.

### Longer 1080p runs

A separate test used five fresh processes per backend, each rendering 1,344 frame pairs. The first 320 pairs were excluded in every run. This leaves 5,120 pairs per backend. One DX12 process first settled at frame 357, so the sample includes the end of calibration for that process. Absolute times and GPU clocks vary between runs.

| Backend | Reference P50, µs | Automatic P50, µs | P50 decrease | Reference P90, µs | Automatic P90, µs | Reference P95, µs | Automatic P95, µs | Reference P99, µs | Automatic P99, µs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Vulkan | 754.688 | 726.016 | 3.80% | 768.000 | 907.264 | 1041.408 | 1033.216 | 1073.152 | 1048.576 |
| DX12 | 696.320 | 689.152 | 1.03% | 707.584 | 717.824 | 986.112 | 980.992 | 1029.120 | 1025.024 |

The median improved in all ten processes. The pooled P90 increased by 18.13% on Vulkan and 1.45% on DX12. P95 improved in four of five Vulkan processes and three of five DX12 processes. These runs establish a repeatable median improvement on the measured workloads. Tail latency remains variable.

On each API, four out of five individual runs had a lower P90. The pooled Vulkan P90 lands near a steep change in the distribution. The number of spans above 850 µs grew from 466 to 523 out of 5,120. The first process accounted for 51 of the 57 additional spans. Counts above 1 ms went from 320 to 328 on Vulkan and 231 to 246 on DX12. These two thresholds describe the observed samples. The selector does not use them. The measurements alone do not distinguish scheduling effects from frequency changes or other work on the device.

### Independent 1080p repeat

A further five fresh processes per backend each rendered 2,368 alternating pairs. This time backend order alternated across rounds too. The fixed window covers frames 321 through 2,368, after all ten controllers first chose a program. No process was dropped. All 60 additional RGBA8 image comparisons were exact.

| Backend | Pairs | P50 µs | P90 µs | P95 µs | P99 µs | Faster pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vulkan | 10,240 | 750.592 → 722.944 | 1059.840 → 1033.216 | 1375.232 → 1346.560 | 1510.400 → 1462.272 | 9,127 |
| DX12 | 10,240 | 693.248 → 687.104 | 710.656 → 710.656 | 1014.784 → 1005.568 | 1349.632 → 1337.344 | 7,934 |

The reference appears first. Automatic scheduling reduced GPU P50 by 3.68% on Vulkan and 0.89% on DX12. CPU submission P50 fell by 3.66% and 4.88%. P50 from CPU start to GPU completion fell by 3.45% and 2.55%. The automatic GPU median improved in all ten processes. The change in pooled P90 varied across experiments. Both sets of results matter when evaluating the tail.

## Cross-process selection

Five additional pairs of fresh 1080p processes per backend used the automatic policy. Each first process learned with an empty, distinct profile directory. Each second process reused that directory. The median frame number of the first complete joint decision fell from 197 to 4 on Vulkan and from 201 to 8 on DX12. The five DX12 replays became available on frames 7, 58, 8, 57 and 7. Every replay restored all three eligible local programs before using a joint choice. None started a fresh joint trial first. The timing includes waiting across frames for the compiled alternatives to become resident.

## Independent checks

* The 13-to-9 pass highlight comparison reduced the 1080p offscreen GPU span by 14.02% on Vulkan and 4.04% on DX12. AO evaluation plus softening reduced it by 5.45% and 1.52% in a different scene. The effects cannot be added together.
* Both backends read back four colors correctly when two simultaneous images used distinct 256 KiB ranges between large images. Device allocation requirements for these four slots went from 1.5 MiB to 0.5 MiB. A separate Depth32Float, 4× RGBA8 and Depth16Unorm sequence used 4 MiB in place of 10 MiB. Ordinary resolve storage is outside that comparison.
* On both APIs, a clear and two additive draws became a single physical raster pass. A second test with two draws, depth and a final 4× MSAA resolve also recorded one physical pass. Explicit cuts restored three and two passes respectively. The readbacks matched the expected color for every pixel. A split release can move past the last logical use to preserve a draw group, up to the first reuse of the allocation.
* The layered aliasing test clears a 257 × 131 two-layer image with three mips, changes a single plane, samples it across layers and then transfers the allocation to a depth array. All 12 color and depth planes matched, including odd-width rows. Physical storage fell from 1,408 to 704 KiB on Vulkan and 1,024 to 512 KiB on DX12. A partial first clear remained outside native placement. A sample spanning partial layers and a readback spanning multiple mips were rejected before submission.
* Across 320 highlight image pairs, 160 AO pairs and 120 mixed-view pairs, the maximum observed RGBA8 channel difference was zero. The [tile checks](TileFusion.md#matching-raster-and-compute-filtering) also compare half-float intermediates before display conversion.
* The traffic soak benchmark draws the same view after a full renderer trim and requires identical output plus a new shadow pass. The test also verifies that the ray history and queue byte counts return to zero. Live texture changes and selected extension revisions break ray history. Changes to an unrelated extension preserve it. Fully unlit fallback lighting is culled only for implicit hybrid rendering.
* A synthetic 24-task recording workload with 900 buffer copies reduced median CPU recording time from 322.65 to 250.20 µs on Vulkan and 387.35 to 266.95 µs on DX12. A first parallel recording warms the pool before comparing four alternating pairs. Each backend used five processes. The benchmark measures the last 22 pairs of 32 per process, including encoder finalization.
* In the 8× compute and graphics stress test, the timed intervals intersected on 84 of 160 native submissions on Vulkan and 149 of 160 on DX12. The preferred strategy was serial on both devices. Time spent at synchronization points can overlap other timestamps.

### Larger graphs and timestamp pages

The [wide-graph regressions](../../crates/xrack-renderer-wgpu/src/rdg/feedback/tests.rs) cover 192 producers with 192 exported results. The declaration order keeps 192 one-MiB scratch buffers live. The scheduled version reuses one buffer and keeps 768 bytes of results. Its 1,049,344-byte allocation equals the storage lower bound. A one-byte reduction in the allowed budget fails before allocation. A separate priority test uses 768 declarations, including culled nodes, explicit effects and writes to imports. The indexed allocator matched a full linear scan at all 8,192 decision points in a deterministic mixed workload with variable buffer sizes, pinned outputs and delayed retirement.

On the GPU, 40 independent copy branches and their final join occupy 81 passes. The compact schedule uses 12 MiB of scratch instead of 90 MiB. Every retained output matched its source. One release calibration measured 1,251.328 → 1,216.512 µs on Vulkan and 576.960 → 623.360 µs on DX12. The former retained the compact plan. On DX12 the controller returned to the initial allocation. Each arm uses a warm-up and five samples. These observations test the rollback decision. The lowest observed payload and the selected payload can differ.

Both backends recorded 4,102 timestamps for 2,051 passes across two query sets. The frame recorder also accepted 1,025, 4, 513 and 2 intervals in successive captures, including the final UI pass. The third capture rejected a stale UI provider from the previous frame.

### Trace round trip

Four histories covered 255 frames. [Perfetto Trace Processor](https://perfetto.dev/docs/analysis/trace-processor) v60.0 read back 4,363 GPU intervals and 7,470 dependency links. Each interval matched the frame ID, pass ID, label, start time, duration and weighted path membership in the original capture. The source and destination frame and pass IDs matched on every link. These captures exercise the frame timeline. Separate tests cover independent queues, serial submissions, missing timing and overlapping labels.

## Verification scope

Release runs selected 169 renderer tests on Vulkan and 169 on DX12 with live MLIR, including hardware tests normally marked as ignored. Vulkan selected 147 in the offline build and 144 in the default build. The separate Scene3D, custom rendering, traffic and Render Feature suites passed 332, 39, 11 and 34 tests respectively. Some cases occur in multiple suites.

The broader Windows Vulkan GPU suite had 328 passes, 12 failures and one ignored test across 341 cases, in the single-thread run, eight two-thread batches and the final two-thread full-suite run. The failing tests were the same eight 2D painting and four date or time tests in the earlier local baseline. The failure locations also matched. No tolerances or assertions in that suite were changed.

Earlier device churn coincided with access violations on Windows Vulkan. After sharing the device across ordinary RDG fixtures, the 154-case renderer selection completed five ordinary runs and six runs under a debugger. Separate device lifecycle tests still create their own devices. The broader GPU suite initially exceeded its default 60-second timeout. With a longer timeout a two-thread run ended with an access violation and no identified fault module. The four tests around that interruption passed five isolated runs, and the final two-thread suite returned a complete test summary. These results do not establish a root cause.

## Reproduction

```text
bazel test --config=fast-ui --config=render-mlir --nocache_test_results \
  --test_env=WGPU_BACKEND=vulkan --test_env=XRACK_GPU_BACKEND=vulkan \
  --test_env=XRACK_RENDER_OPTIMIZER=auto --test_env=RUST_TEST_THREADS=1 \
  --test_env=XRACK_TEST_HD=1 --test_env=XRACK_EFFECT_ROUND=1 \
  --test_arg=--ignored --test_arg=--nocapture \
  --test_arg=measure_joint_view_against_static_schedule \
  //crates/xrack-renderer-wgpu:texture_budget_test
```

Use `dx12` in both backend selectors for the second API. Omit `XRACK_TEST_HD` for 720p. Use `XRACK_TEST_VIEW_FRAMES=1344` for the first long 1080p run and `XRACK_TEST_VIEW_FRAMES=2368` with rounds 6 through 10 for the independent repeat. Rotate `XRACK_EFFECT_ROUND` from 1 through 5 in separate processes and leave `XRACK_XRG_PROFILE_CACHE` unset for a cold controller. Each `view` line contains the zero-based round, arm, CPU submission time, time to completion, GPU span, Bloom pass count, AO pass count and total interval count. Times are nanoseconds. Arm zero is the reference. Additional filters are `shared_highlight_all_mips`, `shared_ao_filter`, `rdg_profiled_worker_recording_matches_serial` and `rdg_overlap_real_dispatch_and_graphics`. AO uses `XRACK_AO_HEIGHT` to select its height. Set `XRACK_XRG_AO=off` to isolate the recording comparison from workgroup tuning. To measure cross-process replay, point `XRACK_XRG_PROFILE_CACHE` to a fresh directory, run this mixed test twice and pass `XRACK_TEST_REPLAY=1` on the second invocation only.

Keep the output of each single-test invocation in a separate UTF-8 log. [The comparison tool](../../tools/profiling/rdg_compare.py) consumes the `view` lines and verifies the reference schedule, frame order, six exact readbacks, shadow coverage and final test status. Run it separately for distinct compiler flags, workloads and cache settings. It separates devices, backends, resolutions, frame counts and initial selection from restored choices.

```text
python tools/profiling/rdg_compare.py --start 321 --count 64 -o comparison.json run1.log run2.log
```

The frame window is one-based and inclusive. Omit `--count` to include all remaining pairs. Each JSON group contains per-process and pooled measurements. P50 uses the median. P90, P95 and P99 use nearest rank. `median_reduction_pct` compares the two medians. `paired_median_reduction_pct` finds the median of the frame-by-frame percentages. Equal times do not count as faster pairs.

See [runtime selection](AdaptiveRendering.md) for calibration and replay, and [execution contracts](FrameGraph.md) for binding, lifetime and synchronization requirements.

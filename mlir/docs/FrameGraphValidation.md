# Render graph verification

This is a coverage and measurement record for XRack. [Epic's RDG overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/render-dependency-graph-in-unreal-engine) describes engine-wide dependency analysis, scheduling, allocation and inspection. The timings compare XRack configurations on one machine. The Unreal reference describes capabilities only.

## Forward packet scheduling

### Windows comparison against the previous renderer

On one RTX 4080, the [paired viewport benchmark](../../benchmarks/README.md#paired-viewport-recording)
compared the renderer and painter from `ce7471d7` with the updated working
tree. Both used the same dependency set and optimized Windows Rust builds
with the Bazel toolchain. Each API ran eight rounds, alternating which
executable started first. Each process warmed up for 12 pairs and collected
192 pairs per mode at 1280 × 720. The two arms in each pair rendered the
same two views with inline or deferred recording. The table compares the
deferred arm across revisions, pooling 1,536 samples per revision, API and
mode. All times are in microseconds.

| Windows backend | Interval | Previous P50 | Updated P50 | Previous P95 | Updated P95 |
| --- | --- | ---: | ---: | ---: | ---: |
| Vulkan | Window preparation | 403.3 | 386.3 | 513.0 | 498.0 |
| Vulkan | Preparation through submit | 849.7 | 831.5 | 1116.4 | 1082.7 |
| Vulkan | Preparation through device wait | 1690.1 | 1661.1 | 2105.5 | 2076.2 |
| Vulkan | GPU span | 667.65 | 662.53 | 863.23 | 852.99 |
| DX12 | Window preparation | 495.5 | 444.8 | 625.9 | 566.4 |
| DX12 | Preparation through submit | 1157.1 | 1087.2 | 1523.2 | 1398.1 |
| DX12 | Preparation through device wait | 1875.3 | 1775.9 | 2361.0 | 2234.2 |
| DX12 | GPU span | 568.32 | 557.06 | 642.05 | 614.40 |

Preparation through submit fell in seven of eight rounds on each API.
This includes the render worker and its handoff. The inline arm also
benefited from reuse of AO storage and immutable inputs. The measurements
cover the combined renderer changes. They do not isolate a compiler pass.
For the CPU columns GPU timestamps were disabled. Separate timestamp runs
measured the GPU span. Each process compared three inline/deferred image
pairs in each mode, with 96 successful comparisons per API. The benchmark
drains the device between submissions and excludes presentation. Background
compilation was active. Small GPU differences may reflect clock variation.

An earlier build without AO binding reuse increased DX12 submission time.
In a separate six-round test of the reuse change, the median time through
submit fell from 1175.8 to 1078.7 microseconds on DX12 and from 877.1 to
826.5 on Vulkan. Every round improved on this workload.

A separate image check used temporary copies of the benchmark to compare
the two revisions byte for byte. It exercised camera movement, then changed
AO distance, softness and sample count independently in the two views.
The 24 frames ran with and without timestamp collection. All 48 deferred
RGBA8 frames matched the previous renderer on each API. Each revision also
matched its inline reference. Image readbacks from this check were excluded
from the performance figures.

### Command coverage

The [two-view test](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs) compares the image with inline recording, checks the AO parameters on both dispatches and compares the planned IDs with the commands that were actually recorded. The same 640 × 360 snapshot on Vulkan and DX12 placed depth and a combined AO packet ahead of an independent shadow draw. Both recorded swaps `[0, 1]` and `[1, 2]`. The first branch used IDs 6, 7, 8 and 5 in that order, then joined at 9. The second view reused the shadow map. A forced primary recording with two workers used 33 packets for 35 logical tasks and six command buffers. The earlier result below used seven buffers.

On Windows with the RTX 4080, both live selections passed 224 checks. The Vulkan run with Khronos core and synchronization validation enabled repeated these checks without errors or warnings. Offline replay checked all 356 graph instances from 86 reports across both APIs. These are correctness and command coverage checks. No frame-rate comparison follows from a packet count.

## Independent scene producers

The [linked viewport tests](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs) check submitted queue assignments, first consumers and pixels on Vulkan and DX12. The single refreshed shadow in a 640 × 360 dual view allows an independent AO dispatch. Its 160 × 180 depth plane and 224-byte uniform require 115,424 input bytes. The returned 230,416-byte map includes its 16-byte header. Avoiding a redundant snapshot of this map reduces round-trip traffic from 576,256 to 345,840 bytes. Two independent grid runs each returned 3,840 bytes. The small visibility fixture returned a single 12-byte mask.

On the Windows RTX 4080 the [paired scene trial](../../benchmarks/README.md#paired-viewport-recording) used two 1280 × 720 renderers with matching animated casters, changing lights, 32 AO samples and separate caches. Forced compute-first, graphics-first and automatic trials each ran twice, once with viewport timestamps and once without them. Each comparison used 72 pairs after 12 warmups for forced orders or 96 warmups for the automatic policy. Every image including warmups matched on both APIs, 672 pairs per API. Using the graphics device's DXC for the private queue corrected a reproducible difference at pair index 67 with mixed DXC and FXC.

Overlapping intervals were observed, but forcing a second queue increased the median viewport GPU span in this fixture. With GPU feedback, both APIs preferred the primary queue. The checks include pixel readbacks and exclude presentation. These results are workload-specific.

## View memory under pressure

The 1280 × 720 double-view test reuses the same native block for both views. The 3,932,160-byte block replaces individual driver allocations of 4,368,384 bytes on Vulkan and 4,390,912 bytes on DX12 for the participating slots. The block returned to the pool after the final command and was reused on the next two frames. For a window-worker frame with one fresh AO uniform, the scene's primary charge decreased from 4,914,304 to 4,853,984 bytes. History and external inputs are outside this charge. Neither figure is total process VRAM.

The worker test also verifies the combined decision. With sufficient headroom, the frame allowed 1,382,640 additional compute bytes. Reducing the total target to the ordinary primary charge kept the smaller native heap, used the primary queue and recorded a budget rejection. Resetting the policy removed the placement. All outputs matched the ordinary path. The [history test](../../crates/xrack-renderer-wgpu/src/rdg/history.rs) covers transactional image and buffer publication, over-budget rejection, descriptor mismatch and clearing a generation while its readback is in flight.

## Precompiled Windows recording and Studio

On Windows the live and precompiled paths produced the same two-view swaps,
35 logical IDs, 33 packets and six command buffers on the RTX 4080. The
precompiled Windows checks covered Vulkan and DX12, including the worker
budget transition. Both APIs passed the final 13 focused precompiled checks
and 236 live renderer checks. Replay verified 93 precompiled and 279 live
graph instances per API. Vulkan core and synchronization validation found
no warnings or errors. During live tests the recorder also compares
the unprofiled proposal against the precompiled ranking before grouping.

The [window test](../../crates/xrack-renderer-wgpu/src/rdg/window.rs)
`rdg_window_graph_records_complete_composition_chunks_in_order` writes two
64 × 48 RGBA8 targets. The first target is cleared twice. In the Vulkan
native control all three layer writes executed. Precompiled scheduling
removed the unused first write on both APIs, reducing logical layer writes
from 36,864 to 24,576 bytes. The test reads back both targets. These bytes
describe the attachment operations. Hardware compression and fast clears
can change physical traffic.

The Studio checks use the same `studio.xr` root in generated Rust and a
direct interpreter instance. They compare translated commands, disabled
controls, clock ticks, selection, keyboard activation, touch scrolling and
navigation to a shared allocation. The offscreen Windows check exercised
single-frame capture, continuous capture, frame history and release on
return to the stage view. It used a standalone Studio window on both APIs.

## Deferred views and native image ownership

The [scene packets](../../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/deferred.rs) retain actual device handles and the encoder preceding each run. The [window binder](../../crates/xrack-renderer-wgpu/src/rdg/window.rs) links packets to logical pass IDs. Eligible screen-lighting draws move as directed by XRG. Copies, untracked callbacks, query resolves and native reconstruction preserve their position. A separate [reordering test](../../crates/xrack-renderer-wgpu/src/rdg/scene.rs) uses identical debug labels for three passes, moves the producing branch ahead of an independent draw, and checks both textures after an external copy.

| Fixture | Logical passes | Previously recorded | Recorded after deferral |
| --- | ---: | ---: | ---: |
| Single HDR viewport with HUD | 28 | 8 | 0 |
| Two viewports with HUD | 46 | 26 | 1 |
| Two-view snapshot with readback | 46 | 36 | 1 |
| Resident world after a resize | 23 | 9 | 1 |

The earlier window counts come from the [Bloom handoff](#earlier-bloom-handoff). The snapshot and resident-world checks use the same linked workloads. The remaining resident-world entry is an ordering token. A deferred command may still be pinned. With two requested recording batches, the two-view snapshot recorded 33 packets in seven command buffers. The original inline and deferred images matched byte for byte. The CPU command trace identifies the logical tasks inside each physical group.

With synchronous shader compilation and `XRACK_XRG_BLOOM=tile`, the two-view snapshot combined passes 13 and 14 in the first view and 31 and 32 in the second. The same 35 logical tasks used 31 packets instead of 33. The command buffer count remained seven. The [two-view checks](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs) passed on both APIs in `tune`, `tile`, `split` and `off` modes. The last mode disables tile lowering and retains raster Bloom.

| Storage check | Separate or logical bytes | Shared bytes | Interpretation |
| --- | ---: | ---: | --- |
| Vulkan placed images | 1,490,944 | 704,512 | Driver requirements for three successive owners |
| DX12 placed images | 1,507,328 | 720,896 | Same images and operations, different placement requirements |
| Sampled compute with uniform | 71,020 | 47,352 | The return image reuses a completed input snapshot |
| Sparse storage write | 2,052 | 1,028 | Two dispatches and one 4-byte intermediate |
| 1280 × 720 queue image chain | 11,059,200 | 7,372,800 | Three full textures compared with two on both APIs |

The [native binding tests](../../crates/xrack-renderer-wgpu/src/rdg/managed/native_tests.rs) select the exact producer set before checking a reused slot. An imported texture updated in one pixel preserves the rest of the input and waits at submission end. A fresh private owner written at one pixel must instead return zero in every untouched pixel. The [full-store check](../../crates/xrack-renderer-wgpu/src/rdg/managed/coverage.rs) accepts a proven full overwrite at the selected mip and rejects undersized dispatches, crossed XY coordinates, data-dependent early exits and grid offsets.

The [heap checks](../../crates/xrack-renderer-wgpu/src/rdg/heap/tests.rs) exercise three replays with an initial upload of layer 1, mip 1. The native activation clears [0, 4) and [5, 6) before the first use. The resolve test gives the single-sample target a different-format predecessor. Reserving the resolve attachment at the first possible merged draw keeps two loaded MSAA draws in one physical pass. An explicit cut still produces two passes.

### Released dependencies and replay

An independent Cargo workspace used a path dependency on `xrack-renderer-wgpu`, the registry version of wgpu and an ordinary `pollster` executor. Both Cargo lockfiles matched the registry checksums. The extracted Rust sources of Naga, naga-types, wgpu, wgpu-types, wgpu-core, wgpu-hal, wgpu-naga-bridge and spirv matched the release archives byte for byte in both builds. This covered 512 Rust files, including 146 from Naga 30.0.1. See the [compiler boundary](Naga.md#where-lowering-stops).

The standalone build reported `Auto` with no live compiler. On each API the debug executable created a renderer on the Windows main thread, created a renderer together with its device, used an explicit text system and reused an existing device. A separate Vulkan loop created 384 fresh instances, devices and renderers on short-lived threads. It checked a different background color on each iteration. The ordinary [GPU pixel suite](../../tests/rendering/gpu/gpu_test.rs) shares a device across independent renderer instances. Separate-device and font fixtures retain their own setup.

A [grid view](../../crates/xrack-renderer-wgpu/src/scene3d/draw/presentation.rs) retains the same linear color target as its first ray-enabled mesh. The standalone test recorded the center pixel in an empty view, mounted a box, moved it away from the center, moved it back and removed it. Within each backend and rendering mode the three exposed grid samples matched exactly, as did the two box samples. With automatic ray queries enabled the cumulative ray frame counts were 0, 1, 2, 3 and 3. The empty views did not trace rays.

The [indirect dispatch fixture](../../crates/xrack-renderer-wgpu/src/rdg/managed/native_tests.rs) binds a 12-byte grid and a 64-byte storage view at the same offset in both declaration orders. It checks a valid dispatch, a zero grid and a count above the device limit, including transitions back to the primary queue. The [sparse replay fixture](../../crates/xrack-renderer-wgpu/src/rdg/managed/tests.rs) updates one pixel in a 13 × 7 mip, skips a write, and verifies that the adjacent layer retains its upload. The standalone check used 1,796 upload bytes for RGBA8 Unorm and 1,860 for RGBA8 Snorm. The second format needed a 52-byte clear row and 12 alignment bytes. Both readbacks used 3,584 bytes. Reducing the transfer limit by a single byte rejected the graph before submission.

An isolated fog comparison ran six modes with 0, 1, 2, 4, 7 and 8 volumes and three input variations at 128 × 72. Each backend produced identical results for all 3,981,312 finite floating-point channels compared with the previous integrator. Both variants used the same analytic incident-light function. The full Scene3D fixtures separately exercise the real lights, shadow atlas, noise animation and image comparisons.

### Paired viewport and storage results

Two batches of six processes per backend ran the [paired viewport benchmark](../../benchmarks/README.md#paired-viewport-recording) on a GeForce RTX 4080 with driver 580.88. The second batch reversed the API order. Each process rendered two animated views at 1280 × 720, with 12 warmup pairs and 96 measured pairs per mode. The inline control retained the final display handoff. The candidate deferred eligible scene commands and used adaptive worker selection. The two arms used separate caches on the same device, alternated order each frame and verified the expected forward path. Three image pairs matched in every process and mode.

The ordinary run excluded GPU queries. The instrumented run measured the span between the first and last viewport timestamps. A separate `queue-images` benchmark used 192 pairs per process and the same three compute tasks in both arms. The reference dedicated the first texture. The candidate let the final texture reuse that storage. One incomplete DX12 pair in the seventh process was retried. The benchmark collected 2,304 complete image-chain pairs on each API and all readbacks matched.

Times are pooled nearest ranks in microseconds. Positive reductions indicate lower P50. The worker interval lies within the start-to-submit measurement. Device wait includes submission. These offscreen measurements exclude presentation and do not establish a frame rate.

| Backend | Interval | Reference P50 | Candidate P50 | Reference P95 | Candidate P95 | P50 reduction | Faster pairs |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vulkan | Window preparation | 292.6 | 292.6 | 408.6 | 400.5 | +0.00% | 616/1152 |
| Vulkan | Worker | 402.7 | 353.4 | 657.1 | 539.1 | +12.24% | 859/1152 |
| Vulkan | Start through submit | 715.0 | 660.5 | 1008.6 | 926.2 | +7.62% | 828/1152 |
| Vulkan | Start through device wait | 1453.3 | 1437.8 | 2280.0 | 2372.1 | +1.07% | 663/1152 |
| Vulkan | Timed viewport GPU span | 597.0 | 604.2 | 863.2 | 830.5 | -1.20% | 163/1152 |
| Vulkan | Three-image chain submit | 151.8 | 147.6 | 214.5 | 204.5 | +2.77% | 1347/2304 |
| Vulkan | Three-image chain GPU span | 297.0 | 292.9 | 312.3 | 309.2 | +1.38% | 1890/2304 |
| DX12 | Window preparation | 392.9 | 388.5 | 513.3 | 521.2 | +1.12% | 617/1152 |
| DX12 | Worker | 604.6 | 557.8 | 893.0 | 827.9 | +7.74% | 782/1152 |
| DX12 | Start through submit | 1017.5 | 965.2 | 1346.6 | 1358.6 | +5.14% | 760/1152 |
| DX12 | Start through device wait | 1682.6 | 1640.9 | 2167.6 | 2120.6 | +2.48% | 709/1152 |
| DX12 | Timed viewport GPU span | 560.1 | 564.2 | 797.7 | 809.0 | -0.73% | 302/1152 |
| DX12 | Three-image chain submit | 260.0 | 249.1 | 332.8 | 315.2 | +4.19% | 1570/2304 |
| DX12 | Three-image chain GPU span | 326.6 | 325.5 | 428.6 | 426.6 | +0.32% | 1455/2304 |

Start-to-submit P50 improved in all 12 processes on each backend. The two batches improved by 6.83% and 8.52% on Vulkan and by 6.48% and 4.14% on DX12. The smaller change after waiting for completion matters for a frame that immediately consumes the result. The timed viewport GPU span was longer at P50 in all 12 Vulkan processes and eight of 12 DX12 processes. DX12 GPU P95 rose from 570.4 to 822.3 µs in the first batch and fell from 853.0 to 804.9 µs in the second. The table retains both batches. The image-chain memory savings were stable even when timing changes were small.

### Regression coverage

| Checks on the same Windows host | Vulkan | DX12 |
| --- | ---: | ---: |
| Live graph selection | 216 | 216 |
| Precompiled graph selection | 193 | 193 |
| Default settings | 22 | 22 |
| Standard renderer | 445 | 445 |
| GPU integration | 349 | 349 |
| Scene3D | 332 | 332 |
| Window damage | 52 | 52 |
| Custom rendering | 39 | 39 |
| Render Feature | 51 | 51 |
| Lantern Relay | 7 | 7 |

Both live backend suites completed all 12 Bazel targets. The initial DX12 Scene3D run reached its one-hour timeout. The complete rerun allowed three hours and finished the Scene3D target in about 51 minutes. The loader tests check readiness before timing out and give the remaining loader a separate five-second budget after its peer mounts. The image comparisons are unchanged. The [randomized plan check](../../tools/profiling/rdg_plan_test.py) verified 2,048 plans per configuration. In each configuration, 482 plans had queue waits and the largest had 117 tasks.

Each reduced-capability run passed 31 cases. These runs covered a second queue in the Vulkan graphics family, Vulkan with independent compute disabled, DX12 validation and DX12 with independent compute and parallel recording disabled. The default runs left optimizer, queue and worker overrides unset. The selections in the table overlap.

The Khronos validation layer ran with core and synchronization checks enabled and duplicate message limiting disabled. It reported zero errors and zero warnings in the 216 Vulkan checks, the standard renderer suite (445 passed, 124 ignored), the two-thread GPU suite (349 passed, one ignored) and 22 selected Scene3D fixtures. The latter used the [suite's raster reference configuration](../../tests/scene3d/targets.bzl), including `XRACK_RT_SCENE_ONLY=1`. Its automatic-policy child exercised the device default without that override. A separate compiler check submitted 241 generated SPIR-V modules to the layer. Timing measurements ran without these diagnostics.

The live reports contained 86 HTML/JSON pairs, 96 frames and 357 graphs. Every plan passed offline replay. Perfetto Trace Processor imported all 86 exported traces with 543 flow links and matched the event counts, time ranges and durations. Browser checks covered all frames, range selection and export, tracking a resource across captures and a missing graph in the middle of a six-frame sequence. The graph and flow counts can vary with the adaptive selections.

## Whole-frame compiler and adaptive execution

The [XRG frame pass](../lib/Dialect/XRG/Transforms/PlanFrame.cc) and [device placement](../../crates/xrack-renderer-wgpu/src/rdg/mod.rs) share subresource boundaries and live task IDs. The compiler checks the final writer of each exported interval and rejects stale, missing, duplicate or read-only producers. The host rechecks retired owners and the actual queue assignment before recording. Tests also cover partial uploads, read-before-overwrite ordering, empty imports and 64-bit offsets.

The Windows test host used an Intel Core i7-14700KF and a GeForce RTX 4080 with driver 580.88. Measurements below are offscreen. They exclude presentation. Other application and build processes can affect CPU timings and tail latency.

The table below records an earlier revision. Its live and precompiled graph tests requested parallel recording. This earlier run used Vulkan for the full Scene3D suite. Other runs checked the hardware defaults and reduced queue capabilities. The counts overlap.

| Checks | Vulkan | DX12 |
| --- | ---: | ---: |
| Live RDG selection | 194 | 194 |
| Precompiled RDG selection | 172 | 172 |
| Default environment | 10 | 10 |
| Disabled adaptation, independent compute and parallel recording | 4 | 4 |
| Independent compute disabled | 14 | 14 |
| Two queues in the graphics family | 16 | n/a |
| Standard renderer | 431 | 431 |
| GPU integration | 349 | 349 |
| Window damage | 52 | 52 |
| Lantern Relay | 7 | 7 |
| Full Scene3D suite | 332 | — |
| Live Render Feature selection | 51 | 51 |
| Precompiled Render Feature selection | 41 | — |

The standard renderer suite leaves device fixtures and benchmarks opt-in. The GPU integration suite skipped one manual video export. The 51-case Vulkan run disabled independent compute. XRG passed 43 plan tests with the runtime compiler and 13 without it. The builder documentation passed six checks in the live build and two in the precompiled build. On Windows the live documentation check compiles the example and the Rust test target executes [that same source](../bindings/rust/graph/depth_example.rs). The precompiled build runs it both ways. The three Python unit suites passed 29 tests. The full integration suites preceded the final scheduling refinements. The live and precompiled RDG selections cover the final planner.

Each API produced 37 live reports covering 42 frames and 155 graph instances, plus 29 precompiled reports covering 34 frames and 129 graphs. Across both configurations, 568 plans passed offline replay and Perfetto export. All 132 standalone HTML files matched their JSON after accounting for the frame ID added to a single report. No timing or worker receipt remained pending. In the DX12 precompiled queue trial one invalid timestamp sample was rejected and replaced before settlement.

The 66-pass `storage-proof` fixture verifies the shortcut at an 8,580-byte baseline and a 388-byte lower bound. The viewer records 32 alias changes and 34 physical slots. The [65-pass budget check](FrameGraph.md#scheduling-to-a-memory-budget) exercises the other outcome. The best verified layout fits the budget but exceeds the lower bound.

The [plan generator](../../crates/xrack-renderer-wgpu/rdg_plan_cases.rs) builds 512 repeatable graphs with aligned byte ranges, mip chains, layers, imports and partial overwrites. The [offline test](../../tools/profiling/rdg_plan_test.py) tracks the writer of every byte or plane independently of the declared edges. All 1,024 comparisons of single- and dual-queue schedules preserved each read and export version. The 2,048 plans included 43 storage reductions in the live build and 42 in the precompiled build. Each configuration exercised waits in 482 packed cases. The largest randomly generated plan had 117 live passes. This is a CPU check of logical schedules. The device fixtures also verify actual readbacks.

### Earlier Bloom handoff

Both backends produced byte-identical window and direct readbacks in the [linked viewport fixtures](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs). The table compares captures immediately before and after handing Bloom's raster suffix to the window worker. The submission retains the same logical passes, allocation and declared traffic. The Scene boundary also lists the newly deferred draws as explicit prerequisites. A change in the number already recorded measures how much work remains available to a worker. It does not establish a frame-time reduction.

| Fixture | Logical passes | Already recorded before | Already recorded after |
| --- | ---: | ---: | ---: |
| Single viewport and HUD | 28 | 17 | 8 |
| Two viewports and HUD | 46 | 35 | 26 |
| Two-view snapshot with readback | 46 | 36 | 36 |

In that earlier build the renderer recorded the first view’s pending work before the next view reused its scratch. In the final view, the worker received extraction, four reductions and four expansions with the actual inputs, targets and load operations. In a separate default-settings comparison, turning off adaptive selection, async compute and parallel recording replaced the shared SSR/GI trace with two traces. The default single view used 28 logical passes and 28,017,700 bytes of declared reads. The diagnostic run used 29 and 32,625,972. Both plans allocated 2,457,280 bytes. These are graph counters and cannot measure physical memory bandwidth.

### Search setup cost

The comparison uses the local optimized build from before this work at `d8ee9354` and the updated build. Each process ran 22 rounds of alternating serial and policy-selected searches, dropped four warmups and reported the ninth smallest remaining duration. The table uses medians across seven pairs of fresh processes, alternating which binary ran first. Both arms include evaluation of every candidate. Program creation, pipeline compilation and rendering are outside the measurement.

| Live passes | Candidates | Workers | Previous ms | Updated ms | Change |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | 15 | 1 | 0.2154 | 0.1466 | −31.9% |
| 33 | 31 | 5 | 0.4946 | 0.3413 | −31.0% |
| 65 | 63 | 8 | 1.6652 | 0.9182 | −44.9% |
| 129 | 127 | 8 | 4.2325 | 2.9328 | −30.7% |

[The candidate search](../../crates/xrack-renderer-wgpu/src/rdg/overlap/automatic.rs) now shares compressed ranges and reaching definitions across all assignments. Worker tasks keep separate edge updates, queue clocks and storage plans. This reduces first-use work. A cached route skips the search. In the 256-pass repeated layout the median cache-hit time changed from 47.34 µs to 46.93 µs. The 16- and 64-pass cache hits changed from 2.91 to 3.34 µs and 12.59 to 12.78 µs. The improvements in this table apply to registration.

### Large CPU-only plans

[The independent-branch fixture](../../crates/xrack-renderer-wgpu/rdg_plan_cases.rs) places all 64 KiB producers before all four-byte summaries. On one lane, each summary can follow its producer and free the scratch. With the producers on compute and the summaries on graphics, each summary waits for its producer. There is no return edge, so compute cannot prove that graphics has finished with any prior slot. At 4,096 passes these two schedules need 73,728 and 134,225,920 planned bytes respectively. No GPU allocation occurs in this check.

This diagnostic isolates the last compiler changes in this revision. The first build expanded the bounded search immediately and used the simultaneous-use and export bounds. The final build delays extra enumeration, checks one-way queue lifetimes and interns whole-resource views directly. Wide, untimed single-queue graphs also try the precompiled XRG release policy. If the resulting allocation proves minimum storage with no pending merge comparison, no further search is necessary. Otherwise the full pipeline runs and all verified candidates compete under the same scoring rules.

Both builds used optimized Bazel compiler and dependency settings. Seven pairs of processes alternated which build ran first. Each process discarded two initial compilations of each shape and measured seven more. The table reports the median of process medians in milliseconds for planning without a cached route.

| Passes | Single queue before → after | One-way waits before → after |
| ---: | ---: | ---: |
| 64 | 2.9142 → 0.3013 | 2.3901 → 0.0398 |
| 256 | 1.2279 → 0.3665 | 1.2105 → 0.2116 |
| 1,024 | 5.3753 → 1.5033 | 5.4002 → 0.9049 |
| 4,096 | 24.3889 → 6.3581 | 30.4830 → 3.8480 |

The updated planner took less time in all seven repetitions of each case. A preliminary implementation without the precompiled release check had increased the 256-pass single-queue time by 0.084 ms. That case improved by 70.2% in the final build. The 4,096-pass plan still takes 6.36 ms to prepare on one lane. Use [background preparation](FrameGraph.md#preparing-a-graph-off-the-calling-thread) to keep a large one-time setup off the frame thread. Run `bazel run --config=fast-ui //crates/xrack-renderer-wgpu:rdg_plan_cases -- --timings` for the current measurements. Normal test execution checks the storage and wait counts without a timing threshold.

### Paired submission results

Each row compares two configurations of the updated [benchmark](../../benchmarks/gpu/rdg.rs) at the listed resolution. These 4–10 command workloads were measured after the shader and queue changes and before the final wide-graph shortcut. Seven fresh processes per row used 16 warmups and 96 complete pairs each. Each pair alternates which arm starts. Even-numbered runs reverse the initial order. CPU values measure encoding and submission. GPU timestamps cover the submission including transfers. Polling, mapping and readback comparison are outside both intervals. Values are medians of the per-process quantiles in microseconds. Every requested readback matched byte for byte at the beginning and end of each trial. All 8,064 measured pairs were complete. An earlier 1080p series ran with unrelated GPU work. Utilization was still around 90% after that benchmark exited. These tables use a fresh series started after the adapter returned to idle, with a repeat at 720p under the same conditions.

| Backend | Resolution | Experiment | CPU P50 | CPU P95 | GPU P50 | GPU P95 |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| DX12 | 1280 × 720 | Filter fusion | 174.70 → 144.50 | 200.70 → 170.10 | 388.48 → 344.99 | 389.89 → 349.38 |
| DX12 | 1280 × 720 | Heap reuse | 677.80 → 226.50 | 814.90 → 382.20 | 479.30 → 478.82 | 480.35 → 481.92 |
| DX12 | 1280 × 720 | Compute sets | 125.00 → 130.00 | 157.90 → 158.40 | 144.80 → 144.74 | 145.41 → 145.44 |
| Vulkan | 1280 × 720 | Filter fusion | 82.50 → 72.50 | 106.20 → 90.60 | 585.73 → 553.98 | 616.45 → 581.63 |
| Vulkan | 1280 × 720 | Heap reuse | 336.90 → 125.30 | 739.80 → 331.00 | 481.28 → 481.28 | 482.30 → 482.30 |
| Vulkan | 1280 × 720 | Compute sets | 57.80 → 54.50 | 94.80 → 92.20 | 174.08 → 174.08 | 178.18 → 179.20 |
| DX12 | 1920 × 1080 | Filter fusion | 209.40 → 171.10 | 236.10 → 194.00 | 832.80 → 751.04 | 893.89 → 785.82 |
| DX12 | 1920 × 1080 | Heap reuse | 893.10 → 302.90 | 1168.80 → 493.90 | 1055.26 → 1054.78 | 1336.93 → 1340.19 |
| DX12 | 1920 × 1080 | Compute sets | 144.40 → 143.80 | 171.10 → 177.60 | 307.01 → 307.04 | 307.87 → 307.74 |
| Vulkan | 1920 × 1080 | Filter fusion | 102.60 → 88.30 | 126.80 → 109.70 | 1267.71 → 1212.42 | 1466.37 → 1396.74 |
| Vulkan | 1920 × 1080 | Heap reuse | 570.60 → 179.90 | 1243.80 → 520.60 | 1055.74 → 1054.72 | 1400.83 → 1412.10 |
| Vulkan | 1920 × 1080 | Compute sets | 88.50 → 90.90 | 124.10 → 121.60 | 436.22 → 404.48 | 450.56 → 419.84 |

- Two interleaved filter chains used two dispatches instead of four. Ten logical commands became eight with the same allocation. Every process had a lower GPU median with fusion. The reduction was 11.2% on DX12 and 5.4% on Vulkan at 720p, then 9.8% and 4.4% respectively at 1080p.
- Both heap arms already alias LDR and HDR images. The first clears the idle cache before submission and the second reuses a retired block. Reuse lowered median submission time by 63–68% in these cases. GPU medians changed by about 0.1% or less. Cache eviction is outside the timed interval. The test isolates the CPU cost of reacquiring storage and does not estimate an application-wide saving.
- The queue trial budgets private storage for one of two compute producers. It compares the initial and learned assignment using the same final queue policy. Calibration used 31–114 submissions before warmup. DX12 selected serial execution in all 14 runs. At 720p Vulkan kept the original serial schedule six times and changed the compute set once. Its GPU median was unchanged.

### How often automatic compute selection helped

Vulkan switched the active set in four of the first seven 1080p runs. Fourteen follow-up runs switched four more times. In all 21 runs together, eight used the new set with graphics first, twelve kept the original serial schedule and one used the original set with graphics first. The learning controller can reject the winning offload set if the original serial schedule is better.

All eight changed assignments reduced GPU time compared with the original assignment under the same final policy. Their individual median reductions were 9.7–11.6%. Across all 21 runs the median of the individual percentage reductions was 0.28%. The medians of the two GPU-time columns were 420.86 and 408.58 µs. Their ratio is a different statistic and can hide the frequency of unchanged choices. This experiment separates membership from policy selection. It does not compare an unconditional serial schedule with automatic execution or include the cost of learning.

### Existing filter path

The existing three-filter [linked workload](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tests/filters.rs) was already eligible for fusion before this work. Both versions ran the eight-command fused arm at 1920 × 1080 with two image copies, graphics load 1 and fixed serial execution. Seven process pairs alternated the local build based on `d8ee9354` and the final build. Each process produced 210 complete pairs and the comparison retained frames 31–210. Every program matched the reference image within its own build.

| Backend | Previous GPU P50 | Current GPU P50 | Change | Previous → current CPU P50 |
| --- | ---: | ---: | ---: | ---: |
| DX12 | 580.61 µs | 585.73 µs | +0.88% | 180.0 → 180.0 µs |
| Vulkan | 781.31 µs | 786.43 µs | +0.66% | 101.4 → 92.6 µs |

Both GPU medians increased by 5.12 µs. The new row conversion fixes an observed one-level color error near a quantization boundary. An early implementation that counted leading zeros cost more on this path. The final version uses an exact 24-bit product and exponent adjustment. The GPU ramp check compares 2,048 binary32 values against the scalar reference over every channel of RGBA8 and BGRA8. The interleaved fusion results above measure a different case with new dispatch elimination.

### Reproduction for this revision

Use the [managed test selection](#reproduce-the-managed-checks) below. The normal desktop configuration uses live MLIR. Repeat with `--config=render-aot` to exercise the precompiled runtime. For the diagnostic viewport comparison set `XRACK_RDG_ADAPTIVE=0`, `XRACK_RDG_ASYNC=0` and `XRACK_RDG_PARALLEL=0`. For DX12 these runs used `WGPU_DX12_COMPILER=dxc`. Match the frame ID, scope and occurrence when comparing reports.

```sh
bazel test //mlir/xrg:plan_test //mlir/bindings/rust:builder_types_test \
  //mlir/bindings/rust:graph_example_test \
  //tools:rdg_compare_test //tools:rdg_replay_test //tools:rdg_trace_test //tools:rdg_plan_test
bazel run //mlir/xrg:runtime-schedules -- --check
python3 tools/profiling/rdg_replay.py window-plan.json \
  --scope "planned submission" --baseline previous/window-plan.json
```

For [paired benchmarks](../../benchmarks/README.md#render-graph-comparisons), set `WGPU_BACKEND` and `XRACK_GPU_BACKEND` to the same API. Set `XRACK_RDG_PARALLEL=0` to isolate dispatches from CPU recording width. Run each process once per scenario and backend. Reverse the order and add `--reverse` on alternate repetitions. Add `--width 1920 --height 1080` for the larger comparison.

```sh
bazel run --config=fast-ui //benchmarks:rdg_bench -- fusion --warmup 16 --pairs 96 > fusion-1.log
bazel run --config=fast-ui //benchmarks:rdg_bench -- heap --warmup 16 --pairs 96 > heap-1.log
bazel run --config=fast-ui //benchmarks:rdg_bench -- queues --warmup 16 --pairs 96 > queues-1.log
python3 tools/profiling/rdg_compare.py fusion-*.log heap-*.log queues-*.log -o results.json
```

For the previous-build comparison, run `rdg_benchmark_linked_filter_regions` with `XRACK_RDG_FILTER_HEIGHT=1080`, `XRACK_RDG_FILTER_PAIRS=210`, `XRACK_TEST_FILTER_ROWS=1` and `XRACK_RDG_PARALLEL=0`. Alternate `XRACK_EFFECT_ROUND` between even and odd values. Run the comparison tool separately for each build with `--start 31 --count 180`.

## Managed graph verification

These earlier checks use XRack on one Windows host with an NVIDIA GeForce RTX 4080. The tests compare rendering paths on the same API. They do not compare GPU timings with an Unreal executable.

The standard renderer target passed 415 tests with 100 explicitly ignored. The wider renderer selection below passed all 162 tests on each API with parallel recording enabled. The Render Feature target passed 36 tests on each API. These selections overlap. Other successful checks included 39 XRG tests and 474 interpreter parity cases. The Windows GPU integration suite passed 349 tests with one ignored on each API. Window damage passed all 52 tests on each API. The precompiled renderer selection passed 115 tests per API.

The diagnostic run covered 36 captures per API. For each backend, 104 timed logical passes mapped to 101 physical groups. The report checks included pass navigation, resource previews, shared command weights and conversion to Perfetto. All 72 reports finished without pending receipts or rejected queue measurements. A valid submission measurement can still contain a sub-tick command. The viewer retains measured groups and ranks by pass count when a complete positive cost is unavailable.

| Workload | Verified behavior |
| --- | --- |
| [Mixed submission](../../crates/xrack-renderer-wgpu/src/rdg/managed/tests.rs) | Two compute intervals, a split ownership transition and three logical draws in two raster passes. Native image heap requirements fell from 786,432 to 524,288 bytes. Both image versions and the computed buffer matched their expected values. |
| [Buffer suballocation](../../crates/xrack-renderer-wgpu/src/rdg/frame_tests.rs) | Four views use 4,096 physical bytes instead of 10,240 bytes of separate payload. The test checks a nonzero offset, shader array length, exact readback and rejection at 4,095 bytes. |
| Independent queue | Vulkan families (0, 2), Vulkan families (0, 0) and DX12 ran the typed dispatch cases. An image slice case uses 18,216 private payload bytes for two selected 65 × 35 planes and a 16-byte uniform. Both APIs avoid 9,116 bytes of input copies and 9,100 bytes of output copies while preserving a neighboring layer. A separate case changes only 256 bytes of a 1,024-byte parent buffer. |
| Multi-output and indirect compute | Direct readbacks consume 768 live bytes from a 1,024-byte four-resource chain. The remaining 256 bytes stay internal. A GPU producer updates a dispatch grid at byte offset 12. The next job accepts a changed count, skips zero and excessive counts, and leaves the original argument arena intact. |
| [Texture transitions](../../crates/xrack-renderer-wgpu/src/rdg/overlap/image.rs) | Nine frames update the source data. Each of six independent submissions preserves a read layout, transitions adjacent uses and splits the dependency across another dispatch. |
| [Window and offscreen views](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs) | The same 48-node submission topology connects two 120-object viewports to Canvas, including seven unoccupied stage markers on the window path. Snapshot readback also consumes the composed output. Direct color and tone-mapped single-view paths match the synchronous rendering byte for byte. Logical nodes include controls and do not count physical draws. |
| Resident world | Resizing from 320 × 180 to 383 × 211 and back updates occluder depth and the active Hi-Z interval range. The test verifies the culling and forward dependencies and checks the rendered image. |
| Capture attribution | The queue receipt test resolves two submissions out of order and rejects invalid clocks. The window test exports the worker's recording intervals after handoff. Resource probes preserve a version that would otherwise be overwritten. A parallel recording test measures two merged shader groups for four logical shaders. An independent two-fork submission checks dispatch identity and physical group membership. |
| [Direct result handoff](../../crates/xrack-renderer-wgpu/src/rdg/managed/tests.rs) | Five frames across three policies compare a shader-only tail, a version with readbacks and copies, and two controls with pinned allocations. The input and output copies range from zero to 16 and 2,064 bytes respectively. The texture and nonzero buffer suffix are checked separately. A standalone dispatch also returns the original allocation on both APIs. |
| [GPU-generated geometry](../../crates/xrack-renderer-wgpu/src/rdg/managed/tests.rs) | An 80-byte slice at offset 256 holds vertices, indices and indirect draw parameters in a 512-byte logical buffer. Six frames switch visibility and submission order. Both APIs match a pinned control pixel for pixel and skip the control's 80-byte publication copy on the independent path. |
| [Window version culling](../../crates/xrack-renderer-wgpu/src/rdg/window.rs) | Two outputs survive three clear jobs, with two jobs recorded by the live compiler and three in native mode. Each output matches the intended color. A separate test retains a five-job chain until the last dependent version is overwritten. |
| [Window damage](../../tests/rendering/damage/window_damage_test.rs) | The interpreter and Rust AOT now run the same fractional Canvas scene on RGBA8 and BGRA8. Both initial and updated frames match full redraws byte for byte. A fractional viewport resolves an 8-bit premultiplied edge after applying its final coverage. The drop-area fixture uses an absolute path on the host platform. |

### Repeated graph scheduling

The [CPU benchmark](../../crates/xrack-renderer-wgpu/src/rdg/overlap/routes.rs) uses equal-size scratch uploads and reads, four generations of the graph and alternating measurement order. On an Intel Core i7-14700KF, each release process discards six warm-up pairs, then measures 30 pairs of eight schedules each. Each cell below is the median of five process-level quantiles. Numbers are microseconds per schedule. Background compilation and other GPU workloads were active.

| Logical passes | Fresh P50 | Rebound P50 | Fresh P95 | Rebound P95 | P50 reduction |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 16 | 7.437 | 2.875 | 7.850 | 3.050 | 61.3% |
| 64 | 27.250 | 12.612 | 27.975 | 12.825 | 53.7% |
| 256 | 106.262 | 47.525 | 111.212 | 50.337 | 55.3% |

The fresh path calls `compile_packed(false, None)` without filling a cache. The hit path builds the exact key and rebinds a validated schedule. These observations exclude drawing, shader compilation, GPU allocation, encoding and presentation. A program or grid replacement test separately verifies that a topology hit does not reuse an old shader or old upload. Five additional processes using the final Bazel executable reduced the median by 59.6%, 54.7% and 55.5% for 16, 64 and 256 passes respectively.

### First queue placement

The [candidate benchmark](../../crates/xrack-renderer-wgpu/src/rdg/overlap/automatic.rs) evaluates the same prebuilt candidate sets with one worker and the width selected by XRG. It includes lifetime analysis, allocation and cost comparisons for each candidate. It excludes graph construction, candidate enumeration and GPU work. Each process discards four warm-up pairs and alternates the order of the two paths. These are medians across five processes of the ninth smallest of 18 times per path, in milliseconds. The host also ran background work during these tests.

| Logical passes | Candidates | Selected width | Serial | Selected | Reduction |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 17 | 15 | 1 | 0.2072 | 0.2090 | −0.9% |
| 33 | 31 | 5 | 0.8923 | 0.4933 | 44.7% |
| 65 | 63 | 8 | 3.2140 | 1.6710 | 48.0% |
| 129 | 127 | 8 | 11.8749 | 4.3941 | 63.0% |

The smallest case runs the same serial implementation twice. These results describe CPU scheduling costs for independent roots. Whole-frame savings depend on how frequently the application builds new graphs and how many legal placements they expose. A second five-process run after compilation finished took 11.8407 ms serially and 4.0935 ms with eight ranges for 129 passes, a 65.4% reduction. The 17-pass control again stayed within 1%.

### Sampled compute and output copies

The [paired test](../../crates/xrack-renderer-wgpu/src/rdg/measurements.rs) runs a 25-tap texture filter alongside a procedural material, then composites both images at 1280 × 720. The input snapshot is 3,686,400 bytes. The copy arm transfers another 3,686,400 bytes from the private output. The direct arm samples that output after the same queue join. Both arms retain the same allocations and shader code. They differ in the publication copy and consumer binding.

The Windows RTX 4080 ran five release processes per API, alternating API order. Each process uses four balanced permutations of queue order and output path, discards eight rounds and retains 120 complete rounds. A missing timestamp drops the entire round. All 600 pairs per row survived. Each process compares RGBA8 output from all four arms in the first and last rounds outside the timestamps. The following GPU spans include setup transfers and queue waits. They exclude presentation and CPU recording. Cells show medians of the five process-level nearest-rank quantiles, in microseconds. Background CPU builds were running.

| API | First queue | Copy P50 | Direct P50 | P50 reduction | Copy P95 | Direct P95 | Direct faster |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vulkan | Compute | 130.048 | 123.904 | 4.72% | 163.840 | 143.360 | 533 / 600 |
| Vulkan | Graphics | 129.024 | 123.904 | 3.97% | 140.288 | 146.432 | 547 / 600 |
| DX12 | Compute | 144.384 | 132.096 | 8.51% | 168.960 | 150.528 | 556 / 600 |
| DX12 | Graphics | 142.336 | 130.048 | 8.63% | 202.752 | 182.272 | 546 / 600 |

Each of the five processes per API reduced its median for both queue orders. Graphics-first Vulkan had a higher P95 with direct sampling. A separate three-policy test made 30 measurements per process and policy, then ran automatic selection. Its median GPU spans were as follows.

| API | Serial | Compute first | Graphics first | Automatic choice |
| --- | ---: | ---: | ---: | --- |
| Vulkan | 74.752 | 123.904 | 123.904 | Serial in 5/5 processes |
| DX12 | 69.632 | 134.144 | 133.120 | Serial in 5/5 processes |

The median overlap was zero for both queue orders. The faster handoff still leaves serial execution ahead for this workload. A scene that already selects serial should expect no GPU savings from this particular copy elimination.

### Cold profiles and replay

The 720p workload was run in four fresh processes per API against a new profile directory. The first run accepted 16 samples. The second restored the three medians and selected the prior winner without taking a new sample. Changing only the profile tag triggered 16 new samples. Returning to the original tag restored its own medians. The benchmark compares the automatic frame with the serial reference and verifies that diagnostics on a settled frame do not influence the trial.

In the 320 × 180 linked-filter test, a warm Vulkan process initially took 16 unnecessary samples after three early polls of the disk worker. After changing the grace period to elapsed time, Vulkan and DX12 each ran five fresh processes with graphics load settings 1, 1, 2, 2 and 1. Each API accepted 16, 0, 16, 0 and 0 new samples respectively. A deterministic test makes 512 early nonblocking polls, checks timeout behavior and verifies that a late read cannot replace newer measurements. Zero new samples still allows ordinary frames while the storage worker is active.

### Reproduce the managed checks

```text
bazel test --config=fast-ui --nocache_test_results --test_output=all \
  --test_env=WGPU_BACKEND=vulkan --test_env=XRACK_GPU_BACKEND=vulkan \
  --test_env=XRACK_RDG_PARALLEL=1 \
  --test_arg=--include-ignored --test_arg=--test-threads=1 --test_arg=--nocapture \
  --test_arg=rdg:: --test_arg=rdg_forward_ --test_arg=rdg_resident_world \
  --test_arg=game_window_handoff --test_arg=render_feature_fog_and_voxel_resume \
  --test_arg=rdg_offscreen_frame_lease --test_arg=rdg_display_plan \
  --test_arg=shared_highlight_single_pyramid --test_arg=shared_highlight_screen_handoff \
  --test_arg=specialization::race:: --test_arg=specialization::timing:: \
  --test_arg=specialization::controller:: --test_arg=specialization::queue:: \
  --test_arg=ray_query_triangle --test_arg=rdg_schedule_rows \
  --test_arg=rdg_profile_ready --test_arg=bad_profile_rows \
  --test_arg=shared_highlights_different_thresholds --test_arg=tune_screen_with_highlights \
  --test_arg=shadow_layers_validate --test_arg=feature_graph_ \
  --test_arg=xrs_compile::tests:: --test_arg=rdg_light_grid_reuse \
  --test_arg=gpu_masks_match_packed_masks --test_arg=resident_indices_observe_world_depth \
  --test_arg=--skip --test_arg=rdg_benchmark \
  //crates/xrack-renderer-wgpu:texture_budget_test
```

Repeat with `dx12` in both selectors. Set `XRACK_RDG_QUEUE_FAMILY=graphics` to exercise same-family Vulkan or `XRACK_RDG_ASYNC=0` to test a single queue. For captures, pass a writable absolute directory as `XRACK_RDG_CAPTURE_DIR`. Each report contains a standalone HTML viewer and JSON. The [Perfetto exporter](../../tools/profiling/rdg_trace.py) validates receipt IDs, CPU thread intervals, GPU ranges and measured totals.

For CPU scheduling, omit the parallel recording override and replace the name filters and skip arguments above with `--test_arg=rdg_benchmark_repeated_schedule` or `--test_arg=rdg_benchmark_cold_queue_search`. For [sampled compute](../../crates/xrack-renderer-wgpu/src/rdg/measurements.rs) use `--test_arg=rdg_benchmark_sampled_feature_sets` without that override. The GPU benchmark needs a quiet GPU with independent queues and timestamp support. It renders a 1280 × 720 filter, procedural material and composite. Six permutations balance the serial, compute-first and graphics-first modes. The benchmark discards six rounds, takes 30 measurements per mode, compares pixels outside the timestamps and then runs the automatic selector. Host submission time and timestamp overlap are separate metrics. Use `--test_arg=rdg_benchmark_sampled_output_handoff` with `--test_env=XRACK_RDG_PARALLEL=0` for the four-arm comparison. Each `sampled_pair` row gives the round and four GPU spans in nanoseconds, ordered as compute-first copy, compute-first direct, graphics-first copy and graphics-first direct.

Save one full handoff test log per process. The [paired comparison tool](../../tools/profiling/rdg_compare.py) checks all four arms, the transfer budget, sample counts and nearest-rank quantiles before reporting both queue orders.

```text
python tools/profiling/rdg_compare.py first.log second.log -o handoff.json
```

Read `median_of_process_quantiles` for the aggregation used in this table. `metrics.gpu` shows the pooled distribution. `--start 1` selects the first measured round after the eight warm-ups. Incomplete rounds retain their positions and contribute no pairs to either queue order.

For the 720p profile sequence, use one empty `XRACK_XRG_PROFILE_CACHE` directory. Pass `XRACK_XRG_PROFILE_TAG` values A, A, B, A and `XRACK_TEST_REPLAY` values 0, 1, 0, 1 for the four processes. For the linked-filter test, set `XRACK_RDG_FILTER_HEIGHT=180` and vary `XRACK_TEST_QUEUE_SCALE`. Leave `XRACK_TEST_REPLAY` unset on cold runs of that test and set it to 1 on warm runs.

For the precompiled configuration, use the same renderer test target and backend selectors with `--config=render-aot`. Keep the ignored-test, single-thread, parallel recording and benchmark exclusion flags. Use the following name filters in place of the live selection.

```text
  --test_arg=rdg:: --test_arg=rdg_schedule_rows --test_arg=rdg_profile_ready \
  --test_arg=rdg_resident_world --test_arg=rdg_forward_order \
  --test_arg=rdg_forward_clean_ao --test_arg=rdg_forward_shadow \
  --test_arg=rdg_queue_profiles --test_arg=rdg_serial_replay --test_arg=feature_graph_
```

## Earlier executable graph verification

The Windows test host used an NVIDIA GeForce RTX 4080. The standard renderer suite passed 396 tests and skipped 73 tagged cases. Explicit selections after the sampling change passed 120 checks on Vulkan and 120 on DX12, including two background compiler tests in each environment. Render Feature passed 36 tests, XRG passed 39 and the precompiled renderer passed 29 targeted cases. Selections overlap.

The [viewport comparison](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs) alternates independent storage and planned reuse. Both Vulkan and DX12 reproduced all six RGBA8 images byte for byte while changing the trace resolution, target format, Bloom, display retention, AO and shadows. The fifth frame exercises 120 objects at 641 × 361.

| Check | Result on both APIs |
| --- | --- |
| Forward through display | The 20 logical passes include AO depth, evaluation, filtering, shadows, light clusters, the opaque draw, SSR/GI, Bloom, display and FXAA. The physical capture had 18 timestamp intervals. |
| Shadow versions | One shadow layer changed on frame five. The following frame reused the atlas and registered zero writes. |
| Private image reuse | The 641 × 361 HDR input contributed 1,851,208 bytes and a 321 × 181 Bloom level contributed 464,808 bytes. The 2,316,016 byte sum matched the planned saving. |
| Raster grouping | Two independent targets and two overlays in another region went from four physical render passes to two at the same minimum allocation. Explicit cuts restored all four groups. Both readbacks matched. |
| Native image submission | Three cross-format owners required 524,288 bytes separately or 262,144 bytes on the shared heap. The run used two ownership changes including one split transition. |
| Device negotiation | Both default devices exposed an independent queue and scheduled the linked view filters there when requested. Disabling queue negotiation kept the output identical. Native ray-query probes passed. |
| Filter precision | Five intermediate formats and additional binary16 near-zero and bright HDR inputs produced identical RGBA8 readbacks with separate and fused dispatches. Explicit producers reject stale shaders and mismatched dispatch dimensions. |
| Specialization feedback | The GPU report and the latest history frame agreed on all feedback entries in the two- and three-feature comparisons. |
| Schedule hints | New processes restored all four device and workload combinations for four and forty copy branches. Revalidation can restart learning. In the initial run three hints passed immediately and one was remeasured. |

The memory numbers cover only the named allocations or heap requirements. A process-wide peak requires separate driver measurements. Planned passes, reconstructed commands and GPU timestamps have different boundaries. The view history is a correctness fixture with changing work and must not be used as a latency comparison.

The default 384-round mixed-view regression selected all eight AO, lighting and highlight combinations on each backend. After the final sample-pair change the first settled decision appeared at zero-based rounds 193 on Vulkan and 194 on DX12. Before separating the receiver and kernel compilation queues, both backends missed this window under concurrent compilation. A separate loaded run after splitting the queues and before the sample-pair change produced decisions at rounds 190 on Vulkan and 180 on DX12. All six verification frames matched per backend. These observations check progress and correctness. Driver caches and concurrent work can change the number of draws before convergence.

The earlier window checks passed 18 GPU integration cases and seven of eight window-damage cases. The fractional Canvas case expected red 239 at (14, 13) and observed 238 in both the reference and incremental draw. A control at `a2dfe712` reproduced the discrepancy. The current [Canvas resolve](../../crates/xrack-painter/src/renderer/wgpu/shader.wgsl) rounds premultiplied color after applying fractional scissor coverage to an 8-bit target. The original 239 assertion passes in both AOT and interpreted scenes. The separate drop-area failure occurred before rendering because the Windows input layer rejected a path without a drive or network root.

### Controlled 1080p filters and display reuse

These Windows RTX 4080 runs used the live compiler and `--config=fast-ui`. Polling before, during and after each process checked for compilers and other tests. All 24 processes passed the check. A separate run under host load follows below. The tests alternate both arms and discard the first 30 pairs in each process. They check the final pixels and include independent graphics work and the final copy in the GPU interval. Presentation is excluded.

| API and comparison | Passes | GPU P50, µs | P50 reduction | GPU P95, µs | Faster pairs |
| --- | ---: | ---: | ---: | ---: | ---: |
| Vulkan, fusion only | 9 → 8 | 807.936 → 783.360 | 3.04% | 1,003.520 → 876.544 | 3,348 / 3,510 |
| DX12, fusion only | 9 → 8 | 621.568 → 584.704 | 5.93% | 867.328 → 825.344 | 3,295 / 3,510 |
| Vulkan, transfers and fusion | 13 → 8 | 1,336.320 → 785.408 | 41.23% | 1,644.544 → 976.896 | 3,510 / 3,510 |
| DX12, transfers and fusion | 13 → 8 | 661.504 → 585.728 | 11.46% | 949.248 → 877.568 | 3,240 / 3,510 |

Each comparison used three independent processes with 1,200 pairs each. Both arms in the first comparison use forwarded rows and the same primary queue. In the second, the reference materializes each intermediate and the optimized path drops four copies. All six automatic queue decisions selected serial submission. Each of the three processes per API reduced both P50 and P95 for the isolated fusion. The two comparisons overlap, so their savings cannot be added.

The display cases compared separate allocations with a borrowed lighting target for three processes of 150 pairs each. FXAA reused 16,588,800 bytes and half-resolution Bloom reused 4,147,200 bytes. The absolute change in pooled GPU P50 was under 0.4% on both backends. Vulkan FXAA P95 increased from 997.376 to 1,276.928 µs (+28.03%). These placement measurements support a reduction in allocated bytes. They do not establish a frame-time win.

A separate FXAA repeat used 16 fresh processes per API and rotated the first arm. One overlapping process was discarded and replaced in full. This left 1,920 pairs on each backend. Vulkan GPU P50 moved from 987.136 to 986.112 µs and P95 moved from 1,244.160 to 1,245.184 µs (+0.08%). Eight processes had a higher P95 and eight had a lower or equal P95. DX12 GPU P50 moved from 946.176 to 944.128 µs and P95 moved from 1,509.376 to 1,529.856 µs (+1.36%). The large initial Vulkan tail increase did not repeat in the larger sample.

### Ironwood after preserving complete sample pairs

The final Windows Vulkan replay used the [Ironwood benchmark](../../benchmarks/mlir/ironwood.py) with seed 33471, 110 skipped steps, 16 warm-up frames and 192 measured frames. All three policies in the table use one release executable. The baseline selects `XRACK_RENDER_OPTIMIZER=native`. Static MLIR sets `XRACK_RDG_ADAPTIVE=0`. Automatic MLIR uses the default settings without a saved profile. Each run also requested `XRACK_GPU_REPORT=1` and `XRACK_DRAW_TRACE=1` for end-of-run feedback and program build statistics.

The runner rotated through all six orders at each resolution. A fourth process ran the previous automatic build immediately before or after the current automatic build, alternating the order. The load check discarded six complete groups that overlapped compilers or other tests. The 12 accepted groups contained matching per-tick simulation, draw, instance, AO and shadow counts. Each policy and resolution contributed 1,152 timed frames, for 9,216 across both resolutions and all four processes. The 128 RGBA8 captures for ticks 127–142 matched byte for byte. After a separate 192-frame warm-up, all 96 captures from the three current modes at ticks 303–318 matched as well. The late checks ran under load and contributed no timings.

P50 and P95 use individual offscreen frame completion times. Run time is the median of the six 192-frame totals, including simulation, recording, submission and GPU waits. Run saving compares those medians. Paired saving is the median of the six changes against the baseline in the same group. A positive saving means a shorter run. Neither metric includes presentation.

| Resolution | Policy | P50 ms | P95 ms | Run ms | Run saving | Paired saving | Wins |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 720p | Diagnostic baseline | 9.92 | 15.13 | 2,019.37 | — | — | — |
| 720p | Static MLIR | 9.47 | 13.58 | 1,868.20 | 7.49% | 5.65% | 5 / 6 |
| 720p | Automatic MLIR | 9.72 | 13.31 | 1,932.81 | 4.29% | 2.56% | 4 / 6 |
| 4K | Diagnostic baseline | 13.75 | 24.61 | 2,856.18 | — | — | — |
| 4K | Static MLIR | 13.68 | 24.37 | 2,763.82 | 3.23% | 1.56% | 4 / 6 |
| 4K | Automatic MLIR | 13.49 | 24.40 | 2,785.91 | 2.46% | 2.05% | 4 / 6 |

The automatic policy finished sooner than the diagnostic baseline in four of six groups at each resolution. The static policy had the shortest median run. Compared with static MLIR, automatic selection took 3.46% longer at 720p and 0.80% longer at 4K and won two of six groups at each resolution. At 720p one baseline run lasted 2,560 ms. The paired result helps show the sensitivity of the comparison to variation between processes.

#### Interrupted trials and the previous build

The [sampling controller](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/race.rs) retains completed pairs for the same scene signature and discards a half-pair at an interruption. Four failures without a completed pair still pause the trial. The [history retry](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/controller.rs) requests a fresh arm after such a reset. The MLIR win and frame-regression thresholds remain unchanged.

Relative to the earlier automatic build, the median within-pair run saving was 1.19% at 720p (six of six) and 0.44% at 4K (four of six). The two builds also span unrelated 2D material changes in the working tree. These measurements cannot isolate the effect of the trial change. The three current policies above share an identical binary.

The median number of settled workloads at the end of a current run was three of 23 at 720p and one of 26 at 4K. Median rejected samples changed from 26 to 25 at 720p and from 28 to 34 at 4K. The 4K result includes more rejected AO and Bloom samples. An incomplete trial cannot supply a cached winner. This replay does not demonstrate a consistent advantage from enabling adaptive sampling over static MLIR.

Both releases ran as `frame_bench.exe`. A preliminary check using a renamed copy with identical bytes recorded 8.62 seconds of cumulative program build time for 108 programs, versus 0.34 seconds at the original location. That experiment was excluded. In the accepted groups the median cumulative program build times for the current and previous automatic builds were 324 and 330 ms at 720p and 327 and 326 ms at 4K. Program statistics include warm-up and may include concurrent work. They must not be added to elapsed frame time.

### Earlier Ironwood replay before preserving complete pairs

The [Ironwood replay](../../benchmarks/mlir/ironwood.py) used `--optimizer --quiet --frames 192 --check 16` and one Vulkan executable. The runner discarded the entire first permutation when another compile overlapped it. All 12 accepted groups passed the load check and had matching scene work. Every mode matched all 16 reference frames at each resolution. The 6,912 measured frames exclude 16 warm-up frames per process.

P50 and P95 use individual offscreen frame completion times. The run column gives the median total of the six 192-frame runs. The paired column compares each total to the corresponding baseline in the same group before taking the median. Positive savings indicate shorter runs.

| Resolution | Policy | P50 ms | P95 ms | Run ms | Run saving | Paired saving | Wins |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 720p | Diagnostic baseline | 9.28 | 13.17 | 1,853.23 | — | — | — |
| 720p | Static MLIR | 9.01 | 12.81 | 1,783.81 | 3.75% | 2.11% | 6 / 6 |
| 720p | Automatic MLIR | 9.60 | 13.35 | 1,890.32 | −2.00% | −1.69% | 1 / 6 |
| 4K | Diagnostic baseline | 13.98 | 24.69 | 2,881.48 | — | — | — |
| 4K | Static MLIR | 13.62 | 23.90 | 2,777.35 | 3.61% | 3.25% | 5 / 6 |
| 4K | Automatic MLIR | 13.78 | 24.98 | 2,813.97 | 2.34% | 0.36% | 3 / 6 |

Static MLIR retains graph transformations with `XRACK_RDG_ADAPTIVE=0`. Automatic MLIR uses the default settings in a fresh process with no persistent profile. The diagnostic baseline sets `XRACK_RENDER_OPTIMIZER=native`. Static MLIR had the shortest median run at both resolutions. The automatic policy lost five of six 720p comparisons and had a higher P95 than the baseline at both resolutions. This measures the cost of selecting a policy for this replay, including any calibration that falls inside the measured window. It cannot isolate a single optimization or establish an advantage over another renderer.

### Earlier Ironwood cache replay

A second Vulkan release with GPU feedback reporting compared the static path, automatic selection in a new process, and automatic selection with a saved profile. Each resolution used a separate profile seeded by three launches. Each replay used its own copy of that seed. All 12 three-mode groups passed the quiet check, with six orders per resolution. The 16 verification images for each configuration matched the corresponding static reference byte for byte. Reading the final feedback after the timed loop did not add per-frame capture instrumentation.

The median final feedback at 720p listed 23 workloads with two settled in a fresh process. Starting with the saved profile restored three workloads. At 4K those counts were 26, zero and one. With the static policy as reference, median 192-frame totals for fresh and seeded automatic selection were 1.43% and 1.08% longer at 720p and 1.11% and 2.18% longer at 4K. The cache can restore completed trials, but many short-lived workloads remained unresolved in this window.

### 1080p filters and display reuse with background builds

The release build used the default live compiler and `--config=fast-ui`. The Windows host was also compiling other software. Each invocation checked for competing GPU test processes before, during and after the measurement. Compiler processes were present at the polling points. Treat the results as paired workload measurements under load. The GPU timestamps include the independent raster work and final copy. They do not measure presentation.

Three fresh processes per backend and comparison each ran 1,200 alternating pairs. Removing the first 30 pairs per process left 3,510 pairs per row. The first comparison keeps row forwarding enabled in both arms on the primary queue. The second compares the materialized reference with the complete optimized path. Every controller chose serial submission after calibration. Each readback check was byte-exact.

| API and comparison | Passes | GPU P50, µs | P50 reduction | GPU P95, µs | Faster pairs |
| --- | ---: | ---: | ---: | ---: | ---: |
| Vulkan, fusion only | 9 → 8 | 808.960 → 784.384 | 3.04% | 910.336 → 961.536 | 3,321 |
| DX12, fusion only | 9 → 8 | 623.616 → 586.752 | 5.91% | 708.608 → 666.624 | 3,340 |
| Vulkan, transfers and fusion | 13 → 8 | 1,334.272 → 784.384 | 41.21% | 1,612.800 → 967.680 | 3,510 |
| DX12, transfers and fusion | 13 → 8 | 662.528 → 585.728 | 11.59% | 674.816 → 592.896 | 3,379 |

The Vulkan fusion-only P95 rose 5.62% in the pooled window even though the median fell in all three processes. The complete comparison also removed four image copies and cannot isolate the cost of a single shader change. The two comparisons must not be added together.

The separate display runs used 150 pairs per process, leaving 360 pairs after warm-up. Borrowing the full-size FXAA input removed one 16,588,800-byte allocation. GPU P50 moved from 991.232 to 988.160 µs on Vulkan and stayed at 944.128 µs on DX12. The half-size Bloom case reused 4,147,200 bytes. Its per-pair median GPU changes were 0.00% and −0.09%. These tests establish a memory saving without a consistent throughput improvement.

### Ironwood with background builds

The [Ironwood replay](../../benchmarks/mlir/ironwood.py) used the default desktop optimizer, static MLIR and the diagnostic baseline in all six orders. Each resolution and mode produced 16 matching verification captures. The timing window included 16 warm-up draws and 192 measured draws per process, giving 6,912 measured frames across both resolutions. Every one of 616 host polling intervals saw a compiler and 17 intervals also saw another test process.

At 720p the same baseline took between 2.24 and 7.08 seconds for 192 frames. Automatic MLIR finished sooner in three of six comparisons at each resolution. The median within-pair change in total time was +13.42% at 720p and −0.21% at 4K. The changing host load prevents attribution to the optimizer. Keep these runs separate from quiet measurements and from GPU timestamps for individual filters.

## Earlier desktop MLIR verification

The December 30, 2026 Windows run used an RTX 4080. The application dependency graph included `xrg_plans`, `xrg_ffi` and `xrg_compiler` with no render flags. With `--config=render-aot` only `xrg_plans` remained in that runtime dependency path. Both builds used [the same scalar policies](../lib/Dialect/XRG/Transforms/Policy.mlir). A one-time comparison with revision `86f50e5c` found matching results on 3,041,280 device and workload combinations, 93,312 shader decisions, 78,125 schedule score comparisons and 108 search selections.

The default renderer and the same binary with `XRACK_RDG_ADAPTIVE=0` fused an authored three-stage chain in one pass. With `XRACK_RENDER_OPTIMIZER=native` the chain took three draws. Both GPU backends also restored the measured Bloom workgroup on frame zero in six independent repetitions each. Only the winning workgroup was compiled during each restore.

The [world benchmark](../../benchmarks/mlir/render_graph.py) checked 13 workloads in the default configuration and with explicit live and precompiled GI plans. All three RGBA streams matched within each workload, covering 468 frames. The explicit modes produced identical probe buffers. The five timed workloads compiled ten graphs with a median compilation time of 128.65 µs, and all 60 post-warm-up lookups hit the cache. This short run checked recompilation and output identity.

### Cold receiver pipelines in Ironwood

The [forward controller](../../crates/xrack-renderer-wgpu/src/scene3d/xrg_frame.rs) can compare a joint MLIR schedule, the same receiver with the original order, and a generic receiver. An intermediate build reached its first generic trial on tick 150. CPU command recording took 94.1 and 95.8 ms in two diagnostic runs, and the cumulative mesh pipeline count rose from 16 to 30. A shorter initial warm-up missed the geometry output variants.

Two 192-frame diagnostic runs with [background preparation](../../crates/xrack-renderer-wgpu/src/scene3d/pipeline/trials.rs) published 21 distinct recipes each. The first generic trials occurred on ticks 240 and 177 and took 7.2 and 4.4 ms of command recording. Neither trace recorded a foreground generic mesh build for the monitored receiver. These observations measure first use in the replay. They do not bound cold draws in other workloads.

Readbacks at 720p and 4K covered ticks 181–212 and 236–275 with the same seed and simulation steps. All 144 automatic frames matched the corresponding baseline RGBA8 bytes. The second interval included seven generic-receiver frames at 720p and five at 4K. The [mixed GPU fixture](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/compiler.rs) separately checks that an unready candidate defers timing, that prepared pipelines reach real draws and that the selected programs preserve the image.

### Controlled Ironwood replay

The [optimizer comparison](ForwardView.md#compare-the-current-optimizer-settings) used one Windows Vulkan executable built with `--config=fast-ui`, seed 33471, 110 skipped steps, 16 warm-up frames and 192 measured frames. Set `--frames 192 --check 16` on the replay command to reproduce this window. The runner used all six orders of the three modes at each resolution. It discarded complete groups when compilation or tests overlapped a run. After an interruption it resumed with a verified identical executable. All 12 groups passed the load check and contained identical scene work for each tick.

Each row includes 1,152 measured frames. P50 and P95 use individual offscreen frame completion times. The last two columns use the median total time across the six 192-frame runs and its change against the baseline. A positive saving means a shorter run. Timing includes simulation, UI, recording, submission and GPU wait. It does not measure presentation.

| Resolution | Mode | P50 ms | P95 ms | 192 frames ms | Saving |
| --- | --- | ---: | ---: | ---: | ---: |
| 720p | Baseline | 9.89 | 14.46 | 2,019.59 | — |
| 720p | Static MLIR | 9.62 | 14.62 | 1,955.20 | 3.19% |
| 720p | Automatic MLIR | 10.10 | 14.82 | 2,128.19 | −5.38% |
| 4K | Baseline | 15.46 | 27.36 | 3,253.40 | — |
| 4K | Static MLIR | 13.95 | 26.58 | 2,758.43 | 15.21% |
| 4K | Automatic MLIR | 14.63 | 29.00 | 3,070.47 | 5.62% |

Automatic MLIR won three of the six 720p pairs and four of the six 4K pairs. The median within-pair savings were 0.14% and 3.14% respectively. At 720p the runs show no consistent benefit. At 4K the median run improved but P95 increased. The static mode won four 720p pairs and five 4K pairs. It retains the MLIR transforms and disables adaptive measurement with `XRACK_RDG_ADAPTIVE=0`. The default keeps automatic GPU selection enabled. The baseline uses `XRACK_RENDER_OPTIMIZER=native` with the same executable. This experiment measures policy choices, without establishing a speedup over the retired Rust planner.

### GPU timings at 1920 × 1080

The table gives median GPU microseconds. The reference materializes the intermediate images for the linked filters and executes the other graphs in declaration order. Each row compares two executions in the same binary. It measures the effect of an optimization on that workload. It cannot isolate the cost of replacing a previous optimizer or predict whole-game frame time.

| Workload | Passes | Vulkan reference | Vulkan optimized | DX12 reference | DX12 optimized |
| --- | ---: | ---: | ---: | ---: | ---: |
| Linked image filters | 13 → 9 | 1,331.200 | 805.888 | 659.456 | 623.616 |
| Shared branch | 8 → 5 | 119.808 | 77.824 | 118.784 | 78.848 |
| Tree with shorter live ranges | 15 → 15 | 661.504 | 336.896 | 674.672 | 346.000 |
| Linear chain, image planning only | 5 → 5 | 75.776 | 75.776 | 78.848 | 78.832 |
| Pointwise blend with XRS fusion | 6 → 1 | 103.424 | 32.768 | 106.496 | 25.600 |

The linked filters used three processes per backend with 1,200 alternating pairs per process. Excluding the first 30 pairs in each process left 3,510 pairs. Each process selected serial submission after calibration. The optimized version reduced image copies from six to two. The other graphs used three runs with 24 timed frames per arm after warm-up. Across 72 fusion readbacks covering 540p, 1080p and 4K, the maximum observed channel difference was zero. The linear chain showed no meaningful GPU improvement and CPU recording increased from 11.6 to 14.8 µs on Vulkan and from 28.65 to 30.8 µs on DX12.

Run the [linked filter comparison](#linked-filter-regions-and-single-bloom) and the [image graph](ImageGraph.md) and [fusion](EffectFusion.md) benchmarks on the intended device. Use `benchmark_effect_graph` for image planning and `benchmark_point_fusion` for XRS. Device timing, compiler startup and presentation are separate measurements.

## Coverage

| Capability | Exercised path | Scope of the evidence |
| --- | --- | --- |
| Dependency analysis | [FrameGraph](../../crates/xrack-renderer-wgpu/src/rdg/mod.rs), resource versions, explicit edges, imports and exports | Undeclared operations inside a native callback remain the caller's responsibility. |
| Culling | Backward reachability and [XRG window version scheduling](../../crates/xrack-renderer-wgpu/src/rdg/window.rs) | The managed plugin test removes a dead shader and retains the consumer. Full-target deferred clears can drop overwritten versions. |
| Shader reflection | [Naga](../../crates/xrack-renderer-wgpu/src/rdg/reflection/mod.rs), reachable entries and minimum buffer sizes | Device validation checks format and complete pipeline compatibility. |
| Subresources | Buffer byte intervals, layer and mip ranges, per-range discard and initialization | The shadow atlas registers array and layer views. Unknown view ranges remain separate. |
| Transient storage | [Native image heaps](../../crates/xrack-renderer-wgpu/src/rdg/heap/mod.rs), [buffer ranges](../../crates/xrack-renderer-wgpu/src/rdg/heap/buffers.rs), cross-region handoff | Selected formats, mip chains, partial layer activations, arrays, storage writes and MSAA resolves on Vulkan and DX12. Repeated executions obtain new image wrappers over retired blocks. Sealed graphs pack buffer lifetimes and aligned slices. Imported, pinned, co-bound and exported resources retain their required isolation. |
| Pass merging | [BatchPlan](../../crates/xrack-renderer-wgpu/src/rdg/batch/mod.rs) and [ComputeChain](../../crates/xrack-renderer-wgpu/src/rdg/kernels.rs) | The tests cover non-adjacent overlays in a linked region, loaded color and depth, 4× MSAA and a final resolve, indexed and indirect draws, samplers, MRT and depth. The compute paths include AO, visibility, particles, GI, shadow fitting and managed plugins. Compatible resident triangle draws share a physical render pass. |
| Async compute | [Automatic placement](../../crates/xrack-renderer-wgpu/src/rdg/overlap/automatic.rs) across multiple fork and join intervals | Includes structured storage, [typed compute](../../crates/xrack-renderer-wgpu/src/rdg/managed/native.rs), uniform and sampler bindings, pitched filters, Vulkan same-family and separate-family queues and DX12. Native dispatch accepts multiple private outputs and checked indirect arguments. Compatible shader, geometry, indirect, copy and readback consumers bind those results directly. The private binding tests cover overlapping reads, rectangular mip arrays, cube maps, storage texture reads and writes, depth comparison, private texture reuse and imported output publication. Storage images use one mip per view. |
| Split barriers | Vulkan events and DX12 paired transitions | Eligible heap ownership changes and independent work between [private image uses](../../crates/xrack-renderer-wgpu/src/rdg/overlap/image.rs). Wgpu tracks transitions on ordinary resources. |
| CPU recording | [Weighted partitioning](../../crates/xrack-renderer-wgpu/src/rdg/workers.rs), preparation, graph schedule reuse, typed commands and deferred composition | [Background setup](../../crates/xrack-renderer-wgpu/src/rdg/setup.rs) and recording within a fork use the worker pool. Owned scene passes follow compiler order while raw encoder prefixes and external commands remain fixed. Opaque host code is never assumed thread-safe. |
| Frame coverage | [World and forward declarations](../../crates/xrack-renderer-wgpu/src/scene3d/screen_lighting/forward.rs), screen lighting, display, [window composition](../../crates/xrack-renderer-wgpu/src/rdg/window.rs) and painter packets | Physical identities connect multiple viewports to Canvas. The [recorder](../../crates/xrack-renderer-wgpu/src/rdg/scene.rs) accepts depth, AO, geometry, shadow, clustering, forward, lighting and display commands. Only complete verified regions can move. Recorded world commands preserve their order. Opaque callbacks, external textures and presentation can still impose fixed boundaries. |
| Inspection | [Frame history](../../crates/xrack-renderer-wgpu/src/rdg/inspect/history.rs), [Perfetto export](FrameGraph.md#inspect-dependencies-in-perfetto), resource lifetimes, per-fork and per-command timing, actual CPU thread spans, heap offsets and [resource previews](FrameGraph.md#inspect-an-overwritten-resource) | [Offline validation](../../tools/profiling/rdg_replay.py) checks queue clocks and dependencies. [Executable replay](../../crates/xrack-renderer-wgpu/src/rdg/overlap/replay.rs) requires the managed program and equivalent imports. The [explorer](FrameGraph.md#trace-explorer) connects range selection, command groups, dependency chains, heap ownership and cross-capture changes. Timed path weights require a complete matching timeline. Merged groups use one duration each. An incomplete path is ranked by number of passes. |
| Shader fusion | Shared SSR/GI receiver work, MRT Bloom and flare, pure independent filter chains | Guarded by equivalent sample grids, formats, shader effects, output budgets and measured performance. |
| GPU specialization | Local decisions, 4- and 8-way joint comparisons, queue order, cold start, cached replay and drift | The [compute set trial](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tuning.rs) measures up to three legal assignments, then compares queue policies against the original serial order. Measured policies check repeatable frame regressions. Named TimedArena graphs replay verified per-pass costs. Fresh automatic launches use in-memory learning. A writable profile directory enables cross-process reuse. |
| Compiler transforms | [MLIR image rewrites](../lib/Dialect/XRG/Transforms/Images.cc) and [plan verification](../bindings/rust/graph/verify.rs) | The [frame pass](../lib/Dialect/XRG/Transforms/PlanFrame.cc) schedules typed resource uses with order edges and verifies whole-resource retirement before aliasing. Live filter fusion requires a single same-coordinate read at each consumer. Non-adjacent fusion cannot cross an impure region, preserved intermediate or storage hazard. |

## Linked filters and single Bloom

The measurements in this section predate live fusion of the final filter dispatch. They document the previous nine-pass schedule. These comparisons use the same Windows host and RTX 4080 described below. Each pair of API and resolution has five independent processes. Each process renders 150 rounds, rotates the order, waits for each submission and discards the first 30 rounds. P50 is the pooled median. P95 uses nearest rank. All times are microseconds. CPU submission ends when work is queued. Completion includes the wait. The GPU interval, submission interval and completion interval overlap and cannot be added.

### Linked filter regions

The [workload](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tests/filters.rs) links horizontal and vertical filters with a color transform, three independent raster passes and an output copy. The reference pins each intermediate image and executes on the primary queue. Forwarding removes four image transfers, taking the graph from 13 to 9 passes and from six to two managed image copies. Each run fixes the controller decision *before* rotating through all six schedules. The selected result reuses the measurement for that schedule. It excludes calibration and only represents this workload.

| API and height | GPU P50 | Reduction | GPU P95 | Submit P50 | Completion P50 | Faster GPU pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vulkan 720p | 615.936 → 380.928 | 38.15% | 806.912 → 385.024 | 139.50 → 123.05 | 817.45 → 560.25 | 600/600 |
| Vulkan 1080p | 1339.392 → 809.984 | 39.53% | 1944.576 → 1147.904 | 162.90 → 154.80 | 1589.45 → 1033.95 | 598/600 |
| DX12 720p | 312.320 → 289.792 | 7.21% | 317.440 → 290.816 | 222.00 → 188.55 | 597.80 → 539.60 | 600/600 |
| DX12 1080p | 660.480 → 626.688 | 5.12% | 723.968 → 918.528 | 274.80 → 239.50 | 1010.00 → 938.70 | 566/600 |

All 20 processes chose serial forwarding. All 220 first and last RGBA8 comparisons were byte-exact. At 1080p the primary plan accounts for 49,766,400 bytes before forwarding and 24,883,200 after. Keeping the native queue available also allocates two private slots totaling 16,588,800 bytes. Together these account for 41,472,000 bytes, a 16.67% reduction. These are buffer and image payload sizes. They exclude imported assets, alignment, driver allocations, shader memory and presentation.

Within the compute-first path, grouping three native lists at the common wait reduced median CPU submission costs by 10.18% and 3.12% on Vulkan and 7.57% and 6.48% on DX12 at 720p and 1080p respectively. Median GPU time with grouping remained higher than serial forwarding at all four settings. In six separate cache trials the controller accepted 16 samples on first use and restored all three medians and the selected policy on frame one in a new process with zero fresh samples. Doubling the raster load changed the workload key and triggered 16 new samples every time.

DX12 1080p needs a separate tail check. The first five runs had a 26.87% increase in pooled GPU P95. Twelve additional six-arm processes, using rotations 6 through 17, produced 1,437 complete measured rounds after rejecting three rounds with missing timestamps. P50 again fell from 660.480 to 626.688. P95 rose from 964.608 to 971.776 and P99 fell from 1034.240 to 1020.928. Seven of twelve processes improved P95. The tail varies even when the median is stable.

### Two-arm latency check at 1080p

To isolate the selected policy from the four unused alternatives, a separate run alternated only the materialized baseline and the preselected arm. Ten fresh processes per API each rendered 1,200 pairs. After 30 warm-up pairs per process, all 11,700 remaining pairs per API had valid timings. Every process selected serial forwarding and improved GPU P50. All 60 readback checks matched.

| API | GPU P50 | Reduction | GPU P95 | GPU P99 | Faster GPU pairs | Completion P50 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vulkan | 1335.296 → 808.960 | 39.42% | 2127.872 → 1274.880 | 3104.768 → 1626.112 | 11,672/11,700 | 1715.30 → 1144.30 |
| DX12 | 662.528 → 627.712 | 5.26% | 1252.352 → 1220.608 | 1301.504 → 1271.808 | 10,299/11,700 | 1224.10 → 1146.45 |

P95 improved in all ten Vulkan processes and nine of ten DX12 processes. DX12 GPU P95 fell by 2.54% in this comparison. Its direction differed between the long two-arm comparison and the two shorter six-arm comparisons. Keep the results separate. The data do not identify a cause for that difference. On DX12 median CPU submission time fell from 365.45 to 337.50, while CPU submission P99 rose from 2174.80 to 2236.30.

### Single Bloom handoff

The [second comparison](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs) renders 120 meshes with camera motion, reflections, global illumination and one five-level raster Bloom pyramid. Both renderers use the same shared screen trace. A released RGBA16F lighting image replaces one allocation. The initial Bloom allocation count falls from five to four. A retained head stays private when independently adjustable exposure needs it. A separate ten-case readback test covers sparse masks, retained views, disabled lighting, 4× MSAA and a change of trace scale.

| API and height | Reused bytes | View GPU P50 | Bloom GPU P50 | View GPU P95 |
| --- | ---: | ---: | ---: | ---: |
| Vulkan 720p | 1,843,200 | 251.904 → 250.880 | 64.512 → 64.512 | 277.504 → 277.504 |
| Vulkan 1080p | 4,147,200 | 460.800 → 459.264 | 80.896 → 80.896 | 709.632 → 709.632 |
| DX12 720p | 1,843,200 | 224.256 → 224.256 | 31.744 → 31.744 | 539.648 → 539.648 |
| DX12 1080p | 4,147,200 | 454.656 → 454.656 | 47.104 → 47.104 | 1399.808 → 1429.504 |

All 40 readback pairs matched. The small changes in median GPU time varied between processes. The repeatable benefit here is the reduction in texture allocations.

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

### Linked filter and submission checks

The earlier measurements in this file used the build configurations available at the time. The [current desktop default](ImageGraph.md#application-builds) enables live MLIR. The [viewport branch test](../../crates/xrack-renderer-wgpu/src/render_feature.rs) checks the output pixels and the XRG producer certificate. For the two equal gain branches the compiler returns one producer and both operands of the join refer to it. The sequence executes four passes. The runtime-only build executes the five declared draws when the user registers this graph dynamically without an offline package.

Run `bazel test --nocache_test_results --test_output=all --test_arg=--include-ignored --test_arg=--test-threads=1 --test_arg=--nocapture --test_arg=render_feature_viewport_matches_the_authored_chain --test_arg=rdg_benchmark_linked_filter_regions //crates/xrack-renderer-wgpu:texture_budget_test` on a supported GPU and repeat with `--config=render-aot`. The default invocation needs no optimizer variable. The managed image-filter comparison checks both the live rewrite and the portable lookup. Row forwarding remains active with GPU sampling disabled. The independent queue timing comparison requires GPU measurements.

The desktop Vulkan run passed 381 renderer tests with 69 ignored by the regular suite. The targeted release selection passed 204 cases on each of Vulkan and DX12. The separate Scene3D, custom rendering and traffic suites passed 332, 39 and 11 cases respectively. Targeted hardware runs include tests that the regular suite skips. Test names overlap. In an additional [pixel test](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tests/pixels.rs), both backends returned the expected pixels for six input formats, including a depth subresource, across serial, compute-first and graphics-first recording. A separate inspection of ten captures checked 34 graphs and 12 queue intervals. The moving viewport capture joined an HDR resolve to a different submission by texture identity. The combined graph describes the dependency. Only measured passes receive GPU times.

An earlier Vulkan run of the [custom renderer suite](../../tests/rendering/custom/custom_render_test.rs) hit a Windows access violation, 0xc0000005, after starting `world_gpu_raw_gltf_tracks_and_parent_chain`. The exception address was zero. The faulting thread had a return address in `nvoglv64.dll`. The same binary passed all four GPU world tests in five isolated runs and all 39 cases in two full repeats. To reduce device churn, the test fixture now shares one offscreen device across 37 initializations and creates fresh renderers for each case. The 39 cases passed four single-thread Vulkan runs, two two-thread Vulkan runs and one DX12 run after this change. None of the assertions changed. This evidence does not isolate the cause of the crash or rule out a recurrence.

### Earlier mixed-scene verification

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

### Linked filter regions and single Bloom

Run each ignored benchmark separately. Use the two test names below with the same executable, device, resolution and rotation. Keep each log from one process and collect a separate group for each workload.

```text
bazel test --config=fast-ui --config=render-mlir --nocache_test_results \
  --test_env=WGPU_BACKEND=vulkan --test_env=XRACK_GPU_BACKEND=vulkan \
  --test_env=XRACK_RENDER_OPTIMIZER=auto --test_env=RUST_TEST_THREADS=1 \
  --test_env=XRACK_RDG_FILTER_HEIGHT=1080 --test_env=XRACK_EFFECT_ROUND=1 \
  --test_env=XRACK_TEST_QUEUE_SCALE=1 --test_timeout=900 \
  --test_arg=--ignored --test_arg=--nocapture \
  --test_arg=rdg_benchmark_linked_filter_regions \
  //crates/xrack-renderer-wgpu:texture_budget_test

python tools/profiling/rdg_compare.py --start 31 -o filters.json run1.log run2.log run3.log run4.log run5.log
```

For the [filter comparison](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tests/filters.rs), keep the full six-arm log. Arm 0 materializes intermediate images and runs on the primary queue. Arms 1, 2 and 3 forward the intermediate buffers with serial, compute-first and graphics-first submission respectively. Arm 4 adds an output buffer copy to arm 2. Arm 5 submits its native dispatches separately. The tool pairs arm 0 with the schedule chosen during calibration and excludes a whole round if one timestamp is missing. It checks all eleven image comparisons, the order of every arm, the plan shapes and the number of complete groups. For replay, point `XRACK_XRG_PROFILE_CACHE` to a new directory, rerun with `XRACK_TEST_REPLAY=1`, then remove that flag and set `XRACK_TEST_QUEUE_SCALE=2` to change the workload.

To measure latency without the other four schedules, add `--test_env=XRACK_RDG_FILTER_PAIRS=1200` at 1080p and use rotations 1 through 10. The two arms keep their original IDs. Each process verifies the chosen schedule against the reference in round one and reads both schedules back again in the last round. Pass the ten logs to the comparison tool with `--start 31`. It separates six-arm and paired measurements even at the same frame count.

The live pipeline now lowers the 13-pass reference to eight passes. The precompiled pipeline forwards rows and keeps nine passes. To measure only the additional fusion, add `--test_env=XRACK_TEST_FILTER_ROWS=1` with the live compiler. This pins the reference kernel boundary with a redundant explicit edge. Both arms keep two transfers, use the primary queue and record the same workload. The comparison tool separates this case from the learned queue policy.

For the [single Bloom comparison](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests/highlights.rs), replace the filter name with `rdg_benchmark_single_bloom_handoff` and set `--test_env=XRACK_XRG_BLOOM=off` to fix raster reduction on both renderers. Bloom remains enabled. The tool checks the two RGBA8 readbacks, extent, transferred texture size, pass counts and execution order. The GPU measurement spans the first through last measured pass. The `bloom` metric spans only the Bloom passes. Both comparisons time CPU submission and completion separately. Use both backend selectors for DX12, switch the height to 720 for the smaller view, and vary the rotation from 1 through 5. The first 30 rounds in each process are warm-up.

Add `--test_env=XRACK_TEST_DISPLAY_FXAA=1` for the HDR input handoff. Use `rdg_display_plan_reuses_full_size_lighting_for_fxaa` with `XRACK_RDG_CAPTURE_DIR` set to an existing directory for the six-frame interactive report in `display-history.html`. Frame five exercises a 641 × 361 scene, shadows, AO, half-resolution SSR and GI, Bloom, tone mapping and FXAA. The `lighting and Bloom` graph contains declared work. The GPU timeline contains the recorded intervals, including fused dispatches and cached stages.

For schedule replay, run `rdg_gpu_history_rewrites_real_lifetimes` twice with the same new `XRACK_XRG_PROFILE_CACHE` directory. Set `XRACK_TEST_SCHEDULE_PROFILE=cold` on the first invocation and `warm` on the next. Both invocations check the readbacks. The second also requires a matching hint before recording. It may subsequently reject the hint and learn again from live GPU costs.

See [runtime selection](AdaptiveRendering.md) for calibration and replay, and [execution contracts](FrameGraph.md) for binding, lifetime and synchronization requirements.

# XRack render dependency graphs

Use `xrack::renderer::rdg` for resource declarations, execution, and frame inspection. The [submission planner](../../crates/xrack-renderer-wgpu/src/rdg/submit.rs) and [native plugin layout](../../crates/xrack-renderer-wgpu/src/feature_graph.rs) use the same [graph](../../crates/xrack-renderer-wgpu/src/rdg/mod.rs). Forward, world and postprocessing keep specialized lowering. The capture can include these scopes without changing how they render.

## Resource versions

```rust
use xrack::renderer::rdg::{Access, FrameGraph, Kind, Pipe};

let mut g = FrameGraph::default();
let input = g.resource("imported", Kind::Buffer { bytes: 4096 }, true);
let output = g.resource("filtered", Kind::Buffer { bytes: 4096 }, false);
g.pass("copy", Pipe::Copy, [
    input.all(Access::CopySrc),
    output.all(Access::CopyDst),
], false);
g.export(output)?;
let plan = g.compile(false)?;
```

A pass declares resources before recording. An entry with `keep = true`, an imported write or an exported version keeps its producers alive. Use `depends_on` for extra ordering edges. Each write replaces the version of its range. The compiler removes unused versions first, then orders live reads and writes and assigns reusable slots in execution order. Two live ranges that overlap in the same pass cannot alias.

Buffer ranges are in bytes. Single-sample color images use half-open ranges of `layer * mips + mip`. Use a separate declaration for each disjoint range or an entire resource with `all`. A read of an uninitialized region, a conflicting use in one pass, a foreign handle or a missing export fails compilation. Byte counts estimate payload size before driver alignment. They exclude imported objects and driver allocations.

## Executable regions and shader reflection

Submission masks and live submission orders go through the same dependency checks. The native forward planner and the native and XRG world planners lower their ordered producers to [typed regions](../../crates/xrack-renderer-wgpu/src/rdg/region.rs). Tokens in these regions express ordering only. Per-view and world executors still own their device resources. The [screen lighting region](../../crates/xrack-renderer-wgpu/src/scene3d/screen_lighting/frame.rs) also supplies actual texture lifetimes, read bindings, attachment versions and the pass list used for encoding.

Compile a [`ShaderInterface`](../../crates/xrack-renderer-wgpu/src/rdg/reflection.rs) from WGSL or from a validated Naga module. Use `entry(name)` to select one entry point, including accesses in called functions. `FrameGraph::reflected` takes a mapping from reflected group/binding pairs to declared versions and a list of color outputs with their load flags. It handles compute and fullscreen fragment stages with resource-free vertex shaders. Binding formats and detailed pipeline compatibility remain subject to device validation. Samplers carry no storage. Use `FrameGraph::reflected_ranges` to map each binding to a resource and a half-open range. Buffer offsets count bytes. Images use the same layer and mip numbering as `Resource::at`. The shader supplies the access mode, and compilation checks bounds. The caller must prove the range covers every address in the dispatch. Vertex buffers, copies and external side effects still need explicit declarations.

[GpuWorld visibility](../../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/visibility.rs) uses the complete shader source for both pipeline creation and reflection. Actor bin counts occupy the tail of the visible index buffer. Meshlet marks and prefixes update separate counter words. The compiled subgraphs specify the bindings and dispatch order for parallel compaction. World-owned storage remains imported. The controller compares a single compute pass with separate passes, keeping a dispatch boundary between dependent kernels in either case. Native mode keeps separate passes. The ignored GPU test `benchmark_visibility_passes` compares both paths with the serial reference and reports GPU timestamps for repeated dispatches.

Use `Kind::Attachment` for imported single-view depth and color targets with an explicit sample count. A loaded attachment or a read-modify-write storage binding requires initialized contents. Use `resolve_color` for the same-pass write into a single-sample output. Adjacent intervals on the same resource with equal before/after states are coalesced.

Storage-only plugins can use `RenderFeatureGraph::prepare_wgsl` to derive reads and writes from reachable group-zero bindings. Map binding numbers to scratch names. Declare an intermediate with `storage_slice` and bind it with `storage_binding` to permit different logical sizes to share a physical buffer across disjoint lifetimes. Bind exactly that range. A full buffer request for a slice is rejected. This optimization reuses a whole compatible allocation at offset zero and does not alias unrelated texture formats or allocate platform heaps.

## Shared immutable expressions

Use [`rdg::CommonGraph<K, D>`](../../crates/xrack-renderer-wgpu/src/rdg/common.rs) when independent features describe pure computations on the same immutable versions. Every call to `import` creates a new version. Reuse that ID for readers of the same snapshot. Create a fresh ID after a write, a resolve or a different viewport. The kernel key includes all parameters, sampler state and shader semantics. The descriptor key includes result format, extent, sample count and usage.

```rust
let mut values = rdg::CommonGraph::default();
let depth = values.import(("depth", size));
let a = values.pure("unproject", ("xyz", size), &[depth])?;
let b = values.pure("unproject", ("xyz", size), &[depth])?;
let plan = values.compile(&[a, b])?;
assert!(plan.shared(a, b));
```

The live renderer interns equal typed keys for the XRG image optimizer. Native builds use structural value numbering. Input order matters. `order()` lists live operations once in dependency order and `producer(id)` resolves an alias to the surviving value. Use `used_mlir()` to identify the selected compiler. The plan is a description only. Its owner provides an implementation that can execute the shared work. Keep callbacks, mutable resources and external side effects outside this graph.

### Generating a multi-target fragment shader

[`rdg::FragmentGraph`](../../crates/xrack-renderer-wgpu/src/rdg/fusion.rs) takes a common WGSL helper library and ordered calls from the same pixel position. Declare a boolean guard and a terminal shading call for each output. The compiler canonicalizes reachable expressions, emits shared values once, preserves guards around terminal calls and flattens named result structures into color locations. A terminal may return one `vec4f` directly or a structure of `vec4f` fields. Use `uv()` to request the vertex shader’s `@location(0) vec2f` interpolation alongside `position()`. A false guard returns zero. The compiler rejects writes, atomics, discard, unsupported uniformity requirements and excess targets. The caller must prove that the sample grids and immutable inputs match and that intermediate helpers can be evaluated eagerly.

[Bloom and flare](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/paired/mod.rs) can use different thresholds, channel modes, gain and knee parameters while sharing the same four HDR samples. The generated shader retains the exact texel loads at even extents and the original interpolated UVs at odd extents. The device must support two RGBA16F attachments. Matching extraction settings retain the existing shared-prefix policy.

The reflected graph schedules the extraction draws together, reconstructs the two chains in sequence and exports two distinct images. Smaller levels with disjoint lifetimes can share slots. The display lease prevents overwriting retained outputs. The GPU comparison times just the one or two extraction draws and checks frame cost. Both candidates run the same reduction and reconstruction plan. Graph memory totals exclude device alignment, bind groups and retained views.

SSR and SSGI use this generator with a four-target budget. If generation fails the two independent entries remain available. Use `Renderer::screen_pipeline_coverage()` for screen lighting draw requests, hits, first-use creation, prewarmed hits and late variants. The optional XRS worker prepares alternate trace pipelines. These counters cover the lighting pipeline cache, excluding other passes and driver-internal caching.

## Scheduling to a memory budget

Use `g.compile_packed(false, Some(bytes))` to inspect a single-queue schedule or `rdg::Arena::packed(device, &g, Some(bytes))` to allocate it. A limit of `None` still enables scheduling. The ordinary `compile` and `Arena::new` methods retain declaration order. Native plugin registration uses packing after the Rust or live MLIR planner has supplied a legal starting order, unless `XRACK_RENDER_OPTIMIZER=native` is selected.

Packing searches up to 64 live passes and 256 declared resources. The beam retains up to 12 promising partial schedules and checks every final candidate against the original hazard edges. It may move independent producers to shorten resource lifetimes. Color callbacks, explicit side effects and writes to imports remain at their original boundaries. Larger graphs retain the starting order. The original order wins allocation ties. A budget rejection happens before creating GPU resources.

Each descriptor class needs at least as many slots as the largest set used in one pass or the set exported together. The sum gives `lower_bound_bytes`. When `minimum_storage_proven()` returns true, the assignment meets that lower bound for whole-resource reuse with these fixed pass declarations and exact descriptor compatibility. Changing formats, tiling, suballocation or rewriting the shaders can change the bound. A gap means that optimality is unknown. Insights also shows `baseline_bytes` and `schedules_tested`.

The four-branch copy regression moves each extraction next to its producer. Four 1 MiB scratch buffers and four 4-byte outputs originally needed 4,194,320 bytes. The packed order needs 1,048,592 bytes and reproduces every output word. These figures count buffer payload only.

### Learning pass costs on the GPU

Use [`rdg::TimedArena`](../../crates/xrack-renderer-wgpu/src/rdg/feedback.rs) for repeated execution of the same graph. Create it once with `TimedArena::new(device, queue, &graph, limit)?`, import resources, then call `encode` using the normal arena callback. Submit encoders in order. Inspect `arena().plan()` and reacquire any exported buffer or texture after encoding because a rewrite may change its backing. Imported resources survive a rewrite.

With encoder timestamps and 2–64 live passes, the executor discards one warm-up and takes five complete per-pass GPU measurements. It considers declaration order, memory-oriented orders and a schedule prioritizing the longest downstream paths. Each candidate goes through hazard, barrier, wait and slot placement again. The single-queue cost model ranks allocated bytes and time spent holding transient storage when estimated execution times tie. A caller-supplied budget limits each allocation plan. The original plan sets the ceiling by default. In-flight resources and query storage are outside this payload count.

The executor validates the proposed order with another warm-up and five GPU spans. It restores the original order if at least four spans exceed the previous median and the new median is slower by more than both 5% and 2 µs. Four consecutive invalid readings also stop calibration. Use `medians_ns()`, `settled()` and `reverted()` to inspect the result. A settled arena stops issuing timestamps. Recreate it when the workload changes substantially. Without encoder timestamps, the executor keeps the initial legal order.

`schedule(false)` returns the current execution plan, including a rollback. A backend with a separate compute lane can request `schedule(true)` to rank orders by estimated completion across both queues using measured pass durations and explicit dependencies. Queue retirement clocks guard aliasing. Ordinary `encode` remains single queue. For an eligible compute root, [`into_overlap`](#reusable-dual-queue-graphs) can execute the split and time it.

## Recording and barriers

`rdg::Arena::new(device, &g)` compiles a single-queue plan, combines usage flags per physical slot and allocates transient resources. Bind external handles from the same device with `import_buffer` or `import_texture`. Access only declared resources and ranges in recording callbacks. Finish every declared write, including pixels outside a scissor if another pass will read them. Avoid retaining a transient handle or modifying its contents with out-of-band queue writes.

```rust
let mut arena = xrack::renderer::rdg::Arena::new(device, &g)?;
arena.import_buffer(input, source)?;
arena.encode(encoder, |_, bindings, cmd| {
    cmd.copy_buffer_to_buffer(bindings.buffer(input)?, 0, bindings.buffer(output)?, 0, 4096);
    Ok(())
})?;
```

The executor batches transitions for each pass and uses mip and layer selectors on textures. The wgpu tracker owns the final backend barriers. For mixed buffer ranges it also resolves the whole-buffer state. A graph may call `record_parallel(workers, callback)` on a native host to obtain command buffers in submission order. Callbacks operate on private encoders and must be safe to invoke concurrently. The maximum is eight workers. Small passes may cost more to distribute than to record serially.

The ordinary frame uses a compile-time critical-path schedule for every occupancy mask across nine submission stages. The checked live XRG schedule can override it. Set `XRACK_RENDER_OPTIMIZER=native` to select the original stage order. With `XRACK_RDG_PARALLEL=1`, the window worker can hand off independent image coverage recording while it records scene and canvas packets. Final submission still follows resource order. Existing UI trees and native callbacks are opaque at this boundary.

## Independent compute producers

`RenderDevice::request_with_compute(instance, surface)` explicitly requests a compute lane. It returns a normal render device and a `ComputeLane`. This separate device path targets standard graphics and compute features. Use the normal device request for native ray-query and vendor upscaler negotiation. Check `lane.independent()` before expecting two queues.

On Windows or Linux x86-64 Vulkan, the device requests a second queue in the same family when supported. Other adapters take the serial path. Build a plan with `g.compile(lane.independent())`. A compute root must have no incoming dependencies and exactly one full `StorageWrite` buffer, and have a downstream consumer on a different lane for asynchronous submission. The WGSL entry is `main` with one writable `array<u32>` at group 0 binding 0. Call `lane.launch(&plan, producer_index, wgsl, groups)`, submit independent graphics work and call `job.join()` before consuming the returned wgpu buffer. The Vulkan path performs an initialization submission and host wait at launch. It then uses a binary semaphore and a copy to join the result. Dropping an unjoined job waits for its fence. Use this path for substantial independent producers. Two visible queues do not guarantee concurrent hardware execution.

Multi-queue planning uses a two-component clock. Queue order advances one component. Dependencies import prior completions from the other queue. A physical slot can be reused only when all accesses to the old owner precede every access to the new owner, including disjoint ranges. The planner never adds a queue wait just to save storage. This applies to plans compiled with the compute lane enabled. The Vulkan producer uses a private buffer and a copy at the join. Scene passes borrowing frame textures and cross-family transfers remain on their existing paths.

### Reusable dual-queue graphs

Use the [overlap executor](../../crates/xrack-renderer-wgpu/src/rdg/overlap.rs) for repeated submission of a graph with one independent compute root. The producer must be the first live pass, write a complete private storage buffer and have no incoming dependencies or other side effects. A graphics pass must occur between that producer and the first dependent pass. Keep the WGSL and dispatch dimensions fixed for the life of the executor. The producer's buffer is zeroed before each dispatch.

```rust
let (device, queue) = lane.gpu();
let timed = rdg::TimedArena::new(device, queue, &graph, Some(graph_budget))?;
let mut exec = timed.into_overlap(&lane, producer, shader, groups, private_budget)?;
exec.import_buffer(output, &readback)?;
let index = exec.submit(rdg::QueuePolicy::Auto, |pass, bindings, encoder| {
    record_consumer_or_graphics(pass, bindings, encoder)
})?;
```

Conversion freezes the plan and carries imports over. The second budget covers a reusable private output slot in addition to the arena payload. The slot becomes available after an asynchronous initialization clear. The executor records all callbacks before submission. On eligible x86-64 Windows or Linux Vulkan devices it launches the compute producer on the second queue and submits the independent graphics prefix on the first. A binary semaphore gates the copy and remaining work. The command buffer, descriptor, pipeline and slot are reused only after both queues retire. A busy or unavailable slot, an insufficient staging budget or a single-queue adapter takes the serial path. The one-shot `lane.launch` API retains its original behavior.

`QueuePolicy::Auto` compares GPU spans including the join on devices with comparable clocks. It uses paired warm-up, hysteresis and drift checks. `Serial` and `Overlap` request explicit paths for diagnostics. Check `used_independent()` for actual execution, `private_bytes()` for extra storage, and `poll()` for a completed sample. The intersection of the graphics and compute timestamps includes stalls, so a positive intersection alone does not imply improved throughput. The [GPU test](../../crates/xrack-renderer-wgpu/src/rdg/overlap/tests.rs) checks the simulation result, the unwritten tail, a rendered scanline and the serial fallback. Set `XRACK_TEST_QUEUE_SCALE=8` to increase the shader loop counts.

### Direct storage draw

For a single read-only consumer, call `with_storage_draw` on a prepared [overlap arena](../../crates/xrack-renderer-wgpu/src/rdg/overlap/direct.rs). The graph must declare the first dependent pass as a graphics pass with exactly one full `StorageRead` of the unexported result and one full `Color` write to an internal, single-layer, single-mip RGBA8Unorm or RGBA16Float image. Later passes may read the image. No other pass may read or overwrite the producer result. Ineligible requests are rejected.

```rust
let mut exec = exec.with_storage_draw(r#"
    fn shade(pixel: vec2u) -> vec4f {
        let value = state[pixel.x % arrayLength(&state)];
        return vec4f(f32(value & 255u) / 255.0, 0., 0., 1.);
    }
"#)?;
```

The executor owns both the producer and this fullscreen draw. The callback records the other passes. On an independent submission the draw reads the private storage buffer after the semaphore wait. Its encoder is sealed before the callback resumes. On a serial submission it uses the ordinary arena buffer. Check `used_direct()` after submission. The private slot still counts toward the staging budget and is reused only after retirement. Exported images, consumer readback and synchronization still have their usual costs. The general callback path retains the copy at the join.

### Multiple producers

`TimedArena::into_producers` takes a slice of `ProducerSpec` values. The producers must be the first live tasks, have no incoming dependencies, and each write one distinct full private storage buffer. Programs are matched to tasks by pass index. All budgets and dependencies are checked before allocation. Work on the graphics prefix can run alongside the compute batch. The first dependent submission waits for the complete batch. An insufficient private staging budget or busy slot selects serial work for the batch. The direct storage draw remains a single-producer feature. The reported compute span includes gaps between dispatches.

## Inspect a frame

`FrameHistory::new(24)` keeps a bounded history for one renderer. Wrap each draw with `history.record(&mut renderer, |r| ...)`, then call `history.poll(&mut renderer)` during normal device progress. `latest()` exposes the current snapshot for an in-process viewer. `json()` and `html()` export the ring including GPU intervals, pass filters, per-frame lighting PSO counts, resource lifetimes, transitions and specialization decisions. Empty intervals remain missing. Do not sample a second capture object on the same draw.

```rust
use xrack::renderer::{GpuPassCapture, rdg};

let samples = GpuPassCapture::default();
samples.sample(&mut renderer, 1, 1);
let (image, mut report) = rdg::capture(|| renderer.snapshot(&root, 640, 360, 1., &input));
// After the submission has retired, poll on the renderer thread.
renderer.poll_viewport_gpu_timing();
report.attach_gpu(&samples, 1);
let html = report.html();
let json = report.json();
```

Capture runs on the calling thread. The HTML and JSON reports show dependency edges, passes, resource lifetimes, slot assignments, queue waits and transitions. Timings use GPU timestamps when available. A missing or truncated timeline stays empty. Each scope has its own slot namespace. A scene command buffer remains a single submission node. A background worker outside the capture scope does not contribute a second submission trace.

## Offline and live optimization

The feature compiler specializes stages whose blend strength is known to be one. It removes redundant mixing and allows the shared-memory filter to reuse straight color conversions. The offline range declares `unit_strength`, checked together with its sampling offsets before execution. Old packages without this field remain valid. Live compilation also uses the strength bit in the verified grid key, so different strengths of the same source have distinct specializations.

To compare a prior package with a newly built one, set `XRACK_RDG_BASE_PACKAGE` and `XRACK_RDG_BENCH_PACKAGE` to the two four-stage files when running `benchmark_adaptive_scene`. Both arms then use adaptive selection. Without the baseline package, the original static versus adaptive comparison is preserved.

### Shared specialization

Use [`specialization::Family<T>`](../../crates/xrack-renderer-wgpu/src/scene3d/specialization/mod.rs) inside a renderer viewport to select between two or three equivalent implementations. The first choice is the fallback. The caller owns eligibility, resource lifetimes and output equivalence. Never offer a choice that changes quality, exceeds the current budget or requires an unsupported pipeline.

```rust
use xrack_renderer_wgpu::specialization::Family;

let blur = Family::new("app/blur", 1, ("direct", Blur::Direct), ("tiled", Blur::Tiled));
blur.record_region(ctx.frame.size, (ctx.color_format, radius), |path| {
    encode_blur(ctx, path)
})?;
```

`record_region` calls the encoder once. Use one to sixteen contiguous XRack-tracked passes, including passes opened by `SceneExtensionRender::begin_color_pass`. The controller measures the region and the surrounding frame. It excludes the candidate's own labels from the layout check so different pass counts can compete. An error, empty region or truncated capture cannot train the selector. For a choice that spans several stages or uses raw wgpu commands, call `choose_frame(size, workload)` once, execute the returned choice, and expect only a frame median. Whole-frame training requires one viewport.

Give each family a stable, unique name. Bump the revision when the programs change. Include relevant view, format and workload classes in the key. Exclude per-frame counters. The controller also keys on value type, resolution, candidate labels and measurement mode. Outside a supported renderer scope, both APIs use the default. Calls with the same key must represent the same work.

The renderer keeps up to 64 active workload entries. Offline effects, eligible shadow receivers, incremental versus full AO, XRS probe material evaluation and plugin choices share one round-robin measurement per frame. Geometry thresholds participate with triangle calibration enabled. Combined versus split depth reduction requires `XRACK_HIZ_REDUCTION=auto`. Explicit AO overrides remain available through `XRACK_INCREMENTAL_AO`. Probe GI compares recomputation only when the existing plan allows material storage and a multi-step solve is required. Temporal replay and the number of bounces remain under the original plan.

Read `renderer.specialization_feedback()` for all families or `renderer.effect_feedback()` for offline packages alone. `report.attach_feedback(&renderer)` adds family names, timing medians and decisions to the JSON and HTML reports. A whole-frame choice leaves `kernel_ns` empty. The ignored test `specialization_unifies_ao_and_plugin_without_inspector` exercises both plugin APIs alongside AO. `benchmark_common_ao` alternates fixed incremental and adaptive AO on the same device with identical motion.

### GPU feedback for offline packages

Eligible [effect packages](ImageGraph.md) provide up to three implementations of the same range. The shared controller uses timestamps for the effect and the surrounding frame. [Live MLIR candidates and joint comparisons](AdaptiveRendering.md#shared-runtime-feedback) participate in the same rotation. The renderer alternates paired measurements after warming each program. It drops missing, truncated or mismatched pass layouts. A deferred build or a fallback draw cannot supply the challenger's measurement.

A candidate needs at least five wins across six pairs and a median improvement of at least 5%. A kernel win is vetoed if at least four frames slow down and the median frame loss exceeds both 3% and 2 μs. A 5% frame improvement with five frame wins may break a tie when kernel time does not increase. A local slowdown up to 10% is allowed only if all six frame pairs improve and the median frame saving reaches 8%, 2 μs and twice the additional local cost. Separate screen-space traces can also compare SSR-first and GI-first schedules on whole frames, outside the local trace comparison.

The controller holds the result for 240 draws, checking approximately once every 16 draws. A different frame layout prompts immediate confirmation. When the layout matches, a kernel time deviation over 35% must coincide with a relative change of at least 18% in its fraction of total frame time. This prevents uniform changes in GPU clock rate from continually reopening selection. Three consecutive deviations reopen selection early. The thresholds compare GPU times and do not estimate presentation latency.

Stable results are shared by matching renderers on the same thread. Set `XRACK_XRG_PROFILE_CACHE` to a writable application cache directory before device creation for reuse across launches. Optional `XRACK_XRG_PROFILE_TAG` separates application revisions. Cached records hold numeric hints only. The identity includes the adapter, backend, driver, shader family, target dimensions and view identity. The renderer checks eligibility before using a hint. Programs are still created on the device. Use `renderer.prewarm_render_feature(&feature)?` to start pipeline creation ahead of the first draw.

Inspect `renderer.effect_feedback()` or call `report.attach_feedback(&renderer)` before exporting an RDG capture. The report includes the current program, last complete medians, restoration flag, invalid samples, pipeline deferrals, switches, frame vetoes and retests. Absence of a median means no completed comparison. Deep neighborhoods initially assigned to compute can skip fragment replay. Explicit profile mode permits that comparison. Without timestamp support the static choice remains available. Set `XRACK_RDG_ADAPTIVE=0` for static execution. Live feature graphs retain the MLIR and XRS selector for split, fragment and compute alternatives.

For a paired regression of the old two-way selection against this controller, use `benchmark_adaptive_scene` with both package paths and `XRACK_RDG_PREVIOUS=1`. This switch only affects the test harness. The first renderer uses the previous policy. The second uses the new policy and emits a `feedback` row per resolution. Use separate cache directories for independent experiments.

The [GPU regression suite](../../crates/xrack-renderer-wgpu/src/rdg/tests.rs) covers slot reuse, per-mip transitions, parallel recording and Vulkan queue synchronization. The paired benchmark `benchmark_rdg_kernels` in the [effect tests](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/tests/mod.rs) reads `XRACK_RDG_BENCH_PACKAGE` pointing at the four-stage gain, X blur, Y blur, tint package built without an explicit engine. It alternates fixed and adaptive execution on the same device and reads the first and final output back for comparison. Run it in a live-MLIR build with `--ignored --nocapture --test-threads=1`. The measured endpoint is the effect GPU interval, excluding presentation and host-side shader compilation.

## Scene regression and timing

The ignored `benchmark_adaptive_scene` test uses the same package as the kernel benchmark. It creates two renderers on one device, toggles only the offline selector, draws 2,048 instances and a HUD, repeats a 64-step camera path and compares the final RGBA images. Set `XRACK_RDG_SCENE_FRAMES=192` and rotate `XRACK_EFFECT_ROUND` across processes. Run with one test thread. The output fields after `scene` are width, zero-based frame, adaptive flag, actual path, CPU submission nanoseconds, host time to GPU completion in nanoseconds, GPU interval in nanoseconds, interval count and effect GPU nanoseconds. GPU spans may include gaps. Each frame waits for GPU completion, so these results cannot establish presented FPS.

In the December 29, 2026 Windows AOT run on an RTX 4080, each configuration had five paired repetitions. For the 192-pair run, pooling the final 128 frames per repetition gave the following medians. The separate short run pooled the final 40 frames of 64.

| Backend | Size | Static completion, ms | Adaptive completion, ms | Long-run change | Short-run change |
|---|---|---:|---:|---:|---:|
| Vulkan | 3840 × 2160 | 1.2905 | 0.8245 | −36.1% | −39.8% |
| DX12 | 3840 × 2160 | 1.3104 | 1.1987 | −8.5% | +4.8% |
| Vulkan | 1920 × 1080 | 0.4464 | 0.4513 | +1.1% | −0.4% |
| DX12 | 1920 × 1080 | 1.1172 | 1.1071 | −0.9% | −1.7% |

At 4K the adaptive path chose compute in five of five long Vulkan runs and four of five long DX12 runs. At 1080p both arms used compute. The DX12 short runs varied considerably. First-use pipeline creation can also dominate CPU time. Report startup, steady state and scene results separately. This comparison measures kernel selection. It does not isolate the cost of frame scheduling, parallel recording or a second queue.

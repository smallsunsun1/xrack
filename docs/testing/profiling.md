# Frame profiling

The native host also writes a bounded `.render.csv` with up to 4,096 submissions. Columns include the window surface size, the last 3D raster size, sample count, draw count, revision, CPU stages and the interval from the last recorded input event to submission. Use the matching `.timeline.csv` to look up actual Metal display times by frame number. A missing presentation stays unmatched. `python3 tools/profiling/window_presentations.py --warmup 3 --seconds 9 "$directory"` processes a directory containing one such pair. See the [Ironwood window replay](../../examples/ironwood/README.md) for a reproducible workload.

Game windows add four columns to the render sidecar. `redraw_at_us` marks entry after the GPU gate on the submission clock. `gate_us` includes the time spent waiting for the next redraw after the gate denied a slot. On Metal, `drawable_us` measures the actual layer call and `prefetched` records a worker acquisition. The UI thread sees only the residual wait in `acquire_us`. These measurements can overlap.

Ordinary desktop windows on Metal, Vulkan and Direct3D 12 select a render
thread automatically. `XRACK_RENDER_THREAD=0` selects inline rendering.
`XRACK_RENDER_THREAD=1` also enables worker encoding for direct native renderer
clients. A screenshot or an explicit offscreen flush must return an encoded
buffer to its caller. It waits for that flush once, even when it contains
multiple intermediate passes. Uncapped game windows on Vulkan and Direct3D 12 can hand off a frame when two frames are allowed, preparation ahead is enabled and late input is disabled. Single-frame or rate-limited games keep inline submission. Metal games use their display gate. Embedded
views, mobile hosts and WebAssembly retain their existing defaults.

The GUI thread evaluates components, lays out items, resolves interaction
state, records the painter commands and runs user callbacks. The worker
receives an immutable handle table and owned commands and vertices. It
schedules layers, expands atlas quads, stages uploads, builds fan indices,
resolves pipelines and bindings, opens intermediate render passes, encodes
the final window composition and damage transfer, and submits the batch.
Commands for a native custom GPU callback or a 3D viewport can already be
recorded during synchronization. Their command encoder travels with the
batch. Producer flushes required before a readback remain ordering barriers.
For a threaded window the worker can build up to 32 new 3D mesh bundles from immutable commands after scheduling presentation. Until a bundle is ready the UI emits direct draws. Component callbacks and the live scene stay on the UI thread.
The window owns at most one in-flight CPU handoff and drains it before
acquiring another drawable, reconfiguring the surface or closing.
The scene index keeps node identities and logical paths across frames. Shared
branches skip comparison. A change in child order, a viewport row change or
a different mount triggers a keyed reconciliation. It updates retained entries
in place, pools rows still in the model and retires missing keys. A new source
generation discards the old identities. Coalescing GPU upload ranges does not
invalidate unaffected paint slots between sparse edits.

### First-view pipeline preparation on Windows

Windows prepares opaque pipelines in parallel on discrete Vulkan adapters.
Set `XRACK_VULKAN_PREWARM=0` to compare on-demand creation. Direct3D 12
preparation remains opt-in with `XRACK_DX12_PREWARM=1` on hardware adapters.
Neither option selects an adapter. Both require the program cache and
asynchronous compilation.

For each screen lighting layout, the first eligible offscreen and primary
views share a limit of four asset workers. Each view scans up to 96 visible
draws. The recording thread handles the first variant and the workers divide
up to 16 more variants in first-use order. Matching requests join through
the device cache. Custom materials keep their shader source, texture kinds,
slot count and layout. Shader overrides, linked transparency and lightmapped
draws stay on demand.

Compare fresh processes on the same route with identical quality settings.
Collect the time between the scene request and the first visible response
separately from subsequent camera movement. Ordinary windows start their
pipeline counters before recording even without a game pacer.
The render log includes the window worker after handoff. Its creation time
does not include parallel asset workers. `XRACK_PIPELINE_TRACE=1` lists
expensive requests, including time waiting for another thread's job. The
intervals can overlap, so use wall time for the loading delay.

### Comparing native mesh replay

Build `//crates/xrack-renderer-wgpu:texture_budget_test` in optimized mode and
run its executable with `--ignored benchmark_native_batches --nocapture --test-threads=1`.
For a raster comparison set `XRACK_RAY_TRACING=off` and pin `WGPU_BACKEND` to
`vulkan` or `dx12`. Alternate processes with `XRACK_STAGED_BUNDLES=0` and the
default. Keep viewport command inspection disabled during both runs. The
`batch` rows contain the case, frame number, host time through submission and
elapsed time through the GPU completion wait in nanoseconds, followed by work
counters. Each case draws 80 frames at 640 × 360 and excludes the first 16.
The `lights` case changes ambient intensity with 8,192 instances. The numeric
cases move the camera. These offscreen intervals exclude presentation.

### Sparse 3D updates

Subtract consecutive `Renderer::scene_draw_stats()` snapshots. The counters
are cumulative. For an eligible fixed single-batch scene after warm-up,
compare the following with the number of changed instances.

| Counter | What it measures |
| --- | --- |
| `sparse_instance_frames`, `sparse_instance_rows` | Successful differential updates and rows validated against the resident stream |
| `sparse_bvh_nodes` | Leaf and internal bounds refitted for those updates |
| `sparse_frustum_queries`, `sparse_frustum_rows` | Reused camera queries and candidate rows retested |
| `sparse_indirect_reuses`, `sparse_indirect_writes` | Indirect draw records retained or written |
| `instance_upload_bytes` | Instance stream bytes, excluding indirect arguments |
| `gpu_frustum_candidates` | Candidates processed by the ordinary GPU-wide frustum path |

Check actual work alongside pixels. A zero candidate count by itself can
mean no culling occurred. Run `bazel test //tests:spatial_repeat_test` for
hierarchy edits, BVH picking and camera invalidation. The GPU regression
`sparse_mesh_updates_match_cold_pixels_on_both_backends` in
`//tests:window_damage_test` compares a 10,000-object scene with a fresh
renderer and intentionally skips one published frame.

### Property-driven render ranges

For a fixed declaration tree, the compiler's `xr.render_plan` provides the
slot numbers and local effects. Both Rust AOT and the interpreter capture the
direct properties read while evaluating each dynamic element. Existing
property links propagate changes through computed values. Changing a
conditional binding replaces its previous read set at the next sync.

The compiler can assign `xr.render_slot` to a pure leaf with independent
root inputs as well as to a subtree. On a hit, the generated code and
interpreter return the shared node without evaluating its bindings. A leaf
inside an already cached branch gets no extra slot. Dynamic templates,
opaque calls and untracked owners keep the ordinary evaluation path. The
budget is 256 slots per component and 16 distinct tracked names per branch.
Inspect `xr.render_inputs` for possible dependencies and compare node storage
or binding reads to verify reuse. Dirty ranges alone cannot establish that
evaluation was skipped.

After drawing the first frame, `Renderer::pending_render_ranges()` returns
candidate half-open ranges before the next render. For example, two adjacent
elements at slots 1 and 2 produce `1..3`. Repeated writes are coalesced.
`Renderer::render_dirty_ranges()` describes the most recently synchronized
frame, including structural and externally supplied changes. These are
declaration IDs relative to the root, not pixel rectangles or a guarantee
that an entire frame can be skipped. Read `dependency_invalidations` on
`render_graph_stats()` for the number of signalled slots.

Each renderer owns its subscriptions. Replacing the scene generation or
disabling subtree geometry releases them. Repeated rows, loaders and other
dynamic mounts still use their runtime identities. A missing or incompatible
plan falls back to scene comparison. The renderer checks actual reads, so
an unused arm of a conditional does not subscribe the element to that input.

### Desktop scheduling

A busy desktop window defers redraw requests before ticking animations or
touching renderer resources. The worker wakes that window once when it has
released the handoff. Requests during that interval share one wake. A late
notification cannot release another frame. Resize, suspend and teardown
keep the resource fence. Game pacing and mobile display links retain their
own scheduling policies.

Ordinary macOS Metal windows request one frame of latency (two drawables).
Game windows keep their own frame budget. Set `XRACK_METAL_FRAME_LATENCY=2`
to compare triple buffering. Dedicated presentation and drawable workers
request interactive scheduling on macOS. This does not change the priority
of user tasks. Compare the presentation timestamps in `.timeline.csv` with
`at_us` for the same frame. A shorter queue can reduce presentation lag while
increasing the wait for an available drawable. Check the interval between
presentations as well as UI and worker P95.

With `XRACK_FRAME_PROFILE_DIR`, inspect `.pipeline.csv` for completed handoffs.
`overlap_us` intersects the worker's encode-to-submit interval with the next
frame's callback and preparation interval. `worker_canvases`, `worker_passes`,
`worker_quads` and `worker_uploads` count painter snapshots, actual painter
passes, atlas quads expanded and image copies staged on the worker. Additional
composition and custom passes have their own GPU intervals. `present_submit_us`
marks scheduling. Use `.timeline.csv` for Metal display feedback. The
[native probe](../../benchmarks/paint_nodes/README.md) also exercises resizing and the
standard wgpu surface.

The **Frame comparison** section of the HTML report joins the companion
files by frame number. The final column compares the selected frame with
its immediate predecessor. Missing stages and gaps stay unmeasured. UI
preparation, worker encoding and backpressure can overlap.

* `deferred_redraws` counts redraw requests that arrived while the worker
  still owned a handoff. `pressure_us` is the interval from the first such
  request until the worker completed the present call. This is time the UI
  could spend servicing events, not a measurement of CPU time saved.
* `.causes.csv` records observed input, update and renderer work. Each phase
  retains up to 96 events for each of the most recent 240 frames. The
  summary marks truncation. Node counts refer to the scene index. A shared
  subtree can skip thousands of entries without an equal reduction in draw calls.
* Perfetto receives worker queue, encode and present intervals. Binding
  measurements have durations but no independent clock origin. Inspect them
  on the submitted frame marker. Use presentation feedback to measure display.

For sampled UI frames, `.ui-gpu.csv` contains the application frame ID,
renderer frame ID, measured pass count, `ui_busy_ns` and `ui_span_ns`.
Busy time merges intersecting UI pass intervals. Span includes gaps from the
first start to the final end. Both exclude uninstrumented commands, 3D work
outside those intervals and waiting for display. Unsupported timestamps,
missing or invalid intervals and truncated samples leave gaps. Use
`.timeline.csv` to measure the compositor separately.

The native window stream and render CSV include per-submission
`ray_frames`, `ray_query_frames`, `path_frames`, `dlss_frames`,
`dlss_rr_frames` and `ray_budget_skips`. Count actual RR evaluations with
`dlss_rr_frames`. A successful RR evaluation is also counted in
`dlss_frames`. `path_bounces` records the configured limit when a path
pass ran and zero otherwise. Compare these fields on every moving submission
to catch an unexpected fallback midway through a replay. They are renderer
counters. Presentation requires separate receipts.

Set `XRACK_GPU_PASS_INTERVAL=1` to collect every eligible viewport frame, or use a larger positive stride to sample. Read `.passes.csv` alongside `.render.csv`. The `frame` column is the submitted frame ID. `renderer_frame` counts internal render frames. Repeated `span_ns` within one frame is a single elapsed time, from the earliest start to the last end across 3D viewport passes. Do not sum pass durations to estimate the frame. GPU work can overlap and the span excludes UI composition and display. Query exhaustion, missing timestamps and samples still pending at shutdown can leave gaps. The presentation tool exports sample counts and discards truncated spans. Profiling does not require enabling draw command inspection.

For screen-space lighting, group frames by the presence of
`XRack screen reflection trace` within the same viewport. A visible
reflection receiver can change both the opaque attachments and the
composition cost. The `XRack screen reflection resolve` pass also composites
indirect lighting when reflections are absent. Compare it separately from
`XRack screen indirect trace`, `XRack screen indirect denoise` and the optional
`XRack screen indirect bounce`. The 4× MSAA path specializes the composite
when that extra bounce is disabled. If sorted blending resumes, the final
color resolve moves to the blending pass. Check its duration and the frame
span before attributing a gain to the lighting shader.

To observe overlap between successive frames at lower sampling duty, set `XRACK_GPU_PASS_INTERVAL=64 XRACK_GPU_PASS_BURST=3` alongside `XRACK_FRAME_PROFILE_DIR`. The burst defaults to one and is clamped to the interval. This captures frames 1–3, 65–67 and so on when the adapter and available query slots allow it. Compare throughput separately with sampling disabled. The query history retains the latest 4,096 completed samples per capture.

```sh
python3 -B tools/profiling/gpu_pipeline.py "$out"/window-*.gpu.csv --render "$out"/window-*.render.csv --stream "$out"/window-*.stream.csv \
  --phases "$out"/window-*.phases.csv
```

When `XRACK_FRAME_STREAM=1` is enabled, `--stream` includes the slowest consecutive submission intervals beyond the 4,096-frame history. Missing submission IDs are never bridged. The signed `remainder_us` is the interval minus the later frame's measured prepare, acquire, draw and gate times. It can contain asynchronous waits, event-loop scheduling, application work and measurement overlap. Avoid attributing this remainder to a particular stage without additional evidence.

Streaming produces a matching `.phases.csv` for each window alongside the existing event file. One row covers the interval ending at the indicated submission. The first row starts at profiler creation. The writer enqueues both records together so a dropped submission leaves the same ID gap in both files. Use `--phases` for a per-stage distribution and the ten longest host intervals. The analyzer skips missing neighbours and checks that exclusive stages sum to each interval within 1 µs of rounding. Older captures do not have phase data and cannot be decomposed retrospectively.

| Stage | What it measures |
| --- | --- |
| `events`, `tick` | Time outside redraw and the window's periodic work |
| `redraw`, `gate` | Redraw setup and waiting for an in-flight slot |
| `callback`, `refresh` | Frame callback execution and the subsequent scene update, counted separately |
| `drawable`, `acquire` | Returning to the event loop for an outstanding Metal drawable, then acquiring the result or doing a synchronous acquisition |
| `encode_setup`, `encode` | Target selection and draw recording |
| `present`, `tail` | Native presentation submission and processing after submission |

Stage columns use nanoseconds. A nested interval belongs only to the innermost active stage. The `*_cpu_ns` columns are the window thread's CPU deltas on macOS and blank when unavailable. Their difference from elapsed time includes scheduling, blocking and asynchronous waits. The `present` stage ends at host submission. Actual display times still come from Metal receipts. Avoid adding these exclusive timings to the overlapping original stream counters.

The optional `--render` file supplies the retained host timings, counts and number of matched GPU samples. Pass files from the same window and run. Use `--first` and `--last` to restrict the report to inclusive submission IDs. Pass intervals stay relative to the frame's first recorded GPU tick. The two additional CSV columns preserve the integer `origin_ticks` and its conversion factor `tick_ns`. The analyzer subtracts origins before conversion, unions overlapping pass intervals, and uses only consecutive valid samples within one file for cross-frame statistics. Older relative-only files support per-frame statistics. Capture one device per file. A measured gap can include uninstrumented blits or presentation work. GPU time is independent of the host and display clocks.

On macOS the `.render.csv` columns `prepare_ahead` and `deferred` mark frames that started CPU work with both slots occupied and the subset that still had to return to the event loop. `gate_us` measures the remaining wait, including wake-up delay. The `drawable_us` field measures the Metal layer call. The `acquire_us` field measures the host acquisition call, while `drawable_wait_us` measures time returned to event processing before a late prefetch completes and redraw resumes. The interval includes scheduling delay. Do not add the worker's duration to overlapping host work. The optional `drawable_wakeups` summary includes only positive asynchronous waits. Use `XRACK_GAME_PIPELINE=off` to compare against synchronous acquisition without adaptive scheduling. Set `XRACK_GAME_PREPARE_AHEAD=0` separately to disable early preparation. Keep the queue depth, workload, display, quality and profiler settings equal.

For automatic resolution, `.render.csv` also records the latest accepted GPU span in `scale_feedback_ns`. This is asynchronous feedback from an earlier frame. `scale_samples`, `scale_presentations` and `scale_switches` count GPU results, distinct display intervals consumed by the controller and changes of input scale. `motion_reconstruction_frames` counts frames that had previous motion depth available. A particular pixel can still reject that history.

For sampled frames, the `.gpu.csv` sidecar also contains unaggregated intervals for timed scene, painter and composition passes. Offline `--pass-csv path` produces `path.gpu.csv` alongside the existing summary. Timestamps are relative to the earliest valid GPU timestamp in the same frame. Correlate by frame number. Never subtract a GPU timestamp from the Metal presentation clock. Encoder creation order need not match execution order.

In `window_presentations.py`, `timed_passes.span` is the earliest start to latest end. `covered` counts the union of intervals. `scene` and `ui` are per-domain unions. `overlap` counts time covered in both domains. Missing domains, truncated frames and absent readbacks remain missing. Uninstrumented transfers, system composition, presentation and CPU scheduling need separate observations. The per-pass analysis and the budget controller retain their 3D-only timing boundary.

In a game window, `pipeline_requests` counts device-level graphics and compute pipeline lookups on the render thread. `pipeline_creations` counts synchronous driver creation attempts. `creation_ns` is included in `pipeline_ns`, which is itself part of recording. Concurrent Tokio workers have separate counters.

When tracing a draw, the renderer records seven exclusive intervals on the calling thread. They cover work outside a named interval, GPU query polling, scene recording, early scene submission, UI preparation, command encoding and final submission. The `*_ns` columns report elapsed wall time. On macOS the matching `*_cpu_ns` columns use the thread CPU clock. A blank value means unavailable. Time spent off CPU may include scheduler delays, locks and driver waits. A gap alone does not identify a GPU stall. The scene interval covers offscreen 3D views. An inline viewport remains within its caller's interval. UI binding counts refer to unique groups reused from an earlier flush and newly built groups, excluding repeated draws within the flush.

Native window profiles include these columns and `forward_lights`, the active count in the last forward view. Associate it with an actual draw in a single-view replay. In the queued benchmark, `encoding_fields` describes the optional `encoding` records and `forward_lights` records carry the producer frame number. The [hotspot analyzer](../../tools/profiling/frame_hotspots.py) accepts older files without stage records. It validates a supplied stage stream, identifies the longest recording on the producer timeline, and relates each missed interval to its possible producer.

An Ironwood replay with `--retire-trace` produces one `producer` line per timed image and a `retire` interval for each image after the first. The producer fields are frame, simulation step, interpolation subframe, update ns, fence wait ns, recording ns, pipeline requests, creations, request ns and creation ns. A retirement for image i in a queue of depth d can include recording i+d−1 and advancing i+d. The final drain has fewer or no subsequent producers. The [hotspot analyzer](../../tools/profiling/frame_hotspots.py) keeps these associations separate, rejects incomplete traces and leaves missing GPU timestamps unavailable. Its observations are clues for a controlled comparison. They do not assign exclusive responsibility to a pass.

In a Metal window profile, `submit` and `present` in `.stream.csv` use
microseconds since the same profile origin as the action timeline. Match
by frame ID. A threaded submit marks the UI handoff. For latency from
actual queue submission, subtract `queue_submit_us` in `.pipeline.csv`
from the matching presentation timestamp. A missing callback leaves that
frame unmatched. Native Metal diagnostic log timestamps use the system
media clock and cannot be subtracted directly from profile times.

For an extended native run, set `XRACK_FRAME_STREAM=1` alongside the profile directory. The ordinary ring buffers remain bounded. A per-window writer drains a bounded queue into `window-*.stream.csv` and flushes periodically. Submit records contain the frame ID, relative timestamp, surface and raster extents, sample count, draw calls, host timings, lighting and scaling counters. Metal presentation callbacks send the same ID and an absolute drawable timestamp. Join by ID and compare consecutive timestamps from the same clock. Callback delivery may be out of order. A final `lost` line reports queue overflow. A missing footer means the capture was interrupted. Use [ironwood_session.py](../../tools/profiling/ironwood_session.py) for a session report. Keep the game visible throughout the run and check unmatched submissions before interpreting the rate.

Set `XRACK_FRAME_PROFILE_DIR` to an absolute path, reproduce the slow interaction and close the window normally. Each window writes a CSV. Both execution paths use the same sampling points. The profile keeps the latest 240 frames and a window around the worst over-budget frame, with up to 30 preceding and 15 following frames. Configure the default 16,667 µs budget with `FrameProfileOptions::frame_budget`.

```sh
XRACK_FRAME_PROFILE_DIR="$PWD/.tools/frame-profile" bazel run //examples/async_demo:async_demo
python3 tools/profiling/ui_frame_report.py .tools/frame-profile/window-*.csv -o .tools/frame-profile/report.html
```

Compare the slowest frame with an adjacent ordinary frame. UI preparation includes scene updates and layout. Surface acquisition, command encoding and submission have separate timings. Window samples stop at submission. Offscreen measurements can include the GPU wait. Only report presentation latency when presentation feedback is available.

The report automatically reads the matching `.actions.csv` file. Select a frame to inspect the initiating action, instance or virtual row, source element and callback. Follow the source link to the declaration.

Tasks started through `spawn_local` retain the action context. After writing a background result back to the UI, call `xrack::action_trace::mark_update()` to associate it with the next submission. Multiple actions can contribute to the same frame.

With a `tracing` subscriber, filter for `xrack::diagnostics` and correlate `window_update` and `profile_frame_submitted` with the CSV using `window_id` and `frame`.

The `test.outputs` directory of Bazel contains `table-aot.csv` and `table-interpreter.csv` additionally after running the base of the rows of all tables below. You can pass two CSVs together to the report script and view two backends on the same page. Enter `--perfetto trace.json` to save a time stamped array.

### Timeline of an asynchronous search

Runs AOT with real-time interpreter in the MacOS with the same collection settings. When the window is activated, click a "search" and close the window normally when the search results and additional details are available.

```sh
XRACK_FRAME_PROFILE_DIR="$PWD/.tools/search-aot" \
  bazel run //examples/async_demo:async_demo -- --profile-present

XRACK_FRAME_PROFILE_DIR="$PWD/.tools/search-interpreter" \
  XRACK_LIVE_PROJECT="$PWD" bazel run //examples/async_demo:async_demo_live -- --profile-present

python3 tools/profiling/ui_frame_report.py .tools/search-aot/window-*.csv \
  .tools/search-interpreter/window-*.csv -o .tools/search.html \
  --perfetto .tools/search-trace.json
```

Apply to the Rust configuration via `xrack::run_with_frame_profile` or `xrack::run_desktop_with_frame_profile`. Android's primary entrance can be accessed through the same configuration `xrack::platform::run_android_with_frame_profile`. When not set `output`, you can specify the output directory `XRACK_FRAME_PROFILE_DIR`. The default frame budget is 16,667 microseconds, and the default is only sampled to submission. [Example of moving-end sampling](../../examples/mobile-frame-pacing/README.md#read-the-frame-reports)

```rust
let options = xrack::FrameProfileOptions {
    frame_budget: std::time::Duration::from_micros(8_333),
    presentation: xrack::PresentationProfile::Presented,
    ..Default::default()
};
xrack::run_with_frame_profile(ui, options)?;
```

Select `PresentationProfile::PresentedAndGpu` to collect Metal GPU additionally by completing the probe. The step search example acceptance `--profile-present --profile-gpu` is used for this comparison. Example `--trace` opens the structured terminal log, Attach sampling is controlled by `XRACK_PROFILE_UI`.

The report 's operator selector uses the same ID to display the result of the click service, the callback, the Tokio waiting and computing, the UI writing back and the submission and presentation of the frame. Apply `action_trace::timing()` to bring the operator to the background task, and `TimingKind` to record the background and UI writing back. Platform to write Metal Drawable `presentedTime` to `.timeline.csv` and return the result with frame numbers. It is only when there is support for original feedback that the report shows that it is time-consuming to click to show results. The two collections are aligned in Perfetto by clicking on their first article and are located in two process groups.

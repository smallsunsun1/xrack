# Retained item comparison on macOS

## Local commands and sparse mesh edits

```sh
CARGO_BAZEL_ISOLATED=false bazel test -c opt //tests:window_damage_test //examples/rust-native:trace_test //examples/rust-native:candles_test
CARGO_BAZEL_ISOLATED=false bazel build -c opt //benchmarks:paint_nodes_benchmark
WGPU_BACKEND=metal bazel-bin/benchmarks/paint_nodes_benchmark --test-threads=1 --ignored --nocapture retained_drawing_work
```

The [long fill regression](../../tests/rendering/damage/parts.rs) compares local runs below and above the packing threshold. It checks the number of parent batches and compares overlapping rectangles, fractional edges, rounded corners, text and strokes against direct painting. The [Candles test](../../examples/rust-native/examples/candles.rs) moves focus from the button to the chart and checks that moving the cursor reuses the prepared price rectangles. A recording hit alone would miss a failure to reuse that batch.

The [local drawing benchmark](retained.rs) discards 16 warm-up frames and records 96 updates per case. Each JSON line includes first-frame time, CPU time through submission and time through synchronous queue completion. Each pair is p50 and p95 in nanoseconds. Readback for the pixel hash happens after the measurement. Neither timing measures display presentation or isolated GPU execution. Use several alternating builds and compare pixel hashes before comparing timings.

For an independent GPU pass measurement, run the same binary again with `XRACK_PAINT_GPU_CSV` set to a writable output directory. The adapter must support timestamp queries. Each case writes its own CSV of completed UI samples. `ui_busy_ns` merges overlapping pass intervals. `ui_span_ns` includes the gaps between passes. Count returned samples before computing percentiles. The query pass and readback affect frame time, so keep the ordinary run for CPU and queue completion comparisons.

| Cases | What to check |
| --- | --- |
| `rectangles`, `mixed` | Batch counts and CPU cost of 1,000 built-in rectangles and runs of local fills interrupted by strokes. |
| `page-small`, `page-wide`, `page-tint` | Paths rebuilt for pointer motion and for a color change. |
| `tint`, `point`, `sparse`, `dense` | Count converted vertices separately from full mesh uploads and range writes. Check the ends of a long ribbon as well as a full replacement. |
| `candles`, `active` | A stable plot under a moving cursor and a plot with every candle changing. Only the stable series should acquire a resident mesh. |
| `cursor-auto`, `cursor-window` | Compare the default window policy with forced damage tracking. Narrow damage may require several scissor submissions. |
| `dashboard`, `terminal`, `terminal-forced` | Put the same plot under 120 or 540 labels. Check how much work a clipped redraw can skip. |

`records` counts series callbacks. `paths` counts new CPU paths. `mesh_bytes` and `mesh_patch` count full geometry uploads and patch bytes. `stream_bytes` counts streamed vertex bytes. `damage` sums physical pixels. The renderer also exposes `PaintNodeStats::barrier_reasons` for the first command that interrupted each parent batch. See [native drawing](../../docs/custom-items.md#reuse-parts-of-a-control) for the author-facing API.

## Qt Quick comparison

Build the XRack harness and the Qt Quick reference in release mode. The Qt build
requires Qt Quick and the Qt Gui private QRhi headers. Set CMAKE_PREFIX_PATH to
the Qt prefix when CMake cannot locate the kit.

```sh
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //benchmarks:paint_nodes_benchmark
out=$(mktemp -d)
cmake -S benchmarks/paint_nodes -B "$out/qt" -DCMAKE_BUILD_TYPE=Release
cmake --build "$out/qt"
TEST_UNDECLARED_OUTPUTS_DIR="$out" bazel-bin/benchmarks/paint_nodes_benchmark --ignored --nocapture benchmark_nodes
for scene in sparse clip list text; do
    "$out/qt/native_items" "$scene" "$out/qt/$scene.rgba"
done
cmp "$out/auto.rgba" "$out/sparse.rgba"
cmp "$out/full.rgba" "$out/sparse.rgba"
cmp "$out/clip-auto.rgba" "$out/clip.rgba"
cmp "$out/clip-full.rgba" "$out/clip.rgba"
for scene in sparse clip list; do
    cmp "$out/$scene.rgba" "$out/qt/$scene.rgba"
done
```

The grid toggles one of 144 mounted items each frame. The clip variant adds
three nested, axis-aligned clips per item. The two 1,000-row ListViews move
24 logical pixels per frame, with 12 rows visible. The text variant adds a
14 px label. Check the text separately because font selection and rasterization
can differ. The XRack grid reuses prepared layout. List scrolling includes
UiDriver wheel dispatch and layout, while Qt writes contentY directly.

Both paths render into 512 × 288 RGBA8 offscreen textures on Metal. After an
initial frame, each run discards 24 updates and reports p50 and p95 in
milliseconds over 121 more. Alternate the order of runs on an idle machine.
Compare `total` for elapsed update through synchronous offscreen completion.
XRack `submit` includes queue submission and stops before the device wait.
Qt `record` stops before endFrame. These CPU boundaries differ. Neither
measurement isolates GPU execution or includes window presentation. Readback
is outside the timed interval.

Use `auto` and `clip-auto` for XRack's default damage policy. `sparse` and
`clip` force damage tracking. `full` and `clip-full` redraw all items while
still reusing paint nodes. `unbatched` disables rectangle optimization on the
full grid for a general-painter comparison. The counts include warmup.

## Self-comparison

Save the previous optimized test binary before rebuilding. Run the two on the
same adapter with the same font configuration. The runner alternates order,
checks every final RGBA byte in all nine cases, and reports the median of
each run's CPU submission and offscreen completion percentiles. A value above
the configured tolerance fails the command after it writes the report. The
default 5% is a diagnostic threshold. Inspect the raw samples for noise or
persistent smaller changes and use `--tolerance 0` for a strict comparison.

```sh
cp bazel-bin/benchmarks/paint_nodes_benchmark "$out/baseline"
# Rebuild after changing the renderer.
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //benchmarks:paint_nodes_benchmark
python3 benchmarks/paint_nodes/compare.py --baseline "$out/baseline" \
    --candidate bazel-bin/benchmarks/paint_nodes_benchmark --rounds 12 --output "$out/compare.json"
```

To measure thread overhead with identical application code, pass the same
new binary twice and add `--threaded`. Only the candidate enables the worker.
Direct offscreen draws default to inline encoding. The GPU test also compares the worker
against the general painter on whole and fractional scroll steps, checks the
window row cache, and verifies that stable text reuses immutable GPU storage.
The vertex counter includes atlas masks and textured quads that share the
painter's glyph pipeline. It covers identical streams and contiguous atlas
runs verified vertex by vertex after a device-pixel translation. A changed
glyph, UV or subpixel placement misses that run. The headless driver and
window share the row layout cache. The headless driver keeps deterministic
font metrics. Read `update` for scroll dispatch through refreshed layout,
`rows` for new and reused placements, and `translated_rows` for retained
paint records. The moving-row test compares generated and interpreted pixels
to fresh, unbatched frames including fractional and backwards steps.

### Scrolling text diagnostics

The runtime, prepared row wrappers and retained list paints use the same
`RowWindow` range convention. Each layer owns its slots. On a contiguous
scroll the deque drops departing positions and opens slots at the incoming
edge. Sparse and reordered repeat projections still use their keyed map.
Visible rows continue to participate in dependency tracking. Position alone
does not prove identity. Paint reuse also checks the row key, shared snapshot,
local placement, scale and palette.

A common label prefix can generate many candidate overlaps. The painter checks
the last corner before spending a full comparison, then verifies the entire
candidate. A cold mask pass may also prepare the horizontal phase of a third
repeated glyph using an observed kerned pair. This uses the same bounded budget
as other column hints and never starts a pass on its own.

```sh
bazel test --config=fast-ui //crates/xrack-runtime:property_test \
    //crates/xrack-layout:layout_test //tests:window_damage_test
```

`translated_rows_reuse_moving_geometry_and_match_fresh_layout` compares
generated and interpreted scrolls with a fresh layout across forward and
backward jumps. `scrolling_repeated_prefixes_reuses_pages_across_label_width_changes`
checks that a warmed Metal viewport continues using or replacing its page as
numbers gain a digit. It compares representative frames with unbatched pixels.

On an aligned viewport, shared labels can reuse clipped mask quads when the
prepared label, atlas revision, horizontal position, scale and translated clip
still agree. The renderer resolves missing masks together. On Metal with
direct streams, a moving compact glyph batch at the end of the vertex stream
can reuse an immutable viewport buffer. The painter verifies positions and UVs
before drawing a subrange with an integral Y offset. It streams the exposed
edge in paint order and replaces the page when less than half remains visible.

For the text workload, add `mapped_bytes + copied_bytes + page_bytes` to
include the cost of creating scroll pages. This counts vertex payloads only.
It excludes uniform, index and texture transfers. `page_glyphs` counts glyphs
drawn from an existing page. `cached_lines` measures CPU reuse independently.
The counters include warmup. Set `XRACK_DIRECT_STREAMS=0` to exercise the
staged path.

```sh
XRACK_SCROLL_TRACE="$out/scroll.csv" bazel-bin/benchmarks/paint_nodes_benchmark \
    --ignored --nocapture benchmark_nodes
```

The CSV records nanoseconds per frame and cumulative counters. Subtract
adjacent rows to identify page creation and atlas preparation. The benchmark
writes the trace after timing. Use steps 25 through 145 for steady state.

To split render preparation, command encoding and queue submission for both
list probes, set `XRACK_SCROLL_PHASES` to an existing directory. The probe
writes `list.csv` and `text.csv`. Each row contains the step number and
exclusive wall and thread CPU times in nanoseconds. The scope starts after
the wheel and layout update and ends before the GPU wait. A worker can
contribute to elapsed time without consuming time on the calling thread.
Keep this instrumentation off during A/B comparisons.

```sh
mkdir -p "$out/phases"
XRACK_SCROLL_PHASES="$out/phases" XRACK_RENDER_THREAD=0 \
    bazel-bin/benchmarks/paint_nodes_benchmark --ignored --nocapture benchmark_nodes
```

The painter retains the default parsed font face while custom variation
coordinates are applied to a separate copy. A full opaque row view can
provide the frame clear color. With retained geometry and a single stable
triangle paint on Metal, the encoder can reuse the immutable uniform buffer
as well. Partial clears and multi-paint passes still stream uniforms.
For correctness, compare against an unbatched renderer with empty viewport
space, translucent and rounded surfaces, intervening siblings, changing
palette colors and fractional scroll offsets.

## Native window timing

The native benchmark runs a 1,000-row list for 160 animation ticks and closes
itself. On macOS it requests Metal drawable presentation feedback. Use a
fresh directory for each profile and keep the window visible.

```sh
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //benchmarks:paint_window
for mode in 0 1; do
    profile=$(mktemp -d)
    XRACK_FRAME_PROFILE_DIR="$profile" XRACK_RENDER_THREAD="$mode" \
        XRACK_GPU_PASS_INTERVAL=1 bazel-bin/benchmarks/paint_window
    echo "$profile"
    python3 tools/profiling/window_presentations.py --warmup 0.25 --seconds 0.8 "$profile"
done
```

Read `.ui-gpu.csv` for the union and span of measured UI GPU passes. Match
`.render.csv` and `.timeline.csv` by frame ID for submission-to-display
latency. Preserve the sample counts when the GPU or compositor has pending
callbacks at window shutdown. Device timestamps and host times have different
origins. Never subtract a GPU tick from a host clock directly.

### Native endurance run

Use a fresh output directory on macOS. The driver scrolls the full 1,000-row
model back and forth and resizes the same window every 600 ticks. It closes
normally after the requested number of active animation seconds. The harness
samples process RSS and checks the continuous submission and phase streams,
including dropped log messages. It also reports how many GPU samples and
actual Metal presentation receipts were available.

```sh
python3 benchmarks/paint_nodes/window_soak.py --seconds 600 --output "$out/native-soak"
python3 benchmarks/paint_nodes/window_soak.py --seconds 75 --surface --output "$out/surface-soak"
```

Use `--require-presentation` for a visible, unlocked display with Metal
feedback. Under 90% receipt coverage the report omits display latency and
the strict run fails. The regular `--surface` path has no receipts. Do not
interpret the submission rate as displayed FPS. The render and GPU history
files can cover only the tail of a long run.

When repeated drawable stalls activate the macOS acquisition worker, the
window parks and handles input while waiting. `acquire_us` covers the
synchronous acquisition stage on the UI thread. `drawable_ns` in the phase
stream covers deferred time outside that stage, including scheduling.
`drawable_us` in the render history measures the acquisition itself. These
intervals can overlap. Never count a shorter synchronous interval as a
faster GPU. `XRACK_METAL_PREFETCH=0` disables asynchronous acquisition.

## Desktop frame handoff

Regular desktop windows use the render worker by default on Metal, Vulkan
and Direct3D 12. Use `XRACK_RENDER_THREAD=0` to compare inline encoding.
Window drawing overlaps GUI preparation of frame N+1 with encoding and
submission of frame N. The offscreen
worker comparison above measures synchronous pass encoding only.

```sh
profile=$(mktemp -d)
XRACK_FRAME_PROFILE_DIR="$profile" XRACK_GPU_PASS_INTERVAL=1 \
    XRACK_RENDER_THREAD=1 bazel-bin/benchmarks/paint_window --resize
head "$profile"/window-*.pipeline.csv
```

Use `--resize` to switch between 512 and 640 logical pixels at animation
ticks 40 and 100. Use `--surface` to test regular wgpu presentation without
requesting Metal display receipts. Check the ordered frame IDs and surface
widths in `.render.csv`. The scheduled presentation must complete before
the next drawable handoff. For each row in `.pipeline.csv`, compare the
worker and next preparation intervals using their common host clock.
The overlap excludes presentation and GPU execution. A static scene need
not generate another preparation or redraw.

For a complete comparison on macOS, build the window probe first and run
the following command with a new output directory. It opens and closes
the test window repeatedly, alternating the inline and threaded runs.
It also checks the resize and standard-surface cases.

```sh
python3 benchmarks/paint_nodes/pipeline.py --output "$(mktemp -d)"
```

The report keeps frames 25 through 145 of each 160-frame run. A missing
GPU sample or Metal receipt is excluded and counted separately. Inspect
`pipeline.json` for medians of the per-run percentiles. The script also
checks one outstanding drawable at most, contiguous frame IDs, valid timing
intervals, and a positive intersection between the two CPU stages.


## Compare releases

Save both binaries before rebuilding. The native runner can compare the old
default, old worker, new inline path and new automatic selection. A run with
automatic selection must record worker passes, expanded quads and CPU overlap.
The worker-only offscreen comparison uses two explicit flags because both
binaries otherwise default to inline offscreen rendering.

```sh
out=$(mktemp -d)
cp bazel-bin/benchmarks/paint_window "$out/old-window"
cp bazel-bin/benchmarks/paint_nodes_benchmark "$out/old-offscreen"
# Rebuild both targets after changing the renderer.
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //benchmarks:paint_window //benchmarks:paint_nodes_benchmark
python3 benchmarks/paint_nodes/pipeline.py --baseline "$out/old-window" --check-default --output "$out/native"
python3 benchmarks/paint_nodes/compare.py --baseline "$out/old-offscreen" --candidate bazel-bin/benchmarks/paint_nodes_benchmark --rounds 40 --output "$out/inline.json"
python3 benchmarks/paint_nodes/compare.py --baseline "$out/old-offscreen" --candidate bazel-bin/benchmarks/paint_nodes_benchmark --baseline-threaded --threaded --rounds 40 --output "$out/threaded.json"
```

## Native Qt Quick comparison on macOS

Build the Qt tools as above and both XRack targets in the same configuration.
Run on an idle Mac with the windows visible on a single display. The optional
baseline must be the previous optimized paint_nodes_benchmark executable.

```sh
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //benchmarks:paint_window //benchmarks:paint_nodes_benchmark
python3 benchmarks/paint_nodes/qt_compare.py --qt-dir "$out/qt" \
    --baseline "$out/baseline" --output "$out/comparison" --pairs 4 --rounds 12
```

Pass `--baseline-window /path/to/earlier/paint_window` to compare both
native executables against Qt. Use a multiple of six pairs to rotate order.
Keep the Mac unlocked and both windows visible during their respective
runs. A scheduled frame without a Metal presentation receipt has no measured
display latency. With window handoff, XRack submits the presentation command
after the rendering, transfer and readback commands in the same queue batch.

Set `--pairs 0` for offscreen only, `--rounds 0` for native only. Use
`--qt-lib` if the Qt installation needs an additional library search path.
`--worker` affects only synchronous offscreen encoding. The native probes
use the default XRack desktop renderer and Qt's threaded render loop.

* Both windows scroll 1,000 text rows in a 512 × 288 logical viewport. The
  runner rejects different drawable sizes. The animation report uses frames
  25–145. It matches XRack's presentation scheduling and Qt's frameSwapped to
  Metal presentedTime. It never substitutes a scheduled swap for a receipt.
* The Qt probe observes nextDrawable only inside the test process to attach
  presentation feedback. No Qt library or system files are changed.
* The click test uses identical local AppKit events every 60 ms. Each release
  scrolls one row. It records dispatch to actual display for clicks 9–64,
  excluding hardware input time. The host event boundaries differ slightly.
  Both reports include missing samples. Missing feedback over 10% fails.
* Offscreen runs alternate engine order, compare raw pixels with the prior
  XRack executable, and compare non-text pixels with Qt. Text rendering can
  differ between font engines. Each metric is the median of per-run percentiles.
  Inspect the raw JSON for outliers and receipt counts.

## Stream uploads and offscreen completion

On shared-memory Metal devices the encoder can bind the mapped staging
allocation directly for vertices, indices and dynamic uniforms. Oversized
batches and sliced submissions keep the regular copy path. Large axis-aligned
alpha glyph batches store two corners per glyph. Rotations, gradients, small
runs and color glyphs retain the ordinary geometry path. Set
`XRACK_DIRECT_STREAMS=0` to exercise the fallback. Compare the same scenes
and check RGBA bytes before interpreting timing differences.

The synchronized probe waits for the exact submission returned by
`Renderer::submit_with_layout` for scrolling, including the last frame.
`wait_p50` and `wait_p95` measure the wait for each frame directly. They
include host synchronization and callback work. The `mapped_bytes` and
`copied_bytes` fields count main-canvas vertex payloads. Immutable cached
blocks and texture uploads are separate. `compact_glyphs` counts glyph
instances and `palette_uploads` counts actual palette replacements. Counters
include warm-up frames.

To measure continuous production separately, use the same Qt build directory
and a fresh output directory.

```sh
python3 benchmarks/paint_nodes/qt_compare.py --qt-dir "$out/qt" \
    --output "$out/queue" --pairs 0 --rounds 0 --queue-rounds 12
```

The queue probe drives a 1,000-row list with and without text, discards 25
initial frames, then submits and retires all 121 measured frames. It checks
FIFO tags and identical final pixels for depths one through three. Each run
includes the final drain in elapsed time. The reciprocal of elapsed time per
frame measures throughput. Retirement latency includes time spent preparing
later frames. Compare Qt against the synchronized probe, keeping these queue
numbers separate.

`binding_hits` and `binding_builds` are counts over the measured frames.
Compare them across queue depths. The UI encoder keeps bind groups for the
last three flushes, keyed by their actual uniform buffer, with a shared limit
of 256 groups. A matching image ID still requires matching texture handles
and sampler flags. Set `XRACK_UI_BIND_CACHE=0` to exercise fresh bindings.

In a native host, use `OffscreenQueue::try_retire` when work can continue on
the CPU. A pending frame retains its tag and texture. When the queue is full,
use `retire` with a timeout before reusing that slot. Snapshots remain
synchronous and schedule the final pixel copy in the same submission as the
drawing commands whenever the frame has a final canvas.

## Subtree geometry on Metal

Build the two binaries from this checkout. Run on an idle machine.

```sh
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //benchmarks:paint_nodes_benchmark
out=$(mktemp -d)
cmake -S benchmarks/paint_nodes -B "$out/qt" -DCMAKE_BUILD_TYPE=Release
cmake --build "$out/qt" --target native_items
python3 benchmarks/paint_nodes/subtree_compare.py --qt-dir "$out/qt" --output "$out/subtree.json"
python3 benchmarks/paint_nodes/subtree_compare.py --qt-dir "$out/qt" --worker --output "$out/worker.json"
```

The test moves a parent with 40 opaque and translucent tiles, cycles through
90°, 180° and 270°, and alternates scales 0.5 and 1. All edges align with pixels.
The engines use the same RGBA8 target, viewport, paint order and motion. The
runner alternates engine order and the order of XRack's two modes, and checks
the final image against both the streamed path and Qt every round. Each mode
has an initial frame, 24 warm-up steps and 121 measured updates. Report medians
of per-run P50 and P95 in milliseconds. The total covers the update through
synchronous GPU completion. XRack includes layout and submission. Qt updates
the existing Quick items. Neither mode measures presentation or input latency.

Pass `--baseline /path/to/old-paint_nodes_benchmark` with a round count
divisible by six for the three-way comparison. The stage counters report
preparation (update and layout), recording plus submission, and waiting for
the exact submission. Each interval is sampled per frame before computing
percentiles. Qt's record timer ends before endFrame, so use the total for
cross-engine comparisons.

A certified pixel-aligned box replays its four corners as two triangles.
The encoder retains the original feathered mesh and its index ranges as
well, so an edit or fractional transform can use the general path without
allocating a new subtree. `compact_fills` counts those simplified draws.

The stream byte count includes dynamic vertex and placement data on the main
canvas, including the surrounding window. Matrix bytes are a subset of that
count. Mesh bytes track new immutable vertex and index allocations during the
sample. They exclude warm-up, textures, paint uniforms and driver overhead.
The additional worker run measures a synchronous offscreen handoff.

### Reuse and invalidation

* The native renderer identifies non-leaf groups with transforms, animated
  positions and larger positioned groups. Already flattened draw lists and
  offscreen layers can bypass this path. Nested transforms can form their
  own roots. A flattened opaque run can establish an origin at its first
  quad. Unscoped runs return to streaming when the origin stops moving,
  allowing the same canvas to retain idle glyphs. Each encoder owns its
  buffers and holds no live UI references.
* The first observation records a reference mesh. Only a matching draw promotes
  it to GPU storage. Compatible draws share a 32-byte transform. For convex
  fills the stroke fringe and fan can use a single indexed triangle list.
* A clean tree of unmasked solid boxes can skip child painting and
  tessellation. The UI thread compares scene identity or content, local bounds,
  visibility and containment. The first paint supplies the real ordered
  triangles and premultiplied colors. Subsequent frames draw the captured
  fill fans and antialiasing fringes in one indexed call. The order also
  applies to overlapping translucent fills. CPU layout and validation still run.
* Replay requires at least four compatible fills, integral device placement,
  a quarter-turn or axis-aligned basis, uniform power-of-two scale from
  0.5 through 8 and 1x or 2x device density. Screen clipping, independent
  nested transforms, unsupported materials or a density change prevent
  unsafe reuse. A changed child returns to individual commands while the
  content settles. The render thread receives an immutable mesh only.
* The benchmark requires one replay per measured frame and zero new mesh
  allocations after warm-up. `replayed_roots` counts merged submissions and
  `replayed_fills` counts the source fills in those submissions.
* Outside replay the encoder verifies the current geometry on the CPU. It
  checks topology, texture coordinates and projected positions exactly.
  If only positions differ, it streams XY and keeps UVs and indices. A changed
  topology, changed UVs or unsupported operation uses the regular painter.
  Clips, blend state, image resources and material uniforms remain frame-local.
  This preserves live input state, font rasterization and painter order.
* Each canvas encoder budgets 8 MiB of geometry and 128 roots, with up to
  32,768 vertices and 4,096 candidate commands per root. It evicts entries
  after 60 idle flushes. The UI uses a separate 8 MiB geometry budget for
  up to 128 tree records and at most 1,024 descendants per record. Immutable
  meshes are shared by reference and can outlive eviction during submission.
  `Renderer::trim_render_caches` releases both caches.
* Use `Renderer::set_subtree_geometry_enabled(false)` for the streamed reference
  and `Renderer::subtree_geometry_stats()` to inspect reuse. The rectangle-only
  mesh pass and its intermediate target have been removed. The independent
  `set_opaque_layer_caching_enabled` policy and explicit texture hints cache
  composited pixels when that is useful.
* Run `//tests:window_damage_test` for arbitrary rotations, nested roots,
  partial changes, clipping, mixed text and controls, and pixel comparisons
  between the AOT and interpreter paths. No DSL changes are needed.

## Image and text panels on Metal

Use the same two build commands as the subtree probe above. For an earlier checkout, build the baseline after adding the same
`benchmark_mixed_tree` scenarios and per-frame CSV instrumentation to the
test driver. Keep the binary outside Bazel's output tree before rebuilding.

```sh
python3 benchmarks/paint_nodes/mixed_compare.py --qt-dir "$out/qt" --output "$out/mixed.json"
python3 benchmarks/paint_nodes/mixed_compare.py --qt-dir "$out/qt" --worker --output "$out/mixed-worker.json"
```

Add `--baseline /path/to/paint_nodes_benchmark` to check against an earlier
binary. The runner rotates execution order. Each process draws 24 image
and text pairs in a 512 × 288 RGBA8 target. All six scenarios translate the
panel by an integral number of pixels. `mixed` only moves the group.
`mixed-edit` also updates two digits in a different label every frame.
`mixed-glyph` alternates the last digit of the first label between 0 and 1.
`mixed-many` changes eight separated labels per frame. It cycles through
three columns, producing unique four-digit values so an exact-string cache
cannot satisfy edits from earlier frames. `mixed-ltr` combines Chinese,
Japanese, Korean, Greek, Cyrillic and accented Latin labels with numbers.
`mixed-bidi` uses Arabic, Hebrew, Latin and numbers. For a timing baseline,
include the logical-prefix correction for bidi line breaks, otherwise that
baseline may split one label into multiple lines. Use the same six scenarios
and timing instrumentation in both executables.

The test uses 24 warm-up frames and 121 measured frames. Add
`--traces /path/to/output` to keep per-frame submission and completion times
and buffer traffic in CSV files. Each XRack trace measures scene updates
and layout separately. The remainder of submission includes text preparation,
command encoding and queue submission. The wait covers the synchronous poll
after submission. The script computes these intervals on the same frame
before reporting medians of per-run percentiles. Compare corresponding runs on the same adapter.
Times include layout for XRack and updates to an existing item tree for
Qt Quick. Both wait for offscreen completion. Neither measures presentation.

Every round checks the entire final XRack image against the supplied baseline.
The Qt comparison verifies every pixel outside the 24 label rectangles. It
checks that both engines rendered text in each rectangle and reports the
number of differing pixels there. For multilingual text this includes one
pixel of horizontal overhang on each side of the label since Qt can draw
outside the logical text box. Font rasterization and glyph placement
can differ. A comparison of timings does not imply identical text output.

### Incremental scene graph

`xr-plan-render-tree` annotates each optimized element with
`xr.render_plan = array<i64: first, end, local, subtree>`. Slots are half-open
preorder ranges within the compiled module. The masks describe potential
transform (1), paint (2), layout (4), text (8), clip (16) and structure (32)
changes. They are hints for planning. Both backends read them only after
optimization. Static declarations may still be modified by the host.

The same pass traces SSA operands to root property reads. For example, in
`IncrementalGraphProbe` the `actions` branch gets `xr.render_slot = 0` and
`xr.render_inputs = ["changed", "caption"]`. A change to `shift` moves
the outer panel while reusing the button, slider and text nodes. The update
plan report exposes these decisions as `renderSlot` and `renderInputs`.

Each AOT or interpreter instance owns a separate lazy `Property<Node>` per
scheduled branch. A cache miss constructs and freezes its snapshot. The
enclosing scene observes the slot and the slot tracks the actual reads,
including transitive bindings. The names in MLIR guide partitioning and
inspection. They do not replace runtime tracking or force evaluation of
inactive expressions. A failed evaluation never publishes a new snapshot.
Repeated templates, volatile operations and unsupported expressions stay
outside the schedule. Limit each instance to 256 slots and the analysis of
one group to 16 distinct inputs. A nested group must have independent work.
A formatted text leaf can also get its own slot when the parent cannot be
scheduled, for example when a slider in the same panel has event handlers.

The UI thread indexes fixed branches relative to the mounted root. A shared
copy-on-write node skips its whole span. Otherwise, compare the node's own
paint inputs and reconcile children independently. Coalesced dirty intervals
invalidate descriptors even when their draws are currently culled. Only items
that explicitly declare node-only descriptors can skip resolution. Input,
resource leases, timing, clipping and layout still use current frame data.
Native items use their existing geometry handles and revision callbacks.
During reconciliation, each fixed branch also records whether it contains
an item requiring a separate paint scope. The display list can avoid trying
to flatten the group and then discarding a partial batch. The count of these
direct dispatches is available in `render_graph_stats().scoped_groups`.
Dynamic mounts keep their runtime identity. A virtual view terminates a
declaration span. Its materialized rows are keyed by the existing row cache
and can change without evicting the fixed branches. The layout pass checks
row feature flags before realizing child layouts for nested virtual views.
For a contiguous projection the repeater keeps the overlap and trims the
departing edges. Sparse, reordered and duplicate indices retain their
original iteration order.

Above 4,096 declarations, fixed top-level siblings are grouped into up to
eight pages of 4,096 declarations. Dirty ranges retain their offsets relative
to the window. A subtree crossing the page size or exceeding the page budget
uses general painting. Overlapping declarations invalidate the index.

`Renderer::render_dirty_ranges()` reports changes to scene inputs in the
last recorded frame. Pointer-only changes can redraw controls with empty
ranges. `render_graph_stats()` reports the number of slots compared, skipped
and marked dirty. The renderer still validates supported geometry against
the GPU snapshot before reusing a moving scope.

Use the same `IncrementalGraphProbe` and ignored benchmark in both binaries.
Measure the entire AOT or interpreter update through submission and offscreen
completion, with an additional CPU readback after the timing loop. The four
cases pair translation with and without concurrent text, slider and color edits.

```sh
python3 benchmarks/paint_nodes/compare.py --graph --baseline "$out/old-graph" \
  --candidate bazel-bin/benchmarks/paint_nodes_benchmark --rounds 24 --output "$out/graph.json"
```

### How a mixed run is retained

* A screen-aligned panel with at least two ordinary static images and two
  simple labels can keep ordered runs of image and glyph vertices. Cross-run
  coverage must be disjoint. The parent background still paints separately.
  A partial repaint, unsupported clip, fractional placement or independently
  transformed child falls back to the existing renderer.
* The UI thread compares copy-on-write identity, local placement, direction
  and enabled state. When a leaf changes it asks `Node::changes_to` for its
  paint, measure, transform and clip flags. An image change invalidates the
  image run. A changed font context, style or theme resets text reuse.
* Eligible text batches retain the actual shaped glyph interval of each
  label, including two spare slots. A text-only edit reshapes the affected
  label. A shorter run clears unused slots. Overflow, clipping changes or
  incompatible masks return to full preparation. This preserves shaping and
  visual order even when one character produces multiple glyphs.
* Short single-line edits of plain `Text` can reuse shaped words and
  derive line fit, glyph positions and the baseline in one pass. Width
  rejection, unsupported control sequences, variable fonts and non-default
  layout use the normal preparation path. The cache distinguishes each run's
  direction and script. A bidi paragraph is split into visual runs for
  drawing. Width-limited line breaks use logical UTF-8 source order. The painter reuses the font's shaping plan only
  for matching script, direction and default variation coordinates. Line
  breaking still depends on width even when the words themselves are cached.
* Each edit marks changed glyph slots, including padding cleared by shorter
  labels. The encoder checks the identity of the last resident snapshot or
  the previous one-slot overlay before narrowing comparisons to these ranges.
  Dropped intermediate packets fall back to comparing the full run.
  `incremental_runs` and `compared_glyphs` report the work at this stage. Consecutive changed slots share a copy into the retained buffer,
  before that frame's draws. Each slot contains two position/UV pairs (32 B).
  For repeated edits of the same slot, the encoder can draw it directly
  between the unchanged prefix and suffix. Undoing the edit may require no
  write. `glyph_patch_bytes` counts copies into the retained buffer, while
  `streamed_glyphs` counts overrides already included in the frame stream.
* Small disjoint writes share a mapped staging allocation, keeping the
  destination byte ranges distinct. A batch of text edits prepares any
  missing masks together. `mixed_mask_passes` records those preparations.
* A pending mask pass can prepare up to eight extra phase variants when
  multiple glyphs on the page already share those phases. This work uses
  the existing frame budget and is disabled under atlas pressure.
* Only complete, unclipped atlas draws can be retained. On a hit the UI
  thread renews the image atlas lease or checks the mask generation and
  touches the referenced mask regions. Reclamation invalidates the recorded
  UVs. The rendering thread receives the current texture table and immutable
  CPU geometry snapshots. It owns the device buffers. Each retained draw streams a 32-byte translation record.
* The UI cache retains up to 64 panel records with up to 256 children each.
  The geometry payload is capped at 256 KiB per panel. Panels age out after
  30 unused frames. The GPU cache shares the existing subtree budget.
  `Renderer::display_batch_stats()` reports reused batches and dirty leaves.
  `Renderer::subtree_geometry_stats()` reports replayed runs and mesh bytes.
  Dynamic stream bytes, retained-buffer patch bytes and mesh allocations
  are separate counters. None of them includes texture or uniform uploads.

## Pipelined RGBA readback

Use `xrack::renderer::SnapshotQueue` for a sequence of CPU images. Use
`OffscreenQueue` when the next consumer needs a GPU texture. Both queues
are bounded and return frames in submission order. The existing
`Renderer::snapshot` API still waits for its own result.

```rust
use std::time::Duration;
use xrack::renderer::SnapshotQueue;

let mut captures = SnapshotQueue::new(&renderer, [512, 288], 2)?;
for (index, scene) in scenes.iter().enumerate() {
    if captures.is_full() {
        let (tag, image) = captures.retire(Duration::from_secs(5))?
            .ok_or("snapshot timed out")?;
        consume(tag, image);
    }
    captures.submit(&mut renderer, scene, 1.0, &input, index)?;
}
while !captures.is_empty() {
    let (tag, image) = captures.retire(Duration::from_secs(5))?
        .ok_or("snapshot timed out")?;
    consume(tag, image);
}
```

Use `try_retire` from a nonblocking event loop. A timeout leaves the oldest
request queued. Each slot retains a texture, a readback buffer with aligned
rows, and a layout until consumption. Queue depth must be between 1 and 3.
Measure throughput and retirement latency separately before choosing a depth.

```sh
python3 benchmarks/paint_nodes/qt_compare.py --qt-dir "$out/qt" \
    --output "$out/readback" --pairs 0 --rounds 0 --readback-rounds 12
```

Depth 0 in this benchmark denotes the synchronous API. The other depths reuse
textures and staging buffers. Runs alternate increasing and decreasing depth.
Each timing includes the final drain and verifies the last RGBA image. The
retirement interval includes GPU polling, CPU copying and, with more than
one slot, work done on subsequent frames. It is not a presentation timestamp.

### Retained paint-order soak

Run the overlapping translucent panel through repeated paint-order changes,
clipping, scale changes, cache trims and scene generation changes. The probe
reads back frames at each transition and compares RGBA bytes with a fresh
draw. The peak geometry counter covers the subtree mesh cache only. Use
process metrics separately when checking memory over longer runs.

```sh
bazel build --config=fast-ui //benchmarks:paint_nodes_benchmark
XRACK_RENDER_THREAD=1 XRACK_SOAK_FRAMES=600000 \
  bazel-bin/benchmarks/paint_nodes_benchmark --ignored --nocapture soak_retained_subtree_invalidation
```

# Repository benchmarks

[Documentation](../README.md) · [Benchmark sources and targets](../../benchmarks/README.md) · [GPU validation](gpu.md) · [Frame profiling](../testing/profiling.md)

## Headless planner benchmark

Run `bazel test //examples/beacon-relay:planner_parity_test` for a deterministic check of all eleven workloads. The test compares both backends on every round and checks steady-state results against independent expectations. For pie sectors, it verifies the arc commands and coordinates of all ten slices before deriving a local character count. The last decimal digit of a trigonometric result can differ across platforms. It belongs to `//tests:ci_games`. Timing differences do not cause this test to fail.

Run `bazel run -c opt //examples/beacon-relay:planner_benchmark` on an idle machine. The [workloads](../../examples/beacon-relay/planner-benchmark.xr) run through both AOT and the MLIR interpreter. The runner verifies checksums and prints CSV with microseconds per update, using one warm-up batch and the median of nine subsequent batches with alternating backend order.

The crowd workload updates 48 actors, the circuit propagates a toggled input through 64 nodes and the map workloads use a 64 × 64 grid. The building case measures placing and removing a 2 × 2 footprint without protected routes. The drawing case detaches 32 commands. These are CPU update timings. Measure drawing, GPU completion and window presentation separately.

## Run repository benchmarks

### Native Rust view updates

```sh
bazel test //examples/rust-native:subviews_test //examples/rust-widgets:widgets_test
bazel test -c opt //examples/rust-native:subviews_test --nocache_test_results \
  --test_arg=--ignored --test_arg=--exact --test_arg=time_local_status_updates \
  --test_arg=--nocapture --test_output=all
```

The timing probe keeps 512 labels and changes one fixed-size readout. It compares the full builder, a child view and a mapped property for 30 warm-up and 300 measured updates per path. The printed arrays contain elapsed nanoseconds for `UiDriver::update`, including headless preparation. All three paths verify the new values and the identity of the reused layout. For a separate offscreen pixel check on a GPU host, replace the test name with `local_frames_match_full_rebuilds_pixel_for_pixel`.

### Property lookup

Run `bazel test -c opt //benchmarks:item_property_benchmark --test_output=all --nocache_test_results` for CPU lookup costs. Each case warms up 2,048 calls and reports the median of five batches of 120,000 calls. Compare builds on the same machine with alternating run order. Use `//benchmarks:ui_frame_benchmark` separately to see how lookup costs affect the scrolling table on each backend.


`//tests:ui_scenario_test` Verifys the scrolling of a row table, changes a visible record, edits and inserts a keyboard and maintains line identity. Runs AOT and the interpreter twice for the same example, and also validates the keyboard activation and certainty of DSL Timer.

```sh
bazel test //tests:ui_scenario_test
bazel test //benchmarks:ui_frame_benchmark -c opt --nocache_test_results \
  --test_arg=--nocapture --test_output=all
```

MacOS CI runs a windowless version of the same one-line table, covering AOT and the interpreter. The example limits the number of layouts, visible rows and model scans, the number of clones per update, and records in logs the P50, P95 and p99 prepared for the CPU frame. Time-consuming on hosting runner is used to compare trends. Real GPU offscreen results are measured in the following benchmark.

Base fixed 640 x 360 Logical pixels, double-render ratio and 10,000 rows. Scrolls each frame and changes a visible record. 30 frames per backend preheating, counting 240 frames. The JSON report contains GPU, backend, p50/p95/p99, binding request values, layout and rendering counts, which are stored in the tested `test.outputs/ui-frame-benchmark.json` and are also written in the test log.

Both backends share GPU devices, creating renderer and offscreen targets, respectively. Add `--test_env=XRACK_BENCH_INTERPRETER_FIRST=1` the order in which implementation can be reversed and the report will record the actual order. See `prepare_ms` first when comparing DSL execution costs. It includes rolling, updating and layout. `gpu_wait_ms` is the time of the wall clock that waits for the device to be completed after submission and includes the mainframe waiting for expenses.

Benchmarks are drawn by real GPU to the offscreen texture and are serialed until the submission is complete. The results can be compared with scene preparation, submission and GPU waiting for expenses. The desktop synthesiser presents, drops and enters the actual delay to be shown, requiring a separate primary window measurement. Compare using the same machine, the same GPU backend and the same construction parameters, double-run the normal range of fluctuations and then set a performance regression threshold.

The integer time of the frame that crosses the frame out of the screen is complete as GPU. QRhi test for Qt Quick calls `finish()` after submission, and pixels read back to perform it alone. [Qt QRhi Document](https://doc.qt.io/qt-6/qrhi.html#endOffscreenFrame)

Vector drawing baselines draw 192 curved curve paths with a pixel ratio of 2 in a 640 x 480 logical pixel window. Path positions and dimensions are fixed, fill colour-to-frame toggle. One and twelve contour profiles, each of which is directly mapped, the contour cache and the GPU-covered texture cache. After preheating 10 frames, it takes time to produce 60 frames and complete the GPU.

```sh
bazel test //benchmarks:drawing_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_vector_geometry
```

Add `--test_env=XRACK_VECTOR_BENCH_GRADIENT=1` to the same command to replace the filling with the linear gradient of the frame-by-frame update colour object. Paths, positions, edges and sample numbers match the pure scenery.

Rectangular animation benchmark updates 600 rectangles of different colours using the same ratio of the visual and pixels. Separately measure the frame that moves and changes transparency, recording the layout, submission and waiting for the frame to be completed by GPU.

```sh
bazel test //benchmarks:drawing_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_rectangle_animation
```

Add `--test_env=XRACK_RECTANGLE_BENCH_ROUNDED=1` the same scene of the circular angle of the logical pixels that can be measured 2 and retain a mixture of anti-saw teeth and semi-transparent. Sets `--test_env=XRACK_RECTANGLE_BENCH_SUBPIXEL=1` animation to measure the movement of decimal pixels and transparency, overwhelming the transparency atlas path when the rounded cache is missing.

When opening round and decimal shifts, you can reset `--test_env=XRACK_RECTANGLE_BENCH_MIXED=1` so that the rectangular turns with six dimensions and round angles. Add `--test_env=XRACK_RECTANGLE_BENCH_OVERLAP=1` to reduce column spacing to cover overlap and draw order. Use `--test_env=XRACK_RECTANGLE_BENCH_OVERLAP=tight` to measure more closely long overlapping chains.

The card animation benchmark draws 24 cards with text and circle blocks in the same eye. Separate measurements only change the overall transparency of the group and the simultaneous movement of cards, recording the number of texture re-engineered, the number of reuses and the length of the frame.

```sh
bazel test //benchmarks:drawing_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_translucent_card_animation
```

Add `--test_env=XRACK_CARD_BENCH_SHADOW=opaque` to the same command the fuzzy shadow of the untransparent card, plus `--test_env=XRACK_CARD_BENCH_SHADOW=fade` the whole set of transparency animations with the same shadow. The shadow benchmark also retains preheated GPU lines, emptys the retained texture for each frame and measures the frame costs when the cache is all out of service.

Add `--test_env=XRACK_CARD_BENCH_DYNAMIC=1` the text can be updated on a frame-by-frame basis to observe the number of reuses of the texture of the independent shadow, the number of captures of the whole group, and the number of temporary transparent atlas records and submissions.

Use `--test_env=XRACK_CARD_BENCH_COUNT=1` or `--test_env=XRACK_CARD_BENCH_COUNT=4` to reduce the number of cards. Add `--test_env=XRACK_CARD_BENCH_NO_OPACITY_ATLAS=1` to the General Transparency Layer in the same binary.

The initial frame `layer captures` calculates the number of first catches of the whole layer texture. Add `--test_env=XRACK_CARD_BENCH_NO_TILE_SHARING=1` to the first catch at the shared close.

`--test_env=XRACK_CARD_BENCH_SUBPIXEL=1` to measure continuous decimals, or `--test_env=XRACK_CARD_BENCH_SUBPIXEL=independent` to measure the position of four different sample groups.

Add `--test_env=XRACK_CARD_BENCH_WINDOW_ENTRY=1` to prepare the scene through the desktop host `FrameCache` and draw the entrance through the window. Sets `XRACK_CARD_BENCH_SCROLL_PROGRESS=1`, `XRACK_CARD_BENCH_STATIC_SCROLL_CONTENT=1` and `XRACK_CARD_BENCH_STEADY_SCROLL=1` at the same time to test the steady-state cost of scrolling semi-transparent cards cut down by a circular angle. When returning to the same device pixel phase, the full layer cross-referenced to `reuses`. Re-entry in Atlas is recorded separately `opacity tiles reused` and cross-screen blocks are recorded `retained opacity tiles reused`. The whole layer texture and cross-frame retained a composite window at which to share a collection. When space is insufficient, the atlas expands on the existing visible budget before the next window is synthesized, and maintains the allocated figure position.

Normal drawings can also be repeated with the same-symmetric collections. When you synthesize, apply external cropping at the current position, and the internal cropping of a graphic needs to be moved with the icon.

Settings `--test_env=XRACK_CARD_BENCH_NO_LAYER_COMPOSITING=1` can measure ordinary drawing paths in the same binary, using the benefits of retaining texture and frame atlas directly against the window synthesizer.

When cross-frame contrasting, both `cache_rendering_hint` and `window_entry` logs record cache settings and draw access. When comparing the Qt Quick card with the enabled `layer.enabled`, you can use `--test_env=XRACK_CARD_BENCH_CACHE_LAYERS=1` to supplement the visible cache path of XRack. Visible caches allow the re-sampling of existing textures when the decimal device pixels are moved, so this group of time-consuming and pixel outputs should be recorded separately.

The long and rich text scrolls in the 640 x 480 logical pixels view, rolling 1,200 paragraphs with links, mixed text orientation and Markdown in the Emoji ratio. Separately records the layout, submission and frame length of the layout, as well as the ink of the font.

```sh
bazel test //benchmarks:drawing_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_long_styled_text_paint
```

A rich text supplement uses the same document and view. Add a paragraph to each frame and scroll to measure the full and incremental layouts separately. Report independent statistics Markdown resolves, layouts, draws submissions, GPU completes waiting and frame-up time.

```sh
bazel test //benchmarks:drawing_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_styled_text_append
```

Add `--test_env=XRACK_STYLED_TEXT_PARAGRAPHS=6000` a longer detectable document. `--test_env=XRACK_STYLED_TEXT_LATEST=1` Follows the scroll position at the end, `--test_env=XRACK_STYLED_TEXT_TRANSFORM=rotate` or `zoom` allows the viewport to rotate or zoom when added. `--test_env=XRACK_STYLED_TEXT_OPTIMIZED_ONLY=1` Only the default incremental path is measured. Output contains the number of clips that are reused and reduced.

Add `--test_env=XRACK_STYLED_TEXT_STREAM=1` to use `MarkdownStream` incremental resolution to measure the same set of phases of current updates.

The session benchmark brings back historical news and the same text, which continues to grow, to double the pixel density off-screen texture, calling the rendering portal used in the desktop window.

```sh
bazel test //benchmarks:transcript_layout_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--nocapture --test_env=XRACK_PEER_ROWS=2048 \
  --test_env=XRACK_PEER_PARAGRAPHS=2400 --test_env=XRACK_PEER_LOAD_DOCUMENT=1 \
  --test_env=XRACK_PEER_TRACE_FRAMES=1
```

`XRACK_PEER_LOAD_DOCUMENT=1` Loads the entire response within the front frame time and rolls it to the end. Use `XRACK_PEER_LIVE_START=1` to parse the original Markdown before the time, and then start with the first addition. Each frame output reports updates, layouts, submissions and GPU waiting, with a steady-state fraction starting with the 11th frame. When cross-framework comparisons are made, the frameworks should begin to count at the same loading boundary. Settings `XRACK_PEER_VERIFY_LAYOUT=1` can be compared with the result of the rendering that closes the rich text increment and removes it. When frame-by-frame tracking is also enabled, the output will be accompanied by a pixel Hashi, a frame sampled frame, for cross-checking between constructions on the same machine.

Settings `XRACK_PEER_VERIFY_ONLY=1` run a pixel check for CI use. Use, for example, 100 paragraphs Markdown against loads and two additional frames for the first time. Ubuntu CI performs this check and Canvas clearance examples through the Vulkan software adapter.

Separately records the time taken to set the entire document for the first time against the first frame added to the loaded document. Some frames are partially synchronised when setting the text, and this is fully loaded.

Add `--test_env=XRACK_PEER_SELECTABLE=1` to open the text selection for streaming responses and to measure the cost of preparing selection geometry when loading and adding.

Bazel and Cargo consumption tests use the same set of XRacks to draw cores. Fixed the GPU backend, font and base parameters when comparing the rendering performance of the construction.

Rich text interactive reference pre-form and roll to the end of a 10,000-part document, measuring, respectively, the link rectangle count, the mouse hit, the Tab Navigator, the selection hit and the horizontal cursor move. The output contains a normal and rotating CPU time-consuming view.

```sh
bazel test //benchmarks:drawing_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_long_styled_text_interaction
```

The broad table benchmark is tested for horizontal scrolling in row 50,000 and row 512 or column 8,192. The table contains a freezer column and a hidden column, which are drawn at a 2 pixel ratio and report the time taken to prepare, submit and complete the GPU, respectively.

```sh
bazel test //benchmarks:drawing_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_wide_table_scroll
```

Add `--test_env=XRACK_TABLE_BENCH_VERTICAL=1` a vertical path of 17 logical pixels per frame can be measured using the same data. Add `--test_env=XRACK_TABLE_BENCH_TEXT=mixed` to test mixed Chinese and Hebrew and part of the median cells. `--test_env=XRACK_TABLE_BENCH_TEXT=cjk` Draws 1,080 frames with vertical scrolls to observe the time-consuming frame as new fonts continue to be introduced.

Set `--test_env=XRACK_TABLE_BENCH_TARGET=bgra` or `bgra-srgb` to use the target formats that are common to windows, as well as `rgba` or `rgba-srgb`. Readback files in the RGBA channel order. Runs the same test target and changes the filter name to `benchmark_wide_table_resize` to measure the cost of drag-to-truck freezing column width.

Add `--test_env=XRACK_TABLE_BENCH_STEP=13.125` to the horizontal scroll of decimal pixels. Value is the number of logical pixels that are moved per frame.

The addition `--test_env=XRACK_TABLE_BENCH_WINDOW_ENTRY=1` will alternately use two offscreen targets to call the window rendering portal and report full, partial and unchanged frames. Time as of GPU completion. The frame P99 of the stabilization phase of the baseline report, together with the frame P95 of the first 20 frames and the maximum value, allow for separate observation of long tails and preheating costs of continuous rolling.

Set `XRACK_TABLE_BENCH_PIXELS` as an existing output directory to read the RGBA frame containing mixed text and centered cells from the last drawn target after the time. Add `XRACK_TABLE_BENCH_RTL=1` a frame to save the right-to-left layout.


The rendering count of the frame report consists of the distribution of figures, the quadrilateral and font batches, the submission of the renderer queue, the uploading of observed bytes of images and the retention of geometric uploads and hits. Quadrilateral vertex bytes are calculated on the actually submitted XYUV vertex. Draws all the GPU roll call and uploads carried out inside the core requires back-end tracking. The CPU is prepared to count and contain alternative line clones for model scanning lines and projection creation. The real time additional snapshot `renderSamples` also reports the time taken to enter the batch to call `present`. The real time to show up on the screen requires time stamping on the platform. Time-consuming preparation, submission and waiting for completion of off-screen baseline reports.


### GPU commands and on-screen presentation

The behaviour of 3D rendering to bind up to 16 sampling textures at each coloring stage needs to be verified. The following tests can be performed on machines with graphic adapters. It actually draws materials, captures and shadow channels.

```sh
cargo test --release --locked -p xrack-renderer-wgpu \
  a_sixteen_texture_device_uses_only_the_current_material_budget -- --ignored
```

The command `XRACK_GPU_TRACE_DIR` points to a local directory, and the device will record the complete command submitted to wgpu. Reads `trace.ron` in the device subdirectories with an analyser after normal exit process.

```sh
bazel run //crates/xrack-renderer-wgpu:xrack-gpu-trace -- /path/to/capture/trace.ron
```

The report counts submitted draws, including commands executed through render bundles. Standard swapchain `Present` events and Metal markers delimit presentation intervals. Indirect draw limits are ceilings. Use a platform GPU capture to inspect driver-level splitting. Traces may include uploaded resources. Enable capture only when needed.

For Metal on macOS, select `PresentationProfile::Presented` and enable `XRACK_PROFILE_UI=1` for Live Attach. Match `presentedFrames` to `renderSamples` by frame ID in Attach or MCP `get_update_plan`. AOT hosts using `xrack::diagnostics` can read the `frame_presented` event. The async search example supports `--trace`. Keep submission-only samples when presentation feedback is unavailable. In that case `inputToPresentSubmitMicros` ends at submission.

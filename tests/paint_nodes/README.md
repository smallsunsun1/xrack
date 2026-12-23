# Retained item comparison on macOS

Build the XRack harness and the Qt Quick reference in release mode. The Qt build
requires Qt Quick and the Qt Gui private QRhi headers. Set CMAKE_PREFIX_PATH to
the Qt prefix when CMake cannot locate the kit.

```sh
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //tests:window_damage_test
out=$(mktemp -d)
cmake -S tests/paint_nodes -B "$out/qt" -DCMAKE_BUILD_TYPE=Release
cmake --build "$out/qt"
TEST_UNDECLARED_OUTPUTS_DIR="$out" bazel-bin/tests/window_damage_test --ignored --nocapture benchmark_nodes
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
cp bazel-bin/tests/window_damage_test "$out/baseline"
# Rebuild after changing the renderer.
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //tests:window_damage_test
python3 tests/paint_nodes/compare.py --baseline "$out/baseline" \
    --candidate bazel-bin/tests/window_damage_test --rounds 12 --output "$out/compare.json"
```

To measure thread overhead with identical application code, pass the same
new binary twice and add `--threaded`. Only the candidate enables the worker.
Direct offscreen draws default to inline encoding. The GPU test also compares the worker
against the general painter on whole and fractional scroll steps, checks the
window row cache, and verifies that stable text reuses immutable GPU storage.
The vertex counter includes atlas masks and textured quads that share the
painter's glyph pipeline. It counts whole streams whose bytes match exactly.
Moving text can reuse its shaped run while still requiring a new GPU upload.
The scrolling benchmark uses the headless driver's deterministic layout.
The window cache test separately calls `Renderer::prepare_scene` and counts
the overlapping row snapshots, including when scrolling backwards.

## Native window timing

The native benchmark runs a 1,000-row list for 160 animation ticks and closes
itself. On macOS it requests Metal drawable presentation feedback. Use a
fresh directory for each profile and keep the window visible.

```sh
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //tests:paint_window
for mode in 0 1; do
    profile=$(mktemp -d)
    XRACK_FRAME_PROFILE_DIR="$profile" XRACK_RENDER_THREAD="$mode" \
        XRACK_GPU_PASS_INTERVAL=1 bazel-bin/tests/paint_window
    echo "$profile"
    python3 tools/profiling/window_presentations.py --warmup 0.25 --seconds 0.8 "$profile"
done
```

Read `.ui-gpu.csv` for the union and span of measured UI GPU passes. Match
`.render.csv` and `.timeline.csv` by frame ID for submission-to-display
latency. Preserve the sample counts when the GPU or compositor has pending
callbacks at window shutdown. Device timestamps and host times have different
origins. Never subtract a GPU tick from a host clock directly.

## Desktop frame handoff

Regular desktop windows use the render worker by default on Metal, Vulkan
and Direct3D 12. Use `XRACK_RENDER_THREAD=0` to compare inline encoding.
Window drawing overlaps GUI preparation of frame N+1 with encoding and
submission of frame N. The offscreen
worker comparison above measures synchronous pass encoding only.

```sh
profile=$(mktemp -d)
XRACK_FRAME_PROFILE_DIR="$profile" XRACK_GPU_PASS_INTERVAL=1 \
    XRACK_RENDER_THREAD=1 bazel-bin/tests/paint_window --resize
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
python3 tests/paint_nodes/pipeline.py --output "$(mktemp -d)"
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
cp bazel-bin/tests/paint_window "$out/old-window"
cp bazel-bin/tests/window_damage_test "$out/old-offscreen"
# Rebuild both targets after changing the renderer.
CARGO_BAZEL_ISOLATED=false bazel build --config=fast-ui //tests:paint_window //tests:window_damage_test
python3 tests/paint_nodes/pipeline.py --baseline "$out/old-window" --check-default --output "$out/native"
python3 tests/paint_nodes/compare.py --baseline "$out/old-offscreen" --candidate bazel-bin/tests/window_damage_test --rounds 40 --output "$out/inline.json"
python3 tests/paint_nodes/compare.py --baseline "$out/old-offscreen" --candidate bazel-bin/tests/window_damage_test --baseline-threaded --threaded --rounds 40 --output "$out/threaded.json"
```

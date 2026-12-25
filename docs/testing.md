# Application UI testing

[Back to the project README](../README.md)

Use `xrack-testing` to run the same interaction against a generated Rust component and a component loaded from optimized MLIR. Both implement `Component`. The headless driver shares layout, hit testing and input state with the desktop host. It uses approximate text metrics and needs no GPU or system fonts.

## Use xrack-testing from Cargo

Add the version of `xrack-testing` that matches your runtime and compiler to the [Cargo project](cargo.md). The example below targets the release candidate.

```toml
[dev-dependencies]
xrack-testing = "=0.15.0"
```

Place the code below in `tests/ui_test.rs`. The [counter UI](../examples/cargo-consumer/ui/counter.xr) declares the `increment` button, and `build.rs` generates the component. Run `cargo test`.

```rust
use xrack_testing::{ActivationKey, Size, UiDriver};

xrack::include_modules!();

#[test]
fn increments_from_mouse_and_keyboard() {
    let mut ui = UiDriver::headless(Counter::new(), Size::new(240.0, 120.0));

    ui.click("increment");
    assert_eq!(ui.component().get_count(), 1);
    assert_eq!(ui.focused(), Some("increment"));

    assert!(ui.activate(ActivationKey::Enter));
    assert_eq!(ui.component().get_doubled(), 4);
}
```

- `find_path("save")` is used to check if the target exists, to return an error in missing or renamed. Click is tested by hit, and the test fails when the target is hidden or outside the eye.
- `scroll`, `tab`, `fill_focused` and `activate` can be combined into a user operation. Acclaims the visible properties `ui.node(id)` that can be read, `ui.focused()` or `ui.component()` business state.
- Virtual lists and tables only search for currently exaggerated rows. Roll to target and then use the model `row_key(index)` and `find_row_path` to find rows. Table available `find_table_cell_path(view_id, key, column)`. Path reflects the current layout, which should be re-resolved after scrolling, sorting or updating the data.
- The test can be used `ui.update(|component| { … })` to inject business results and refresh scenes. Step request to control completion order with test stake, DSL Timer `advance_time(Duration)` advance. The clock is used for DSL Timer, editing and testing driver-generated interaction time, and the applied Tokio runtime is self-controlled by application testing.
- `UiDriver::headless` Use approximate font width. When you need to verify font, pixel output, IME or system window behaviour, the corresponding primary test should be used. GPU uses examples of reusable drivers `scene()`, `layout()` and `input()`.

<a name="声明式-ui-测试"></a>

### Keyboard navigation and control parts

Call `ui.navigate(xrack_testing::NavigationKey::End)` after focusing a control. The method uses the same post-shortcut navigation route as native windows and editor previews. A true result means a handler consumed the key. Assert the new property separately. For a slider the driver sends both the press and release. Use `navigate_with` for modifiers such as Shift selection. IME composition and operating system shortcuts belong to the host.

`ui.click("page-indicator")` targets the center of the visible control. For a three-marker indicator, this selects the middle marker. For explicit selection and stale input tests, see the [framework parity harness](contributing/testing.md).

### Check a control contract

Use `ui.control_snapshot("picker")` to inspect the role, accessibility target, focus, hover, press, popup ownership, composition and clipboard actions from one prepared frame. The snapshot excludes document contents. Use `ui.text_clipboard(TextCommand::Copy, &mut buffer)` with a test-owned string. Select text first and check the return value as well as the bound value and notification count. Use `paste_table` for table selections.

The [shared matrix](../tests/control_matrix.rs) runs the same hit tests and pointer, focus and keyboard actions with fixed metrics and renderer metrics. Extend the fixture when a control needs a special parent or an item delegate. Keep behavior in `ControlBehavior` and the input host. Applications choose the visual content. The [parity harness](../tests/parity_support.rs) also compares menu depth, choices, focus and IME state after each shared input.

### Test overlapping interactions

Call `ui.escape()` when a dismissal is required. Use `ui.try_escape()` to check whether the input was handled. Check the open state, focused element and callback count after **each** input. For example, when the dropdown of a `ComboBox` inside a `Dialog` is open, the first Escape closes only the list. The second can reject the dialog. In an editable table, close a context menu before canceling the cell edit. Use `ui.can_hit(id)` to check reachability without a click. Clicking an obscured control may dismiss an overlay instead of activating the control.

The [control matrix](../tests/control_matrix.rs) selects built-in focus targets from the language catalog, plus delegates and interactive parts. Groups and composite controls use the child that owns input. When adding a control, provide representative geometry, content and a target path. A missing input target fails the test. For controls that handle input through a parent or a gesture, test the parent or gesture route directly.

| Coverage | Checks |
| --- | --- |
| [Headless input](../tests/control_states_test.rs) | Focus, keyboard and pointer presses, ancestor disable or hide, canceled release, restored hit testing and accessibility availability. Scroll bars consume the canceled release without scrolling. |
| [AOT and interpreter fixture](../tests/control_states.xr) | Combo selection, nested menus and dialogs, modal and nonmodal outside clicks, drawers, editing in both directions between a tree and table, reordered and removed rows, read-only editors and callback counts. |
| [Control examples](../examples/controls/controls.xr) | Date, time, color and font picker cancellation, reopen and focus restoration. |
| [Interaction tests](../tests/ui_interaction_test.rs) and [interpreter parity](../tests/interpreter_parity_test.rs) | Delegated controls, action groups, shortcuts, drag and drop, gestures, scrolling, split handles, custom parts, keyboard routes and host dialog events. |
| [Offscreen GPU tests](../tests/gpu_control_states.rs) | Compare retained and freshly prepared pixels across eight states, compare AOT and interpreted overlays at 1× and 2×, and exercise embedded touch, keyboard and Back. |

Run the headless tests with Bazel. The second command requires a GPU adapter and system fonts.

```sh
bazel test //tests:control_states_test //tests:ui_interaction_test //tests:interpreter_parity_test
bazel test //tests:gpu_test --test_arg=gpu_control_states --test_arg=--test-threads=1
```

### Test table and tree commands

With a table focused, use `ui.paste_table("value")` to exercise the same range validation as native paste. `ui.selection_key("d", modifiers)` and `ui.selection_key("r", modifiers)` apply the directional fills. Use `ui.replay_table_edit(false)` to undo, then `ui.replay_table_edit(true)` to redo. Use `+` and `-` for a single tree level or `*` and `/` for the whole branch. These direct methods return whether the model changed. See the [batch editing tests](../tests/batch_cells.rs) for the AOT and interpreter checks.

### Test input method composition

During composition, Tab, Enter and navigation keys leave focus and the draft with the input method. Escape cancels the active composition before dismissing the surrounding dialog. Use a distinct session ID for each input method session. `begin_composition` targets the focused editor. `update_composition` updates the marked text. `finish_composition(id, text)` commits one edit, or cancels if the text is empty. A stale ID returns `false` and cannot write into another editor. Use the [editing fixture](../tests/control_states_test.rs) to check both the committed value and the `edited` count.

```rust
ui.click("editor");
assert!(ui.begin_composition(1));
assert!(ui.update_composition(1, "ni"));
assert!(ui.component().get_composing());
assert!(ui.finish_composition(1, "你"));
assert_eq!(ui.component().get_name(), "你");
```

To reproduce the deterministic mixed-script input test, run `bazel test //tests:control_states_test --test_arg=seeded_unicode_editor_trace`. This exercises editing and focus changes in AOT and the interpreter with the same 768 operations. It checks the committed value, edit count, caret, anchor and marked text on each step. The [GPU tests](../tests/gpu_control_states.rs) additionally run the platform-specific keyboard routes with real font metrics.

### Loader notifications

A synchronous `UiDriver::update` delivers loader and scene delegate notifications against the committed frame. A callback that changes the scene triggers another preparation before delivery continues. The desktop host, preview and headless driver share a limit of eight passes per settling loop. If `ui.has_pending_commit()` is true, `ui.finish_loader_frame()` resumes pending delivery. Deferred construction still requires a frame. Use a bounded loop when driving asynchronous content so a faulty handler cannot stall a test.

### Batching UI updates

`UiDriver::batch` executes edits in order. It publishes a prepared frame at the end of the closure. Use this when the application knows the row key or index before scrolling.

```rust
ui.batch(|batch| {
    batch.scroll("grid", Point { x: 0.0, y: 56.0 });
    batch.update(|_| assert!(rows.set_row(4, "Ready".into())));
});
```

If the edit depends on the new visible range, call `batch.node("grid")` first. This refreshes the frame before resolving the row. `batch.read()` provides the same guarantee for layout and hit tests. A second scroll also needs current geometry. Use `batch.flush()` before code that reads geometry through a component property. A batch does not roll back model writes or delay callback side effects. Ordinary `ui.update` remains synchronous.

Run `bazel test //tests:ui_scenario_test //tests:ui_frame_benchmark` for both execution paths. The known-row benchmark replays the same 10,000-row workload, checks the resulting cell after every scroll and reports headless preparation time separately from GPU work.

## Mobile window scenarios

Use `xr_ui_test` to generate a Rust AOT test from a JSON scenario or an `.xr` component inheriting `UiTestCase`. Declare every input that the compiler will read. Run the test on the build host with `bazel test //:app_test`. The [mobile project generator](mobile.md#create-a-standalone-app) includes this target for each template.

```python
load("@xrack//bazel:xrack.bzl", "xr_ui_test")

xr_ui_test(
    name = "app_test",
    src = "main.xrtest",
    sources = ["main.xr"],
)
```

Run the same scenario with `xrackc --emit ui-test main.xrtest` or **XRack: Run UI Test** in VS Code to exercise the interpreter. For a complete typed example see [tst_mobile.xr](../tests/declarative_ui/tst_mobile.xr) and its [form](../tests/declarative_ui/mobile.xr).

| JSON step | UiTestCase call | Effect |
| --- | --- | --- |
| `{"type":"set_viewport","width":390,"height":844,"safe_area":[0,59,0,34]}` | `root.set-viewport(390px, 844px, 0px, 59px, 0px, 34px)` | Resize the same component. Insets are left, top, right and bottom. Missing insets and keyboard reset to zero and hidden. |
| `{"type":"show_keyboard","bounds":[0,524,390,320]}` | `root.show-keyboard(0px, 524px, 390px, 320px)` | Set a keyboard rectangle in window-local logical pixels. A docked keyboard reduces content height. A floating keyboard obscures only its rectangle. |
| `{"type":"hide_keyboard"}` | `root.hide-keyboard()` | Preserve the safe area and remove keyboard occlusion. |
| `{"type":"set_application_state","state":"background"}` | `root.set-application-state(ApplicationState.background)` | Publish `active`, `inactive` or `background`. Losing activity cancels captured contacts. Reactivate before sending more input. |
| `{"type":"submit_editor","accepted":true}` | `root.submit-editor(true)` | Press the focused editor's primary action. Pass `false` to check a rejection. Check focus and handler effects separately. |
| `{"type":"system_back","handled":true}` | `root.system-back(true)` | Dispatch one Back request to the application and check consumption. A blocking popup or a guard veto counts as handled. Check the resulting page separately. |
| `{"type":"expect_in_view","id":"save","min_width":44,"min_height":44}` | `root.expect-in-view("save", 44px, 44px)` | Check the entire control against its clip, safe content, keyboard and minimum dimensions. Use a click to check input routing. |

JSON `set_viewport` can include `"keyboard":[x,y,width,height]` to apply rotation and keyboard changes together. Restoring a checkpoint keeps the current host geometry and seeds the new component's lifecycle without emitting a transition. A failed visibility assertion reports the measured bounds, content rectangle and keyboard in the JSON report.

For form tests, use `fill` to set a draft, `submit-editor` to run validation and `expect-focus` to check the destination. The JSON action uses `submit_editor`. A submission does not synthesize keyboard geometry. Use `show-keyboard` and `hide-keyboard` to supply the host events separately. A multi-line editor keeps Return for newlines. See the [mobile form scenario](../tests/declarative_ui/tst_mobile.xr).

The headless driver uses deterministic text metrics and the host's geometry resolver. Verify platform IME composition, precise multiline caret placement, physical edge gestures and storage callbacks in a native app. A keyboard dismissal consumed by the OS is represented by `hide_keyboard`. Use `system_back` when the request reaches XRack.

## Declarative UI tests

A separate scene file can select any `.xr` component to be executed with the same window-free driver as Rust. The interpreter mode is loaded by `xrackc --emit ui-test`, returns a non-zero exit code when it fails, and outputs a JSON report that contains the step serial number, operation, expected value, actual value and focus.

```sh
xrackc --emit ui-test tests/declarative_ui/counter.xrtest
xrackc --emit ui-test tests/declarative_ui/tst_counter.xr
```

- [`counter.xrtest`](../tests/declarative_ui/counter.xrtest) Use JSON. Fill in `version: 1`, `source`, `component` and `steps`. Source path relative scene file resolution. Available `viewport` to set logical dimensions.
- [`tst_counter.xr`](../tests/declarative_ui/tst_counter.xr) Use normal. xr syntax. Import [`UiTestCase`](../crates/xrack/ui/test_case.xr), fill `source` and `component-name`, write clicks, inputs and assertions in `run` callback. The test component is used to describe the step, and you can select `--test-definition` a test component from the same file.
- Supports the activation of Tab navigation, Enter or Space and the advancement of DSL Timer through unique controls id clicks, fills and scrolls. The assertion can read the public attributes, nodal values and focus of the component. JSON arrays can assert a string and integer list.
- For a game, use `{ "type": "advance_frames", "frames": 4, "milliseconds": 17 }` in `.xrtest` or `root.advance-frames(4, 17)` in an `.xr` test. This delivers four frames spaced 17 ms apart to `GameClock` and `FrameAnimation`. `advance_time` advances timers. Run [Switchyard's playthrough](../templates/switchyard/switchyard.xrtest) to check walls, pickups, the locked exit and both levels through the same scenario in both backends.
- Use `{"type":"key_event","key":"ArrowRight","pressed":true}`, step the game with `advance_frames`, then send the same key with `pressed:false`. Each event follows the current focus route, including `FocusScope` game actions. In an `.xr` test, call `root.key-event("ArrowRight", true)` and `root.key-event("ArrowRight", false)`. Use `activate` for Enter or Space control activation and `fill` for text input.
- Use `{"type":"gamepad","device":1,"connected":true,"left_stick":[0.85,0]}` to send a snapshot to `Window.gamepad-changed`. Each snapshot carries the full state for that device. Sticks are `[x,y]` with right and down positive and each axis in `[-1,1]`. Triggers are in `[0,1]` and `buttons` uses the [`GamepadButtons` mask](../crates/xrack/ui/replay.xr). Omitted axes, triggers and the button mask default to zero. A neutral snapshot releases controls and `connected:false` disconnects the device. The `.xr` callback is `gamepad(device, connected, left-stick, right-stick, buttons, left-trigger, right-trigger)`, with XY vectors whose Z component is zero.
- Use `{"type":"pointer_event","contact":1,"device":"touch","phase":"down","at":[69,309]}` to start a direct `TouchArea` contact. Reuse the contact ID for `move`, `up` or `cancel`. Interleave distinct touch contacts to exercise a virtual joystick and an action button in the same frame. Coordinates are viewport logical pixels. Mouse contacts accept an optional `button` of `primary`, `secondary` or `middle`. The default is primary, which is also the touch button. For an `.xr` test, use `root.pointer-event(1, "touch", "down", 69px, 309px, "primary")`. The scenario clock also drives direct press-and-hold deadlines.
- Run [Input Relay's contact replay](../examples/beacon-relay/input-relay.xrtest) to hold the joystick and pulse button independently, then cancel the joystick. Run the [3D orbit replay](../examples/puzzle3d/orbit.xrtest) to drag the camera and check its resulting yaw and pitch. The same files drive interpreter tests and generate the Bazel AOT tests.
- `--emit ui-test-rust` Generates the full Rust test source code for the same scene, and the typed getter generated by AOT reads the public properties. Compile the document using the same version `xrack-runtime` and `xrack-testing` as the compiler. Repository `//tests:declarative_ui_aot_test` demonstrates this Bazel path.
- Attach 's **Save UI Test** can save a single source version of the record to `.xrtest` and add an assertion. VS Code **XRack: Run UI Test** runs the open test file and shows the report in the output panel. Record the heat load of the cross-source version, as well as the scenes that need to be injected into the business back-up or authenticate the original input, and continue to use the dedicated playback and Rust tests.

### Replay a game from a checkpoint

Use [Switchline](../examples/relay-outpost/switchline.xrtest) for a 3D example and [Passing Bay](../examples/beacon-relay/passing-bay.xrtest) for a 2D grid with a shared 3D view. Both use the same game callbacks as **Save Game** and **Open Game Save** in Live Preview. Run either file with **XRack: Run UI Test** or `xrackc --emit ui-test`.

| JSON step in `.xrtest` | Call in a `.xr` test | Effect |
| --- | --- | --- |
| `{"type":"advance_ticks","ticks":53}` | `root.advance-ticks(53)` | Advance to 53 successive game clock boundaries. |
| `{"type":"checkpoint","name":"siding"}` | `root.checkpoint("siding")` | Call `export-save() -> [string]` and keep a nonempty copy for this run. |
| `{"type":"restore_checkpoint","name":"siding"}` | `root.restore-checkpoint("siding")` | Call `import-save(tokens: [string]) -> bool` on a fresh component before mounting. A false result fails the step. |
| `{"type":"expect_checkpoint","name":"siding"}` | `root.expect-checkpoint("siding")` | Compare the current export with the saved strings in order. A mismatch reports the first differing token, counted from one, and both lengths. |

A tick advances to the earliest active `GameClock` boundary, taking the current fraction and `time-scale` into account. Clocks due together fire on the same frame. If all clocks stop or pause before the requested number of ticks, the step fails and reports how many boundaries it reached. Use `advance_frames` to send frames on a specific wall-time schedule.

Names are case-sensitive, nonblank and unique within one test. Each restore or comparison must follow the corresponding checkpoint. You can restore the same name several times. Each restore discards prior input, focus and timer state. Only state encoded by your game survives. Include the logical tick and any pending actions or random generator state in the save, restore `initial-tick` and restart the clock. Use a deterministic, side-effect-free exporter. A successful comparison covers the exported state only.

The [timeline test](../tests/declarative_ui/tst_timeline.xr) runs [ClockGame](../tests/declarative_ui/clock.xr) at half speed. Put these files side by side in a project and import the SDK module as shown below.

```xr
import { UiTestCase } from "xrack/ui/test_case.xr";

export component TimelineScenario inherits UiTestCase {
    source: "clock.xr";
    component-name: "ClockGame";

    run => {
        root.advance-ticks(3);
        root.checkpoint("start");
        root.click("bonus");
        root.advance-ticks(2);
        root.checkpoint("with-bonus");
        root.restore-checkpoint("start");
        root.advance-ticks(2);
        root.expect-int("score", 5);
        root.restore-checkpoint("start");
        root.click("bonus");
        root.advance-ticks(2);
        root.expect-checkpoint("with-bonus");
    }
}
```

Use `xrackc --emit ui-test-rust` to generate a Rust test for the same steps. The interpreter and generated Rust check the callback signatures before replay. A scenario that only captures and compares checkpoints needs just the exporter. With a Rust test driver, call `UiDriver::advance_tick()` for individual boundaries and `Scenario::run_with_saves` to provide the game's export and restore functions.

## Frame preparation and layout regressions

`FrameCache` publishes a `PreparedFrame` with the current scene, its matching geometry, the viewport and a generation number. Drawing, hit testing and accessibility consume this same frame. Virtual views use the measured viewport to request visible rows and columns during preparation. The window schedules effects from the current frame while their registrations remain live.

Inspect `UiDriver::prepared_frame().preparation()` for the work performed and `.reason()` for its primary cause. The Attach panel presents window-wide reason counts alongside compiler decisions for the selected element. These are also available through `update_profile::measure` and the live inspector's `layoutReasons`.

| Work | Reasons |
| --- | --- |
| Direct reuse | `Unchanged` for identical scene inputs, `CompatibleScene` for a new scene with reusable geometry |
| Reprojection | `Position` for the window child fast path, `Reprojection` for other changes that preserve measurements |
| Layout | `Initial`, `Viewport`, `Interaction`, `HostGeometry`, `Typography`, `Dependency`, `DerivedScene` or `SceneGeometry` |

A changed base scene can require rebuilding derived content even after a paint-only edit. The table test `prepared_virtual_table_matches_fresh_layout_while_editing_in_both_backends` compares incremental layout and hit testing with fresh results while scrolling, editing, repainting, rotating and resizing columns.

Run `bazel test //tests:ui_scenario_test //tests:mlir_pass_test //examples/rust-native:native_test` to exercise the boundary. The scenario test generates a second Rust fixture from verified, unoptimized MLIR. It runs the same viewport updates and clicks through raw and optimized AOT and interpreter paths. The four paths also scroll a 10,000-row table, edit a visible cell, insert a row and resolve the original row by key. Only the optimized paths receive compiler proofs. The native test changes a background, accessible name, fixed caption and width using Rust state.

<a name="帧性能分析"></a>

## Headless planner benchmark

Run `bazel test //examples/beacon-relay:planner_parity_test` for a deterministic check of all eleven workloads. The test compares both backends on every round and checks steady-state results against independent expectations. For pie sectors, it verifies the arc commands and coordinates of all ten slices before deriving a local character count. The last decimal digit of a trigonometric result can differ across platforms. It belongs to `//tests:ci_games`. Timing differences do not cause this test to fail.

Run `bazel run -c opt //examples/beacon-relay:planner_benchmark` on an idle machine. The [workloads](../examples/beacon-relay/planner-benchmark.xr) run through both AOT and the MLIR interpreter. The runner verifies checksums and prints CSV with microseconds per update, using one warm-up batch and the median of nine subsequent batches with alternating backend order.

The crowd workload updates 48 actors, the circuit propagates a toggled input through 64 nodes and the map workloads use a 64 × 64 grid. The building case measures placing and removing a 2 × 2 footprint without protected routes. The drawing case detaches 32 commands. These are CPU update timings. Measure drawing, GPU completion and window presentation separately.

## Frame profiling

The native host also writes a bounded `.render.csv` with up to 4,096 submissions. Columns include the window surface size, the last 3D raster size, sample count, draw count, revision, CPU stages and the interval from the last recorded input event to submission. Use the matching `.timeline.csv` to look up actual Metal display times by frame number. A missing presentation stays unmatched. `python3 tools/profiling/window_presentations.py --warmup 3 --seconds 9 "$directory"` processes a directory containing one such pair. See the [Ironwood window replay](../examples/ironwood/README.md) for a reproducible workload.

Game windows add four columns to the render sidecar. `redraw_at_us` marks entry after the GPU gate on the submission clock. `gate_us` includes the time spent waiting for the next redraw after the gate denied a slot. On Metal, `drawable_us` measures the actual layer call and `prefetched` records a worker acquisition. The UI thread sees only the residual wait in `acquire_us`. These measurements can overlap.

Ordinary desktop windows on Metal, Vulkan and Direct3D 12 select a render
thread automatically. `XRACK_RENDER_THREAD=0` selects inline rendering.
`XRACK_RENDER_THREAD=1` also enables worker encoding for direct native renderer
clients. A screenshot or an explicit offscreen flush must return an encoded
buffer to its caller. It waits for that flush once, even when it contains
multiple intermediate passes. Paced games keep their own frame gate. Embedded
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
The window owns at most one in-flight CPU handoff and drains it before
acquiring another drawable, reconfiguring the surface or closing.

With `XRACK_FRAME_PROFILE_DIR`, inspect `.pipeline.csv` for completed handoffs.
`overlap_us` intersects the worker's encode-to-submit interval with the next
frame's callback and preparation interval. `worker_canvases`, `worker_passes`,
`worker_quads` and `worker_uploads` count painter snapshots, actual painter
passes, atlas quads expanded and image copies staged on the worker. Additional
composition and custom passes have their own GPU intervals. `present_submit_us`
marks scheduling. Use `.timeline.csv` for Metal display feedback. The
[native probe](../tests/paint_nodes/README.md) also exercises resizing and the
standard wgpu surface.

For sampled UI frames, `.ui-gpu.csv` contains the application frame ID,
renderer frame ID, measured pass count, `ui_busy_ns` and `ui_span_ns`.
Busy time merges intersecting UI pass intervals. Span includes gaps from the
first start to the final end. Both exclude uninstrumented commands, 3D work
outside those intervals and waiting for display. Unsupported timestamps,
missing or invalid intervals and truncated samples leave gaps. Use
`.timeline.csv` to measure the compositor separately.

Set `XRACK_GPU_PASS_INTERVAL=1` to collect every eligible viewport frame, or use a larger positive stride to sample. Read `.passes.csv` alongside `.render.csv`. The `frame` column is the submitted frame ID. `renderer_frame` counts internal render frames. Repeated `span_ns` within one frame is a single elapsed time, from the earliest start to the last end across 3D viewport passes. Do not sum pass durations to estimate the frame. GPU work can overlap and the span excludes UI composition and display. Query exhaustion, missing timestamps and samples still pending at shutdown can leave gaps. The presentation tool exports sample counts and discards truncated spans. Profiling does not require enabling draw command inspection.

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

Native window profiles include these columns and `forward_lights`, the active count in the last forward view. Associate it with an actual draw in a single-view replay. In the queued benchmark, `encoding_fields` describes the optional `encoding` records and `forward_lights` records carry the producer frame number. The [hotspot analyzer](../tools/profiling/frame_hotspots.py) accepts older files without stage records. It validates a supplied stage stream, identifies the longest recording on the producer timeline, and relates each missed interval to its possible producer.

An Ironwood replay with `--retire-trace` produces one `producer` line per timed image and a `retire` interval for each image after the first. The producer fields are frame, simulation step, interpolation subframe, update ns, fence wait ns, recording ns, pipeline requests, creations, request ns and creation ns. A retirement for image i in a queue of depth d can include recording i+d−1 and advancing i+d. The final drain has fewer or no subsequent producers. The [hotspot analyzer](../tools/profiling/frame_hotspots.py) keeps these associations separate, rejects incomplete traces and leaves missing GPU timestamps unavailable. Its observations are clues for a controlled comparison. They do not assign exclusive responsibility to a pass.

For an extended native run, set `XRACK_FRAME_STREAM=1` alongside the profile directory. The ordinary ring buffers remain bounded. A per-window writer drains a bounded queue into `window-*.stream.csv` and flushes periodically. Submit records contain the frame ID, relative timestamp, surface and raster extents, sample count, draw calls, host timings, lighting and scaling counters. Metal presentation callbacks send the same ID and an absolute drawable timestamp. Join by ID and compare consecutive timestamps from the same clock. Callback delivery may be out of order. A final `lost` line reports queue overflow. A missing footer means the capture was interrupted. Use [ironwood_session.py](../tools/profiling/ironwood_session.py) for a session report. Keep the game visible throughout the run and check unmatched submissions before interpreting the rate.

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

Apply to the Rust configuration via `xrack::run_with_frame_profile` or `xrack::run_desktop_with_frame_profile`. Android's primary entrance can be accessed through the same configuration `xrack::platform::run_android_with_frame_profile`. When not set `output`, you can specify the output directory `XRACK_FRAME_PROFILE_DIR`. The default frame budget is 16,667 microseconds, and the default is only sampled to submission. [Example of moving-end sampling](../examples/mobile-frame-pacing/README.md#read-the-frame-reports)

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

Run `bazel test -c opt //tests:item_property_benchmark --test_output=all --nocache_test_results` for CPU lookup costs. Each case warms up 2,048 calls and reports the median of five batches of 120,000 calls. Compare builds on the same machine with alternating run order. Use `//tests:ui_frame_benchmark` separately to see how lookup costs affect the scrolling table on each backend.


`//tests:ui_scenario_test` Verifys the scrolling of a row table, changes a visible record, edits and inserts a keyboard and maintains line identity. Runs AOT and the interpreter twice for the same example, and also validates the keyboard activation and certainty of DSL Timer.

```sh
bazel test //tests:ui_scenario_test
bazel test //tests:ui_frame_benchmark -c opt --nocache_test_results \
  --test_arg=--nocapture --test_output=all
```

MacOS CI runs a windowless version of the same one-line table, covering AOT and the interpreter. The example limits the number of layouts, visible rows and model scans, the number of clones per update, and records in logs the P50, P95 and p99 prepared for the CPU frame. Time-consuming on hosting runner is used to compare trends. Real GPU offscreen results are measured in the following benchmark.

Base fixed 640 x 360 Logical pixels, double-render ratio and 10,000 rows. Scrolls each frame and changes a visible record. 30 frames per backend preheating, counting 240 frames. The JSON report contains GPU, backend, p50/p95/p99, binding request values, layout and rendering counts, which are stored in the tested `test.outputs/ui-frame-benchmark.json` and are also written in the test log.

Both backends share GPU devices, creating renderer and offscreen targets, respectively. Add `--test_env=XRACK_BENCH_INTERPRETER_FIRST=1` the order in which implementation can be reversed and the report will record the actual order. See `prepare_ms` first when comparing DSL execution costs. It includes rolling, updating and layout. `gpu_wait_ms` is the time of the wall clock that waits for the device to be completed after submission and includes the mainframe waiting for expenses.

Benchmarks are drawn by real GPU to the offscreen texture and are serialed until the submission is complete. The results can be compared with scene preparation, submission and GPU waiting for expenses. The desktop synthesiser presents, drops and enters the actual delay to be shown, requiring a separate primary window measurement. Compare using the same machine, the same GPU backend and the same construction parameters, double-run the normal range of fluctuations and then set a performance regression threshold.

The integer time of the frame that crosses the frame out of the screen is complete as GPU. QRhi test for Qt Quick calls `finish()` after submission, and pixels read back to perform it alone. [Qt QRhi Document](https://doc.qt.io/qt-6/qrhi.html#endOffscreenFrame)

Vector drawing baselines draw 192 curved curve paths with a pixel ratio of 2 in a 640 x 480 logical pixel window. Path positions and dimensions are fixed, fill colour-to-frame toggle. One and twelve contour profiles, each of which is directly mapped, the contour cache and the GPU-covered texture cache. After preheating 10 frames, it takes time to produce 60 frames and complete the GPU.

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_vector_geometry
```

Add `--test_env=XRACK_VECTOR_BENCH_GRADIENT=1` to the same command to replace the filling with the linear gradient of the frame-by-frame update colour object. Paths, positions, edges and sample numbers match the pure scenery.

Rectangular animation benchmark updates 600 rectangles of different colours using the same ratio of the visual and pixels. Separately measure the frame that moves and changes transparency, recording the layout, submission and waiting for the frame to be completed by GPU.

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_rectangle_animation
```

Add `--test_env=XRACK_RECTANGLE_BENCH_ROUNDED=1` the same scene of the circular angle of the logical pixels that can be measured 2 and retain a mixture of anti-saw teeth and semi-transparent. Sets `--test_env=XRACK_RECTANGLE_BENCH_SUBPIXEL=1` animation to measure the movement of decimal pixels and transparency, overwhelming the transparency atlas path when the rounded cache is missing.

When opening round and decimal shifts, you can reset `--test_env=XRACK_RECTANGLE_BENCH_MIXED=1` so that the rectangular turns with six dimensions and round angles. Add `--test_env=XRACK_RECTANGLE_BENCH_OVERLAP=1` to reduce column spacing to cover overlap and draw order. Use `--test_env=XRACK_RECTANGLE_BENCH_OVERLAP=tight` to measure more closely long overlapping chains.

The card animation benchmark draws 24 cards with text and circle blocks in the same eye. Separate measurements only change the overall transparency of the group and the simultaneous movement of cards, recording the number of texture re-engineered, the number of reuses and the length of the frame.

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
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
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_long_styled_text_paint
```

A rich text supplement uses the same document and view. Add a paragraph to each frame and scroll to measure the full and incremental layouts separately. Report independent statistics Markdown resolves, layouts, draws submissions, GPU completes waiting and frame-up time.

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_styled_text_append
```

Add `--test_env=XRACK_STYLED_TEXT_PARAGRAPHS=6000` a longer detectable document. `--test_env=XRACK_STYLED_TEXT_LATEST=1` Follows the scroll position at the end, `--test_env=XRACK_STYLED_TEXT_TRANSFORM=rotate` or `zoom` allows the viewport to rotate or zoom when added. `--test_env=XRACK_STYLED_TEXT_OPTIMIZED_ONLY=1` Only the default incremental path is measured. Output contains the number of clips that are reused and reduced.

Add `--test_env=XRACK_STYLED_TEXT_STREAM=1` to use `MarkdownStream` incremental resolution to measure the same set of phases of current updates.

The session benchmark brings back historical news and the same text, which continues to grow, to double the pixel density off-screen texture, calling the rendering portal used in the desktop window.

```sh
bazel test //tests:transcript_layout_benchmark -c opt --nocache_test_results --test_output=all \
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
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_long_styled_text_interaction
```

The broad table benchmark is tested for horizontal scrolling in row 50,000 and row 512 or column 8,192. The table contains a freezer column and a hidden column, which are drawn at a 2 pixel ratio and report the time taken to prepare, submit and complete the GPU, respectively.

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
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

# Application UI testing

[Documentation](../README.md) · [Regression suites](../../tests/README.md) · [Document input and accessibility](document-input.md) · [Mobile validation](mobile.md) · [Frame profiling](profiling.md)

Use `xrack-testing` to run the same interaction against a generated Rust component and a component loaded from optimized MLIR. Both implement `Component`. The headless driver shares layout, hit testing and input state with the desktop host. It uses approximate text metrics and needs no GPU or system fonts.

## Use xrack-testing from Cargo

Add the version of `xrack-testing` that matches your runtime and compiler to the [Cargo project](../cargo.md). The example below targets the release candidate.

```toml
[dev-dependencies]
xrack-testing = "=0.17.0"
```

Place the code below in `tests/ui_test.rs`. The [counter UI](../../examples/cargo-consumer/ui/counter.xr) declares the `increment` button, and `build.rs` generates the component. Run `cargo test`.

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

`ui.click("page-indicator")` targets the center of the visible control. For a three-marker indicator, this selects the middle marker. For explicit selection and stale input tests, see the [framework parity harness](../contributing/testing.md).

### Check a control contract

Use `ui.control_snapshot("picker")` to inspect the role, accessibility target, focus, hover, press, popup ownership, composition and clipboard actions from one prepared frame. The snapshot excludes document contents. Use `ui.text_clipboard(TextCommand::Copy, &mut buffer)` with a test-owned string. Select text first and check the return value as well as the bound value and notification count. Use `paste_table` for table selections.

The [shared matrix](../../tests/support/control_matrix.rs) runs the same hit tests and pointer, focus and keyboard actions with fixed metrics and renderer metrics. Extend the fixture when a control needs a special parent or an item delegate. Keep behavior in `ControlBehavior` and the input host. Applications choose the visual content. The [parity harness](../../tests/support/parity_support.rs) also compares menu depth, choices, focus and IME state after each shared input.

### Test overlapping interactions

Call `ui.escape()` when a dismissal is required. Use `ui.try_escape()` to check whether the input was handled. Check the open state, focused element and callback count after **each** input. For example, when the dropdown of a `ComboBox` inside a `Dialog` is open, the first Escape closes only the list. The second can reject the dialog. In an editable table, close a context menu before canceling the cell edit. Use `ui.can_hit(id)` to check reachability without a click. Clicking an obscured control may dismiss an overlay instead of activating the control.

The [control matrix](../../tests/support/control_matrix.rs) selects built-in focus targets from the language catalog, plus delegates and interactive parts. Groups and composite controls use the child that owns input. When adding a control, provide representative geometry, content and a target path. A missing input target fails the test. For controls that handle input through a parent or a gesture, test the parent or gesture route directly.

| Coverage | Checks |
| --- | --- |
| [Headless input](../../tests/ui/controls/control_states_test.rs) | Focus, keyboard and pointer presses, ancestor disable or hide, canceled release, restored hit testing and accessibility availability. Scroll bars consume the canceled release without scrolling. |
| [AOT and interpreter fixture](../../tests/ui/controls/control_states.xr) | Combo selection, nested menus and dialogs, modal and nonmodal outside clicks, drawers, editing in both directions between a tree and table, reordered and removed rows, read-only editors and callback counts. |
| [Control examples](../../examples/controls/controls.xr) | Date, time, color and font picker cancellation, reopen and focus restoration. |
| [Interaction tests](../../tests/ui/interaction/ui_interaction_test.rs) and [interpreter parity](../../tests/ui/parity/interpreter_parity_test.rs) | Delegated controls, action groups, shortcuts, drag and drop, gestures, scrolling, split handles, custom parts, keyboard routes and host dialog events. |
| [Offscreen GPU tests](../../tests/rendering/gpu/gpu_control_states.rs) | Compare retained and freshly prepared pixels across eight states, compare AOT and interpreted overlays at 1× and 2×, and exercise embedded touch, keyboard and Back. |

Run the headless tests with Bazel. The second command requires a GPU adapter and system fonts.

```sh
bazel test //tests:control_states_test //tests:ui_interaction_test //tests:interpreter_parity_test
bazel test //tests:gpu_test --test_arg=gpu_control_states --test_arg=--test-threads=1
```

### Test table and tree commands

With a table focused, use `ui.paste_table("value")` to exercise the same range validation as native paste. `ui.selection_key("d", modifiers)` and `ui.selection_key("r", modifiers)` apply the directional fills. Use `ui.replay_table_edit(false)` to undo, then `ui.replay_table_edit(true)` to redo. Use `+` and `-` for a single tree level or `*` and `/` for the whole branch. These direct methods return whether the model changed. See the [batch editing tests](../../tests/ui/controls/batch_cells.rs) for the AOT and interpreter checks.

### Test input method composition

During composition, Tab, Enter and navigation keys leave focus and the draft with the input method. Escape cancels the active composition before dismissing the surrounding dialog. Use a distinct session ID for each input method session. `begin_composition` targets the focused editor. `update_composition` updates the marked text. `finish_composition(id, text)` commits one edit, or cancels if the text is empty. A stale ID returns `false` and cannot write into another editor. Use the [editing fixture](../../tests/ui/controls/control_states_test.rs) to check both the committed value and the `edited` count.

```rust
ui.click("editor");
assert!(ui.begin_composition(1));
assert!(ui.update_composition(1, "ni"));
assert!(ui.component().get_composing());
assert!(ui.finish_composition(1, "你"));
assert_eq!(ui.component().get_name(), "你");
```

To reproduce the deterministic mixed-script input test, run `bazel test //tests:control_states_test --test_arg=seeded_unicode_editor_trace`. This exercises editing and focus changes in AOT and the interpreter with the same 768 operations. It checks the committed value, edit count, caret, anchor and marked text on each step. The [GPU tests](../../tests/rendering/gpu/gpu_control_states.rs) additionally run the platform-specific keyboard routes with real font metrics.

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

Run `bazel test //tests:ui_scenario_test //benchmarks:ui_frame_benchmark` for both execution paths. The known-row benchmark replays the same 10,000-row workload, checks the resulting cell after every scroll and reports headless preparation time separately from GPU work.

## Mobile window scenarios

Use `xr_ui_test` to generate a Rust AOT test from a JSON scenario or an `.xr` component inheriting `UiTestCase`. Declare every input that the compiler will read. Run the test on the build host with `bazel test //:app_test`. The [mobile project generator](../mobile.md#create-a-standalone-app) includes this target for each template.

```python
load("@xrack//bazel:xrack.bzl", "xr_ui_test")

xr_ui_test(
    name = "app_test",
    src = "main.xrtest",
    sources = ["main.xr"],
)
```

Run the same scenario with `xrackc --emit ui-test main.xrtest` or **XRack: Run UI Test** in VS Code to exercise the interpreter. For a complete typed example see [tst_mobile.xr](../../tests/declarative_ui/tst_mobile.xr) and its [form](../../tests/declarative_ui/mobile.xr).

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

For form tests, use `fill` to set a draft, `submit-editor` to run validation and `expect-focus` to check the destination. The JSON action uses `submit_editor`. A submission does not synthesize keyboard geometry. Use `show-keyboard` and `hide-keyboard` to supply the host events separately. A multi-line editor keeps Return for newlines. See the [mobile form scenario](../../tests/declarative_ui/tst_mobile.xr).

The headless driver uses deterministic text metrics and the host's geometry resolver. Verify platform IME composition, precise multiline caret placement, physical edge gestures and storage callbacks in a native app. A keyboard dismissal consumed by the OS is represented by `hide_keyboard`. Use `system_back` when the request reaches XRack.

## Declarative UI tests

A separate scene file can select any `.xr` component to be executed with the same window-free driver as Rust. The interpreter mode is loaded by `xrackc --emit ui-test`, returns a non-zero exit code when it fails, and outputs a JSON report that contains the step serial number, operation, expected value, actual value and focus.

```sh
xrackc --emit ui-test tests/declarative_ui/counter.xrtest
xrackc --emit ui-test tests/declarative_ui/tst_counter.xr
```

- [`counter.xrtest`](../../tests/declarative_ui/counter.xrtest) Use JSON. Fill in `version: 1`, `source`, `component` and `steps`. Source path relative scene file resolution. Available `viewport` to set logical dimensions.
- [`tst_counter.xr`](../../tests/declarative_ui/tst_counter.xr) Use normal. xr syntax. Import [`UiTestCase`](../../crates/xrack/ui/test_case.xr), fill `source` and `component-name`, write clicks, inputs and assertions in `run` callback. The test component is used to describe the step, and you can select `--test-definition` a test component from the same file.
- Supports the activation of Tab navigation, Enter or Space and the advancement of DSL Timer through unique controls id clicks, fills and scrolls. The assertion can read the public attributes, nodal values and focus of the component. JSON arrays can assert a string and integer list.
- For a game, use `{ "type": "advance_frames", "frames": 4, "milliseconds": 17 }` in `.xrtest` or `root.advance-frames(4, 17)` in an `.xr` test. This delivers four frames spaced 17 ms apart to `GameClock` and `FrameAnimation`. `advance_time` advances timers. Run [Switchyard's playthrough](../../templates/switchyard/switchyard.xrtest) to check walls, pickups, the locked exit and both levels through the same scenario in both backends.
- Use `{"type":"key_event","key":"ArrowRight","pressed":true}`, step the game with `advance_frames`, then send the same key with `pressed:false`. Each event follows the current focus route, including `FocusScope` game actions. In an `.xr` test, call `root.key-event("ArrowRight", true)` and `root.key-event("ArrowRight", false)`. Use `activate` for Enter or Space control activation and `fill` for text input.
- Use `{"type":"gamepad","device":1,"connected":true,"left_stick":[0.85,0]}` to send a snapshot to `Window.gamepad-changed`. Each snapshot carries the full state for that device. Sticks are `[x,y]` with right and down positive and each axis in `[-1,1]`. Triggers are in `[0,1]` and `buttons` uses the [`GamepadButtons` mask](../../crates/xrack/ui/replay.xr). Omitted axes, triggers and the button mask default to zero. A neutral snapshot releases controls and `connected:false` disconnects the device. The `.xr` callback is `gamepad(device, connected, left-stick, right-stick, buttons, left-trigger, right-trigger)`, with XY vectors whose Z component is zero.
- Use `{"type":"pointer_event","contact":1,"device":"touch","phase":"down","at":[69,309]}` to start a direct `TouchArea` contact. Reuse the contact ID for `move`, `up` or `cancel`. Interleave distinct touch contacts to exercise a virtual joystick and an action button in the same frame. Coordinates are viewport logical pixels. Mouse contacts accept an optional `button` of `primary`, `secondary` or `middle`. The default is primary, which is also the touch button. For an `.xr` test, use `root.pointer-event(1, "touch", "down", 69px, 309px, "primary")`. The scenario clock also drives direct press-and-hold deadlines.
- Run [Input Relay's contact replay](../../examples/beacon-relay/input-relay.xrtest) to hold the joystick and pulse button independently, then cancel the joystick. Run the [3D orbit replay](../../examples/puzzle3d/orbit.xrtest) to drag the camera and check its resulting yaw and pitch. The same files drive interpreter tests and generate the Bazel AOT tests.
- `--emit ui-test-rust` Generates the full Rust test source code for the same scene, and the typed getter generated by AOT reads the public properties. Compile the document using the same version `xrack-runtime` and `xrack-testing` as the compiler. Repository `//tests:declarative_ui_aot_test` demonstrates this Bazel path.
- Attach 's **Save UI Test** can save a single source version of the record to `.xrtest` and add an assertion. VS Code **XRack: Run UI Test** runs the open test file and shows the report in the output panel. Record the heat load of the cross-source version, as well as the scenes that need to be injected into the business back-up or authenticate the original input, and continue to use the dedicated playback and Rust tests.

### Replay a game from a checkpoint

Use [Switchline](../../examples/relay-outpost/switchline.xrtest) for a 3D example and [Passing Bay](../../examples/beacon-relay/passing-bay.xrtest) for a 2D grid with a shared 3D view. Both use the same game callbacks as **Save Game** and **Open Game Save** in Live Preview. Run either file with **XRack: Run UI Test** or `xrackc --emit ui-test`.

| JSON step in `.xrtest` | Call in a `.xr` test | Effect |
| --- | --- | --- |
| `{"type":"advance_ticks","ticks":53}` | `root.advance-ticks(53)` | Advance to 53 successive game clock boundaries. |
| `{"type":"checkpoint","name":"siding"}` | `root.checkpoint("siding")` | Call `export-save() -> [string]` and keep a nonempty copy for this run. |
| `{"type":"restore_checkpoint","name":"siding"}` | `root.restore-checkpoint("siding")` | Call `import-save(tokens: [string]) -> bool` on a fresh component before mounting. A false result fails the step. |
| `{"type":"expect_checkpoint","name":"siding"}` | `root.expect-checkpoint("siding")` | Compare the current export with the saved strings in order. A mismatch reports the first differing token, counted from one, and both lengths. |

A tick advances to the earliest active `GameClock` boundary, taking the current fraction and `time-scale` into account. Clocks due together fire on the same frame. If all clocks stop or pause before the requested number of ticks, the step fails and reports how many boundaries it reached. Use `advance_frames` to send frames on a specific wall-time schedule.

Names are case-sensitive, nonblank and unique within one test. Each restore or comparison must follow the corresponding checkpoint. You can restore the same name several times. Each restore discards prior input, focus and timer state. Only state encoded by your game survives. Include the logical tick and any pending actions or random generator state in the save, restore `initial-tick` and restart the clock. Use a deterministic, side-effect-free exporter. A successful comparison covers the exported state only.

The [timeline test](../../tests/declarative_ui/tst_timeline.xr) runs [ClockGame](../../tests/declarative_ui/clock.xr) at half speed. Put these files side by side in a project and import the SDK module as shown below.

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

A changed base scene can require rebuilding derived content even after a paint-only edit. The [table test](../../tests/ui/parity/cases/table_editing.rs) `prepared_virtual_table_matches_fresh_layout_while_editing_in_both_backends` compares incremental layout and hit testing with fresh results while scrolling, editing, repainting, rotating and resizing columns.

Run `bazel test //tests:ui_scenario_test //tests:mlir_pass_test //examples/rust-native:native_test` to exercise the boundary. The scenario test generates a second Rust fixture from verified, unoptimized MLIR. It runs the same viewport updates and clicks through raw and optimized AOT and interpreter paths. The four paths also scroll a 10,000-row table, edit a visible cell, insert a row and resolve the original row by key. Only the optimized paths receive compiler proofs. The native test changes a background, accessible name, fixed caption and width using Rust state.

When testing reuse, keep both prepared frames alive. Assert the layout identity with `Rc::ptr_eq(first.layout(), next.layout())`, then check the behavior on the new scene. The [timer rebinding test](../../crates/xrack-layout/src/engine/frame.rs) verifies that a retired callback disappears even when the geometry survives. The [frame driver tests](../../crates/xrack-layout/src/frame_driver.rs) cover the order of observations, reentrant changes and the finite retry budget.

```sh
bazel test //crates/xrack-layout:layout_test --test_arg=timer_rebinding
bazel test //crates/xrack-layout:layout_test --test_arg=frame_driver::
bazel test //tests:interpreter_parity_test --test_arg=prepared_virtual_table_matches_fresh_layout
```

<a name="帧性能分析"></a>

## Profiling and performance

See [Frame profiling](profiling.md#frame-profiling) for a single run. The [benchmark guide](../benchmarks/README.md) covers comparisons across renderers and backends.
